// Shared by the app and its extensions: the account AutoFill (iOS) and the widgets (iOS
// and macOS) sign in with, kept in a keychain group they all can read, and the identities
// iOS suggests above the keyboard.
import Foundation
import GXKit
import LocalAuthentication
import Security
#if os(iOS)
import AuthenticationServices
#endif

/// The server and sign-in the extensions use: the one the app is on.
struct SharedAccount: Codable, Equatable {
    var url: URL
    var auth: GXAuth
    var orgId: String
    /// "yuchan · Acme"
    var label: String?

    var client: GXClient { GXClient(baseURL: url, auth: auth) }

    // The names it has been stored under since AutoFill was the only extension.
    private static let account = "autofill"
    /// "TEAMID.io.genesisx.shared", from Info.plist (GXKeychainGroup), which expands the
    /// team prefix at build time.
    private static var group: String? { Bundle.main.object(forInfoDictionaryKey: "GXKeychainGroup") as? String }

    private static func query() -> [String: Any]? {
        guard let group, !group.hasPrefix("$(") else { return nil }
        // The data protection keychain, the only one with access groups on macOS (iOS has only it).
        return [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "io.genesisx.autofill",
                kSecAttrAccount as String: account, kSecAttrAccessGroup as String: group, kSecUseDataProtectionKeychain as String: true]
    }

    static func load() -> SharedAccount? {
        guard var q = query() else { return nil }
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: AnyObject?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return nil }
        return try? JSONDecoder().decode(SharedAccount.self, from: d)
    }

    func save() {
        guard let q = Self.query(), let data = try? JSONEncoder().encode(self) else { return }
        if Self.load() == self { return }
        SecItemDelete(q as CFDictionary)
        var add = q
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(add as CFDictionary, nil)
    }

    static func clear() {
        guard let q = query() else { return }
        SecItemDelete(q as CFDictionary)
        #if os(iOS)
        Task { try? await ASCredentialIdentityStore.shared.removeAllCredentialIdentities() }
        #endif
    }
}

#if os(iOS)

/// What iOS suggests above the keyboard: the vault's logins and passkeys, without
/// their secrets. Picking one asks the extension for it.
enum CredentialIdentities {
    static func sync(_ items: [VaultItem]) async {
        let store = ASCredentialIdentityStore.shared
        guard await store.state().isEnabled else { return }
        var ids: [ASCredentialIdentity] = []
        for i in items where i.kind == .login && i.hidden != true {
            if i.has_secret == true, let user = i.username, !user.isEmpty {
                for site in i.sites ?? [] {
                    ids.append(ASPasswordCredentialIdentity(serviceIdentifier: ASCredentialServiceIdentifier(identifier: site, type: .domain),
                                                            user: user, recordIdentifier: i.id))
                }
            }
            for p in i.passkeys ?? [] {
                guard let cred = B64URL.decode(p.credential_id), let handle = B64URL.decode(p.user_handle) else { continue }
                ids.append(ASPasskeyCredentialIdentity(relyingPartyIdentifier: p.rp_id, userName: p.user_name, credentialID: cred,
                                                       userHandle: handle, recordIdentifier: p.id))
            }
        }
        try? await store.replaceCredentialIdentities(ids)
    }
}

#endif

/// Face ID (or the passcode) before a secret shows or AutoFill uses one.
enum Biometrics {
    static func confirm(_ reason: String) async -> Bool {
        let ctx = LAContext()
        var error: NSError?
        guard ctx.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            // A device with no passcode has nothing to check against.
            return (error as? LAError)?.code == .passcodeNotSet
        }
        return (try? await ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
    }
}
