import GXKit
import SwiftUI

/// Waits until typing pauses before a search runs.
struct Debounced: ViewModifier {
    @Binding var text: String
    @Binding var settled: String

    func body(content: Content) -> some View {
        content.task(id: text) {
            try? await Task.sleep(for: .milliseconds(300))
            if !Task.isCancelled { settled = text.trimmingCharacters(in: .whitespaces) }
        }
    }
}

// MARK: - Runs

/// The agent's sessions, with full-text search.
struct AgentRunsView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @State private var q = ""
    @State private var query = ""

    var body: some View {
        Remote(id: query, every: query.isEmpty ? .seconds(5) : nil, load: {
            try await app.api.get("/api/agents/\(agent.id)/sessions", query: query.isEmpty ? ["limit": "100"] : ["q": query, "limit": "50"]) as [SessionSummary]
        }) { runs, reload in
            List {
                if !query.isEmpty { Text(t("runs.keyword", ["n": "\(runs.count)"])).font(.mono(11.5)).foregroundStyle(GX.text3).gxRow() }
                if runs.isEmpty {
                    EmptyState(title: query.isEmpty ? t("overview.noRuns") : t("runs.noMatch"), message: query.isEmpty ? t("agent.noRunsBody") : nil, systemImage: "clock").gxRow()
                }
                ForEach(runs) { r in
                    NavigationLink(value: Route.session(r.id)) { RunRow(r: r, searching: !query.isEmpty) }.gxRow()
                }
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .searchable(text: $q, prompt: t("runs.search"))
        .modifier(Debounced(text: $q, settled: $query))
        .navigationTitle(t("agent.tab.runs"))
    }
}

private struct RunRow: View {
    let r: SessionSummary
    let searching: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                StatusDot(GX.sessionStatus(r.status))
                Text(r.title.isEmpty ? t("common.untitled") : r.title).font(.gx(15)).foregroundStyle(GX.text1).lineLimit(1)
                Spacer()
                Text(Fmt.clock(r.updated_at)).font(.mono(11.5)).foregroundStyle(GX.text3)
            }
            HStack(spacing: 6) {
                TagView(L.tr("trigger", r.kind))
                if searching {
                    Text(t("col.matches") + " \(r.matches ?? 0)").font(.mono(11.5)).foregroundStyle(GX.text2)
                } else {
                    Text(t("chat.tokensInOut", ["in": Fmt.compact(r.input_tokens), "out": Fmt.compact(r.output_tokens)])).font(.mono(11.5)).foregroundStyle(GX.text2)
                    if let c = r.cache_read_tokens, c > 0, r.input_tokens > 0 {
                        Text(t("runs.cached", ["pct": "\(Int((Double(c) / Double(r.input_tokens) * 100).rounded()))"])).font(.mono(11.5)).foregroundStyle(GX.text3)
                    }
                    Spacer()
                    Text(r.created_by ?? L.tr("trigger", r.kind)).font(.gx(12)).foregroundStyle(GX.text3).lineLimit(1)
                }
            }
            ForEach(r.snippets ?? [], id: \.message_id) { s in
                HStack(alignment: .top, spacing: 8) {
                    Text(s.role).font(.mono(11)).foregroundStyle(GX.text3).frame(width: 64, alignment: .leading)
                    Text(s.text).font(.gx(12)).foregroundStyle(GX.text3).lineLimit(2)
                }
            }
        }
        .padding(.vertical, 4)
    }
}

extension GX {
    /// Sessions show running and queued as active, like the panel.
    static func sessionStatus(_ s: String) -> String { s == "running" || s == "queued" ? "active" : s }
}

// MARK: - Memory

struct MemorySuggestion: Codable, Hashable, Identifiable {
    struct Change: Codable, Hashable {
        let text: String?
        let old: String?
        let new: String?
        let name: String?
        let description: String?
        let content: String?
    }

    struct SessionRef: Codable, Hashable {
        let id: String
        let title: String?
    }

    let id: String
    let kind: String
    let change: Change
    let reason: String
    let status: String
    let error: String?
    let session: SessionRef?
    let created_at: String
    let decided_at: String?
}

