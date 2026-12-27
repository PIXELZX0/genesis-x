import GXKit
import SwiftUI

/// The home page: what waits for you, what is being worked on, what is done, and a place
/// to hand out the next task (design: 03-iphone-overview).
struct OverviewView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.isWide) private var wide
    @State private var sheet: Sheet?
    @State private var agents: [Agent] = []
    @State private var opened: String?

    enum Sheet: String, Identifiable {
        case agent, computer
        var id: String { rawValue }
    }

    /// What the page shows, loaded together so nothing jumps.
    struct Brief {
        let overview: Overview
        let waiting: [Approval]
    }

    var body: some View {
        let org = app.screenOrg
        Remote(id: org.id, every: .seconds(5), load: { try await load(org.id) }) { b, reload in
            let unread = app.rooms.filter { $0.unread > 0 }
            let working = b.overview.runs.filter { $0.status == "running" || $0.status == "queued" }
            // What waits is above, with what it asks.
            let asked = Set(b.waiting.map(\.session.id))
            let recent = b.overview.runs.filter { r in !asked.contains(r.session_id) && !working.contains(r) }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(Self.greeting(app.me?.name ?? "")).font(.gx(28, .semibold, relativeTo: .largeTitle)).foregroundStyle(GX.text1)
                            .accessibilityAddTraits(.isHeader)
                        Text(Self.summary(waiting: b.waiting.count, working: working.count, unread: unread.count)).font(.gx(14.5)).foregroundStyle(GX.text2)
                    }
                    .padding(.horizontal, 4)
                    .padding(.top, 4)
                    if wide {
                        HStack(alignment: .top, spacing: 28) {
                            VStack(alignment: .leading, spacing: 0) {
                                needs(b.waiting, unread, reload)
                                runs(working, recent, none: b.overview.runs.isEmpty)
                            }
                            .frame(maxWidth: .infinity)
                            workspace(b.overview).frame(width: 300)
                        }
                    } else {
                        needs(b.waiting, unread, reload)
                        runs(working, recent, none: b.overview.runs.isEmpty)
                        workspace(b.overview)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 24)
                .frame(maxWidth: wide ? 1080 : 720)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.interactively)
            .refreshable {
                await reload()
                await app.reloadRooms()
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            let ready = agents.filter { !$0.vms.isEmpty }
            if !ready.isEmpty { TaskBox(agents: ready) { opened = $0 } }
        }
        .gxBackground()
        .task(id: org.id) {
            agents = (try? await app.api.get("/api/orgs/\(org.id)/agents") as [Agent]) ?? []
            await app.reloadCharacters()
        }
        .navigationDestination(item: $opened) { ConversationView(id: $0) }
        .navigationTitle(t("nav.overview"))
        .inlineTitle()
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button(t("common.newAgent"), systemImage: "cpu") { sheet = .agent }
                    Button(t("common.newVm"), systemImage: "server.rack") { sheet = .computer }
                } label: {
                    Image(systemName: "plus")
                }
                .accessibilityLabel(t("ios.create"))
            }
        }
        .sheet(item: $sheet) { s in
            switch s {
            case .agent: NewAgentView()
            case .computer: NewComputerView()
            }
        }
    }

    func load(_ org: ID) async throws -> Brief {
        let api = app.api
        async let overview: Overview = api.get("/api/orgs/\(org)/overview")
        async let approvals: [Approval] = api.get("/api/orgs/\(org)/approvals")
        let waiting = ((try? await approvals) ?? []).filter { $0.status == "pending" && $0.can_decide }
        let b = Brief(overview: try await overview, waiting: waiting)
        app.pendingApprovals = waiting.count
        return b
    }

    static func greeting(_ name: String) -> String {
        let h = Calendar.current.component(.hour, from: Date())
        return t(h < 5 ? "home.night" : h < 12 ? "home.morning" : h < 18 ? "home.afternoon" : "home.evening", ["name": name])
    }

    static func summary(waiting: Int, working: Int, unread: Int) -> String {
        let parts = [
            waiting > 0 ? t("home.nWaiting", ["n": waiting]) : "",
            working > 0 ? t("home.nWorking", ["n": working]) : "",
            unread > 0 ? t("home.nUnread", ["n": unread]) : "",
        ].filter { !$0.isEmpty }
        return parts.isEmpty ? t("home.allQuiet") : parts.joined(separator: " · ")
    }

    @ViewBuilder func needs(_ waiting: [Approval], _ unread: [Room], _ reload: @escaping () async -> Void) -> some View {
        if !waiting.isEmpty || !unread.isEmpty {
            HStack {
                SectionTitle(t("home.needsYou"))
                Spacer()
                if waiting.count > 2 {
                    NavigationLink(value: Route.section(.approvals)) {
                        Text(t("home.seeAll", ["n": waiting.count])).font(.gx(14, .medium)).foregroundStyle(GX.text2)
                            .frame(minHeight: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 4)
            .padding(.top, 12)
            VStack(spacing: 12) {
                ForEach(waiting.prefix(2)) { a in
                    ApprovalCard(a: a) { yes in
                        try await Approvals.decide(app.api, a, approve: yes)
                        await reload()
                        await app.refreshApprovalCount()
                    }
                }
                if !unread.isEmpty {
                    RowGroup(items: unread) { r in
                        NavigationLink(value: Route.room(r.id)) {
                            RoomRow(room: r, me: app.me?.id ?? "").padding(.horizontal, 14).padding(.vertical, 8).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    @ViewBuilder func runs(_ working: [Overview.Run], _ recent: [Overview.Run], none: Bool) -> some View {
        if !working.isEmpty {
            SectionTitle(t("home.working")).padding(.horizontal, 4).padding(.top, 20)
            RowGroup(items: working) { RunRow(run: $0) }
        }
        SectionTitle(t("home.recent")).padding(.horizontal, 4).padding(.top, 20)
        if none {
            EmptyState(title: t("overview.noRuns"), message: t("overview.noRunsBody"), systemImage: "bubble.left")
        } else if recent.isEmpty {
            Text(t("home.nothingElse")).font(.gx(14)).foregroundStyle(GX.text2).padding(.horizontal, 4)
        } else {
            RowGroup(items: recent) { RunRow(run: $0) }
        }
    }

    func workspace(_ d: Overview) -> some View {
        let items: [(String, String)] = [
            ("\(d.agents)", t("overview.agents")),
            ("\(d.vms_running)/\(d.vms_total)", t("overview.vmsRunning")),
            ("\(d.runs_today)", t("overview.runsToday")),
            (Fmt.compact(d.tokens_today), t("overview.tokensToday")),
        ]
        return VStack(alignment: .leading, spacing: 8) {
            SectionTitle(t("home.workspace")).padding(.horizontal, 4)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 2), spacing: 8) {
                ForEach(items.indices, id: \.self) { i in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(items[i].0).font(.mono(20, .medium)).foregroundStyle(GX.text1).lineLimit(1).minimumScaleFactor(0.6)
                        Text(items[i].1).font(.gx(13)).foregroundStyle(GX.text2)
                    }
                    .padding(.horizontal, 14).padding(.vertical, 12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 16).fill(GX.surface))
                    .accessibilityElement(children: .combine)
                }
            }
            if !d.usage.isEmpty { usage(d) }
        }
        .padding(.top, wide ? 12 : 24)
    }

    func usage(_ d: Overview) -> some View {
        let max = Swift.max(1, d.usage.map(\.tokens).max() ?? 1)
        return VStack(alignment: .leading, spacing: 10) {
            Text(t("overview.tokens7d")).font(.gx(13)).foregroundStyle(GX.text2)
            HStack(alignment: .bottom, spacing: 8) {
                ForEach(d.usage, id: \.date) { u in
                    VStack(spacing: 6) {
                        RoundedRectangle(cornerRadius: 5).fill(u.date == d.usage.last?.date ? GX.text2 : GX.field)
                            .frame(height: Swift.max(3, CGFloat(u.tokens) / CGFloat(max) * 72))
                        Text(weekday(u.date)).font(.gx(12)).foregroundStyle(GX.text3)
                    }
                    .frame(maxWidth: .infinity)
                }
            }
            .frame(height: 96, alignment: .bottom)
        }
        .padding(14)
        .background(RoundedRectangle(cornerRadius: 16).fill(GX.surface))
        // The bars are one picture: VoiceOver gets the numbers instead of seven stops.
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(t("overview.tokens7d"))
        .accessibilityValue(d.usage.map { t("overview.tokensTitle", ["date": $0.date, "n": Fmt.number($0.tokens)]) }.joined(separator: ", "))
    }

    func weekday(_ date: String) -> String {
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd"
        guard let d = f.date(from: date) else { return "" }
        f.locale = L.locale
        f.dateFormat = "EEEEE"
        return f.string(from: d)
    }
}

/// A run: who does it, what, and where it stands in words.
private struct RunRow: View {
    let run: Overview.Run
    @Environment(AppModel.self) private var app

    /// Who does it, and what started it when that was not a person in a chat.
    var by: String { run.kind == "chat" ? run.agent : "\(run.agent) · \(L.tr("trigger", run.kind))" }

    var body: some View {
        NavigationLink(value: Route.session(run.session_id)) {
            HStack(spacing: 12) {
                AgentAvatar(id: app.agentIDs[run.agent] ?? "", name: run.agent, size: 38, working: run.status == "running")
                VStack(alignment: .leading, spacing: 3) {
                    Text(run.title.isEmpty ? t("common.untitled") : run.title).font(.gx(15.5)).foregroundStyle(GX.text1).lineLimit(1)
                    HStack(spacing: 0) {
                        RunState(run.status)
                        Text(" · \(by)").font(.gx(13)).foregroundStyle(GX.text2).lineLimit(1)
                    }
                }
                Spacer(minLength: 4)
                Text(Fmt.ago(run.updated_at)).font(.gx(12.5)).foregroundStyle(GX.text3)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            .contentShape(Rectangle())
            .accessibilityElement(children: .combine)
        }
        .buttonStyle(.plain)
    }
}

/// Gives an agent something to do without opening its chat first; stays at the bottom,
/// under the thumb.
private struct TaskBox: View {
    let agents: [Agent]
    let started: (String) -> Void
    @Environment(AppModel.self) private var app
    @AppStorage("home.agent") private var picked = ""
    @State private var text = ""
    @State private var sending = false
    @State private var error: String?
    @State private var dictation = Dictation()
    @FocusState private var focused: Bool

    var body: some View {
        let agent = agents.first { $0.id == picked } ?? agents[0]
        VStack(alignment: .leading, spacing: 6) {
            DictationStatus(dictation: dictation)
            if let error = error ?? dictation.error { ErrorText(error).padding(.horizontal, 8) }
            MessageBox(focused: focused) {
                TextField(t("home.taskPlaceholder"), text: $text, axis: .vertical)
                    .messageText()
                    .focused($focused)
                    .accessibilityLabel(t("home.taskFor", ["name": agent.name]))
                    .accessibilityIdentifier("home-task")
                    #if os(macOS)
                    .onSubmit { send(agent) }
                    #endif
                HStack(spacing: 0) {
                    Menu {
                        Picker(t("home.agent"), selection: Binding(get: { agent.id }, set: { picked = $0 })) {
                            ForEach(agents) { Text($0.name).tag($0.id) }
                        }
                    } label: {
                        HStack(spacing: 8) {
                            AgentAvatar(id: agent.id, name: agent.name, size: 28)
                            Text(agent.name).font(.gx(14.5, .medium)).foregroundStyle(GX.text2).lineLimit(1)
                            Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold)).foregroundStyle(GX.text2)
                        }
                        .padding(.horizontal, 10)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(t("home.agent"))
                    .accessibilityValue(agent.name)
                    Spacer(minLength: 8)
                    MicButton(dictation: dictation) { text = LiveDictation.join(text, $0) }
                    Button { send(agent) } label: { RoundAction(busy: sending, enabled: canSend) }
                        .buttonStyle(.plain)
                        .disabled(!canSend)
                        .accessibilityLabel(t("ios.chat.send"))
                }
                .padding(4)
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 8)
        .padding(.bottom, 8)
        .frame(maxWidth: 720)
        .frame(maxWidth: .infinity)
        .background(GX.bg)
    }

    var canSend: Bool { !sending && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    /// Sends it in your conversation with the agent, and opens that.
    func send(_ agent: Agent) {
        guard canSend else { return }
        sending = true
        error = nil
        Task {
            defer { sending = false }
            struct Body: Encodable { let text: String; let images: [ImageData]; let attachments: [String]; let interrupt: Bool }
            struct Sent: Decodable { let session: String? }
            do {
                let chat = try await app.openChat(agent: agent.id)
                let sent: Sent = try await app.api.post("/api/sessions/\(chat)/messages",
                                                        Body(text: text.trimmingCharacters(in: .whitespacesAndNewlines), images: [], attachments: [], interrupt: false))
                text = ""
                focused = false
                started(sent.session ?? chat)
            } catch {
                app.check(error)
                self.error = error.localizedDescription
            }
        }
    }
}
