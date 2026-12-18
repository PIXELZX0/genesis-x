import GXKit
import SwiftUI

/// A chat with people: a team's chat, a group chat or a direct chat
/// (design: 14-iphone-team-chat; replies and forwarding: iOS 49). New messages arrive over the organization's chat
/// events, which `AppModel.followRooms` follows.
struct RoomView: View {
    let id: ID
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var room: RoomDetail?
    @State private var messages: [RoomMessage] = []
    @State private var hasMore = false
    @State private var loadError: Error?
    @State private var loadingOlder = false
    @State private var markedRead = 0
    @State private var showInfo = false
    @State private var reply: ReplyTarget?
    @State private var forwarding: ForwardItem?
    @State private var openedSession: String?
    @State private var openedRoom: ID?

    var body: some View {
        Group {
            if let room {
                content(room)
            } else if let loadError {
                ErrorText(loadError).padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ProgressView().tint(GX.text2).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(GX.bg.ignoresSafeArea())
        .inlineTitle()
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 2) {
                    HStack(spacing: 6) {
                        if room?.kind == "team" {
                            Image(systemName: "number").font(.system(size: 13, weight: .medium)).foregroundStyle(GX.text2)
                        }
                        Text(room?.title ?? "").font(.gx(16, .semibold)).foregroundStyle(GX.text1).lineLimit(1)
                    }
                    if let room { Text(Self.kindLine(room)).font(.mono(11)).foregroundStyle(GX.text3) }
                }
            }
            ToolbarItem(placement: .primaryAction) {
                Button { showInfo = true } label: { Image(systemName: "person.2") }
                    .accessibilityLabel(t("rooms.members"))
                    .disabled(room == nil)
            }
        }
        .sheet(isPresented: $showInfo) {
            if let room {
                RoomInfoView(room: room, changed: { Task { await refresh() } }, left: { dismiss() })
            }
        }
        .sheet(item: $forwarding) { item in
            ForwardSheet(item: item) { to in
                switch to {
                case .session(let s): openedSession = s
                case .room(let r): if r != id { openedRoom = r } else { Task { await refresh() } }
                }
            }
        }
        .navigationDestination(item: $openedSession) { ConversationView(id: $0) }
        .navigationDestination(item: $openedRoom) { RoomView(id: $0) }
        .task(id: id) { await refresh() }
        .onChange(of: app.roomVersions[id]) { Task { await refresh() } }
    }

    static func kindLine(_ r: RoomDetail) -> String {
        switch r.kind {
        case "team": return t("rooms.kindTeam", ["n": r.members.count])
        case "group": return t("rooms.kindGroup", ["n": r.members.count])
        default: return t("rooms.kindDirect")
        }
    }

    @ViewBuilder func content(_ room: RoomDetail) -> some View {
        let me = app.me?.id
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if hasMore {
                            Button {
                                Task { await loadOlder() }
                            } label: {
                                if loadingOlder { ProgressView().controlSize(.small).tint(GX.text3) } else { Text(t("rooms.older")) }
                            }
                            .font(.gx(13)).foregroundStyle(GX.text2)
                            .frame(maxWidth: .infinity).padding(.bottom, 12)
                        }
                        if messages.isEmpty {
                            Text(room.isTeam ? t("rooms.teamEmptyBody", ["team": room.title]) : t("rooms.emptyBody"))
                                .font(.gx(14)).foregroundStyle(GX.text3).multilineTextAlignment(.center)
                                .frame(maxWidth: .infinity).padding(.vertical, 40).padding(.horizontal, 24)
                        }
                        ForEach(Array(messages.enumerated()), id: \.element.id) { i, m in
                            let prev = i > 0 ? messages[i - 1] : nil
                            if prev == nil || !Self.sameDay(prev!.created_at, m.created_at) {
                                DayRule(iso: m.created_at).padding(.vertical, 10)
                            }
                            RoomMessageRow(message: m, mine: m.user_id != nil && m.user_id == me, showsHeader: Self.startsGroup(prev, m))
                                .contextMenu { menu(m, mine: m.user_id != nil && m.user_id == me) }
                                .padding(.top, Self.startsGroup(prev, m) ? 10 : 3)
                                .id(m.id)
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 14)
                    .frame(maxWidth: 780)
                    .frame(maxWidth: .infinity)
                }
                .defaultScrollAnchor(.bottom)
                .scrollDismissesKeyboard(.interactively)
                .onChange(of: messages.last?.id) { _, last in
                    if let last { withAnimation { proxy.scrollTo(last, anchor: .bottom) } }
                }
            }
            RoomComposer(room: room, reply: $reply) { sent in
                merge([sent])
            }
        }
    }

    /// A long press on a message: Reply, Forward, Copy.
    @ViewBuilder func menu(_ m: RoomMessage, mine: Bool) -> some View {
        let who = mine ? (app.me?.name ?? t("rooms.you")) : (m.agent ?? m.user ?? t("rooms.formerMember"))
        let text = m.body.isEmpty ? (m.forwarded?.text ?? "") : m.body
        Button(t("chat.reply"), systemImage: "arrowshape.turn.up.left") { reply = ReplyTarget(id: m.id, who: who, text: text) }
        Button(t("chat.forward"), systemImage: "arrowshape.turn.up.right") { forwarding = ForwardItem(source: .roomMessage(m.id), who: who, text: text) }
        if !text.isEmpty { Button(t("common.copy"), systemImage: "doc.on.doc") { Clipboard.copy(text) } }
    }

    /// A new author, or the same one after five minutes, starts a group with a header.
    static func startsGroup(_ prev: RoomMessage?, _ m: RoomMessage) -> Bool {
        guard let prev, prev.user_id == m.user_id, sameDay(prev.created_at, m.created_at),
              let a = Fmt.date(prev.created_at), let b = Fmt.date(m.created_at) else { return true }
        return b.timeIntervalSince(a) > 300
    }

    static func sameDay(_ a: String, _ b: String) -> Bool {
        guard let x = Fmt.date(a), let y = Fmt.date(b) else { return true }
        return Calendar.current.isDate(x, inSameDayAs: y)
    }

    /// The newest page, merged with what is already shown; then marks it read.
    func refresh() async {
        do {
            let d: RoomDetail = try await app.api.get("/api/rooms/\(id)")
            if room == nil { hasMore = d.has_more }
            room = d
            merge(d.messages)
            loadError = nil
            await markRead()
        } catch is CancellationError {
        } catch {
            app.check(error)
            if room == nil { loadError = error }
        }
    }

    func loadOlder() async {
        guard let first = messages.first, !loadingOlder else { return }
        loadingOlder = true
        defer { loadingOlder = false }
        if let d: RoomDetail = try? await app.api.get("/api/rooms/\(id)", query: ["before": String(first.id)]) {
            hasMore = d.has_more
            merge(d.messages)
        }
    }

    func merge(_ new: [RoomMessage]) {
        var byId = Dictionary(messages.map { ($0.id, $0) }, uniquingKeysWith: { _, b in b })
        for m in new { byId[m.id] = m }
        messages = byId.values.sorted { $0.id < $1.id }
    }

    func markRead() async {
        guard let last = messages.last?.id, last > max(markedRead, room?.last_read_id ?? 0) else { return }
        markedRead = last
        struct Body: Encodable { let upto: Int }
        _ = try? await app.api.post("/api/rooms/\(id)/read", Body(upto: last)) as JSONValue
        await app.reloadRooms()
    }
}

