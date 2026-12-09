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

    func testErrorText() {
        XCTAssertEqual(GXClient.error(400, Data(#"{"error":"enter your name"}"#.utf8)).message, "enter your name")
        XCTAssertEqual(GXClient.error(502, Data("bad gateway".utf8)).message, "bad gateway")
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
        XCTAssertEqual(c.apply(["type": "approval"]), .reload)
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
}
