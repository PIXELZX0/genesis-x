import AuthenticationServices
import GXKit
import SwiftUI

/// The AutoFill extension: fills passwords and signs in or up with passkeys from the
/// Genesis X vault, in Safari and other apps. Passkeys' private keys stay on the server,
/// which signs for the iPhone, so agents and people share the same accounts.
/// Every use asks for Face ID first.
final class CredentialProviderViewController: ASCredentialProviderViewController {
    private let model = AutoFillModel()

    override func viewDidLoad() {
        super.viewDidLoad()
        model.finish = { [weak self] result in self?.finish(result) }
        let host = UIHostingController(rootView: AutoFillRoot(model: model).preferredColorScheme(.dark))
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
    }

    // MARK: Lists the person picks from

    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        model.start(.list(services: serviceIdentifiers.map(\.identifier), passkeys: nil))
    }

    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier], requestParameters: ASPasskeyCredentialRequestParameters) {
        model.start(.list(services: serviceIdentifiers.map(\.identifier), passkeys: requestParameters))
    }

    // MARK: A suggestion picked above the keyboard

    override func provideCredentialWithoutUserInteraction(for credentialRequest: any ASCredentialRequest) {
        // Secrets come out of the vault only after Face ID.
        extensionContext.cancelRequest(withError: ASExtensionError(.userInteractionRequired))
    }

    override func prepareInterfaceToProvideCredential(for credentialRequest: any ASCredentialRequest) {
        model.start(.chosen(credentialRequest))
    }

    // MARK: A site asks for a new passkey

    override func prepareInterface(forPasskeyRegistration registrationRequest: any ASCredentialRequest) {
        guard let r = registrationRequest as? ASPasskeyCredentialRequest, let id = r.credentialIdentity as? ASPasskeyCredentialIdentity else {
            extensionContext.cancelRequest(withError: ASExtensionError(.failed))
            return
        }
        // The vault makes ES256 (P-256) keys, which every site accepts.
        if !r.supportedAlgorithms.isEmpty, !r.supportedAlgorithms.contains(.ES256) {
            extensionContext.cancelRequest(withError: ASExtensionError(.failed))
            return
        }
        model.start(.register(rpId: id.relyingPartyIdentifier, userName: id.userName, userHandle: id.userHandle, clientDataHash: r.clientDataHash))
    }

    override func prepareInterfaceForExtensionConfiguration() {
        model.start(.configure)
    }

    private func finish(_ result: AutoFillModel.Result) {
        switch result {
        case .password(let user, let password):
            extensionContext.completeRequest(withSelectedCredential: ASPasswordCredential(user: user, password: password), completionHandler: nil)
        case .assertion(let c):
            extensionContext.completeAssertionRequest(using: c, completionHandler: nil)
        case .registration(let c):
            extensionContext.completeRegistrationRequest(using: c, completionHandler: nil)
        case .cancel:
            extensionContext.cancelRequest(withError: ASExtensionError(.userCanceled))
        case .done:
            extensionContext.completeExtensionConfigurationRequest()
        }
    }
}

@Observable @MainActor
final class AutoFillModel {
    enum Mode {
        case list(services: [String], passkeys: ASPasskeyCredentialRequestParameters?)
        case chosen(any ASCredentialRequest)
        case register(rpId: String, userName: String, userHandle: Data, clientDataHash: Data)
        case configure
    }

    enum Result {
        case password(String, String)
        case assertion(ASPasskeyAssertionCredential)
        case registration(ASPasskeyRegistrationCredential)
        case cancel
        case done
    }

    var mode: Mode?
    var account: AutoFillAccount? = AutoFillAccount.load()
    var items: [VaultItem] = []
    var loading = true
    var working = false
    /// The vault needs the person's password first (it locks on the server when unused).
    var locked = false
    var error: String?
    var finish: (Result) -> Void = { _ in }

    func start(_ m: Mode) {
        mode = m
        Task { await load() }
    }

