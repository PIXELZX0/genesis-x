import GXKit
import PhotosUI
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

/// A conversation with an agent (design: 05-iphone-conversation, 11-ipad-chat). A
/// person's chats with an agent read as one conversation: the earlier sessions above,
/// the latest one at the bottom to write in (design: iOS 44-49).
struct ConversationView: View {
    let id: String
    @Environment(AppModel.self) private var app
    @State private var model: ConversationModel
    @State private var showInfo = false
    @State private var opened: String?
    @State private var openedRoom: ID?
    @State private var error: String?
    /// The person's sessions with the agent, oldest first, when this is their chat.
    @State private var thread: [ThreadSession] = []
    @State private var threadMore = false
    @State private var loadingEarlier = false
    /// The session that was opened when it is an earlier one: the conversation scrolls to it.
    @State private var anchor: String?
    @State private var reply: ReplyTarget?
    @State private var forwarding: ForwardItem?
    /// What is written in the message box; a suggestion fills it.
    @State private var draft = ""
    /// Reading further up than the end.
    @State private var away = false

    init(id: String) {
        self.id = id
        _model = State(initialValue: ConversationModel(id: id))
    }

    var body: some View {
        Group {
            if let d = model.detail {
                content(d)
            } else if let e = model.loadError {
                ErrorText(e).padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ProgressView().tint(GX.text2).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(GX.bg.ignoresSafeArea())
        .task(id: model.id) { await run() }
        // Replies have a Listen button when the organization has a voice.
        .task(id: app.orgId) { await app.loadSpeech() }
        .onDisappear { Speaker.shared.stop() }
        .inlineTitle()
        .toolbar {
            ToolbarItem(placement: .principal) {
                HStack(spacing: 9) {
                    if let a = model.detail?.agent { AgentAvatar(id: a.id, name: a.name, size: 30, working: model.state.busy) }
                    VStack(alignment: .leading, spacing: 1) {
                        Text(model.detail?.agent.name ?? "").font(.gx(16, .semibold)).foregroundStyle(GX.text1).lineLimit(1)
                        HStack(spacing: 0) {
                            if model.detail != nil { RunState(model.state.status, size: 12.5) }
                            if let title = model.detail?.title, !title.isEmpty { Text(" · " + title).font(.gx(12.5)).foregroundStyle(GX.text2).lineLimit(1) }
                        }
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits([.isHeader, .updatesFrequently])
            }
            ToolbarItemGroup(placement: .primaryAction) {
                // Chats you can write in stop from the message box; these have none.
                if model.state.busy, model.detail?.parent != nil || model.detail?.channel != nil {
                    ActionButton(action: { try await model.cancel() }) {
                        Label(t("vm.stop"), systemImage: "stop.circle")
                    }
                    .accessibilityIdentifier("stop")
                }
                Button { showInfo = true } label: { Image(systemName: "info.circle") }
                    .accessibilityLabel(t("chat.runContext"))
            }
        }
        .sheet(isPresented: $showInfo) {
            SheetStack { RunContextView(model: model).withRoutes() }
                .presentationDetents([.medium, .large])
        }
        .sheet(item: $forwarding) { item in
            ForwardSheet(item: item) { to in
                switch to {
                case .session(let s): if s != model.id { opened = s } else { Task { await model.reload() } }
                case .room(let r): openedRoom = r
                }
            }
        }
        .navigationDestination(item: $opened) { ConversationView(id: $0) }
        .navigationDestination(item: $openedRoom) { RoomView(id: $0) }
        .sheet(item: $model.openArtifact) { ref in
            SheetStack { ArtifactSheet(ref: ref) }
        }
        .errorAlert($error)
        // The state is only words at the top: say it when it changes while someone listens.
        .onChange(of: model.state.status) { old, new in
            if model.detail != nil, old != new { AccessibilityNotification.Announcement(runState(new)).post() }
        }
    }

    /// Loads the session; a person's chat joins the conversation, which opens at its
    /// latest session (scrolled to this one when it is earlier). Then follows it.
    func run() async {
        await model.prepare(app)
        guard let d = model.detail, d.threaded else {
            await model.follow()
            return
        }
        if thread.last?.id != model.id { await loadThread(until: model.id) }
        if let last = thread.last, last.id != model.id, thread.contains(where: { $0.id == model.id }) {
            anchor = model.id
            model = ConversationModel(id: last.id)
            return
        }
        await model.follow()
    }

    /// The conversation's latest sessions, with earlier pages until `target` is in them.
    func loadThread(until target: String? = nil) async {
        guard let agent = model.detail?.agent.id else { return }
        do {
            var page: ThreadPage = try await app.api.get("/api/agents/\(agent)/thread", query: ["limit": "10"])
            var all = page.sessions
            var pages = 0
            while let target, page.has_more, !all.contains(where: { $0.id == target }), let first = all.first, pages < 20 {
                page = try await app.api.get("/api/agents/\(agent)/thread", query: ["limit": "10", "before": first.id])
                all = page.sessions + all
                pages += 1
            }
            thread = all
            threadMore = page.has_more
        } catch is CancellationError {
        } catch {
            // A server without the conversation shows the session alone.
            thread = []
            threadMore = false
        }
    }

    func loadEarlier() async {
        guard let agent = model.detail?.agent.id, let first = thread.first, !loadingEarlier else { return }
        loadingEarlier = true
        defer { loadingEarlier = false }
        if let page: ThreadPage = try? await app.api.get("/api/agents/\(agent)/thread", query: ["limit": "10", "before": first.id]) {
            thread = page.sessions + thread
            threadMore = page.has_more
        }
    }

    /// `/new` started the next session: the conversation goes on in it.
    func newSession(_ next: String) {
        if model.detail?.threaded == true { model = ConversationModel(id: next) } else { opened = next }
    }

    @ViewBuilder func content(_ d: SessionDetail) -> some View {
        let s = model.state
        let earlier = d.threaded ? thread.filter { $0.id != model.id } : []
        let canReply = d.parent == nil && d.channel == nil
        VStack(spacing: 0) {
            if let p = s.plan, !p.steps.isEmpty {
                PlanBar(plan: p, children: model.children)
            }
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 14) {
                        if d.threaded && threadMore {
                            Button { Task { await loadEarlier() } } label: {
                                if loadingEarlier { ProgressView().controlSize(.small).tint(GX.text3) } else { Text(t("rooms.older")) }
                            }
                            .font(.gx(14)).foregroundStyle(GX.text2)
                            .frame(maxWidth: .infinity, minHeight: 44)
                        }
                        ForEach(Array(earlier.enumerated()), id: \.element.id) { i, e in
                            EarlierSessionView(id: e.id, first: i == 0 && !threadMore, agentName: d.agent.name,
                                               onFork: { opened = $0 }, onReply: { reply = $0 }, onForward: { forwarding = $0 }, onError: { error = $0 })
                                .id("session-\(e.id)")
                        }
                        if let p = d.parent {
                            NavigationLink(value: Route.session(p.id)) {
                                Banner(icon: "arrow.triangle.branch", text: t("chat.subagentOf", ["agent": p.agent, "title": p.title.isEmpty ? t("chat.new") : p.title]),
                                       trailing: p.limits.map { "\($0.tools.joined(separator: " · ")) · \($0.max_turns < 0 ? t("chat.unlimitedTurns") : t("chat.maxTurns", ["n": $0.max_turns]))" })
                            }
                            .buttonStyle(.plain)
                        }
                        SessionStart(first: earlier.isEmpty && !threadMore, forked: d.forked_from, at: d.created_at)
                            .id("session-\(model.id)")
                        if s.messages.isEmpty && earlier.isEmpty {
                            VStack(spacing: 10) {
                                AgentAvatar(id: d.agent.id, name: d.agent.name, size: 72)
                                Text(t("chat.sendToStart", ["name": d.agent.name])).font(.gx(15)).foregroundStyle(GX.text2).multilineTextAlignment(.center)
                                // A suggestion fills the box below; the person sends it, or changes it first.
                                if canReply {
                                    ForEach(1...3, id: \.self) { i in
                                        let said = L.tr("chat.starter", String(i))
                                        Button(said) { draft = said }.buttonStyle(SecondaryButtonStyle())
                                    }
                                }
                            }
                            .frame(maxWidth: .infinity).padding(.vertical, 32)
                        }
                        TranscriptRows(model: model, actions: d.parent == nil, canReply: canReply, after: d.threaded ? d.forked_from?.copied_through : nil,
                                       agentName: d.agent.name, onFork: { opened = $0 }, onReply: { reply = $0 }, onForward: { forwarding = $0 }, onError: { error = $0 })
                        ForEach(s.inbox) { QueuedView(item: $0, model: model) }
                        if s.status == "waiting" { Text(t("chat.waiting")).font(.gx(14, .medium)).foregroundStyle(GX.warn) }
                        if let f = s.fallback, s.busy { Text(t("chat.fallback", ["model": f])).font(.mono(12)).foregroundStyle(GX.warn) }
                        // An open group says it is working in its own header.
                        if s.busy && s.streaming.isEmpty && !s.transcript(actions: false).contains(where: { if case .steps(_, _, true) = $0 { return true } else { return false } }) {
                            HStack(spacing: 8) {
                                ProgressView().controlSize(.mini).tint(GX.text3)
                                Text(s.compacting ? t("chat.compacting") : s.status == "queued" ? t("chat.queued") : t("chat.working"))
                                    .font(.gx(14)).foregroundStyle(GX.text2)
                            }
                        }
                        if let e = s.error, !s.busy { ErrorText(e) }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 14)
                    .frame(maxWidth: 780)
                    .frame(maxWidth: .infinity)
                    .awayFromEnd($away)
                    .id("transcript")
                }
                .defaultScrollAnchor(.bottom)
                .scrollDismissesKeyboard(.interactively)
                .jumpToBottom(away) { withAnimation { proxy.scrollTo("transcript", anchor: .bottom) } }
                .task(id: anchor) {
                    // Opened at an earlier session: show it once the sessions above have loaded.
                    guard let a = anchor else { return }
                    try? await Task.sleep(for: .milliseconds(500))
                    proxy.scrollTo("session-\(a)", anchor: .top)
                    anchor = nil
                }
            }

            if d.parent != nil {
                Footnote(text: t("chat.subagentNoReply"))
            } else if let c = d.channel {
                Footnote(text: t("chat.channelNoReply", ["kind": c.service ?? (c.kind == "slack" ? "Slack" : "Telegram"), "name": c.name]))
            } else {
                Composer(model: model, agentName: d.agent.name, text: $draft, reply: $reply) { newSession($0) }
            }
        }
    }
}

/// Where a session of the conversation begins: nothing for the first, a fork's
/// origin, or the `/new` that started it.
private struct SessionStart: View {
    let first: Bool
    let forked: SessionDetail.ForkedFrom?
    let at: String

