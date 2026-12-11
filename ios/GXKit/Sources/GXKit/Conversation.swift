import Foundation

/// A tool call as the session's event stream reports it, before (or besides) the
/// stored messages.
public struct LiveTool: Hashable, Sendable {
    public struct Result: Hashable, Sendable {
        public let text: String
        public let images: [ImageData]
        /// Files the agent sent (`send_file`).
        public var files: [FileRef] = []
        public let isError: Bool
        public let durationMs: Int?
    }

    public var name: String = ""
    public var input: [String: JSONValue]?
    public var vm: String?
    public var result: Result?
    /// Order of first sight, so live calls show in the order they started.
    public var seq: Int = 0
}

/// What the chat screen shows for one session: the stored conversation plus what the
/// `/api/sessions/{id}/events` WebSocket streams on top of it. A port of the state
/// in web/src/pages/Chat.tsx, kept free of UI so it can be tested.
public struct ConversationState: Sendable {
    public var messages: [ChatMessage] = []
    public var status: String = "idle"
    /// Text of the assistant turn being written.
    public var streaming: String = ""
    public var live: [String: LiveTool] = [:]
    public var error: String?
    public var compactions: [Compaction] = []
    public var compacting = false
    /// The model a run fell back to, while it runs.
    public var fallback: String?
    public var inbox: [SteerItem] = []
    private var seq = 0

    public init() {}

    public var busy: Bool { status == "running" || status == "queued" }

    /// What an event asks of the screen besides the state change.
    public enum Effect: Equatable, Sendable {
        case none
        /// Fetch the session again (approvals, subagents, end of a run, missed events).
        case reload
    }

    /// Takes in a freshly fetched session.
    public mutating func load(_ s: SessionDetail) {
        messages = s.messages
        compactions = s.compactions ?? []
        status = s.status
        error = s.error
        inbox = s.inbox ?? []
        for c in s.tool_calls ?? [] {
            var l = live[c.id] ?? newTool()
            l.vm = c.vm ?? l.vm
            live[c.id] = l
        }
    }

    private mutating func newTool() -> LiveTool {
        seq += 1
        var t = LiveTool()
        t.seq = seq
        return t
    }

    /// Applies one event from the stream.
    @discardableResult
    public mutating func apply(_ ev: JSONValue) -> Effect {
        switch ev["type"]?.string {
        case "status":
            status = ev["status"]?.string ?? status
            if busy { error = nil }
        case "text_delta":
            streaming += ev["text"]?.string ?? ""
        case "message":
            if let m = try? ev["message"]?.decode(ChatMessage.self) {
                if !messages.contains(where: { $0.id == m.id }) { messages.append(m) }
                if !m.isUser { streaming = "" }
            }
        case "tool_start":
            guard let id = ev["id"]?.string else { break }
            var l = live[id] ?? newTool()
            l.name = ev["name"]?.string ?? l.name
            live[id] = l
        case "tool_call":
            guard let id = ev["id"]?.string else { break }
            var l = live[id] ?? newTool()
            l.name = ev["name"]?.string ?? l.name
            l.input = ev["input"]?.object
            l.vm = ev["vm"]?.string
            live[id] = l
        case "tool_result":
            guard let id = ev["id"]?.string else { break }
            var l = live[id] ?? newTool()
            let images = (try? ev["images"]?.decode([ImageData].self)) ?? []
            let files = ((try? ev["files"]?.decode([ToolResultPart].self)) ?? []).compactMap(\.file)
            l.result = .init(text: ev["text"]?.string ?? "", images: images, files: files, isError: ev["is_error"]?.bool ?? false,
                             durationMs: ev["duration_ms"]?.number.map { Int($0) })
            live[id] = l
        case "steer":
            if let item = try? ev["item"]?.decode(SteerItem.self), !inbox.contains(where: { $0.id == item.id }) { inbox.append(item) }
        case "steer_delivered":
            let ids = Set((ev["ids"]?.array ?? []).compactMap { $0.number.map { Int($0) } })
            inbox.removeAll { ids.contains($0.id) }
        case "delegate", "approval", "approval_decided":
            return .reload
        case "retry":
            // The streamed turn failed: drop what it showed before it is tried again.
            streaming = ""
            live = live.filter { $0.value.input != nil || $0.value.result != nil }
        case "model_fallback":
            fallback = ev["to"]?.string
        case "compacting":
            compacting = true
        case "compaction":
            compacting = false
            if let c = try? ev["compaction"]?.decode(Compaction.self), !compactions.contains(where: { $0.id == c.id }) { compactions.append(c) }
        case "error":
            error = ev["message"]?.string
        case "done", "resync":
            streaming = ""
            compacting = false
            fallback = nil
            return .reload
        default:
            break
        }
        return .none
    }

    /// Results of tool calls, by call id, from the stored messages.
    public var results: [String: (content: [ToolResultPart], isError: Bool)] {
        var m: [String: (content: [ToolResultPart], isError: Bool)] = [:]
        for msg in messages {
            for b in msg.content {
                if case .toolResult(let id, let content, let err) = b { m[id] = (content, err) }
            }
        }
        return m
    }

    /// Calls the stream reported that no stored message has yet, oldest first.
    public var pendingTools: [(id: String, tool: LiveTool)] {
        var stored = Set<String>()
        for m in messages {
            for b in m.content {
                if case .toolUse(let id, _, _) = b { stored.insert(id) }
            }
        }
        return live.filter { !$0.value.name.isEmpty && !stored.contains($0.key) }
            .map { (id: $0.key, tool: $0.value) }
            .sorted { $0.tool.seq < $1.tool.seq }
    }

    /// Computers the session's tool calls ran on.
    public var usedVms: [String] {
        var seen: [String] = []
        for t in live.values.sorted(by: { $0.seq < $1.seq }) {
            if let v = t.vm, !seen.contains(v) { seen.append(v) }
        }
        return seen
    }

    /// Whether message `i` ends a turn: followed by nothing or by a user message with
    /// words. Used to place per-turn actions (copy, fork).
    public func turnEnd(_ i: Int) -> Bool {
        guard i < messages.count else { return false }
        let m = messages[i]
        if m.isUser && m.hasWords { return false }
        guard i + 1 < messages.count else { return true }
        let next = messages[i + 1]
        return next.isUser && next.hasWords
    }

    /// The assistant's text in the turn that ends at message `i`, for copying.
    public func turnText(_ i: Int) -> String {
        var start = i
        while start > 0 && !(messages[start - 1].isUser && messages[start - 1].hasWords) { start -= 1 }
        return messages[start...i].filter { !$0.isUser }
            .flatMap { $0.content.compactMap { $0.text?.trimmingCharacters(in: .whitespacesAndNewlines) } }
            .filter { !$0.isEmpty }
            .joined(separator: "\n\n")
    }
}
