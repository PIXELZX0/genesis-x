import Foundation

// Wire types for the Genesis X REST API. They mirror web/src/api.ts field for field,
// in the server's snake_case, so the two clients stay easy to compare. Fields the
// server may leave out are optional.

public typealias ID = String

public enum OrgRole: String, Codable, Sendable, CaseIterable {
    case owner, admin, member
}

public struct Me: Codable, Hashable, Sendable {
    public struct Org: Codable, Hashable, Sendable, Identifiable {
        public let id: ID
        public let name: String
        public let role: OrgRole
        public let teams: [Team]
        public var isAdmin: Bool { role == .owner || role == .admin }

        public init(id: ID, name: String, role: OrgRole, teams: [Team]) {
            self.id = id
            self.name = name
            self.role = role
            self.teams = teams
        }
    }

    public struct Team: Codable, Hashable, Sendable, Identifiable {
        public let id: ID
        public let name: String
        public let role: String
    }

    public let id: ID
    public let name: String
    public let email: String
    public let is_superadmin: Bool
    public let default_image: String?
    public let desktop_image: String?
    public let orgs: [Org]
}

public struct NamedRef: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let name: String
}

public struct Vm: Codable, Hashable, Sendable, Identifiable {
    public struct ToolCall: Codable, Hashable, Sendable {
        public let tool: String
        public let agent: String
        public let is_error: Bool
        public let at: String
        public let duration_ms: Int?
        public let session_id: String
        public let summary: String
    }

    public let id: ID
    public let org_id: ID
    public let team_id: ID?
    public let node_id: ID?
    public let node_name: String?
    public let name: String
    /// `host`: the whole node is this computer.
    public let kind: String?
    public let image: String?
    public let cpus: Double
    public let memory_mb: Int
    public let status: String
    public let error: String?
    public let created_by_name: String?
    public let created_by_agent: String?
    public let created_by_agent_name: String?
    public let created_at: String
    public let agents: [NamedRef]
    public let can_manage: Bool?
    public let recent_tool_calls: [ToolCall]?

    public var isHost: Bool { kind == "host" }
}

public struct Perms: Codable, Hashable, Sendable {
    /// No longer read by servers since agents always pick their computer; kept so the
    /// app sends back what it got.
    public var vm_select: Bool
    public var vm_create: Bool
    public var vm_destroy: Bool
    /// Add MCP servers to itself (and remove those it added).
    public var mcp_add: Bool
    /// Make schedules that run itself (and change those it made).
    public var schedules: Bool
    /// Save logins it signs up with (and passkeys sites make) to the vault.
    public var vault_save: Bool

    public init(vm_select: Bool = false, vm_create: Bool = false, vm_destroy: Bool = false, mcp_add: Bool = false, schedules: Bool = false, vault_save: Bool = false) {
        self.vm_select = vm_select
        self.vm_create = vm_create
        self.vm_destroy = vm_destroy
        self.mcp_add = mcp_add
        self.schedules = schedules
        self.vault_save = vault_save
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        vm_select = try c.decodeIfPresent(Bool.self, forKey: .vm_select) ?? false
        vm_create = try c.decodeIfPresent(Bool.self, forKey: .vm_create) ?? false
        vm_destroy = try c.decodeIfPresent(Bool.self, forKey: .vm_destroy) ?? false
        mcp_add = try c.decodeIfPresent(Bool.self, forKey: .mcp_add) ?? false
        schedules = try c.decodeIfPresent(Bool.self, forKey: .schedules) ?? false
        vault_save = try c.decodeIfPresent(Bool.self, forKey: .vault_save) ?? false
    }
}

public enum PolicyAction: String, Codable, Sendable, CaseIterable {
    case allow, ask, deny
}

public struct PolicyRule: Codable, Hashable, Sendable {
    public var tool: String
    public var pattern: String
    public var action: PolicyAction

    public init(tool: String, pattern: String, action: PolicyAction) {
        self.tool = tool
        self.pattern = pattern
        self.action = action
    }
}

public struct Fallback: Codable, Hashable, Sendable {
    public var credential_id: ID
    public var model: String

    public init(credential_id: ID, model: String) {
        self.credential_id = credential_id
        self.model = model
    }
}

