import GXKit
import SwiftUI

/// Plugin repositories and what they offer; install on agents.
struct PluginsView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var installing: Installing?
    @State private var tick = 0

    struct Installing: Identifiable {
        let repo: PluginRepo
        let plugin: CatalogPlugin
        var id: String { repo.id + plugin.name }
    }

    static func matches(_ p: CatalogPlugin, _ q: String) -> Bool {
        if q.isEmpty { return true }
        let hay = ([p.name, p.description, p.category ?? "", p.author ?? ""] + p.skills.map(\.name) + p.mcp.map(\.name)).joined(separator: " ").lowercased()
        return q.lowercased().split(whereSeparator: \.isWhitespace).allSatisfy { hay.contains($0) }
    }

    static func offerTags(_ p: CatalogPlugin) -> [String] {
        var tags: [String] = []
        let n = { (k: String, c: Int) in L.tr(k, c == 1 ? "one" : "other", ["n": c]) }
        if !p.skills.isEmpty { tags.append(n("plugins.skills", p.skills.count)) }
        if !p.mcp.isEmpty { tags.append(t("plugins.mcp", ["n": "\(p.mcp.count)"])) }
        if !p.vars.isEmpty { tags.append(n("plugins.settings", p.vars.count)) }
        return tags
    }

    var body: some View {
        let org = app.org!
        Remote(id: "\(org.id)-\(tick)", load: { try await app.api.get("/api/orgs/\(org.id)/plugin-repos") as [PluginRepo] }) { repos, reload in
            List {
                if repos.isEmpty { EmptyState(title: t("plugins.noRepos"), message: t("plugins.noReposBody"), systemImage: "puzzlepiece").gxRow() }
                ForEach(repos) { r in
                    let found = r.plugins.filter { Self.matches($0, query) }
                    if query.isEmpty || !found.isEmpty {
                        Section {
                            if let e = r.error { Text(t("plugins.syncError", ["error": e])).font(.gx(12.5)).foregroundStyle(GX.warn) }
                            if r.plugins.isEmpty && r.error == nil { Text(t("plugins.emptyRepo")).font(.gx(13)).foregroundStyle(GX.text3) }
                            ForEach(found) { p in
                                PluginCard(plugin: p) { installing = Installing(repo: r, plugin: p) }
                            }
                        } header: {
                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    Image(systemName: "shippingbox")
                                    Text(r.name.isEmpty ? r.source : r.name).font(.gx(14, .semibold)).textCase(nil).foregroundStyle(GX.text1)
                                    TagView(r.is_default ? t("plugins.official") : t("plugins.community"))
                                    Spacer()
                                    Text(t("plugins.count", ["n": "\(r.plugins.count)"])).font(.mono(11)).textCase(nil)
                                }
                                if !r.description.isEmpty { Text(r.description).font(.gx(12.5)).textCase(nil).foregroundStyle(GX.text2) }
                            }
                        }
                        .listRowBackground(GX.surface)
                    }
                }
                RepositoriesSection(repos: repos, admin: app.isAdmin, changed: reload)
            }
            .listStyle(.insetGrouped)
            .refreshable { await reload() }
        }
        .gxBackground()
        .searchable(text: $query, prompt: t("plugins.search"))
        .navigationTitle(t("nav.plugins"))
        .sheet(item: $installing, onDismiss: { tick += 1 }) { InstallPluginView(repo: $0.repo, plugin: $0.plugin) }
    }
}

private struct PluginCard: View {
    let plugin: CatalogPlugin
    let install: () -> Void

    var body: some View {
        let p = plugin
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: "puzzlepiece.extension").font(.system(size: 13)).foregroundStyle(GX.text2)
                Text(p.name).font(.mono(13.5, .medium))
                if let v = p.version { Text("v\(v)").font(.mono(11)).foregroundStyle(GX.text3) }
                Spacer()
                if !p.installed_on.isEmpty {
                    StatusDot("online")
                    Text(p.installed_on.count == 1 ? p.installed_on[0].name : t("plugins.onAgents", ["n": "\(p.installed_on.count)"]))
                        .font(.mono(11)).foregroundStyle(GX.text2).lineLimit(1)
                }
            }
            Text(p.description.isEmpty ? t("plugins.noDescription") : p.description).font(.gx(12.5)).foregroundStyle(p.description.isEmpty ? GX.text3 : GX.text2).lineLimit(3)
            HStack {
                FlowTags(tags: PluginsView.offerTags(p) + (p.external != nil ? [t("plugins.external")] : []))
                if p.error != nil { TagView(t("plugins.unavailable"), tone: .warn) }
                Spacer()
                Button(action: install) { Label(t("plugins.install"), systemImage: "plus").font(.gx(12.5, .medium)) }
                    .buttonStyle(SmallButtonStyle())
                    .disabled(p.error != nil)
            }
        }
        .padding(.vertical, 4)
    }
}

private struct RepositoriesSection: View {
    let repos: [PluginRepo]
    let admin: Bool
    let changed: () async -> Void
    @Environment(AppModel.self) private var app
    @State private var source = ""

