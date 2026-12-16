import GXKit
import SwiftUI

struct SkillLibrary: Codable {
    let skills: [Skill]
    let can_create: Bool?
}

// MARK: - Skills

/// Which library skills the agent sees, and whether it writes its own.
struct AgentSkillsView: View {
    let store: AgentStore
    @Environment(AppModel.self) private var app
    @State private var chosen: [String]?
    @State private var writes = "off"
    @State private var learn = false
    @State private var loaded = false
    @State private var saved = false

    var body: some View {
        let a = store.agent!
        let ro = a.can_manage == false
        Remote(load: { try await app.api.get("/api/orgs/\(app.org!.id)/skills") as SkillLibrary }) { lib, _ in
            let published = lib.skills.filter { $0.status == "active" }
            Form {
                Section {
                    Picker(t("agentSkills.which"), selection: Binding(get: { chosen == nil ? "all" : "chosen" }, set: { v in
                        chosen = v == "all" ? nil : published.map(\.id)
                        saved = false
                    })) {
                        Text(t("agentSkills.all")).tag("all")
                        Text(t("agentSkills.chosen")).tag("chosen")
                    }
                    .pickerStyle(.segmented)
                    if published.isEmpty { Text(t("agentSkills.empty")).foregroundStyle(GX.text3) }
                    ForEach(published) { s in
                        Toggle(isOn: Binding(get: { chosen?.contains(s.id) ?? true }, set: { on in
                            let c = chosen ?? []
                            chosen = on ? c + [s.id] : c.filter { $0 != s.id }
                            saved = false
                        })) {
                            NavigationLink(value: Route.skill(s.id)) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(s.name).font(.mono(13.5))
                                    Text(s.description).font(.gx(12)).foregroundStyle(GX.text3).lineLimit(2)
                                }
                            }
                        }
                        .disabled(chosen == nil)
                    }
                } header: { Text(t("agentSkills.skills")) } footer: { Text(t("agentSkills.whichSub") + " " + t("agentSkills.help")) }

                Section {
                    Picker(t("agentSkills.mayWrite"), selection: Binding(get: { writes }, set: { writes = $0; saved = false })) {
                        Text(t("agentSkills.off")).tag("off")
                        Text(t("agentSkills.draft")).tag("draft")
                        Text(t("agentSkills.publish")).tag("publish")
                    }
                    Toggle(isOn: Binding(get: { learn && writes != "off" }, set: { learn = $0; saved = false })) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(t("agentSkills.learn"))
                            Text(writes == "off" ? t("agentSkills.learnNeedsWrites") : t("agentSkills.learnSub")).font(.gx(12)).foregroundStyle(GX.text3)
                        }
                    }
                    .disabled(writes == "off")
                } header: { Text(t("agentSkills.writing")) } footer: { Text(t("agentSkills.mayWriteSub") + " " + t("agentSkills.writeHelp")) }
            }
            .disabled(ro)
            .scrollContentBackground(.hidden)
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.skills"))
        .onAppear {
            guard !loaded else { return }
            loaded = true
            chosen = a.harness?.skills
            writes = a.harness?.skill_writes ?? "off"
            learn = a.harness?.skill_review ?? false
        }
        .toolbar {
            if !ro {
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: {
                        var h = a.harness ?? Harness()
                        h.skills = chosen
                        h.skill_writes = writes
                        h.skill_review = learn ? true : nil
                        let _: JSONValue = try await app.api.patch("/api/agents/\(a.id)", ["harness": try JSONValue(encoding: h)] as JSONValue)
                        await store.reload(app)
                        saved = true
                    }) { Text(saved ? t("agent.saved") : t("common.save")).bold() }
                }
            }
        }
    }
}

// MARK: - Plugins

