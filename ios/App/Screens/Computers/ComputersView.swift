import GXKit
import SwiftUI

/// The organization's computers.
struct ComputersView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var filter = "all"
    @State private var creating = false

    var body: some View {
        let org = app.org!
        Remote(id: org.id, every: .seconds(5), load: { try await app.api.get("/api/orgs/\(org.id)/vms") as [Vm] }) { vms, reload in
            let rows = vms.filter { (filter == "all" || $0.status == filter) && (query.isEmpty || $0.name.localizedCaseInsensitiveContains(query)) }
            List {
                Picker("", selection: $filter) {
                    Text(t("filter.all")).tag("all")
                    Text(t("filter.running")).tag("running")
                    Text(t("filter.stopped")).tag("stopped")
                    Text(t("filter.error")).tag("error")
                }
                .pickerStyle(.segmented)
                .listRowSeparator(.hidden)
                .gxRow()
                if rows.isEmpty {
                    EmptyState(title: vms.isEmpty ? t("vms.none") : t("vms.noMatch"), message: vms.isEmpty ? t("vms.noneBody") : t("common.tryOtherFilter"), systemImage: "server.rack").gxRow()
                }
                ForEach(rows) { v in
                    NavigationLink(value: Route.computer(v.id)) { ComputerRow(vm: v) }.gxRow()
                }
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: t("vms.search"))
        .navigationTitle(t("nav.vms"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { creating = true } label: { Image(systemName: "plus") }.accessibilityLabel(t("common.newVm"))
            }
        }
        .sheet(isPresented: $creating) { NewComputerView() }
    }
}

private struct ComputerRow: View {
    let vm: Vm
    @Environment(AppModel.self) private var app

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            IconTile(systemName: vm.isHost ? "cpu" : vm.image == app.me?.desktop_image && vm.image != nil ? "display" : "terminal", size: 40)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Text(vm.name).font(.mono(15, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                    Spacer()
                    StatusLabel(status: vm.status)
                }
                Text("\(vm.isHost ? t("vm.kindHost") : Fmt.shortImage(vm.image, default: app.me?.default_image)) · \(Fmt.trimNumber(vm.cpus)) vCPU · \(Fmt.mem(vm.memory_mb))")
                    .font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                HStack(spacing: 6) {
                    Text(vm.node_name ?? "—").font(.mono(11.5)).foregroundStyle(GX.text2)
                    if let a = vm.agents.first {
                        Text("· \(a.name)\(vm.agents.count > 1 ? " +\(vm.agents.count - 1)" : "")").font(.gx(12)).foregroundStyle(GX.text2)
                    }
                    if vm.created_by_agent != nil { TagView(t("common.agentTag")) }
                }
                .lineLimit(1)
            }
        }
        .padding(.vertical, 6)
    }
}

/// Create a computer, optionally attached to an agent.
struct NewComputerView: View {
    var attachTo: String?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var team = ""
    @State private var desktop = false
    @State private var size = "medium"
    @State private var node = ""
    @State private var kind = "container"
    @State private var agent = ""
    @State private var created: String?

    static let sizes: [(id: String, cpus: Double, memory: Int)] = [("small", 1, 2048), ("medium", 2, 4096), ("large", 4, 8192)]