    var body: some View {
        if let f = forked {
            let banner = Banner(icon: "arrow.triangle.branch", text: "\(t("chat.forkedFrom")) \(f.title ?? t("chat.new")) · \(Fmt.clock(at))",
                                trailing: f.id == nil ? nil : t("chat.openOriginal"))
            if let fid = f.id {
                NavigationLink(value: Route.session(fid)) { banner }.buttonStyle(.plain)
            } else {
                banner
            }
        } else if !first {
            HStack {
                Spacer(minLength: 48)
                Text(ChatCommand.new.rawValue).font(.gx(15)).foregroundStyle(GX.onInk)
                    .padding(.horizontal, 14).padding(.vertical, 10)
                    .background(RoundedRectangle(cornerRadius: 14).fill(GX.ink))
            }
        }
    }
}

/// An earlier session of the conversation, as it ended (or as it goes, while it runs).
private struct EarlierSessionView: View {
    let id: String
    let first: Bool
    let agentName: String
    let onFork: (String) -> Void
    let onReply: (ReplyTarget) -> Void
    let onForward: (ForwardItem) -> Void
    let onError: (String) -> Void
    @Environment(AppModel.self) private var app
    @State private var model: ConversationModel

    init(id: String, first: Bool, agentName: String, onFork: @escaping (String) -> Void, onReply: @escaping (ReplyTarget) -> Void,
         onForward: @escaping (ForwardItem) -> Void, onError: @escaping (String) -> Void) {
        self.id = id
        self.first = first
        self.agentName = agentName
        self.onFork = onFork
        self.onReply = onReply
        self.onForward = onForward
        self.onError = onError
        _model = State(initialValue: ConversationModel(id: id))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let d = model.detail {
                SessionStart(first: first, forked: d.forked_from, at: d.created_at)
                TranscriptRows(model: model, actions: true, canReply: true, after: d.forked_from?.copied_through, agentName: agentName,
                               onFork: onFork, onReply: onReply, onForward: onForward, onError: onError)
                if model.state.busy { Text(t("chat.working")).font(.mono(12)).foregroundStyle(GX.text3) }
            } else {
                Color.clear.frame(height: 40)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .sheet(item: $model.openArtifact) { ref in
            SheetStack { ArtifactSheet(ref: ref) }
        }
        .task {
            await model.prepare(app)
            while !Task.isCancelled, model.state.busy {
                try? await Task.sleep(for: .seconds(3))
                await model.reload()
            }
        }
    }
}

/// A session's messages as the chat shows them. A long press on a message offers
/// Reply, Forward, Copy and Fork (design: iOS 45).
private struct TranscriptRows: View {
    let model: ConversationModel
    let actions: Bool
    let canReply: Bool
    var after: Int?
    let agentName: String
    let onFork: (String) -> Void
    let onReply: (ReplyTarget) -> Void
    let onForward: (ForwardItem) -> Void
    let onError: (String) -> Void
    @Environment(AppModel.self) private var app

    var body: some View {
        let s = model.state
        let results = s.results
        ForEach(s.transcript(actions: actions, after: after)) { item in
            switch item {
            case .compaction(let c):
                CompactionMark(c: c)
            case .user(let m):
                UserBubble(message: m)
                    .contextMenu { userMenu(m) }
            case .actions(let i, let m):
                TurnActions(id: "\(model.id)/\(m.id)", text: s.turnText(i),
                            reply: canReply ? { onReply(ReplyTarget(id: m.id, who: agentName, text: s.turnText(i))) } : nil,
                            forward: canReply ? { onForward(ForwardItem(source: .message(m.id), who: agentName, text: s.turnText(i))) } : nil) {
                    await fork(m.id)
                }
            case .text(let id, let text):
                MarkdownText(text: text)
                    .contextMenu { agentMenu(id, text: text) }
            case .delegate(let id, let input):
                DelegateCard(input: input, result: results[id], child: model.children[id])
            case .artifact(let id, let input):
                artifactCard(id: id, input: input, done: results[id] != nil || s.live[id]?.result != nil)
            case .sentFiles(let id, let input):
                SentFilesView(input: input, files: results[id].map { $0.content.compactMap(\.file) } ?? s.live[id]?.result?.files, vm: s.live[id]?.vm)
            case .steps(_, let steps, let active):
                StepsView(steps: steps, active: active, results: results, model: model)
            case .message(let id, let input):
                MessageCard(input: input, to: model.messaged[id])
            case .fromAgent(_, let from, let conversation, let text):
                AgentMessageView(from: from, conversation: conversation == model.id ? nil : conversation, text: text)
            case .sentFrom(_, let session, let kind, let title, let text):
                SentFromView(session: session, kind: kind, title: title, text: text)
            }
        }
    }

    func fork(_ message: Int) async {
        do { onFork(try await model.fork(at: message)) } catch { onError(error.localizedDescription) }
    }

    /// The message that ends the turn a piece of the agent's text is in (`m<id>.<block>`).
    func turnEnd(of item: String) -> Int? {
        let s = model.state
        guard item.hasPrefix("m"), let dot = item.firstIndex(of: "."), let mid = Int(item[item.index(after: item.startIndex)..<dot]),
              var i = s.messages.firstIndex(where: { $0.id == mid }) else { return nil }
        while i < s.messages.count {
            if s.turnEnd(i) { return i }
            i += 1
        }
        return nil
    }

