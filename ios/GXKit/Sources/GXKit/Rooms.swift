import Foundation

/// Chat between people (servers from 0.4.0): a direct chat between two members, a
/// group chat, or a team's chat. A port of web/src/rooms.ts.
public struct RoomMember: Codable, Hashable, Sendable, Identifiable {
    public let user_id: ID
    public let name: String
    /// The role on the team, for a team's chat; empty otherwise.
    public let role: String
    public var id: ID { user_id }
}

public struct RoomMessage: Codable, Hashable, Sendable, Identifiable {
    public let id: Int
    public let user_id: ID?
    public let user: String?
    /// Set on an agent's message.
    public let agent_id: ID?
    public let agent: String?
    public let body: String
    public let created_at: String
    /// The message in this chat it answers, and how that one starts.
    public let reply_to: Reply?
    /// A copy of a message forwarded from elsewhere; the body is the forwarder's own note.
    public let forwarded: Forwarded?

    public struct Reply: Codable, Hashable, Sendable {
        public let id: Int
        public let who: String?
        public let body: String?
    }

    public struct Forwarded: Codable, Hashable, Sendable {
        public let from: String
        public let text: String
    }

    public init(id: Int, user_id: ID?, user: String?, agent_id: ID? = nil, agent: String? = nil, body: String, created_at: String, reply_to: Reply? = nil, forwarded: Forwarded? = nil) {
        self.id = id
        self.user_id = user_id
        self.user = user
        self.agent_id = agent_id
        self.agent = agent
        self.body = body
        self.created_at = created_at
        self.reply_to = reply_to
        self.forwarded = forwarded
    }
}

/// A row of `GET /api/orgs/{org}/rooms`.
public struct Room: Codable, Hashable, Sendable, Identifiable {
    public struct Last: Codable, Hashable, Sendable {
        public let body: String
        public let user_id: ID?
        public let user: String?
        public let created_at: String
    }

    public let id: ID
    /// `direct`, `group` or `team`.
    public let kind: String
    public let name: String
    /// What the room is called for you: its name, else the other people.
    public let title: String
    public let team_id: ID?
    public let created_at: String
    public let members: [RoomMember]
    public let unread: Int
    public let last: Last?

    public var isTeam: Bool { kind == "team" }

    /// The list's second line: the last message, with who wrote it where that helps.
    public func preview(me: ID) -> String {
        guard let l = last else { return isTeam ? L.t("rooms.teamEmpty") : L.t("rooms.empty") }
        let who: String? = l.user_id == me ? L.t("rooms.you") : kind == "direct" ? nil : l.user
        return who.map { "\($0): \(l.body)" } ?? l.body
    }
}

/// `GET /api/rooms/{id}`: the room and a page of messages, oldest first.
public struct RoomDetail: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let kind: String
    public let name: String
    public let title: String
    public let team_id: ID?
    public let members: [RoomMember]
    public let last_read_id: Int
    public var messages: [RoomMessage]
    public let has_more: Bool

    public var isTeam: Bool { kind == "team" }
}

/// One event of `GET /api/orgs/{org}/rooms/events`.
public enum RoomEvent: Sendable, Equatable {
    /// A new message in a room.
    case message(room: ID, RoomMessage)
    /// The caller read a room elsewhere.
    case read(room: ID)
    /// A room changed (renamed, people joined or left).
    case room(ID)
    /// Events were missed: fetch everything again.
    case resync

    public init?(_ v: JSONValue) {
        switch v["type"]?.string {
        case "message":
            guard let r = v["room_id"]?.string, let m = try? v["message"]?.decode(RoomMessage.self) else { return nil }
            self = .message(room: r, m)
        case "read":
            guard let r = v["room_id"]?.string else { return nil }
            self = .read(room: r)
        case "room":
            guard let r = v["room_id"]?.string else { return nil }
            self = .room(r)
        case "resync":
            self = .resync
        default:
            return nil
        }
    }

    public var roomId: ID? {
        switch self {
        case .message(let r, _), .read(let r), .room(let r): return r
        case .resync: return nil
        }
    }
}
