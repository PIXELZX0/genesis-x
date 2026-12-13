import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// A passkey kept in the vault. The vault is the authenticator: the private key never
/// leaves the server, which signs for the app's AutoFill and for agents' browsers.
public struct VaultPasskey: Codable, Hashable, Sendable, Identifiable {
    public let id: ID
    public let rp_id: String
    /// base64url
    public let credential_id: String
    /// base64url
    public let user_handle: String
    public let user_name: String
    public let display_name: String
    public let created_at: String
    public let last_used_at: String?
}

/// A login or API key in the vault, without its secrets (those come from `reveal`).
public struct VaultItem: Codable, Hashable, Sendable, Identifiable {
    public enum Kind: String, Codable, Sendable, CaseIterable {
        case login, api_key
    }

    public enum Scope: String, Codable, Sendable, CaseIterable {
        case personal, team, org
    }

    public let id: ID
    public let kind: Kind
    public let name: String
    public let username: String?
    public let sites: [String]?
    public let env_name: String?
    public let has_secret: Bool?
    public let has_totp: Bool?
    public let notes: String?
    public let scope: Scope
    public let team_id: ID?
    public let team_name: String?
    public let created_by: String?
    public let created_by_agent: CreatedByAgent?
    public let created_at: String?
    public let last_used_at: String?
    public let can_manage: Bool
    public let passkeys: [VaultPasskey]?
    public let agents: [NamedRef]?
    /// Given to an agent, but someone else's personal item: only its name shows.
    public let hidden: Bool?

    public struct CreatedByAgent: Codable, Hashable, Sendable {
        public let id: ID
        public let name: String?
    }

    /// Whether this login belongs to a host (the host itself or a subdomain of a site).
    public func matches(host: String) -> Bool {
        let h = host.lowercased()
        return (sites ?? []).contains { Vault.siteMatches(host: h, site: $0) }
    }
}

/// What a create or update sends; fields left nil are not sent (on update they keep
/// their value, and an empty secret or code clears it).
public struct VaultItemInput: Encodable, Sendable {
    public var kind: VaultItem.Kind?
    public var name: String?
    public var scope: VaultItem.Scope?
    public var team_id: ID?
    public var username: String?
    public var secret: String?
    public var totp: String?
    public var sites: [String]?
    public var env_name: String?
    public var notes: String?
    public var agents: [ID]?

    public init(kind: VaultItem.Kind? = nil, name: String? = nil, scope: VaultItem.Scope? = nil, team_id: ID? = nil, username: String? = nil,
                secret: String? = nil, totp: String? = nil, sites: [String]? = nil, env_name: String? = nil, notes: String? = nil, agents: [ID]? = nil) {
        self.kind = kind
        self.name = name
        self.scope = scope
        self.team_id = team_id
        self.username = username
        self.secret = secret
        self.totp = totp
        self.sites = sites
        self.env_name = env_name
        self.notes = notes
        self.agents = agents
    }
}

public struct VaultSecret: Codable, Sendable {
    public let secret: String
}

public struct VaultCode: Codable, Sendable, Hashable {
    public let code: String
    public let expires_in: Int
    public let period: Int
}

/// A new passkey the vault made, as the platform returns it to the site.
public struct PasskeyRegistration: Codable, Sendable {
    public let item_id: ID
    public let passkey_id: ID
    public let rp_id: String
    public let credential_id: String
    public let attestation_object: String
    public let authenticator_data: String
}

/// A sign-in the vault signed with a passkey.
public struct PasskeyAssertion: Codable, Sendable {
    public let credential_id: String
    public let user_handle: String
    public let rp_id: String
    public let user_name: String
    public let authenticator_data: String
    public let signature: String
}

public enum Vault {
    /// Whether a page on `host` belongs to `site`: the same host, or a subdomain of it.
    public static func siteMatches(host: String, site: String) -> Bool {
        let h = host.lowercased(), s = site.lowercased()
        return !s.isEmpty && (h == s || h.hasSuffix("." + s))
    }

    /// The host of what AutoFill names a service by: a URL ("https://x.com/login") or a
    /// bare domain ("x.com").
    public static func host(of service: String) -> String? {
        let s = service.contains("://") ? service : "https://" + service
        return URLComponents(string: s)?.host?.lowercased()
    }

    /// Logins for the services AutoFill asks about, best match first: logins whose site
    /// is the host itself, then those for a parent domain. With no service, all logins.
    public static func logins(_ items: [VaultItem], for services: [String]) -> [VaultItem] {
        let logins = items.filter { $0.kind == .login && $0.hidden != true }
        let hosts = services.compactMap(host(of:))
        if hosts.isEmpty { return logins }
        func rank(_ i: VaultItem) -> Int? {
            let sites = (i.sites ?? []).map { $0.lowercased() }
            if hosts.contains(where: { sites.contains($0) }) { return 0 }
            if hosts.contains(where: { i.matches(host: $0) }) { return 1 }
            return nil
        }
        return logins.compactMap { i in rank(i).map { (i, $0) } }.sorted { $0.1 < $1.1 }.map(\.0)
    }

