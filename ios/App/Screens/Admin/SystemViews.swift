import GXKit
import SwiftUI

/// Machines that run computers (system admins).
struct NodesView: View {
    @Environment(AppModel.self) private var app
    @State private var adding = false
    @State private var tick = 0

    var body: some View {
        Remote(id: tick, every: .seconds(5), load: { try await app.api.get("/api/nodes") as [NodeInfo] }) { nodes, reload in
            List {
                if nodes.isEmpty { EmptyState(title: t("nodes.none"), message: t("nodes.noneBody"), systemImage: "externaldrive").gxRow() }
                ForEach(nodes) { n in
                    let cpu = (n.capacity.cpus ?? 0) > 0 ? n.used.cpus / n.capacity.cpus! : 0
                    let m = (n.capacity.memory_mb ?? 0) > 0 ? Double(n.used.memory_mb) / Double(n.capacity.memory_mb!) : 0
                    VStack(alignment: .leading, spacing: 8) {
                        HStack {
                            Text(n.name).font(.mono(15, .medium))
                            if let v = n.version { Text("v\(v)").font(.mono(11)).foregroundStyle(GX.text3) }
                            Spacer()
                            StatusLabel(status: n.status)
                        }
                        if let h = n.host_computer { Text(t("nodes.hostComputer", ["name": h.name])).font(.mono(11)).foregroundStyle(GX.text3) }
                        if let labels = n.labels, !labels.isEmpty { FlowTags(tags: labels.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }) }
                        HStack(spacing: 16) {
                            Meter(label: "\(String(format: "%.1f", n.used.cpus)) / \(n.capacity.cpus.map { Fmt.trimNumber($0) } ?? "?") vCPU", value: cpu)
                            Meter(label: "\(Fmt.mem(n.used.memory_mb)) / \(Fmt.mem(n.capacity.memory_mb ?? 0))", value: m)
                        }
                        Text([n.provider ?? "—", "\(n.vm_count) \(t("col.vms").lowercased())", n.last_seen_at.map { t("time.ago", ["t": Fmt.ago($0)]) } ?? t("time.never")].joined(separator: " · "))
                            .font(.mono(11.5)).foregroundStyle(GX.text3)
                    }
                    .padding(.vertical, 6)
                    .gxRow()
                    .swipeActions {
                        ActionButton(t("nodes.remove"), role: .destructive, confirm: t("nodes.removeConfirm", ["name": n.name])) {
                            let _: JSONValue = try await app.api.delete("/api/nodes/\(n.id)")
                            await reload()
                        }
                    }
                }
                Text(t("nodes.subtitle")).font(.gx(12)).foregroundStyle(GX.text3).gxRow()
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.nodes"))
        .toolbar { ToolbarItem(placement: .primaryAction) { Button { adding = true } label: { Image(systemName: "plus") } } }
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { AddNodeView() }
    }
}

private struct AddNodeView: View {
    struct Commands: Decodable {
        let token: String
        let command: String
        let docker_command: String
        let install_command: String
    }

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var created: Commands?

    var body: some View {
        NavigationStack {
            Form {
                if let c = created {
                    Section { Text(t("nodes.runOne")).font(.gx(13)).foregroundStyle(GX.text2) }
                    command(t("nodes.asScript"), t("nodes.asScriptHint"), c.install_command)
                    command(t("nodes.asContainer"), t("nodes.asContainerHint"), c.docker_command)
                    command(t("nodes.asBinary"), nil, c.command)
                    Section { Text(t("nodes.appears")).font(.gx(12.5)).foregroundStyle(GX.text3) }
                } else {
                    Section {
                        TextField("seoul-a1", text: $name).font(.mono(15)).plainInput()
                    } footer: { Text(t("nodes.addSubtitle")) }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("nodes.add"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if created != nil {
                    ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { dismiss() } }
                } else {
                    ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: {
                            created = try await app.api.post("/api/nodes", ["name": .string(name)] as JSONValue)
                        }) { Text(t("nodes.createToken")).bold() }
                        .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
            }
        }
        .interactiveDismissDisabled(created != nil)
    }

    func command(_ title: String, _ hint: String?, _ s: String) -> some View {
        Section {
            HStack(alignment: .top) {
                Text(s).font(.mono(11.5)).textSelection(.enabled)
                Spacer()
                CopyButton(text: s)
            }
        } header: { Text(title) } footer: { if let hint { Text(hint) } }
    }
}

/// Who did what in the organization (admins).
struct AuditLogView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var rows: [AuditEntry] = []
    @State private var more = true
    @State private var loading = false
    @State private var error: String?

    static let icons = ["user": "person", "agent": "cpu", "key": "key", "system": "gearshape"]