public struct Delegation: Codable, Hashable, Sendable {
    public var agents: [ID]?
    public var max_turns: Int?
    public var session_tokens: Int?

    public init(agents: [ID]? = nil, max_turns: Int? = nil, session_tokens: Int? = nil) {
        self.agents = agents
        self.max_turns = max_turns
        self.session_tokens = session_tokens
    }
}

/// Per-agent harness settings; unset fields use the defaults. Encoded without nulls,
/// so saving sends only what is set.
public struct Harness: Codable, Hashable, Sendable {
    public var context_window: Int?
    public var compact_at: Double?
    /// Send the model long tool results compressed; nil means on.
    public var compress_results: Bool?
    public var policy: [PolicyRule]?
    public var policy_default: PolicyAction?
    public var approval_timeout_mins: Int?
    public var unattended: String?
    public var fallbacks: [Fallback]?
    public var max_turns: Int?
    public var session_tokens: Int?
    public var daily_tokens: Int?
    public var skills: [String]?
    public var skill_writes: String?
    public var delegation: Delegation?
    public var memory_review: String?
    /// Turn hard sessions into skills once they go quiet (servers from 0.9.0).
    public var skill_review: Bool?
    public var cache_ttl: String?

    public init() {}
}

public struct Agent: Codable, Hashable, Sendable, Identifiable {
    public struct AgentVm: Codable, Hashable, Sendable, Identifiable {
        public let id: ID
        public let name: String
        public let status: String
        public let is_default: Bool
        public let node: String?
    }

    public struct ProviderRef: Codable, Hashable, Sendable {
        public let name: String
        public let kind: String
    }

    public struct MailRef: Codable, Hashable, Sendable {
        public let name: String
        public let from_address: String
    }

    public struct HarnessDefaults: Codable, Hashable, Sendable {
        public let context_window: Int
        /// "provider" when the provider's model list reports the window, "guess" otherwise.
        public let context_window_source: String?
        public let max_output: Int?
        public let compact_at: Double
        public let max_turns: Int
    }

    /// Today has input and output; the week has input and cache reads and writes.
    public struct Usage: Codable, Hashable, Sendable {
        public let input_tokens: Int
        public let output_tokens: Int?
        public let cache_read_tokens: Int?
        public let cache_write_tokens: Int?
    }

    public let id: ID
    public let org_id: ID
    public let team_id: ID?
    public let name: String
    public let description: String
    public let system_prompt: String
    public let credential_id: ID?
    public let model: String
    public let effort: String?
    public let tools: [String]
    public let permissions: Perms
    public let created_by: String?
    public let created_at: String
    public let vms: [AgentVm]
    public let provider: ProviderRef?
    public let mail_server_id: ID?
    public let mail_server: MailRef?
    public let last_active: String?
    public let status: String
    public let can_manage: Bool?
    public let harness: Harness?
    public let harness_defaults: HarnessDefaults?
    public let usage_today: Usage?
    public let usage_week: Usage?
    /// What it looks like, one of the app's `Characters`. Older servers leave it out.
    public let character: String?
    /// `#rrggbb`; nil is the character's own color.
    public let character_color: String?

    public var defaultVm: AgentVm? { vms.first(where: \.is_default) ?? vms.first }
}

public struct Approval: Codable, Hashable, Sendable, Identifiable {
    public struct SessionRef: Codable, Hashable, Sendable {
        public let id: ID
        public let kind: String
        public let title: String
        public let started_by: String?
    }

    public let id: ID
    public let agent: NamedRef
    public let session: SessionRef
    public let tool_call_id: String
    public let tool: String
    public let input: [String: JSONValue]
    public let rule: String
    public let status: String
    public let note: String?
    public let decided_by: String?
    public let decided_at: String?
    public let created_at: String
    public let expires_at: String
    public let can_decide: Bool
    /// `tool`, or a request for a person to act: `secret` (request_secret) or
    /// `takeover` (request_takeover). Older servers leave it out.
    public let kind: String?

    /// A secret or the screen, answered in the web panel rather than approved.
    public var asksPerson: Bool { kind == "secret" || kind == "takeover" }
}

public struct Compaction: Codable, Hashable, Sendable, Identifiable {
    public let id: Int
    public let through_message_id: Int
    public let summary: String
    public let tokens_before: Int
    public let tokens_after: Int
    public let fallback: Bool
    public let created_at: String?
}

