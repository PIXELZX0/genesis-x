import GXKit
import SwiftUI

/// The SMTP part of a mail server form; port stays text while typing.
struct SmtpForm: Equatable {
    static let defaultPort = ["starttls": "587", "tls": "465", "none": "25"]

    var host = ""
    var port = "587"
    var security = "starttls"
    var username = ""
    var password = ""
    var fromAddress = ""
    var fromName = ""

    init() {}

    init(host: String?, port: Int?, security: String?, username: String?, fromAddress: String?, fromName: String?) {
        self.host = host ?? ""
        self.port = port.map(String.init) ?? Self.defaultPort["starttls"]!
        self.security = security ?? "starttls"
        self.username = username ?? ""
        self.fromAddress = fromAddress ?? ""
        self.fromName = fromName ?? ""
    }

    var ready: Bool { !host.trimmingCharacters(in: .whitespaces).isEmpty && !fromAddress.trimmingCharacters(in: .whitespaces).isEmpty }

    /// The request body. An empty password keeps the saved one, unless the username is
    /// cleared too, which also clears the password.
    var body: [String: JSONValue] {
        let user = username.trimmingCharacters(in: .whitespaces)
        var b: [String: JSONValue] = [
            "host": .string(host.trimmingCharacters(in: .whitespaces)), "port": Int(port).map { .number(Double($0)) } ?? .null,
            "security": .string(security), "username": .string(user),
            "from_address": .string(fromAddress.trimmingCharacters(in: .whitespaces)), "from_name": .string(fromName.trimmingCharacters(in: .whitespaces)),
        ]
        if !password.isEmpty { b["password"] = .string(password) } else if user.isEmpty { b["password"] = .string("") }
        return b
    }

    static func securityLabel(_ s: String) -> String { s == "none" ? t("smtp.none") : s.uppercased() }

    static func testText(_ r: MailTest) -> String {
        r.ok ? t("smtp.testOk", ["to": r.to ?? "", "ms": "\(r.latency_ms ?? 0)"]) : t("smtp.testFailed", ["error": r.error ?? ""])
    }
}

/// Host, port, security, login and sender, as form sections.
struct SmtpFields: View {
    @Binding var f: SmtpForm
    var hasPassword = false

    var body: some View {
        Section {
            TextField("smtp.example.com", text: $f.host).font(.mono(14)).plainInput().keyboardType(.URL)
            HStack {
                Text(t("smtp.port"))
                Spacer()
                TextField("587", text: Binding(get: { f.port }, set: { f.port = $0.filter(\.isNumber) })).font(.mono(14)).keyboardType(.numberPad).multilineTextAlignment(.trailing)
            }
            Picker(t("smtp.security"), selection: Binding(get: { f.security }, set: { s in
                // Follow the usual port of the new mode unless a custom port was typed.
                if f.port.isEmpty || f.port == SmtpForm.defaultPort[f.security] { f.port = SmtpForm.defaultPort[s] ?? f.port }
                f.security = s
            })) {
                Text("STARTTLS").tag("starttls")
                Text("TLS").tag("tls")
                Text(t("smtp.none")).tag("none")
            }
        } header: { Text(t("smtp.host")) } footer: { Text(t("smtp.securityHint")) }
        Section {
            TextField(t("smtp.username"), text: $f.username, prompt: Text(t("smtp.optional"))).plainInput().textContentType(.username)
            SecureField(t("smtp.password"), text: $f.password, prompt: Text(hasPassword ? t("smtp.passwordKeep") : t("smtp.optional"))).textContentType(.newPassword)
        }
        Section {
            TextField(t("smtp.fromAddress"), text: $f.fromAddress, prompt: Text("bot@example.com")).plainInput().keyboardType(.emailAddress)
            TextField(t("smtp.fromName"), text: $f.fromName, prompt: Text(t("smtp.optional")))
        }
    }
}

/// The organization's mail servers, which agents send email through.
struct EmailView: View {
    @Environment(AppModel.self) private var app
    @State private var editing: MailServer?
    @State private var adding = false
    @State private var result: String?
    @State private var tick = 0

    var body: some View {
        let org = app.org!
        let admin = app.isAdmin
        Remote(id: "\(org.id)-\(tick)", load: { try await app.api.get("/api/orgs/\(org.id)/mail-servers") as [MailServer] }) { list, reload in
            List {
                Section {
                    if list.isEmpty { EmptyState(title: t("email.none"), message: admin ? t("email.noneBody") : t("email.noneMember"), systemImage: "envelope") }
                    ForEach(list) { m in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Image(systemName: "envelope").foregroundStyle(GX.text2)
                                Text(m.name).font(.gx(15, .medium))
                                Spacer()
                                Text("\(m.agent_count) \(t("col.agents").lowercased())").font(.mono(11.5)).foregroundStyle(GX.text3)
                            }
                            Text("\(m.host):\(m.port) · \(SmtpForm.securityLabel(m.security))").font(.mono(11.5)).foregroundStyle(GX.text3)
                            Text((m.from_name.map { "\($0) <\(m.from_address)>" } ?? m.from_address)).font(.gx(12.5)).foregroundStyle(GX.text2)
                            Text(m.allowed_recipients.isEmpty ? t("email.anyAddress") : m.allowed_recipients.joined(separator: ", ")).font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(2)
                        }
                        .padding(.vertical, 3)
                        .swipeActions {
                            if admin {
                                ActionButton(t("common.delete"), role: .destructive, confirm: t("email.deleteConfirm", ["name": m.name, "n": "\(m.agent_count)"])) {
                                    let _: JSONValue = try await app.api.delete("/api/mail-servers/\(m.id)")
                                    await reload()
                                }
                                Button(t("common.edit")) { editing = m }
                                ActionButton(t("email.sendTest")) {
                                    result = t("email.testing", ["name": m.name])
                                    do {
                                        let r: MailTest = try await app.api.post("/api/mail-servers/\(m.id)/test")
                                        result = "\(m.name): \(SmtpForm.testText(r))"
                                    } catch {
                                        result = "\(m.name): \(SmtpForm.testText(MailTest(ok: false, to: nil, latency_ms: nil, error: error.localizedDescription)))"
                                    }
                                }
                                .tint(GX.run)
                            }
                        }
                    }
                    if let result { Text(result).font(.mono(12)).foregroundStyle(GX.text2) }
                } header: { Text(t("email.servers")) } footer: { Text(t("email.subtitle", ["org": org.name]) + "\n" + t("email.note")) }
                .listRowBackground(GX.surface)
            }
            .listStyle(.insetGrouped)
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.email"))
        .toolbar {
            if admin { ToolbarItem(placement: .primaryAction) { Button { adding = true } label: { Image(systemName: "plus") } } }
        }
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { MailServerForm(server: nil) }
        .sheet(item: $editing, onDismiss: { tick += 1 }) { MailServerForm(server: $0) }
    }
}

