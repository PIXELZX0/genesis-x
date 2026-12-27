import GXKit
import SwiftUI

/// A quoted message: who wrote it and how it starts, behind a bar on the left
/// (design: web 102 and 104). On a person's bubble it is drawn dark on light.
struct QuoteView: View {
    let who: String
    let text: String
    var onInk = false

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(who).font(.gx(12, .semibold)).foregroundStyle(onInk ? Color(hex: 0x404040) : GX.text2).lineLimit(1)
            Text(text).font(.gx(13)).foregroundStyle(onInk ? Color(hex: 0x525252) : GX.text3).lineLimit(2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10).padding(.vertical, 6)
        .background(RoundedRectangle(cornerRadius: 4).fill(onInk ? Color(hex: 0xE9E9E9) : Color(hex: 0x141414)))
        .overlay(alignment: .leading) { Rectangle().fill(onInk ? Color(hex: 0xA3A3A3) : GX.borderStrong).frame(width: 2) }
        .clipShape(RoundedRectangle(cornerRadius: 4))
    }
}

/// A message forwarded from elsewhere: who wrote it, then all of it.
struct ForwardedView: View {
    let from: String
    let text: String
    var onInk = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label(t("chat.forwardedFrom", ["name": from]), systemImage: "arrowshape.turn.up.right")
                .font(.mono(11)).foregroundStyle(onInk ? Color(hex: 0x525252) : GX.text3)
            Text(text).font(.gx(15)).foregroundStyle(onInk ? GX.onInk : GX.text2).textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.leading, 10).padding(.vertical, 4)
        .overlay(alignment: .leading) { Rectangle().fill(onInk ? Color(hex: 0xA3A3A3) : GX.borderStrong).frame(width: 2) }
    }
}

/// The reply quotes and forwarded messages in front of a message.
struct FramingViews: View {
    let framing: [Framing]
    var onInk = false

    var body: some View {
        ForEach(Array(framing.enumerated()), id: \.offset) { _, f in
            switch f {
            case .reply(_, let from, let text): QuoteView(who: from, text: text, onInk: onInk)
            case .forwarded(let from, _, let text): ForwardedView(from: from, text: text, onInk: onInk)
            }
        }
    }
}

/// The message a reply answers: its id, who wrote it, and how it starts.
struct ReplyTarget: Equatable {
    let id: Int
    let who: String
    let text: String
}

/// Above the message box while replying (design: iOS 46, 49).
struct ReplyBar: View {
    let target: ReplyTarget
    let cancel: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "arrowshape.turn.up.left").font(.system(size: 13)).foregroundStyle(GX.text2)
            VStack(alignment: .leading, spacing: 1) {
                Text(t("chat.replyingTo", ["name": target.who])).font(.gx(12.5, .medium)).foregroundStyle(GX.text2).lineLimit(1)
                Text(target.text).font(.gx(12.5)).foregroundStyle(GX.text3).lineLimit(1)
            }
            Spacer(minLength: 4)
            Button(action: cancel) { Image(systemName: "xmark").font(.system(size: 13, weight: .medium)).foregroundStyle(GX.text2).frame(width: 40, height: 40).contentShape(Rectangle()) }
                .buttonStyle(.plain)
                .accessibilityLabel(t("common.cancel"))
        }
        .padding(.vertical, 6).padding(.leading, 10).padding(.trailing, 4)
        .background(RoundedRectangle(cornerRadius: 8).fill(GX.surface))
        .overlay(alignment: .leading) { Rectangle().fill(GX.borderStrong).frame(width: 2) }
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .accessibilityIdentifier("reply-bar")
    }
}

/// Typing / lists the commands above the message box (design: iOS 47).
struct ChatCommandMenu: View {
    let commands: [ChatCommand]
    let run: (ChatCommand) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(t("chat.commands").uppercased()).font(.mono(11)).tracking(0.6).foregroundStyle(GX.text3).padding(.horizontal, 4)
            ForEach(commands, id: \.self) { c in
                Button { run(c) } label: {
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(c.rawValue).font(.mono(14)).foregroundStyle(GX.text1)
                            Text(t(c.hint)).font(.gx(13)).foregroundStyle(GX.text2).multilineTextAlignment(.leading)
                        }
                        Spacer(minLength: 4)
                        Image(systemName: "return").font(.system(size: 13)).foregroundStyle(GX.text3)
                    }
                    .padding(.vertical, 9).padding(.horizontal, 12)
                    .background(RoundedRectangle(cornerRadius: 8).fill(GX.raised))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("command-\(c.rawValue.dropFirst())")
            }
        }
        .padding(8)
        .background(RoundedRectangle(cornerRadius: 12).fill(GX.surface))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.border, lineWidth: 1))
    }
}

/// A message to forward: from a conversation with an agent, or from a chat.
struct ForwardItem: Identifiable {
    enum Source: Hashable {
        case message(Int)
        case roomMessage(Int)
    }

    let source: Source
    let who: String
    let text: String
    var id: Source { source }
}

/// Where a forwarded message went, to open it.
enum ForwardDestination {
    case session(ID)
    case room(ID)
}