public struct ToolResultPart: Codable, Hashable, Sendable {
    public let type: String
    public let text: String?
    public let media_type: String?
    public let data: String?
    /// A `file` part (a file the agent sent with `send_file`): its attachment id, name
    /// and size.
    public let id: String?
    public let name: String?
    public let size: Int?

    // The app builds parts for live tool results; a memberwise init is internal to GXKit.
    public init(type: String, text: String?, media_type: String?, data: String?, id: String? = nil, name: String? = nil, size: Int? = nil) {
        self.type = type
        self.text = text
        self.media_type = media_type
        self.data = data
        self.id = id
        self.name = name
        self.size = size
    }

    /// The file a `file` part offers for download.
    public var file: FileRef? {
        guard type == "file", let id, let name else { return nil }
        return FileRef(id: id, name: name, media_type: media_type ?? "application/octet-stream", size: size ?? 0)
    }
}

/// A file a person attached to a message: kept by the server, and copied onto the
/// agent's computer at `path` (or not, with `error` saying why).
public struct FileRef: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let media_type: String
    public let size: Int
    public let path: String?
    public let computer: String?
    public let error: String?

    public init(id: String, name: String, media_type: String, size: Int, path: String? = nil, computer: String? = nil, error: String? = nil) {
        self.id = id
        self.name = name
        self.media_type = media_type
        self.size = size
        self.path = path
        self.computer = computer
        self.error = error
    }
}

/// `GET /api/system/files`: how large chat files may be.
public struct FileLimits: Codable, Sendable, Hashable {
    public let max_attachment_mb: Int
    public let max_attachment_bytes: Int64
    public let default_mb: Int
    public let limit_mb: Int
    public let max_per_message: Int
}

/// What `POST /api/sessions/{id}/attachments` returns.
public struct Uploaded: Codable, Hashable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let media_type: String
    public let size: Int
}

/// One block of a message's content.
public enum Block: Codable, Hashable, Sendable {
    case text(String)
    case image(mediaType: String, data: String)
    case file(FileRef)
    case toolUse(id: String, name: String, input: [String: JSONValue])
    case toolResult(toolUseId: String, content: [ToolResultPart], isError: Bool)
    case other(JSONValue)

    enum K: String, CodingKey {
        case type, text, media_type, data, id, name, input, tool_use_id, content, is_error
        case size, path, computer, error
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        switch try c.decodeIfPresent(String.self, forKey: .type) {
        case "text":
            self = .text(try c.decodeIfPresent(String.self, forKey: .text) ?? "")
        case "image":
            self = .image(mediaType: try c.decode(String.self, forKey: .media_type), data: try c.decode(String.self, forKey: .data))
        case "file":
            self = .file(try FileRef(from: decoder))
        case "tool_use":
            self = .toolUse(id: try c.decode(String.self, forKey: .id), name: try c.decode(String.self, forKey: .name),
                            input: (try? c.decodeIfPresent([String: JSONValue].self, forKey: .input)) ?? [:])
        case "tool_result":
            // Older results store plain text instead of parts.
            let parts: [ToolResultPart]
            if let p = try? c.decode([ToolResultPart].self, forKey: .content) {
                parts = p
            } else if let s = try? c.decode(String.self, forKey: .content) {
                parts = [ToolResultPart(type: "text", text: s, media_type: nil, data: nil)]
            } else {
                parts = []
            }
            self = .toolResult(toolUseId: try c.decode(String.self, forKey: .tool_use_id), content: parts,
                               isError: (try? c.decodeIfPresent(Bool.self, forKey: .is_error)) ?? false)
        default:
            self = .other(try JSONValue(from: decoder))
        }
    }