private struct MailServerForm: View {
    let server: MailServer?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var allowed = ""
    @State private var f = SmtpForm()

    var body: some View {
        NavigationStack {
            Form {
                Section { TextField(t("common.name"), text: $name, prompt: Text("ops")) } footer: { Text(t("email.addSub")) }
                SmtpFields(f: $f, hasPassword: server?.has_password ?? false)
                Section {
                    TextField("example.com\nboss@partner.io", text: $allowed, axis: .vertical).font(.mono(13)).lineLimit(2...8).plainInput()
                } header: { Text(t("email.allowed")) } footer: { Text(t("email.allowedHint")) }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(server.map { t("email.edit", ["name": $0.name]) } ?? t("email.add"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: save) { Text(server == nil ? t("email.add") : t("common.save")).bold() }
                        .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || !f.ready)
                }
            }
        }
        .onAppear {
            guard let s = server else { return }
            name = s.name
            allowed = s.allowed_recipients.joined(separator: "\n")
            f = SmtpForm(host: s.host, port: s.port, security: s.security, username: s.username, fromAddress: s.from_address, fromName: s.from_name)
        }
    }

    func save() async throws {
        var body = f.body
        body["name"] = .string(name.trimmingCharacters(in: .whitespaces))
        body["allowed_recipients"] = .array(allowed.split(whereSeparator: { $0 == "\n" || $0 == "," }).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.map { .string($0) })
        if let s = server {
            let _: JSONValue = try await app.api.patch("/api/mail-servers/\(s.id)", JSONValue.object(body))
        } else {
            let _: JSONValue = try await app.api.post("/api/orgs/\(app.org!.id)/mail-servers", JSONValue.object(body))
        }
        dismiss()
    }
}

/// The mail server the control plane sends password resets and invitations through.
struct SystemEmailView: View {
    @Environment(AppModel.self) private var app
    @State private var f: SmtpForm?
    @State private var result: MailTest?
    @State private var saved = false
    @State private var tick = 0

    var body: some View {
        Remote(id: tick, load: { try await app.api.get("/api/system/email") as SystemEmail }) { d, reload in
            Form {
                if f != nil {
                    SmtpFields(f: Binding(get: { f! }, set: { f = $0; saved = false }), hasPassword: d.configured && d.has_password == true)
                    Section {
                        ActionButton(action: {
                            let n: SystemEmail = try await app.api.put("/api/system/email", JSONValue.object(f!.body))
                            f = Self.form(n)
                            saved = true
                        }) { Text(t("common.save")) }
                        .disabled(!(f?.ready ?? false))
                        if d.configured {
                            ActionButton(action: {
                                result = nil
                                do { result = try await app.api.post("/api/system/email/test") } catch {
                                    result = MailTest(ok: false, to: nil, latency_ms: nil, error: error.localizedDescription)
                                }
                            }) { Label(t("sysmail.test"), systemImage: "paperplane") }
                            ActionButton(role: .destructive, confirm: t("sysmail.removeConfirm"), action: {
                                let _: JSONValue = try await app.api.delete("/api/system/email")
                                f = nil
                                result = nil
                                tick += 1
                            }) { Label(t("sysmail.remove"), systemImage: "trash") }
                        }
                    } footer: {
                        if let r = result {
                            Text(SmtpForm.testText(r)).foregroundStyle(r.ok ? GX.ok : GX.err)
                        } else if saved {
                            Text(t("sysmail.saved")).foregroundStyle(GX.ok)
                        } else {
                            Text(d.configured ? t("sysmail.updated", ["ago": Fmt.ago(d.updated_at)]) : t("sysmail.notSet"))
                        }
                    }
                }
                Section(t("sysmail.sentFor")) {
                    use("key", t("sysmail.resets"), t("sysmail.resetsBody"))
                    use("person.badge.plus", t("sysmail.invites"), t("sysmail.invitesBody"))
                    use("link", t("sysmail.links"), d.public_url + "\n" + t("sysmail.linksBody"))
                }
            }
            .scrollContentBackground(.hidden)
            .onAppear { if f == nil { f = Self.form(d) } }
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.systemEmail"))
    }

    static func form(_ d: SystemEmail) -> SmtpForm {
        d.configured ? SmtpForm(host: d.host, port: d.port, security: d.security, username: d.username, fromAddress: d.from_address, fromName: d.from_name) : SmtpForm()
    }

    func use(_ icon: String, _ title: String, _ body: String) -> some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.gx(14, .medium))
                Text(body).font(.gx(12.5)).foregroundStyle(GX.text3)
            }
        } icon: { Image(systemName: icon) }
    }
}
