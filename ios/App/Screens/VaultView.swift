import GXKit
import SwiftUI

/// Logins, passkeys and API keys of the organization's vault that the person can see.
/// Agents use them without seeing them; people see secrets after Face ID.
struct VaultView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var adding = false
    @State private var tick = 0

    var body: some View {
        let org = app.screenOrg
        VaultGate {
            list(org)
        }
        .gxBackground()
        .searchBar(text: $query, prompt: t("vault.search"))
        .navigationTitle(t("nav.vault"))
        .toolbar {
            if app.vaultOpen == true {
                ToolbarItem(placement: .primaryAction) { Button { adding = true } label: { Image(systemName: "plus") } }
                ToolbarItem(placement: .automatic) { VaultLockButton() }
            }
        }
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { VaultEditView(item: nil) }
    }

    func list(_ org: Me.Org) -> some View {
        Remote(id: "\(org.id)-\(tick)", load: { try await app.api.vault(org: org.id) }) { items, reload in
            let shown = filter(items)
            List {
                if items.isEmpty {
                    EmptyState(title: t("vault.none"), message: t("vault.noneBody"), systemImage: "lock").gxRow()
                }
                ForEach(shown) { i in
                    NavigationLink {
                        VaultItemView(id: i.id, onChange: { await reload() })
                    } label: {
                        VaultRow(item: i)
                    }
                    .gxRow()
                }
                #if os(iOS)
                Text(t("ios.vault.autofillHint")).font(.gx(12)).foregroundStyle(GX.text3).gxRow()
                #endif
                Text(t("vault.subtitle")).font(.gx(12)).foregroundStyle(GX.text3).gxRow()
            }
            .listStyle(.plain)
            .refreshable { await reload() }
            .task(id: items) {
                #if os(iOS)
                await CredentialIdentities.sync(items)
                #endif
            }
        }
    }

    func filter(_ items: [VaultItem]) -> [VaultItem] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return items }
        return items.filter { i in
            ([i.name, i.username ?? "", i.env_name ?? ""] + (i.sites ?? [])).contains { $0.lowercased().contains(q) }
        }
    }
}

/// "Only me", "Team · Platform", "Organization".
func vaultScope(_ i: VaultItem) -> String {
    switch i.scope {
    case .personal: return t("vault.scope.personal")
    case .team: return [t("vault.scope.team"), i.team_name].compactMap { $0 }.joined(separator: " · ")
    case .org: return t("vault.scope.org")
    }
}

func vaultIcon(_ i: VaultItem) -> String {
    if i.kind == .api_key { return "key.horizontal" }
    return (i.passkeys ?? []).isEmpty ? "person.badge.key" : "person.badge.shield.checkmark"
}

private struct VaultRow: View {
    let item: VaultItem

    var body: some View {
        HStack(spacing: 12) {
            IconTile(systemName: vaultIcon(item), size: 34)
            VStack(alignment: .leading, spacing: 3) {
                Text(item.name).font(.gx(15, .medium)).lineLimit(1)
                Text(detail).font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
            }
            Spacer()
            TagView(vaultScope(item))
        }
        .padding(.vertical, 3)
    }

