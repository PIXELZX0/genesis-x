import GXKit
import SwiftUI

/// One computer: terminal, desktop, files, activity and snapshots
/// (design: 08-iphone-computer-terminal, 12-ipad-computer).
struct ComputerDetailView: View {
    enum Tab: String, CaseIterable { case terminal, desktop, files, activity, snapshots }

    let id: String
    @Environment(AppModel.self) private var app
    @Environment(\.horizontalSizeClass) private var size
    @Environment(\.dismiss) private var dismiss
    @State private var vm: Vm?
    @State private var error: Error?
    @State private var tab: Tab = .terminal
    @State private var info = false
    @State private var snapping = false
    @State private var actionError: String?

    var body: some View {
        Group {
            if let v = vm {
                content(v)
            } else if let error {
                ErrorText(error).padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ProgressView().tint(GX.text2).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .gxBackground()
        .task(id: id) {
            while !Task.isCancelled {
                await reload()
                try? await Task.sleep(for: .seconds(5))
            }
        }
        .navigationTitle(vm?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if let v = vm {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 1) {
                        Text(v.name).font(.mono(15, .medium)).foregroundStyle(GX.text1)
                        StatusLabel(status: v.status)
                    }
                }
                ToolbarItemGroup(placement: .primaryAction) {
                    if size == .compact {
                        Button { info = true } label: { Image(systemName: "info.circle") }.accessibilityLabel(t("vm.details"))
                    }
                    if v.can_manage != false { powerMenu(v) }
                }
            }
        }
        .sheet(isPresented: $info) {
            if let v = vm {
                NavigationStack {
                    ScrollView { ComputerInfo(vm: v).padding(16) }
                        .gxBackground()
                        .navigationTitle(t("vm.details"))
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar { ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { info = false } } }
                }
                .presentationDetents([.medium, .large])
            }
        }
        .sheet(isPresented: $snapping) {
            if let v = vm { TakeSnapshotView(vm: v) { tab = .snapshots } }
        }
        .errorAlert($actionError)
    }

    func reload() async {
        do {
            vm = try await app.api.get("/api/vms/\(id)")
            error = nil
        } catch {
            app.check(error)
            if vm == nil { self.error = error }
        }
    }

    func powerMenu(_ v: Vm) -> some View {
        Menu {
            if v.status == "stopped" || v.status == "error" {
                Button { power("start") } label: { Label(t("vm.start"), systemImage: "play") }
            } else {
                Button { power("stop") } label: { Label(t("vm.stop"), systemImage: "stop") }.disabled(v.status != "running")
            }
            Button { power("restart") } label: { Label(t("vm.restart"), systemImage: "arrow.clockwise") }.disabled(v.status != "running")
            if !v.isHost {
                Button { snapping = true } label: { Label(t("snap.take"), systemImage: "camera") }
                    .disabled(!["running", "stopped"].contains(v.status))
            }
            Divider()
            ActionButton(role: .destructive, confirm: t("vm.deleteConfirm", ["name": v.name]), action: {
                let _: JSONValue = try await app.api.delete("/api/vms/\(v.id)")
                dismiss()
            }) { Label(t("vm.delete"), systemImage: "trash") }
        } label: { Image(systemName: "power") }
        .accessibilityLabel(t("ios.vm.power"))
    }

    func power(_ action: String) {
        Task {
            do {
                let _: JSONValue = try await app.api.post("/api/vms/\(id)/power", ["action": .string(action)] as JSONValue)
                await reload()
            } catch {
                app.check(error)
                actionError = error.localizedDescription
            }
        }
    }

    @ViewBuilder func content(_ v: Vm) -> some View {
        VStack(spacing: 0) {
            Picker("", selection: $tab) {
                ForEach(Tab.allCases, id: \.self) { Text(t("vm.tab.\($0.rawValue)")).tag($0) }
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            if let e = v.error { Text(e).font(.mono(12)).foregroundStyle(GX.err).padding(.horizontal, 16).padding(.bottom, 6) }
            HStack(alignment: .top, spacing: 16) {
                pane(v)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .clipShape(RoundedRectangle(cornerRadius: size == .regular ? 12 : 0))
                    .overlay {
                        if size == .regular { RoundedRectangle(cornerRadius: 12).stroke(GX.border, lineWidth: 1) }
                    }
                if size == .regular {
                    ScrollView { ComputerInfo(vm: v) }.frame(width: 300)
                }
            }
            .padding(size == .regular ? 16 : 0)
        }
    }

    @ViewBuilder func pane(_ v: Vm) -> some View {
        let canUse = v.can_manage != false && v.status == "running"
        switch tab {
        case .terminal:
            if canUse { TerminalPane(vmId: v.id, name: v.name).id(v.id) } else { Unavailable(vm: v) }
        case .desktop:
            if canUse { DesktopPane(vmId: v.id, label: v.name).id(v.id) } else { Unavailable(vm: v) }
        case .files:
            if canUse { FilesPane(vmId: v.id) } else { Unavailable(vm: v) }
        case .activity:
            ActivityPane(vm: v)
        case .snapshots:
            SnapshotsPane(vm: v)
        }
    }
}

