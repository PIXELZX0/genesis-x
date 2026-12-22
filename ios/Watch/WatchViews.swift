import GXKit
import SwiftUI

struct WatchRoot: View {
    @Environment(WatchModel.self) private var model

    var body: some View {
        if model.client != nil {
            NavigationStack { HomeView() }
        } else {
            LinkView()
        }
    }
}

/// Before the iPhone has given the watch a sign-in.
struct LinkView: View {
    @Environment(WatchModel.self) private var model

    var body: some View {
        ScrollView {
            VStack(spacing: 8) {
                Image(systemName: "iphone").font(.system(size: 26)).foregroundStyle(W.text2).accessibilityHidden(true)
                Text(t("watch.link.title")).font(.gx(15, .semibold, relativeTo: .headline)).foregroundStyle(W.text1)
                Text(t("watch.link.body")).font(.gx(13.5, relativeTo: .footnote)).foregroundStyle(W.text2)
                if let e = model.linkError { Text(e).font(.gx(13.5, relativeTo: .footnote)).foregroundStyle(W.err) }
                Button {
                    model.askPhone()
                } label: {
                    if model.asking { ProgressView().frame(width: 18, height: 18) } else { Text(t("watch.link.retry")) }
                }
                .buttonStyle(.pill)
                .disabled(model.asking)
            }
            .multilineTextAlignment(.center)
            .padding(.horizontal, 4)
        }
    }
}

/// What waits for you first, then the agents and what each is doing.
struct HomeView: View {
    @Environment(WatchModel.self) private var model
    @State private var agents: [Agent]?
    @State private var error: String?

    var body: some View {
        List {
            if !model.waiting.isEmpty {
                Section {
                    ForEach(model.waiting.prefix(2)) { a in
                        NavigationLink { ApprovalView(a: a) } label: { WaitingRow(a: a) }.raisedRow()
                    }
                    if model.waiting.count > 2 {
                        NavigationLink { ApprovalsView() } label: {
                            Text(t("home.seeAll", ["n": model.waiting.count])).font(.gx(14, .medium)).foregroundStyle(W.text1).frame(minHeight: 32)
                        }
                        .raisedRow()
                    }
                } header: { header(t("home.needsYou")) }
            }
            Section {
                if let agents {
                    if agents.isEmpty { note(t("watch.noAgents")) }
                    // Whoever works comes first.
                    ForEach(Self.ordered(agents)) { a in
                        NavigationLink { AgentChatView(agent: a) } label: { AgentRow(agent: a, waits: model.waiting.contains { $0.agent.id == a.id }) }.raisedRow()
                    }
                } else if let error {
                    note(error, W.err)
                } else {
                    ProgressView().listRowBackground(Color.clear)
                }
            } header: { header(t("nav.agents")) } footer: {
                if let label = model.link?.label { Text(label).font(.gx(12, relativeTo: .caption2)).foregroundStyle(W.text3) }
            }
        }
        .navigationTitle("Genesis X")
        .task {
            // Current while it is on the wrist, without a pull.
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(15))
            }
        }
        .refreshable { await load() }
    }

    static func ordered(_ all: [Agent]) -> [Agent] {
        let working = all.filter { $0.status == "running" }
        return working + all.filter { $0.status != "running" }
    }

    func header(_ text: String) -> some View {
        Text(text).font(.gx(13, .semibold, relativeTo: .headline)).foregroundStyle(W.text1).textCase(nil).accessibilityAddTraits(.isHeader)
    }

    func note(_ text: String, _ color: Color = W.text2) -> some View {
        Text(text).font(.gx(13, relativeTo: .footnote)).foregroundStyle(color).listRowBackground(Color.clear)
    }

    func load() async {
        guard let c = model.client, let org = model.org else { return }
        do {
            agents = try await c.get("/api/orgs/\(org)/agents")
            error = nil
        } catch is CancellationError {
        } catch {
            model.check(error)
            // A failed refresh keeps what is shown.
            if agents == nil { self.error = error.localizedDescription }
        }
        await model.refresh()
    }
}