/// Long-term memory, memory review and saved memos.
struct AgentMemoryView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @State private var q = ""
    @State private var query = ""
    @State private var limit = 100
    @State private var ltm: String?
    @State private var ltmDoc: LongTermMemory?
    @State private var review: String = "off"
    @State private var suggestions: [MemorySuggestion] = []
    @State private var tick = 0

    var manage: Bool { agent.can_manage != false }

    var body: some View {
        List {
            longTerm
            reviewSection
            Remote(id: "\(query)-\(limit)-\(tick)", load: {
                try await app.api.get("/api/agents/\(agent.id)/memories", query: query.isEmpty ? ["limit": "\(limit)"] : ["q": query]) as MemoryList
            }) { d, reload in
                memos(d, reload: reload)
            }
        }
        .listStyle(.insetGrouped)
        .gxBackground()
        .searchable(text: $q, prompt: t("memory.search"))
        .modifier(Debounced(text: $q, settled: $query))
        .navigationTitle(t("agent.tab.memory"))
        .task { await loadSide() }
        .refreshable {
            await loadSide()
            tick += 1
        }
    }

    func loadSide() async {
        review = agent.harness?.memory_review ?? "off"
        ltmDoc = try? await app.api.get("/api/agents/\(agent.id)/long-term-memory")
        suggestions = (try? await app.api.get("/api/agents/\(agent.id)/memory-suggestions")) ?? []
    }

    @ViewBuilder var longTerm: some View {
        if let d = ltmDoc {
            let value = ltm ?? d.content
            let n = value.count
            let dirty = ltm != nil && ltm != d.content
            Section {
                TextField(t("ltm.placeholder"), text: Binding(get: { value }, set: { ltm = $0 }), axis: .vertical)
                    .font(.mono(13)).lineLimit(5...16).disabled(!manage)
                if manage && dirty {
                    ActionButton(t("common.save")) {
                        ltmDoc = try await app.api.put("/api/agents/\(agent.id)/long-term-memory", ["content": .string(ltm ?? "")] as JSONValue)
                        ltm = nil
                    }
                    .disabled(n > d.max)
                }
            } header: { Text(t("ltm.title")) } footer: {
                Text((n > d.max ? t("ltm.over", ["n": "\(n - d.max)"]) : t("ltm.count", ["n": Fmt.number(n), "max": Fmt.number(d.max)])) + " · " + t("ltm.applies") + (d.updated_at.map { " · " + t("ltm.updated", ["ago": Fmt.ago($0)]) } ?? ""))
                    .foregroundStyle(n > d.max ? GX.err : GX.text3)
            }
            .listRowBackground(GX.surface)
        }
    }

    @ViewBuilder var reviewSection: some View {
        let open = suggestions.filter { $0.status == "pending" || $0.status == "failed" }
        Section {
            Picker(t("review.setting"), selection: Binding(get: { review }, set: { m in
                review = m
                Task {
                    var h = agent.harness ?? Harness()
                    h.memory_review = m == "off" ? nil : m
                    let _: JSONValue? = try? await app.api.patch("/api/agents/\(agent.id)", ["harness": try JSONValue(encoding: h)] as JSONValue)
                }
            })) {
                Text(t("review.off")).tag("off")
                Text(t("review.suggest")).tag("suggest")
                Text(t("review.auto")).tag("auto")
            }
            .disabled(!manage)
            ForEach(open) { s in
                SuggestionRow(s: s)
                    .swipeActions {
                        if manage {
                            ActionButton(t("review.reject"), role: .destructive) { try await decide(s, false) }
                            ActionButton(s.status == "failed" ? t("review.retry") : t("review.apply")) { try await decide(s, true) }.tint(GX.ok)
                        }
                    }
            }
        } header: { Text(t("review.title")) } footer: { Text(t("review.settingSub")) }
        .listRowBackground(GX.surface)
    }

    func decide(_ s: MemorySuggestion, _ apply: Bool) async throws {
        let _: JSONValue = try await app.api.post("/api/agents/\(agent.id)/memory-suggestions/\(s.id)", ["apply": .bool(apply)] as JSONValue)
        await loadSide()
        tick += 1
    }

    @ViewBuilder func memos(_ d: MemoryList, reload: @escaping () async -> Void) -> some View {
        Section {
            if let note = d.note { Text(note).font(.mono(12)).foregroundStyle(GX.warn) }
            if d.total == 0 {
                EmptyState(title: t("memory.none"), message: agent.tools.contains("memory") ? t("memory.noneBody") : t("memory.toolOff"), systemImage: "brain")
            } else if d.items.isEmpty {
                Text(t("memory.noMatch")).foregroundStyle(GX.text3)
            }
            ForEach(d.items) { m in
                DisclosureGroup {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(m.content).font(.gx(13)).foregroundStyle(GX.text2).textSelection(.enabled)
                        if let sid = m.session_id {
                            NavigationLink(value: Route.session(sid)) { Text(t("memory.fromSession", ["id": String(sid.prefix(8))])).font(.mono(11)) }
                        }
                        Text(t("memory.updatedAt", ["at": Fmt.dateTime(m.updated_at)])).font(.mono(11)).foregroundStyle(GX.text3)
                    }
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        HStack {
                            Text(m.name).font(.mono(13.5)).foregroundStyle(GX.text1)
                            if d.embedding != nil, query.isEmpty, m.indexed == false { TagView(t("memory.notIndexed")) }
                            Spacer()
                            Text(query.isEmpty ? Fmt.ago(m.updated_at) : String(format: "%.2f", m.score ?? 0)).font(.mono(11.5)).foregroundStyle(GX.text3)
                        }
                        Text(m.description).font(.gx(12.5)).foregroundStyle(GX.text3).lineLimit(2)
                    }
                }
                .swipeActions {
                    if manage {
                        ActionButton(t("common.delete"), role: .destructive, confirm: t("memory.deleteConfirm", ["name": m.name])) {
                            let _: JSONValue = try await app.api.delete("/api/agents/\(agent.id)/memories/\(m.name.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed.subtracting(CharacterSet(charactersIn: "/"))) ?? m.name)")
                            await reload()
                        }
                    }
                }
            }
            if query.isEmpty, d.items.count < d.total, limit < 500 {
                Button(t("memory.showMore")) { limit = min(500, limit + 100) }
            }
        } header: {
            HStack {
                Text(t("memory.title"))
                Spacer()
                Text(d.embedding == nil ? t("memory.keyword") : t("memory.semantic", ["model": String(d.embedding!.split(separator: ":", maxSplits: 1).last ?? "")]))
                Text("· " + t("memory.count", ["n": "\(d.total)"]))
            }
        }
        .listRowBackground(GX.surface)
    }
}