private struct DayRule: View {
    let iso: String

    var body: some View {
        HStack(spacing: 10) {
            Rectangle().fill(GX.border).frame(height: 1)
            Text(label).font(.mono(11)).foregroundStyle(GX.text3).fixedSize()
            Rectangle().fill(GX.border).frame(height: 1)
        }
    }

    var label: String {
        guard let d = Fmt.date(iso) else { return "" }
        if Calendar.current.isDateInToday(d) { return t("rooms.today") }
        let f = DateFormatter()
        f.locale = L.locale
        f.setLocalizedDateFormatFromTemplate("EEEMMMd")
        return f.string(from: d)
    }
}

private struct RoomMessageRow: View {
    let message: RoomMessage
    let mine: Bool
    let showsHeader: Bool

    /// The message it answers, and a message it forwards.
    @ViewBuilder func extras(onInk: Bool) -> some View {
        if let r = message.reply_to {
            QuoteView(who: r.who ?? t("rooms.formerMember"), text: r.body ?? t("chat.replyGone"), onInk: onInk)
        }
        if let f = message.forwarded {
            ForwardedView(from: f.from, text: f.text, onInk: onInk)
        }
    }

    var body: some View {
        if mine {
            VStack(alignment: .trailing, spacing: 4) {
                HStack {
                    Spacer(minLength: 56)
                    VStack(alignment: .leading, spacing: 8) {
                        extras(onInk: true)
                        if !message.body.isEmpty { Text(message.body).font(.gx(15)).foregroundStyle(GX.onInk).textSelection(.enabled) }
                    }
                        .padding(.horizontal, 13).padding(.vertical, 9)
                        .background(RoundedRectangle(cornerRadius: 14).fill(GX.ink))
                }
                if showsHeader { Text(Fmt.clock(message.created_at)).font(.mono(11)).foregroundStyle(GX.text3) }
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
        } else {
            let who = message.agent ?? message.user ?? t("rooms.formerMember")
            HStack(alignment: .top, spacing: 10) {
                if showsHeader {
                    if let agent = message.agent_id { AgentAvatar(id: agent, name: who, size: 30) } else { Avatar(name: who, size: 30) }
                } else { Color.clear.frame(width: 30, height: 1) }
                VStack(alignment: .leading, spacing: 4) {
                    if showsHeader {
                        HStack(spacing: 8) {
                            Text(who).font(.gx(13.5, .medium)).foregroundStyle(message.user == nil && message.agent == nil ? GX.text3 : GX.text1)
                            Text(Fmt.clock(message.created_at)).font(.mono(11)).foregroundStyle(GX.text3)
                        }
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        extras(onInk: false)
                        // Agents reply in Markdown; people's messages show as written.
                        if message.body.isEmpty {
                            EmptyView()
                        } else if message.agent_id != nil {
                            MarkdownText(text: message.body)
                        } else {
                            Text(message.body).font(.gx(15)).foregroundStyle(GX.text1).textSelection(.enabled)
                        }
                    }
                        .padding(.horizontal, 13).padding(.vertical, 9)
                        .background(RoundedRectangle(cornerRadius: 14).fill(GX.surface))
                        .overlay(RoundedRectangle(cornerRadius: 14).stroke(GX.border, lineWidth: 1))
                }
                Spacer(minLength: 40)
            }
        }
    }
}

private struct RoomComposer: View {
    let room: RoomDetail
    @Binding var reply: ReplyTarget?
    let sent: (RoomMessage) -> Void
    @Environment(AppModel.self) private var app
    @State private var text = ""
    @State private var sending = false
    @State private var error: String?
    @State private var dictation = Dictation()
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            DictationStatus(dictation: dictation)
            if let r = reply {
                ReplyBar(target: r) { reply = nil }
            }
            HStack(alignment: .bottom, spacing: 8) {
                TextField(room.isTeam ? t("rooms.messageTeam", ["name": room.title]) : t("chat.message", ["name": room.title]), text: $text, axis: .vertical)
                    .font(.gx(15))
                    .foregroundStyle(GX.text1)
                    .tint(GX.text1)
                    .lineLimit(1...6)
                    .focused($focused)
                    .padding(.vertical, 8)
                    .padding(.leading, 8)
                    .accessibilityIdentifier("room-composer")
                    #if os(macOS)
                    .onSubmit { if canSend { send() } }
                    #endif
                MicButton(dictation: dictation) { text = LiveDictation.join(text, $0) }
                Button(action: send) {
                    Group {
                        if sending { ProgressView().controlSize(.small).tint(GX.onInk) } else { Image(systemName: "arrow.up").font(.system(size: 15, weight: .semibold)) }
                    }
                    .foregroundStyle(GX.onInk)
                    .frame(width: 32, height: 32)
                    .background(Circle().fill(GX.ink.opacity(canSend ? 1 : 0.4)))
                }
                .disabled(!canSend)
                .accessibilityLabel(t("ios.chat.send"))
            }
            .padding(.leading, 6)
            .padding(.trailing, 5)
            .padding(.vertical, 3)
            .background(RoundedRectangle(cornerRadius: 20).fill(GX.surface))
            .overlay(RoundedRectangle(cornerRadius: 20).stroke(GX.border, lineWidth: 1))
            if let error = error ?? dictation.error { ErrorText(error).padding(.horizontal, 8) }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(GX.bg)
        .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
        .onChange(of: reply) { _, r in if r != nil { focused = true } }
    }

