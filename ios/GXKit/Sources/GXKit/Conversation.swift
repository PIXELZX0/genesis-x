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
    /// Reasoning of the assistant turn being written, as the model shows it.
    public var thinking: String = ""
    public var live: [String: LiveTool] = [:]
    public var error: String?
    public var compactions: [Compaction] = []
    public var compacting = false
    /// The model a run fell back to, while it runs.
    public var fallback: String?
    public var inbox: [SteerItem] = []
    /// The agent's plan, kept current by `plan` events.
    public var plan: Plan?
    /// What filled the model's context on the latest request, kept current by `context` events.
    public var context: ContextBreakdown?
    private var seq = 0

    public init() {}

    public var busy: Bool { status == "running" || status == "queued" }

    /// What an event asks of the screen besides the state change.
    public enum Effect: Equatable, Sendable {
        case none
        /// Fetch the session again (approvals, subagents, end of a run, missed events).
        case reload
        /// The agent made or changed this artifact: fetch the session's artifacts and show it.
        case artifact(ID)
    }

    /// Takes in a freshly fetched session.
    public mutating func load(_ s: SessionDetail) {
        messages = s.messages
        compactions = s.compactions ?? []
        status = s.status
        error = s.error
        inbox = s.inbox ?? []
        plan = s.plan
        context = s.context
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
        case "thinking_delta":
            thinking += ev["text"]?.string ?? ""
        case "message":
            if let m = try? ev["message"]?.decode(ChatMessage.self) {
                if !messages.contains(where: { $0.id == m.id }) { messages.append(m) }
                if !m.isUser {
                    streaming = ""
                    thinking = ""
                }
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
        case "plan":
            if let p = try? ev["plan"]?.decode(Plan.self) { plan = p }
        case "artifact":
            if let id = ev["artifact"]?["id"]?.string { return .artifact(id) }
        case "delegate", "approval", "approval_decided":
            return .reload
        case "retry":
            // The streamed turn failed: drop what it showed before it is tried again.
            streaming = ""
            thinking = ""
            live = live.filter { $0.value.input != nil || $0.value.result != nil }
        case "model_fallback":
            fallback = ev["to"]?.string
        case "compacting":
            compacting = true
        case "context":
            if let c = try? ev["context"]?.decode(ContextBreakdown.self) { context = c }
        case "compaction":
            compacting = false
            if let c = try? ev["compaction"]?.decode(Compaction.self), !compactions.contains(where: { $0.id == c.id }) { compactions.append(c) }
        case "error":
            error = ev["message"]?.string
        case "done", "resync":
            streaming = ""
            thinking = ""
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
                if case .toolResult(let id, let content, let err) = b, !Self.isStillWorking(content) { m[id] = (content, err) }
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

    /// What the chat shows, in order: the agent's thinking and tool calls folded into one
    /// group per run of steps, like Claude does. Text between two steps goes inside the
    /// group; the answer after the last step stays out. A port of `Transcript` in
    /// web/src/pages/Chat.tsx. `actions` places the per-turn copy and fork row.
    /// An artifact call that makes a version (not one that only reads it); while its
    /// input streams, it is one too.
    public static func isArtifactCall(_ name: String, _ input: [String: JSONValue]?) -> Bool {
        name == "artifact" && input?["action"]?.string != "view"
    }

    /// A `message` call to whoever the agent talks with in the session (no `to`) that went
    /// through: the chat shows it as what the agent says.
    static func isSaid(_ id: String, _ input: [String: JSONValue], results: [String: (content: [ToolResultPart], isError: Bool)], live: [String: LiveTool]) -> Bool {
        guard input["to"]?.string == nil, input["action"]?.string != "list", input["text"]?.string != nil else { return false }
        guard let isError = results[id]?.isError ?? live[id]?.result?.isError else { return false }
        return !isError
    }

    /// Whether a `delegate_task` call was answered while its subagent goes on. The subagent's
    /// result later takes this one's place.
    public static func isStillWorking(_ content: [ToolResultPart]) -> Bool {
        content.first?.text?.hasPrefix("This subagent is still working.") ?? false
    }

    /// `after`: leave out messages up to this id (what a fork copied, shown where it was first said).
    public func transcript(actions: Bool, after: Int? = nil) -> [TranscriptItem] {
        enum Node {
            case step(Step)
            case text(String, String)
            case other(TranscriptItem)
        }
        let results = self.results
        let blank = { (s: String) in s.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        var nodes: [Node] = []
        for (i, m) in messages.enumerated() {
            if let after, m.id <= after { continue }
            for c in compactions where c.through_message_id == m.id { nodes.append(.other(.compaction(c))) }
            if m.isUser {
                // Messages other agents wrote come out of the person's.
                let (agents, rest) = m.fromAgents
                for (k, a) in agents.enumerated() { nodes.append(.other(.fromAgent(id: "u\(m.id).a\(k)", from: a.from, conversation: a.conversation, text: a.text))) }
                if rest.hasWords { nodes.append(.other(.user(rest))) }
            } else if let s = m.sentFrom {
                nodes.append(.other(.sentFrom(id: "m\(m.id)", session: s.session, kind: s.kind, title: s.title, text: s.text)))
            } else {
                for (k, b) in m.content.enumerated() {
                    let key = "m\(m.id).\(k)"
                    if let th = b.thought {
                        if !blank(th) { nodes.append(.step(.thinking(id: key, text: th))) }
                        continue
                    }
                    switch b {
                    case .text(let s) where !blank(s):
                        nodes.append(.text(key, s))
                    case .toolUse(let id, let name, let input) where name == "delegate_task":
                        nodes.append(.other(.delegate(id: id, input: input)))
                    case .toolUse(let id, let name, let input) where Self.isArtifactCall(name, input) && !(results[id]?.isError ?? live[id]?.result?.isError ?? false):
                        nodes.append(.other(.artifact(id: id, input: input)))
                    case .toolUse(let id, let name, let input) where name == "message" && Self.isSaid(id, input, results: results, live: live):
                        // Written to whoever the agent talks with here: it reads as what the agent says.
                        nodes.append(.other(.text(id: id, text: input["text"]?.string ?? "")))
                    case .toolUse(let id, let name, let input) where name == "message" && input["to"]?.string != nil && input["action"]?.string != "list"
                        && !(results[id]?.isError ?? live[id]?.result?.isError ?? true):
                        nodes.append(.other(.message(id: id, input: input)))
                    case .toolUse(let id, let name, let input) where (name == "send_file" || name == "speak") && !(results[id]?.isError ?? live[id]?.result?.isError ?? false):
                        nodes.append(.other(.sentFiles(id: id, input: input)))
                    case .toolUse(let id, let name, let input):
                        nodes.append(.step(.tool(id: id, name: name, input: input)))
                    default:
                        break
                    }
                }
            }
            if actions, turnEnd(i), !(busy && i == messages.count - 1) { nodes.append(.other(.actions(index: i, message: m))) }
        }
        // What the model is producing right now.
        if !blank(thinking) { nodes.append(.step(.thinking(id: "live-thinking", text: thinking))) }
        if !streaming.isEmpty { nodes.append(.text("live-text", streaming)) }
        for p in pendingTools {
            if Self.isArtifactCall(p.tool.name, p.tool.input), !(p.tool.result?.isError ?? false) {
                nodes.append(.other(.artifact(id: p.id, input: p.tool.input ?? [:])))
            } else {
                nodes.append(.step(.tool(id: p.id, name: p.tool.name, input: p.tool.input ?? [:])))
            }
        }

        var out: [TranscriptItem] = []
        var group: [Step] = []
        var held: [Step] = []
        func flush() {
            if let first = group.first { out.append(.steps(id: "g" + first.id, steps: group, active: false)) }
            for case .text(let id, let text) in held { out.append(.text(id: id, text: text)) }
            group = []
            held = []
        }
        for n in nodes {
            switch n {
            case .step(let s):
                group += held + [s]
                held = []
            case .text(let id, let text):
                if group.isEmpty { out.append(.text(id: id, text: text)) } else { held.append(.text(id: id, text: text)) }
            case .other(let item):
                flush()
                out.append(item)
            }
        }
        flush()
        // The group still being worked on: the last one, with no message from a person after it.
        if busy, let g = out.lastIndex(where: { if case .steps = $0 { return true } else { return false } }),
           !out[g...].contains(where: { if case .user = $0 { return true } else { return false } }),
           case .steps(let id, let steps, _) = out[g] {
            out[g] = .steps(id: id, steps: steps, active: true)
        }
        return out
    }
}

/// One step of the agent's work, shown folded together with its neighbours.
public enum Step: Identifiable, Hashable, Sendable {
    case thinking(id: String, text: String)
    /// What the agent said between two steps.
    case text(id: String, text: String)
    case tool(id: String, name: String, input: [String: JSONValue])

    public var id: String {
        switch self {
        case .thinking(let id, _), .text(let id, _), .tool(let id, _, _): return id
        }
    }
}

/// One row of the chat.
public enum TranscriptItem: Identifiable, Hashable, Sendable {
    case compaction(Compaction)
    case user(ChatMessage)
    /// Copy and fork, after the message that ends a turn.
    case actions(index: Int, message: ChatMessage)
    case text(id: String, text: String)
    case delegate(id: String, input: [String: JSONValue])
    case sentFiles(id: String, input: [String: JSONValue])
    /// An `artifact` call: the card that opens what it made.
    case artifact(id: String, input: [String: JSONValue])
    /// A run of thinking and tool calls; `active` while the agent is still on it.
    case steps(id: String, steps: [Step], active: Bool)
    /// A `message` call to another agent or another session.
    case message(id: String, input: [String: JSONValue])
    /// A message another agent wrote to this one.
    case fromAgent(id: String, from: String, conversation: String, text: String)
    /// What the agent sent here from another of its sessions.
    case sentFrom(id: String, session: String, kind: String, title: String, text: String)

    public var id: String {
        switch self {
        case .compaction(let c): return "c\(c.id)"
        case .user(let m): return "u\(m.id)"
        case .actions(_, let m): return "a\(m.id)"
        case .text(let id, _), .delegate(let id, _), .sentFiles(let id, _), .artifact(let id, _), .steps(let id, _, _), .message(let id, _): return id
        case .fromAgent(let id, _, _, _), .sentFrom(let id, _, _, _, _): return id
        }
    }
}

extension Block {
    /// The visible text of a provider's reasoning block (Anthropic thinking, OpenAI
    /// reasoning summaries, Bedrock reasoning): nil when the block is not one, empty when
    /// the provider hides the text.
    public var thought: String? {
        guard case .other(let v) = self, v["type"]?.string == "opaque", let r = v["raw"] else { return nil }
        switch r["type"]?.string {
        case "thinking": return r["thinking"]?.string ?? ""
        case "redacted_thinking": return ""
        case "reasoning": return (r["summary"]?.array ?? []).compactMap { $0["text"]?.string }.joined(separator: "\n\n")
        default:
            if r["kind"]?.string == "reasoning" || r["reasoningContent"] != nil {
                return r["reasoningContent"]?["reasoningText"]?["text"]?.string ?? r["text"]?.string ?? ""
            }
            return nil
        }
    }
}
