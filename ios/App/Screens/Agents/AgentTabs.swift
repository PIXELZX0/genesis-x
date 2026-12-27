import AuthenticationServices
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
        .groupedList()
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

/// An MCP server's OAuth sign-in in the system's browser sheet. The server keeps the
/// code when the sheet comes back to genesisx://, and the app finishes it with its own
/// sign-in (api/mcp.rs).
enum McpSignIn {
    static let returnTo = "genesisx://mcp-oauth"

    @MainActor
    static func connect(_ app: AppModel, agent: Agent, body: [String: JSONValue], browser: WebAuthenticationSession) async throws {
        var body = body
        body["return_to"] = .string(returnTo)
        let start: McpOAuthStart = try await app.api.post("/api/agents/\(agent.id)/mcp/oauth", JSONValue.object(body))
        guard let url = URL(string: start.authorize_url) else { throw GXError(status: -1, message: t("mcp.test.failed")) }
        let back = try await browser.authenticate(using: url, callbackURLScheme: AccountPasskeys.callbackScheme, preferredBrowserSession: .shared)
        let items = URLComponents(url: back, resolvingAgainstBaseURL: false)?.queryItems ?? []
        let value = { (k: String) in items.first(where: { $0.name == k })?.value }
        guard value("state") == start.state else { throw GXError(status: -1, message: t("mcp.test.failed")) }
        guard value("status") == "ok" else { throw GXError(status: -1, message: value("message") ?? t("mcp.test.failed")) }
        let _: JSONValue = try await app.api.post("/api/mcp/oauth/finish", JSONValue.object(["state": .string(start.state)]))
    }
}

private struct McpAuthLine: View {
    let m: McpServer

    var body: some View {
        let auth = m.auth ?? (m.has_env ? (m.transport == "http" ? "headers" : "env") : "none")
        let label: String = switch auth {
        case "oauth": t("mcp.auth.oauthAt", ["issuer": m.oauth_issuer ?? ""])
        case "headers": t("mcp.auth.headers")
        case "env": t("mcp.auth.env")
        default: t("mcp.auth.none")
        }
        HStack(spacing: 6) {
            Image(systemName: auth == "oauth" ? "key" : auth == "none" ? "globe" : "key.horizontal").font(.system(size: 11)).foregroundStyle(GX.text3)
            Text(label).font(.mono(11.5)).foregroundStyle(GX.text2)
        }
    }
}

private struct McpStatusDot: View {
    let color: Color
    let text: String

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(color).frame(width: 6, height: 6)
            Text(text).font(.gx(12)).foregroundStyle(color).lineLimit(2)
        }
    }
}