    var detail: String {
        if item.hidden == true { return t("agent.vault.hidden") }
        if item.kind == .api_key { return "$\(item.env_name ?? "")" }
        let sites = (item.sites ?? []).joined(separator: ", ")
        return [item.username, sites.isEmpty ? t("vault.noSite") : sites].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// One item: its username, its secret and one-time code after Face ID, its sites,
/// passkeys and the agents that may use it.
struct VaultItemView: View {
    let id: ID
    var onChange: () async -> Void = {}

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var tick = 0
    @State private var editing = false
    @State private var granting = false

    var body: some View {
        VaultGate { detail }
            .gxBackground()
            .inlineTitle()
    }

    var detail: some View {
        Remote(id: tick, load: { try await app.api.get("/api/vault/\(id)") as VaultItem }) { item, reload in
            List {
                Section {
                    HStack(spacing: 12) {
                        IconTile(systemName: vaultIcon(item), size: 40)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(item.name).font(.gx(18, .semibold))
                            Text([t("vault.kind.\(item.kind.rawValue)"), vaultScope(item)].joined(separator: " · "))
                                .font(.gx(12.5)).foregroundStyle(GX.text2)
                        }
                    }
                    .padding(.vertical, 4)
                }
                .gxRow()

                if item.kind == .login, let user = item.username, !user.isEmpty {
                    Section { field(t("vault.username"), user) }.gxRow()
                }
                if item.has_secret == true {
                    Section {
                        SecretRow(item: item, label: item.kind == .api_key ? t("vault.apiKey") : t("vault.password"))
                    } footer: { Text(t("vault.shownLogged")) }
                    .gxRow()
                }
                if item.has_totp == true, item.can_manage {
                    Section { TotpRow(item: item) }.gxRow()
                }
                if item.kind == .api_key, let env = item.env_name {
                    Section { field(t("vault.envName"), "$\(env)") } footer: { Text(t("vault.envHint")) }.gxRow()
                }
                if item.kind == .login {
                    Section {
                        if (item.sites ?? []).isEmpty {
                            Text(t("vault.noSiteWarn")).font(.gx(13)).foregroundStyle(GX.warn)
                        }
                        ForEach(item.sites ?? [], id: \.self) { s in
                            Label(s, systemImage: "globe").font(.mono(13.5))
                        }
                    } header: { SectionLabel(t("vault.sites")) }
                    .gxRow()

                    Section {
                        if (item.passkeys ?? []).isEmpty {
                            Text(t("vault.noPasskeys")).font(.gx(13)).foregroundStyle(GX.text2)
                        }
                        ForEach(item.passkeys ?? []) { p in
                            VStack(alignment: .leading, spacing: 3) {
                                Text(p.rp_id).font(.mono(14, .medium))
                                Text([p.user_name, p.last_used_at.map { t("time.ago", ["t": Fmt.ago($0)]) } ?? t("time.never")].filter { !$0.isEmpty }.joined(separator: " · "))
                                    .font(.gx(12)).foregroundStyle(GX.text3)
                            }
                            .swipeActions {
                                if item.can_manage {
                                    ActionButton(t("common.delete"), role: .destructive, confirm: t("vault.deletePasskeyConfirm", ["site": p.rp_id])) {
                                        try await app.api.deletePasskey(item: item.id, passkey: p.id)
                                        await reload()
                                        await onChange()
                                    }
                                }
                            }
                        }
                    } header: { SectionLabel(t("vault.passkeys")) }
                    .gxRow()
                }

                Section {
                    if (item.agents ?? []).isEmpty {
                        Text(t("vault.agentsNone")).font(.gx(13)).foregroundStyle(GX.text2)
                    }
                    ForEach(item.agents ?? []) { a in Label(a.name, systemImage: "cpu") }
                    if item.can_manage {
                        Button { granting = true } label: { Label(t("agent.vault.give"), systemImage: "plus") }
                    }
                } header: { SectionLabel(t("vault.agents")) }
                .gxRow()

                if let notes = item.notes, !notes.isEmpty {
                    Section { Text(notes).font(.gx(14)).textSelection(.enabled) } header: { SectionLabel(t("vault.notes")) }.gxRow()
                }
                Section {
                    if let by = item.created_agent_name ?? item.created_by {
                        Text(t("vault.savedBy", ["name": by])).font(.gx(12)).foregroundStyle(GX.text3)
                    }
                    if !item.can_manage {
                        Text(t("vault.manageOnly")).font(.gx(12)).foregroundStyle(GX.text3)
                    }
                }
                .gxRow()
            }
            .listStyle(.plain)
            .refreshable { await reload() }
            .toolbar {
                if item.can_manage {
                    ToolbarItem(placement: .primaryAction) { Button(t("common.edit")) { editing = true } }
                }
            }
            .sheet(isPresented: $editing, onDismiss: {
                tick += 1
                Task { await onChange() }
            }) {
                VaultEditView(item: item, onDelete: { dismiss() })
            }
            .sheet(isPresented: $granting, onDismiss: {
                tick += 1
                Task { await onChange() }
            }) {
                VaultGrantView(item: item)
            }
        }
    }

    func field(_ label: String, _ value: String) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 3) {
                Text(label).font(.gx(12)).foregroundStyle(GX.text3)
                Text(value).font(.mono(14.5)).textSelection(.enabled)
            }
            Spacer()
            CopyButton(text: value, label: "").labelStyle(.iconOnly)
        }
    }
}