private struct SuggestionRow: View {
    let s: MemorySuggestion

    var body: some View {
        let c = s.change
        let (tag, title, body): (String, String, String) =
            s.kind == "memo_write" ? ("memo", c.name ?? "", c.content ?? "")
            : s.kind == "long_term_append" ? ("long-term", t("review.addLine"), c.text ?? "")
            : ("long-term", t("review.changeLine"), "\(c.old ?? "") → \((c.new ?? "").isEmpty ? t("review.removed") : c.new!)")
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                TagView(tag)
                Text(title).font(s.kind == "memo_write" ? .mono(13) : .gx(13.5)).foregroundStyle(GX.text1)
                if s.status == "failed" { TagView(t("status.failed"), tone: .err) }
            }
            Text(body).font(.gx(12.5)).foregroundStyle(GX.text2).lineLimit(4)
            Text([s.session.map { t("review.from", ["title": ($0.title ?? "").isEmpty ? t("chat.new") : $0.title!]) } ?? t("review.fromDeleted"), Fmt.ago(s.decided_at ?? s.created_at), s.reason.isEmpty ? nil : s.reason].compactMap { $0 }.joined(separator: " · "))
                .font(.gx(11.5)).foregroundStyle(GX.text3)
            if let e = s.error { Text(e).font(.mono(11.5)).foregroundStyle(GX.err) }
        }
        .padding(.vertical, 2)
    }
}

// MARK: - MCP