/// Installed plugins: enable, settings, update, remove.
struct AgentPluginsView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app

    var manage: Bool { agent.can_manage != false }

    var body: some View {
        Remote(load: { try await app.api.get("/api/agents/\(agent.id)/plugins") as [InstalledPlugin] }) { list, reload in
            List {
                Section {
                    if list.isEmpty { EmptyState(title: t("agentPlugins.none"), message: t("agentPlugins.noneBody"), systemImage: "puzzlepiece.extension") }
                    ForEach(list) { p in row(p, reload) }
                } header: { Text(t("agentPlugins.installed") + " · \(list.count)") } footer: { Text(t("agentPlugins.hint")) }
                .listRowBackground(GX.surface)
                if manage {
                    Section {
                        NavigationLink(value: Route.section(.plugins)) { Label(t("agentPlugins.browse"), systemImage: "puzzlepiece") }
                    }
                    .listRowBackground(GX.surface)
                }
            }
            .groupedList()
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.plugins"))
    }

    func row(_ p: InstalledPlugin, _ reload: @escaping () async -> Void) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text(p.name).font(.mono(14, .medium)).foregroundStyle(p.enabled ? GX.text1 : GX.text3)
                if let v = p.version { Text("v\(v)").font(.mono(11)).foregroundStyle(GX.text3) }
                Spacer()
                Toggle("", isOn: Binding(get: { p.enabled }, set: { _ in
                    Task {
                        let _: JSONValue? = try? await app.api.patch("/api/agents/\(agent.id)/plugins/\(p.id)", ["enabled": .bool(!p.enabled)] as JSONValue)
                        await reload()
                    }
                }))
                .labelsHidden().disabled(!manage)
            }
            Text(p.source).font(.mono(11)).foregroundStyle(GX.text3).lineLimit(1)
            if !p.description.isEmpty { Text(p.description).font(.gx(13)).foregroundStyle(GX.text2) }
            FlowTags(tags: p.skills.map { t("plugins.skillTag", ["name": $0.name]) } + p.mcp.map { t("plugins.mcpTag", ["name": "\(p.name):\($0.name)", "transport": $0.transport ?? ""]) })
            ForEach(p.vars, id: \.name) { v in PluginVarRow(agent: agent, plugin: p, v: v, manage: manage, saved: reload) }
            HStack {
                if let u = p.update {
                    if manage {
                        ActionButton(u.version.map { t("agentPlugins.updateTo", ["version": $0]) } ?? t("agentPlugins.update")) {
                            let _: JSONValue = try await app.api.post("/api/agents/\(agent.id)/plugins/\(p.id)/update")
                            await reload()
                        }
                        .buttonStyle(SmallButtonStyle())
                    }
                } else {
                    Text(p.repo_removed ? t("agentPlugins.repoRemoved") : t("agentPlugins.upToDate")).font(.gx(12)).foregroundStyle(GX.text3)
                }
                Spacer()
                if manage {
                    ActionButton(role: .destructive, confirm: t("agentPlugins.removeConfirm", ["name": p.name, "agent": agent.name]), action: {
                        let _: JSONValue = try await app.api.delete("/api/agents/\(agent.id)/plugins/\(p.id)")
                        await reload()
                    }) { Image(systemName: "trash").foregroundStyle(GX.text3) }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(.vertical, 6)
    }
}

private struct PluginVarRow: View {
    let agent: Agent
    let plugin: InstalledPlugin
    let v: PluginVar
    let manage: Bool
    let saved: () async -> Void
    @Environment(AppModel.self) private var app
    @State private var editing = false
    @State private var value = ""

