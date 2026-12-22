import XCTest
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import GXKit

final class GXKitTests: XCTestCase {
    func testNormalizeAddresses() {
        XCTAssertEqual(GXClient.normalize("gx.acme.io")?.absoluteString, "https://gx.acme.io")
        XCTAssertEqual(GXClient.normalize(" https://gx.acme.io/ ")?.absoluteString, "https://gx.acme.io")
        XCTAssertEqual(GXClient.normalize("192.168.0.40:8080")?.absoluteString, "http://192.168.0.40:8080")
        XCTAssertEqual(GXClient.normalize("10.0.0.5")?.absoluteString, "http://10.0.0.5")
        XCTAssertEqual(GXClient.normalize("localhost:18080")?.absoluteString, "http://localhost:18080")
        XCTAssertEqual(GXClient.normalize("http://gx.lan/panel")?.absoluteString, "http://gx.lan/panel")
        XCTAssertNil(GXClient.normalize(""))
        XCTAssertNil(GXClient.normalize("ftp://x"))
        XCTAssertEqual(GXClient.displayHost(URL(string: "http://10.0.0.5:8080")!), "10.0.0.5:8080")
    }

    func testURLBuildingKeepsBasePathAndEncodesPlus() {
        let c = GXClient(baseURL: URL(string: "https://h/gx")!, auth: nil)
        XCTAssertEqual(c.url("/api/me").absoluteString, "https://h/gx/api/me")
        XCTAssertEqual(c.url("/api/vms/1/files", query: ["path": "/srv/a+b c", "x": nil]).absoluteString, "https://h/gx/api/vms/1/files?path=/srv/a%2Bb%20c")
        let ws = c.with(auth: .apiKey("gx_k")).socketRequest("/api/sessions/1/events")
        XCTAssertEqual(ws.url?.absoluteString, "wss://h/gx/api/sessions/1/events")
        XCTAssertEqual(ws.value(forHTTPHeaderField: "Authorization"), "Bearer gx_k")
        let ws2 = GXClient(baseURL: URL(string: "http://h:1")!, auth: .session("tok")).socketRequest("/x")
        XCTAssertEqual(ws2.url?.absoluteString, "ws://h:1/x")
        XCTAssertEqual(ws2.value(forHTTPHeaderField: "Cookie"), "gx_session=tok")
    }

    func testSessionTokenFromSetCookie() throws {
        let r = HTTPURLResponse(url: URL(string: "https://h")!, statusCode: 200, httpVersion: nil,
                                headerFields: ["Set-Cookie": "gx_session=gxs_abc123; HttpOnly; SameSite=Lax; Path=/; Max-Age=1209600"])!
        XCTAssertEqual(try GXClient.sessionToken(r), "gxs_abc123")
        let none = HTTPURLResponse(url: URL(string: "https://h")!, statusCode: 200, httpVersion: nil, headerFields: [:])!
        XCTAssertThrowsError(try GXClient.sessionToken(none))
    }

    func testApprovalsAskAQuestionAndShowTheWholeCall() throws {
        func approval(_ tool: String, _ input: String, kind: String = "tool") throws -> Approval {
            let json = #"{"id":"a","agent":{"id":"g","name":"Ops"},"session":{"id":"s","kind":"chat","title":"","started_by":null},"tool_call_id":"c","tool":"\#(tool)","input":\#(input),"rule":"r","status":"pending","note":null,"decided_by":null,"decided_at":null,"created_at":"","expires_at":"","can_decide":true,"kind":"\#(kind)"}"#
            return try JSONDecoder().decode(Approval.self, from: Data(json.utf8))
        }
        L.current = .en
        let mail = try approval("send_email", #"{"body":"Hello","subject":"Q3","to":["a@x.io","b@x.io"],"cc":[],"reply_to":null,"urgent":true}"#)
        XCTAssertEqual(approvalQuestion(mail), "Send this email?")
        XCTAssertEqual(callFields(mail.input).map(\.name), ["to", "subject", "urgent", "body"])
        XCTAssertEqual(callFields(mail.input).first?.value, "a@x.io, b@x.io")
        XCTAssertNil(callCode(mail.tool, mail.input))
        XCTAssertEqual(callCode("bash", ["command": "ls -la"]), "ls -la")
        // Tools without words of their own are named; people's own steps say what is needed.
        XCTAssertEqual(approvalQuestion(try approval("mcp__linear__create_issue", "{}")), "Allow linear__create_issue?")
        XCTAssertEqual(approvalQuestion(try approval("request_secret", "{}", kind: "secret")), L.tr("human.needs", "secret"))
        XCTAssertEqual(runState("waiting"), t("run.waiting"))
        XCTAssertEqual(runState("offline"), t("status.offline"))
    }

    func testQuestionsAndTheirAnswers() throws {
        L.current = .en
        let json = #"{"id":"a","agent":{"id":"g","name":"Ops"},"session":{"id":"s","kind":"chat","title":"","started_by":null},"tool_call_id":"c","tool":"ask_user","input":{"questions":[{"question":"Which?","options":[{"label":"A","description":"first"},{"label":"B"}]},{"question":"When?","options":[{"label":"Now"},{"label":"Later"}],"multiple":true}]},"rule":"","status":"pending","note":null,"decided_by":null,"decided_at":null,"created_at":"","expires_at":"","can_decide":true,"kind":"question"}"#
        let a = try JSONDecoder().decode(Approval.self, from: Data(json.utf8))
        XCTAssertTrue(a.isQuestion)
        XCTAssertFalse(a.asksPerson)
        XCTAssertEqual(approvalQuestion(a), t("human.needs.question"))
        XCTAssertEqual(a.questions.map(\.question), ["Which?", "When?"])
        XCTAssertEqual(a.questions[0].options.map(\.description), ["first", nil])
        XCTAssertEqual(a.questions.map(\.multiple), [false, true])
        XCTAssertEqual(toolSummary("ask_user", a.input), "Which? · When?")

        func sent(_ d: AnswerDraft) throws -> JSONValue { try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(d)) }
        // One answer replaces the other, and one's own words an option.
        var one = AnswerDraft()
        XCTAssertFalse(one.given)
        one.pick("A", multiple: false)
        one.pick("B", multiple: false)
        XCTAssertEqual(try sent(one), ["selected": ["B"]])
        one.pickOther(multiple: false)
        XCTAssertFalse(one.given)
        one.text = " C "
        XCTAssertEqual(try sent(one), ["selected": [], "text": "C"])
        one.pick("A", multiple: false)
        XCTAssertEqual(try sent(one), ["selected": ["A"]])
        // Several add up.
        var many = AnswerDraft()
        many.pick("Now", multiple: true)
        many.pick("Later", multiple: true)
        many.pick("Now", multiple: true)
        many.pickOther(multiple: true)
        many.text = "Sunday"
        XCTAssertEqual(try sent(many), ["selected": ["Later"], "text": "Sunday"])
    }