extension VaultItem {
    var created_agent_name: String? { created_by_agent?.name }
}

/// A password or key, dots until Face ID unlocks it. Each reveal is audited.
private struct SecretRow: View {
    let item: VaultItem
    let label: String

    @Environment(AppModel.self) private var app
    @State private var secret: String?
    @State private var error: String?
    @State private var copied = false

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 3) {
                Text(label).font(.gx(12)).foregroundStyle(GX.text3)
                Text(secret ?? String(repeating: "•", count: 12)).font(.mono(14.5)).textSelection(.enabled).lineLimit(3)
            }
            Spacer()
            if item.can_manage {
                Button {
                    if secret != nil { secret = nil } else { Task { _ = await unlock() } }
                } label: { Image(systemName: secret == nil ? "eye" : "eye.slash") }
                .buttonStyle(.borderless)
                Button {
                    Task {
                        guard let s = await unlock() else { return }
                        Clipboard.copy(s)
                        copied = true
                        try? await Task.sleep(for: .seconds(1.5))
                        copied = false
                    }
                } label: { Image(systemName: copied ? "checkmark" : "doc.on.doc") }
                .buttonStyle(.borderless)
            }
        }
        .errorAlert($error)
        // Hidden again when the screen goes away.
        .onDisappear { secret = nil }
    }

    func unlock() async -> String? {
        if let secret { return secret }
        guard await Biometrics.confirm(t("ios.vault.unlockReason", ["name": item.name])) else { return nil }
        do {
            let s = try await app.api.revealSecret(item.id)
            secret = s
            return s
        } catch {
            app.check(error)
            self.error = error.localizedDescription
            return nil
        }
    }
}

/// The current one-time code, after Face ID, refreshed as each one runs out.
private struct TotpRow: View {
    let item: VaultItem

    @Environment(AppModel.self) private var app
    @State private var code: VaultCode?
    @State private var until = Date()
    @State private var error: String?

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 3) {
                Text(t("vault.totp")).font(.gx(12)).foregroundStyle(GX.text3)
                if let code {
                    TimelineView(.periodic(from: .now, by: 1)) { ctx in
                        let left = max(0, Int(until.timeIntervalSince(ctx.date).rounded(.up)))
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Text(grouped(code.code)).font(.mono(22, .semibold)).textSelection(.enabled)
                            Text(t("vault.codeLeft", ["s": left])).font(.mono(11.5)).foregroundStyle(left <= 5 ? GX.warn : GX.text3)
                        }
                    }
                } else {
                    Text("••• •••").font(.mono(14.5))
                }
            }
            Spacer()
            if let code {
                CopyButton(text: code.code, label: "").labelStyle(.iconOnly).buttonStyle(.borderless)
            } else {
                Button(t("vault.showCode")) { Task { await show() } }.buttonStyle(SmallButtonStyle())
            }
        }
        .errorAlert($error)
        .task(id: code?.code) {
            // Fetch the next code when this one runs out, while the row is on screen.
            guard code != nil else { return }
            try? await Task.sleep(for: .seconds(max(1, until.timeIntervalSinceNow + 0.5)))
            if !Task.isCancelled { await fetch() }
        }
        .onDisappear { code = nil }
    }

    func grouped(_ c: String) -> String {
        c.count == 6 ? "\(c.prefix(3)) \(c.suffix(3))" : c
    }

    func show() async {
        guard await Biometrics.confirm(t("ios.vault.unlockReason", ["name": item.name])) else { return }
        await fetch()
    }

    func fetch() async {
        do {
            let c = try await app.api.totpCode(item.id)
            until = Date().addingTimeInterval(TimeInterval(c.expires_in))
            code = c
        } catch {
            app.check(error)
            self.error = error.localizedDescription
        }
    }
}