    @ViewBuilder func agentMenu(_ item: String, text: String) -> some View {
        let s = model.state
        if let i = turnEnd(of: item), !(s.busy && i == s.messages.count - 1) {
            let m = s.messages[i]
            let turn = s.turnText(i)
            if canReply {
                Button(t("chat.reply"), systemImage: "arrowshape.turn.up.left") { onReply(ReplyTarget(id: m.id, who: agentName, text: turn)) }
                Button(t("chat.forward"), systemImage: "arrowshape.turn.up.right") { onForward(ForwardItem(source: .message(m.id), who: agentName, text: turn)) }
            }
            Button(t("common.copy"), systemImage: "doc.on.doc") { Clipboard.copy(turn) }
            if actions { Button(t("chat.fork"), systemImage: "arrow.triangle.branch") { Task { await fork(m.id) } } }
        } else {
            Button(t("common.copy"), systemImage: "doc.on.doc") { Clipboard.copy(text) }
        }
    }

    @ViewBuilder func userMenu(_ m: ChatMessage) -> some View {
        let text = m.ownTexts.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        let me = app.me?.name ?? t("rooms.you")
        if canReply {
            Button(t("chat.reply"), systemImage: "arrowshape.turn.up.left") { onReply(ReplyTarget(id: m.id, who: me, text: text)) }
            Button(t("chat.forward"), systemImage: "arrowshape.turn.up.right") { onForward(ForwardItem(source: .message(m.id), who: me, text: text)) }
        }
        if !text.isEmpty { Button(t("common.copy"), systemImage: "doc.on.doc") { Clipboard.copy(text) } }
    }

    /// An artifact call: the card that opens the version it made.
    func artifactCard(id: String, input: [String: JSONValue], done: Bool) -> some View {
        let a = model.artifacts[(input["id"]?.string ?? "").lowercased()]
        let version = a?.calls?[id]
        let kind = a?.kind ?? input["type"]?.string ?? "html"
        let meta = [a.map(\.kindLabel) ?? Artifact.label(kind, nil), version.map { "v\($0)" }].compactMap { $0 }.joined(separator: " · ")
        return ArtifactCardView(title: a?.title ?? input["title"]?.string ?? input["id"]?.string ?? "", kind: kind, meta: meta, running: !done,
                                open: a.map { a -> () -> Void in { model.openArtifact = ArtifactRef(id: a.id, version: version == a.version ? nil : version) } })
    }
}

private struct Banner: View {
    let icon: String
    let text: String
    var trailing: String?

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: icon).font(.system(size: 12)).foregroundStyle(GX.text3)
            Text(text).font(.gx(12.5)).foregroundStyle(GX.text2).lineLimit(2)
            Spacer(minLength: 4)
            if let trailing { Text(trailing).font(.mono(11)).foregroundStyle(GX.text3).lineLimit(1) }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(RoundedRectangle(cornerRadius: 8).fill(GX.surface))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(GX.border, lineWidth: 1))
    }
}

private struct Footnote: View {
    let text: String

    var body: some View {
        Text(text).font(.gx(12.5)).foregroundStyle(GX.text3).multilineTextAlignment(.center)
            .padding(16).frame(maxWidth: .infinity)
            .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
    }
}

/// Where the model's view of the conversation starts after a compaction.
private struct CompactionMark: View {
    let c: Compaction
    @State private var open = false

    var body: some View {
        let vars = ["before": Fmt.compact(c.tokens_before), "after": Fmt.compact(c.tokens_after)]
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                Rectangle().fill(GX.border).frame(height: 1)
                Image(systemName: "square.stack.3d.up").font(.system(size: 11)).foregroundStyle(GX.text3)
                Text(c.fallback ? t("chat.compactionFallback", vars) : t("chat.compaction", vars)).font(.mono(11)).foregroundStyle(GX.text3).lineLimit(1)
                Button(open ? t("chat.compactionHide") : t("chat.compactionShow")) { open.toggle() }.font(.gx(12)).foregroundStyle(GX.text2)
                Rectangle().fill(GX.border).frame(height: 1)
            }
            if open {
                Text(c.summary).font(.gx(13)).foregroundStyle(GX.text2).textSelection(.enabled)
                    .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 8).fill(GX.surface.opacity(0.4)))
                    .overlay(RoundedRectangle(cornerRadius: 8).stroke(GX.border, lineWidth: 1))
            }
        }
    }
}

private struct UserBubble: View {
    let message: ChatMessage

    var body: some View {
        // Reply quotes and forwarded messages show as quotes, not as their tags.
        let framing = message.framing
        let texts = message.ownTexts
        let images: [PlatformImage] = message.content.compactMap { if case .image(_, let d) = $0 { return decodeImage(d) } else { return nil } }
        let files = message.content.compactMap(\.file)
        if !texts.isEmpty || !images.isEmpty || !files.isEmpty || !framing.isEmpty {
            HStack {
                Spacer(minLength: 48)
                VStack(alignment: .leading, spacing: 8) {
                    FramingViews(framing: framing, onInk: true)
                    ForEach(images.indices, id: \.self) { Image(platformImage: images[$0]).resizable().scaledToFit().frame(maxHeight: 200).clipShape(RoundedRectangle(cornerRadius: 6)) }
                    ForEach(files) { FileChip(file: $0) }
                    let text = Self.taskOnly(texts.joined(separator: "\n"))
                    if !text.isEmpty { Text(text).font(.gx(15)).foregroundStyle(GX.onInk).textSelection(.enabled) }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(RoundedRectangle(cornerRadius: 14).fill(GX.ink))
            }
        }
    }

    /// A subagent's instructions: show the task, not the framing around it.
    static func taskOnly(_ s: String) -> String {
        guard let start = s.range(of: "<task>\n"), let end = s.range(of: "\n</task>", options: .backwards), start.upperBound <= end.lowerBound,
              s[end.upperBound...].trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return s }
        return String(s[start.upperBound..<end.lowerBound])
    }
}

/// A run of thinking and tool calls behind one line that says what happened, like Claude
/// shows its work (design: 69-chat-grouped-steps).
private struct StepsView: View {
    let steps: [Step]
    let active: Bool
    let results: [String: (content: [ToolResultPart], isError: Bool)]
    let model: ConversationModel
    @State private var open: Bool?

    static let reads: Set<String> = ["read_file", "glob", "grep"]
    static let edits: Set<String> = ["write_file", "edit_file"]

    var body: some View {
        let live = model.state.live
        let tools: [(id: String, name: String)] = steps.compactMap { if case .tool(let id, let name, _) = $0 { return (id, name) } else { return nil } }
        let failed = tools.filter { results[$0.id]?.isError ?? live[$0.id]?.result?.isError ?? false }.count
        let waiting = tools.contains { model.approvals[$0.id]?.status == "pending" && results[$0.id] == nil && live[$0.id]?.result == nil }
        let expanded = open ?? (active || waiting)
        let commands = tools.filter { $0.name == "bash" }.count
        let read = tools.filter { Self.reads.contains($0.name) }.count
        let edited = tools.filter { Self.edits.contains($0.name) }.count
        let planned = tools.filter { $0.name == "update_plan" }.count
        let other = tools.count - commands - read - edited - planned
        let thought = steps.contains { if case .thinking = $0 { return true } else { return false } }
        let thinkingNow: Bool = { if active, case .thinking = steps.last { return true } else { return false } }()
        let plural = { (n: Int) in n == 1 ? "one" : "other" }
        let parts: [String] = [
            thought ? t(thinkingNow ? "chat.steps.thinking" : "chat.steps.thought") : "",
            planned > 0 ? t("chat.steps.planned") : "",
            commands > 0 ? L.tr("chat.steps.commands", plural(commands), ["n": commands]) : "",
            read > 0 ? L.tr("chat.steps.read", plural(read), ["n": read]) : "",
            edited > 0 ? L.tr("chat.steps.edited", plural(edited), ["n": edited]) : "",
            other > 0 ? L.tr("chat.steps.tools", plural(other), ["n": other]) : "",
        ].filter { !$0.isEmpty }
        let line = parts.joined(separator: ", ")
        let ms = tools.reduce(0) { $0 + (live[$1.id]?.result?.durationMs ?? 0) }

        VStack(alignment: .leading, spacing: 10) {
            Button { withAnimation(.easeOut(duration: 0.15)) { open = !expanded } } label: {
                HStack(spacing: 8) {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right").font(.system(size: 10, weight: .semibold)).foregroundStyle(GX.text3).frame(width: 12)
                    Text(line.prefix(1).uppercased() + line.dropFirst()).font(.gx(13.5)).foregroundStyle(GX.text2).lineLimit(1)
                    if waiting { TagView(t("approval.needs"), tone: .warn) }
                    if failed > 0 { Text(t("chat.steps.failed", ["n": failed])).font(.mono(11)).foregroundStyle(GX.err) }
                    if active {
                        ProgressView().controlSize(.mini).tint(GX.text3)
                    } else if ms >= 1000 {
                        Text(Fmt.duration(ms)).font(.mono(11)).foregroundStyle(GX.text3)
                    }
                }
                .frame(minHeight: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .opens(expanded)
            .accessibilityIdentifier("steps")

            if expanded {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(steps) { step in
                        switch step {
                        case .thinking(_, let text):
                            ThinkingView(text: text)
                        case .text(_, let text):
                            MarkdownText(text: text).opacity(0.75)
                        case .tool(let id, let name, let input):
                            ToolCard(name: name, input: input, result: results[id], live: live[id], approval: model.approvals[id], model: model, folded: true)
                        }
                    }
                }
                .padding(.leading, 14)
                .overlay(alignment: .leading) { Rectangle().fill(GX.borderStrong).frame(width: 1) }
                .padding(.leading, 6)
            }
        }
    }
}

private struct ThinkingView: View {
    let text: String
    @State private var all = false