    var body: some View {
        let set = v.set == true
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: "key").font(.system(size: 11)).foregroundStyle(set ? GX.ok : v.required ? GX.warn : GX.text3)
                Text(v.name).font(.mono(12))
                Text(set ? t("agentPlugins.set") : v.required ? t("agentPlugins.notSet") : t("agentPlugins.notSetOptional")).font(.gx(12)).foregroundStyle(GX.text3)
                Spacer()
                if manage && !editing {
                    Button(set ? t("agentPlugins.change") : t("agentPlugins.setValue")) { editing = true }.font(.gx(12, .medium)).buttonStyle(.plain)
                    if set {
                        ActionButton(t("agentPlugins.clear")) { try await put(nil) }.font(.gx(12)).foregroundStyle(GX.text3).buttonStyle(.plain)
                    }
                }
            }
            if editing {
                HStack {
                    SecureField("", text: $value).font(.mono(13)).textFieldStyle(.roundedBorder)
                    ActionButton(t("common.save")) { try await put(value) }.buttonStyle(SmallButtonStyle()).disabled(value.trimmingCharacters(in: .whitespaces).isEmpty)
                    Button(t("common.cancel")) { editing = false }.buttonStyle(.plain).font(.gx(12))
                }
            }
        }
    }

    func put(_ v: String?) async throws {
        let _: JSONValue = try await app.api.patch("/api/agents/\(agent.id)/plugins/\(plugin.id)", ["env": [self.v.name: v.map { .string($0) } ?? .null]] as JSONValue)
        editing = false
        value = ""
        await saved()
    }
}

// MARK: - Hooks

struct Hook: Codable, Hashable, Identifiable {
    let id: String
    let event: String
    let url: String
    let tools: [String]
    let blocking: Bool
    let timeout_ms: Int
    let enabled: Bool
    let last_status: String?
    let last_at: String?
}

