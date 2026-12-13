import AuthenticationServices
import GXKit
import SwiftUI

/// Sign in, create an account, reset a password or join by invitation (design:
/// 02-iphone-sign-in). Passkeys work with the system's sheet when the app was built for
/// the server's domain, and through the server's sign-in page otherwise (AccountPasskeys).
struct SignInView: View {
    enum Mode { case login, register, forgot, reset, invite, apiKey }

    let url: URL
    let options: ServerOptions

    @Environment(AppModel.self) private var app
    @Environment(\.authorizationController) private var authorization
    @Environment(\.webAuthenticationSession) private var browser
    @State private var mode: Mode = .login
    @State private var email = ""
    @State private var name = ""
    @State private var password = ""
    @State private var apiKey = ""
    @State private var token = ""
    @State private var invitation: Invitation?
    @State private var busy = false
    @State private var error: String?
    @State private var sentTo: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                Button {
                    app.notice = nil
                    app.showConnect()
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                        Text(t("ios.servers"))
                    }
                    .font(.gx(16)).foregroundStyle(GX.text2)
                }
                .accessibilityIdentifier("back-to-servers")

                VStack(alignment: .leading, spacing: 10) {
                    Text(title).font(.gx(28, .semibold, relativeTo: .largeTitle)).foregroundStyle(GX.text1)
                    if let sub = subtitle { Text(sub).font(.gx(15)).foregroundStyle(GX.text2) }
                    HStack(spacing: 8) {
                        StatusDot(color: GX.ok)
                        Text([GXClient.displayHost(url), options.version].compactMap { $0 }.joined(separator: " · "))
                            .font(.mono(13)).foregroundStyle(GX.text2)
                        if url.scheme == "http" {
                            Image(systemName: "lock.open").font(.system(size: 11)).foregroundStyle(GX.warn)
                        }
                    }
                    if url.scheme == "http" { Text(t("ios.connect.insecure")).font(.gx(12.5)).foregroundStyle(GX.warn) }
                    if AppModel.isOlder(options.version, than: minimumServerVersion) {
                        Text(t("ios.connect.old")).font(.gx(12.5)).foregroundStyle(GX.warn)
                    }
                }

                if let n = app.notice { ErrorText(n) }

                if let sentTo {
                    Card { Text(t("login.sent", ["email": sentTo])).font(.gx(14)).foregroundStyle(GX.text1) }
                } else {
                    fields
                }

                if let error { ErrorText(error) }

                if sentTo == nil {
                    Button(action: submit) {
                        HStack {
                            if busy { ProgressView().tint(GX.onInk) }
                            Text(submitTitle)
                        }
                    }
                    .buttonStyle(PrimaryButtonStyle(full: true))
                    .disabled(busy || !canSubmit)
                    .accessibilityIdentifier("sign-in")
                }

                if mode == .login {
                    HStack(spacing: 12) {
                        Rectangle().fill(GX.border).frame(height: 1)
                        Text(t("login.or")).font(.gx(13)).foregroundStyle(GX.text3)
                        Rectangle().fill(GX.border).frame(height: 1)
                    }
                    Button { Task { await signInWithPasskey() } } label: {
                        Label(t("login.passkey"), systemImage: "person.badge.key")
                    }
                    .buttonStyle(SecondaryButtonStyle(full: true))
                    .disabled(busy)
                    .accessibilityIdentifier("passkey")
                    Button { setMode(.apiKey) } label: {
                        Label(t("ios.signIn.useKey"), systemImage: "key")
                    }
                    .buttonStyle(SecondaryButtonStyle(full: true))
                    if !AccountPasskeys.native(url) {
                        Text(t(url.scheme == "https" ? "ios.signIn.passkeysBrowser" : "ios.signIn.passkeysHttps")).font(.gx(12.5)).foregroundStyle(GX.text3)
                    }
                }

                footer
            }
            .padding(24)
            .frame(maxWidth: 520)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(GX.bg.ignoresSafeArea())
        .task {
            if let link = SignInLink.pending {
                SignInLink.pending = nil
                token = link.token
                setMode(link.kind == .invite ? .invite : .reset)
            }
        }
        .task(id: mode == .invite ? token : "") {
            guard mode == .invite, !token.isEmpty else { return }
            do {
                invitation = try await GXClient(baseURL: url, auth: nil).get("/api/auth/invite", query: ["token": token])
                if let i = invitation { email = i.email }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    @ViewBuilder var fields: some View {
        VStack(alignment: .leading, spacing: 16) {
            if mode == .register || mode == .invite {
                FieldBox(label: t("common.name"), icon: "person") {
                    TextField("", text: $name).contentKind(.name)
                }
            }
            if mode == .invite {
                FieldBox(label: t("login.email"), hint: t("login.inviteEmailHint"), icon: "envelope") {
                    Text(invitation?.email ?? "…").foregroundStyle(GX.text3).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            if mode == .login || mode == .register || mode == .forgot {
                FieldBox(label: t("login.email"), icon: "envelope") {
                    TextField("", text: $email)
                        .contentKind(.username)
                        .keyboard(.email)
                        .noCapitalization()
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("email")
                }
            }
            if mode == .login || mode == .register || mode == .reset || mode == .invite {
                FieldBox(label: mode == .reset ? t("login.newPassword") : t("login.password"),
                         hint: mode == .login ? nil : t("login.passwordHint"), icon: "lock") {
                    SecureField("", text: $password)
                        .contentKind(mode == .login ? .password : .newPassword)
                        .submitLabel(.go)
                        .onSubmit(submit)
                        .accessibilityIdentifier("password")
                }
                if mode == .login && options.password_reset {
                    Button(t("login.forgot")) { setMode(.forgot) }.font(.gx(13.5)).foregroundStyle(GX.text2)
                }
            }
            if mode == .apiKey {
                FieldBox(label: t("ios.signIn.apiKey"), hint: t("ios.signIn.apiKeyHint"), icon: "key") {
                    SecureField("gx_…", text: $apiKey)
                        .font(.mono(15))
                        .noCapitalization()
                        .autocorrectionDisabled()
                        .onSubmit(submit)
                }
            }
        }
    }

    /// The system's passkey sheet for a server this build knows, the server's sign-in
    /// page in a browser sheet for any other.
    func signInWithPasskey() async {
        busy = true
        error = nil
        defer { busy = false }
        do {
            let anon = GXClient(baseURL: url, auth: nil)
            let token: String
            if AccountPasskeys.native(url) {
                let request = try await anon.passkeySignInRequest()
                token = try await anon.signIn(passkey: try await AccountPasskeys.sign(request, with: authorization))
            } else {
                let (code, verifier) = try await AccountPasskeys.viaBrowser(url, purpose: "signin", session: browser)
                token = try await anon.signIn(code: code, verifier: verifier)
            }
            try await app.signIn(url, token: token)
        } catch {
            if !AccountPasskeys.cancelled(error) { self.error = error.localizedDescription }
        }
    }

    @ViewBuilder var footer: some View {
        HStack {
            switch mode {
            case .login:
                if options.signup {
                    Text(t("login.newHere")).foregroundStyle(GX.text3)
                    Button(t("login.createAnAccount")) { setMode(.register) }.foregroundStyle(GX.text1)
                }
            case .register, .invite:
                Text(t("login.haveAccount")).foregroundStyle(GX.text3)
                Button(t("login.signIn")) { setMode(.login) }.foregroundStyle(GX.text1)
            case .forgot, .reset:
                Text(t("login.remembered")).foregroundStyle(GX.text3)
                Button(t("login.signIn")) { setMode(.login) }.foregroundStyle(GX.text1)
            case .apiKey:
                Button(t("ios.signIn.usePassword")) { setMode(.login) }.foregroundStyle(GX.text1)
            }
        }
        .font(.gx(14))
        .frame(maxWidth: .infinity)
    }

    var title: String {
        switch mode {
        case .login: return t("login.signIn")
        case .register: return t("login.registerTitle")
        case .forgot: return t("login.forgotTitle")
        case .reset: return t("login.resetTitle")
        case .invite: return invitation.map { t("login.inviteTitle", ["org": $0.org]) } ?? t("login.registerTitle")
        case .apiKey: return t("ios.signIn.apiKey")
        }
    }

    var subtitle: String? {
        switch mode {
        case .forgot: return t("login.forgotSub")
        case .reset: return t("login.resetSub")
        case .invite:
            guard let i = invitation else { return nil }
            let role = L.tr("role", i.role)
            return i.invited_by.map { t("login.inviteSub", ["name": $0, "role": role]) } ?? t("login.inviteSubAnon", ["role": role])
        default: return nil
        }
    }

    var submitTitle: String {
        switch mode {
        case .login, .apiKey: return t("login.signIn")
        case .register: return t("login.createAccount")
        case .forgot: return t("login.sendLink")
        case .reset: return t("login.setPassword")
        case .invite: return t("login.join")
        }
    }

    var canSubmit: Bool {
        switch mode {
        case .login: return !email.isEmpty && !password.isEmpty
        case .register: return !email.isEmpty && !name.isEmpty && !password.isEmpty
        case .forgot: return !email.isEmpty
        case .reset: return !password.isEmpty && !token.isEmpty
        case .invite: return invitation != nil && !name.isEmpty && !password.isEmpty
        case .apiKey: return !apiKey.isEmpty
        }
    }

    func setMode(_ m: Mode) {
        mode = m
        error = nil
        sentTo = nil
    }

    func submit() {
        guard canSubmit, !busy else { return }
        busy = true
        error = nil
        app.notice = nil
        Task {
            defer { busy = false }
            do {
                switch mode {
                case .login: try await app.signIn(url, email: email.trimmingCharacters(in: .whitespaces), password: password)
                case .register: try await app.register(url, email: email.trimmingCharacters(in: .whitespaces), name: name, password: password, invite: nil)
                case .invite: try await app.register(url, email: invitation?.email ?? "", name: name, password: password, invite: token)
                case .apiKey: try await app.signIn(url, apiKey: apiKey)
                case .reset: try await app.resetPassword(url, token: token, password: password)
                case .forgot:
                    try await GXClient(baseURL: url, auth: nil).forgotPassword(email: email)
                    sentTo = email
                }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}