    var body: some View {
        let long = text.count > 600
        VStack(alignment: .leading, spacing: 4) {
            Label(t("chat.steps.thinking"), systemImage: "brain").font(.gx(13)).foregroundStyle(GX.text2)
            Text(text.trimmingCharacters(in: .whitespacesAndNewlines)).font(.gx(13.5)).foregroundStyle(GX.text3)
                .lineLimit(long && !all ? 6 : nil)
                .textSelection(.enabled)
            if long {
                Button(all ? t("chat.steps.less") : t("chat.steps.more")) { all.toggle() }
                    .font(.gx(12)).foregroundStyle(GX.text3).buttonStyle(.plain)
            }
        }
    }
}

/// Copy the turn's answer, or start a new conversation from it.
private struct TurnActions: View {
    let id: String
    let text: String
    var reply: (() -> Void)?
    var forward: (() -> Void)?
    let fork: () async -> Void
    @State private var forking = false

    var body: some View {
        // Words where they fit; on a narrow phone Reply and Forward keep only their icons.
        ViewThatFits(in: .horizontal) {
            row(compact: false)
            row(compact: true)
        }
        .font(.gx(13))
        .foregroundStyle(GX.text2)
        .buttonStyle(QuietButtonStyle())
        .padding(.leading, -8)
    }

    func row(compact: Bool) -> some View {
        HStack(spacing: 4) {
            if !text.isEmpty { CopyButton(text: text) }
            ListenButton(id: id, text: text)
            if let reply {
                Button(action: reply) {
                    if compact { Image(systemName: "arrowshape.turn.up.left") } else { Label(t("chat.reply"), systemImage: "arrowshape.turn.up.left") }
                }
                .accessibilityLabel(t("chat.reply"))
            }
            if let forward {
                Button(action: forward) {
                    if compact { Image(systemName: "arrowshape.turn.up.right") } else { Label(t("chat.forward"), systemImage: "arrowshape.turn.up.right") }
                }
                .accessibilityLabel(t("chat.forward"))
            }
            Button {
                forking = true
                Task {
                    await fork()
                    forking = false
                }
            } label: {
                Label(t("chat.fork"), systemImage: "arrow.triangle.branch")
            }
            .disabled(forking)
        }
        .fixedSize()
    }
}


func toolIcon(_ name: String) -> String {
    switch name {
    case "bash": return "terminal"
    case "read_file", "write_file", "edit_file", "glob", "grep": return "doc.text"
    case "browser": return "globe"
    case "computer": return "display"
    case "memory", "long_term_memory": return "brain"
    case "session_history": return "clock.arrow.circlepath"
    case "send_email": return "envelope"
    case "read_email": return "tray"
    case "skill": return "book"
    case "artifact": return "square.on.circle"
    default:
        if name == "mcp" || name.hasPrefix("mcp__") { return "powerplug" }
        if name.contains("computer") || name.contains("vm") { return "server.rack" }
        return "wrench.adjustable"
    }
}

struct ToolCard: View {
    let name: String
    let input: [String: JSONValue]
    let result: (content: [ToolResultPart], isError: Bool)?
    let live: LiveTool?
    let approval: Approval?
    let model: ConversationModel?
    /// Inside a folded group: the group is what opens, so a bash card stays shut.
    var folded = false
    @State private var open: Bool?

    var body: some View {
        if let a = approval, a.status == "pending", result == nil, live?.result == nil {
            // A call that waits is a question, with all of what it would do.
            ApprovalCard(a: a, inChat: true, decide: model.map { m in { try await m.decide(a, approve: $0) } })
        } else {
            card
        }
    }

