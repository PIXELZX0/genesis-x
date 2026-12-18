import GXKit
import SwiftUI

/// One agent, loaded once and shared by its sub-pages so edits show everywhere.
@Observable @MainActor
final class AgentStore {
    let id: String
    var agent: Agent?
    var error: Error?

    init(id: String) { self.id = id }

    func reload(_ app: AppModel) async {
        do {
            agent = try await app.api.get("/api/agents/\(id)")
            error = nil
        } catch {
            app.check(error)
            if agent == nil { self.error = error }
        }
    }
}

/// An agent's summary and the way into its settings (design: 07-iphone-agent).
struct AgentDetailView: View {
    let id: String
    @Environment(AppModel.self) private var app
    @State private var store: AgentStore
    @State private var task = false
    @State private var chat: String?

    init(id: String) {
        self.id = id
        _store = State(initialValue: AgentStore(id: id))
    }

    var body: some View {
        Group {
            if let a = store.agent {
                content(a)
            } else if let e = store.error {
                ErrorText(e).padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ProgressView().tint(GX.text2).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .gxBackground()
        .task(id: id) {
            while !Task.isCancelled {
                await store.reload(app)
                try? await Task.sleep(for: .seconds(10))
            }
        }
        .navigationTitle(store.agent?.name ?? "")
        .inlineTitle()
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                ActionButton(action: {
                    let s: Created = try await app.api.post("/api/agents/\(id)/sessions")
                    chat = s.id
                }) { Image(systemName: "bubble.left") }
                .accessibilityLabel(t("agent.openChat"))
                Button { task = true } label: { Image(systemName: "play") }.accessibilityLabel(t("agent.runTask"))
            }
        }
        .sheet(isPresented: $task) {
            if let a = store.agent { RunTaskView(agent: a) { chat = $0 } }
        }
        .navigationDestination(item: $chat) { ConversationView(id: $0) }
    }

    func content(_ a: Agent) -> some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 8) {
                    CharacterView(character: a.character, color: a.character_color, size: 88, working: a.status == "running")
                    HStack(spacing: 10) {
                        StatusDot(a.status == "running" ? "active" : "idle", size: 9)
                        Text(a.name).font(.gx(26, .semibold)).foregroundStyle(GX.text1)
                    }
                    if !a.description.isEmpty { Text(a.description).font(.gx(15)).foregroundStyle(GX.text2) }
                    FlowTags(tags: [a.model, a.provider?.name, teamName(a)].compactMap { $0 })
                    HStack(spacing: 10) {
                        stat(Fmt.compact((a.usage_today?.input_tokens ?? 0) + (a.usage_today?.output_tokens ?? 0)), t("ios.agent.tokensToday"))
                        stat(cacheShare(a), t("chat.cache"))
                        stat(a.last_active.map { Fmt.ago($0) } ?? "—", t("col.active"))
                    }
                    .padding(.top, 6)
                }
                .padding(.vertical, 6)
            }
            .listRowBackground(GX.bg)
            .listRowSeparator(.hidden)

            Section {
                link("gearshape", t("agent.tab.settings"), "\(a.tools.count) \(t("agent.tools").lowercased())") { AgentSettingsView(store: store) }
                link("server.rack", t("col.vms"), "\(a.vms.count)") { AgentComputersView(store: store) }
                link("brain", t("agent.tab.memory"), "") { AgentMemoryView(agent: a) }
                link("lock", t("agent.tab.vault"), "") { AgentVaultView(agent: a) }
                link("clock.arrow.circlepath", t("agent.tab.runs"), "") { AgentRunsView(agent: a) }
                link("gauge.medium", t("agent.tab.harness"), "") { AgentHarnessView(store: store) }
            } header: { SectionLabel(t("ios.agent.agent")) }
            .listRowBackground(GX.bg)

            Section {
                link("book", t("agent.tab.skills"), a.harness?.skills == nil ? t("ios.agent.allSkills") : "\(a.harness?.skills?.count ?? 0)") { AgentSkillsView(store: store) }
                link("puzzlepiece.extension", t("agent.tab.plugins"), "") { AgentPluginsView(agent: a) }
                link("powerplug", t("agent.tab.mcp"), "") { AgentMcpView(agent: a) }
                link("arrow.left.arrow.right", t("ios.agent.hooks"), "") { AgentHooksView(agent: a) }
                link("bubble.left.and.text.bubble.right", t("agent.tab.channels"), "") { AgentChannelsView(agent: a) }
                link("timer", t("agent.tab.schedules"), "") { AgentSchedulesView(agent: a) }
                link("link", t("agent.tab.webhooks"), "") { AgentWebhooksView(agent: a) }
                link("checklist", t("agent.tab.evals"), "") { AgentEvalsView(agent: a) }
            } header: { SectionLabel(t("ios.agent.extensions")) }
            .listRowBackground(GX.bg)
        }
        .listStyle(.plain)
        .refreshable { await store.reload(app) }
    }

    func teamName(_ a: Agent) -> String? {
        guard let id = a.team_id else { return nil }
        return app.org?.teams.first { $0.id == id }?.name
    }

    func cacheShare(_ a: Agent) -> String {
        guard let w = a.usage_week, w.input_tokens > 0 else { return "—" }
        return Fmt.percent(Double(w.cache_read_tokens ?? 0) / Double(w.input_tokens))
    }

    func stat(_ v: String, _ l: String) -> some View {
        Card(padding: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(v).font(.mono(18)).foregroundStyle(GX.text1).lineLimit(1).minimumScaleFactor(0.6)
                Text(l).font(.gx(11.5)).foregroundStyle(GX.text2).lineLimit(1)
            }
        }
    }

    func link<D: View>(_ icon: String, _ title: String, _ value: String, @ViewBuilder destination: @escaping () -> D) -> some View {
        NavigationLink {
            destination()
        } label: {
            HStack(spacing: 12) {
                Image(systemName: icon).font(.system(size: 16)).foregroundStyle(GX.text2).frame(width: 22)
                Text(title).font(.gx(15.5)).foregroundStyle(GX.text1)
                Spacer()
                Text(value).font(.gx(13.5)).foregroundStyle(GX.text3)
            }
            .padding(.vertical, 4)
        }
    }
}