/// Forward: pick an agent (your conversation with it) or a chat, add a note, send
/// (design: iOS 48).
struct ForwardSheet: View {
    let item: ForwardItem
    let sent: (ForwardDestination) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var agents: [Agent] = []
    @State private var query = ""
    @State private var picked: Target?
    @State private var note = ""
    @State private var sending = false
    @State private var error: String?

    enum Target: Hashable {
        case agent(ID)
        case room(ID)
    }

    var body: some View {
        SheetStack {
            List {
                Section {
                    QuoteView(who: item.who, text: item.text)
                        .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 4, trailing: 16))
                }
                .listRowBackground(Color.clear)
                let q = query.trimmingCharacters(in: .whitespaces).lowercased()
                let shownAgents = agents.filter { !$0.vms.isEmpty && (q.isEmpty || $0.name.lowercased().contains(q)) }
                let shownRooms = app.rooms.filter { q.isEmpty || $0.title.lowercased().contains(q) }
                if !shownAgents.isEmpty {
                    Section {
                        ForEach(shownAgents) { a in
                            row(.agent(a.id), name: a.name, sub: t("forward.yourConversation")) {
                                CharacterView(character: a.character, color: a.character_color, size: 32)
                            }
                        }
                    } header: { SectionLabel(t("rooms.agents")) }
                    .listRowBackground(GX.surface)
                }
                if !shownRooms.isEmpty {
                    Section {
                        ForEach(shownRooms) { r in
                            row(.room(r.id), name: r.title, sub: Self.kind(r)) {
                                Group {
                                    if r.kind == "direct" { Text(String(r.title.prefix(1)).uppercased()).font(.gx(13, .medium)).foregroundStyle(GX.text1) }
                                    else { Image(systemName: r.isTeam ? "number" : "person.2").font(.system(size: 13)).foregroundStyle(GX.text2) }
                                }
                                .frame(width: 32, height: 32)
                                .background(Circle().fill(GX.border))
                            }
                        }
                    } header: { SectionLabel(t("forward.chats")) }
                    .listRowBackground(GX.surface)
                }
                Section {
                    TextField(t("forward.commentPlaceholder"), text: $note, axis: .vertical)
                        .lineLimit(1...4)
                        .accessibilityIdentifier("forward-note")
                } header: { SectionLabel(t("forward.comment")) } footer: {
                    if case .agent(_)? = picked { Text(t("forward.agentHint")).font(.gx(12)).foregroundStyle(GX.text3) }
                }
                .listRowBackground(GX.surface)
                if let error { Section { ErrorText(error) }.listRowBackground(Color.clear) }
            }
            .groupedList()
            .searchable(text: $query, prompt: t("forward.search"))
            .gxBackground()
            .navigationTitle(t("forward.title"))
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if sending { ProgressView().controlSize(.small) } else {
                        Button(t("forward.send")) { send() }.disabled(picked == nil).accessibilityIdentifier("forward-send")
                    }
                }
            }
            .task {
                agents = (try? await app.api.get("/api/orgs/\(app.screenOrg.id)/agents") as [Agent]) ?? []
                await app.reloadRooms()
            }
        }
    }

    @ViewBuilder func row<Avatar: View>(_ target: Target, name: String, sub: String, @ViewBuilder avatar: () -> Avatar) -> some View {
        Button { picked = picked == target ? nil : target } label: {
            HStack(spacing: 12) {
                avatar()
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).font(.gx(15)).foregroundStyle(GX.text1).lineLimit(1)
                    Text(sub).font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                }
                Spacer(minLength: 4)
                Image(systemName: picked == target ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 20)).foregroundStyle(picked == target ? GX.text1 : GX.borderStrong)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("forward-to-\(name)")
    }

    static func kind(_ r: Room) -> String {
        switch r.kind {
        case "team": return t("rooms.kindTeam", ["n": r.members.count])
        case "group": return t("rooms.kindGroup", ["n": r.members.count])
        default: return t("rooms.kindDirect")
        }
    }

    func send() {
        guard let picked else { return }
        sending = true
        error = nil
        struct Body: Encodable { let message: Int?; let room_message: Int?; let to_agent: ID?; let to_room: ID?; let comment: String }
        struct Answer: Decodable { let session: ID?; let room: ID? }
        var message: Int?, roomMessage: Int?, toAgent: ID?, toRoom: ID?
        switch item.source {
        case .message(let id): message = id
        case .roomMessage(let id): roomMessage = id
        }
        switch picked {
        case .agent(let id): toAgent = id
        case .room(let id): toRoom = id
        }
        let body = Body(message: message, room_message: roomMessage, to_agent: toAgent, to_room: toRoom, comment: note.trimmingCharacters(in: .whitespacesAndNewlines))
        Task {
            defer { sending = false }
            do {
                let r: Answer = try await app.api.post("/api/forward", body)
                dismiss()
                if let s = r.session { sent(.session(s)) } else if let room = r.room { sent(.room(room)) }
            } catch {
                app.check(error)
                self.error = error.localizedDescription
            }
        }
    }
}
