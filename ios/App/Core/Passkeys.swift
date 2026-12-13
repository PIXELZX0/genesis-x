import AuthenticationServices
import CryptoKit
import GXKit
import SwiftUI

/// Passkeys for the person's own account: signing in and opening the vault.
///
/// A passkey belongs to the server's domain, and Apple lets an app use one only for the
/// domains it was built with (`GX_PASSKEY_DOMAINS` in scripts/generate.sh, which the
/// server confirms in /.well-known/apple-app-site-association with `GX_IOS_APP_IDS`).
/// For those the app asks the system directly. For every other server it opens the
/// server's `/app-auth` page in a browser sheet, where Safari offers the same passkeys
/// (or the password), and gets back a one-time code only this app can use.
enum AccountPasskeys {
    /// The domains this build may use passkeys for.
    static var domains: [String] {
        (Bundle.main.object(forInfoDictionaryKey: "GXPasskeyDomains") as? String ?? "")
            .split(whereSeparator: { $0 == " " || $0 == "," }).map { $0.lowercased() }
    }

    /// Whether the system's passkey sheet works for this server.
    static func native(_ url: URL) -> Bool {
        guard url.scheme == "https", let host = url.host?.lowercased() else { return false }
        return domains.contains(host)
    }

    static let callbackScheme = "genesisx"

    /// The system's passkey sheet: signs `request` with a passkey of its domain.
    static func sign(_ request: PasskeyRequest, with controller: AuthorizationController) async throws -> PasskeySignature {
        let provider = ASAuthorizationPlatformPublicKeyCredentialProvider(relyingPartyIdentifier: request.rpId)
        let r = provider.createCredentialAssertionRequest(challenge: request.challenge)
        if !request.allowed.isEmpty {
            r.allowedCredentials = request.allowed.map { ASAuthorizationPlatformPublicKeyCredentialDescriptor(credentialID: $0) }
        }
        let result = try await controller.performRequests([r])
        guard case .passkeyAssertion(let a) = result else { throw GXError(status: -1, message: t("ios.passkey.failed")) }
        return PasskeySignature(credentialId: a.credentialID, clientDataJSON: a.rawClientDataJSON, authenticatorData: a.rawAuthenticatorData,
                                signature: a.signature, userHandle: a.userID)
    }

    /// Makes a passkey for the signed-in account on this device (or in iCloud Keychain).
    static func create(on client: GXClient, name: String, with controller: AuthorizationController) async throws -> AccountPasskey {
        let o = try await client.accountPasskeyCreation()
        let provider = ASAuthorizationPlatformPublicKeyCredentialProvider(relyingPartyIdentifier: o.rpId)
        let r = provider.createCredentialRegistrationRequest(challenge: o.challenge, name: o.userName, userID: o.userId)
        let result = try await controller.performRequests([r])
        guard case .passkeyRegistration(let reg) = result, let att = reg.rawAttestationObject else {
            throw GXError(status: -1, message: t("ios.passkey.failed"))
        }
        return try await client.addAccountPasskey(name: name, credentialId: reg.credentialID, clientDataJSON: reg.rawClientDataJSON, attestationObject: att)
    }

    /// The server's `/app-auth` page in a browser sheet; returns its one-time code and the
    /// verifier that goes with it.
    static func viaBrowser(_ server: URL, purpose: String, email: String? = nil, session: WebAuthenticationSession) async throws -> (code: String, verifier: String) {
        let verifier = randomString(32)
        let state = randomString(16)
        let challenge = B64URL.encode(Data(SHA256.hash(data: Data(verifier.utf8))))
        var query: [String: String?] = ["purpose": purpose, "challenge": challenge, "state": state]
        if let email { query["email"] = email }
        let url = GXClient(baseURL: server, auth: nil).url("/app-auth", query: query)
        let back = try await session.authenticate(using: url, callbackURLScheme: callbackScheme, preferredBrowserSession: .ephemeral)
        let items = URLComponents(url: back, resolvingAgainstBaseURL: false)?.queryItems ?? []
        guard items.first(where: { $0.name == "state" })?.value == state, let code = items.first(where: { $0.name == "code" })?.value else {
            throw GXError(status: -1, message: t("ios.passkey.failed"))
        }
        return (code, verifier)
    }

    private static func randomString(_ bytes: Int) -> String {
        var g = SystemRandomNumberGenerator()
        return B64URL.encode(Data((0..<bytes).map { _ in UInt8.random(in: 0...255, using: &g) }))
    }

    /// True when the person closed the sheet: nothing to report.
    static func cancelled(_ error: Error) -> Bool {
        if let e = error as? ASAuthorizationError, e.code == .canceled { return true }
        if let e = error as? ASWebAuthenticationSessionError, e.code == .canceledLogin { return true }
        return error is CancellationError
    }
}

/// The vault's lock screen: the vault's screens show only after the person confirms it
/// is them with their password or a passkey. It stays open while used, per sign-in.
struct VaultGate<Content: View>: View {
    @ViewBuilder let content: Content

    @Environment(AppModel.self) private var app