    @ViewBuilder var card: some View {
        let parts: [ToolResultPart]? = result?.content ?? live?.result.map { r in
            [ToolResultPart(type: "text", text: r.text, media_type: nil, data: nil)] + r.images.map { ToolResultPart(type: "image", text: nil, media_type: $0.media_type, data: $0.data) }
        }
        let isError = result?.isError ?? live?.result?.isError ?? false
        let done = parts != nil
        let images = (parts ?? []).filter { $0.type == "image" }.compactMap { $0.data.flatMap(decodeImage) }
        let expanded = open ?? (!images.isEmpty || (name == "bash" && !folded) || isError)
        let text = (parts ?? []).compactMap { $0.type == "text" ? $0.text : nil }.joined(separator: "\n")
        let head = toolSummary(name, input)

        VStack(alignment: .leading, spacing: 0) {
            Button { open = !expanded } label: {
                HStack(spacing: 8) {
                    Image(systemName: toolIcon(name)).font(.system(size: 13)).foregroundStyle(GX.text2).frame(width: 18)
                    Text(name.hasPrefix("mcp__") ? String(name.dropFirst(5)) : name).font(.mono(13)).foregroundStyle(GX.text1)
                    if let vm = live?.vm { TagView(vm) }
                    if !expanded && !head.isEmpty { Text(head).font(.mono(12)).foregroundStyle(GX.text3).lineLimit(1) }
                    Spacer(minLength: 4)
                    if let ms = live?.result?.durationMs { Text(Fmt.duration(ms)).font(.mono(11)).foregroundStyle(GX.text3) }
                    if !done {
                        ProgressView().controlSize(.mini).tint(GX.text3)
                    } else {
                        Image(systemName: isError ? "xmark" : "checkmark").font(.system(size: 11, weight: .semibold)).foregroundStyle(isError ? GX.err : GX.ok)
                            .accessibilityLabel(L.tr("status", isError ? "failed" : "done"))
                    }
                    Image(systemName: expanded ? "chevron.up" : "chevron.down").font(.system(size: 10)).foregroundStyle(GX.text3)
                }
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .background(GX.surface.opacity(0.6))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .opens(expanded)

            if expanded {
                VStack(alignment: .leading, spacing: 8) {
                    if name == "bash" {
                        Text("$ " + (input["command"]?.string ?? "")).font(.mono(12.5)).foregroundStyle(GX.text1)
                    } else if name == "send_email" {
                        ForEach(["to", "cc", "bcc", "subject"], id: \.self) { k in
                            if let v = input[k], !v.isNull, !(v.array?.isEmpty ?? false) {
                                HStack(alignment: .top, spacing: 10) {
                                    Text(k).font(.mono(12.5)).foregroundStyle(GX.text3).frame(width: 58, alignment: .leading)
                                    Text(v.array?.map(\.display).joined(separator: ", ") ?? v.display).font(.mono(12.5)).foregroundStyle(GX.text1)
                                }
                            }
                        }
                        if let body = input["body"]?.string {
                            Text(body).font(.mono(12)).foregroundStyle(GX.text2).lineLimit(12)
                        }
                    } else {
                        Text(head.isEmpty ? JSONValue.object(input).prettyText : head).font(.mono(12.5)).foregroundStyle(GX.text2)
                    }
                    if !text.isEmpty {
                        ScrollView {
                            Text(text).font(.mono(12)).foregroundStyle(isError ? GX.err : GX.text2).frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxHeight: 320)
                        .fixedSize(horizontal: false, vertical: text.count < 1500)
                    }
                    ForEach(images.indices, id: \.self) { i in
                        Image(platformImage: images[i]).resizable().scaledToFit().frame(maxHeight: 360)
                            .clipShape(RoundedRectangle(cornerRadius: 4))
                            .overlay(RoundedRectangle(cornerRadius: 4).stroke(GX.border, lineWidth: 1))
                    }
                }
                .textSelection(.enabled)
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
            }

            if let a = approval {
                Text([a.rule, Approvals.decision(a), a.note].compactMap { $0 }.joined(separator: " · "))
                    .font(.gx(12.5)).foregroundStyle(GX.text2).lineLimit(2)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(GX.borderStrong, lineWidth: 1))
    }
}

/// The agent's plan, pinned under the header: progress and the current step, opening
/// into the whole checklist (design: 21-iphone-conversation-plan, 22-…-plan-open).
private struct PlanBar: View {
    let plan: Plan
    let children: [String: SubagentRun]
    @State private var open = false

    var body: some View {
        let done = plan.done
        VStack(alignment: .leading, spacing: 8) {
            Button { withAnimation(.snappy) { open.toggle() } } label: {
                HStack(spacing: 8) {
                    Image(systemName: "checklist").font(.system(size: 14)).foregroundStyle(GX.text2)
                    Text(t("chat.plan")).font(.gx(14, .medium)).foregroundStyle(GX.text1)
                    Text("\(done) / \(plan.steps.count)").font(.mono(11)).foregroundStyle(GX.text3)
                    Spacer(minLength: 8)
                    if !open, let c = plan.current {
                        Text(c.title).font(.gx(13)).foregroundStyle(GX.text2).lineLimit(1)
                    }
                    Image(systemName: open ? "chevron.up" : "chevron.down").font(.system(size: 12, weight: .semibold)).foregroundStyle(GX.text3)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("plan-bar")
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Capsule().fill(GX.border)
                    Capsule().fill(GX.ok).frame(width: g.size.width * CGFloat(done) / CGFloat(max(plan.steps.count, 1)))
                }
            }
            .frame(height: 3)
            .animation(.easeOut(duration: 0.4), value: done)
            if open {
                Text(plan.goal).font(.gx(15, .medium)).foregroundStyle(GX.text1).fixedSize(horizontal: false, vertical: true)
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(Array(plan.steps.enumerated()), id: \.offset) { _, step in
                        row(step)
                    }
                }
                .padding(.top, 2)
                .padding(.bottom, 4)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(GX.bg)
        .overlay(alignment: .bottom) { Rectangle().fill(GX.border).frame(height: 1) }
    }

    @ViewBuilder private func row(_ step: Plan.Step) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            icon(step.status).font(.system(size: 15)).accessibilityLabel(L.tr("planStatus", step.status))
            VStack(alignment: .leading, spacing: 2) {
                Text(step.title).font(.gx(14)).foregroundStyle(step.status == "done" ? GX.text3 : GX.text1)
                if let n = step.note, !n.isEmpty {
                    Text(n).font(.gx(12)).foregroundStyle(step.status == "blocked" ? GX.warn : GX.text3)
                }
            }
            Spacer(minLength: 0)
            if let call = step.call, let c = children[call] {
                NavigationLink(value: Route.session(c.id)) {
                    HStack(spacing: 3) {
                        Text(t("chat.planSubagent")).font(.mono(11))
                        Image(systemName: "arrow.up.right").font(.system(size: 9, weight: .semibold))
                    }
                    .foregroundStyle(GX.text2)
                    .padding(.horizontal, 8).padding(.vertical, 2)
                    .overlay(RoundedRectangle(cornerRadius: 4).stroke(GX.borderStrong, lineWidth: 1))
                }
                .buttonStyle(.plain)
            }
        }
    }

    @ViewBuilder private func icon(_ status: String) -> some View {
        switch status {
        case "done": Image(systemName: "checkmark.circle").foregroundStyle(GX.ok)
        case "in_progress": Image(systemName: "circle.dotted.circle").foregroundStyle(GX.run)
        case "blocked": Image(systemName: "exclamationmark.circle").foregroundStyle(GX.warn)
        default: Image(systemName: "circle").foregroundStyle(GX.borderStrong)
        }
    }
}

/// A delegate_task call: the subagent's task, its progress and its answer.
/// A message another agent wrote to this one (design: iOS 51).
private struct AgentMessageView: View {
    let from: String
    let conversation: ID?
    let text: String
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 7) {
                if let id = app.agentIDs[from] { AgentAvatar(id: id, name: from, size: 20) } else { Avatar(name: from, size: 20) }
                Text(from).font(.gx(13.5, .semibold)).foregroundStyle(GX.text1)
                Text(t("chat.agentKind")).font(.mono(11)).foregroundStyle(GX.text3)
                Spacer(minLength: 4)
                if let conversation {
                    NavigationLink(value: Route.session(conversation)) {
                        Image(systemName: "chevron.right").font(.system(size: 13)).foregroundStyle(GX.text3)
                    }
                    .accessibilityLabel(t("chat.openConversation"))
                }
            }
            MarkdownText(text: text)
        }
        .padding(.horizontal, 13)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 14).fill(GX.surface))
        .overlay(RoundedRectangle(cornerRadius: 14).stroke(GX.borderStrong, lineWidth: 1))
    }
}

/// What the agent sent to this conversation from another of its sessions (design: iOS 52).
private struct SentFromView: View {
    let session: ID
    let kind: String
    let title: String
    let text: String

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            NavigationLink(value: Route.session(session)) {
                HStack(spacing: 5) {
                    Image(systemName: "arrow.turn.down.right").font(.system(size: 11)).foregroundStyle(GX.text3)
                    Text(t("chat.sentFrom", ["title": title.isEmpty ? t("chat.untitled") : title, "kind": kind])).font(.mono(11)).foregroundStyle(GX.text3).lineLimit(1)
                }
            }
            .buttonStyle(.plain)
            MarkdownText(text: text)
                .padding(.leading, 10)
                .overlay(alignment: .leading) { Rectangle().fill(GX.borderStrong).frame(width: 2) }
        }
    }
}

/// A message call to another agent or another of the agent's sessions (design: iOS 51).
private struct MessageCard: View {
    let input: [String: JSONValue]
    let to: AgentMessageCall?
    @State private var open = false

    var body: some View {
        let agent = to?.kind != "session"
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 7) {
                Image(systemName: "paperplane").font(.system(size: 13)).foregroundStyle(GX.text2)
                Text("message").font(.mono(12.5)).foregroundStyle(GX.text1)
                TagView(to?.agent ?? input["to"]?.string ?? "")
                Spacer()
                Circle().fill(GX.ok).frame(width: 6, height: 6)
                Text(t("chat.messageSent")).font(.mono(11)).foregroundStyle(GX.ok)
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 38)
            .background(GX.surface.opacity(0.6))

            Button { open.toggle() } label: {
                Text(input["text"]?.string ?? "").font(.gx(14)).foregroundStyle(GX.text1).lineLimit(open ? nil : 4).multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .buttonStyle(.plain)
            .padding(12)
            .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }

            HStack {
                Text(agent ? t("chat.answerComesHere") : t("chat.noRunThere")).font(.mono(10.5)).foregroundStyle(GX.text3)
                Spacer()
                if let s = to?.session {
                    NavigationLink(value: Route.session(s)) {
                        Image(systemName: "chevron.right").font(.system(size: 13)).foregroundStyle(GX.text3)
                    }
                    .accessibilityLabel(agent ? t("chat.openConversation") : t("chat.openChat"))
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
        }
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.borderStrong, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 12))
    }
}

private struct DelegateCard: View {
    let input: [String: JSONValue]
    let result: (content: [ToolResultPart], isError: Bool)?
    let child: SubagentRun?
    @State private var open = false