private struct Unavailable: View {
    let vm: Vm

    var body: some View {
        EmptyState(
            title: vm.can_manage != false ? t("vm.isStatus", ["status": L.tr("status", vm.status)]) : t("vm.viewOnly"),
            message: vm.can_manage != false ? (vm.status == "creating" ? t("vm.provisioning") : t("vm.startToUse")) : t("vm.needManage"),
            systemImage: "power"
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(GX.terminal)
    }
}

/// Node, image, size, team, creator and attached agents.
struct ComputerInfo: View {
    let vm: Vm
    @Environment(AppModel.self) private var app

    var body: some View {
        let team = app.org?.teams.first { $0.id == vm.team_id }?.name ?? (vm.team_id != nil ? t("vm.otherTeam") : t("vm.organization"))
        VStack(alignment: .leading, spacing: 16) {
            Card {
                VStack(spacing: 0) {
                    KeyValueRow(key: t("common.node"), value: vm.node_name ?? "—")
                    if vm.isHost {
                        KeyValueRow(key: t("vm.kind"), value: t("vm.kindHost"))
                    } else {
                        KeyValueRow(key: t("newVm.image"), value: Fmt.shortImage(vm.image, default: app.me?.default_image))
                    }
                    KeyValueRow(key: t("col.spec"), value: "\(Fmt.trimNumber(vm.cpus)) vCPU · \(Fmt.mem(vm.memory_mb))")
                    KeyValueRow(key: t("common.team"), value: team)
                    KeyValueRow(key: t("col.created"), value: "\(Fmt.clock(vm.created_at)) · \(vm.created_by_agent_name.map { t("vm.createdByAgent", ["name": $0]) } ?? vm.created_by_name ?? "—")")
                }
            }
            SectionLabel(t("vm.attached"))
            Card(padding: 0) {
                VStack(spacing: 0) {
                    if vm.agents.isEmpty { Text(t("vm.noAgents")).font(.gx(13)).foregroundStyle(GX.text3).padding(14) }
                    ForEach(vm.agents) { a in
                        NavigationLink(value: Route.agent(a.id)) {
                            HStack {
                                Image(systemName: "cpu").foregroundStyle(GX.text2)
                                Text(a.name).font(.gx(14.5)).foregroundStyle(GX.text1)
                                Spacer()
                                Image(systemName: "chevron.right").font(.system(size: 11)).foregroundStyle(GX.text3)
                            }
                            .padding(14)
                        }
                        if a.id != vm.agents.last?.id { Divider().overlay(GX.border) }
                    }
                }
            }
        }
    }
}

// MARK: - Files

/// Browse the computer's files and read one.
private struct FilesPane: View {
    let vmId: String
    @Environment(AppModel.self) private var app
    @State private var path = "."
    @State private var open: String?

    func join(_ n: String) -> String { path == "." ? n : (path.hasSuffix("/") ? String(path.dropLast()) : path) + "/" + n }

    var up: String {
        if path == "." || path == "/" { return path }
        guard let i = path.lastIndex(of: "/") else { return "." }
        let p = String(path[..<i])
        return p.isEmpty ? "/" : p
    }

    var body: some View {
        Remote(id: path, load: { try await app.api.get("/api/vms/\(vmId)/files", query: ["path": path]) as DirListing }) { d, reload in
            let entries = d.entries.sorted { $0.is_dir != $1.is_dir ? $0.is_dir : $0.name.localizedStandardCompare($1.name) == .orderedAscending }
            List {
                Section {
                    if entries.isEmpty { Text(t("files.empty")).font(.gx(13)).foregroundStyle(GX.text3) }
                    ForEach(entries) { e in
                        Button {
                            if e.is_dir { path = join(e.name) } else { open = join(e.name) }
                        } label: {
                            HStack(spacing: 10) {
                                Image(systemName: e.is_dir ? "folder" : "doc").foregroundStyle(e.is_dir ? GX.text2 : GX.text3).frame(width: 18)
                                Text(e.name).font(.mono(13.5)).foregroundStyle(GX.text1).lineLimit(1)
                                Spacer()
                                if !e.is_dir, let n = e.size { Text(Fmt.bytes(n)).font(.mono(11)).foregroundStyle(GX.text3) }
                            }
                        }
                    }
                } header: {
                    HStack(spacing: 8) {
                        Button { path = up } label: { Image(systemName: "arrow.up") }.disabled(path == "." || path == "/")
                        Text(d.path).font(.mono(11.5)).lineLimit(1).truncationMode(.head).textCase(nil)
                    }
                }
                .listRowBackground(GX.terminal)
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .background(GX.terminal)
        .sheet(item: Binding(get: { open.map { IdentifiedPath(path: $0) } }, set: { open = $0?.path })) { p in
            FileViewer(vmId: vmId, path: p.path)
        }
    }
}

private struct IdentifiedPath: Identifiable {
    let path: String
    var id: String { path }
}

private struct FileViewer: View {
    let vmId: String
    let path: String
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Remote(load: { try await app.api.get("/api/vms/\(vmId)/files/content", query: ["path": path]) as ToolOutput }) { f, _ in
                ScrollView([.vertical, .horizontal]) {
                    VStack(alignment: .leading, spacing: 12) {
                        ForEach(Array((f.images ?? []).enumerated()), id: \.offset) { _, i in
                            if let img = decodeImage(i.data) { Image(uiImage: img).resizable().scaledToFit().frame(maxWidth: 900) }
                        }
                        Text(f.text).font(.mono(12)).foregroundStyle(f.is_error ? GX.err : GX.text1).textSelection(.enabled).fixedSize()
                    }
                    .padding(16)
                }
                .toolbar {
                    ToolbarItem(placement: .primaryAction) { CopyButton(text: f.text) }
                }
            }
            .background(GX.terminal.ignoresSafeArea())
            .navigationTitle((path as NSString).lastPathComponent)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(t("common.close")) { dismiss() } } }
        }
    }
}