    var canSend: Bool { !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !sending }

    func send() {
        guard canSend else { return }
        sending = true
        error = nil
        let body = text
        let replyTo = reply?.id
        Task {
            defer { sending = false }
            struct Body: Encodable { let body: String; let reply_to: Int? }
            do {
                let m: RoomMessage = try await app.api.post("/api/rooms/\(room.id)/messages", Body(body: body, reply_to: replyTo))
                text = ""
                reply = nil
                sent(m)
            } catch {
                app.check(error)
                self.error = error.localizedDescription
            }
        }
    }
}

/// Who is in a chat; a group can be renamed, joined by more people, or left.
private struct RoomInfoView: View {
    let room: RoomDetail
    let changed: () -> Void
    let left: () -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var renaming = false
    @State private var newName = ""
    @State private var adding = false

    var body: some View {
        SheetStack {
            List {
                if room.isTeam {
                    Text(t("rooms.teamNote", ["team": room.title])).font(.gx(13)).foregroundStyle(GX.text2).listRowBackground(GX.surface)
                }
                Section {
                    ForEach(room.members) { m in
                        HStack(spacing: 12) {
                            Avatar(name: m.name, size: 30)
                            Text(m.name).font(.gx(15)).foregroundStyle(GX.text1)
                            if m.user_id == app.me?.id { Text("(\(t("rooms.you")))").font(.gx(13)).foregroundStyle(GX.text3) }
                            Spacer()
                            if !m.role.isEmpty { TagView(L.tr("role", m.role)) }
                        }
                    }
                } header: { SectionLabel(t("rooms.members")) }
                .listRowBackground(GX.surface)
                if room.kind == "group" {
                    Section {
                        Button { adding = true } label: { Label(t("rooms.addPeople"), systemImage: "person.badge.plus") }
                        Button {
                            newName = room.name
                            renaming = true
                        } label: { Label(t("rooms.rename"), systemImage: "pencil") }
                        ActionButton(role: .destructive, confirm: t("rooms.leaveConfirm"), action: {
                            let _: JSONValue = try await app.api.delete("/api/rooms/\(room.id)/members/me")
                            await app.reloadRooms()
                            dismiss()
                            left()
                        }) { Label(t("rooms.leave"), systemImage: "rectangle.portrait.and.arrow.right") }
                    }
                    .listRowBackground(GX.surface)
                }
            }
            .groupedList()
            .gxBackground()
            .navigationTitle(room.title)
            .inlineTitle()
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { dismiss() } } }
            .alert(t("rooms.rename"), isPresented: $renaming) {
                TextField(t("rooms.groupNamePlaceholder"), text: $newName)
                Button(t("common.cancel"), role: .cancel) {}
                Button(t("common.save")) {
                    Task {
                        struct Body: Encodable { let name: String }
                        _ = try? await app.api.patch("/api/rooms/\(room.id)", Body(name: newName)) as JSONValue
                        await app.reloadRooms()
                        changed()
                    }
                }
            } message: { Text(t("rooms.renamePrompt")) }
            .sheet(isPresented: $adding) { AddPeopleView(room: room, changed: changed) }
        }
        .presentationDetents([.medium, .large])
    }
}

private struct AddPeopleView: View {
    let room: RoomDetail
    let changed: () -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var picked: Set<ID> = []

    var body: some View {
        SheetStack {
            PeoplePicker(picked: $picked, excluding: Set(room.members.map(\.user_id)))
                .navigationTitle(t("rooms.addPeople"))
                .inlineTitle()
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: {
                            struct Body: Encodable { let user_ids: [ID] }
                            let _: JSONValue = try await app.api.post("/api/rooms/\(room.id)/members", Body(user_ids: Array(picked)))
                            changed()
                            dismiss()
                        }) { Text(t("rooms.addPeople")).font(.gx(15, .semibold)) }
                        .disabled(picked.isEmpty)
                    }
                }
        }
    }
}
