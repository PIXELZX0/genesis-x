import Foundation

/// One question of an `ask_user` call: what the agent asks the person, and the options.
public struct AskedQuestion: Hashable, Sendable {
    public struct Option: Hashable, Sendable {
        public let label: String
        public let description: String?
    }

    public let question: String
    public let options: [Option]
    /// Whether several options may be picked.
    public let multiple: Bool

    /// The questions of a call, from its input.
    public static func all(in input: [String: JSONValue]) -> [AskedQuestion] {
        (input["questions"]?.array ?? []).compactMap { q in
            guard let question = q["question"]?.string, let options = q["options"]?.array else { return nil }
            return AskedQuestion(
                question: question,
                options: options.compactMap { o in
                    o["label"]?.string.map { Option(label: $0, description: o["description"]?.string) }
                },
                multiple: q["multiple"]?.bool ?? false
            )
        }
    }
}

/// What a person picks or writes for one question, and how it is sent.
public struct AnswerDraft: Hashable, Sendable, Encodable {
    public private(set) var selected: [String] = []
    /// They answer in their own words: `text`.
    public private(set) var other = false
    public var text = ""

    public init() {}

    var words: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// Whether the question has an answer.
    public var given: Bool { !selected.isEmpty || (other && !words.isEmpty) }

    /// Picks an option: another one too when the question allows several, else this one
    /// instead.
    public mutating func pick(_ label: String, multiple: Bool) {
        if !multiple {
            selected = [label]
            other = false
        } else if let i = selected.firstIndex(of: label) {
            selected.remove(at: i)
        } else {
            selected.append(label)
        }
    }

    /// Answers in one's own words: besides the options when several may be picked, else
    /// instead of one.
    public mutating func pickOther(multiple: Bool) {
        if multiple {
            other.toggle()
        } else {
            other = true
            selected = []
        }
    }

    enum CodingKeys: String, CodingKey { case selected, text }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(selected, forKey: .selected)
        if other && !words.isEmpty { try c.encode(words, forKey: .text) }
    }
}

/// How a person answers what waits: a call, or an agent's questions.
public enum ApprovalReply: Hashable, Sendable {
    case approve, deny
    case answers([AnswerDraft])
}

extension GXClient {
    /// Sends the answer to a call or to an agent's questions; its run goes on once
    /// nothing else waits.
    public func answer(_ a: Approval, _ reply: ApprovalReply) async throws {
        struct Decision: Encodable { let approve: Bool }
        struct Answers: Encodable { let answers: [AnswerDraft] }
        switch reply {
        case .approve: let _: JSONValue = try await post("/api/approvals/\(a.id)", Decision(approve: true))
        case .deny: let _: JSONValue = try await post("/api/approvals/\(a.id)", Decision(approve: false))
        case .answers(let drafts): let _: JSONValue = try await post("/api/approvals/\(a.id)/answer", Answers(answers: drafts))
        }
    }
}
