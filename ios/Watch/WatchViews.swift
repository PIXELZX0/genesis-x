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
                Image(systemName: "iphone").font(.system(size: 26)).foregroundStyle(W.text2)
                Text(t("watch.link.title")).font(.gx(15, .semibold, relativeTo: .headline)).foregroundStyle(W.text1)
                Text(t("watch.link.body")).font(.gx(12.5, relativeTo: .footnote)).foregroundStyle(W.text2)
                if let e = model.linkError { Text(e).font(.gx(12.5, relativeTo: .footnote)).foregroundStyle(W.err) }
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

/// Agents, and approvals waiting for a decision.
struct HomeView: View {
    @Environment(WatchModel.self) private var model
    @State private var agents: [Agent]?
    @State private var error: String?

    var body: some View {
        List {
            if model.pendingApprovals > 0 {
                NavigationLink {
                    ApprovalsView()
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "checkmark.shield").foregroundStyle(W.warn)
                        Text(t("nav.approvals")).font(.gx(15)).foregroundStyle(W.text1)
                        Spacer()
                        Text("\(model.pendingApprovals)").font(.mono(15)).foregroundStyle(W.warn)
                    }
                }
                .raisedRow()
            }
            Section {
                if let agents {
                    if agents.isEmpty { Text(t("watch.noAgents")).font(.gx(12.5, relativeTo: .footnote)).foregroundStyle(W.text2).listRowBackground(Color.clear) }
                    ForEach(agents) { a in
                        NavigationLink {
                            AgentChatView(agent: a)
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(a.name).font(.gx(15, .semibold, relativeTo: .headline)).foregroundStyle(W.text1).lineLimit(1)
                                if !a.description.isEmpty { Text(a.description).font(.gx(12, relativeTo: .caption2)).foregroundStyle(W.text3).lineLimit(2) }
                            }
                        }
                        .raisedRow()
                    }
                } else if let error {
                    Text(error).font(.gx(12.5, relativeTo: .footnote)).foregroundStyle(W.err).listRowBackground(Color.clear)
                } else {
                    ProgressView().listRowBackground(Color.clear)
                }
            } header: {
                Text(model.link?.label ?? t("nav.agents")).font(.gx(12, .medium, relativeTo: .caption)).foregroundStyle(W.text2).textCase(nil)
            }
        }
        .navigationTitle("Genesis X")
        .task { await load() }
        .refreshable { await load() }
    }

    func load() async {
        guard let c = model.client, let org = model.org else { return }
        do {
            agents = try await c.get("/api/orgs/\(org)/agents")
            error = nil
        } catch {
            model.check(error)
            self.error = error.localizedDescription
        }
        await model.refresh()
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
                    Text(t("watch.chat.empty", ["name": agent.name])).font(.gx(12.5, relativeTo: .footnote)).foregroundStyle(W.text2)
                        .listRowBackground(Color.clear)
                }
                ForEach(lines.suffix(30)) { l in
                    Text(markdown(l.text))
                        .font(.gx(13, relativeTo: .footnote))
                        .lineSpacing(2)
                        .foregroundStyle(l.mine ? W.text2 : W.text1)
                        .frame(maxWidth: .infinity, alignment: l.mine ? .trailing : .leading)
                        .multilineTextAlignment(l.mine ? .trailing : .leading)
                        .listRowBackground(RoundedRectangle(cornerRadius: 10).fill(l.mine ? W.raised : Color.clear))
                        .id(l.id)
                }
                if busy {
                    HStack(spacing: 6) {
                        ProgressView().frame(width: 14, height: 14)
                        Text(t("watch.chat.working", ["name": agent.name])).font(.gx(11.5, relativeTo: .caption2)).foregroundStyle(W.text3)
                    }
                    .listRowBackground(Color.clear)
                    .id("busy")
                }
                if let runError { Text(runError).font(.gx(11.5, relativeTo: .caption2)).foregroundStyle(W.err).listRowBackground(Color.clear) }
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
                .frame(minHeight: 38)
                .overlay(Capsule().stroke(W.borderStrong, lineWidth: 1))
                .onSubmit { send(draft) }
                .disabled(sending)
            if sending { ProgressView() }
            if let e = error ?? recorder.error { Text(e).font(.gx(11.5, relativeTo: .caption2)).foregroundStyle(W.err) }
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
                .buttonStyle(.filled(W.run))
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

/// Tool calls waiting for a person: approve or deny from the wrist.
struct ApprovalsView: View {
    @Environment(WatchModel.self) private var model
    @State private var items: [Approval]?
    @State private var error: String?

    var body: some View {
        List {
            if let items {
                if items.isEmpty { Text(t("watch.approvals.none")).font(.gx(12.5, relativeTo: .footnote)).foregroundStyle(W.text2).listRowBackground(Color.clear) }
                ForEach(items) { a in
                    VStack(alignment: .leading, spacing: 3) {
                        Text(a.agent.name).font(.gx(15, .semibold, relativeTo: .headline)).foregroundStyle(W.text1)
                        Text(a.tool).font(.mono(12, relativeTo: .caption)).foregroundStyle(W.text2)
                        if let what = summary(a) { Text(what).font(.mono(11, relativeTo: .caption2)).foregroundStyle(W.text3).lineLimit(4) }
                        HStack(spacing: 6) {
                            if !a.asksPerson {
                                Button { decide(a, true) } label: { Image(systemName: "checkmark").font(.system(size: 16, weight: .semibold)).foregroundStyle(W.ok) }
                                    .buttonStyle(.filled(W.ok.opacity(0.18), height: 34))
                                    .accessibilityLabel(t("approval.approve"))
                            }
                            Button { decide(a, false) } label: { Image(systemName: "xmark").font(.system(size: 16, weight: .semibold)).foregroundStyle(W.err) }
                                .buttonStyle(.filled(W.err.opacity(0.18), height: 34))
                                .accessibilityLabel(t("approval.deny"))
                        }
                        .padding(.top, 5)
                    }
                    .padding(.vertical, 4)
                    .raisedRow()
                }
            } else if let error {
                Text(error).font(.gx(12.5, relativeTo: .footnote)).foregroundStyle(W.err).listRowBackground(Color.clear)
            } else {
                ProgressView().listRowBackground(Color.clear)
            }
        }
        .navigationTitle(t("nav.approvals"))
        .task { await load() }
    }

    /// The part of the call a person decides on: the command, path, URL or recipients.
    func summary(_ a: Approval) -> String? {
        for k in ["command", "path", "url", "to", "action", "line", "name"] {
            if let s = a.input[k]?.string, !s.isEmpty { return s }
        }
        return nil
    }

    func load() async {
        guard let c = model.client, let org = model.org else { return }
        do {
            let all: [Approval] = try await c.get("/api/orgs/\(org)/approvals")
            items = all.filter { $0.status == "pending" && $0.can_decide }
            model.pendingApprovals = items?.count ?? 0
        } catch {
            model.check(error)
            self.error = error.localizedDescription
        }
    }

    func decide(_ a: Approval, _ approve: Bool) {
        guard let c = model.client else { return }
        Task {
            do {
                struct Body: Encodable { let approve: Bool; let note: String? }
                let _: JSONValue = try await c.post("/api/approvals/\(a.id)", Body(approve: approve, note: nil))
                await load()
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}