    var body: some View {
        let shown = rows.filter { query.isEmpty || "\($0.actor) \($0.action) \($0.target)".localizedCaseInsensitiveContains(query) }
        List {
            if !loading && shown.isEmpty { EmptyState(title: t("audit.empty"), systemImage: "list.bullet.rectangle").gxRow() }
            ForEach(shown) { e in
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Image(systemName: Self.icons[e.actor_type] ?? "questionmark").font(.system(size: 11)).foregroundStyle(GX.text3)
                        Text(e.actor).font(.gx(13.5, .medium)).lineLimit(1)
                        TagView(e.action, tone: e.action.contains("delete") || e.action.contains("failed") ? .err : .plain)
                        Spacer()
                        Text(Fmt.dateTime(e.at)).font(.mono(11)).foregroundStyle(GX.text3)
                    }
                    Text(e.target).font(.mono(12)).foregroundStyle(GX.text2).lineLimit(2)
                    Text(e.source).font(.gx(11.5)).foregroundStyle(GX.text3)
                }
                .padding(.vertical, 2)
                .gxRow()
            }
            if more && !rows.isEmpty {
                Button(t("audit.loadOlder")) { Task { await load(before: rows.last?.id) } }.disabled(loading).gxRow()
            }
            if loading { ProgressView().frame(maxWidth: .infinity).gxRow() }
        }
        .listStyle(.plain)
        .gxBackground()
        .searchable(text: $query, prompt: t("audit.filter"))
        .navigationTitle(t("nav.audit"))
        .task { if rows.isEmpty { await load(before: nil) } }
        .refreshable {
            rows = []
            await load(before: nil)
        }
        .errorAlert($error)
    }

    func load(before: Int?) async {
        loading = true
        defer { loading = false }
        do {
            let page: [AuditEntry] = try await app.api.get("/api/orgs/\(app.org!.id)/audit", query: ["limit": "100", "before": before.map(String.init)])
            rows += page
            more = page.count == 100
        } catch {
            app.check(error)
            self.error = error.localizedDescription
        }
    }
}