    func testErrorText() {
        XCTAssertEqual(GXClient.error(400, Data(#"{"error":"enter your name"}"#.utf8)).message, "enter your name")
        XCTAssertEqual(GXClient.error(502, Data("bad gateway".utf8)).message, "bad gateway")
    }

    func testFileBlocksRoundTrip() throws {
        let json = #"{"type":"file","id":"a1","name":"q3.csv","media_type":"text/csv","size":2048,"path":"/root/Downloads/q3.csv","computer":"dev"}"#
        let b = try JSONDecoder().decode(Block.self, from: Data(json.utf8))
        XCTAssertEqual(b.file, FileRef(id: "a1", name: "q3.csv", media_type: "text/csv", size: 2048, path: "/root/Downloads/q3.csv", computer: "dev"))
        let back = try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(b))
        XCTAssertEqual(back, try JSONDecoder().decode(JSONValue.self, from: Data(json.utf8)))
        let failed = try JSONDecoder().decode(Block.self, from: Data(#"{"type":"file","id":"a2","name":"x","media_type":"application/zip","size":1,"error":"stopped"}"#.utf8))
        XCTAssertEqual(failed.file?.error, "stopped")
        XCTAssertNil(failed.file?.path)
        XCTAssertTrue(ChatMessage(id: 1, role: "user", content: [failed]).hasWords)
    }

    func testSentFilesDecodeFromResultsAndEvents() throws {
        let json = #"{"type":"tool_result","tool_use_id":"t1","is_error":false,"content":[{"type":"text","text":"Sent q3.pdf"},{"type":"file","id":"f1","name":"q3.pdf","media_type":"application/pdf","size":2048}]}"#
        guard case .toolResult(_, let parts, _) = try JSONDecoder().decode(Block.self, from: Data(json.utf8)) else { return XCTFail("not a tool result") }
        XCTAssertEqual(parts.compactMap(\.file), [FileRef(id: "f1", name: "q3.pdf", media_type: "application/pdf", size: 2048)])
        XCTAssertNil(parts[0].file)
        var s = ConversationState()
        let ev = try JSONDecoder().decode(JSONValue.self, from: Data(#"{"type":"tool_result","id":"t1","text":"Sent","images":[],"files":[{"type":"file","id":"f1","name":"q3.pdf","media_type":"application/pdf","size":2048}],"is_error":false,"duration_ms":5}"#.utf8))
        _ = s.apply(ev)
        XCTAssertEqual(s.live["t1"]?.result?.files.map(\.name), ["q3.pdf"])
        // Older servers send no files, and agents' permissions may lack vm_select.
        _ = s.apply(try JSONDecoder().decode(JSONValue.self, from: Data(#"{"type":"tool_result","id":"t2","text":"x","images":[],"is_error":false}"#.utf8)))
        XCTAssertEqual(s.live["t2"]?.result?.files, [])
        let p = try JSONDecoder().decode(Perms.self, from: Data(#"{"vm_create":true}"#.utf8))
        XCTAssertEqual(p, Perms(vm_create: true))
    }

    func testArtifactCallsAndEvents() throws {
        var s = ConversationState()
        let ev = { (j: String) in try JSONDecoder().decode(JSONValue.self, from: Data(j.utf8)) }
        XCTAssertEqual(s.apply(try ev(#"{"type":"artifact","artifact":{"id":"a1","slug":"q3","title":"Q3","kind":"html","version":2}}"#)), .artifact("a1"))
        // A call whose input is still streaming shows as a card; one that only reads it is a step.
        _ = s.apply(try ev(#"{"type":"tool_start","id":"t1","name":"artifact"}"#))
        _ = s.apply(try ev(#"{"type":"tool_call","id":"t2","name":"artifact","input":{"action":"view","id":"q3"}}"#))
        let items = s.transcript(actions: false)
        XCTAssertTrue(items.contains(.artifact(id: "t1", input: [:])))
        XCTAssertFalse(items.contains(.artifact(id: "t2", input: ["action": "view", "id": "q3"])))
        let list = #"[{"id":"a1","slug":"q3","title":"Q3","kind":"code","language":"python","version":2,"agent":{"id":"g","name":"bot"},"session_id":"s","owner":null,"share":"public","share_url":"https://h/s/x","created_at":"2026-12-18T00:00:00Z","updated_at":"2026-12-18T00:00:00Z","calls":{"t1":1}}]"#
        let a = try JSONDecoder().decode([Artifact].self, from: Data(list.utf8))
        XCTAssertEqual(a[0].calls?["t1"], 1)
        XCTAssertEqual(a[0].kindLabel, "Python")
    }

    func testRoomsDecodeAndEvents() throws {
        let list = #"""
        [{"id":"r1","kind":"team","name":"platform","title":"platform","team_id":"t1","created_at":"2026-12-10T00:00:00Z",
          "members":[{"user_id":"u1","name":"Ann","role":"maintainer"},{"user_id":"u2","name":"Bob","role":"member"}],
          "unread":2,"last":{"body":"On it","user_id":"u2","user":"Bob","created_at":"2026-12-10T01:00:00Z"}},
         {"id":"r2","kind":"direct","name":"","title":"Bob","team_id":null,"created_at":"2026-12-10T00:00:00Z",
          "members":[],"unread":0,"last":{"body":"hi","user_id":"u2","user":"Bob","created_at":"2026-12-10T01:00:00Z"}},
         {"id":"r3","kind":"group","name":"","title":"Bob, Cy","team_id":null,"created_at":"2026-12-10T00:00:00Z","members":[],"unread":0,"last":null}]
        """#
        let rooms = try JSONDecoder().decode([Room].self, from: Data(list.utf8))
        L.current = .en
        XCTAssertEqual(rooms[0].preview(me: "u1"), "Bob: On it")
        XCTAssertEqual(rooms[0].preview(me: "u2"), "you: On it")
        XCTAssertEqual(rooms[1].preview(me: "u1"), "hi")
        XCTAssertEqual(rooms[2].preview(me: "u1"), "No messages yet")
        let ev = try JSONDecoder().decode(JSONValue.self, from: Data(#"{"type":"message","org_id":"o","room_id":"r1","message":{"id":5,"user_id":"u2","user":"Bob","body":"x","created_at":"2026-12-10T01:00:00Z"}}"#.utf8))
        XCTAssertEqual(RoomEvent(ev), .message(room: "r1", RoomMessage(id: 5, user_id: "u2", user: "Bob", body: "x", created_at: "2026-12-10T01:00:00Z")))
        XCTAssertEqual(RoomEvent(["type": "read", "room_id": "r1"] as JSONValue)?.roomId, "r1")
        XCTAssertEqual(RoomEvent(["type": "resync"] as JSONValue), .resync)
        XCTAssertNil(RoomEvent(["type": "other"] as JSONValue))
    }

    func testBlocksDecode() throws {
        let json = #"""
        {"id": 7, "role": "assistant", "content": [
          {"type": "text", "text": "hi"},
          {"type": "tool_use", "id": "t1", "name": "bash", "input": {"command": "ls", "session_id": "x"}},
          {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "a"}], "is_error": false},
          {"type": "tool_result", "tool_use_id": "t2", "content": "plain"},
          {"type": "opaque", "provider": "openai", "raw": {"a": 1}}
        ]}
        """#
        let m = try JSONDecoder().decode(ChatMessage.self, from: Data(json.utf8))
        XCTAssertEqual(m.content.count, 5)
        guard case .toolUse(_, let name, let input) = m.content[1] else { return XCTFail() }
        XCTAssertEqual(name, "bash")
        // Keys stay as the server wrote them.
        XCTAssertEqual(input["session_id"]?.string, "x")
        guard case .toolResult(_, let parts, _) = m.content[3] else { return XCTFail() }
        XCTAssertEqual(parts.first?.text, "plain")
        guard case .other = m.content[4] else { return XCTFail() }
        // Round trip.
        let again = try JSONDecoder().decode(ChatMessage.self, from: JSONEncoder().encode(m))
        XCTAssertEqual(again, m)
    }

    func testHarnessEncodesOnlySetFields() throws {
        var h = Harness()
        h.max_turns = 50
        h.policy = [PolicyRule(tool: "bash", pattern: "rm *", action: .ask)]
        let v = try JSONValue(encoding: h)
        XCTAssertEqual(v.object?.keys.sorted(), ["max_turns", "policy"])
    }

    func testFormat() {
        XCTAssertEqual(Fmt.compact(999), "999")
        XCTAssertEqual(Fmt.compact(1234), "1.2K")
        XCTAssertEqual(Fmt.compact(2000), "2K")
        XCTAssertEqual(Fmt.compact(1_240_000), "1.24M")
        XCTAssertEqual(Fmt.compact(3_000_000), "3M")
        XCTAssertEqual(Fmt.mem(512), "512 MB")
        XCTAssertEqual(Fmt.mem(8192), "8 GB")
        XCTAssertEqual(Fmt.mem(1536), "1.5 GB")
        XCTAssertEqual(Fmt.bytes(2048), "2 KB")
        XCTAssertNotNil(Fmt.date("2026-12-09T10:00:00.123456Z"))
        XCTAssertNotNil(Fmt.date("2026-12-09T10:00:00Z"))
        XCTAssertNotNil(Fmt.date("2026-12-09T10:00:00.5+09:00"))
        XCTAssertNil(Fmt.date(nil))
        let now = Fmt.date("2026-12-09T10:00:00Z")!
        L.current = .en
        XCTAssertEqual(Fmt.ago("2026-12-09T09:58:00.000001Z", now: now), "2m")
        XCTAssertEqual(Fmt.until("2026-12-09T10:30:00Z", now: now), "in 30m")
        XCTAssertEqual(Fmt.duration(1800), "1.8s")
        XCTAssertEqual(Fmt.duration(125_000), "2m 5s")
    }

    func testTranslations() {
        L.current = .en
        XCTAssertEqual(t("login.signIn"), "Sign in")
        XCTAssertEqual(t("time.inHM", ["h": 1, "m": 5]), "in 1h 5m")
        XCTAssertEqual(L.tr("status", "running"), "running")
        XCTAssertEqual(L.tr("status", "weird"), "weird")
        XCTAssertEqual(t("no.such.key"), "no.such.key")
        L.current = .ko
        XCTAssertEqual(t("login.email"), "이메일")
        XCTAssertFalse(t("ios.connect.title").isEmpty)
        L.resetToSystem()
    }

    func testToolSummary() {
        XCTAssertEqual(toolSummary("bash", ["command": "ls -la"]), "ls -la")
        XCTAssertEqual(toolSummary("send_email", ["to": ["a@x.io"], "cc": ["b@x.io"], "subject": "Hi"]), "a@x.io, b@x.io · Hi")
        XCTAssertEqual(toolSummary("browser", ["action": "click", "x": 10, "y": 20]), "click 10,20")
        XCTAssertEqual(toolSummary("mcp", ["command": "call gh issue", "args": ["n": 1]]), #"call gh issue {"n":1}"#)
        XCTAssertEqual(toolSummary("update_plan", ["goal": "Ship", "steps": [["title": "a", "status": "done"], ["title": "b", "status": "pending"]]]), "Ship · 1/2")
        XCTAssertEqual(toolSummary("unknown", ["a": "b"]), "")
    }

    func testConversationEvents() throws {
        var c = ConversationState()
        XCTAssertEqual(c.apply(["type": "status", "status": "running"]), .none)
        XCTAssertTrue(c.busy)
        c.apply(["type": "text_delta", "text": "Hel"])
        c.apply(["type": "text_delta", "text": "lo"])
        XCTAssertEqual(c.streaming, "Hello")
        c.apply(["type": "tool_start", "id": "t1", "name": "bash"])
        c.apply(["type": "tool_call", "id": "t1", "name": "bash", "input": ["command": "ls"], "vm": "dev-01"])
        c.apply(["type": "tool_result", "id": "t1", "text": "ok", "images": [], "is_error": false, "duration_ms": 120])
        XCTAssertEqual(c.pendingTools.map(\.id), ["t1"])
        XCTAssertEqual(c.live["t1"]?.result?.durationMs, 120)
        XCTAssertEqual(c.usedVms, ["dev-01"])
        c.apply(["type": "message", "message": ["id": 1, "role": "assistant", "content": [["type": "text", "text": "Hello"], ["type": "tool_use", "id": "t1", "name": "bash", "input": ["command": "ls"]]]]])
        XCTAssertEqual(c.streaming, "")
        XCTAssertEqual(c.messages.count, 1)
        XCTAssertTrue(c.pendingTools.isEmpty)
        // The same message twice is kept once.
        c.apply(["type": "message", "message": ["id": 1, "role": "assistant", "content": []]])
        XCTAssertEqual(c.messages.count, 1)
        c.apply(["type": "steer", "item": ["id": 5, "content": [["type": "text", "text": "also"]], "interrupt": false, "created_at": "2026-12-09T10:00:00Z"]])
        XCTAssertEqual(c.inbox.count, 1)
        c.apply(["type": "steer_delivered", "ids": [5]])
        XCTAssertTrue(c.inbox.isEmpty)
        c.apply(["type": "compacting"])
        XCTAssertTrue(c.compacting)
        c.apply(["type": "compaction", "compaction": ["id": 1, "through_message_id": 1, "summary": "s", "tokens_before": 10, "tokens_after": 2, "fallback": false]])
        XCTAssertFalse(c.compacting)
        XCTAssertEqual(c.compactions.count, 1)
        XCTAssertNil(c.context)
        c.apply(["type": "context", "context": [
            "model": "m", "window": 1000, "compact_at": 0.8, "tool_count": 2, "used": 300, "buffer": 200, "free": 500,
            "reported_input_tokens": 280, "at": "2026-12-19T10:00:00Z",
            "parts": [["id": "system", "tokens": 100], ["id": "summary", "tokens": 0], ["id": "messages", "tokens": 200]],
            "tools": [["name": "bash", "tokens": 40]],
        ]])
        XCTAssertEqual(c.context?.filled.map(\.id), ["system", "messages"])
        XCTAssertEqual(c.context?.usedShare, 0.3)
        XCTAssertEqual(c.context?.reported_input_tokens, 280)
        XCTAssertEqual(c.apply(["type": "approval"]), .reload)
        XCTAssertNil(c.plan)
        c.apply(["type": "plan", "plan": ["goal": "Ship", "steps": [
            ["title": "Read", "status": "done"],
            ["title": "Port", "status": "in_progress", "call": "t9"],
            ["title": "Test", "status": "pending"],
        ]]])
        XCTAssertEqual(c.plan?.goal, "Ship")
        XCTAssertEqual(c.plan?.done, 1)
        XCTAssertEqual(c.plan?.current?.title, "Port")
        XCTAssertEqual(c.plan?.steps[1].call, "t9")
        // A malformed plan leaves the last good one.
        c.apply(["type": "plan", "plan": ["goal": "x"]])
        XCTAssertEqual(c.plan?.goal, "Ship")
        c.apply(["type": "model_fallback", "to": "gpt-5"])
        XCTAssertEqual(c.fallback, "gpt-5")
        c.apply(["type": "error", "message": "boom"])
        XCTAssertEqual(c.error, "boom")
        XCTAssertEqual(c.apply(["type": "done"]), .reload)
        XCTAssertNil(c.fallback)
    }

    func testRetryDropsUnfinishedTools() {
        var c = ConversationState()
        c.apply(["type": "text_delta", "text": "x"])
        c.apply(["type": "tool_start", "id": "a", "name": "bash"])
        c.apply(["type": "tool_call", "id": "b", "name": "bash", "input": [:]])
        c.apply(["type": "retry"])
        XCTAssertEqual(c.streaming, "")
        XCTAssertNil(c.live["a"])
        XCTAssertNotNil(c.live["b"])
    }

    func testTurns() {
        var c = ConversationState()
        func m(_ id: Int, _ role: String, _ text: String) -> ChatMessage { ChatMessage(id: id, role: role, content: [.text(text)]) }
        c.messages = [m(1, "user", "q"), m(2, "assistant", "a1"),
                      ChatMessage(id: 3, role: "user", content: [.toolResult(toolUseId: "t", content: [], isError: false)]),
                      m(4, "assistant", "a2"), m(5, "user", "q2"), m(6, "assistant", "b")]
        XCTAssertFalse(c.turnEnd(0))
        XCTAssertFalse(c.turnEnd(1))
        XCTAssertFalse(c.turnEnd(2))
        XCTAssertTrue(c.turnEnd(3))
        XCTAssertTrue(c.turnEnd(5))
        XCTAssertEqual(c.turnText(3), "a1\n\na2")
        XCTAssertEqual(c.turnText(5), "b")
    }

    func testTranscriptFoldsSteps() throws {
        var c = ConversationState()
        let think: Block = try JSONDecoder().decode(Block.self, from: Data(#"{"type":"opaque","provider":"anthropic","raw":{"type":"thinking","thinking":"plan","signature":"s"}}"#.utf8))
        XCTAssertEqual(think.thought, "plan")
        XCTAssertNil(Block.text("x").thought)
        c.messages = [
            ChatMessage(id: 1, role: "user", content: [.text("q")]),
            ChatMessage(id: 2, role: "assistant", content: [.text("Looking."), think, .toolUse(id: "t1", name: "bash", input: [:])]),
            ChatMessage(id: 3, role: "user", content: [.toolResult(toolUseId: "t1", content: [], isError: false)]),
            ChatMessage(id: 4, role: "assistant", content: [.text("Found it."), .toolUse(id: "t2", name: "read_file", input: [:])]),
            ChatMessage(id: 5, role: "user", content: [.toolResult(toolUseId: "t2", content: [], isError: false)]),
            ChatMessage(id: 6, role: "assistant", content: [.text("Done.")]),
        ]
        let items = c.transcript(actions: true)
        XCTAssertEqual(items.map(\.id), ["u1", "m2.0", "gm2.1", "m6.0", "a6"])
        guard case .steps(_, let steps, let active) = items[2] else { return XCTFail("no group") }
        XCTAssertFalse(active)
        XCTAssertEqual(steps.map(\.id), ["m2.1", "t1", "m4.0", "t2"])
        // While it runs, the last group is the open one and takes in what streams.
        c.status = "running"
        c.apply(["type": "thinking_delta", "text": "more"])
        XCTAssertEqual(c.thinking, "more")
        guard case .steps(_, let live, true) = c.transcript(actions: true).last else { return XCTFail("no live group") }
        XCTAssertEqual(live.last?.id, "live-thinking")
    }

    func testMailHostsDecode() throws {
        let hosts = try JSONDecoder().decode([MailHost].self, from: Data(#"[{"id":"h1","name":"Acme mail","kind":"mailcow","url":"https://mail.acme.dev","smtp_host":"mail.acme.dev","smtp_port":587,"smtp_security":"starttls","created_at":"x","mailboxes":2},{"id":"h2","name":"Lab","kind":"mailu","url":"https://mx.lab","smtp_host":"mx.lab","smtp_port":465,"smtp_security":"tls","created_at":"x","mailboxes":0}]"#.utf8))
        XCTAssertEqual(hosts.map(\.kindLabel), ["Mailcow", "Mailu"])
        let servers = try JSONDecoder().decode([MailServer].self, from: Data(#"[{"id":"s1","name":"billing","host":"mail.acme.dev","port":587,"security":"starttls","username":"billing@acme.dev","has_password":true,"from_address":"billing@acme.dev","from_name":null,"allowed_recipients":[],"created_at":"x","agent_count":0,"mailbox":"billing@acme.dev","mail_host":{"id":"h1","name":"Acme mail","kind":"mailcow"}},{"id":"s2","name":"ops","host":"smtp.x","port":25,"security":"none","username":null,"has_password":false,"from_address":"a@b.c","from_name":null,"allowed_recipients":[],"created_at":"x","agent_count":1,"mailbox":null,"mail_host":null}]"#.utf8))
        XCTAssertEqual(servers.map(\.mailbox), ["billing@acme.dev", nil])
        XCTAssertEqual(servers.first?.mail_host?.name, "Acme mail")
        XCTAssertNil(servers.last?.mail_host)
        let domains = try JSONDecoder().decode([MailDomain].self, from: Data(#"[{"domain":"acme.dev","active":true}]"#.utf8))
        XCTAssertEqual(domains.first?.id, "acme.dev")
    }

    func testVaultHelpers() throws {
        XCTAssertEqual(Vault.envGuess("OpenAI prod"), "OPENAI_PROD")
        XCTAssertEqual(Vault.envGuess("  9 lives!! "), "_9_LIVES")
        XCTAssertEqual(Vault.envGuess("ключ"), "SECRET")
        let p = Vault.generatePassword(length: 8)
        XCTAssertEqual(p.count, 12)
        XCTAssertTrue(p.contains { $0.isLowercase } && p.contains { $0.isUppercase } && p.contains { $0.isNumber } && p.contains { "-_.!@#%+=".contains($0) })
        XCTAssertEqual(Vault.generatePassword(length: 100).count, 64)
        XCTAssertNotEqual(Vault.generatePassword(), Vault.generatePassword())

        XCTAssertEqual(Vault.host(of: "https://GitHub.com/login"), "github.com")
        XCTAssertEqual(Vault.host(of: "accounts.google.com"), "accounts.google.com")
        XCTAssertTrue(Vault.siteMatches(host: "gist.github.com", site: "github.com"))
        XCTAssertFalse(Vault.siteMatches(host: "evilgithub.com", site: "github.com"))

        let d = Data([0xfb, 0xff, 0x01])
        XCTAssertEqual(B64URL.encode(d), "-_8B")
        XCTAssertEqual(B64URL.decode("-_8B"), d)

        let json = """
        [{"id":"1","kind":"login","name":"GitHub","username":"me","sites":["github.com"],"has_secret":true,"has_totp":false,
          "scope":"org","can_manage":true,"agents":[{"id":"a","name":"bot"}],"created_by_agent":{"id":"a","name":"bot"},
          "passkeys":[{"id":"p","rp_id":"github.com","credential_id":"AQI","user_handle":"Aw","user_name":"me","display_name":"Me","created_at":"2026-01-01T00:00:00Z","last_used_at":null}]},
         {"id":"2","kind":"login","name":"Google","sites":["google.com"],"scope":"personal","can_manage":true},
         {"id":"3","kind":"api_key","name":"OpenAI","env_name":"OPENAI","scope":"team","team_id":"t","team_name":"Ops","can_manage":false},
         {"id":"4","kind":"login","name":"Hidden","scope":"personal","hidden":true,"can_manage":false}]
        """
        let items: [VaultItem] = try JSONDecoder().decode([VaultItem].self, from: Data(json.utf8))
        XCTAssertEqual(Vault.logins(items, for: ["https://gist.github.com/x"]).map(\.id), ["1"])
        XCTAssertEqual(Vault.logins(items, for: ["github.com"]).map(\.id), ["1"])
        XCTAssertEqual(Vault.logins(items, for: []).map(\.id), ["1", "2"])
        XCTAssertEqual(Vault.passkeys(items, rpId: "GitHub.com").map(\.1.id), ["p"])
        XCTAssertEqual(Vault.passkeys(items, rpId: "github.com", allowed: [Data([1, 2])]).count, 1)
        XCTAssertEqual(Vault.passkeys(items, rpId: "github.com", allowed: [Data([9])]).count, 0)
    }

    func testLiveDictation() throws {
        var d = LiveDictation()
        for m in [#"{"type":"ready"}"#, #"{"type":"partial","text":"hel"}"#, #"{"type":"partial","text":"hello"}"#] { d.apply(text: m) }
        XCTAssertTrue(d.ready)
        XCTAssertEqual(d.text, "hello")
        d.apply(text: #"{"type":"final","text":" hello there "}"#)
        d.apply(text: #"{"type":"partial","text":"how"}"#)
        XCTAssertEqual(d.committed, "hello there")
        XCTAssertEqual(d.text, "hello there how")
        d.apply(text: #"{"type":"error","error":"quota_exceeded"}"#)
        XCTAssertEqual(d.error, "quota_exceeded")
        XCTAssertEqual(LiveDictation.join("Draft:", ""), "Draft:")
        XCTAssertEqual(LiveDictation.join("", " hi "), "hi")

        let cfg = try JSONDecoder().decode(SpeechConfig.self, from: Data("""
        {"enabled":true,"live":true,"credential_id":"p","model":"scribe_v2","live_model":"scribe_v2_realtime","language":"ko",
         "provider":{"id":"p","name":"ElevenLabs","kind":"elevenlabs"},
         "defaults":{"elevenlabs":{"model":"scribe_v2","live_model":"scribe_v2_realtime"},"openai_compat":{"model":"whisper-1","live_model":null}},
         "sample_rates":[8000,16000]}
        """.utf8))
        XCTAssertTrue(cfg.live)
        XCTAssertEqual(cfg.defaults?["openai_compat"]?.live_model, nil)
        XCTAssertFalse(SpeechConfig.off.enabled)

        let ws = GXClient(baseURL: URL(string: "https://h")!, auth: .session("t")).socketRequest("/api/orgs/o/speech/live", query: ["sample_rate": "16000", "language": nil])
        XCTAssertEqual(ws.url?.absoluteString, "wss://h/api/orgs/o/speech/live?sample_rate=16000")
    }

    func testPCM() {
        XCTAssertEqual([UInt8](PCM.int16([0, 1, -1, 2])), [0, 0, 0xFF, 0x7F, 0x01, 0x80, 0xFF, 0x7F])
        let up = (0..<48).map { Float($0) }
        let down = PCM.resample(up, from: 48000, to: 16000)
        XCTAssertEqual(down.count, 16)
        XCTAssertEqual(down[1], 3)
        XCTAssertEqual(PCM.resample(up, from: 16000, to: 16000), up)
    }

    func testWatchLinkRoundTrips() throws {
        let l = WatchLink(server: URL(string: "https://gx.acme.io")!, auth: .apiKey("gx_k"), orgId: "o", label: "me · Acme")
        XCTAssertEqual(WatchLink.decode(l.encoded()), l)
        XCTAssertNil(WatchLink.decode(Data("{}".utf8)))
        let p = try JSONDecoder().decode(Provider.self, from: Data("""
        {"id":"v","name":"Voyage","kind":"voyage","models":[],"created_at":"2026-12-13T00:00:00Z","agent_count":0,"embeds":true,"chats":false}
        """.utf8))
        XCTAssertFalse(p.canChat)
    }
}

final class FramingTests: XCTestCase {
    func testReplyAndForward() {
        let r = Framing.parse("<reply_to message=\"42\" from=\"orchestrator\">\nFixed. It now uses\na fixture.\n</reply_to>")
        XCTAssertEqual(r, .reply(message: 42, from: "orchestrator", text: "Fixed. It now uses\na fixture."))
        let f = Framing.parse("<forwarded from=\"minho\" at=\"2026-12-18T09:41:00+00:00\">\nBilling v2.4 is on staging.\n</forwarded>")
        XCTAssertEqual(f, .forwarded(from: "minho", at: "2026-12-18T09:41:00+00:00", text: "Billing v2.4 is on staging."))
        XCTAssertNil(Framing.parse("Does the payouts job use the same cache?"))
        XCTAssertNil(Framing.parse("<reply_to message=\"x\" from=\"a\">\nb\n</reply_to>"))
        let m = ChatMessage(id: 1, role: "user", content: [.text("<reply_to message=\"3\" from=\"a\">\nq\n</reply_to>"), .text("hi")])
        XCTAssertEqual(m.framing.count, 1)
        XCTAssertEqual(m.ownTexts, ["hi"])
        // What /new tells the agent is not shown.
        let start = ChatMessage(id: 2, role: "user", content: [.text("<session_start>\nGreet them.\n</session_start>")])
        XCTAssertTrue(start.ownTexts.isEmpty && start.framing.isEmpty)
    }
}

final class MessageToolTests: XCTestCase {
    let header = "<agent_message from=\"research\" conversation=\"c1\" hops=\"2\">"

    func testSenders() {
        XCTAssertEqual(Sender.parse(header), .agent(from: "research", conversation: "c1", hops: 2))
        XCTAssertEqual(Sender.parse("<sent_from session=\"s1\" kind=\"schedule\" title=\"Daily metrics\">"), .sent(session: "s1", kind: "schedule", title: "Daily metrics"))
        XCTAssertNil(Sender.parse("<agent_message from=\"a\">\nmore"))
        XCTAssertNil(Sender.parse("hello"))
        // A person's message steered in with an agent's: each comes out on its own.
        let m = ChatMessage(id: 5, role: "user", content: [.text(header), .text("Team $18"), .text("thanks")])
        let (agents, rest) = m.fromAgents
        XCTAssertEqual(agents, [AgentWrote(from: "research", conversation: "c1", text: "Team $18")])
        XCTAssertEqual(rest.ownTexts, ["thanks"])
        XCTAssertFalse(ChatMessage(id: 6, role: "user", content: [.text(header), .text("x")]).fromAgents.rest.hasWords)
    }

    func testTranscript() {
        var s = ConversationState()
        s.messages = [
            ChatMessage(id: 1, role: "user", content: [.text("Compare our pricing.")]),
            ChatMessage(id: 2, role: "assistant", content: [.toolUse(id: "a", name: "message", input: ["text": .string("Looking now.")]),
                                                            .toolUse(id: "b", name: "message", input: ["to": .string("research"), "text": .string("Prices?")])]),
            ChatMessage(id: 3, role: "user", content: [.toolResult(toolUseId: "a", content: [], isError: false), .toolResult(toolUseId: "b", content: [], isError: false)]),
            ChatMessage(id: 4, role: "assistant", content: [.text("Asked research.")]),
            ChatMessage(id: 5, role: "user", content: [.text(header), .text("Team $18")]),
            ChatMessage(id: 6, role: "assistant", content: [.text("<sent_from session=\"s1\" kind=\"schedule\" title=\"Daily\">"), .text("Signups fell.")]),
        ]
        let items = s.transcript(actions: false)
        XCTAssertEqual(items.map(\.id), ["u1", "a", "b", "m4.0", "u5.a0", "m6"])
        guard case .text(_, "Looking now.") = items[1] else { return XCTFail("a message to the person reads as text") }
        guard case .message(_, let input) = items[2], input["to"]?.string == "research" else { return XCTFail("a message to an agent is a card") }
        guard case .fromAgent(_, "research", "c1", "Team $18") = items[4] else { return XCTFail("the agent's answer") }
        guard case .sentFrom(_, "s1", "schedule", "Daily", "Signups fell.") = items[5] else { return XCTFail("sent from a schedule") }
    }
}

final class RoomReplyTests: XCTestCase {
    func testDecodesReplyAndForward() throws {
        let json = #"{"id":3,"user_id":"u1","user":"ana","agent_id":null,"agent":null,"kind":"text","body":"","created_at":"2026-12-18T09:00:00Z","reply_to":{"id":1,"who":"minho","body":"On it."},"forwarded":{"from":"orchestrator","text":"Fixed.","at":"2026-12-18T08:00:00Z"}}"#
        let m = try JSONDecoder().decode(RoomMessage.self, from: Data(json.utf8))
        XCTAssertEqual(m.reply_to?.who, "minho")
        XCTAssertEqual(m.forwarded?.text, "Fixed.")
        let old = try JSONDecoder().decode(RoomMessage.self, from: Data(#"{"id":1,"user_id":null,"user":null,"body":"x","created_at":"t"}"#.utf8))
        XCTAssertNil(old.reply_to)
    }
}

final class ThreadTests: XCTestCase {
    func testCommands() {
        XCTAssertEqual(ChatCommand.matching("/"), [.new])
        XCTAssertEqual(ChatCommand.matching("/ne"), [.new])
        XCTAssertEqual(ChatCommand.matching("/new"), [.new])
        XCTAssertEqual(ChatCommand.matching("/new now"), [])
        XCTAssertEqual(ChatCommand.matching("hello"), [])
        XCTAssertEqual(ChatCommand.new.hint, "chat.cmd.new")
    }

    func testThreadPageAndFork() throws {
        let p = try JSONDecoder().decode(ThreadPage.self, from: Data(#"{"sessions":[{"id":"a","title":"","status":"idle","created_at":"t","forked":false}],"has_more":true}"#.utf8))
        XCTAssertEqual(p.sessions.first?.id, "a")
        XCTAssertTrue(p.has_more)
    }

    func testTranscriptAfter() {
        var s = ConversationState()
        s.messages = [ChatMessage(id: 1, role: "user", content: [.text("old")]), ChatMessage(id: 2, role: "assistant", content: [.text("old answer")]),
                      ChatMessage(id: 3, role: "user", content: [.text("new")])]
        XCTAssertEqual(s.transcript(actions: false, after: 2).map(\.id), ["u3"])
        XCTAssertEqual(s.transcript(actions: false).count, 3)
    }
}