    var body: some View {
        let text = (result?.content ?? []).compactMap { $0.type == "text" ? $0.text : nil }.joined(separator: "\n")
        let answer: String = {
            guard let r = result, !r.isError, let cut = text.range(of: "\n\n") else { return text }
            return String(text[cut.upperBound...])
        }()
        let status = result.map { $0.isError ? "error" : "done" } ?? (child.map { $0.status == "running" ? "running" : $0.status } ?? "running")
        let tone: Color = status == "running" ? GX.run : status == "error" ? GX.err : GX.ok

        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "arrow.triangle.branch").font(.system(size: 13)).foregroundStyle(GX.text2)
                Text("delegate_task").font(.mono(13)).foregroundStyle(GX.text1)
                TagView(input["agent"]?.string ?? child?.agent ?? t("chat.self"))
                if let n = input["step"]?.number {
                    Text(t("chat.planStep", ["n": Int(n)])).font(.mono(11.5)).foregroundStyle(GX.run).lineLimit(1)
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .overlay(RoundedRectangle(cornerRadius: 4).stroke(GX.run.opacity(0.6), lineWidth: 1))
                }
                Spacer()
                if let c = child, c.turns > 0 {
                    Text("\(c.turns == 1 ? t("chat.turn") : t("chat.turns", ["n": c.turns])) · \(Fmt.compact(c.tokens))").font(.mono(11)).foregroundStyle(GX.text3)
                }
                HStack(spacing: 5) {
                    Circle().fill(tone).frame(width: 6, height: 6)
                    Text(L.tr("subagent", status)).font(.mono(11.5)).foregroundStyle(tone)
                }
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 38)
            .background(GX.surface.opacity(0.6))

            VStack(alignment: .leading, spacing: 8) {
                Text(input["task"]?.string ?? "").font(.mono(12.5)).foregroundStyle(GX.text1).lineLimit(open ? nil : 3)
                if !answer.isEmpty {
                    Button { open.toggle() } label: {
                        Text(answer).font(.mono(12.5)).foregroundStyle(result?.isError == true ? GX.err : GX.text2).lineLimit(open ? nil : 3).multilineTextAlignment(.leading)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }

            HStack {
                Text(input["tools"]?.array?.compactMap(\.string).joined(separator: " · ") ?? t("chat.allTools")).font(.mono(11.5)).foregroundStyle(GX.text3)
                Spacer()
                if let c = child {
                    NavigationLink(value: Route.session(c.id)) {
                        Label(t("chat.openSession"), systemImage: "arrow.up.right").font(.gx(12.5)).foregroundStyle(GX.text2)
                    }
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
        }
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(GX.borderStrong, lineWidth: 1))
    }
}

/// A message sent while the run is going, waiting for the next step.
private struct QueuedView: View {
    let item: SteerItem
    let model: ConversationModel
    @State private var interrupting = false

    var body: some View {
        let text = item.content.compactMap(\.text).joined(separator: "\n")
        let images = item.content.filter { if case .image = $0 { return true } else { return false } }.count
        let files = item.content.compactMap(\.file).count
        let now = item.interrupt || interrupting
        VStack(alignment: .trailing, spacing: 6) {
            HStack {
                Spacer(minLength: 48)
                HStack(spacing: 6) {
                    Text(text).font(.gx(15)).foregroundStyle(GX.text2)
                    if images > 0 { Label("\(images)", systemImage: "photo").font(.mono(11)).foregroundStyle(GX.text3) }
                    if files > 0 { Label("\(files)", systemImage: "paperclip").font(.mono(11)).foregroundStyle(GX.text3) }
                }
                .padding(.horizontal, 14).padding(.vertical, 10)
                .overlay(RoundedRectangle(cornerRadius: 14).stroke(GX.borderStrong, lineWidth: 1))
            }
            HStack(spacing: 6) {
                Image(systemName: "hourglass").font(.system(size: 11))
                Text(now ? t("chat.interrupting") : t("chat.queuedNext"))
                if !now {
                    Text("·")
                    ActionButton(action: {
                        interrupting = true
                        do { try await model.interrupt() } catch {
                            interrupting = false
                            throw error
                        }
                    }) { Text(t("chat.interruptNow")).font(.gx(12)).foregroundStyle(GX.text2) }
                }
            }
            .font(.mono(11)).foregroundStyle(GX.text3)
        }
    }
}

/// A file uploaded for the next message, or on its way.
private struct PendingFile: Identifiable {
    let id = UUID()
    let name: String
    let size: Int
    let type: String
    var uploaded: Uploaded?
    var error: String?
}

private struct Composer: View {
    let model: ConversationModel
    let agentName: String
    @Binding var text: String
    /// The message the next one replies to.
    @Binding var reply: ReplyTarget?
    /// `/new` started the next session of the conversation: open it.
    var onNew: (String) -> Void = { _ in }
    @Environment(AppModel.self) private var app
    @State private var images: [ImageData] = []
    @State private var files: [PendingFile] = []
    @State private var picks: [PhotosPickerItem] = []
    @State private var showPhotos = false
    @State private var showFiles = false
    @State private var showCamera = false
    @State private var sending = false
    @State private var stopping = false
    @State private var error: String?
    @State private var dictation = Dictation()
    @FocusState private var focused: Bool

    /// How many files one message carries. How large each may be is the server's
    /// setting (`maxFile`, loaded with the composer; the server checks again).
    static let maxFiles = 10
    @State private var maxFile = 500 << 20
    /// Pictures the model reads as images; other files go onto the agent's computer.
    static let vision: Set<String> = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/heic"]