struct AgentMcpView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @State private var adding = false
    @State private var tick = 0

    var body: some View {
        Remote(id: tick, load: { try await app.api.get("/api/agents/\(agent.id)/mcp") as [McpServer] }) { list, reload in
            List {
                if list.isEmpty { EmptyState(title: t("mcp.none"), message: t("mcp.noneBody"), systemImage: "powerplug").gxRow() }
                ForEach(list) { m in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text(m.name).font(.mono(14)).foregroundStyle(GX.text1)
                            TagView(m.transport)
                            if m.has_env { Text(t("mcp.secrets")).font(.gx(11.5)).foregroundStyle(GX.text3) }
                        }
                        Text(m.transport == "stdio" ? ([m.command ?? ""] + m.args).joined(separator: " ") : m.url ?? "")
                            .font(.mono(12)).foregroundStyle(GX.text2).lineLimit(2)
                    }
                    .gxRow()
                    .swipeActions {
                        if agent.can_manage != false {
                            ActionButton(t("common.delete"), role: .destructive) {
                                let _: JSONValue = try await app.api.delete("/api/agents/\(agent.id)/mcp/\(m.id)")
                                await reload()
                            }
                        }
                    }
                }
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.mcp"))
        .toolbar {
            if agent.can_manage != false {
                ToolbarItem(placement: .primaryAction) { Button { adding = true } label: { Image(systemName: "plus") } }
            }
        }
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { AddMcpView(agent: agent) }
    }
}

private struct AddMcpView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var transport = "stdio"
    @State private var command = ""
    @State private var args = ""
    @State private var url = ""
    @State private var env = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(t("common.name"), text: $name, prompt: Text("github")).font(.mono(15)).plainInput()
                    Picker("", selection: $transport) {
                        Text(t("mcp.stdio")).tag("stdio")
                        Text("HTTP").tag("http")
                    }
                    .pickerStyle(.segmented)
                }
                Section {
                    if transport == "stdio" {
                        TextField(t("mcp.command"), text: $command, prompt: Text("npx")).font(.mono(14)).plainInput()
                        TextField(t("mcp.args"), text: $args, prompt: Text("-y @modelcontextprotocol/server-github")).font(.mono(14)).plainInput()
                    } else {
                        TextField(t("col.url"), text: $url, prompt: Text("https://mcp.example.com/mcp")).font(.mono(14)).plainInput().keyboardType(.URL)
                    }
                }
                Section {
                    TextField(transport == "stdio" ? "KEY=value" : "Authorization: Bearer …", text: $env, axis: .vertical).font(.mono(13)).lineLimit(2...8).plainInput()
                } header: { Text(transport == "stdio" ? t("mcp.env") : t("mcp.headers")) } footer: { Text(t("mcp.encrypted")) }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("mcp.add"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: add) { Text(t("mcp.addServer")).bold() }.disabled(name.isEmpty)
                }
            }
        }
    }

    func add() async throws {
        let sep: Character = transport == "http" ? ":" : "="
        var pairs: [String: JSONValue] = [:]
        for line in env.split(separator: "\n") {
            let l = line.trimmingCharacters(in: .whitespaces)
            guard !l.isEmpty, let i = l.firstIndex(of: sep) else { continue }
            pairs[l[..<i].trimmingCharacters(in: .whitespaces)] = .string(l[l.index(after: i)...].trimmingCharacters(in: .whitespaces))
        }
        let body: JSONValue = [
            "name": .string(name), "transport": .string(transport),
            "command": command.isEmpty ? .null : .string(command),
            "args": .array(args.split(whereSeparator: \.isWhitespace).map { .string(String($0)) }),
            "url": url.isEmpty ? .null : .string(url), "env": .object(pairs),
        ]
        let _: JSONValue = try await app.api.post("/api/agents/\(agent.id)/mcp", body)
        dismiss()
    }
}

extension View {
    /// No capitals or autocorrect: names, commands and URLs.
    func plainInput() -> some View {
        textInputAutocapitalization(.never).autocorrectionDisabled()
    }
}

// MARK: - Schedules and webhooks