/// An agent, and what it is doing in words.
private struct AgentRow: View {
    let agent: Agent
    let waits: Bool

    var body: some View {
        let status = waits ? "waiting" : agent.status == "running" ? "running" : ""
        VStack(alignment: .leading, spacing: 2) {
            Text(agent.name).font(.gx(16, .semibold, relativeTo: .headline)).foregroundStyle(W.text1).lineLimit(1)
            if !status.isEmpty {
                Text(runState(status)).font(.gx(13, .medium, relativeTo: .footnote)).foregroundStyle(W.runState(status))
            } else if !agent.description.isEmpty {
                Text(agent.description).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.text2).lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

/// A request in a list: the question, who asks and the start of what it would do.
private struct WaitingRow: View {
    let a: Approval

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(approvalQuestion(a)).font(.gx(15, .semibold, relativeTo: .headline)).foregroundStyle(W.text1)
            Text(a.agent.name).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.warn)
            let what = toolSummary(a.tool, a.input)
            if !what.isEmpty { Text(what).font(.mono(12, relativeTo: .caption)).foregroundStyle(W.text2).lineLimit(2) }
        }
        .padding(.vertical, 2)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

/// One line of a conversation, as the watch shows it: words only.
struct Line: Identifiable, Hashable {
    let id: Int
    let mine: Bool
    let text: String

    static func from(_ m: ChatMessage) -> Line? {
        let words = m.content.compactMap { b -> String? in
            switch b {
            case .text(let s):
                if Framing.isSessionStart(s) { return nil }
                // Who wrote it (another agent, or the agent from another session), without the tag.
                switch Sender.parse(s) {
                case .agent(let from, _, _)?: return "\(from):"
                case .sent(_, _, let title)?: return "↳ \(title)"
                case nil: break
                }
                // A reply's quote and a forwarded message, without their tags.
                switch Framing.parse(s) {
                case .reply(_, let from, let text)?: return "↩ \(from): \(text.split(separator: "\n").first.map(String.init) ?? "")"
                case .forwarded(let from, _, let text)?: return "\(t("chat.forwardedFrom", ["name": from]))\n\(text)"
                case nil: return s
                }
            case .file(let f): return "📎 \(f.name)"
            case .image: return "🖼"
            default: return nil
            }
        }
        let text = words.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty ? nil : Line(id: m.id, mine: m.isUser, text: text)
    }
}

/// A chat with an agent: the latest conversation the person started with it, the
/// agent's replies as they arrive, and a message by voice, dictation or Scribble.
struct AgentChatView: View {
    let agent: Agent
    @Environment(WatchModel.self) private var model
    @State private var sessionId: ID?
    @State private var lines: [Line] = []
    @State private var status = "idle"
    @State private var runError: String?
    @State private var loaded = false
    @State private var draft = ""
    @State private var heard: String?
    @State private var sending = false
    @State private var error: String?
    @State private var recorder = VoiceRecorder()

    var busy: Bool { status == "running" || status == "queued" }

    var body: some View {
        ScrollViewReader { proxy in
            List {
                if !loaded {
                    ProgressView().listRowBackground(Color.clear)
                } else if lines.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(t("watch.chat.empty", ["name": agent.name])).font(.gx(13.5, relativeTo: .footnote)).foregroundStyle(W.text2)
                        // Something to say with one press, for a wrist with no keyboard.
                        ForEach([1, 2], id: \.self) { i in
                            let said = L.tr("chat.starter", String(i))
                            Button(said) { send(said) }.buttonStyle(.pill).disabled(sending)
                        }
                    }
                    .listRowBackground(Color.clear)
                }
                ForEach(lines.suffix(30)) { l in
                    Text(markdown(l.text))
                        .font(.gx(14.5))
                        .lineSpacing(2)
                        .foregroundStyle(W.text1)
                        .frame(maxWidth: .infinity, alignment: l.mine ? .trailing : .leading)
                        .multilineTextAlignment(l.mine ? .trailing : .leading)
                        .listRowBackground(RoundedRectangle(cornerRadius: 10).fill(l.mine ? W.raised : Color.clear))
                        // The side it is on says whose it is; VoiceOver says the name.
                        .accessibilityLabel("\(l.mine ? t("rooms.you") : agent.name): \(l.text)")
                        .id(l.id)
                }
                // A request of this chat is answered from here.
                ForEach(model.waiting.filter { $0.session.id == sessionId }) { a in
                    NavigationLink { ApprovalView(a: a) } label: { WaitingRow(a: a) }.raisedRow()
                }
                if busy {
                    HStack(spacing: 6) {
                        ProgressView().frame(width: 14, height: 14)
                        Text(t("watch.chat.working", ["name": agent.name])).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.text2)
                    }
                    .listRowBackground(Color.clear)
                    .id("busy")
                }
                if let runError { Text(runError).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.err).listRowBackground(Color.clear) }
                composer.id("composer")
            }
            .onChange(of: lines.count) { proxy.scrollTo("composer", anchor: .bottom) }
            .onChange(of: busy) { proxy.scrollTo("composer", anchor: .bottom) }
        }
        .navigationTitle(agent.name)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    sessionId = nil
                    lines = []
                    status = "idle"
                    runError = nil
                } label: { Image(systemName: "square.and.pencil") }
                .accessibilityLabel(t("chat.new"))
            }
        }
        .task { await open() }
        .task(id: sessionId) { await follow() }
        .sheet(item: Binding(get: { heard.map(Heard.init) }, set: { heard = $0?.text })) { h in
            ConfirmView(text: h.text, onSend: { send(h.text) }, onRetry: { heard = nil; Task { await talk() } })
        }
        .onDisappear { recorder.cancel() }
    }

    @ViewBuilder var composer: some View {
        VStack(spacing: 6) {
            if model.speech.enabled {
                Button {
                    Task { await talk() }
                } label: {
                    HStack(spacing: 6) {
                        switch recorder.state {
                        case .idle: Image(systemName: "mic"); Text(t("watch.chat.talk"))
                        case .recording:
                            Image(systemName: "stop.fill").font(.system(size: 12)).foregroundStyle(W.err)
                            if let s = recorder.started { Text(s, style: .timer).font(.mono(14, .medium)) }
                        case .transcribing:
                            ProgressView().frame(width: 16, height: 16)
                            Text(t("chat.transcribing")).foregroundStyle(W.text2)
                        }
                    }
                }
                .buttonStyle(.pill)
                .disabled(recorder.state == .transcribing || sending)
                .accessibilityIdentifier("talk")
            }
            // Dictation, Scribble or the keyboard: watchOS offers what the person set up.
            TextField(t("watch.chat.type"), text: $draft, prompt: Text(t("watch.chat.type")).foregroundStyle(W.text3))
                .textFieldStyle(.plain)
                .font(.gx(14))
                .foregroundStyle(W.text1)
                .padding(.horizontal, 14)
                .frame(minHeight: 44)
                .overlay(Capsule().stroke(W.field, lineWidth: 1))
                .onSubmit { send(draft) }
                .disabled(sending)
            if sending { ProgressView() }
            if let e = error ?? recorder.error { Text(e).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.err) }
        }
        .listRowBackground(Color.clear)
    }

    func talk() async {
        guard let c = model.client, let org = model.org else { return }
        switch recorder.state {
        case .idle:
            _ = await recorder.start()
        case .recording:
            if let text = await recorder.stop(api: c, org: org) { heard = text }
        case .transcribing:
            break
        }
    }

    /// The latest chat the person started with this agent.
    func open() async {
        guard !loaded, let c = model.client, let org = model.org else { return }
        defer { loaded = true }
        do {
            let past: [SessionListItem] = try await c.get("/api/orgs/\(org)/sessions", query: ["agent": agent.id, "limit": "15"])
            sessionId = past.first { $0.kind == "chat" && $0.mine != false }?.id
        } catch {
            model.check(error)
            self.error = error.localizedDescription
        }
    }

    /// Fetches the conversation, again and again while the agent works. (watchOS keeps
    /// the live event socket for audio-streaming apps, so the watch asks instead.)
    func follow() async {
        guard let id = sessionId, let c = model.client else { return }
        while !Task.isCancelled {
            do {
                let s: SessionDetail = try await c.get("/api/sessions/\(id)")
                lines = s.messages.compactMap(Line.from)
                status = s.status
                runError = s.status == "failed" ? s.error : nil
                if s.status == "waiting" || !model.waiting.isEmpty { await model.refreshApprovals() }
            } catch {
                model.check(error)
                if (error as? GXError)?.isNetwork != true { self.error = error.localizedDescription }
            }
            try? await Task.sleep(for: busy ? .seconds(1.5) : .seconds(10))
        }
    }

    func send(_ text: String) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !sending, let c = model.client else { return }
        sending = true
        error = nil
        heard = nil
        Task {
            defer { sending = false }
            do {
                var id = sessionId
                if id == nil {
                    struct Created: Decodable { let id: ID }
                    let s: Created = try await c.post("/api/agents/\(agent.id)/sessions")
                    id = s.id
                }
                struct Body: Encodable { let text: String; let images: [ImageData]; let attachments: [String]; let interrupt: Bool }
                let _: JSONValue = try await c.post("/api/sessions/\(id!)/messages", Body(text: text, images: [], attachments: [], interrupt: false))
                draft = ""
                lines.append(Line(id: Int.max - lines.count, mine: true, text: text))
                status = "queued"
                if sessionId != id { sessionId = id }
            } catch {
                model.check(error)
                self.error = error.localizedDescription
            }
        }
    }

    func markdown(_ s: String) -> AttributedString {
        guard var a = try? AttributedString(markdown: CJKEmphasis.prepare(s), options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)) else { return AttributedString(s) }
        while let r = a.range(of: CJKEmphasis.marker) { a.removeSubrange(r) }
        return a
    }
}