/// Control-plane and node versions, and updating them (system admins).
struct UpdatesView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @State private var d: Updates?
    @State private var error: String?
    @State private var checking = false
    @State private var firstVersion: String?

    static func busy(_ u: UpdateInfo?) -> Bool { u != nil && (u!.requested_at != nil || u!.state == "running") }

    var body: some View {
        Group {
            if let d { content(d) } else if let error { ErrorText(error).padding(24) } else { ProgressView().tint(GX.text2) }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .gxBackground()
        .navigationTitle(t("nav.updates"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    Task {
                        checking = true
                        defer { checking = false }
                        await load(refresh: true)
                    }
                } label: {
                    if checking { ProgressView().controlSize(.small) } else { Image(systemName: "arrow.clockwise") }
                }
                .accessibilityLabel(t("updates.check"))
                .disabled(checking || d == nil)
            }
        }
        .task {
            // While an update runs the server restarts, so keep asking until it is back.
            while !Task.isCancelled {
                await load(refresh: false)
                let fast = d.map { Self.busy($0.update) || $0.nodes.contains { Self.busy($0.update) } } ?? true
                try? await Task.sleep(for: .seconds(fast ? 3 : 60))
            }
        }
    }

    func load(refresh: Bool) async {
        do {
            let n: Updates = try await app.api.get("/api/system/updates", query: ["refresh": refresh ? "1" : nil])
            d = n
            if firstVersion == nil { firstVersion = n.version }
            error = nil
        } catch {
            app.check(error)
            if d == nil || !Self.busy(d?.update) { self.error = error.localizedDescription }
        }
    }

    @ViewBuilder func content(_ d: Updates) -> some View {
        let inProgress = Self.busy(d.update)
        List {
            if let first = firstVersion, d.version != first {
                Section { Text(t("updates.reloadBody", ["v": d.version])).font(.gx(13)).foregroundStyle(GX.ok) }
                    .listRowBackground(GX.surface)
            }
            Section {
                LabeledContent(t("updates.installed"), value: d.version)
                LabeledContent(t("updates.newest")) {
                    HStack(spacing: 6) {
                        Text(d.latest?.version ?? "—")
                        if d.newer { TagView(t("updates.new"), tone: .ok) }
                    }
                }
                if let l = d.latest, let u = URL(string: l.url) {
                    Button { openURL(u) } label: { Label(t("updates.notes"), systemImage: "arrow.up.right") }
                }
                if d.managed {
                    LabeledContent(t("updates.auto"), value: d.update?.auto_update == true && d.update?.schedule != nil ? t("updates.daily", ["time": d.update!.schedule!]) : t("updates.off"))
                }
                LabeledContent(t("updates.checked"), value: t("updates.ago", ["ago": Fmt.ago(d.checked_at)]))
                controlStatus(d)
                if d.managed, d.newer, let l = d.latest {
                    ActionButton(action: {
                        let _: JSONValue = try await app.api.post("/api/system/updates", [:] as JSONValue)
                        await load(refresh: false)
                    }) { Label(t("updates.updateTo", ["v": l.version]), systemImage: "arrow.up.circle") }
                    .disabled(inProgress)
                }
                if let error, inProgress == false { Text(error).font(.gx(12.5)).foregroundStyle(GX.err) }
            } header: {
                HStack {
                    Text(t("updates.controlPlane"))
                    Spacer()
                    Text(d.managed ? t("updates.meta", ["channel": d.channel]) : t("updates.metaUnmanaged")).font(.mono(10.5)).textCase(nil)
                }
            }
            .font(.gx(14))
            .listRowBackground(GX.surface)

            Section {
                if d.nodes.isEmpty { Text(t("nodes.none")).foregroundStyle(GX.text3) }
                ForEach(d.nodes) { n in
                    VStack(alignment: .leading, spacing: 5) {
                        HStack {
                            Text(n.name).font(.mono(14))
                            Text(n.version ?? "—").font(.mono(12)).foregroundStyle(GX.text2)
                            Spacer()
                            StatusLabel(status: n.status)
                        }
                        Text(n.update.map { $0.auto_update == true && $0.schedule != nil ? t("updates.dailyShort", ["time": $0.schedule!]) : t("updates.off") } ?? "—")
                            .font(.mono(11.5)).foregroundStyle(GX.text3)
                        nodeAction(n, latest: d.latest?.version)
                    }
                    .padding(.vertical, 2)
                }
            } header: {
                HStack {
                    Text(t("nav.nodes"))
                    Spacer()
                    Text(t("updates.nodesMeta", ["n": "\(d.nodes.count)", "behind": "\(d.nodes.filter(\.newer).count)"])).font(.mono(10.5)).textCase(nil)
                }
            }
            .listRowBackground(GX.surface)

            if d.managed {
                Section {
                    let log = d.log.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
                    Text(log.isEmpty ? t("updates.logEmpty") : log).font(.mono(11.5)).foregroundStyle(GX.text2).textSelection(.enabled)
                } header: {
                    HStack {
                        Text(t("updates.log"))
                        Spacer()
                        Text("update/update.log").font(.mono(10.5)).textCase(nil)
                    }
                }
                .listRowBackground(GX.terminal)
            }
        }
        .listStyle(.insetGrouped)
    }

    func line(_ status: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            StatusDot(status)
            Text(text).font(.gx(13)).foregroundStyle(status == "failed" ? GX.err : GX.text2)
        }
    }

    @ViewBuilder func controlStatus(_ d: Updates) -> some View {
        let u = d.update
        if !d.managed {
            line("idle", t("updates.unmanaged"))
        } else if u?.requested_at != nil {
            line("pending", t("updates.requested"))
        } else if u?.state == "running" {
            line("pending", t("updates.running", ["from": u?.from ?? "?", "to": u?.to ?? "?"]))
        } else if u?.state == "failed" {
            line("failed", t("updates.failed", ["to": u?.to ?? "?", "at": Fmt.ago(u?.at), "message": u?.message ?? ""]))
        } else if let e = d.check_error {
            line("failed", t("updates.checkError", ["error": e]))
        } else if d.newer {
            line("pending", t("updates.available"))
        } else if u?.state == "done", u?.to == d.version {
            line("online", t("updates.done", ["to": d.version, "ago": Fmt.ago(u?.at)]))
        } else {
            line("online", t("updates.current", ["channel": d.channel]))
        }
    }

    @ViewBuilder func nodeAction(_ n: NodeUpdate, latest: String?) -> some View {
        if n.update == nil {
            Text(t("updates.nodeUnmanaged")).font(.mono(11.5)).foregroundStyle(GX.text3)
        } else if n.update?.requested_at != nil {
            StatusLabel(status: "pending", label: t("updates.nodeRequested"))
        } else if n.update?.state == "running" {
            StatusLabel(status: "pending", label: t("updates.nodeRunning", ["to": n.update?.to ?? latest ?? "?"]))
        } else if n.can_update, let latest {
            HStack {
                ActionButton(t("updates.updateTo", ["v": latest])) {
                    let _: JSONValue = try await app.api.post("/api/nodes/\(n.id)/update", [:] as JSONValue)
                    await load(refresh: false)
                }
                .buttonStyle(SmallButtonStyle())
                if n.update?.state == "failed" { Text(t("updates.nodeFailed")).font(.mono(11.5)).foregroundStyle(GX.err) }
            }
        } else if n.newer {
            Text(t("updates.nodeOffline")).font(.mono(11.5)).foregroundStyle(GX.text3)
        } else {
            Text(t("updates.upToDate")).font(.mono(11.5)).foregroundStyle(GX.text3)
        }
    }
}