struct AgentSchedulesView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @State private var adding = false
    @State private var tick = 0
    @State private var opened: String?

    var body: some View {
        Remote(id: tick, load: { try await app.api.get("/api/orgs/\(app.org!.id)/automation") as Automation }) { auto, reload in
            let mine = auto.schedules.filter { $0.agent_id == agent.id }
            List {
                if mine.isEmpty { EmptyState(title: t("automation.noSchedules"), message: t("sched.noneBody"), systemImage: "timer").gxRow() }
                ForEach(mine) { s in
                    ScheduleRow(s: s, manage: agent.can_manage != false, changed: reload) { opened = $0 }.gxRow()
                }
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.schedules"))
        .toolbar {
            if agent.can_manage != false {
                ToolbarItem(placement: .primaryAction) { Button { adding = true } label: { Image(systemName: "plus") } }
            }
        }
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { NewScheduleView(agentId: agent.id) }
        .navigationDestination(item: $opened) { ConversationView(id: $0) }
    }
}

/// A schedule with its next run, on/off and run-now (shared with Automation).
struct ScheduleRow: View {
    let s: Schedule
    let manage: Bool
    var showAgent = false
    let changed: () async -> Void
    let open: (String) -> Void
    @Environment(AppModel.self) private var app
    @State private var enabled: Bool?

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text(s.name.isEmpty ? s.cron : s.name).font(.gx(15)).foregroundStyle(GX.text1).lineLimit(1)
                Spacer()
                Toggle("", isOn: Binding(get: { enabled ?? s.enabled }, set: { v in
                    enabled = v
                    Task {
                        let _: JSONValue? = try? await app.api.patch("/api/schedules/\(s.id)", ["enabled": .bool(v)] as JSONValue)
                        await changed()
                        enabled = nil
                    }
                }))
                .labelsHidden().disabled(!manage)
            }
            Text(s.prompt).font(.gx(12.5)).foregroundStyle(GX.text3).lineLimit(2)
            HStack(spacing: 8) {
                Text(s.cron).font(.mono(12)).foregroundStyle(GX.text2)
                Text((enabled ?? s.enabled) ? "→ " + Fmt.until(s.next_run_at) : t("automation.paused")).font(.mono(11.5)).foregroundStyle(GX.text3)
                if showAgent { Text(s.agent).font(.mono(11.5)).foregroundStyle(GX.text3) }
                Spacer()
                if let st = s.last_status { StatusLabel(status: st) }
            }
        }
        .padding(.vertical, 4)
        .swipeActions {
            if manage {
                ActionButton(t("common.delete"), role: .destructive) {
                    let _: JSONValue = try await app.api.delete("/api/schedules/\(s.id)")
                    await changed()
                }
                ActionButton(t("sched.runNow")) {
                    struct R: Decodable { let session_id: String }
                    let r: R = try await app.api.post("/api/schedules/\(s.id)/run")
                    open(r.session_id)
                }
                .tint(GX.run)
            }
        }
    }
}

struct NewScheduleView: View {
    let agentId: String?
    var agents: [Agent] = []
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var cron = "0 9 * * 1-5"
    @State private var prompt = ""
    @State private var picked = ""

    var body: some View {
        NavigationStack {
            Form {
                if agentId == nil {
                    Picker(t("col.agent"), selection: $picked) {
                        Text("—").tag("")
                        ForEach(agents) { Text($0.name).tag($0.id) }
                    }
                }
                Section {
                    TextField(t("common.name"), text: $name, prompt: Text(t("sched.namePh")))
                }
                Section {
                    TextField(t("col.cron"), text: $cron).font(.mono(15)).plainInput()
                } footer: { Text(t("sched.cronHint")) }
                Section(t("sched.prompt")) {
                    TextField(t("sched.prompt"), text: $prompt, axis: .vertical).lineLimit(3...10)
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("sched.new"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: {
                        let id = agentId ?? picked
                        let _: JSONValue = try await app.api.post("/api/agents/\(id)/schedules", ["name": .string(name), "cron": .string(cron), "prompt": .string(prompt)] as JSONValue)
                        dismiss()
                    }) { Text(t("sched.add")).bold() }
                    .disabled(prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || (agentId == nil && picked.isEmpty))
                }
            }
        }
    }
}

