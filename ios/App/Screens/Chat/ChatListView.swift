import GXKit
import SwiftUI

/// What the chat list opens: a conversation with an agent, or a chat with people.
enum ChatTarget: Hashable {
    case session(ID)
    case room(ID)
}

/// Agents, team chats and direct chats (design: 13-iphone-chats-people). Each agent
/// has one row: your latest chat with it, or else its latest session.
struct ChatListView: View {
    /// Set on iPad, where the chat opens beside the list.
    var selection: Binding<ChatTarget?>?
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var composing = false
    @State private var opened: ChatTarget?

    var body: some View {
        let org = app.org!
        Remote(id: org.id, every: .seconds(5), load: { try await Self.agentRows(app.api, org: org.id) }) { sessions, reload in
            let q = query
            let agents = sessions.filter { q.isEmpty || ($0.agent + " " + $0.title).localizedCaseInsensitiveContains(q) }
            let matches: (Room) -> Bool = { r in q.isEmpty || (r.title + " " + r.members.map(\.name).joined(separator: " ")).localizedCaseInsensitiveContains(q) }
            let teams = app.rooms.filter { $0.isTeam && matches($0) }
            let direct = app.rooms.filter { !$0.isTeam && ($0.last != nil || selection?.wrappedValue == ChatTarget.room($0.id)) && matches($0) }
            List(selection: selection) {
                if agents.isEmpty && teams.isEmpty && direct.isEmpty {
                    EmptyState(title: t("chat.none"), message: q.isEmpty ? t("chat.pick") : t("common.tryOtherSearch"), systemImage: "bubble.left").gxRow()
                }
                if !agents.isEmpty {
                    Section {
                        ForEach(agents) { s in
                            link(.session(s.id)) { AgentChatRow(s: s) }
                        }
                    } header: { header(t("rooms.agents")) }
                }
                if !teams.isEmpty {
                    Section {
                        ForEach(teams) { r in
                            link(.room(r.id)) { RoomRow(room: r, me: app.me?.id ?? "") }
                        }
                    } header: { header(t("rooms.teams")) }
                }
                if !direct.isEmpty {
                    Section {
                        ForEach(direct) { r in
                            link(.room(r.id)) { RoomRow(room: r, me: app.me?.id ?? "") }
                        }
                    } header: { header(t("rooms.direct")) }
                }
            }
            .listStyle(.plain)
            .refreshable {
                await reload()
                await app.reloadRooms()
                await app.reloadCharacters()
            }
        }
        .gxBackground()
        .task(id: org.id) { await app.reloadCharacters() }
        .searchBar(text: $query, prompt: t("common.search"))
        .navigationTitle(t("chat.conversations"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { composing = true } label: { Image(systemName: "square.and.pencil") }
                    .accessibilityLabel(t("rooms.newTitle"))
                    .accessibilityIdentifier("new-chat")
            }
        }
        .sheet(isPresented: $composing) {
            NewChatView { target in
                Task { await app.reloadRooms() }
                if let selection { selection.wrappedValue = target } else { opened = target }
            }
        }
        .navigationDestination(item: $opened) { target in
            switch target {
            case .session(let id): ConversationView(id: id)
            case .room(let id): RoomView(id: id)
            }
        }
    }

    /// One row per agent. Servers before 0.4.0 ignore `per_agent` and list every
    /// session, newest first, so the first of each agent is kept here too.
    static func agentRows(_ api: GXClient, org: ID) async throws -> [SessionListItem] {
        let all: [SessionListItem] = try await api.get("/api/orgs/\(org)/sessions", query: ["per_agent": "true"])
        var seen = Set<ID>()
        return all.filter { seen.insert($0.agent_id).inserted }
    }

    func header(_ text: String) -> some View {
        SectionLabel(text).padding(.top, 6)
    }

    @ViewBuilder func link<Row: View>(_ target: ChatTarget, @ViewBuilder row: () -> Row) -> some View {
        let selected = selection?.wrappedValue == target
        Group {
            if selection != nil {
                row().tag(target)
            } else {
                switch target {
                case .session(let id): NavigationLink(value: Route.session(id)) { row() }
                case .room(let id): NavigationLink(value: Route.room(id)) { row() }
                }
            }
        }
        .gxRow()
        .listRowBackground(selected ? GX.surface : GX.bg)
    }
}