    var body: some View {
        NavigationStack {
            Remote(load: { () async throws -> ([Agent], [NodeInfo]) in
                async let a: [Agent] = app.api.get("/api/orgs/\(app.org!.id)/agents")
                let n: [NodeInfo] = app.isSuperadmin ? ((try? await app.api.get("/api/nodes")) ?? []) : []
                return (try await a, n)
            }) { data, _ in form(agents: data.0, nodes: data.1) }
                .gxBackground()
                .navigationTitle(t("common.newVm"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } } }
                .navigationDestination(item: $created) { ComputerDetailView(id: $0) }
        }
        .onAppear {
            if team.isEmpty, !app.isAdmin { team = app.org?.teams.first?.id ?? "" }
            if let attachTo { agent = attachTo }
        }
    }

    func hostBlock(_ n: NodeInfo) -> String? {
        if n.host_computer != nil { return t("newVm.nodeTaken", ["name": n.name]) }
        if !(n.features ?? []).contains("host_computer") { return t("newVm.nodeOld", ["name": n.name]) }
        if n.vm_count > 0 { return t("newVm.nodeBusy", ["name": n.name, "n": "\(n.vm_count)"]) }
        return nil
    }

    @ViewBuilder func form(agents: [Agent], nodes: [NodeInfo]) -> some View {
        let host = kind == "host"
        let online = nodes.filter { $0.status == "online" && (host || $0.host_computer == nil) }
        let choices = agents.filter { $0.can_manage != false && ($0.team_id ?? "") == team }
        Form {
            Section {
                TextField(t("common.name"), text: $name, prompt: Text("dev-01")).font(.mono(15)).plainInput()
                    .onChange(of: name) { _, v in name = v.replacingOccurrences(of: " ", with: "-") }
                TeamPicker(selection: $team, allowNone: app.isAdmin)
            } footer: { Text(host ? t("newVm.hostSubtitle") : t("newVm.subtitle")) }
            if app.isSuperadmin {
                Section(t("newVm.kind")) {
                    Picker("", selection: Binding(get: { kind }, set: { kind = $0; node = "" })) {
                        Text(t("newVm.kindContainer")).tag("container")
                        Text(t("newVm.kindHost")).tag("host")
                    }
                    .pickerStyle(.segmented)
                    Text(host ? t("newVm.kindHostSub") : t("newVm.kindContainerSub")).font(.gx(12.5)).foregroundStyle(GX.text3)
                }
            }
            if !host {
                Section(t("newVm.image")) {
                    Picker(t("newVm.image"), selection: $desktop) {
                        Text("\(Fmt.shortImage(nil, default: app.me?.default_image)) · \(t("newVm.imageServer"))").tag(false)
                        Text("\(Fmt.shortImage(app.me?.desktop_image, default: app.me?.default_image)) · \(t("newVm.imageDesktop"))").tag(true)
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                }
                Section(t("newVm.size")) {
                    Picker("", selection: $size) {
                        ForEach(Self.sizes, id: \.id) { s in Text(t("size.\(s.id)")).tag(s.id) }
                    }
                    .pickerStyle(.segmented)
                    if let s = Self.sizes.first(where: { $0.id == size }) {
                        Text("\(Fmt.trimNumber(s.cpus)) vCPU · \(s.memory / 1024) GB").font(.mono(12)).foregroundStyle(GX.text3)
                    }
                }
            }
            Section {
                if app.isSuperadmin {
                    Picker(t("common.node"), selection: $node) {
                        Text(host ? t("newVm.pickNode") : t("newVm.autoNode")).tag("")
                        ForEach(online) { n in
                            if host, let block = hostBlock(n) {
                                Text(block).tag("blocked-\(n.id)")
                            } else {
                                Text(host ? "\(n.name) · \(n.capacity.cpus.map { Fmt.trimNumber($0) } ?? "?") vCPU · \(Fmt.mem(n.capacity.memory_mb ?? 0))" : n.name).tag(n.id)
                            }
                        }
                    }
                }
                Picker(t("newVm.attach"), selection: $agent) {
                    Text(t("common.none")).tag("")
                    ForEach(choices) { Text($0.name).tag($0.id) }
                    if let attachTo, !choices.contains(where: { $0.id == attachTo }) {
                        Text(agents.first { $0.id == attachTo }?.name ?? "—").tag(attachTo)
                    }
                }
                .disabled(attachTo != nil)
            } footer: {
                if host { Text(t("newVm.hostNote", ["node": online.first { $0.id == node }?.name ?? t("newVm.theNode")])).foregroundStyle(GX.warn) }
            }
            Section {
                ActionButton(action: { try await create(agents) }) { Text(t("newVm.create")).frame(maxWidth: .infinity) }
                    .buttonStyle(PrimaryButtonStyle(full: true))
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || (host && (node.isEmpty || node.hasPrefix("blocked-"))))
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
            }
        }
        .scrollContentBackground(.hidden)
    }

    func create(_ agents: [Agent]) async throws {
        let s = Self.sizes.first { $0.id == size } ?? Self.sizes[1]
        let n = node.hasPrefix("blocked-") ? "" : node
        let body: JSONValue = [
            "name": .string(name.trimmingCharacters(in: .whitespaces)), "team_id": team.isEmpty ? .null : .string(team),
            "kind": .string(kind), "image": kind == "container" && desktop ? (app.me?.desktop_image).map { .string($0) } ?? .null : .null,
            "cpus": .number(s.cpus), "memory_mb": .number(Double(s.memory)), "node_id": n.isEmpty ? .null : .string(n),
        ]
        let vm: Vm = try await app.api.post("/api/orgs/\(app.org!.id)/vms", body)
        if let a = agents.first(where: { $0.id == agent }) {
            let ids = a.vms.map(\.id) + [vm.id]
            let def = a.vms.first(where: \.is_default)?.id
            let _: JSONValue = try await app.api.put("/api/agents/\(a.id)/vms", ["vm_ids": .array(ids.map { .string($0) }), "default": def.map { .string($0) } ?? .null] as JSONValue)
        }
        if attachTo != nil { dismiss() } else { created = vm.id }
    }
}