/// Tags that wrap onto more lines.
struct FlowTags: View {
    let tags: [String]

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(tags, id: \.self) { TagView($0) }
        }
    }
}

/// Lays children out left to right, wrapping when a row is full.
struct FlowLayout: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0, row: CGFloat = 0, maxX: CGFloat = 0
        for s in subviews {
            let size = s.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > width {
                x = 0
                y += row + spacing
                row = 0
            }
            x += size.width + spacing
            maxX = max(maxX, x - spacing)
            row = max(row, size.height)
        }
        return CGSize(width: min(maxX, width), height: y + row)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY, row: CGFloat = 0
        for s in subviews {
            let size = s.sizeThatFits(.unspecified)
            if x > bounds.minX && x + size.width > bounds.maxX {
                x = bounds.minX
                y += row + spacing
                row = 0
            }
            s.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
            x += size.width + spacing
            row = max(row, size.height)
        }
    }
}

/// Start a task: the agent works on the prompt in a new session.
struct RunTaskView: View {
    let agent: Agent
    let started: (String) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var prompt = ""

    var body: some View {
        SheetStack {
            Form {
                Section {
                    TextField(t("agent.describeTask"), text: $prompt, axis: .vertical).lineLimit(5...14)
                } footer: { Text(t("agent.runTaskSub")) }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("agent.runTaskTitle", ["name": agent.name]))
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: {
                        struct R: Decodable { let session_id: String }
                        let r: R = try await app.api.post("/api/agents/\(agent.id)/tasks", ["prompt": JSONValue.string(prompt)] as JSONValue)
                        dismiss()
                        started(r.session_id)
                    }) { Text(t("agent.startTask")).bold() }
                    .disabled(prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}

/// Name, model, instructions, tools and permissions.
struct AgentSettingsView: View {
    let store: AgentStore
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var f: Draft?
    @State private var saved = false
    @State private var deleted = false

    struct Draft: Equatable {
        var name, summary, systemPrompt, model: String
        var team: String
        var credential: String
        var effort: String?
        var tools: [String]
        var perms: Perms
        var mailServer: String?
        var character: String
        var color: String?

        init(_ a: Agent) {
            name = a.name
            summary = a.description
            systemPrompt = a.system_prompt
            model = a.model
            team = a.team_id ?? ""
            credential = a.credential_id ?? ""
            effort = a.effort
            tools = a.tools
            perms = a.permissions
            mailServer = a.mail_server_id
            character = Characters.known(a.character)
            color = a.character_color
        }
    }

    static let toolGroups: [(id: String, label: String, sub: String, icon: String)] = [
        ("shell", "tools.shell", "bash", "terminal"),
        ("files", "tools.files", "tools.files.sub", "doc.text"),
        ("browser", "tools.browser", "Firefox", "globe"),
        ("desktop", "tools.desktop", "tools.desktop.sub", "display"),
        ("mcp", "tools.mcp", "tools.mcp.sub", "powerplug"),
        ("memory", "tools.memory", "tools.memory.sub", "brain"),
        ("email", "tools.email", "send_email · read_email", "envelope"),
        ("vault", "tools.vault", "tools.vault.sub", "lock"),
        ("device", "tools.device", "tools.device.sub", "iphone"),
        ("artifacts", "tools.artifacts", "tools.artifacts.sub", "square.on.circle"),
    ]
    static let efforts = ["low", "medium", "high", "xhigh", "max"]

    var body: some View {
        let a = store.agent!
        let ro = a.can_manage == false
        Remote(load: { () async throws -> ([Provider], [MailServer]) in
            async let p: [Provider] = app.api.chatProviders(org: app.org!.id)
            let m: [MailServer] = (try? await app.api.get("/api/orgs/\(app.org!.id)/mail-servers")) ?? []
            return (try await p, m)
        }) { data, _ in
            let (providers, mail) = data
            Form {
                if f != nil { Group { fields(a, providers: providers, mail: mail) }.disabled(ro) }
                if !ro {
                    Section {
                        ActionButton(t("agent.delete"), role: .destructive, confirm: t("agent.deleteConfirm", ["name": a.name])) {
                            let _: JSONValue = try await app.api.delete("/api/agents/\(a.id)")
                            deleted = true
                        }
                    } footer: { Text(t("agent.deleteBody")) }
                }
            }
            .scrollContentBackground(.hidden)
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.settings"))
        .onAppear { if f == nil { f = Draft(a) } }
        .toolbar {
            if !ro {
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: save) { Text(saved ? t("agent.saved") : t("common.save")).bold() }
                        .disabled(f == nil || f == Draft(a))
                }
            }
        }
        .onChange(of: deleted) { if deleted { dismiss() } }
    }

    @ViewBuilder func fields(_ a: Agent, providers: [Provider], mail: [MailServer]) -> some View {
        let binding = Binding(get: { f! }, set: { f = $0; saved = false })
        let provider = providers.first { $0.id == binding.wrappedValue.credential }
        // Servers without characters would not keep the choice.
        if a.character != nil {
            Section(t("agent.character")) {
                CharacterPicker(selection: binding.character, color: binding.wrappedValue.color)
                CharacterColorPicker(character: binding.wrappedValue.character, selection: binding.color)
            }
        }
        Section {
            TextField(t("common.name"), text: binding.name)
            TeamPicker(selection: binding.team, allowNone: app.isAdmin)
            TextField(t("agent.descriptionPh"), text: binding.summary)
        }
        Section {
            Picker(t("common.provider"), selection: binding.credential) {
                ForEach(providers) { Text($0.name).tag($0.id) }
            }
            ModelPicker(models: provider?.models ?? [], value: binding.model)
            if provider?.kind != "echo" {
                Picker(t("agent.effort"), selection: binding.effort) {
                    Text(t("effort.default")).tag(String?.none)
                    ForEach(Self.efforts, id: \.self) { Text($0).tag(String?.some($0)) }
                }
            }
        }
        Section(t("agent.systemPrompt")) {
            TextField(t("agent.systemPromptPh"), text: binding.systemPrompt, axis: .vertical).lineLimit(4...20).font(.gx(14))
        }
        Section(t("agent.tools")) {
            ForEach(Self.toolGroups, id: \.id) { g in
                Toggle(isOn: Binding(get: { binding.wrappedValue.tools.contains(g.id) }, set: { on in
                    var d = binding.wrappedValue
                    d.tools = on ? d.tools + [g.id] : d.tools.filter { $0 != g.id }
                    binding.wrappedValue = d
                })) {
                    Label {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(t(g.label))
                            Text(L.has(g.sub) ? t(g.sub) : g.sub).font(.mono(11)).foregroundStyle(GX.text3)
                        }
                    } icon: { Image(systemName: g.icon) }
                }
            }
            if binding.wrappedValue.tools.contains("email") {
                Picker(t("agent.mailServer"), selection: binding.mailServer) {
                    Text(t("common.none")).tag(String?.none)
                    ForEach(mail) { Text("\($0.name) · \($0.from_address)").tag(String?.some($0.id)) }
                }
            }
        }
        Section {
            Toggle(isOn: binding.perms.vm_create) { titled("perm.vm_create") }
            Toggle(isOn: binding.perms.vm_destroy) { titled("perm.vm_destroy") }
            Toggle(isOn: binding.perms.mcp_add) { titled("perm.mcp_add") }
            Toggle(isOn: binding.perms.schedules) { titled("perm.schedules") }
            Toggle(isOn: binding.perms.vault_save) { titled("perm.vault_save") }
        } header: { Text(t("agent.perms")) } footer: {
            if binding.wrappedValue.perms != a.permissions { Text(t("agent.permsAfterSave")).foregroundStyle(GX.warn) }
        }
    }