    public func encode(to encoder: Encoder) throws {
        // An unknown block is written back as it came. It must not open a keyed container
        // first: on Linux that empty container is what gets written.
        if case .other(let v) = self { return try v.encode(to: encoder) }
        var c = encoder.container(keyedBy: K.self)
        switch self {
        case .text(let t):
            try c.encode("text", forKey: .type)
            try c.encode(t, forKey: .text)
        case .image(let m, let d):
            try c.encode("image", forKey: .type)
            try c.encode(m, forKey: .media_type)
            try c.encode(d, forKey: .data)
        case .toolUse(let id, let name, let input):
            try c.encode("tool_use", forKey: .type)
            try c.encode(id, forKey: .id)
            try c.encode(name, forKey: .name)
            try c.encode(input, forKey: .input)
        case .toolResult(let id, let content, let err):
            try c.encode("tool_result", forKey: .type)
            try c.encode(id, forKey: .tool_use_id)
            try c.encode(content, forKey: .content)
            try c.encode(err, forKey: .is_error)
        case .file(let f):
            try c.encode("file", forKey: .type)
            try c.encode(f.id, forKey: .id)
            try c.encode(f.name, forKey: .name)
            try c.encode(f.media_type, forKey: .media_type)
            try c.encode(f.size, forKey: .size)
            try c.encodeIfPresent(f.path, forKey: .path)
            try c.encodeIfPresent(f.computer, forKey: .computer)
            try c.encodeIfPresent(f.error, forKey: .error)
        case .other:
            break
        }
    }

    public var text: String? {
        if case .text(let t) = self { return t }
        return nil
    }

    public var file: FileRef? {
        if case .file(let f) = self { return f }
        return nil
    }
}

public struct ChatMessage: Codable, Hashable, Sendable, Identifiable {
    public let id: Int
    public let role: String
    public let content: [Block]

    public init(id: Int, role: String, content: [Block]) {
        self.id = id
        self.role = role
        self.content = content
    }

    public var isUser: Bool { role == "user" }
    /// Text, images and files: what a person wrote or the agent said, not tool traffic.
    public var hasWords: Bool {
        content.contains { b in
            switch b {
            case .text(let t): return !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            case .image, .file: return true
            default: return false
            }
        }
    }
}

public struct SteerItem: Codable, Hashable, Sendable, Identifiable {
    public let id: Int
    public let content: [Block]
    public let interrupt: Bool
    public let created_at: String
}

public struct SubagentRun: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let tool_call_id: String?
    public let agent: String
    public let status: String
    public let error: String?
    public let tokens: Int
    public let turns: Int
}

/// Where a `message` call went: an agent's conversation (`kind` agent) or another
/// session; `agent` names it.
public struct AgentMessageCall: Codable, Hashable, Sendable {
    public let tool_call_id: String
    public let session: ID?
    public let agent: String
    public let kind: String?
}

public struct SessionDetail: Codable, Hashable, Sendable, Identifiable {
    public struct AgentRef: Codable, Hashable, Sendable {
        public let id: ID
        public let name: String
        public let model: String
    }

    public struct Parent: Codable, Hashable, Sendable {
        public struct Limits: Codable, Hashable, Sendable {
            public let tools: [String]
            public let max_turns: Int
            public let session_tokens: Int?
        }

        public let id: ID
        public let agent: String
        public let title: String
        public let limits: Limits?
    }

    public struct ToolCallInfo: Codable, Hashable, Sendable {
        public let id: String
        public let vm: String?
        public let duration_ms: Int?
        public let started_at: String
    }

    public struct ForkedFrom: Codable, Hashable, Sendable {
        public let id: ID?
        public let title: String?
        public let message_id: Int
        /// The last message copied from the original; the fork's own start after it.
        public let copied_through: Int?
    }

    public struct Channel: Codable, Hashable, Sendable {
        public let kind: String
        public let name: String
        /// Telegram, Slack, or the title of a plugin's channel.
        public let service: String?
    }

    public let id: ID
    public let agent: AgentRef
    public let kind: String
    public let title: String
    public let status: String
    public let error: String?
    public let input_tokens: Int
    public let output_tokens: Int
    public let cache_read_tokens: Int?
    public let cache_write_tokens: Int?
    public let created_at: String
    public let result: String?
    public let messages: [ChatMessage]
    public let compactions: [Compaction]?
    public let approvals: [Approval]?
    public let inbox: [SteerItem]?
    public let children: [SubagentRun]?
    public let parent: Parent?
    public let tool_calls: [ToolCallInfo]?
    public let forked_from: ForkedFrom?
    public let channel: Channel?
    /// The goal and steps the agent set with update_plan (servers from 0.9.0).
    public let plan: Plan?
    /// Whether the caller started it: then it is part of their conversation with the agent.
    public let mine: Bool?
    /// Where its `message` calls to other agents and sessions went.
    public let agent_messages: [AgentMessageCall]?
    /// What filled the model's context on the latest request (servers from 0.9.3).
    public let context: ContextBreakdown?