struct AgentMcpView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @Environment(\.webAuthenticationSession) private var browser
    @State private var adding = false
    @State private var tick = 0
    @State private var tested: [ID: McpProbe] = [:]
    @State private var testing: Set<ID> = []
    @State private var error: String?

    var body: some View {
        Remote(id: tick, load: { try await app.api.get("/api/agents/\(agent.id)/mcp") as [McpServer] }) { list, reload in
            List {
                if list.isEmpty { EmptyState(title: t("mcp.none"), message: t("mcp.noneBody"), systemImage: "powerplug").gxRow() }
                ForEach(list) { m in
                    VStack(alignment: .leading, spacing: 5) {
                        HStack {
                            Text(m.name).font(.mono(15)).foregroundStyle(GX.text1)
                            TagView(m.transport)
                            if m.added_by_agent == true { Text(t("mcp.byAgent")).font(.gx(11.5)).foregroundStyle(GX.text3) }
                        }
                        Text(m.transport == "stdio" ? ([m.command ?? ""] + m.args).joined(separator: " ") : m.url ?? "")
                            .font(.mono(12)).foregroundStyle(GX.text2).lineLimit(2)
                        HStack(spacing: 10) {
                            McpAuthLine(m: m)
                            if m.signInExpired {
                                McpStatusDot(color: GX.warn, text: t("mcp.signInExpired"))
                            } else if testing.contains(m.id) {
                                Text(t("mcp.testing")).font(.gx(12)).foregroundStyle(GX.text3)
                            } else if let p = tested[m.id] {
                                McpStatusDot(color: p.ok ? GX.ok : GX.err, text: p.ok ? t("mcp.tools", ["n": "\(p.tools ?? 0)"]) : p.error ?? t("mcp.test.failed"))
                            } else if m.auth == "oauth" {
                                McpStatusDot(color: GX.ok, text: t("mcp.signedIn"))
                            }
                        }
                        if m.signInExpired, agent.can_manage != false {
                            ActionButton(action: { try await reconnect(m); await reload() }) {
                                Label(t("mcp.reconnect"), systemImage: "arrow.clockwise").font(.gx(14, .medium))
                            }
                            .buttonStyle(.bordered)
                            .padding(.top, 2)
                        }
                    }
                    .gxRow()
                    .swipeActions {
                        if agent.can_manage != false {
                            ActionButton(t("common.delete"), role: .destructive) {
                                let _: JSONValue = try await app.api.delete("/api/agents/\(agent.id)/mcp/\(m.id)")
                                await reload()
                            }
                            ActionButton(t("mcp.test")) { await test(m) }
                        }
                    }
                }
                if !list.isEmpty {
                    Text(t("ios.mcp.swipeHint")).font(.gx(12)).foregroundStyle(GX.text3).gxRow()
                }
                if let error { Text(error).font(.gx(13)).foregroundStyle(GX.err).gxRow() }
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

    func test(_ m: McpServer) async {
        testing.insert(m.id)
        defer { testing.remove(m.id) }
        do {
            tested[m.id] = try await app.api.post("/api/agents/\(agent.id)/mcp/\(m.id)/test", JSONValue.object([:]))
        } catch {
            tested[m.id] = McpProbe(ok: false, auth: "unknown", error: error.localizedDescription)
        }
    }

    func reconnect(_ m: McpServer) async throws {
        error = nil
        do {
            try await McpSignIn.connect(app, agent: agent, body: ["server_id": .string(m.id)], browser: browser)
        } catch where AccountPasskeys.cancelled(error) {}
    }
}

/// A way to sign in to an HTTP server: OAuth, or what is sent in its headers (web: AgentMcp.tsx).
private enum McpMethod: String, Hashable {
    case oauth, basic, bearer, headers
}

private extension McpProbe {
    /// How a server that refused wants to be signed in to; nil when it failed for another reason.
    var method: McpMethod? {
        if ok { return nil }
        if auth == "oauth", oauth != nil { return .oauth }
        if auth == "bearer" { return .bearer }
        if auth == "basic" { return .basic }
        return status == 401 || status == 403 ? .bearer : nil
    }
}

private struct AddMcpView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.webAuthenticationSession) private var browser
    @State private var name = ""
    @State private var transport = "stdio"
    @State private var command = ""
    @State private var args = ""
    @State private var url = ""
    /// The environment of a stdio server.
    @State private var env = ""
    /// The last check.
    @State private var probe: McpProbe?
    /// The check in which the server said how it wants to be signed in to.
    @State private var asked: McpProbe?
    /// The way to sign in, once the server asked for one or the person chose to enter a token.
    @State private var method: McpMethod?
    @State private var token = ""
    @State private var user = ""
    @State private var password = ""
    @State private var headers = ""
    @State private var scope = ""
    @State private var clientId = ""
    @State private var clientSecret = ""
    /// Asks to sign in once Connect found that the server uses OAuth.
    @State private var askSignIn = false
    @State private var signInError: String?

    private var http: Bool { transport == "http" }
    private var oauth: McpProbe.OAuth? { asked?.oauth }
    private var manual: Bool { oauth?.registration == "manual" }
    private var failed: Bool { probe.map { !$0.ok && $0.method == nil } ?? false }
    private var methods: [McpMethod] {
        var all: [McpMethod] = [.bearer, .headers]
        if asked?.auth == "basic" { all.insert(.basic, at: 0) }
        if oauth != nil { all.insert(.oauth, at: 0) }
        return all
    }
    private var ready: Bool {
        guard !blank(name), !blank(http ? url : command) else { return false }
        switch method {
        case .oauth: return !manual || !blank(clientId)
        case .basic: return !blank(user)
        case .bearer: return !blank(token)
        case .headers: return !pairs(headers, ":").isEmpty
        case nil: return true
        }
    }

    private func blank(_ s: String) -> Bool { s.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    private func host(_ u: String) -> String { URL(string: u)?.host ?? u }

    var body: some View {
        SheetStack {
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
                        TextField(t("col.url"), text: $url, prompt: Text("https://mcp.example.com/mcp")).font(.mono(14)).plainInput().keyboard(.url)
                    }
                } footer: {
                    if probe == nil, method == nil { Text(t(http ? "mcp.connectHint" : "mcp.connectHintStdio")) }
                }
                if let p = method == .oauth ? asked : probe, !p.ok {
                    Section(t("ios.mcp.result")) { McpResultView(p: p) }
                }
                if http { signInSections }
                if failed {
                    Section {
                        ActionButton(action: add) { Text(t("mcp.addAnyway")).frame(maxWidth: .infinity) }
                            .disabled(!ready)
                    } footer: { Text(t("mcp.addAnywayHint")) }
                }
                if !http {
                    Section {
                        TextField("KEY=value", text: $env, axis: .vertical).font(.mono(13)).lineLimit(2...8).plainInput()
                    } header: { Text(t("mcp.env")) } footer: { Text(t("mcp.encrypted")) }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("mcp.add"))
            .inlineTitle()
            .onChange(of: transport) { forget() }
            .onChange(of: url) { forget() }
            .onChange(of: command) { forget() }
            .alert(t("mcp.signIn.title", ["name": name]), isPresented: $askSignIn, presenting: oauth) { _ in
                Button(t("common.cancel"), role: .cancel) { forget() }
                Button(t("mcp.ownToken")) { method = .bearer }
                Button(t("mcp.signIn.button")) {
                    Task {
                        do { try await signIn() } catch { signInError = error.localizedDescription }
                    }
                }
            } message: { o in
                Text(t("mcp.signIn.sub") + "\n\n" + t("ios.mcp.signIn.open", ["issuer": host(o.server.issuer), "name": name]))
            }
            .errorAlert($signInError)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: connect) { Text(t("mcp.connect")).bold() }.disabled(!ready)
                }
            }
        }
    }

    /// The sign-in the server asked for, and the ways to pick from.
    @ViewBuilder
    private var signInSections: some View {
        if let method {
            Section {
                Picker(t("mcp.method"), selection: $method) {
                    ForEach(methods, id: \.self) { m in Text(t("mcp.method.\(m.rawValue)")).tag(Optional(m)) }
                }
                .pickerStyle(.segmented)
                switch method {
                case .oauth:
                    if manual {
                        Button { Clipboard.copy(asked?.redirect_uri) } label: {
                            HStack {
                                Text(asked?.redirect_uri ?? "").font(.mono(12.5)).foregroundStyle(GX.text1)
                                Spacer()
                                Image(systemName: "doc.on.doc").foregroundStyle(GX.text2)
                            }
                        }
                        TextField(t("mcp.clientId"), text: $clientId).font(.mono(14)).plainInput()
                        SecureField(t("mcp.clientSecret"), text: $clientSecret).font(.mono(14))
                    }
                case .basic:
                    TextField(t("smtp.username"), text: $user).font(.mono(14)).plainInput()
                    SecureField(t("smtp.password"), text: $password).font(.mono(14))
                case .bearer:
                    SecureField(t("mcp.token"), text: $token).font(.mono(14))
                case .headers:
                    TextField("X-API-Key: …", text: $headers, axis: .vertical).font(.mono(13)).lineLimit(2...8).plainInput()
                }
            } header: { Text(method == .headers ? t("mcp.headers") : t("mcp.method")) } footer: {
                switch method {
                case .oauth: if manual { Text(t("mcp.clientSecretHint")) }
                case .bearer: Text(t("mcp.tokenHint"))
                case .basic, .headers: Text(t("mcp.encrypted"))
                }
            }
            if method == .oauth {
                Section {
                    ActionButton(action: signIn) {
                        Label(t("mcp.signIn.button"), systemImage: "arrow.up.forward.square").bold().frame(maxWidth: .infinity)
                    }
                    .disabled(!ready)
                }
            }
        } else {
            Section { Button(t("mcp.ownToken")) { method = .bearer } }
        }
    }

    /// Another server, so what the last one asked for no longer holds.
    private func forget() {
        probe = nil
        asked = nil
        method = nil
    }

    /// `KEY=value` (an environment) or `Name: value` (HTTP headers) lines as an object.
    private func pairs(_ text: String, _ sep: Character) -> [String: JSONValue] {
        var pairs: [String: JSONValue] = [:]
        for line in text.split(separator: "\n") {
            let l = line.trimmingCharacters(in: .whitespaces)
            guard !l.isEmpty, let i = l.firstIndex(of: sep) else { continue }
            pairs[l[..<i].trimmingCharacters(in: .whitespaces)] = .string(l[l.index(after: i)...].trimmingCharacters(in: .whitespaces))
        }
        return pairs
    }

    /// The headers that sign in to an HTTP server.
    private func signInHeaders() -> [String: JSONValue] {
        switch method {
        case .bearer:
            var v = token.trimmingCharacters(in: .whitespacesAndNewlines)
            if v.lowercased().hasPrefix("bearer ") { v = v.dropFirst(7).trimmingCharacters(in: .whitespaces) }
            return ["Authorization": .string("Bearer \(v)")]
        case .basic:
            return ["Authorization": .string("Basic " + Data("\(user):\(password)".utf8).base64EncodedString())]
        case .headers: return pairs(headers, ":")
        case .oauth, nil: return [:]
        }
    }

    private func payload() -> JSONValue {
        [
            "name": .string(name), "transport": .string(transport),
            "command": command.isEmpty ? .null : .string(command),
            "args": .array(args.split(whereSeparator: \.isWhitespace).map { .string(String($0)) }),
            "url": url.isEmpty ? .null : .string(url.trimmingCharacters(in: .whitespaces)),
            "env": .object(http ? signInHeaders() : pairs(env, "=")),
        ]
    }

    /// Checks the server, then adds it, or asks for the sign-in or token it needs.
    func connect() async throws {
        if method == .oauth { return try await signIn() }
        let p: McpProbe = try await app.api.post("/api/agents/\(agent.id)/mcp/test", payload())
        probe = p
        if p.ok { return try await add() }
        if asked == nil, p.method != nil {
            asked = p
            scope = p.oauth?.scopes.joined(separator: " ") ?? ""
        }
        // A token that was refused stays, to be corrected.
        guard method == nil else { return }
        method = p.method
        if method == .oauth, !manual { askSignIn = true }
    }

    func add() async throws {
        let _: JSONValue = try await app.api.post("/api/agents/\(agent.id)/mcp", payload())
        dismiss()
    }

    func signIn() async throws {
        var b: [String: JSONValue] = ["name": .string(name), "url": .string(url.trimmingCharacters(in: .whitespaces)), "scope": .string(scope)]
        if manual {
            b["client_id"] = .string(clientId)
            b["client_secret"] = clientSecret.isEmpty ? .null : .string(clientSecret)
        }
        do {
            try await McpSignIn.connect(app, agent: agent, body: b, browser: browser)
            dismiss()
        } catch where AccountPasskeys.cancelled(error) {}
    }
}