private struct Heard: Identifiable {
    let text: String
    var id: String { text }
}

/// What the recording said, to send as it is or say again.
struct ConfirmView: View {
    let text: String
    let onSend: () -> Void
    let onRetry: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                Text(text).font(.gx(15)).lineSpacing(3).foregroundStyle(W.text1).padding(.horizontal, 4)
                Button {
                    dismiss()
                    onSend()
                } label: { Label(t("ios.chat.send"), systemImage: "arrow.up.circle") }
                .buttonStyle(.filled(W.ink, words: W.onInk))
                .accessibilityIdentifier("send")
                Button {
                    dismiss()
                    onRetry()
                } label: { Label(t("watch.chat.again"), systemImage: "mic") }
                .buttonStyle(.pill)
            }
        }
    }
}

/// Tool calls waiting for a person; each opens on its own page.
struct ApprovalsView: View {
    @Environment(WatchModel.self) private var model
    @State private var loaded = false

    var body: some View {
        List {
            if model.waiting.isEmpty {
                if loaded {
                    Text(t("watch.approvals.none")).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.text2).listRowBackground(Color.clear)
                } else {
                    ProgressView().listRowBackground(Color.clear)
                }
            }
            ForEach(model.waiting) { a in
                NavigationLink { ApprovalView(a: a) } label: { WaitingRow(a: a) }.raisedRow()
            }
        }
        .navigationTitle(t("nav.approvals"))
        .task {
            await model.refresh()
            loaded = true
        }
        .refreshable { await model.refresh() }
    }
}

