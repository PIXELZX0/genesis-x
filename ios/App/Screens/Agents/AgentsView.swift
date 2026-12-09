import GXKit
import SwiftUI

/// The organization's agents (design: 06-iphone-agents).
struct AgentsView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var creating = false

    var body: some View {
        let org = app.org!
        Remote(id: org.id, every: .seconds(10), load: { try await app.api.get("/api/orgs/\(org.id)/agents") as [Agent] }) { agents, reload in
            let items = agents.filter { query.isEmpty || ($0.name + $0.description + $0.model).localizedCaseInsensitiveContains(query) }
            List {
                if items.isEmpty {
                    EmptyState(title: agents.isEmpty ? t("agents.none") : t("common.tryOtherSearch"), message: agents.isEmpty ? t("agents.noneBody") : nil, systemImage: "cpu").gxRow()
                }
                ForEach(items) { a in
                    NavigationLink(value: Route.agent(a.id)) { AgentRow(agent: a) }.gxRow()
                }
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: t("common.search"))
        .navigationTitle(t("nav.agents"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { creating = true } label: { Image(systemName: "plus") }.accessibilityLabel(t("common.newAgent"))
            }
        }
        .sheet(isPresented: $creating) { NewAgentView() }
    }
}

private struct AgentRow: View {
    let agent: Agent

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            IconTile(systemName: "cpu", size: 40)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 7) {
                    StatusDot(agent.status == "running" ? "active" : "idle")
                    Text(agent.name).font(.gx(16, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                }
                if !agent.description.isEmpty {
                    Text(agent.description).font(.gx(13.5)).foregroundStyle(GX.text2).lineLimit(2)
                }
                Text("\(agent.model) · \(agent.vms.isEmpty ? t("agents.noVm") : agent.vms.map(\.name).joined(separator: ", "))")
                    .font(.mono(11.5)).foregroundStyle(agent.vms.isEmpty ? GX.warn : GX.text3).lineLimit(1)
            }
        }
        .padding(.vertical, 6)
    }
}

