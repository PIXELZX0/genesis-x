import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Whether the vault is open for this sign-in, and how it opens.
public struct VaultLockState: Codable, Sendable, Hashable {
    public let unlocked: Bool
    public let expires_at: String?
    /// The vault locks after this many minutes without use.
    public let minutes: Int
    /// Whether the person has any passkeys (missing in answers to unlock calls).
    public let passkeys: Bool?
}

/// A passkey the person signs in with (the account menu's Passkeys).
public struct AccountPasskey: Codable, Sendable, Hashable, Identifiable {
    public let id: ID
    public let name: String
    public let rp_id: String
    public let backed_up: Bool
    public let created_at: String
    public let last_used_at: String?
}

/// What the platform needs to sign a challenge with a passkey of the server's domain.
public struct PasskeyRequest: Sendable {
    public let challenge: Data
    public let rpId: String
    /// Only these credentials may answer (empty: any of the site's).
    public let allowed: [Data]
}

/// What the platform needs to make a passkey for the signed-in account.
public struct PasskeyCreation: Sendable {
    public let challenge: Data
    public let rpId: String
    public let userId: Data
    public let userName: String
}

/// A signature the platform made, sent back as the server reads WebAuthn.
public struct PasskeySignature: Sendable {
    public let credentialId: Data
    public let clientDataJSON: Data
    public let authenticatorData: Data
    public let signature: Data
    public let userHandle: Data?

    public init(credentialId: Data, clientDataJSON: Data, authenticatorData: Data, signature: Data, userHandle: Data?) {
        self.credentialId = credentialId
        self.clientDataJSON = clientDataJSON
        self.authenticatorData = authenticatorData
        self.signature = signature
        self.userHandle = userHandle
    }

    var json: JSONValue {
        ["rawId": .string(B64URL.encode(credentialId)), "type": "public-key", "response": [
            "clientDataJSON": .string(B64URL.encode(clientDataJSON)),
            "authenticatorData": .string(B64URL.encode(authenticatorData)),
            "signature": .string(B64URL.encode(signature)),
            "userHandle": .string(userHandle.map(B64URL.encode) ?? ""),
        ]]
    }
}

extension GXClient {
    /// The server's own origin, which passkey ceremonies check like a browser's.
    var originHeader: [String: String] {
        var c = URLComponents()
        c.scheme = baseURL.scheme
        c.host = baseURL.host
        c.port = baseURL.port
        return ["Origin": c.string ?? baseURL.absoluteString]
    }

    private struct Options: Decodable {
        struct Key: Decodable {
            struct Cred: Decodable { let id: String }
            struct RP: Decodable { let id: String }
            struct User: Decodable { let id: String; let name: String }
            let challenge: String
            let rpId: String?
            let rp: RP?
            let user: User?
            let allowCredentials: [Cred]?
        }
        let publicKey: Key
    }

    private func options(_ path: String) async throws -> Options.Key {
        let (d, _) = try await send("POST", path, query: ["client": "ios"], json: Empty(), headers: originHeader)
        let o: Options = try Self.decode(d)
        return o.publicKey
    }

    private func request(_ path: String) async throws -> PasskeyRequest {
        let k = try await options(path)
        guard let challenge = B64URL.decode(k.challenge), let rp = k.rpId else { throw GXError(status: -1, message: "bad passkey options from the server") }
        return PasskeyRequest(challenge: challenge, rpId: rp, allowed: (k.allowCredentials ?? []).compactMap { B64URL.decode($0.id) })
    }

    // MARK: Signing in

    /// A challenge to sign in with any passkey of the server's domain.
    public func passkeySignInRequest() async throws -> PasskeyRequest {
        try await request("/api/auth/passkey/login/begin")
    }

    /// Signs in with a signed challenge; returns the session token.
    public func signIn(passkey: PasskeySignature) async throws -> String {
        let (_, resp) = try await send("POST", "/api/auth/passkey/login/finish", json: ["credential": passkey.json] as JSONValue)
        return try Self.sessionToken(resp)
    }

    /// Trades a code from the server's `/app-auth` page for a session token.
    public func signIn(code: String, verifier: String) async throws -> String {
        let (_, resp) = try await send("POST", "/api/auth/app-code/session", json: ["code": .string(code), "verifier": .string(verifier)] as JSONValue)
        return try Self.sessionToken(resp)
    }

    // MARK: The vault's lock

    public func vaultLock() async throws -> VaultLockState {
        try await get("/api/vault/lock")
    }

    public func unlockVault(password: String) async throws -> VaultLockState {
        try await post("/api/vault/unlock", ["password": .string(password)] as JSONValue)
    }

    /// A challenge only the signed-in person's own passkeys answer.
    public func vaultUnlockRequest() async throws -> PasskeyRequest {
        try await request("/api/vault/unlock/passkey/begin")
    }

    public func unlockVault(passkey: PasskeySignature) async throws -> VaultLockState {
        try await post("/api/vault/unlock/passkey/finish", ["credential": passkey.json] as JSONValue)
    }

    /// Opens the vault with a code from the server's `/app-auth` page.
    public func unlockVault(code: String, verifier: String) async throws -> VaultLockState {
        try await post("/api/vault/unlock/code", ["code": .string(code), "verifier": .string(verifier)] as JSONValue)
    }

    public func lockVault() async throws {
        let _: JSONValue = try await post("/api/vault/lock")
    }

    // MARK: The account's passkeys

    public func accountPasskeys() async throws -> [AccountPasskey] {
        try await get("/api/auth/passkeys")
    }

    /// What the platform needs to make a passkey for this account.
    public func accountPasskeyCreation() async throws -> PasskeyCreation {
        let k = try await options("/api/auth/passkeys/register/begin")
        guard let challenge = B64URL.decode(k.challenge), let rp = k.rp?.id, let user = k.user, let uid = B64URL.decode(user.id) else {
            throw GXError(status: -1, message: "bad passkey options from the server")
        }
        return PasskeyCreation(challenge: challenge, rpId: rp, userId: uid, userName: user.name)
    }

    /// Registers the passkey the platform made.
    public func addAccountPasskey(name: String, credentialId: Data, clientDataJSON: Data, attestationObject: Data) async throws -> AccountPasskey {
        let body: JSONValue = ["name": .string(name), "credential": [
            "rawId": .string(B64URL.encode(credentialId)), "type": "public-key",
            "response": ["clientDataJSON": .string(B64URL.encode(clientDataJSON)), "attestationObject": .string(B64URL.encode(attestationObject)), "transports": ["internal", "hybrid"]],
        ]]
        let (d, _) = try await send("POST", "/api/auth/passkeys/register/finish", json: body)
        let p: AccountPasskey = try Self.decode(d)
        return p
    }

    public func deleteAccountPasskey(_ id: ID) async throws {
        let _: JSONValue = try await delete("/api/auth/passkeys/\(id)")
    }
}