    /// A person's chat with the agent that reads as one conversation with the others.
    public var threaded: Bool { mine == true && kind == "chat" && parent == nil }
}

/// What filled the model's context window on a request (server: runtime/context.rs).
/// Token counts are the runtime's estimate, about four characters a token.
public struct ContextBreakdown: Codable, Hashable, Sendable {
    public struct Part: Codable, Hashable, Sendable {
        /// system, instructions, skills, memory, tools, summary, messages or tool_results.
        public let id: String
        public let tokens: Int
    }

    public struct Tool: Codable, Hashable, Sendable {
        public let name: String
        public let tokens: Int
    }

    public let model: String
    public let window: Int
    /// Share of the window at which the conversation is compacted.
    public let compact_at: Double
    public let parts: [Part]
    /// The largest tool definitions.
    public let tools: [Tool]
    public let tool_count: Int
    public let used: Int
    /// Kept free so compaction can run before the window is full.
    public let buffer: Int
    public let free: Int
    /// Prompt tokens the provider counted for that request.
    public let reported_input_tokens: Int?

    public var usedShare: Double { window > 0 ? Double(used) / Double(window) : 0 }
    /// The parts that take any room, in the order the model reads them.
    public var filled: [Part] { parts.filter { $0.tokens > 0 } }
}

/// The goal of a session and the steps to reach it, as the agent keeps them current.
public struct Plan: Codable, Hashable, Sendable {
    public struct Step: Codable, Hashable, Sendable {
        public let title: String
        /// pending, in_progress, done or blocked.
        public let status: String
        public let note: String?
        /// The delegate_task call of the subagent working on this step.
        public let call: String?

        public init(title: String, status: String, note: String? = nil, call: String? = nil) {
            self.title = title
            self.status = status
            self.note = note
            self.call = call
        }
    }

    public let goal: String
    public let steps: [Step]

    public init(goal: String, steps: [Step]) {
        self.goal = goal
        self.steps = steps
    }

    public var done: Int { steps.filter { $0.status == "done" }.count }
    /// The step being worked on, or else the next one to do.
    public var current: Step? { steps.first { $0.status == "in_progress" } ?? steps.first { $0.status == "pending" } }
}

/// A conversation in the organization-wide list.
public struct SessionListItem: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let agent_id: ID
    public let agent: String
    public let kind: String
    public let title: String
    public let status: String
    public let created_by: String?
    public let updated_at: String
    /// Started by the caller (servers from 0.4.0).
    public let mine: Bool?
}

/// A session in an agent's run history.
public struct SessionSummary: Codable, Hashable, Sendable, Identifiable {
    public struct Snippet: Codable, Hashable, Sendable {
        public let message_id: Int
        public let role: String
        public let text: String
    }

    public let id: ID
    public let kind: String
    public let title: String
    public let status: String
    public let error: String?
    public let created_by: String?
    public let input_tokens: Int
    public let output_tokens: Int
    public let cache_read_tokens: Int?
    public let created_at: String
    public let updated_at: String
    public let matches: Int?
    public let snippets: [Snippet]?
}

public struct Overview: Codable, Hashable, Sendable {
    public struct Run: Codable, Hashable, Sendable, Identifiable {
        public let session_id: ID
        public let agent: String
        public let kind: String
        public let title: String
        public let status: String
        public let updated_at: String
        public let tokens: Int?
        public var id: ID { session_id }
    }

    public struct Day: Codable, Hashable, Sendable {
        public let date: String
        public let tokens: Int
    }

    public struct Node: Codable, Hashable, Sendable, Identifiable {
        public let id: ID
        public let name: String
        public let status: String
        public let capacity: NodeInfo.Capacity
        public let vm_count: Int
    }

    public let agents: Int
    public let vms_total: Int
    public let vms_running: Int
    public let nodes_total: Int
    public let nodes_online: Int
    public let runs_today: Int
    public let tokens_today: Int
    public let runs: [Run]
    public let usage: [Day]
    public let nodes: [Node]
}