/// Create an agent with a model and a computer (new or existing).
struct NewAgentView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var team = ""
    @State private var providerId = ""
    @State private var model = ""
    @State private var prompt = ""
    @State private var newComputer = true
    @State private var picked: Set<String> = []
    @State private var created: String?

    var body: some View {
        NavigationStack {
            Remote(load: { () async throws -> ([Provider], [Vm]) in
                async let p: [Provider] = app.api.get("/api/orgs/\(app.org!.id)/providers")
                async let v: [Vm] = app.api.get("/api/orgs/\(app.org!.id)/vms")
                return try await (p, v)
            }) { data, _ in
                form(providers: data.0, vms: data.1)
            }
            .gxBackground()
            .navigationTitle(t("common.newAgent"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } } }
            .navigationDestination(item: $created) { AgentDetailView(id: $0) }
        }
        .onAppear { if team.isEmpty, !app.isAdmin { team = app.org?.teams.first?.id ?? "" } }
    }

    @ViewBuilder func form(providers: [Provider], vms: [Vm]) -> some View {
        if providers.isEmpty {
            EmptyState(title: t("newAgent.needProvider"), message: app.isAdmin ? t("ios.newAgent.addProvider") : t("newAgent.askAdmin"), systemImage: "key.horizontal")
        } else {
            let provider = providers.first { $0.id == providerId } ?? providers[0]
            let effectiveModel = model.isEmpty ? (provider.models.first ?? "") : model
            let teamVms = vms.filter { $0.team_id == nil || $0.team_id == (team.isEmpty ? nil : team) }
            let ready = !name.trimmingCharacters(in: .whitespaces).isEmpty && !effectiveModel.isEmpty && (newComputer || !picked.isEmpty)
            Form {
                Section {
                    TextField(t("common.name"), text: $name, prompt: Text("triage-bot"))
                        .font(.mono(15)).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .onChange(of: name) { _, v in name = v.replacingOccurrences(of: " ", with: "-") }
                    TeamPicker(selection: $team, allowNone: app.isAdmin)
                } footer: { Text(t("newAgent.subtitle")) }
                Section {
                    Picker(t("common.provider"), selection: Binding(get: { provider.id }, set: { providerId = $0; model = "" })) {
                        ForEach(providers) { Text($0.name).tag($0.id) }
                    }
                    ModelPicker(models: provider.models, value: Binding(get: { effectiveModel }, set: { model = $0 }))
                }
                Section(t("newAgent.instructions")) {
                    TextField(t("newAgent.instructionsPh"), text: $prompt, axis: .vertical).lineLimit(3...8)
                }
                Section(t("newAgent.where")) {
                    Picker("", selection: $newComputer) {
                        Text(t("newAgent.newVm")).tag(true)
                        Text(t("newAgent.existing")).tag(false)
                    }
                    .pickerStyle(.segmented)
                    if newComputer {
                        Text("\(Fmt.shortImage(nil, default: app.me?.default_image)) · \(t("size.small"))").font(.mono(12)).foregroundStyle(GX.text3)
                    } else {
                        if teamVms.isEmpty { Text(t("newAgent.noTeamVms")).foregroundStyle(GX.text3) }
                        ForEach(teamVms) { v in
                            Button {
                                if picked.contains(v.id) { picked.remove(v.id) } else { picked.insert(v.id) }
                            } label: {
                                HStack {
                                    Image(systemName: picked.contains(v.id) ? "checkmark.circle.fill" : "circle").foregroundStyle(picked.contains(v.id) ? GX.text1 : GX.text3)
                                    Text(v.name).font(.mono(14)).foregroundStyle(GX.text1)
                                    Spacer()
                                    Text("\(Fmt.trimNumber(v.cpus)) vCPU · \(L.tr("status", v.status))").font(.mono(11.5)).foregroundStyle(GX.text3)
                                }
                            }
                        }
                    }
                }
                Section {
                    ActionButton(action: {
                        let n = name.trimmingCharacters(in: .whitespaces)
                        var body: [String: JSONValue] = [
                            "name": .string(n), "team_id": team.isEmpty ? .null : .string(team),
                            "credential_id": .string(provider.id), "model": .string(effectiveModel), "system_prompt": .string(prompt),
                        ]
                        if newComputer {
                            body["new_vm"] = ["name": .string("\(n)-pc"), "cpus": 1, "memory_mb": 2048]
                        } else {
                            body["vm_ids"] = .array(picked.map { .string($0) })
                        }
                        let a: Agent = try await app.api.post("/api/orgs/\(app.org!.id)/agents", JSONValue.object(body))
                        created = a.id
                    }) { Text(t("newAgent.create")).frame(maxWidth: .infinity) }
                    .buttonStyle(PrimaryButtonStyle(full: true))
                    .disabled(!ready)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
                }
            }
            .scrollContentBackground(.hidden)
        }
    }
}

/// A team picker; admins may leave an item without a team.
struct TeamPicker: View {
    @Binding var selection: String
    var allowNone: Bool
    @Environment(AppModel.self) private var app

    var body: some View {
        Picker(t("common.team"), selection: $selection) {
            if allowNone { Text(t("team.none")).tag("") }
            ForEach(app.org?.teams ?? []) { Text($0.name).tag($0.id) }
        }
    }
}

/// The provider's models, or any model id typed in.
struct ModelPicker: View {
    let models: [String]
    @Binding var value: String
    @State private var custom = false

    var body: some View {
        let isCustom = custom || models.isEmpty || (!value.isEmpty && !models.contains(value))
        Picker(t("common.model"), selection: Binding(get: { isCustom ? "__custom" : value }, set: { v in
            if v == "__custom" { custom = true; value = "" } else { custom = false; value = v }
        })) {
            ForEach(models, id: \.self) { Text($0).font(.mono(13)).tag($0) }
            Text(t("model.other")).tag("__custom")
        }
        if isCustom {
            TextField(t("model.idPlaceholder"), text: $value).font(.mono(14)).textInputAutocapitalization(.never).autocorrectionDisabled()
        }
    }
}

extension Fmt {
    /// 1.0 → "1", 0.5 → "0.5".
    static func trimNumber(_ d: Double) -> String {
        d.rounded() == d ? String(Int(d)) : String(d)
    }
}
