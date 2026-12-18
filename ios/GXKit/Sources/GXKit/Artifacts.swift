import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// A page, document, diagram or program an agent made with the `artifact` tool
/// (`/api/sessions/{id}/artifacts`, `/api/orgs/{org}/artifacts`).
public struct Artifact: Codable, Hashable, Sendable, Identifiable {
    public struct AgentRef: Codable, Hashable, Sendable {
        public let id: ID?
        public let name: String
    }

    public let id: ID
    /// The agent's name for it in its conversation.
    public let slug: String
    public let title: String
    /// html, markdown, svg, mermaid, react or code.
    public let kind: String
    public let language: String?
    public let version: Int
    public let agent: AgentRef
    public let session_id: ID?
    /// private, org or public.
    public let share: String
    /// Set while anyone with the link may open it.
    public let share_url: String?
    public let updated_at: String
    /// For a session's artifacts: the version each tool call made.
    public let calls: [String: Int]?

    /// HTML, Markdown, …; for code, its language.
    public var kindLabel: String {
        switch kind {
        case "html": return "HTML"
        case "markdown": return "Markdown"
        case "svg": return "SVG"
        case "mermaid": return "Mermaid"
        case "react": return "React"
        default: return language.map { $0.prefix(1).uppercased() + $0.dropFirst() } ?? "Code"
        }
    }
}

public struct ArtifactDetail: Codable, Hashable, Sendable, Identifiable {
    public struct Version: Codable, Hashable, Sendable, Identifiable {
        public let version: Int
        /// create, update or rewrite.
        public let action: String
        public let title: String
        public let created_at: String
        public var id: Int { version }
    }

    public let id: ID
    public let title: String
    public let kind: String
    public let language: String?
    public let version: Int
    public let share: String
    public let share_url: String?
    public let can_manage: Bool
    public let versions: [Version]
    public let updated_at: String
}

public struct ArtifactSource: Codable, Hashable, Sendable {
    public let version: Int
    public let title: String
    public let content: String
}

public struct ArtifactShared: Codable, Hashable, Sendable {
    public let share: String
    public let share_url: String?
}

public extension GXClient {
    func artifacts(session: ID) async throws -> [Artifact] {
        try await get("/api/sessions/\(session)/artifacts")
    }

    func artifact(_ id: ID) async throws -> ArtifactDetail {
        try await get("/api/artifacts/\(id)")
    }

    func artifactSource(_ id: ID, version: Int) async throws -> ArtifactSource {
        try await get("/api/artifacts/\(id)/versions/\(version)")
    }

    /// Who may open it: private, org or public. `resetLink` makes a new public link.
    func shareArtifact(_ id: ID, share: String, resetLink: Bool = false) async throws -> ArtifactShared {
        struct Body: Encodable { let share: String; let reset_link: Bool }
        return try await put("/api/artifacts/\(id)/share", Body(share: share, reset_link: resetLink))
    }

    /// A web view ignores a Cookie header it is given: a session sign-in goes into the
    /// view's own (throwaway) cookie store as this cookie instead.
    var webSessionCookie: HTTPCookie? {
        guard case .session(let tok) = auth, let host = baseURL.host else { return nil }
        return HTTPCookie(properties: [.name: sessionCookie, .value: tok, .domain: host, .path: "/", .secure: baseURL.scheme == "https" ? "TRUE" : "FALSE"])
    }

    /// The rendered document, signed in, for a web view to load. The server sends it
    /// with a sandbox policy, so its scripts cannot reach the API.
    func artifactDocumentRequest(_ id: ID, version: Int?) -> URLRequest {
        var r = makeRequest("GET", "/api/artifacts/\(id)/document", query: ["v": version.map(String.init)], body: nil)
        r.setValue("text/html", forHTTPHeaderField: "Accept")
        return r
    }
}