/// Webhooks called before and after tools and at the end of runs. Changes apply at once.
struct AgentHooksView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @State private var editing: Hook?
    @State private var adding = false
    @State private var secret: String?
    @State private var result: String?
    @State private var tick = 0

    var body: some View {
        Remote(id: tick, every: .seconds(15), load: { try await app.api.get("/api/agents/\(agent.id)/hooks") as [Hook] }) { list, reload in
            List {
                Section {
                    ForEach(list) { h in row(h, reload) }
                    Button { adding = true } label: { Label(t("hooks.add"), systemImage: "plus") }
                } header: { Text(t("hooks.title")) } footer: { Text(t("hooks.signed") + (list.isEmpty ? ". " + t("hooks.help") : "")) }
                .listRowBackground(GX.surface)
            }
            .groupedList()
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("ios.agent.hooks"))
        .disabled(agent.can_manage == false)
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { HookForm(agent: agent, hook: nil) { secret = $0 } }
        .sheet(item: $editing, onDismiss: { tick += 1 }) { HookForm(agent: agent, hook: $0) { secret = $0 } }
        .alert(t("hooks.secretTitle"), isPresented: Binding(get: { secret != nil }, set: { if !$0 { secret = nil } })) {
            Button(t("common.copy")) { Clipboard.copy(secret) }
            Button(t("common.done"), role: .cancel) {}
        } message: { Text([t("hooks.secretBody"), secret ?? "", t("hooks.verify")].joined(separator: "\n\n")) }
        .alert(t("hooks.test"), isPresented: Binding(get: { result != nil }, set: { if !$0 { result = nil } })) {
            Button(t("common.close"), role: .cancel) {}
        } message: { Text(result ?? "") }
    }

    func row(_ h: Hook, _ reload: @escaping () async -> Void) -> some View {
        let base = "/api/agents/\(agent.id)/hooks/\(h.id)"
        return VStack(alignment: .leading, spacing: 5) {
            HStack {
                TagView(L.tr("hooks.event", h.event))
                Spacer()
                if let s = h.last_status {
                    StatusDot(color: s.range(of: #"^2\d\d$"#, options: .regularExpression) != nil ? GX.ok : GX.err)
                    Text("\(s) · \(Fmt.ago(h.last_at))").font(.mono(11)).foregroundStyle(GX.text2)
                } else {
                    Text(t("hooks.notYet")).font(.mono(11)).foregroundStyle(GX.text3)
                }
                Toggle("", isOn: Binding(get: { h.enabled }, set: { _ in
                    Task {
                        let _: JSONValue? = try? await app.api.patch(base, ["enabled": .bool(!h.enabled)] as JSONValue)
                        await reload()
                    }
                }))
                .labelsHidden()
            }
            Text(h.url).font(.mono(12.5)).foregroundStyle(GX.text1).lineLimit(1).truncationMode(.middle)
            Text((h.event == "run_end" ? t("hooks.everyRun") : h.tools.isEmpty ? t("hooks.allTools") : h.tools.joined(separator: ", ")) + (h.blocking ? " · " + t("hooks.blockingNote") : ""))
                .font(.gx(12)).foregroundStyle(GX.text3)
        }
        .padding(.vertical, 3)
        .contextMenu {
            Button(t("common.edit")) { editing = h }
            ActionButton(t("hooks.test")) {
                struct R: Decodable { let ok: Bool; let error: String? }
                let r: R = try await app.api.post("\(base)/test")
                result = r.ok ? t("hooks.testOk") : t("hooks.testFailed", ["error": r.error ?? ""])
                await reload()
            }
            ActionButton(t("hooks.rotate")) {
                struct R: Decodable { let secret: String }
                let r: R = try await app.api.post("\(base)/rotate")
                secret = r.secret
            }
            ActionButton(t("common.delete"), role: .destructive, confirm: t("hooks.deleteConfirm", ["url": h.url])) {
                let _: JSONValue = try await app.api.delete(base)
                await reload()
            }
        }
        .swipeActions { Button(t("common.edit")) { editing = h } }
    }
}

private struct HookForm: View {
    let agent: Agent
    let hook: Hook?
    let created: (String) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var event = "before_tool"
    @State private var url = ""
    @State private var tools = ""
    @State private var blocking = true
    @State private var timeout = "5"

    var body: some View {
        SheetStack {
            Form {
                Section {
                    Picker(t("hooks.event"), selection: $event) {
                        Text(t("hooks.before")).tag("before_tool")
                        Text(t("hooks.after")).tag("after_tool")
                        Text(t("hooks.end")).tag("run_end")
                    }
                    .pickerStyle(.segmented)
                } footer: { Text(t("hooks.modalSub")) }
                Section("URL") { TextField("https://", text: $url).font(.mono(14)).plainInput().keyboard(.url) }
                if event != "run_end" {
                    Section {
                        TextField("bash, mcp", text: $tools).font(.mono(14)).plainInput()
                    } header: { Text(t("hooks.tools")) } footer: { Text(t("hooks.toolsHint")) }
                }
                Section {
                    if event == "before_tool" {
                        Toggle(isOn: $blocking) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(t("hooks.blocking"))
                                Text(t("hooks.blockingSub")).font(.gx(12)).foregroundStyle(GX.text3)
                            }
                        }
                    }
                    HStack {
                        Text(t("hooks.timeout"))
                        Spacer()
                        TextField("5", text: $timeout).font(.mono(14)).keyboard(.decimal).multilineTextAlignment(.trailing).frame(width: 80)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(hook == nil ? t("hooks.add") : t("hooks.edit"))
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: save) { Text(hook == nil ? t("hooks.add") : t("common.save")).bold() }
                        .disabled(url.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        .onAppear {
            guard let h = hook else { return }
            event = h.event
            url = h.url
            tools = h.tools.joined(separator: ", ")
            blocking = h.blocking
            timeout = Fmt.trimNumber(Double(h.timeout_ms) / 1000)
        }
    }

    func save() async throws {
        let body: JSONValue = [
            "event": .string(event), "url": .string(url.trimmingCharacters(in: .whitespaces)),
            "tools": .array(event == "run_end" ? [] : tools.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.map { .string($0) }),
            "blocking": .bool(event == "before_tool" && blocking),
            "timeout_ms": .number(((Double(timeout.replacingOccurrences(of: ",", with: ".")) ?? 5) * 1000).rounded()),
        ]
        if let h = hook {
            let _: JSONValue = try await app.api.patch("/api/agents/\(agent.id)/hooks/\(h.id)", body)
            dismiss()
        } else {
            struct R: Decodable { let secret: String? }
            let r: R = try await app.api.post("/api/agents/\(agent.id)/hooks", body)
            dismiss()
            if let s = r.secret { created(s) }
        }
    }
}