    var body: some View {
        Section {
            ForEach(repos) { r in
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(r.name.isEmpty ? r.source : r.name).font(.mono(13))
                        Text((r.is_default ? t("plugins.official") : t("plugins.community")) + " · " + (r.error != nil ? t("plugins.syncFailed") : t("plugins.synced", ["ago": Fmt.ago(r.synced_at)])))
                            .font(.gx(12)).foregroundStyle(r.error != nil ? GX.warn : GX.text3)
                    }
                    Spacer()
                    if admin {
                        ActionButton(action: {
                            let _: JSONValue = try await app.api.post("/api/plugin-repos/\(r.id)/sync")
                            await changed()
                        }) { Image(systemName: "arrow.clockwise").foregroundStyle(GX.text3) }
                        .buttonStyle(.plain)
                    }
                    if r.is_default { Image(systemName: "lock").foregroundStyle(GX.text3) }
                }
                .swipeActions {
                    if admin && !r.is_default {
                        ActionButton(t("common.delete"), role: .destructive, confirm: t("plugins.removeConfirm", ["repo": r.source])) {
                            let _: JSONValue = try await app.api.delete("/api/plugin-repos/\(r.id)")
                            await changed()
                        }
                    }
                }
            }
            if admin {
                HStack {
                    TextField("owner/repo", text: $source).font(.mono(13)).plainInput()
                    ActionButton(t("common.add")) {
                        let _: JSONValue = try await app.api.post("/api/orgs/\(app.org!.id)/plugin-repos", ["source": .string(source.trimmingCharacters(in: .whitespaces))] as JSONValue)
                        source = ""
                        await changed()
                    }
                    .buttonStyle(SmallButtonStyle())
                    .disabled(source.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        } header: { Text(t("plugins.repositories")) } footer: { Text(admin ? t("plugins.addRepoHint") : t("plugins.adminsAdd")) }
        .listRowBackground(GX.surface)
    }
}

/// Install a repository's plugin on one or more agents.
struct InstallPluginView: View {
    let repo: PluginRepo
    let plugin: CatalogPlugin
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var picked: Set<String> = []
    @State private var env: [String: String] = [:]
    @State private var errors: [String] = []

    var body: some View {
        let p = plugin
        let installed = Set(p.installed_on.map(\.id))
        NavigationStack {
            Remote(load: { try await app.api.get("/api/orgs/\(app.org!.id)/agents") as [Agent] }) { agents, _ in
                let manageable = agents.filter { $0.can_manage != false }
                Form {
                    Section {
                        if !p.description.isEmpty { Text(p.description).font(.gx(13)).foregroundStyle(GX.text2) }
                        FlowTags(tags: p.skills.map { t("plugins.skillTag", ["name": $0.name]) } + p.mcp.map { t("plugins.mcpTag", ["name": $0.name, "transport": $0.transport ?? ""]) })
                        if let ext = p.external { Text(t("plugins.externalHint", ["source": ext])).font(.gx(12)).foregroundStyle(GX.text3) }
                        if p.author != nil || p.homepage != nil {
                            Text([p.author, p.homepage].compactMap { $0 }.joined(separator: " · ")).font(.gx(12)).foregroundStyle(GX.text3)
                        }
                    } footer: { Text("\(repo.source)\(p.version.map { " · v\($0)" } ?? "")") }
                    Section(t("nav.agents")) {
                        if manageable.isEmpty { Text(t("plugins.noAgents")).foregroundStyle(GX.text3) }
                        ForEach(manageable) { a in
                            let has = installed.contains(a.id)
                            Button {
                                if picked.contains(a.id) { picked.remove(a.id) } else { picked.insert(a.id) }
                            } label: {
                                HStack {
                                    Image(systemName: has ? "checkmark" : picked.contains(a.id) ? "checkmark.circle.fill" : "circle")
                                        .foregroundStyle(has ? GX.text3 : picked.contains(a.id) ? GX.text1 : GX.text3)
                                    Text(a.name).font(.mono(13.5)).foregroundStyle(GX.text1)
                                    Spacer()
                                    Text(has ? t("plugins.alreadyInstalled") : a.description).font(.gx(12)).foregroundStyle(GX.text3).lineLimit(1)
                                }
                            }
                            .disabled(has)
                        }
                    }
                    ForEach(p.vars, id: \.name) { v in
                        Section {
                            SecureField("", text: Binding(get: { env[v.name] ?? "" }, set: { env[v.name] = $0 })).font(.mono(13))
                        } header: { Text(v.name + (v.required ? "" : " (\(t("plugins.optional")))")).textCase(nil) } footer: {
                            Text(t("plugins.varHint", ["servers": p.mcp.map(\.name).joined(separator: ", ")]))
                        }
                    }
                    if !errors.isEmpty {
                        Section { ForEach(errors, id: \.self) { Text($0).font(.gx(12.5)).foregroundStyle(GX.err) } }
                    }
                }
                .scrollContentBackground(.hidden)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: { await install(agents) }) {
                            Text(L.tr("plugins.installOn", picked.count == 1 ? "one" : "other", ["n": picked.count])).bold()
                        }
                        .disabled(picked.isEmpty)
                    }
                }
            }
            .gxBackground()
            .navigationTitle(t("plugins.installTitle", ["name": p.name]))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } } }
        }
    }

    func install(_ agents: [Agent]) async {
        errors = []
        var failed: [String] = []
        var left: Set<String> = []
        let values = env.filter { !$0.value.trimmingCharacters(in: .whitespaces).isEmpty }.mapValues { JSONValue.string($0) }
        for id in picked {
            do {
                let _: JSONValue = try await app.api.post("/api/agents/\(id)/plugins", ["repo_id": .string(repo.id), "plugin": .string(plugin.name), "env": .object(values)] as JSONValue)
            } catch {
                app.check(error)
                failed.append("\(agents.first { $0.id == id }?.name ?? id): \(error.localizedDescription)")
                left.insert(id)
            }
        }
        if failed.isEmpty { dismiss() } else {
            errors = failed
            picked = left
        }
    }
}