public struct NodeInfo: Codable, Hashable, Sendable, Identifiable {
    public struct Capacity: Codable, Hashable, Sendable {
        public let cpus: Double?
        public let memory_mb: Int?
        public let vms: Int?
    }

    public struct Used: Codable, Hashable, Sendable {
        public let cpus: Double
        public let memory_mb: Int
    }

    public struct HostComputer: Codable, Hashable, Sendable {
        public let id: ID
        public let name: String
        public let status: String
    }

    public let id: ID
    public let name: String
    public let labels: [String: String]?
    public let provider: String?
    public let capacity: Capacity
    public let version: String?
    public let status: String
    public let last_seen_at: String?
    public let used: Used
    public let vm_count: Int
    public let features: [String]?
    public let host_computer: HostComputer?
}

public struct Provider: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let name: String
    public let kind: String
    public let base_url: String?
    public let region: String?
    public let key_hint: String?
    public let models: [String]
    public let created_at: String
    public let agent_count: Int
    public let embeds: Bool?
    /// Missing before 0.7.5, where every provider could chat.
    public let chats: Bool?
    public let transcribes: Bool?
    public let transcribes_live: Bool?

    /// Whether agents can run on it (Voyage AI and ElevenLabs cannot).
    public var canChat: Bool { chats ?? true }

    /// A list of models longer than this is picked from in a screen of its own, and has no
    /// first one worth starting with: it is in the order of the alphabet.
    public static let longList = 60

    /// The model to start with; empty leaves the choice to the person.
    public var firstModel: String { models.count <= Self.longList ? models.first ?? "" : "" }
}

public struct EmbeddingConfig: Codable, Hashable, Sendable {
    public struct ProviderRef: Codable, Hashable, Sendable {
        public let id: ID
        public let name: String
        public let kind: String
    }

    public let credential_id: ID?
    public let model: String?
    public let provider: ProviderRef?
    public let defaults: [String: String?]?
}

public struct MailServer: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let name: String
    public let host: String
    public let port: Int
    public let security: String
    public let username: String?
    public let has_password: Bool
    public let from_address: String
    public let from_name: String?
    public let allowed_recipients: [String]
    public let created_at: String
    public let agent_count: Int
    /// The mailbox this server was made for, and the mail host it is on.
    public let mailbox: String?
    public let mail_host: HostRef?

    public struct HostRef: Codable, Hashable, Sendable {
        public let id: ID
        public let name: String
        public let kind: String
    }
}

/// A mail server (Mailcow, Mailu) whose admin API Genesis X creates mailboxes through.
public struct MailHost: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let name: String
    public let kind: String
    public let url: String
    public let smtp_host: String
    public let smtp_port: Int
    public let smtp_security: String
    public let mailboxes: Int

    public static let kinds = ["mailcow": "Mailcow", "mailu": "Mailu"]
    public var kindLabel: String { Self.kinds[kind] ?? kind }
}

public struct MailDomain: Codable, Hashable, Sendable, Identifiable {
    public let domain: String
    public let active: Bool
    public var id: String { domain }
}

public struct SystemEmail: Codable, Hashable, Sendable {
    public let public_url: String
    public let configured: Bool
    public let updated_at: String?
    public let host: String?
    public let port: Int?
    public let security: String?
    public let username: String?
    public let has_password: Bool?
    public let from_address: String?
    public let from_name: String?
}

public struct MailTest: Codable, Hashable, Sendable {
    public let ok: Bool
    public let to: String?
    public let latency_ms: Int?
    public let error: String?

    public init(ok: Bool, to: String? = nil, latency_ms: Int? = nil, error: String? = nil) {
        self.ok = ok
        self.to = to
        self.latency_ms = latency_ms
        self.error = error
    }
}

public struct Invite: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let email: String
    public let role: OrgRole
    public let invited_by: String?
    public let created_at: String
    public let expires_at: String
    public let expired: Bool
}

public struct Memory: Codable, Hashable, Sendable, Identifiable {
    public let name: String
    public let description: String
    public let content: String
    public let session_id: ID?
    public let updated_at: String
    public let indexed: Bool?
    public let score: Double?
    public var id: String { name }
}

public struct MemoryList: Codable, Hashable, Sendable {
    public let total: Int
    public let items: [Memory]
    public let search: String?
    public let note: String?
    public let embedding: String?
}