    var body: some View {
        let busy = model.state.busy
        VStack(alignment: .leading, spacing: 6) {
            DictationStatus(dictation: dictation)
            if !images.isEmpty || !files.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(images.indices, id: \.self) { i in
                            ZStack(alignment: .topTrailing) {
                                if let ui = decodeImage(images[i].data) {
                                    Image(platformImage: ui).resizable().scaledToFill().frame(width: 56, height: 56).clipShape(RoundedRectangle(cornerRadius: 6))
                                }
                                Button { images.remove(at: i) } label: {
                                    Image(systemName: "xmark.circle.fill").font(.system(size: 20)).foregroundStyle(GX.text1, GX.raised)
                                        .frame(width: 32, height: 32).contentShape(Rectangle())
                                }
                                .accessibilityLabel(t("ios.chat.remove"))
                                .offset(x: 6, y: -6)
                            }
                        }
                        ForEach(files) { f in pendingChip(f) }
                    }
                    .padding(.top, 6)
                    .padding(.trailing, 6)
                }
            }
            if let r = reply {
                ReplyBar(target: r) { reply = nil }
            }
            let commands = images.isEmpty && files.isEmpty && reply == nil ? ChatCommand.matching(text) : []
            if !commands.isEmpty {
                ChatCommandMenu(commands: commands) { c in
                    text = c.rawValue
                    send(interrupt: false)
                }
            }
            MessageBox(focused: focused) {
                TextField(busy ? t("chat.steerPlaceholder", ["name": agentName]) : t("chat.message", ["name": agentName]), text: $text, axis: .vertical)
                    .messageText()
                    .focused($focused)
                    .accessibilityIdentifier("composer")
                    #if os(macOS)
                    // Return sends, as in the panel; Option-Return starts a new line.
                    .onSubmit { send(interrupt: false) }
                    #endif
                HStack(spacing: 0) {
                    Menu {
                        Button { showPhotos = true } label: { Label(t("ios.chat.photos"), systemImage: "photo.on.rectangle") }
                        #if os(iOS)
                        if UIImagePickerController.isSourceTypeAvailable(.camera) {
                            Button { showCamera = true } label: { Label(t("ios.chat.camera"), systemImage: "camera") }
                        }
                        #endif
                        Button { showFiles = true } label: { Label(t("ios.chat.files"), systemImage: "folder") }
                    } label: {
                        Image(systemName: "paperclip").font(.system(size: 18)).foregroundStyle(GX.text2).frame(width: 44, height: 44).contentShape(Rectangle())
                    }
                    .accessibilityLabel(t("chat.attach"))
                    .accessibilityIdentifier("attach")
                    Spacer(minLength: 8)
                    MicButton(dictation: dictation) { text = LiveDictation.join(text, $0) }
                    if stopMode {
                        // While the agent works, the button stops it until something is written.
                        Button(action: stop) { RoundAction(look: .stop, busy: stopping) }
                            .buttonStyle(.plain)
                            .disabled(stopping)
                            .accessibilityIdentifier("stop")
                            .accessibilityLabel(t("vm.stop"))
                    } else {
                        Button { send(interrupt: false) } label: { RoundAction(busy: sending || uploading, enabled: canSend) }
                            .buttonStyle(.plain)
                            .disabled(!canSend)
                            .contextMenu {
                                if busy {
                                    Button(t("chat.interruptNow"), systemImage: "bolt") { send(interrupt: true) }
                                }
                            }
                            .accessibilityIdentifier("send")
                            .accessibilityLabel(uploading ? t("chat.uploading") : busy ? t("chat.queueTitle") : t("ios.chat.send"))
                    }
                }
                .padding(4)
            }

            if busy || !model.state.inbox.isEmpty {
                HStack(spacing: 6) {
                    Spacer()
                    if busy { Text(t("ios.chat.steerHint")) }
                    if !model.state.inbox.isEmpty { Text(t("chat.queuedCount", ["n": model.state.inbox.count])) }
                }
                .font(.gx(12.5)).foregroundStyle(GX.text2).padding(.horizontal, 8)
            }
            if let error = error ?? dictation.error { ErrorText(error).padding(.horizontal, 8) }
        }
        .padding(.horizontal, 12)
        .padding(.top, 8)
        .padding(.bottom, 6)
        .background(GX.bg)
        .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
        .photosPicker(isPresented: $showPhotos, selection: $picks, maxSelectionCount: 4, matching: .images)
        .onChange(of: reply) { _, r in if r != nil { focused = true } }
        .task {
            if let l = try? await app.api.fileLimits() { maxFile = Int(clamping: l.max_attachment_bytes) }
        }
        .fileImporter(isPresented: $showFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            switch result {
            case .success(let urls): addFiles(urls)
            case .failure(let e): error = e.localizedDescription
            }
        }
        #if os(iOS)
        .fullScreenCover(isPresented: $showCamera) {
            CameraPicker { photo in
                if let d = photo.jpegData(compressionQuality: 0.9), let img = ImageData.jpeg(from: d) { images.append(img) }
            }
            .ignoresSafeArea()
        }
        #else
        // A Mac takes files and pictures dropped on the message box.
        .dropDestination(for: URL.self) { urls, _ in
            addFiles(urls.filter(\.isFileURL))
            return !urls.isEmpty
        }
        #endif
        .onChange(of: picks) { _, items in
            guard !items.isEmpty else { return }
            Task {
                for item in items {
                    if let d = try? await item.loadTransferable(type: Data.self), let img = ImageData.jpeg(from: d) { images.append(img) }
                }
                picks = []
            }
        }
    }

    @ViewBuilder func pendingChip(_ f: PendingFile) -> some View {
        HStack(spacing: 6) {
            if f.error != nil {
                Image(systemName: "exclamationmark.triangle").font(.system(size: 12)).foregroundStyle(GX.err)
            } else {
                Image(systemName: fileSymbol(name: f.name, type: f.type)).font(.system(size: 12)).foregroundStyle(GX.text2)
            }
            Text(f.name).font(.mono(11.5)).foregroundStyle(GX.text1).lineLimit(1).frame(maxWidth: 160, alignment: .leading)
            if f.uploaded == nil && f.error == nil {
                ProgressView().controlSize(.mini).tint(GX.text3)
            } else if f.error == nil {
                Text(Fmt.bytes(f.size)).font(.mono(11)).foregroundStyle(GX.text3)
            }
            Button { files.removeAll { $0.id == f.id } } label: {
                Image(systemName: "xmark").font(.system(size: 11, weight: .semibold)).foregroundStyle(GX.text2)
                    .frame(width: 32, height: 38).contentShape(Rectangle())
            }
            .accessibilityLabel(t("chat.removeFile", ["name": f.name]))
        }
        .padding(.leading, 10)
        .frame(minHeight: 38)
        .background(RoundedRectangle(cornerRadius: 8).fill(GX.surface))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(f.error == nil ? GX.border : GX.err.opacity(0.6), lineWidth: 1))
        .onTapGesture { if let e = f.error { error = e } }
    }

    var uploading: Bool { files.contains { $0.uploaded == nil && $0.error == nil } }

    /// The agent is working and nothing is written yet: the button stops the run.
    var stopMode: Bool {
        model.state.busy && text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && images.isEmpty && files.isEmpty && !sending
    }

    func stop() {
        stopping = true
        error = nil
        Task {
            defer { stopping = false }
            do { try await model.cancel() } catch { self.error = error.localizedDescription }
        }
    }

    var canSend: Bool {
        let ready = files.contains { $0.uploaded != nil }
        return (!text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !images.isEmpty || ready) && !sending && !uploading
    }

    /// Files from the Files app: pictures go to the model, the rest are uploaded.
    func addFiles(_ urls: [URL]) {
        error = nil
        for url in urls {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            let type = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
            if size > maxFile {
                error = t("chat.fileTooLarge", ["name": url.lastPathComponent, "max": Fmt.bytes(maxFile)])
                continue
            }
            if Self.vision.contains(type), size <= 5 << 20, let data = try? Data(contentsOf: url), let img = ImageData.jpeg(from: data) {
                images.append(img)
                continue
            }
            if files.count >= Self.maxFiles {
                error = t("chat.tooManyFiles", ["n": Self.maxFiles])
                break
            }
            // A copy of our own outlives the security scope and is uploaded from disk.
            let copy = FileManager.default.temporaryDirectory.appendingPathComponent("uploads/\(UUID().uuidString)", isDirectory: true)
            let local = copy.appendingPathComponent(url.lastPathComponent)
            do {
                try FileManager.default.createDirectory(at: copy, withIntermediateDirectories: true)
                try FileManager.default.copyItem(at: url, to: local)
            } catch {
                self.error = t("ios.chat.cannotRead", ["name": url.lastPathComponent])
                continue
            }
            let pending = PendingFile(name: url.lastPathComponent, size: size, type: type)
            files.append(pending)
            Task {
                defer { try? FileManager.default.removeItem(at: copy) }
                do {
                    let up = try await model.upload(name: pending.name, file: local, type: type)
                    if let i = files.firstIndex(where: { $0.id == pending.id }) { files[i].uploaded = up }
                } catch {
                    if let i = files.firstIndex(where: { $0.id == pending.id }) { files[i].error = error.localizedDescription }
                }
            }
        }
    }

    func send(interrupt: Bool) {
        guard canSend else { return }
        sending = true
        error = nil
        let body = text
        let imgs = images
        let sentFiles = files.filter { $0.uploaded != nil }
        let replyTo = reply?.id
        Task {
            defer { sending = false }
            do {
                let next = try await model.send(body, images: imgs, attachments: sentFiles.compactMap(\.uploaded?.id), interrupt: interrupt && model.state.busy, replyTo: replyTo)
                text = ""
                reply = nil
                if let next, next != model.id { onNew(next) }
                images = []
                files.removeAll { f in sentFiles.contains { $0.id == f.id } }
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}

/// An SF Symbol for a file, from its name and type.
func fileSymbol(name: String, type: String) -> String {
    let ext = (name as NSString).pathExtension.lowercased()
    if type.hasPrefix("image/") { return "photo" }
    if ["csv", "tsv", "xls", "xlsx", "ods"].contains(ext) { return "tablecells" }
    if ["zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar"].contains(ext) { return "doc.zipper" }
    if type == "application/pdf" || ext == "pdf" { return "doc.richtext" }
    return "doc.text"
}

/// A file in a sent message. Tapping it downloads the file and opens it in Quick
/// Look, which can also share or save it.
struct FileChip: View {
    let file: FileRef
    @Environment(AppModel.self) private var app
    @State private var preview: URL?
    @State private var loading = false
    @State private var error: String?

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                Image(systemName: fileSymbol(name: file.name, type: file.media_type)).font(.system(size: 14))
                Text(file.name).font(.gx(13.5, .medium)).lineLimit(1)
                Text(Fmt.bytes(file.size)).font(.mono(11)).opacity(0.6)
                if file.error != nil { Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 12)).foregroundStyle(GX.warn) }
                Spacer(minLength: 4)
                if loading { ProgressView().controlSize(.mini).tint(GX.onInk) } else { Image(systemName: "arrow.down.circle").font(.system(size: 14)).opacity(0.7) }
            }
            .foregroundStyle(GX.onInk)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(RoundedRectangle(cornerRadius: 8).fill(Color.black.opacity(0.06)))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.black.opacity(0.15), lineWidth: 1))
        }
        .buttonStyle(.plain)
        .disabled(loading)
        .contextMenu {
            if let p = file.path { Text(t("chat.fileOn", ["vm": file.computer ?? "", "path": p])) }
            if let e = file.error { Text(t("chat.fileNotPlaced", ["error": e])) }
            if let p = file.path { CopyButton(text: p, label: t("ios.chat.copyPath")) }
        }
        .accessibilityLabel("\(file.name), \(Fmt.bytes(file.size))")
        .quickLookPreview($preview)
        .errorAlert($error)
    }

    func open() {
        loading = true
        Task {
            defer { loading = false }
            do {
                preview = try await localCopy(of: file, app: app)
            } catch {
                app.check(error)
                self.error = error.localizedDescription
            }
        }
    }
}