/// Adds or changes a login or an API key.
struct VaultEditView: View {
    let item: VaultItem?
    var onDelete: () -> Void = {}

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var kind: VaultItem.Kind = .login
    @State private var name = ""
    @State private var scope: VaultItem.Scope = .personal
    @State private var team = ""
    @State private var username = ""
    @State private var secret = ""
    @State private var showSecret = false
    @State private var totp = ""
    @State private var clearTotp = false
    @State private var sites = ""
    @State private var envName = ""
    @State private var notes = ""
    @State private var agents: Set<ID> = []
    @State private var loaded = false

    var body: some View {
        SheetStack {
            Remote(load: { try await app.api.get("/api/orgs/\(app.screenOrg.id)/agents") as [Agent] }) { all, _ in
                let mine = all.filter { $0.can_manage != false }
                form(mine)
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(item == nil ? t("vault.newTitle") : item!.name)
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: save) { Text(item == nil ? t("vault.create") : t("common.save")).bold() }
                        .disabled(!valid)
                }
            }
        }
        .onAppear(perform: fill)
    }

    var valid: Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty && (scope != .team || !team.isEmpty)
            && (kind == .login || item != nil || !secret.isEmpty)
    }

    @ViewBuilder func form(_ mine: [Agent]) -> some View {
        Form {
            if item == nil {
                Section {
                    Picker(t("vault.kind"), selection: $kind) {
                        Text(t("vault.kind.login")).tag(VaultItem.Kind.login)
                        Text(t("vault.kind.api_key")).tag(VaultItem.Kind.api_key)
                    }
                    .pickerStyle(.segmented)
                } footer: { Text(kind == .login ? t("vault.kind.loginSub") : t("vault.kind.apiKeySub")) }
            }
            Section {
                TextField(kind == .login ? "GitHub" : "OpenAI", text: $name).font(.gx(15))
            } header: { Text(t("col.name")) }
            Section {
                Picker(t("vault.scope"), selection: $scope) {
                    Text(t("vault.scope.personal")).tag(VaultItem.Scope.personal)
                    if !(app.org?.teams ?? []).isEmpty { Text(t("vault.scope.team")).tag(VaultItem.Scope.team) }
                    Text(t("vault.scope.org")).tag(VaultItem.Scope.org)
                }
                if scope == .team {
                    Picker(t("vault.scope.team"), selection: $team) {
                        ForEach(app.org?.teams ?? []) { Text($0.name).tag($0.id) }
                    }
                }
            } footer: { Text(t("vault.scopeHint")) }

            if kind == .login {
                Section(t("vault.username")) {
                    TextField("alice@example.com", text: $username).font(.mono(14.5)).noCapitalization().autocorrectionDisabled().contentKind(.username)
                }
            }
            Section {
                HStack {
                    Group {
                        if showSecret {
                            TextField(item?.has_secret == true ? t("vault.keep") : "", text: $secret)
                        } else {
                            SecureField(item?.has_secret == true ? t("vault.keep") : "", text: $secret)
                        }
                    }
                    .font(.mono(14.5)).noCapitalization().autocorrectionDisabled()
                    Button { showSecret.toggle() } label: { Image(systemName: showSecret ? "eye.slash" : "eye") }.buttonStyle(.borderless)
                    if kind == .login {
                        Button(t("vault.generate")) {
                            secret = Vault.generatePassword()
                            showSecret = true
                        }
                        .buttonStyle(.borderless)
                    }
                }
            } header: { Text(kind == .login ? t("vault.password") : t("vault.apiKey")) }

            if kind == .login {
                Section {
                    if item?.has_totp == true, !clearTotp {
                        TextField(t("vault.keep"), text: $totp).font(.mono(14)).noCapitalization().autocorrectionDisabled()
                        Button(t("ios.vault.clearTotp"), role: .destructive) { clearTotp = true; totp = "" }
                    } else {
                        TextField(t("vault.totpPh"), text: $totp).font(.mono(14)).noCapitalization().autocorrectionDisabled()
                    }
                } header: { Text(t("vault.totp")) } footer: { Text(t("vault.totpHint")) }
                Section {
                    TextField(t("vault.sitesPh"), text: $sites, axis: .vertical).lineLimit(2...8).font(.mono(14)).noCapitalization().autocorrectionDisabled()
                        .keyboard(.url)
                } header: { Text(t("vault.sites")) } footer: { Text(t("vault.sitesHint")) }
            } else {
                Section {
                    TextField(Vault.envGuess(name), text: $envName).font(.mono(14)).noCapitalization().autocorrectionDisabled()
                } header: { Text(t("vault.envName")) } footer: { Text(t("vault.envHint")) }
            }
            Section(t("vault.notes")) {
                TextField("", text: $notes, axis: .vertical).lineLimit(2...8).font(.gx(14))
            }
            if item == nil {
                Section(t("vault.agents")) {
                    if mine.isEmpty { Text(t("vault.agentsNone")).foregroundStyle(GX.text2) }
                    ForEach(mine) { a in
                        Toggle(a.name, isOn: Binding(get: { agents.contains(a.id) }, set: { on in
                            if on { agents.insert(a.id) } else { agents.remove(a.id) }
                        }))
                    }
                }
            }
            if let item {
                Section {
                    ActionButton(t("common.delete"), role: .destructive, confirm: t("vault.deleteConfirm", ["name": item.name])) {
                        try await app.api.deleteVaultItem(item.id)
                        dismiss()
                        onDelete()
                    }
                }
            }
        }
    }

    func fill() {
        guard !loaded else { return }
        loaded = true
        guard let i = item else {
            team = app.org?.teams.first?.id ?? ""
            return
        }
        kind = i.kind
        name = i.name
        scope = i.scope
        team = i.team_id ?? app.org?.teams.first?.id ?? ""
        username = i.username ?? ""
        sites = (i.sites ?? []).joined(separator: "\n")
        envName = i.env_name ?? ""
        notes = i.notes ?? ""
    }

    func save() async throws {
        let siteList = sites.split(whereSeparator: { $0 == "\n" || $0 == "," }).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        var input = VaultItemInput(name: name.trimmingCharacters(in: .whitespaces), scope: scope, team_id: scope == .team ? team : nil, notes: notes)
        if kind == .login {
            input.username = username
            input.sites = siteList
            if !totp.isEmpty { input.totp = totp } else if clearTotp { input.totp = "" }
        } else {
            input.env_name = envName.isEmpty ? nil : envName
        }
        if !secret.isEmpty { input.secret = secret }
        if let item {
            _ = try await app.api.updateVaultItem(item.id, input)
        } else {
            input.kind = kind
            input.agents = Array(agents)
            _ = try await app.api.createVaultItem(org: app.screenOrg.id, input)
        }
        dismiss()
    }
}