/// One request: the question, all of what the call would do, and the two answers under
/// it. They say what they do in words, so neither rests on a colour or a small icon.
struct ApprovalView: View {
    let a: Approval
    @Environment(WatchModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var answering: ApprovalReply?
    @State private var answered = 0
    @State private var error: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                Text(approvalQuestion(a)).font(.gx(17, .semibold, relativeTo: .headline)).foregroundStyle(W.text1).accessibilityAddTraits(.isHeader)
                Text(a.agent.name).font(.gx(13.5, relativeTo: .footnote)).foregroundStyle(W.text2)
                if a.isQuestion {
                    questions
                } else if a.asksPerson {
                    if let reason = a.input["reason"]?.string, !reason.isEmpty { Text(reason).font(.gx(14)).foregroundStyle(W.text1) }
                    Text(t("ios.human.inPanel")).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.text2)
                } else {
                    preview
                }
                if let error { Text(error).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.err) }
                if !a.asksPerson && !a.isQuestion {
                    answer(true).buttonStyle(.filled(W.ink, words: W.onInk)).accessibilityIdentifier("approve")
                }
                answer(false).buttonStyle(.pill).accessibilityIdentifier("deny")
                Text(t(a.isQuestion ? "human.question.until" : "ios.approvals.deniedIn", ["when": Fmt.until(a.expires_at)])).font(.gx(12, relativeTo: .caption2)).foregroundStyle(W.text3)
            }
            .padding(.horizontal, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .navigationTitle(t("nav.approvals"))
        .sensoryFeedback(.success, trigger: answered)
        .sensoryFeedback(.error, trigger: error) { _, now in now != nil }
    }

    /// What the agent asks. One question with one answer is picked here; more are easier
    /// on the phone.
    @ViewBuilder var questions: some View {
        let asked = a.questions
        ForEach(asked, id: \.self) { Text($0.question).font(.gx(14)).foregroundStyle(W.text1) }
        if asked.count == 1, let q = asked.first, !q.multiple {
            ForEach(q.options, id: \.label) { o in
                Button {
                    var d = AnswerDraft()
                    d.pick(o.label, multiple: false)
                    send(.answers([d]))
                } label: {
                    Text(o.label).multilineTextAlignment(.center)
                }
                .buttonStyle(.pill)
                .disabled(answering != nil)
                .accessibilityHint(o.description ?? "")
                if let sub = o.description, !sub.isEmpty {
                    Text(sub).font(.gx(12, relativeTo: .caption2)).foregroundStyle(W.text2).accessibilityHidden(true)
                }
            }
        } else {
            Text(t("ios.question.onPhone")).font(.gx(13, relativeTo: .footnote)).foregroundStyle(W.text2)
        }
    }

    /// The call, none of it cut off: people approve only what they can read.
    @ViewBuilder var preview: some View {
        let code = callCode(a.tool, a.input)
        let fields = code == nil ? callFields(a.input) : []
        if code != nil || !fields.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                if let code { Text(code).font(.mono(13, relativeTo: .footnote)).foregroundStyle(W.text1) }
                ForEach(fields.indices, id: \.self) { i in
                    VStack(alignment: .leading, spacing: 1) {
                        Text(L.tr("approval.field", fields[i].name)).font(.gx(12, relativeTo: .caption2)).foregroundStyle(W.text2)
                        Text(fields[i].value).font(.gx(14)).foregroundStyle(W.text1)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: W.rowRadius).fill(W.raised))
        }
    }

    func answer(_ yes: Bool) -> some View {
        let reply: ApprovalReply = yes ? .approve : .deny
        return Button { send(reply) } label: {
            if answering == reply { ProgressView().frame(width: 18, height: 18) } else { Label(t(yes ? "approval.approve" : a.isQuestion ? "human.question.skip" : "approval.deny"), systemImage: yes ? "checkmark" : "xmark") }
        }
        .disabled(answering != nil)
    }

    func send(_ reply: ApprovalReply) {
        guard let c = model.client, answering == nil else { return }
        answering = reply
        error = nil
        Task {
            defer { answering = nil }
            do {
                try await c.answer(a, reply)
                answered += 1
                let said: String? = switch reply {
                case .answers: "human.question.sent"
                case .approve: "approval.saidYes"
                case .deny: a.isQuestion ? nil : "approval.saidNo"
                }
                if let said { AccessibilityNotification.Announcement(t(said, ["agent": a.agent.name])).post() }
                await model.refresh()
                dismiss()
            } catch {
                model.check(error)
                self.error = error.localizedDescription
            }
        }
    }
}