    /// Passkeys for a relying party, limited to the credentials the site allows (none
    /// listed allows all).
    public static func passkeys(_ items: [VaultItem], rpId: String, allowed: [Data] = []) -> [(VaultItem, VaultPasskey)] {
        let allow = Set(allowed.map(B64URL.encode))
        return items.flatMap { i in (i.passkeys ?? []).map { (i, $0) } }
            .filter { $0.1.rp_id.caseInsensitiveCompare(rpId) == .orderedSame }
            .filter { allow.isEmpty || allow.contains($0.1.credential_id) }
    }
}

extension Vault {
    /// The variable an API key goes to when none is set: "OpenAI prod" is OPENAI_PROD.
    public static func envGuess(_ name: String) -> String {
        var s = String(name.map { $0.isASCII && ($0.isLetter || $0.isNumber) ? Character($0.uppercased()) : "_" })
        while s.contains("__") { s = s.replacingOccurrences(of: "__", with: "_") }
        s = s.trimmingCharacters(in: CharacterSet(charactersIn: "_"))
        guard let first = s.first else { return "SECRET" }
        return first.isNumber ? "_" + s : s
    }

    /// A random password of `length` (12 to 64) characters with lower and upper case
    /// letters, digits and symbols, as the panel and agents make them.
    public static func generatePassword(length: Int = 20) -> String {
        let sets = ["abcdefghijkmnopqrstuvwxyz", "ABCDEFGHJKLMNPQRSTUVWXYZ", "23456789", "-_.!@#%+="].map(Array.init)
        let all = sets.flatMap { $0 }
        let n = min(max(length, 12), 64)
        var rng = SystemRandomNumberGenerator()
        var out = sets.map { $0.randomElement(using: &rng)! }
        while out.count < n { out.append(all.randomElement(using: &rng)!) }
        out.shuffle(using: &rng)
        return String(out)
    }
}

public enum B64URL {
    public static func encode(_ d: Data) -> String {
        d.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    public static func decode(_ s: String) -> Data? {
        var b = s.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while b.count % 4 != 0 { b += "=" }
        return Data(base64Encoded: b)
    }
}

private struct RevealBody: Encodable { let field: String }
private struct AgentsBody: Encodable { let agents: [ID] }
private struct RegisterBody: Encodable {
    let rp_id: String
    let user_name: String
    let display_name: String
    let user_handle: String
    let client_data_hash: String
    let item_id: ID?
    let scope: String?
}
private struct AssertBody: Encodable {
    let client_data_hash: String
    let rp_id: String?
}

extension GXClient {
    public func vault(org: ID) async throws -> [VaultItem] {
        try await get("/api/orgs/\(org)/vault")
    }

    public func createVaultItem(org: ID, _ input: VaultItemInput) async throws -> VaultItem {
        try await post("/api/orgs/\(org)/vault", input)
    }

    public func updateVaultItem(_ id: ID, _ input: VaultItemInput) async throws -> VaultItem {
        try await patch("/api/vault/\(id)", input)
    }

    public func deleteVaultItem(_ id: ID) async throws {
        let _: JSONValue = try await delete("/api/vault/\(id)")
    }

    public func deletePasskey(item: ID, passkey: ID) async throws {
        let _: JSONValue = try await delete("/api/vault/\(item)/passkeys/\(passkey)")
    }

    /// The password or API key. Each reveal goes to the audit log.
    public func revealSecret(_ id: ID) async throws -> String {
        let s: VaultSecret = try await post("/api/vault/\(id)/reveal", RevealBody(field: "secret"))
        return s.secret
    }

    /// The current one-time code and how long it stays valid.
    public func totpCode(_ id: ID) async throws -> VaultCode {
        try await post("/api/vault/\(id)/reveal", RevealBody(field: "totp"))
    }

    public func setVaultAgents(_ id: ID, agents: [ID]) async throws -> VaultItem {
        try await put("/api/vault/\(id)/agents", AgentsBody(agents: agents))
    }

    /// Asks the vault to make a passkey for a site (the platform checked the site may use
    /// `rpId`). Without `item`, a new personal login holds it.
    public func registerPasskey(org: ID, rpId: String, userName: String, displayName: String = "", userHandle: Data,
                                clientDataHash: Data, item: ID? = nil, scope: VaultItem.Scope? = nil) async throws -> PasskeyRegistration {
        try await post("/api/orgs/\(org)/vault/passkeys", RegisterBody(
            rp_id: rpId, user_name: userName, display_name: displayName, user_handle: B64URL.encode(userHandle),
            client_data_hash: B64URL.encode(clientDataHash), item_id: item, scope: scope?.rawValue))
    }

    /// Asks the vault to sign a sign-in with a passkey.
    public func assertPasskey(_ passkey: ID, clientDataHash: Data, rpId: String?) async throws -> PasskeyAssertion {
        try await post("/api/vault-passkeys/\(passkey)/assert", AssertBody(client_data_hash: B64URL.encode(clientDataHash), rp_id: rpId))
    }
}