/// Which agents may use an item.
private struct VaultGrantView: View {
    let item: VaultItem

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var picked: Set<ID> = []

    var body: some View {
        SheetStack {
            Remote(load: { try await app.api.get("/api/orgs/\(app.screenOrg.id)/agents") as [Agent] }) { all, _ in
                let mine = all.filter { $0.can_manage != false }
                Form {
                    Section {
                        if mine.isEmpty { Text(t("vault.agentsNone")).foregroundStyle(GX.text2) }
                        ForEach(mine) { a in
                            Toggle(isOn: Binding(get: { picked.contains(a.id) }, set: { on in
                                if on { picked.insert(a.id) } else { picked.remove(a.id) }
                            })) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(a.name)
                                    if !a.tools.contains("vault") { Text(t("agent.vault.off")).font(.gx(11.5)).foregroundStyle(GX.warn) }
                                }
                            }
                        }
                    } footer: { Text(t("agent.vault.body")) }
                }
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: {
                            // Agents this person cannot manage keep what they were given.
                            let others = (item.agents ?? []).map(\.id).filter { id in !mine.contains { $0.id == id } }
                            _ = try await app.api.setVaultAgents(item.id, agents: Array(picked) + others)
                            dismiss()
                        }) { Text(t("common.save")).bold() }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("vault.agents"))
            .inlineTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } } }
        }
        .onAppear { picked = Set((item.agents ?? []).map(\.id)) }
    }
}

