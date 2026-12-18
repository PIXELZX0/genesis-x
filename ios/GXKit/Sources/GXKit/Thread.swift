import Foundation

/// One session of a person's conversation with an agent (`GET /api/agents/{id}/thread`).
public struct ThreadSession: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let title: String
    public let status: String
    public let created_at: String
    public let forked: Bool?
}

/// A page of the conversation's sessions, oldest first; `has_more` when earlier ones are left.
public struct ThreadPage: Codable, Hashable, Sendable {
    public let sessions: [ThreadSession]
    public let has_more: Bool
}

/// The commands the message box knows. `/new` starts the next session of the conversation.
public enum ChatCommand: String, CaseIterable, Sendable {
    case new = "/new"

    public var hint: String { "chat.cmd.\(rawValue.dropFirst())" }

    /// The commands that what is typed could be the start of.
    public static func matching(_ text: String) -> [ChatCommand] {
        let s = text.trimmingCharacters(in: .whitespaces)
        guard s.hasPrefix("/"), !s.contains("\n"), !s.contains(" ") else { return [] }
        return allCases.filter { $0.rawValue.hasPrefix(s.lowercased()) }
    }
}