    func titled(_ key: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(t(key))
            Text(t(key + ".sub")).font(.gx(12)).foregroundStyle(GX.text3)
        }
    }

    func save() async throws {
        guard let f, let a = store.agent else { return }
        let body: JSONValue = [
            "name": .string(f.name), "description": .string(f.summary), "team_id": f.team.isEmpty ? .null : .string(f.team),
            "credential_id": .string(f.credential), "model": .string(f.model), "effort": f.effort.map { .string($0) } ?? .null,
            "system_prompt": .string(f.systemPrompt), "tools": .array(f.tools.map { .string($0) }),
            "permissions": try JSONValue(encoding: f.perms), "mail_server_id": f.mailServer.map { .string($0) } ?? .null,
            "character": .string(f.character), "character_color": f.color.map { .string($0) } ?? .null,
        ]
        let _: JSONValue = try await app.api.patch("/api/agents/\(a.id)", body)
        await store.reload(app)
        await app.reloadCharacters()
        if let n = store.agent { self.f = Draft(n) }
        saved = true
    }
}

/// The computers the agent works on: default, attach, detach, create.
struct AgentComputersView: View {
    let store: AgentStore
    @Environment(AppModel.self) private var app
    @State private var creating = false

    var body: some View {
        let a = store.agent!
        let ids = a.vms.map(\.id)
        let def = a.vms.first(where: \.is_default)?.id
        Remote(id: ids, load: { try await app.api.get("/api/orgs/\(app.org!.id)/vms") as [Vm] }) { vms, reload in
            List {
                Section {
                    if a.vms.isEmpty { Text(t("agent.noVmAttached")).foregroundStyle(GX.warn) }
                    ForEach(a.vms) { v in
                        let full = vms.first { $0.id == v.id }
                        NavigationLink(value: Route.computer(v.id)) {
                            HStack(spacing: 10) {
                                StatusDot(v.status)
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(spacing: 6) {
                                        Text(v.name).font(.mono(14)).foregroundStyle(GX.text1)
                                        if v.is_default { TagView(t("agent.default")) }
                                    }
                                    Text([full?.created_by_agent == a.id ? t("agent.createdByAgent") : nil, v.node ?? t("agent.unplaced"),
                                          full.map { "\(Fmt.trimNumber($0.cpus)) vCPU · \(Fmt.mem($0.memory_mb))" }].compactMap { $0 }.joined(separator: " · "))
                                        .font(.gx(12)).foregroundStyle(GX.text3)
                                }
                            }
                        }
                        .swipeActions {
                            if a.can_manage != false {
                                if ids.count > 1 {
                                    ActionButton(t("agent.detach"), role: .destructive) {
                                        try await setVms(ids.filter { $0 != v.id }, def == v.id ? nil : def)
                                    }
                                }
                                if !v.is_default {
                                    ActionButton(t("agent.makeDefault")) { try await setVms(ids, v.id) }.tint(GX.run)
                                }
                            }
                        }
                    }
                } footer: { Text(t("agent.minMax")) }
                .listRowBackground(GX.surface)

                if a.can_manage != false {
                    let candidates = vms.filter { !ids.contains($0.id) && ($0.team_id == nil || $0.team_id == a.team_id) }
                    Section {
                        if candidates.isEmpty { Text(t("agent.noCandidates")).foregroundStyle(GX.text3) }
                        ForEach(candidates) { v in
                            ActionButton(action: { try await setVms(ids + [v.id], def) }) {
                                HStack {
                                    Image(systemName: "plus.circle").foregroundStyle(GX.text2)
                                    Text(v.name).font(.mono(14)).foregroundStyle(GX.text1)
                                    Spacer()
                                    Text(v.node_name ?? "").font(.mono(11.5)).foregroundStyle(GX.text3)
                                }
                            }
                        }
                        Button { creating = true } label: { Label(t("common.newVm"), systemImage: "plus") }
                    } header: { Text(t("agent.attachVm")) }
                    .listRowBackground(GX.surface)
                }
            }
            .groupedList()
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("agent.execVms"))
        .sheet(isPresented: $creating, onDismiss: { Task { await store.reload(app) } }) { NewComputerView(attachTo: a.id) }
    }

    func setVms(_ ids: [String], _ def: String?) async throws {
        let _: JSONValue = try await app.api.put("/api/agents/\(store.id)/vms", ["vm_ids": .array(ids.map { .string($0) }), "default": def.map { .string($0) } ?? .null] as JSONValue)
        await store.reload(app)
    }
}
