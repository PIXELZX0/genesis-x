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

extension ChatMessage {
    /// The reply quote and forwarded messages in front of this message.
    public var framing: [Framing] { content.compactMap { $0.text.flatMap(Framing.parse) } }

    /// The words someone wrote, without the framing blocks.
    public var ownTexts: [String] {
        content.compactMap(\.text).filter { Framing.parse($0) == nil && !Framing.isSessionStart($0) }
    }
}