/// A file in a chat, downloaded once into the temporary folder.
@MainActor
func localCopy(of file: FileRef, app: AppModel) async throws -> URL {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("attachments/\(file.id)", isDirectory: true)
    let url = dir.appendingPathComponent(file.name)
    if !FileManager.default.fileExists(atPath: url.path) {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try await app.api.download("/api/attachments/\(file.id)", to: url)
    }
    return url
}

/// A send_file call (design: 16-iphone-agent-sends-file): the files the agent sent,
/// opened in Quick Look on a tap. Pictures show a preview.
private struct SentFilesView: View {
    let input: [String: JSONValue]
    let files: [FileRef]?
    let vm: String?

    var body: some View {
        if let files {
            ForEach(files) { f in
                if Speaker.plays(f.media_type) { AudioCard(file: f) } else { SentFileCard(file: f, vm: vm) }
            }
        } else {
            let path = input["path"]?.string ?? ""
            let name = input["name"]?.string ?? (path as NSString).lastPathComponent
            HStack(spacing: 10) {
                Image(systemName: fileSymbol(name: name, type: "")).font(.system(size: 15)).foregroundStyle(GX.text3).frame(width: 36, height: 36)
                // A `speak` call has words and no path.
                Text(path.isEmpty && input["text"] != nil ? t("chat.makingVoice") : t("chat.sendingFile", ["name": name]))
                    .font(.gx(14)).foregroundStyle(GX.text2).lineLimit(1)
                Spacer(minLength: 4)
                ProgressView().controlSize(.small).tint(GX.text3)
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.borderStrong, lineWidth: 1))
        }
    }
}

private struct SentFileCard: View {
    let file: FileRef
    let vm: String?
    @Environment(AppModel.self) private var app
    @State private var preview: URL?
    @State private var image: PlatformImage?
    @State private var loading = false
    @State private var error: String?

    var body: some View {
        Button(action: open) {
            VStack(spacing: 0) {
                if let image {
                    Image(platformImage: image).resizable().scaledToFit().frame(maxWidth: .infinity, maxHeight: 220)
                        .background(GX.surface)
                        .overlay(alignment: .bottom) { Rectangle().fill(GX.border).frame(height: 1) }
                }
                HStack(spacing: 10) {
                    Image(systemName: fileSymbol(name: file.name, type: file.media_type)).font(.system(size: 16)).foregroundStyle(GX.text2)
                        .frame(width: 36, height: 36).background(RoundedRectangle(cornerRadius: 8).fill(GX.surface))
                    VStack(alignment: .leading, spacing: 3) {
                        Text(file.name).font(.gx(15, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                        Text([(file.name as NSString).pathExtension.uppercased(), Fmt.bytes(file.size), vm ?? ""].filter { !$0.isEmpty }.joined(separator: " · "))
                            .font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    if loading { ProgressView().controlSize(.small).tint(GX.text3) } else { Image(systemName: "arrow.down.circle").font(.system(size: 19)).foregroundStyle(GX.text2) }
                }
                .padding(.horizontal, 12).padding(.vertical, 10)
                .background(GX.surface.opacity(0.6))
            }
            .clipShape(RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.borderStrong, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(loading)
        .accessibilityLabel("\(file.name), \(Fmt.bytes(file.size))")
        .accessibilityHint(t("chat.download"))
        .task(id: file.id) {
            // Pictures up to 10 MB show a preview; the copy is kept for Quick Look.
            guard file.media_type.hasPrefix("image/"), file.size <= 10 << 20, image == nil else { return }
            if let url = try? await localCopy(of: file, app: app), let data = try? Data(contentsOf: url) { image = PlatformImage(data: data) }
        }
        .quickLookPreview($preview)
        .errorAlert($error)
    }

    func open() {
        loading = true
        Task {
            defer { loading = false }
            do {
                preview = try await localCopy(of: file, app: app)
            } catch {
                app.check(error)
                self.error = error.localizedDescription
            }
        }
    }
}

#if os(iOS)
/// Takes a picture with the camera.
struct CameraPicker: UIViewControllerRepresentable {
    let taken: (UIImage) -> Void
    @Environment(\.dismiss) private var dismiss

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let c = UIImagePickerController()
        c.sourceType = .camera
        c.delegate = context.coordinator
        return c
    }

    func updateUIViewController(_ c: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let parent: CameraPicker
        init(_ parent: CameraPicker) { self.parent = parent }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            if let img = info[.originalImage] as? UIImage { parent.taken(img) }
            parent.dismiss()
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
            parent.dismiss()
        }
    }
}
#endif

extension ImageData {
    /// A picked photo as JPEG, at most 1568 pixels on its long side (what models read).
    static func jpeg(from data: Data, maxSide: CGFloat = 1568) -> ImageData? {
        guard let jpeg = jpegData(from: data, maxSide: maxSide, quality: 0.85) else { return nil }
        return ImageData(media_type: "image/jpeg", data: jpeg.base64EncodedString())
    }
}

/// The run's status, computers, tool calls and token use; opens the computer it works on.
private struct RunContextView: View {
    let model: ConversationModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let d = model.detail
        let s = model.state
        List {
            Section {
                KeyValueRow(key: t("col.status"), value: L.tr("status", s.status))
                KeyValueRow(key: t("chat.vmsUsed"), value: s.usedVms.isEmpty ? "—" : s.usedVms.joined(separator: ", "))
                KeyValueRow(key: t("chat.toolCalls"), value: "\(s.live.count)")
                if let d {
                    KeyValueRow(key: t("col.tokens"), value: t("chat.tokensInOut", ["in": Fmt.compact(d.input_tokens), "out": Fmt.compact(d.output_tokens)]))
                    if d.input_tokens > 0 {
                        KeyValueRow(key: t("chat.cache"), value: t("chat.cacheRead", ["pct": Int((Double(d.cache_read_tokens ?? 0) / Double(d.input_tokens) * 100).rounded())]))
                    }
                    TimelineView(.periodic(from: .now, by: 1)) { ctx in
                        let ms = Fmt.date(d.created_at).map { Int(max(0, ctx.date.timeIntervalSince($0)) * 1000) }
                        KeyValueRow(key: t("chat.elapsed"), value: Fmt.duration(ms))
                    }
                    KeyValueRow(key: t("col.trigger"), value: L.tr("trigger", d.kind))
                }
            }
            .listRowBackground(GX.surface)
            if let c = s.context { ContextSection(context: c) }
            if let a = model.agent {
                Section {
                    NavigationLink(value: Route.agent(a.id)) {
                        HStack(spacing: 10) {
                            CharacterView(character: a.character, color: a.character_color, size: 26)
                            Text(a.name)
                        }
                    }
                    ForEach(a.vms) { v in
                        NavigationLink(value: Route.computer(v.id)) {
                            HStack {
                                Label(v.name, systemImage: "server.rack")
                                Spacer()
                                if s.usedVms.contains(v.name) { TagView(t("ios.chat.used")) }
                                StatusDot(v.status)
                            }
                        }
                    }
                } header: { SectionLabel(t("ios.chat.openComputer")) }
                .listRowBackground(GX.surface)
            }
        }
        .groupedList()
        .gxBackground()
        .navigationTitle(t("chat.runContext"))
        .inlineTitle()
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { dismiss() } } }
    }
}