/// What a connection test found (web: AgentMcp.tsx `Result`).
private struct McpResultView: View {
    let p: McpProbe

    var body: some View {
        let (icon, color, title, sub, lines) = describe()
        VStack(alignment: .leading, spacing: 6) {
            Label { Text(title).font(.gx(15, .semibold)).foregroundStyle(GX.text1) } icon: { Image(systemName: icon).foregroundStyle(color) }
            if !sub.isEmpty { Text(sub).font(.gx(13)).foregroundStyle(GX.text2) }
            ForEach(lines, id: \.0) { k, v in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(k).font(.gx(13)).foregroundStyle(GX.text3).frame(width: 84, alignment: .leading)
                    Text(v).font(.mono(13)).foregroundStyle(GX.text1)
                }
            }
        }
        .padding(.vertical, 4)
    }

    private func host(_ u: String) -> String {
        guard let c = URLComponents(string: u), let h = c.host else { return u }
        return c.port.map { "\(h):\($0)" } ?? h
    }

    private func describe() -> (String, Color, String, String, [(String, String)]) {
        if p.ok {
            var lines: [(String, String)] = []
            if let n = p.server_name { lines.append((t("mcp.test.server"), [n, p.server_version ?? ""].joined(separator: " ").trimmingCharacters(in: .whitespaces))) }
            if let n = p.tools { lines.append((t("mcp.test.tools"), "\(n)")) }
            if let c = p.computer { lines.append((t("mcp.test.computer"), c)) }
            return ("checkmark.circle", GX.ok, p.auth == "none" ? t("mcp.test.okOpen") : t("mcp.test.ok"), "", lines)
        }
        if p.headers_refused == true {
            return ("key.horizontal", GX.warn, t("mcp.test.refused"), t("mcp.test.refusedSub", ["why": p.error ?? ""]), [])
        }
        if p.auth == "oauth", let o = p.oauth {
            var lines = [(t("mcp.test.server"), host(o.server.issuer)), (t("mcp.test.client"), t("mcp.test.reg.\(o.registration)"))]
            if o.registration != "manual" { lines.append((t("mcp.test.resource"), host(o.resource))) }
            let sub = o.registration == "manual" ? t("mcp.test.oauthManual", ["issuer": host(o.server.issuer)]) : t("mcp.test.oauthSub", ["status": "\(p.status ?? 401)"])
            return ("key", GX.warn, t("mcp.test.oauth"), sub, lines)
        }
        if p.method != nil {
            let sub = t(p.auth == "bearer" ? "mcp.test.tokenSub" : p.auth == "basic" ? "mcp.test.basicSub" : "mcp.test.unknownSub")
            let asks = p.auth == "bearer" ? "Bearer token" : p.auth == "basic" ? "Basic" : t("mcp.test.notSaid")
            return ("key.horizontal", GX.warn, t("mcp.test.token"), sub,
                    [(t("mcp.test.answer"), "HTTP \(p.status ?? 401)"), (t("mcp.test.asksFor"), asks), ("OAuth", t("mcp.test.notOffered"))])
        }
        return ("xmark.circle", GX.err, t("mcp.test.failed"), p.error ?? "", p.computer.map { [(t("mcp.test.computer"), $0)] } ?? [])
    }
}

extension View {
    /// No capitals or autocorrect: names, commands and URLs.
    func plainInput() -> some View {
        noCapitalization().autocorrectionDisabled()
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
        Remote(id: tick, load: { try await app.api.get("/api/orgs/\(app.screenOrg.id)/automation") as Automation }) { auto, reload in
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
        SheetStack {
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
            .inlineTitle()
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
        Remote(id: tick, load: { try await app.api.get("/api/orgs/\(app.screenOrg.id)/automation") as Automation }) { auto, reload in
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
        SheetStack {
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
            .inlineTitle()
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