/// The vault items an agent may use (an agent's screen).
struct AgentVaultView: View {
    let agent: Agent

    @Environment(AppModel.self) private var app
    @State private var picking = false
    @State private var tick = 0

    var body: some View {
        VaultGate { list }
            .gxBackground()
            .navigationTitle(t("agent.tab.vault"))
            .toolbar {
                if agent.can_manage != false, app.vaultOpen == true {
                    ToolbarItem(placement: .primaryAction) { Button { picking = true } label: { Image(systemName: "plus") } }
                }
            }
    }

    var list: some View {
        Remote(id: tick, load: { try await app.api.get("/api/agents/\(agent.id)/vault") as [VaultItem] }) { items, reload in
            List {
                if !agent.tools.contains("vault") {
                    Label(t("agent.vault.off"), systemImage: "exclamationmark.triangle").font(.gx(13)).foregroundStyle(GX.warn).gxRow()
                }
                if items.isEmpty { EmptyState(title: t("agent.vault.none"), systemImage: "lock").gxRow() }
                ForEach(items) { i in
                    VaultRow(item: i)
                        .gxRow()
                        .swipeActions {
                            if agent.can_manage != false {
                                ActionButton(t("agent.vault.remove"), role: .destructive) {
                                    let _: [VaultItem] = try await app.api.put("/api/agents/\(agent.id)/vault", ["items": .array(items.filter { $0.id != i.id }.map { .string($0.id) })] as JSONValue)
                                    await reload()
                                }
                            }
                        }
                }
                Text(t("agent.vault.body")).font(.gx(12)).foregroundStyle(GX.text3).gxRow()
            }
            .listStyle(.plain)
            .refreshable { await reload() }
            .sheet(isPresented: $picking, onDismiss: { tick += 1 }) { AgentVaultPick(agent: agent, have: items.map(\.id)) }
        }
    }
}

private struct AgentVaultPick: View {
    let agent: Agent
    let have: [ID]

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var picked: Set<ID> = []

    var body: some View {
        SheetStack {
            Remote(load: { try await app.api.vault(org: app.screenOrg.id) }) { all, _ in
                let mine = all.filter(\.can_manage)
                Form {
                    if mine.isEmpty { EmptyState(title: t("vault.none"), message: t("vault.noneBody"), systemImage: "lock") }
                    ForEach(mine) { i in
                        Toggle(isOn: Binding(get: { picked.contains(i.id) }, set: { on in
                            if on { picked.insert(i.id) } else { picked.remove(i.id) }
                        })) { VaultRow(item: i) }
                    }
                }
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: {
                            // Items this person cannot manage stay given.
                            let kept = have.filter { id in !mine.contains { $0.id == id } }
                            let ids = Array(picked) + kept
                            let _: [VaultItem] = try await app.api.put("/api/agents/\(agent.id)/vault", ["items": .array(ids.map { .string($0) })] as JSONValue)
                            dismiss()
                        }) { Text(t("common.save")).bold() }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("agent.vault.pickTitle", ["name": agent.name]))
            .inlineTitle()
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } } }
        }
        .onAppear { picked = Set(have) }
    }
}