    var body: some View {
        Group {
            switch app.vaultOpen {
            case .some(true): content
            case .some(false): VaultUnlockView()
            case .none: ProgressView().tint(GX.text2).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task { await app.checkVault() }
    }
}

private struct VaultUnlockView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.authorizationController) private var authorization
    @Environment(\.webAuthenticationSession) private var browser
    @State private var password = ""
    @State private var busy = false
    @State private var error: String?
    @State private var minutes = 15

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                VStack(spacing: 10) {
                    Image(systemName: "lock").font(.system(size: 20)).foregroundStyle(GX.text2)
                        .frame(width: 46, height: 46)
                        .background(Circle().fill(GX.surface))
                        .overlay(Circle().stroke(GX.border, lineWidth: 1))
                    Text(t("vault.locked")).font(.gx(18, .semibold)).foregroundStyle(GX.text1)
                    Text(t("vault.lockedBody", ["n": minutes])).font(.gx(13.5)).foregroundStyle(GX.text2).multilineTextAlignment(.center)
                }
                FieldBox(label: t("login.password"), icon: "lock") {
                    SecureField("", text: $password).contentKind(.password).onSubmit { Task { await unlock() } }
                }
                if let error { ErrorText(error) }
                Button { Task { await unlock() } } label: {
                    HStack {
                        if busy { ProgressView().tint(GX.onInk) }
                        Text(t("vault.unlock"))
                    }
                }
                .buttonStyle(PrimaryButtonStyle(full: true))
                .disabled(busy || password.isEmpty)
                HStack(spacing: 12) {
                    Rectangle().fill(GX.border).frame(height: 1)
                    Text(t("login.or")).font(.gx(13)).foregroundStyle(GX.text3)
                    Rectangle().fill(GX.border).frame(height: 1)
                }
                Button { Task { await passkey() } } label: {
                    Label(t("vault.unlockPasskey"), systemImage: "person.badge.key")
                }
                .buttonStyle(SecondaryButtonStyle(full: true))
                .disabled(busy)
            }
            .padding(24)
            .frame(maxWidth: 420)
            .frame(maxWidth: .infinity)
        }
        .task {
            if let s = try? await app.api.vaultLock() { minutes = s.minutes }
        }
    }

    func unlock() async {
        await run { _ = try await app.api.unlockVault(password: password) }
    }

    func passkey() async {
        guard let server = app.current?.url else { return }
        await run {
            if AccountPasskeys.native(server) {
                let request = try await app.api.vaultUnlockRequest()
                let signature = try await AccountPasskeys.sign(request, with: authorization)
                _ = try await app.api.unlockVault(passkey: signature)
            } else {
                let (code, verifier) = try await AccountPasskeys.viaBrowser(server, purpose: "unlock", email: app.me?.email, session: browser)
                _ = try await app.api.unlockVault(code: code, verifier: verifier)
            }
        }
    }

    func run(_ work: () async throws -> Void) async {
        busy = true
        error = nil
        defer { busy = false }
        do {
            try await work()
            password = ""
            app.vaultOpen = true
        } catch {
            if AccountPasskeys.cancelled(error) { return }
            app.check(error)
            self.error = error.localizedDescription
        }
    }
}

/// Closes the vault now (toolbar).
struct VaultLockButton: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        Button {
            Task {
                try? await app.api.lockVault()
                app.vaultOpen = false
            }
        } label: {
            Label(t("vault.lock"), systemImage: "lock")
        }
    }
}

/// The account's passkeys (Account screen): add one on this device when the app was
/// built for the server's domain, remove any.
struct AccountPasskeysSection: View {
    @Environment(AppModel.self) private var app
    @Environment(\.authorizationController) private var authorization
    @State private var keys: [AccountPasskey]?
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        Section {
            if let keys {
                if keys.isEmpty { Text(t("ios.passkey.none")).font(.gx(13.5)).foregroundStyle(GX.text2) }
                ForEach(keys) { k in
                    VStack(alignment: .leading, spacing: 3) {
                        Text(k.name).font(.gx(15)).foregroundStyle(GX.text1)
                        Text([k.rp_id, k.last_used_at.map { t("time.ago", ["t": Fmt.ago($0)]) } ?? t("time.never")].joined(separator: " · "))
                            .font(.mono(11.5)).foregroundStyle(GX.text3)
                    }
                    .swipeActions {
                        ActionButton(t("common.delete"), role: .destructive, confirm: t("ios.passkey.deleteConfirm", ["name": k.name])) {
                            try await app.api.deleteAccountPasskey(k.id)
                            await load()
                        }
                    }
                    .deleteMenu {
                        Task {
                            try? await app.api.deleteAccountPasskey(k.id)
                            await load()
                        }
                    }
                }
            } else {
                ProgressView().tint(GX.text2)
            }
            if let server = app.current?.url, AccountPasskeys.native(server) {
                Button {
                    Task { await add() }
                } label: {
                    HStack {
                        Label(t("ios.passkey.add"), systemImage: "plus")
                        if busy { Spacer(); ProgressView().controlSize(.small) }
                    }
                }
                .disabled(busy)
                .foregroundStyle(GX.text1)
            }
            if let error { ErrorText(error) }
        } header: { SectionLabel(t("vault.passkeys")) } footer: {
            if let server = app.current?.url, !AccountPasskeys.native(server) {
                Text(t("ios.passkey.addInPanel"))
            } else {
                Text(t("ios.passkey.footer"))
            }
        }
        .listRowBackground(GX.surface)
        .task { await load() }
    }

    func load() async {
        do {
            keys = try await app.api.accountPasskeys()
        } catch {
            app.check(error)
            keys = keys ?? []
            self.error = error.localizedDescription
        }
    }

    func add() async {
        busy = true
        error = nil
        defer { busy = false }
        do {
            #if os(iOS)
            let name = UIDevice.current.name
            #else
            let name = Host.current().localizedName ?? "Mac"
            #endif
            _ = try await AccountPasskeys.create(on: app.api, name: name, with: authorization)
            await load()
        } catch {
            if !AccountPasskeys.cancelled(error) { self.error = error.localizedDescription }
        }
    }
}
