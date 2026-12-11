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
    @State private var connecting = false
    @State private var deleting: MailServer?
    @State private var problem: String?

    var body: some View {
        let org = app.org!
        let admin = app.isAdmin
        Remote(id: "\(org.id)-\(tick)", load: { () async throws -> ([MailServer], [MailHost]) in
            async let list: [MailServer] = app.api.get("/api/orgs/\(org.id)/mail-servers")
            async let hosts: [MailHost] = app.api.get("/api/orgs/\(org.id)/mail-hosts")
            return try await (list, hosts)
        }) { loaded, reload in
            let (list, hosts) = loaded
            List {
                if !hosts.isEmpty || admin {
                    Section {
                        ForEach(hosts) { h in
                            NavigationLink {
                                MailHostView(host: h, onChange: reload)
                            } label: {
                                HStack {
                                    Image(systemName: "server.rack").foregroundStyle(GX.text2)
                                    Text(h.name).font(.gx(15, .medium))
                                    Spacer()
                                    Text(h.kindLabel).font(.gx(13)).foregroundStyle(GX.text3)
                                }
                            }
                        }
                        if admin {
                            Button { connecting = true } label: { Label(t("mailhost.connect"), systemImage: "powerplug") }
                                .accessibilityIdentifier("connect-mail-host")
                        }
                    } header: { Text(t("mailhost.hosts")) } footer: { if hosts.isEmpty { Text(t("mailhost.kindHint")) } }
                    .listRowBackground(GX.surface)
                }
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
                            Text(m.mail_host.map { "\($0.kind) · \(m.host):\(m.port)" } ?? " : \(m.host):\(m.port) · \(SmtpForm.securityLabel(m.security))").font(.mono(11.5)).foregroundStyle(GX.text3)
                            Text((m.from_name.map { "\($0) <\(m.from_address)>" } ?? m.from_address)).font(.gx(12.5)).foregroundStyle(GX.text2)
                            Text(m.allowed_recipients.isEmpty ? t("email.anyAddress") : m.allowed_recipients.joined(separator: ", ")).font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(2)
                        }
                        .padding(.vertical, 3)
                        .swipeActions {
                            if admin, m.mailbox != nil, m.mail_host != nil {
                                Button(t("common.delete"), role: .destructive) { deleting = m }
                            } else if admin {
                                ActionButton(t("common.delete"), role: .destructive, confirm: t("email.deleteConfirm", ["name": m.name, "n": "\(m.agent_count)"])) {
                                    let _: JSONValue = try await app.api.delete("/api/mail-servers/\(m.id)")
                                    await reload()
                                }
                            }
                            if admin {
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
            .confirmationDialog(t("email.deleteTitle", ["name": deleting?.name ?? ""]), isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { m in
                Button(t("common.delete")) { remove(m, mailbox: false, then: reload) }
                Button(t("mailhost.deleteMailbox", ["address": m.mailbox ?? "", "name": m.mail_host?.name ?? ""]), role: .destructive) { remove(m, mailbox: true, then: reload) }
                Button(t("common.cancel"), role: .cancel) {}
            } message: { m in
                Text(t("email.deleteConfirm", ["name": m.name, "n": "\(m.agent_count)"]) + "\n" + t("mailhost.deleteMailboxHint"))
            }
        }
        .gxBackground()
        .errorAlert($problem)
        .sheet(isPresented: $connecting, onDismiss: { tick += 1 }) { MailHostForm(host: nil) }
        .navigationTitle(t("nav.email"))
        .toolbar {
            if admin { ToolbarItem(placement: .primaryAction) { Button { adding = true } label: { Image(systemName: "plus") } } }
        }
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { MailServerForm(server: nil) }
        .sheet(item: $editing, onDismiss: { tick += 1 }) { MailServerForm(server: $0) }
    }

    func remove(_ m: MailServer, mailbox: Bool, then reload: @escaping () async -> Void) {
        Task {
            do {
                _ = try await app.api.send("DELETE", "/api/mail-servers/\(m.id)", query: mailbox ? ["mailbox": "true"] : [:])
                await reload()
            } catch {
                app.check(error)
                problem = error.localizedDescription
            }
        }
    }
}

/// A mail host: what it is, its domains, and new mailboxes on it.
private struct MailHostView: View {
    let host: MailHost
    let onChange: () async -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var editing = false
    @State private var creating = false

    var body: some View {
        Remote(id: host.id, load: { try await app.api.get("/api/mail-hosts/\(host.id)/domains") as [MailDomain] }) { domains, _ in
            List {
                Section {
                    LabeledContent(t("mailhost.kind"), value: host.kindLabel)
                    LabeledContent("URL") { Text(host.url).font(.mono(13)).lineLimit(1) }
                    LabeledContent("SMTP") { Text("\(host.smtp_host):\(host.smtp_port) · \(SmtpForm.securityLabel(host.smtp_security))").font(.mono(13)).lineLimit(1) }
                    LabeledContent(t("mailhost.mailboxes"), value: "\(host.mailboxes)")
                }
                .listRowBackground(GX.surface)
                Section {
                    ForEach(domains.filter(\.active)) { Text($0.domain).font(.mono(14)) }
                } header: { Text(t("mailhost.domains")) }
                .listRowBackground(GX.surface)
                if app.isAdmin {
                    Section {
                        Button { creating = true } label: { Label(t("mailhost.newMailbox"), systemImage: "plus") }
                            .accessibilityIdentifier("new-mailbox")
                        Button { editing = true } label: { Label(t("common.edit"), systemImage: "pencil") }
                        ActionButton(role: .destructive, confirm: t("mailhost.disconnectConfirm", ["name": host.name])) {
                            let _: JSONValue = try await app.api.delete("/api/mail-hosts/\(host.id)")
                            await onChange()
                            dismiss()
                        } label: { Label(t("mailhost.disconnect"), systemImage: "powerplug") }
                    }
                    .listRowBackground(GX.surface)
                }
            }
            .listStyle(.insetGrouped)
        }
        .gxBackground()
        .navigationTitle(host.name)
        .sheet(isPresented: $editing, onDismiss: { Task { await onChange() } }) { MailHostForm(host: host) }
        .sheet(isPresented: $creating, onDismiss: { Task { await onChange() } }) { NewMailboxForm(host: host) }
    }
}

/// Connect a mail host, or change one; an empty key keeps the saved one.
private struct MailHostForm: View {
    let host: MailHost?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var kind = "mailcow"
    @State private var url = ""
    @State private var key = ""
    @State private var smtp = ""
    @State private var port = "587"

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(t("common.name"), text: $name, prompt: Text("Acme mail"))
                    Picker(t("mailhost.kind"), selection: $kind) {
                        Text("Mailcow").tag("mailcow")
                        Text("Mailu").tag("mailu")
                    }
                } footer: { Text(t("mailhost.connectSub")) }
                Section {
                    TextField("https://mail.example.com", text: $url).font(.mono(14)).plainInput().keyboardType(.URL)
                } header: { Text("URL") }
                Section {
                    SecureField(t("mailhost.apiKey"), text: $key, prompt: Text(host != nil ? t("smtp.passwordKeep") : t("mailhost.apiKey"))).font(.mono(14))
                } header: { Text(t("mailhost.apiKey")) } footer: { Text(kind == "mailu" ? t("mailhost.keyMailu") : t("mailhost.keyMailcow")) }
                Section {
                    TextField(URL(string: url.contains("://") ? url : "https://\(url)")?.host ?? "mail.example.com", text: $smtp).font(.mono(14)).plainInput().keyboardType(.URL)
                    HStack {
                        Text(t("mailhost.smtpPort"))
                        Spacer()
                        TextField("587", text: Binding(get: { port }, set: { port = $0.filter(\.isNumber) })).font(.mono(14)).keyboardType(.numberPad).multilineTextAlignment(.trailing)
                    }
                } header: { Text(t("mailhost.smtpHost")) } footer: { Text(t("mailhost.smtpHint")) }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(host.map { t("email.edit", ["name": $0.name]) } ?? t("mailhost.connect"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: save) { Text(host != nil ? t("common.save") : t("mailhost.connectBtn")).bold() }
                        .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || url.trimmingCharacters(in: .whitespaces).isEmpty || (host == nil && key.trimmingCharacters(in: .whitespaces).isEmpty))
                }
            }
        }
        .onAppear {
            guard let h = host else { return }
            name = h.name
            kind = h.kind
            url = h.url
            smtp = h.smtp_host
            port = "\(h.smtp_port)"
        }
    }

    func save() async throws {
        var body: [String: JSONValue] = [
            "name": .string(name.trimmingCharacters(in: .whitespaces)), "kind": .string(kind),
            "url": .string(url.trimmingCharacters(in: .whitespaces)), "smtp_port": .number(Double(Int(port) ?? 587)),
        ]
        let k = key.trimmingCharacters(in: .whitespaces)
        if !k.isEmpty { body["api_key"] = .string(k) }
        let h = smtp.trimmingCharacters(in: .whitespaces)
        if !h.isEmpty { body["smtp_host"] = .string(h) }
        if let host {
            let _: JSONValue = try await app.api.patch("/api/mail-hosts/\(host.id)", JSONValue.object(body))
        } else {
            let _: JSONValue = try await app.api.post("/api/orgs/\(app.org!.id)/mail-hosts", JSONValue.object(body))
        }
        dismiss()
    }
}

