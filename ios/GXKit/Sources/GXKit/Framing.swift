import Foundation

/// What the server puts in front of a message: the message it replies to, or a message
/// forwarded from elsewhere. Each is a text block of its own, and the app shows it as a
/// quote instead of the tags.
public enum Framing: Hashable, Sendable {
    case reply(message: Int, from: String, text: String)
    case forwarded(from: String, at: String, text: String)

    /// The framing a text block is, or nil when it is words someone wrote.
    public static func parse(_ text: String) -> Framing? {
        if let (attrs, body) = block(text, tag: "reply_to"),
           let id = attrs["message"].flatMap(Int.init), let from = attrs["from"] {
            return .reply(message: id, from: from, text: body)
        }
        if let (attrs, body) = block(text, tag: "forwarded"), let from = attrs["from"] {
            return .forwarded(from: from, at: attrs["at"] ?? "", text: body)
        }
        return nil
    }

    public var from: String {
        switch self {
        case .reply(_, let f, _), .forwarded(let f, _, _): return f
        }
    }

    public var text: String {
        switch self {
        case .reply(_, _, let t), .forwarded(_, _, let t): return t
        }
    }

    /// What the agent is told when `/new` starts a session (greet the person): the app
    /// never shows it.
    public static func isSessionStart(_ text: String) -> Bool { text.hasPrefix("<session_start>") }

    /// `<tag a="…" b="…">\n body \n</tag>`, the whole text and nothing else.
    private static func block(_ s: String, tag: String) -> ([String: String], String)? {
        let s = s.trimmingCharacters(in: .whitespacesAndNewlines)
        guard s.hasPrefix("<\(tag) "), s.hasSuffix("</\(tag)>"),
              let headEnd = s.range(of: ">\n") else { return nil }
        let head = s[s.index(s.startIndex, offsetBy: tag.count + 2)..<headEnd.lowerBound]
        let closing = s.index(s.endIndex, offsetBy: -(tag.count + 3))
        guard headEnd.upperBound <= closing else { return nil }
        var body = String(s[headEnd.upperBound..<closing])
        if body.hasSuffix("\n") { body.removeLast() }
        var attrs: [String: String] = [:]
        var rest = Substring(head)
        while let eq = rest.range(of: "=\"") {
            let key = rest[..<eq.lowerBound].trimmingCharacters(in: .whitespaces)
            let after = rest[eq.upperBound...]
            guard let close = after.firstIndex(of: "\"") else { break }
            attrs[key] = String(after[..<close])
            rest = after[after.index(after: close)...]
        }
        return (attrs, body)
    }
}

/// Who wrote a message, as the server puts it in front of it (the `message` tool):
/// another agent, or the agent itself from another of its sessions. The header is a text
/// block of its own; the message's text is the block after it.
public enum Sender: Hashable, Sendable {
    case agent(from: String, conversation: String, hops: Int)
    case sent(session: String, kind: String, title: String)

    public static func parse(_ text: String) -> Sender? {
        if let a = head(text, tag: "agent_message"), let from = a["from"], let conv = a["conversation"] {
            return .agent(from: from, conversation: conv, hops: a["hops"].flatMap(Int.init) ?? 0)
        }
        if let a = head(text, tag: "sent_from"), let session = a["session"] {
            return .sent(session: session, kind: a["kind"] ?? "", title: a["title"] ?? "")
        }
        return nil
    }

    /// `<tag a="…" b="…">`, the whole text and nothing else.
    private static func head(_ s: String, tag: String) -> [String: String]? {
        guard s.hasPrefix("<\(tag) "), s.hasSuffix(">"), !s.contains("\n") else { return nil }
        var attrs: [String: String] = [:]
        var rest = s.dropFirst(tag.count + 2).dropLast()
        while let eq = rest.range(of: "=\"") {
            let key = rest[..<eq.lowerBound].trimmingCharacters(in: .whitespaces)
            let after = rest[eq.upperBound...]
            guard let close = after.firstIndex(of: "\"") else { break }
            attrs[key] = String(after[..<close])
            rest = after[after.index(after: close)...]
        }
        return attrs
    }
}

/// A message another agent wrote, inside a user message.
public struct AgentWrote: Hashable, Sendable {
    public let from: String
    public let conversation: String
    public let text: String
}

extension ChatMessage {
    /// The messages other agents wrote in this user message (each a header and the text
    /// after it), and the rest of it: what a person wrote.
    public var fromAgents: (agents: [AgentWrote], rest: ChatMessage) {
        var agents: [AgentWrote] = []
        var rest: [Block] = []
        var i = 0
        while i < content.count {
            if let t = content[i].text, case .agent(let from, let conv, _) = Sender.parse(t) {
                var text = ""
                if i + 1 < content.count, let next = content[i + 1].text, Sender.parse(next) == nil {
                    text = next
                    i += 1
                }
                agents.append(AgentWrote(from: from, conversation: conv, text: text))
            } else {
                rest.append(content[i])
            }
            i += 1
        }
        return (agents, ChatMessage(id: id, role: role, content: rest))
    }

    /// What the agent sent here from another of its sessions, when this is that.
    public var sentFrom: (session: String, kind: String, title: String, text: String)? {
        for b in content {
            if let t = b.text, case .sent(let session, let kind, let title) = Sender.parse(t) {
                let text = content.compactMap(\.text).filter { Sender.parse($0) == nil }.joined(separator: "\n\n")
                return (session, kind, title, text)
            }
        }
        return nil
    }

    /// The reply quote and forwarded messages in front of this message.
    public var framing: [Framing] { content.compactMap { $0.text.flatMap(Framing.parse) } }

    /// The words someone wrote, without the framing blocks.
    public var ownTexts: [String] {
        content.compactMap(\.text).filter { Framing.parse($0) == nil && Sender.parse($0) == nil && !Framing.isSessionStart($0) }
    }
}
