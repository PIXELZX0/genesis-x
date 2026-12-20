import XCTest
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import GXKit

/// Runs against a real control plane, so the client, the models and the socket code
/// are checked against what the server actually sends. Skipped unless GX_LIVE_URL is
/// set to a fresh test server with an `echo`-capable node, for example:
///
///     GX_LIVE_URL=http://127.0.0.1:18090 swift test --filter LiveTests
extension Data {
    func repeated(_ n: Int) -> Data {
        var out = Data(capacity: count * n)
        for _ in 0..<n { out.append(self) }
        return out
    }
}

final class LiveTests: XCTestCase {
    var base: URL!

    override func setUpWithError() throws {
        guard let s = ProcessInfo.processInfo.environment["GX_LIVE_URL"], let u = URL(string: s) else {
            throw XCTSkip("GX_LIVE_URL is not set")
        }
        base = u
    }

    /// Signs up a new user, who gets an organization of their own.
    func signUp() async throws -> (GXClient, Me, Me.Org) {
        let anon = GXClient(baseURL: base, auth: nil)
        let token = try await anon.register(email: "ios-\(UUID().uuidString.prefix(8).lowercased())@example.com", name: "iOS Live", password: "correct-horse-battery", invite: nil)
        let c = GXClient(baseURL: base, auth: .session(token))
        let me: Me = try await c.get("/api/me")
        let org = try XCTUnwrap(me.orgs.first)
        return (c, me, org)
    }