/// Create a mailbox on a mail host; Genesis X adds it as a mail server.
private struct NewMailboxForm: View {
    let host: MailHost
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var local = ""
    @State private var domain = ""
    @State private var display = ""
    @State private var quota = "1024"
    @State private var name = ""
    @State private var allowed = ""

    var body: some View {
        NavigationStack {
            Remote(load: { try await app.api.get("/api/mail-hosts/\(host.id)/domains") as [MailDomain] }) { domains, _ in
                let active = domains.filter(\.active)
                Form {
                    Section {
                        TextField("billing", text: $local).font(.mono(14)).plainInput().accessibilityIdentifier("mailbox-local")
                        Picker(t("mailhost.domain"), selection: $domain) {
                            ForEach(active) { Text("@\($0.domain)").tag($0.domain) }
                        }
                    } header: { Text(t("mailhost.address")) } footer: { Text(t("mailhost.newMailboxSub", ["name": host.name, "kind": host.kindLabel])) }
                    Section {
                        TextField(t("mailhost.displayName"), text: $display, prompt: Text(t("mailhost.displayName")))
                        HStack {
                            Text(t("mailhost.quota"))
                            Spacer()
                            TextField("1024", text: Binding(get: { quota }, set: { quota = $0.filter(\.isNumber) })).font(.mono(14)).keyboardType(.numberPad).multilineTextAlignment(.trailing)
                        }
                    } footer: { Text(t("mailhost.quotaHint")) }
                    Section {
                        TextField(t("mailhost.serverName"), text: $name, prompt: Text(local.isEmpty ? "billing" : local.lowercased()))
                    } header: { Text(t("mailhost.serverName")) } footer: { Text(t("mailhost.serverNameHint")) }
                    Section {
                        TextField("example.com\nboss@partner.io", text: $allowed, axis: .vertical).font(.mono(13)).lineLimit(2...8).plainInput()
                    } header: { Text(t("email.allowed")) } footer: { Text(t("email.allowedHint")) }
                }
                .onAppear { if domain.isEmpty { domain = active.first?.domain ?? "" } }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("mailhost.newMailboxIn", ["name": host.name]))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: save) { Text(t("mailhost.create")).bold() }
                        .disabled(local.trimmingCharacters(in: .whitespaces).isEmpty || domain.isEmpty || quota.isEmpty)
                }
            }
        }
    }

    func save() async throws {
        var body: [String: JSONValue] = [
            "local_part": .string(local.trimmingCharacters(in: .whitespaces)), "domain": .string(domain),
            "quota_mb": .number(Double(Int(quota) ?? 0)),
            "allowed_recipients": .array(allowed.split(whereSeparator: { $0 == "\n" || $0 == "," }).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.map { .string($0) }),
        ]
        let d = display.trimmingCharacters(in: .whitespaces)
        if !d.isEmpty { body["display_name"] = .string(d) }
        let n = name.trimmingCharacters(in: .whitespaces)
        if !n.isEmpty { body["name"] = .string(n) }
        let _: JSONValue = try await app.api.post("/api/mail-hosts/\(host.id)/mailboxes", JSONValue.object(body))
        dismiss()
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