struct AgentWebhooksView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @State private var adding = false
    @State private var tick = 0

    var body: some View {
        Remote(id: tick, load: { try await app.api.get("/api/orgs/\(app.org!.id)/automation") as Automation }) { auto, reload in
            let mine = auto.webhooks.filter { $0.agent_id == agent.id }
            List {
                if mine.isEmpty { EmptyState(title: t("automation.noWebhooks"), message: t("hook.noneBody"), systemImage: "link").gxRow() }
                ForEach(mine) { w in
                    WebhookRow(w: w, manage: agent.can_manage != false, changed: reload).gxRow()
                }
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.webhooks"))
        .toolbar {
            if agent.can_manage != false {
                ToolbarItem(placement: .primaryAction) { Button { adding = true } label: { Image(systemName: "plus") } }
            }
        }
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { NewWebhookView(agentId: agent.id) }
    }
}

struct WebhookRow: View {
    let w: Webhook
    let manage: Bool
    var showAgent = false
    let changed: () async -> Void
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(w.name).font(.gx(15)).foregroundStyle(GX.text1)
                if showAgent { Text(w.agent).font(.mono(11.5)).foregroundStyle(GX.text3) }
                Spacer()
                Text(t("time.ago", ["t": Fmt.ago(w.created_at)])).font(.mono(11.5)).foregroundStyle(GX.text3)
            }
            HStack {
                Text(w.url).font(.mono(11.5)).foregroundStyle(GX.text2).lineLimit(1).truncationMode(.middle)
                CopyButton(text: w.url)
            }
        }
        .padding(.vertical, 4)
        .swipeActions {
            if manage {
                ActionButton(t("common.delete"), role: .destructive) {
                    let _: JSONValue = try await app.api.delete("/api/webhooks/\(w.id)")
                    await changed()
                }
            }
        }
    }
}

struct NewWebhookView: View {
    let agentId: String?
    var agents: [Agent] = []
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var template = t("hook.defaultTemplate")
    @State private var picked = ""
    @State private var created: (url: String, secret: String)?

    var body: some View {
        NavigationStack {
            Form {
                if let c = created {
                    Section { Text(t("hook.copySecret")).foregroundStyle(GX.warn) }
                    Section(t("col.url")) { copyRow(c.url) }
                    Section(t("hook.secret")) { copyRow(c.secret) }
                    Section(t("hook.example")) {
                        copyRow("curl -X POST \(c.url) -H 'X-GX-Secret: \(c.secret)' -H 'content-type: application/json' -d '{\"hello\":\"world\"}'")
                    }
                } else {
                    if agentId == nil {
                        Picker(t("col.agent"), selection: $picked) {
                            Text("—").tag("")
                            ForEach(agents) { Text($0.name).tag($0.id) }
                        }
                    }
                    Section { TextField(t("common.name"), text: $name, prompt: Text("github-issues")).plainInput() }
                    Section {
                        TextField(t("hook.template"), text: $template, axis: .vertical).font(.mono(13)).lineLimit(3...10)
                    } header: { Text(t("hook.template")) } footer: { Text(t("hook.templateHint")) }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(created == nil ? t("hook.new") : t("hook.created"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if created != nil {
                    ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { dismiss() }.bold() }
                } else {
                    ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: {
                            struct R: Decodable { let url: String; let secret: String }
                            let r: R = try await app.api.post("/api/agents/\(agentId ?? picked)/webhooks", ["name": .string(name), "prompt_template": .string(template)] as JSONValue)
                            created = (r.url, r.secret)
                        }) { Text(t("hook.create")).bold() }
                        .disabled(agentId == nil && picked.isEmpty)
                    }
                }
            }
        }
        .interactiveDismissDisabled(created != nil)
    }

    func copyRow(_ s: String) -> some View {
        HStack(alignment: .top) {
            Text(s).font(.mono(12)).foregroundStyle(GX.text1).textSelection(.enabled)
            Spacer()
            CopyButton(text: s)
        }
    }
}