    func load() async {
        defer { loading = false }
        guard let account else { return }
        do {
            items = try await account.client.vault(org: account.orgId)
            locked = false
            await CredentialIdentities.sync(items)
            if case .chosen(let r) = mode { await provide(r) }
        } catch let e as GXError where e.isVaultLocked {
            locked = true
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Opens the vault with the account's password, then carries on.
    func unlock(password: String) async {
        guard let account, !working else { return }
        working = true
        defer { working = false }
        do {
            _ = try await account.client.unlockVault(password: password)
            loading = true
            await load()
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Face ID, then `work`; errors stay on screen.
    func run(_ reason: String, _ work: @escaping (AutoFillAccount) async throws -> Result) async {
        guard let account, !working else { return }
        working = true
        defer { working = false }
        guard await Biometrics.confirm(reason) else { return }
        do {
            finish(try await work(account))
        } catch let e as GXError where e.isVaultLocked {
            locked = true
        } catch {
            self.error = error.localizedDescription
        }
    }

    func fill(_ item: VaultItem) async {
        await run(t("ios.vault.unlockReason", ["name": item.name])) { a in
            let password = try await a.client.revealSecret(item.id)
            return .password(item.username ?? "", password)
        }
    }

    func signIn(_ item: VaultItem, _ p: VaultPasskey, clientDataHash: Data) async {
        await run(t("ios.autofill.signInReason", ["site": p.rp_id])) { a in
            let s = try await a.client.assertPasskey(p.id, clientDataHash: clientDataHash, rpId: p.rp_id)
            guard let handle = B64URL.decode(s.user_handle), let sig = B64URL.decode(s.signature),
                  let auth = B64URL.decode(s.authenticator_data), let cred = B64URL.decode(s.credential_id) else {
                throw GXError(status: -1, message: "bad signature from the server")
            }
            return .assertion(ASPasskeyAssertionCredential(userHandle: handle, relyingParty: s.rp_id, signature: sig,
                                                           clientDataHash: clientDataHash, authenticatorData: auth, credentialID: cred))
        }
    }

    func register(rpId: String, userName: String, userHandle: Data, clientDataHash: Data, into item: VaultItem?) async {
        await run(t("ios.autofill.saveReason", ["site": rpId])) { a in
            let r = try await a.client.registerPasskey(org: a.orgId, rpId: rpId, userName: userName, userHandle: userHandle,
                                                       clientDataHash: clientDataHash, item: item?.id, scope: item == nil ? .personal : nil)
            guard let cred = B64URL.decode(r.credential_id), let att = B64URL.decode(r.attestation_object) else {
                throw GXError(status: -1, message: "bad passkey from the server")
            }
            let identity = ASPasskeyCredentialIdentity(relyingPartyIdentifier: rpId, userName: userName, credentialID: cred,
                                                       userHandle: userHandle, recordIdentifier: r.passkey_id)
            try? await ASCredentialIdentityStore.shared.saveCredentialIdentities([identity])
            return .registration(ASPasskeyRegistrationCredential(relyingParty: rpId, clientDataHash: clientDataHash,
                                                                 credentialID: cred, attestationObject: att))
        }
    }

    /// A suggestion iOS showed: its record is an item (password) or a passkey.
    func provide(_ r: any ASCredentialRequest) async {
        let record = r.credentialIdentity.recordIdentifier
        switch r.type {
        case .password:
            if let item = items.first(where: { $0.id == record }) {
                await fill(item)
            } else {
                error = t("ios.autofill.gone")
            }
        case .passkeyAssertion:
            guard let pr = r as? ASPasskeyCredentialRequest else { return }
            let pairs = items.flatMap { i in (i.passkeys ?? []).map { (i, $0) } }
            if let pair = pairs.first(where: { $0.1.id == record }) {
                await signIn(pair.0, pair.1, clientDataHash: pr.clientDataHash)
            } else {
                error = t("ios.autofill.gone")
            }
        default:
            finish(.cancel)
        }
    }
}

private struct AutoFillRoot: View {
    @Bindable var model: AutoFillModel
    @State private var query = ""
    @State private var all = false
    @State private var target: ID = ""
    @State private var password = ""

    var body: some View {
        NavigationStack {
            content
                .navigationTitle(t("ios.autofill.title"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { model.finish(.cancel) } } }
        }
        .alert(t("ios.error"), isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
            Button(t("common.close"), role: .cancel) {}
        } message: { Text(model.error ?? "") }
    }

    @ViewBuilder var content: some View {
        if model.account == nil {
            message(t("ios.autofill.signIn"), icon: "person.crop.circle.badge.questionmark")
        } else if model.loading {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if model.locked {
            unlock
        } else {
            if let mode = model.mode {
                switch mode {
                case .list(let services, let params): list(services, params)
                case .register(let rp, let user, let handle, let hash): register(rp, user, handle, hash)
                case .configure:
                    message(t("ios.autofill.ready", ["server": model.account?.label ?? model.account?.url.host() ?? ""]), icon: "checkmark.shield")
                        .toolbar { ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { model.finish(.done) } } }
                case .chosen:
                    ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    var unlock: some View {
        Form {
            Section {
                SecureField(t("login.password"), text: $password)
                    .textContentType(.password)
                    .onSubmit { Task { await model.unlock(password: password) } }
                Button {
                    Task { await model.unlock(password: password) }
                } label: {
                    HStack {
                        Spacer()
                        if model.working { ProgressView() } else { Text(t("vault.unlock")).bold() }
                        Spacer()
                    }
                }
                .disabled(password.isEmpty || model.working)
            } header: {
                Text(t("vault.locked"))
            } footer: {
                Text(t("ios.autofill.locked", ["server": model.account?.label ?? model.account?.url.host() ?? ""]))
            }
        }
    }

    func message(_ text: String, icon: String) -> some View {
        VStack(spacing: 12) {
            Image(systemName: icon).font(.system(size: 30)).foregroundStyle(.secondary)
            Text(text).multilineTextAlignment(.center).foregroundStyle(.secondary)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder func list(_ services: [String], _ params: ASPasskeyCredentialRequestParameters?) -> some View {
        let hosts = services.compactMap(Vault.host(of:))
        let keys = params.map { Vault.passkeys(model.items, rpId: $0.relyingPartyIdentifier, allowed: $0.allowedCredentials) } ?? []
        let logins = (all ? Vault.logins(model.items, for: []) : Vault.logins(model.items, for: services))
            .filter { $0.has_secret == true }
            .filter { i in query.isEmpty || ([i.name, i.username ?? ""] + (i.sites ?? [])).contains { $0.localizedCaseInsensitiveContains(query) } }
        List {
            if !keys.isEmpty, let params {
                Section(t("vault.passkeys")) {
                    ForEach(keys, id: \.1.id) { pair in
                        Button {
                            Task { await model.signIn(pair.0, pair.1, clientDataHash: params.clientDataHash) }
                        } label: {
                            row(icon: "person.badge.shield.checkmark", title: pair.1.user_name.isEmpty ? pair.0.name : pair.1.user_name, sub: "\(pair.1.rp_id) · \(pair.0.name)")
                        }
                    }
                }
            }
            Section {
                if logins.isEmpty {
                    Text(hosts.isEmpty || all ? t("vault.none") : t("ios.autofill.noMatch", ["site": hosts.joined(separator: ", ")]))
                        .foregroundStyle(.secondary)
                }
                ForEach(logins) { i in
                    Button {
                        Task { await model.fill(i) }
                    } label: {
                        row(icon: "person.badge.key", title: i.username?.isEmpty == false ? i.username! : i.name, sub: ([i.name] + (i.sites ?? [])).joined(separator: " · "))
                    }
                }
                if !hosts.isEmpty {
                    Toggle(t("ios.autofill.all"), isOn: $all)
                }
            } header: { Text(t("vault.password")) }
        }
        .searchable(text: $query, prompt: t("vault.search"))
        .disabled(model.working)
    }

    @ViewBuilder func register(_ rp: String, _ user: String, _ handle: Data, _ hash: Data) -> some View {
        let logins = model.items.filter { $0.kind == .login && $0.can_manage && $0.matches(host: rp) }
        Form {
            Section {
                row(icon: "person.badge.shield.checkmark", title: user, sub: rp)
            } footer: { Text(t("ios.autofill.saveBody")) }
            Section(t("ios.autofill.saveTo")) {
                Picker(t("ios.autofill.saveTo"), selection: $target) {
                    Text(t("ios.autofill.newLogin")).tag("")
                    ForEach(logins) { Text($0.name).tag($0.id) }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            }
            Section {
                Button {
                    Task { await model.register(rpId: rp, userName: user, userHandle: handle, clientDataHash: hash, into: logins.first { $0.id == target }) }
                } label: {
                    HStack {
                        Spacer()
                        if model.working { ProgressView() } else { Text(t("ios.autofill.save")).bold() }
                        Spacer()
                    }
                }
                .disabled(model.working)
            }
        }
        .onAppear { if target.isEmpty { target = logins.first?.id ?? "" } }
    }

    func row(icon: String, title: String, sub: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).frame(width: 28).foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).foregroundStyle(.primary).lineLimit(1)
                Text(sub).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
    }
}