public struct LongTermMemory: Codable, Hashable, Sendable {
    public let content: String
    public let updated_at: String?
    public let max: Int
}

public struct TeamInfo: Codable, Hashable, Sendable, Identifiable {
    public struct Member: Codable, Hashable, Sendable {
        public let user_id: ID
        public let name: String
        public let role: String
    }

    public let id: ID
    public let name: String
    public let max_vms: Int?
    public let max_agents: Int?
    public let vm_count: Int
    public let agent_count: Int
    public let members: [Member]
}

public struct Member: Codable, Hashable, Sendable, Identifiable {
    public let user_id: ID
    public let name: String
    public let email: String
    public let role: OrgRole
    public let teams: [Me.Team]
    public let last_active: String?
    public var id: ID { user_id }
}

public struct Schedule: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let agent_id: ID
    public let agent: String
    public let name: String
    public let cron: String
    public let prompt: String
    public let enabled: Bool
    public let next_run_at: String?
    public let last_run_at: String?
    public let last_session_id: ID?
    public let last_status: String?
}

public struct Webhook: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let agent_id: ID
    public let agent: String
    public let name: String
    public let prompt_template: String
    public let enabled: Bool
    public let created_at: String
    public let url: String
}

public struct Automation: Codable, Hashable, Sendable {
    public let schedules: [Schedule]
    public let webhooks: [Webhook]
    public let runs: [Overview.Run]
}

public struct ApiKey: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let name: String
    public let prefix: String
    public let scopes: [String]
    public let owner: String
    public let created_at: String
    public let last_used_at: String?
    public let expires_at: String?
}

public struct AuditEntry: Codable, Hashable, Sendable, Identifiable {
    public let id: Int
    public let actor_type: String
    public let actor: String
    public let action: String
    public let target: String
    public let source: String
    public let at: String
}

public struct McpServer: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let name: String
    public let transport: String
    public let command: String?
    public let args: [String]
    public let url: String?
    public let has_env: Bool
    public let added_by_agent: Bool?
    /// How it signs in: `oauth`, `headers` (http), `env` (stdio) or `none`.
    public let auth: String?
    /// The OAuth authorization server's host.
    public let oauth_issuer: String?
    /// Set when renewing the OAuth token failed: someone must sign in again.
    public let oauth_error: String?

    public var signInExpired: Bool { auth == "oauth" && oauth_error != nil }
}

/// What a connection test found out about an MCP server (POST .../mcp/test).
public struct McpProbe: Codable, Hashable, Sendable {
    public let ok: Bool
    /// `none`, `headers`, `env`, `oauth`, `bearer`, `basic` or `unknown`.
    public let auth: String
    public let status: Int?
    public let server_name: String?
    public let server_version: String?
    public let tools: Int?
    public let error: String?
    public let headers_refused: Bool?
    public let computer: String?
    public let redirect_uri: String?
    public let oauth: OAuth?

    public struct OAuth: Codable, Hashable, Sendable {
        public let server: Server
        public let resource: String
        public let scopes: [String]
        /// `metadata_document`, `dynamic` or `manual`.
        public let registration: String
    }

    public struct Server: Codable, Hashable, Sendable {
        public let issuer: String
    }

    public init(ok: Bool, auth: String, error: String?) {
        self.ok = ok; self.auth = auth; self.error = error
        status = nil; server_name = nil; server_version = nil; tools = nil; headers_refused = nil; computer = nil; redirect_uri = nil; oauth = nil
    }
}

/// An OAuth sign-in started for an MCP server: the page to open.
public struct McpOAuthStart: Codable, Hashable, Sendable {
    public let authorize_url: String
    public let state: String
}

public struct UpdateInfo: Codable, Hashable, Sendable {
    public let channel: String?
    public let auto_update: Bool?
    public let schedule: String?
    public let state: String?
    public let from: String?
    public let to: String?
    public let at: String?
    public let message: String?
    public let requested_at: Double?
}

public struct NodeUpdate: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let name: String
    public let status: String
    public let version: String?
    public let update: UpdateInfo?
    public let newer: Bool
    public let can_update: Bool
}