    func waitFor<T>(_ what: String, timeout: TimeInterval = 90, every: Double = 1, _ check: () async throws -> T?) async throws -> T {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if let v = try await check() { return v }
            try await Task.sleep(nanoseconds: UInt64(every * 1e9))
        }
        throw GXError(status: -1, message: "timed out waiting for \(what)")
    }

    func testServerOptionsReportVersion() async throws {
        let o = try await GXClient(baseURL: base, auth: nil).options()
        XCTAssertNotNil(o.version)
        XCTAssertFalse(AppVersion.isOlder(o.version ?? "0", than: "0.3.0"))
    }

    func testWrongPasswordIsUnauthorized() async throws {
        do {
            _ = try await GXClient(baseURL: base, auth: nil).login(email: "nobody@example.com", password: "nope-nope-nope")
            XCTFail("signed in with a wrong password")
        } catch let e as GXError {
            XCTAssertTrue(e.status == 401 || e.status == 400 || e.status == 403, "status \(e.status): \(e.message)")
            XCTAssertFalse(e.message.isEmpty)
        }
    }

    /// The whole path the app takes: an agent with a computer runs a tool, the events
    /// socket streams it, the terminal and files of that computer work, an API key works.
    func testAgentRunTerminalFilesAndKeys() async throws {
        let (c, me, org) = try await signUp()
        XCTAssertTrue(org.isAdmin)

        // A provider and an agent with a new computer.
        let _: JSONValue = try await c.post("/api/orgs/\(org.id)/providers", ["kind": "echo", "name": "Echo", "models": ["echo"]] as JSONValue)
        let providers: [Provider] = try await c.get("/api/orgs/\(org.id)/providers")
        let echo = try XCTUnwrap(providers.first { $0.kind == "echo" })
        let agent: Agent = try await c.post("/api/orgs/\(org.id)/agents", [
            "name": "ios-live", "team_id": .null, "credential_id": .string(echo.id), "model": "echo", "system_prompt": "",
            "new_vm": ["name": "ios-live-pc", "cpus": 1, "memory_mb": 512],
        ] as JSONValue)
        let vmId = try XCTUnwrap(agent.vms.first?.id)
        let vm: Vm = try await waitFor("the computer to run") {
            let v: Vm = try await c.get("/api/vms/\(vmId)")
            if v.status == "error" { throw GXError(status: -1, message: "computer failed: \(v.error ?? "")") }
            return v.status == "running" ? v : nil
        }
        XCTAssertEqual(vm.agents.first?.id, agent.id)

        // A chat: listen first, then send, like the conversation screen.
        let session: Created = try await c.post("/api/agents/\(agent.id)/sessions")
        let events = c.socket("/api/sessions/\(session.id)/events")
        let collector = Task { () -> [JSONValue] in
            var seen: [JSONValue] = []
            for try await m in events.messages() {
                guard case .text(let s) = m, let ev = try? JSONDecoder().decode(JSONValue.self, from: Data(s.utf8)) else { continue }
                seen.append(ev)
                if ev["type"]?.string == "done" { break }
            }
            return seen
        }
        try await Task.sleep(nanoseconds: 500_000_000)
        struct Msg: Encodable { let text: String; let images: [ImageData]; let interrupt: Bool }
        let _: JSONValue = try await c.post("/api/sessions/\(session.id)/messages", Msg(text: "run: echo hello-from-ios", images: [], interrupt: false))

        let timeout = Task {
            try await Task.sleep(nanoseconds: 90_000_000_000)
            events.close()
        }
        let seen = try await collector.value
        timeout.cancel()
        events.close()
        let types = seen.compactMap { $0["type"]?.string }
        XCTAssertTrue(types.contains("done"), "events: \(types)")
        XCTAssertTrue(types.contains("tool_result") || types.contains("message"), "events: \(types)")

        // The events replayed through the app's state, then the stored session.
        var live = ConversationState()
        for ev in seen { _ = live.apply(ev) }
        let detail: SessionDetail = try await c.get("/api/sessions/\(session.id)")
        var state = ConversationState()
        state.load(detail)
        let results = state.results.values.flatMap { $0.content.compactMap(\.text) }.joined(separator: "\n")
        XCTAssertTrue(results.contains("hello-from-ios"), "tool results: \(results)")
        XCTAssertEqual(live.status, state.status, "live events and the stored session disagree on the status")

        // Terminal: bytes in, the shell's output back.
        let marker = "term-\(Int.random(in: 1000...9999))"
        let term = c.socket("/api/vms/\(vmId)/terminal", query: ["cols": "80", "rows": "24"])
        let reader = Task { () -> String in
            var out = ""
            for try await m in term.messages() {
                switch m {
                case .data(let d): out += String(decoding: d, as: UTF8.self)
                case .text(let s): out += s
                }
                if out.components(separatedBy: marker).count > 2 { break }
            }
            return out
        }
        try await Task.sleep(nanoseconds: 1_000_000_000)
        try await term.send(text: #"{"type":"resize","cols":100,"rows":30}"#)
        try await term.send(data: Data("echo \(marker)\n".utf8))
        let stop = Task {
            try await Task.sleep(nanoseconds: 20_000_000_000)
            term.close()
        }
        let out = try await reader.value
        stop.cancel()
        term.close()
        XCTAssertTrue(out.components(separatedBy: marker).count > 2, "terminal said: \(out.suffix(300))")

        // Files.
        let dir: DirListing = try await c.get("/api/vms/\(vmId)/files", query: ["path": "."])
        XCTAssertFalse(dir.path.isEmpty)

        // An API key signs in on its own, sockets included.
        struct Key: Decodable { let key: String }
        let key: Key = try await c.post("/api/orgs/\(org.id)/keys", ["name": "ios-live", "scopes": ["*"], "expires_in_days": .null] as JSONValue)
        let k = GXClient(baseURL: base, auth: .apiKey(key.key))
        let viaKey: Me = try await k.get("/api/me")
        XCTAssertEqual(viaKey.id, me.id)
        let keySocket = k.socket("/api/sessions/\(session.id)/events")
        let first = Task { () -> Bool in
            for try await _ in keySocket.messages() { return true }
            return false
        }
        let stopKey = Task {
            try await Task.sleep(nanoseconds: 10_000_000_000)
            keySocket.close()
        }
        // The socket answers (a status or resync event) rather than refusing the key.
        let answered = (try? await first.value) ?? false
        stopKey.cancel()
        keySocket.close()
        XCTAssertTrue(answered, "the events socket sent nothing with an API key")

        // Attachments: an upload, a message that carries it, and the file back.
        let bytes = Data((0..<300_000).map { UInt8($0 % 251) })
        let up: Uploaded = try await c.upload("/api/sessions/\(session.id)/attachments", query: ["name": "data 1.bin"], data: bytes, contentType: "application/octet-stream")
        XCTAssertEqual(up.size, bytes.count)
        struct FileMsg: Encodable { let text: String; let images: [ImageData]; let attachments: [String]; let interrupt: Bool }
        let _: JSONValue = try await c.post("/api/sessions/\(session.id)/messages", FileMsg(text: "run: wc -c ~/Downloads/'data 1.bin'", images: [], attachments: [up.id], interrupt: false))
        let withFile: SessionDetail = try await waitFor("the file's message") {
            let d: SessionDetail = try await c.get("/api/sessions/\(session.id)")
            return d.messages.contains { $0.content.contains { $0.file?.id == up.id } } && d.status != "running" && d.status != "queued" ? d : nil
        }
        let ref = try XCTUnwrap(withFile.messages.flatMap(\.content).compactMap(\.file).first { $0.id == up.id })
        XCTAssertNil(ref.error)
        XCTAssertEqual(ref.path?.hasSuffix("/Downloads/data 1.bin"), true, "path: \(ref.path ?? "-")")
        let got = try await c.download("/api/attachments/\(up.id)")
        XCTAssertEqual(got, bytes)

        // Large files go from disk to disk, in the server's pieces (4 MiB) and across them.
        let limits = try await c.fileLimits()
        XCTAssertEqual(limits.default_mb, 500)
        XCTAssertEqual(limits.max_attachment_bytes, Int64(limits.max_attachment_mb) << 20)
        let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("gx-live-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: scratch) }
        let nineMB = Data((0..<9_000_000).map { UInt8(($0 * 7) % 253) })
        let source = scratch.appendingPathComponent("big.bin"), copy = scratch.appendingPathComponent("copy.bin")
        try nineMB.write(to: source)
        let upBig: Uploaded = try await c.upload("/api/sessions/\(session.id)/attachments", query: ["name": "big.bin"], file: source, contentType: "application/octet-stream")
        XCTAssertEqual(upBig.size, nineMB.count)
        try await c.download("/api/attachments/\(upBig.id)", to: copy)
        XCTAssertEqual(try Data(contentsOf: copy), nineMB)

        // A message that runs to the end, and the results of the tool calls it made.
        func ask(_ text: String) async throws -> [(content: [ToolResultPart], isError: Bool)] {
            let before: SessionDetail = try await c.get("/api/sessions/\(session.id)")
            let _: JSONValue = try await c.post("/api/sessions/\(session.id)/messages", Msg(text: text, images: [], interrupt: false))
            let d: SessionDetail = try await waitFor(text) {
                let d: SessionDetail = try await c.get("/api/sessions/\(session.id)")
                return d.messages.count >= before.messages.count + 4 && d.status != "running" && d.status != "queued" ? d : nil
            }
            return d.messages.dropFirst(before.messages.count).flatMap(\.content).compactMap {
                if case .toolResult(_, let content, let isError) = $0 { return (content, isError) } else { return nil }
            }
        }

        // Every agent picks the computer a call runs on; a name it does not have is an error.
        let onResults = try await ask(#"tool: bash {"command":"echo picked","computer":"ios-live-pc"}"#)
        let on = try XCTUnwrap(onResults.first)
        XCTAssertFalse(on.isError)
        XCTAssertEqual(on.content.first?.text?.contains("picked"), true, "\(on.content)")
        let offResults = try await ask(#"tool: bash {"command":"true","computer":"nope"}"#)
        let off = try XCTUnwrap(offResults.first)
        XCTAssertTrue(off.isError)
        XCTAssertEqual(off.content.first?.text?.contains("not attached"), true, "\(off.content)")

        // The agent sends files back: the upload under another name, and a file of several pieces.
        let backResults = try await ask(#"tool: send_file {"path":"Downloads/data 1.bin","name":"back.bin"}"#)
        let back = try XCTUnwrap(backResults.first)
        XCTAssertFalse(back.isError, "\(back.content)")
        let backFile = try XCTUnwrap(back.content.compactMap(\.file).first)
        XCTAssertEqual(backFile.name, "back.bin")
        XCTAssertEqual(backFile.size, bytes.count)
        let backBytes = try await c.download("/api/attachments/\(backFile.id)")
        XCTAssertEqual(backBytes, bytes)
        _ = try await ask("run: yes abcdefghi | head -c 9000000 > ~/big.txt")
        let bigResults = try await ask(#"tool: send_file {"path":"~/big.txt"}"#)
        let big = try XCTUnwrap(bigResults.first)
        let bigFile = try XCTUnwrap(big.content.compactMap(\.file).first, "\(big.content)")
        XCTAssertEqual(bigFile.media_type, "text/plain")
        let bigBytes = try await c.download("/api/attachments/\(bigFile.id)")
        XCTAssertEqual(bigBytes, Data(Data("abcdefghi\n".utf8).repeated(900_000)))
        let missingResults = try await ask(#"tool: send_file {"path":"nope.txt"}"#)
        let missing = try XCTUnwrap(missingResults.first)
        XCTAssertTrue(missing.isError)
        XCTAssertEqual(missing.content.first?.text?.contains("does not exist"), true, "\(missing.content)")

        // Every list the app shows decodes into its model.
        try await decodeEverything(c, org: org.id, agent: agent.id, vm: vmId, session: session.id, sysadmin: me.is_superadmin)

        // Cleanup is part of what the app does too.
        let _: JSONValue = try await c.delete("/api/agents/\(agent.id)")
        let _: JSONValue = try await c.delete("/api/vms/\(vmId)")
    }

    func decodeEverything(_ c: GXClient, org: String, agent: String, vm: String, session: String, sysadmin: Bool) async throws {
        func check<T: Decodable>(_ type: T.Type, _ path: String, query: [String: String?] = [:]) async throws {
            do {
                let _: T = try await c.get(path, query: query)
            } catch {
                XCTFail("\(path) as \(T.self): \(error)")
            }
        }
        try await check(Overview.self, "/api/orgs/\(org)/overview")
        try await check([SessionListItem].self, "/api/orgs/\(org)/sessions")
        try await check([SessionSummary].self, "/api/agents/\(agent)/sessions", query: ["limit": "100"])
        try await check([SessionSummary].self, "/api/agents/\(agent)/sessions", query: ["q": "hello", "limit": "50"])
        try await check(SessionDetail.self, "/api/sessions/\(session)")
        try await check([Agent].self, "/api/orgs/\(org)/agents")
        try await check(Agent.self, "/api/agents/\(agent)")
        try await check([Vm].self, "/api/orgs/\(org)/vms")
        try await check(SnapshotList.self, "/api/vms/\(vm)/snapshots")
        try await check([Approval].self, "/api/orgs/\(org)/approvals")
        try await check([Approval].self, "/api/orgs/\(org)/approvals", query: ["status": "decided"])
        try await check([Provider].self, "/api/orgs/\(org)/providers")
        try await check(EmbeddingConfig.self, "/api/orgs/\(org)/embedding")
        try await check([MailServer].self, "/api/orgs/\(org)/mail-servers")
        try await check([Member].self, "/api/orgs/\(org)/members")
        try await check([TeamInfo].self, "/api/orgs/\(org)/teams")
        try await check([Invite].self, "/api/orgs/\(org)/invites")
        try await check([ApiKey].self, "/api/orgs/\(org)/keys")
        try await check([AuditEntry].self, "/api/orgs/\(org)/audit", query: ["limit": "100"])
        try await check(Automation.self, "/api/orgs/\(org)/automation")
        try await check([McpServer].self, "/api/agents/\(agent)/mcp")
        try await check(MemoryList.self, "/api/agents/\(agent)/memories", query: ["limit": "100"])
        try await check(LongTermMemory.self, "/api/agents/\(agent)/long-term-memory")
        try await check([InstalledPlugin].self, "/api/agents/\(agent)/plugins")
        try await check([PluginRepo].self, "/api/orgs/\(org)/plugin-repos")
        // System pages, for the server's first account only.
        if sysadmin {
            try await check([NodeInfo].self, "/api/nodes")
            try await check(Updates.self, "/api/system/updates")
            try await check(SystemEmail.self, "/api/system/email")
        }
        try await check([SessionListItem].self, "/api/orgs/\(org)/sessions", query: ["per_agent": "true"])
        try await check([Room].self, "/api/orgs/\(org)/rooms")
        struct Library: Decodable { let skills: [Skill]; let can_create: Bool? }
        try await check(Library.self, "/api/orgs/\(org)/skills")
    }
}

extension LiveTests {
    /// People chats: a direct chat, a message over the events socket, unread and read.
    func testRoomsBetweenTwoPeople() async throws {
        let (a, meA, org) = try await signUp()
        // A second person, added to the organization by email.
        let (b, meB, _) = try await signUp()
        let _: JSONValue = try await a.post("/api/orgs/\(org.id)/members", ["email": .string(meB.email), "role": "member"] as JSONValue)

        let room: Created = try await a.post("/api/orgs/\(org.id)/rooms", ["user_ids": [.string(meB.id)]] as JSONValue)
        let events = b.socket("/api/orgs/\(org.id)/rooms/events")
        let seen = Task { () -> RoomEvent? in
            for try await m in events.messages() {
                guard case .text(let s) = m, let v = try? JSONDecoder().decode(JSONValue.self, from: Data(s.utf8)), let ev = RoomEvent(v) else { continue }
                if case .message = ev { return ev }
            }
            return nil
        }
        try await Task.sleep(nanoseconds: 500_000_000)
        let sent: RoomMessage = try await a.post("/api/rooms/\(room.id)/messages", ["body": "hello from iOS"] as JSONValue)
        let stop = Task {
            try await Task.sleep(nanoseconds: 15_000_000_000)
            events.close()
        }
        let ev = try await seen.value
        stop.cancel()
        events.close()
        XCTAssertEqual(ev, .message(room: room.id, sent))

        let listB: [Room] = try await b.get("/api/orgs/\(org.id)/rooms")
        let r = try XCTUnwrap(listB.first { $0.id == room.id })
        XCTAssertEqual(r.unread, 1)
        XCTAssertEqual(r.title, meA.name)
        let detail: RoomDetail = try await b.get("/api/rooms/\(room.id)")
        XCTAssertEqual(detail.messages.last?.body, "hello from iOS")
        let _: JSONValue = try await b.post("/api/rooms/\(room.id)/read", ["upto": .number(Double(sent.id))] as JSONValue)
        let after: [Room] = try await b.get("/api/orgs/\(org.id)/rooms")
        XCTAssertEqual(after.first { $0.id == room.id }?.unread, 0)
    }
}

/// The app's version check, kept here so the live test can use it without the app.
enum AppVersion {
    static func isOlder(_ v: String, than min: String) -> Bool {
        func parts(_ s: String) -> [Int] {
            s.split(separator: "-").first.map { $0.split(separator: ".").map { Int($0) ?? 0 } } ?? []
        }
        let a = parts(v), b = parts(min)
        for i in 0..<max(a.count, b.count) {
            let x = i < a.count ? a[i] : 0, y = i < b.count ? b[i] : 0
            if x != y { return x < y }
        }
        return false
    }
}

extension LiveTests {
    /// The vault as the app and its AutoFill extension use it: items, secrets and codes,
    /// and a passkey the server makes and signs with.
    func testVaultAndPasskeys() async throws {
        let (c, me, org) = try await signUp()
        // The vault opens only after the password (or a passkey) again.
        do {
            _ = try await c.vault(org: org.id)
            XCTFail("the vault answered while locked")
        } catch let e as GXError { XCTAssertTrue(e.isVaultLocked, "\(e.status) \(e.message)") }
        let closed = try await c.vaultLock()
        XCTAssertFalse(closed.unlocked)
        XCTAssertEqual(closed.passkeys, false)
        do {
            _ = try await c.unlockVault(password: "wrong-password")
            XCTFail("opened with a wrong password")
        } catch let e as GXError { XCTAssertEqual(e.status, 403) }
        let open = try await c.unlockVault(password: "correct-horse-battery")
        XCTAssertTrue(open.unlocked)
        XCTAssertNotNil(open.expires_at)

        // Passkey options parse, and a person without passkeys is told to use the password.
        let signIn = try await GXClient(baseURL: base, auth: nil).passkeySignInRequest()
        XCTAssertEqual(signIn.challenge.count, 32)
        XCTAssertEqual(signIn.rpId, base.host)
        do {
            _ = try await c.vaultUnlockRequest()
            XCTFail("offered passkeys the person does not have")
        } catch let e as GXError { XCTAssertEqual(e.status, 400) }
        let creation = try await c.accountPasskeyCreation()
        XCTAssertEqual(creation.userName, me.email)
        XCTAssertEqual(creation.userId.count, 16)
        let accountKeys = try await c.accountPasskeys()
        XCTAssertTrue(accountKeys.isEmpty)

        // The server's app sign-in page hands out codes the app trades with its verifier
        // (RFC 7636's example pair).
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk", challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        struct Code: Decodable { let code: String }
        let anon = GXClient(baseURL: base, auth: nil)
        let signInCode: Code = try await anon.post("/api/auth/app-code", ["purpose": "signin", "challenge": .string(challenge), "email": .string(me.email), "password": "correct-horse-battery"] as JSONValue)
        let token = try await anon.signIn(code: signInCode.code, verifier: verifier)
        let phone = GXClient(baseURL: base, auth: .session(token))
        let who: Me = try await phone.get("/api/me")
        XCTAssertEqual(who.id, me.id)
        let phoneLock = try await phone.vaultLock()
        XCTAssertFalse(phoneLock.unlocked)
        let unlockCode: Code = try await anon.post("/api/auth/app-code", ["purpose": "unlock", "challenge": .string(challenge), "email": .string(me.email), "password": "correct-horse-battery"] as JSONValue)
        let opened = try await phone.unlockVault(code: unlockCode.code, verifier: verifier)
        XCTAssertTrue(opened.unlocked)
        try await phone.lockVault()
        let relocked = try await phone.vaultLock()
        XCTAssertFalse(relocked.unlocked)

        let login = try await c.createVaultItem(org: org.id, VaultItemInput(kind: .login, name: "GitHub", scope: .org, username: "me@example.com",
                                                                          secret: "pw-123456", totp: "JBSWY3DPEHPK3PXP", sites: ["github.com"]))
        XCTAssertEqual(login.has_secret, true)
        XCTAssertEqual(login.has_totp, true)
        XCTAssertTrue(login.can_manage)
        let key = try await c.createVaultItem(org: org.id, VaultItemInput(kind: .api_key, name: "OpenAI prod", secret: "sk-live-1"))
        XCTAssertEqual(key.env_name, "OPENAI_PROD")
        XCTAssertEqual(key.scope, .personal)

        let pw = try await c.revealSecret(login.id)
        XCTAssertEqual(pw, "pw-123456")
        let code = try await c.totpCode(login.id)
        XCTAssertEqual(code.code.count, 6)
        XCTAssertEqual(code.period, 30)
        let items = try await c.vault(org: org.id)
        XCTAssertEqual(Vault.logins(items, for: ["https://github.com/login"]).map(\.id), [login.id])

        let hash = Data(repeating: 7, count: 32)
        let reg = try await c.registerPasskey(org: org.id, rpId: "github.com", userName: "me@example.com", userHandle: Data([1, 2, 3]),
                                              clientDataHash: hash, item: login.id)
        XCTAssertEqual(reg.item_id, login.id)
        XCTAssertNotNil(B64URL.decode(reg.attestation_object))
        let s = try await c.assertPasskey(reg.passkey_id, clientDataHash: hash, rpId: "github.com")
        XCTAssertEqual(s.credential_id, reg.credential_id)
        XCTAssertEqual(B64URL.decode(s.user_handle), Data([1, 2, 3]))
        XCTAssertGreaterThan(B64URL.decode(s.signature)?.count ?? 0, 60)
        do {
            _ = try await c.assertPasskey(reg.passkey_id, clientDataHash: hash, rpId: "evil.example")
            XCTFail("signed for another site")
        } catch let e as GXError { XCTAssertEqual(e.status, 400) }

        let after = try await c.updateVaultItem(login.id, VaultItemInput(totp: ""))
        XCTAssertEqual(after.has_totp, false)
        XCTAssertEqual(after.passkeys?.count, 1)
        try await c.deletePasskey(item: login.id, passkey: reg.passkey_id)
        try await c.deleteVaultItem(login.id)
        try await c.deleteVaultItem(key.id)
        let left = try await c.vault(org: org.id)
        XCTAssertTrue(left.isEmpty)
    }

    /// Speech to text with the echo provider: a recording, live dictation over the
    /// socket, the watch's own sign-in, and providers agents cannot run on.
    /// The iPhone app's agent access: a device connects and shares the calendar, an
    /// agent in the person's chat calls the calendar tool, the device answers it.
    /// Services the device does not share, and other people, are refused.
    func testAgentUsesTheDevice() async throws {
        let (c, _, org) = try await signUp()
        let none = try await c.devices(org: org.id)
        XCTAssertEqual(none, [])
        let _: JSONValue = try await c.post("/api/orgs/\(org.id)/providers", ["kind": "echo", "name": "Echo", "models": ["echo"]] as JSONValue)
        let providers: [Provider] = try await c.get("/api/orgs/\(org.id)/providers")
        let echo = try XCTUnwrap(providers.first { $0.kind == "echo" })
        let agent: Agent = try await c.post("/api/orgs/\(org.id)/agents", [
            "name": "ios-device", "team_id": .null, "credential_id": .string(echo.id), "model": "echo", "system_prompt": "",
            "tools": ["device"], "new_vm": ["name": "ios-device-pc", "cpus": 1, "memory_mb": 512],
        ] as JSONValue)

        // The phone: shares the calendar, and answers list_events with one event.
        let phone = c.deviceSocket(org: org.id)
        let seen = Task { () -> [DeviceCall] in
            var calls: [DeviceCall] = []
            // Closing it ends the stream, with an error on some platforms.
            do {
                for try await m in phone.messages() {
                    guard case .text(let s) = m, let v = try? JSONDecoder().decode(JSONValue.self, from: Data(s.utf8)), let call = DeviceCall(v) else { continue }
                    calls.append(call)
                    let reply = call.action == "list_events"
                        ? DeviceMessage.result(call.id, ["events": [["title": "Dentist", "start": .string(call.args.string("start") ?? "")]]])
                        : DeviceMessage.error(call.id, "no \(call.action) here")
                    try await phone.send(text: reply)
                }
            } catch {}
            return calls
        }
        try await phone.send(text: DeviceMessage.hello(name: "Test iPhone", model: "iPhone", services: [.calendar]))
        let listed = try await waitFor("the device to connect", timeout: 20, every: 0.3) { () -> [DeviceInfo]? in
            let d = try await c.devices(org: org.id)
            return d.first?.services == ["calendar"] ? d : nil
        }
        XCTAssertEqual(listed.first?.name, "Test iPhone")

        func run(_ text: String) async throws -> String {
            let session: Created = try await c.post("/api/agents/\(agent.id)/sessions")
            struct Msg: Encodable { let text: String; let images: [ImageData]; let interrupt: Bool }
            let _: JSONValue = try await c.post("/api/sessions/\(session.id)/messages", Msg(text: text, images: [], interrupt: false))
            return try await waitFor("the run to end") { () -> String? in
                let detail: SessionDetail = try await c.get("/api/sessions/\(session.id)")
                var state = ConversationState()
                state.load(detail)
                guard state.status == "idle" || state.status == "error" else { return nil }
                let out = state.results.values.flatMap { $0.content.compactMap(\.text) }.joined(separator: "\n")
                return out.isEmpty ? nil : out
            }
        }
        let events = try await run(#"tool: calendar {"action":"list_events","start":"2026-03-01"}"#)
        XCTAssertTrue(events.contains("Dentist") && events.contains("2026-03-01"), events)
        let off = try await run(#"tool: health {"action":"summary"}"#)
        XCTAssertTrue(off.contains("has not turned on Health"), off)

        phone.close()
        let calls = try await seen.value
        XCTAssertEqual(calls.map(\.action), ["list_events"])
        XCTAssertEqual(calls.first?.service, .calendar)
        _ = try await waitFor("the device to go", timeout: 20, every: 0.3) { () -> Bool? in try await c.devices(org: org.id).isEmpty ? true : nil }
        let gone = try await run(#"tool: calendar {"action":"list_events"}"#)
        XCTAssertTrue(gone.contains("is not connected"), gone)
    }

    func testSpeechAndWatchSignIn() async throws {
        let (c, _, org) = try await signUp()
        let before = try await c.speechConfig(org: org.id)
        XCTAssertFalse(before.enabled)
        let _: JSONValue = try await c.post("/api/orgs/\(org.id)/providers", ["kind": "echo", "name": "Echo"] as JSONValue)
        let providers: [Provider] = try await c.get("/api/orgs/\(org.id)/providers")
        let echo = try XCTUnwrap(providers.first)
        XCTAssertEqual(echo.transcribes_live, true)
        let _: JSONValue = try await c.put("/api/orgs/\(org.id)/speech", ["credential_id": .string(echo.id), "language": "ko"] as JSONValue)
        let cfg = try await c.speechConfig(org: org.id)
        XCTAssertTrue(cfg.enabled && cfg.live)
        XCTAssertEqual(cfg.language, "ko")

        let heard = try await c.transcribe(org: org.id, audio: Data("안녕 에이전트".utf8), contentType: "audio/mp4")
        XCTAssertEqual(heard.text, "안녕 에이전트")

        let socket = c.liveDictation(org: org.id)
        var said = LiveDictation()
        for try await m in socket.messages() {
            guard case .text(let s) = m else { continue }
            let wasReady = said.ready
            said.apply(text: s)
            if said.ready && !wasReady {
                try await socket.send(data: Data("hello ".utf8))
                try await socket.send(data: Data("watch".utf8))
                try await socket.commitDictation()
                try await socket.send(data: Data("again".utf8))
                try await socket.stopDictation()
            }
        }
        XCTAssertNil(said.error)
        XCTAssertEqual(said.text, "hello watch again")

        struct Token: Decodable { let token: String }
        let w: Token = try await c.post("/api/auth/device-session", ["device": "Apple Watch"])
        let watch = GXClient(baseURL: base, auth: .session(w.token))
        let me: Me = try await watch.get("/api/me")
        XCTAssertEqual(me.orgs.first?.id, org.id)
        await c.logout()
        let still: Me = try await watch.get("/api/me")
        XCTAssertEqual(still.id, me.id)
    }
}