// MARK: - Activity

private struct ActivityPane: View {
    let vm: Vm

    var body: some View {
        let calls = vm.recent_tool_calls ?? []
        List {
            if calls.isEmpty { EmptyState(title: t("vm.noCalls"), message: t("vm.noCallsBody"), systemImage: "waveform.path.ecg").gxRow() }
            ForEach(Array(calls.enumerated()), id: \.offset) { _, c in
                NavigationLink(value: Route.session(c.session_id)) {
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(spacing: 8) {
                            TagView(c.tool, tone: c.is_error ? .err : .plain)
                            Text(c.agent).font(.gx(13)).foregroundStyle(GX.text2)
                            Spacer()
                            Text("\(Fmt.duration(c.duration_ms)) · \(Fmt.ago(c.at))").font(.mono(11)).foregroundStyle(GX.text3)
                        }
                        Text(c.summary).font(.mono(12)).foregroundStyle(GX.text2).lineLimit(2)
                    }
                }
                .gxRow()
            }
        }
        .listStyle(.plain)
    }
}

// MARK: - Snapshots

private struct SnapshotsPane: View {
    let vm: Vm
    @Environment(AppModel.self) private var app

    var body: some View {
        Remote(every: .seconds(4), load: { try await app.api.get("/api/vms/\(vm.id)/snapshots") as SnapshotList }) { d, reload in
            List {
                if !d.supported {
                    EmptyState(title: t("snap.unsupported"), message: vm.isHost ? t("snap.unsupportedHost") : t("snap.unsupportedNode"), systemImage: "camera").gxRow()
                } else {
                    if d.snapshots.isEmpty { EmptyState(title: t("snap.none"), message: t("snap.noneBody"), systemImage: "camera").gxRow() }
                    ForEach(d.snapshots) { s in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 8) {
                                Image(systemName: "camera").font(.system(size: 12)).foregroundStyle(GX.text3)
                                Text(s.name).font(.mono(13.5)).foregroundStyle(GX.text1).lineLimit(1)
                                Spacer()
                                if s.status == "creating" {
                                    ProgressView().controlSize(.mini)
                                    Text(t("snap.taking")).font(.mono(11)).foregroundStyle(GX.run)
                                }
                            }
                            Text([s.size_bytes.map { Fmt.bytes($0) } ?? "—", Fmt.ago(s.created_at), s.created_by ?? "—"].joined(separator: " · "))
                                .font(.gx(12)).foregroundStyle(GX.text3)
                            if let e = s.error { Text(e).font(.mono(11.5)).foregroundStyle(GX.err).lineLimit(3) }
                        }
                        .gxRow()
                        .swipeActions {
                            if d.can_manage && s.status != "creating" {
                                ActionButton(t("common.delete"), role: .destructive, confirm: t("snap.deleteConfirm", ["name": s.name])) {
                                    let _: JSONValue = try await app.api.delete("/api/vms/\(vm.id)/snapshots/\(s.id)")
                                    await reload()
                                }
                            }
                            if d.can_manage && s.status == "ready" {
                                ActionButton(t("snap.restore"), confirm: t("snap.restoreConfirm", ["name": s.name, "vm": vm.name])) {
                                    let _: JSONValue = try await app.api.post("/api/vms/\(vm.id)/snapshots/\(s.id)/restore")
                                    await reload()
                                }
                                .tint(GX.run)
                            }
                        }
                    }
                    Text(t("snap.note", ["node": vm.node_name ?? "—"])).font(.gx(12)).foregroundStyle(GX.text3).gxRow()
                }
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
    }
}

struct TakeSnapshotView: View {
    let vm: Vm
    let taken: () -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("before-upgrade", text: $name).font(.mono(15)).plainInput()
                } header: { Text(t("col.name")) } footer: { Text(t("snap.nameHint")) }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("snap.take"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: {
                        let n = name.trimmingCharacters(in: .whitespaces)
                        let _: JSONValue = try await app.api.post("/api/vms/\(vm.id)/snapshots", (n.isEmpty ? [:] : ["name": .string(n)]) as JSONValue)
                        dismiss()
                        taken()
                    }) { Text(t("snap.take")).bold() }
                }
            }
        }
        .presentationDetents([.medium])
    }
}
