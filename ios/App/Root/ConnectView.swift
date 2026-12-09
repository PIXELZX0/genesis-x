import GXKit
import SwiftUI

/// Pick or add a control plane (design: 01-iphone-connect).
struct ConnectView: View {
    @Environment(AppModel.self) private var app
    @State private var address = ""
    @State private var busy = false
    @State private var error: String?
    @State private var link: SignInLink?
    @FocusState private var focused: Bool

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                VStack(alignment: .leading, spacing: 16) {
                    Logo(size: 44)
                    Text(t("ios.connect.title")).font(.gx(28, .semibold, relativeTo: .largeTitle)).foregroundStyle(GX.text1)
                    Text(t("ios.connect.body")).font(.gx(15)).foregroundStyle(GX.text2)
                }
                .padding(.top, 40)

                VStack(alignment: .leading, spacing: 14) {
                    FieldBox(label: t("ios.connect.address"), hint: t("ios.connect.hint"), icon: "globe") {
                        TextField("https://gx.example.com", text: $address)
                            .font(.mono(15))
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .submitLabel(.go)
                            .focused($focused)
                            .onSubmit(connect)
                            .accessibilityIdentifier("server-address")
                    }
                    if let error { ErrorText(error).accessibilityIdentifier("connect-error") }
                    if let n = app.notice, error == nil { ErrorText(n) }
                    Button(action: connect) {
                        HStack {
                            if busy { ProgressView().tint(GX.onInk) }
                            Text(t("ios.connect.connect"))
                        }
                    }
                    .buttonStyle(PrimaryButtonStyle(full: true))
                    .disabled(busy || address.trimmingCharacters(in: .whitespaces).isEmpty)
                    .accessibilityIdentifier("connect")
                }

                if !app.servers.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        SectionLabel(t("ios.connect.recent"))
                        VStack(spacing: 0) {
                            ForEach(app.servers) { s in
                                ServerRow(server: s) { open(s) }
                                    .contextMenu {
                                        Button(t("ios.connect.forget"), systemImage: "trash", role: .destructive) { app.forget(s) }
                                    }
                                if s.id != app.servers.last?.id { Divider().overlay(GX.border) }
                            }
                        }
                        .background(RoundedRectangle(cornerRadius: 12).fill(GX.bg))
                        .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.border, lineWidth: 1))
                    }
                }

                Text(t("ios.connect.footer")).font(.gx(12.5)).foregroundStyle(GX.text3).frame(maxWidth: .infinity).multilineTextAlignment(.center)
            }
            .padding(.horizontal, 24)
            .padding(.bottom, 24)
            .frame(maxWidth: 520)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(GX.bg.ignoresSafeArea())
    }

    func connect() {
        let input = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !input.isEmpty, !busy else { return }
        // A pasted invitation or password-reset link carries the server and a token.
        let parsed = SignInLink.parse(input)
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                let (url, options) = try await app.probe(parsed?.server ?? input)
                SignInLink.pending = parsed
                app.showSignIn(url, options)
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    func open(_ s: SavedServer) {
        busy = true
        error = nil
        Task {
            defer { busy = false }
            do {
                try await app.select(s)
            } catch {
                self.error = "\(s.host): \(error.localizedDescription)"
            }
        }
    }
}

private struct ServerRow: View {
    let server: SavedServer
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                IconTile(systemName: "server.rack", size: 34)
                VStack(alignment: .leading, spacing: 2) {
                    Text(server.host).font(.mono(14)).foregroundStyle(GX.text1).lineLimit(1)
                    Text(server.label ?? Fmt.clock(ISO8601DateFormatter().string(from: server.lastUsed)))
                        .font(.gx(12.5)).foregroundStyle(GX.text3).lineLimit(1)
                }
                Spacer()
                if server.url.scheme == "http" { Image(systemName: "lock.open").font(.system(size: 12)).foregroundStyle(GX.text3) }
                Image(systemName: "chevron.right").font(.system(size: 13)).foregroundStyle(GX.text3)
            }
            .padding(14)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// An invitation or password-reset link from an email, pasted into the app.
struct SignInLink: Equatable {
    enum Kind { case invite, reset }
    let kind: Kind
    let server: String
    let token: String

    /// Handed from the connect screen to the sign-in screen.
    @MainActor static var pending: SignInLink?

    static func parse(_ s: String) -> SignInLink? {
        guard s.contains("://"), let c = URLComponents(string: s), let scheme = c.scheme, let host = c.host else { return nil }
        let items = c.queryItems ?? []
        let server = "\(scheme)://\(host)\(c.port.map { ":\($0)" } ?? "")"
        if let tok = items.first(where: { $0.name == "invite" })?.value, !tok.isEmpty { return SignInLink(kind: .invite, server: server, token: tok) }
        if let tok = items.first(where: { $0.name == "reset" })?.value, !tok.isEmpty { return SignInLink(kind: .reset, server: server, token: tok) }
        return nil
    }
}