private struct AgentChatRow: View {
    let s: SessionListItem

    var body: some View {
        HStack(spacing: 12) {
            AgentAvatar(id: s.agent_id, name: s.agent, size: 40, working: s.status == "running")
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(s.agent).font(.gx(16, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                    Spacer()
                    Text(Fmt.clock(s.updated_at)).font(.mono(12)).foregroundStyle(GX.text3)
                }
                HStack(spacing: 7) {
                    StatusDot(color: GX.session(s.status), size: 6)
                    Text(s.title.isEmpty ? t("chat.new") : s.title).font(.gx(14)).foregroundStyle(GX.text2).lineLimit(1)
                }
            }
        }
        .padding(.vertical, 4)
    }
}

/// A team's chat, a group chat or a direct chat in the list.
struct RoomRow: View {
    let room: Room
    let me: ID

    var body: some View {
        let unread = room.unread > 0
        HStack(spacing: 12) {
            RoomAvatar(kind: room.kind, title: room.title, size: 40)
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(room.title).font(.gx(16, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                    Spacer()
                    if let l = room.last {
                        Text(Fmt.clock(l.created_at)).font(.mono(12)).foregroundStyle(unread ? GX.text1 : GX.text3)
                    }
                }
                HStack(spacing: 7) {
                    Text(room.preview(me: me)).font(.gx(14)).foregroundStyle(unread ? GX.text1 : GX.text2).lineLimit(1)
                    Spacer(minLength: 4)
                    if unread { UnreadBadge(count: room.unread) }
                }
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }
}

struct RoomAvatar: View {
    let kind: String
    let title: String
    var size: CGFloat = 32

    var body: some View {
        switch kind {
        case "team", "group":
            Image(systemName: kind == "team" ? "number" : "person.2")
                .font(.system(size: size * 0.4))
                .foregroundStyle(GX.text2)
                .frame(width: size, height: size)
                .background(Circle().fill(GX.raised))
        default:
            Avatar(name: title, size: size)
        }
    }
}

struct UnreadBadge: View {
    let count: Int

    var body: some View {
        Text(count > 99 ? "99+" : "\(count)")
            .font(.mono(11, .semibold))
            .foregroundStyle(GX.onInk)
            .padding(.horizontal, 6)
            .frame(minWidth: 18, minHeight: 18)
            .background(Capsule().fill(GX.ink))
    }
}

/// iPad: the list beside the open chat (design: 11-ipad-chat).
struct ChatSplitView: View {
    @State private var selected: ChatTarget?

    var body: some View {
        HStack(spacing: 0) {
            ChatListView(selection: $selected)
                .frame(width: 320)
            Rectangle().fill(GX.border).frame(width: 1).ignoresSafeArea()
            Group {
                switch selected {
                case .session(let id)?: ConversationView(id: id).id(id)
                case .room(let id)?: RoomView(id: id).id(id)
                case nil:
                    EmptyState(title: t("chat.pick"), systemImage: "bubble.left.and.bubble.right")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .frame(maxWidth: .infinity)
        }
        .background(GX.bg.ignoresSafeArea())
    }
}

/// Start a chat: with an agent (your conversation with it), or with people
/// (design: 57-modal-new-message).
struct NewChatView: View {
    let started: (ChatTarget) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var mode = 0
    @State private var picked: Set<ID> = []
    @State private var name = ""
    @State private var error: String?

    var body: some View {
        SheetStack {
            VStack(spacing: 0) {
                Picker("", selection: $mode) {
                    Text(t("rooms.agent")).tag(0)
                    Text(t("rooms.people")).tag(1)
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                if mode == 0 {
                    agents
                } else {
                    VStack(spacing: 0) {
                        PeoplePicker(picked: $picked)
                        VStack(alignment: .leading, spacing: 6) {
                            if picked.count > 1 {
                                FieldBox(label: t("rooms.groupName"), hint: t("rooms.groupNameHint")) {
                                    TextField(t("rooms.groupNamePlaceholder"), text: $name)
                                }
                            } else {
                                Text(t("rooms.pickHint")).font(.gx(12.5)).foregroundStyle(GX.text3)
                            }
                        }
                        .padding(16)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .overlay(alignment: .top) { Rectangle().fill(GX.border).frame(height: 1) }
                    }
                }
            }
            .background(GX.bg.ignoresSafeArea())
            .navigationTitle(t("rooms.newTitle"))
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                if mode == 1 {
                    ToolbarItem(placement: .confirmationAction) {
                        ActionButton(action: startRoom) {
                            Text(picked.count > 1 ? t("rooms.startGroup") : t("rooms.startDirect")).font(.gx(15, .semibold))
                        }
                        .disabled(picked.isEmpty)
                    }
                }
            }
            .errorAlert($error)
        }
        .presentationDetents([.medium, .large])
    }

    var agents: some View {
        Remote(load: { try await app.api.get("/api/orgs/\(app.org!.id)/agents") as [Agent] }) { agents, _ in
            List {
                if agents.isEmpty { Text(t("chat.noAgents")).font(.gx(14)).foregroundStyle(GX.text2).gxRow() }
                ForEach(agents) { a in
                    ActionButton(action: { try await startAgent(a) }) {
                        HStack(spacing: 12) {
                            AgentAvatar(id: a.id, name: a.name, size: 34)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(a.name).font(.gx(15)).foregroundStyle(GX.text1)
                                Text("\(a.model) · \(a.vms.isEmpty ? t("agents.noVm") : a.vms.map(\.name).joined(separator: ", "))")
                                    .font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                            }
                            Spacer()
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(a.vms.isEmpty)
                    .opacity(a.vms.isEmpty ? 0.4 : 1)
                    .gxRow()
                }
            }
            .listStyle(.plain)
        }
        .gxBackground()
    }

    /// One conversation per agent: reopens yours when there is one.
    func startAgent(_ a: Agent) async throws {
        let past: [SessionListItem] = (try? await app.api.get("/api/orgs/\(app.org!.id)/sessions", query: ["agent": a.id, "limit": "30"])) ?? []
        let id: ID
        if let mine = past.first(where: { $0.kind == "chat" && $0.mine == true && $0.agent_id == a.id }) {
            id = mine.id
        } else {
            let s: Created = try await app.api.post("/api/agents/\(a.id)/sessions")
            id = s.id
        }
        dismiss()
        started(.session(id))
    }

    func startRoom() async throws {
        struct Body: Encodable { let user_ids: [ID]; let name: String }
        let r: Created = try await app.api.post("/api/orgs/\(app.org!.id)/rooms", Body(user_ids: Array(picked), name: name.trimmingCharacters(in: .whitespaces)))
        dismiss()
        started(.room(r.id))
    }
}

/// Members of the organization to pick from, without yourself and `excluding`.
struct PeoplePicker: View {
    @Binding var picked: Set<ID>
    var excluding: Set<ID> = []
    @Environment(AppModel.self) private var app
    @State private var query = ""

    var body: some View {
        Remote(load: { try await app.api.get("/api/orgs/\(app.org!.id)/members") as [Member] }) { members, _ in
            let people = members.filter {
                $0.user_id != app.me?.id && !excluding.contains($0.user_id)
                    && (query.isEmpty || ($0.name + " " + $0.email).localizedCaseInsensitiveContains(query))
            }
            List {
                SearchField(text: $query, placeholder: t("rooms.searchPeople")).listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 8, trailing: 16)).gxRow()
                if people.isEmpty { Text(t("rooms.noPeople")).font(.gx(14)).foregroundStyle(GX.text2).gxRow() }
                ForEach(people) { m in
                    Button {
                        if picked.contains(m.user_id) { picked.remove(m.user_id) } else { picked.insert(m.user_id) }
                    } label: {
                        HStack(spacing: 12) {
                            Avatar(name: m.name, size: 32)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(m.name).font(.gx(15)).foregroundStyle(GX.text1)
                                Text(m.email).font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                            }
                            Spacer()
                            Image(systemName: picked.contains(m.user_id) ? "checkmark.circle.fill" : "circle")
                                .font(.system(size: 20))
                                .foregroundStyle(picked.contains(m.user_id) ? GX.text1 : GX.text3)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .gxRow()
                }
            }
            .listStyle(.plain)
        }
        .gxBackground()
    }
}