public struct Updates: Codable, Hashable, Sendable {
    public struct Latest: Codable, Hashable, Sendable {
        public let version: String
        public let url: String
        public let published_at: String?
    }

    public let version: String
    public let channel: String
    public let managed: Bool
    public let update: UpdateInfo?
    public let latest: Latest?
    public let newer: Bool
    public let checked_at: String
    public let check_error: String?
    public let log: [String]
    public let nodes: [NodeUpdate]
}

public struct Skill: Codable, Hashable, Sendable, Identifiable {
    public struct Pending: Codable, Hashable, Sendable {
        public let agent: String?
        public let at: String
        public let body: String?
        public let description: String?
    }

    public struct AgentUse: Codable, Hashable, Sendable, Identifiable {
        public let id: ID
        public let name: String
        public let all: Bool
    }

    public let id: ID
    public let name: String
    public let description: String
    public let status: String
    public let source: String
    public let author: String?
    public let author_kind: String
    public let pending: Pending?
    public let use_count: Int
    public let last_used_at: String?
    public let created_at: String
    public let updated_at: String
    public let agent_count: Int
    public let chars: Int
    /// Set on a skill the agent learned from a hard session: that session (servers from 0.9.0).
    public let learned_from: ID?
    // Detail only.
    public let body: String?
    public let agents: [AgentUse]?
    public let can_edit: Bool?
}

public struct PluginVar: Codable, Hashable, Sendable {
    public let name: String
    public let required: Bool
    public let set: Bool?
}

public struct PluginParts: Codable, Hashable, Sendable {
    public let name: String
    public let description: String?
    public let transport: String?
}

public struct CatalogPlugin: Codable, Hashable, Sendable, Identifiable {
    public let name: String
    public let version: String?
    public let description: String
    public let author: String?
    public let homepage: String?
    public let category: String?
    public let skills: [PluginParts]
    public let mcp: [PluginParts]
    public let vars: [PluginVar]
    public let files: Int?
    public let size: Int?
    public let digest: String?
    public let external: String?
    public let error: String?
    public let installed_on: [NamedRef]
    public var id: String { name }
}

public struct PluginRepo: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let source: String
    public let url: String
    public let is_default: Bool
    public let name: String
    public let description: String
    public let plugins: [CatalogPlugin]
    public let synced_at: String?
    public let error: String?
    public let created_at: String
}

public struct InstalledPlugin: Codable, Hashable, Sendable, Identifiable {
    public struct Upgrade: Codable, Hashable, Sendable {
        public let version: String?
    }

    public let id: ID
    public let repo_id: ID?
    public let source: String
    public let name: String
    public let version: String?
    public let description: String
    public let digest: String
    public let enabled: Bool
    public let installed_at: String
    public let updated_at: String
    public let skills: [PluginParts]
    public let mcp: [PluginParts]
    public let vars: [PluginVar]
    public let update: Upgrade?
    public let repo_removed: Bool
}

/// A file or folder on a computer.
public struct FileEntry: Codable, Hashable, Sendable, Identifiable {
    public let name: String
    public let is_dir: Bool
    public let size: Int?
    /// Unix seconds.
    public let modified: Double?
    public var id: String { name }
}

public struct DirListing: Codable, Hashable, Sendable {
    public let path: String
    public let entries: [FileEntry]
}

/// A tool's output: what reading a file on a computer returns.
public struct ToolOutput: Codable, Hashable, Sendable {
    public let text: String
    public let images: [ImageData]?
    public let is_error: Bool
}

public struct ImageData: Codable, Hashable, Sendable {
    public let media_type: String
    public let data: String

    public init(media_type: String, data: String) {
        self.media_type = media_type
        self.data = data
    }
}

public struct Snapshot: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let name: String
    public let status: String
    public let error: String?
    public let size_bytes: Int?
    public let created_by: String?
    public let created_at: String
}

public struct SnapshotList: Codable, Hashable, Sendable {
    public let supported: Bool
    public let can_manage: Bool
    public let snapshots: [Snapshot]
}

/// The id the server returns when it creates something.
public struct Created: Codable, Hashable, Sendable {
    public let id: ID
}

/// Who sent an invitation link (`/api/auth/invite`).
public struct Invitation: Codable, Hashable, Sendable {
    public let email: String
    public let role: String
    public let org: String
    public let invited_by: String?
}
