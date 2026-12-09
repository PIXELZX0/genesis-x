import GXKit
import SwiftUI

/// Conversations across the organization (design: 04-iphone-chats).
struct ChatListView: View {
    /// Set on iPad, where the conversation opens beside the list.
    var selection: Binding<String?>?
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var picking = false
    @State private var opened: String?

    var body: some View {
        let org = app.org!
        Remote(id: org.id, every: .seconds(5), load: { try await app.api.get("/api/orgs/\(org.id)/sessions") as [SessionListItem] }) { list, reload in
            let items = list.filter { query.isEmpty || ($0.agent + $0.title).localizedCaseInsensitiveContains(query) }
            List(selection: selection) {
                if items.isEmpty {
                    EmptyState(title: t("chat.none"), message: list.isEmpty ? t("chat.pick") : t("common.tryOtherSearch"), systemImage: "bubble.left").gxRow()
                }
                ForEach(items) { s in
                    row(s)
                        .gxRow()
                        .listRowBackground(selection?.wrappedValue == s.id ? GX.surface : GX.bg)
                }
            }
            .listStyle(.plain)
            .refreshable { await reload() }
        }
        .gxBackground()
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: t("common.search"))
        .navigationTitle(t("chat.conversations"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { picking = true } label: { Image(systemName: "square.and.pencil") }
                    .accessibilityLabel(t("chat.new"))
                    .accessibilityIdentifier("new-chat")
            }
        }
        .sheet(isPresented: $picking) {
            PickAgentView { id in
                if let selection { selection.wrappedValue = id } else { opened = id }
            }
        }
        .navigationDestination(item: $opened) { ConversationView(id: $0) }
    }

    @ViewBuilder func row(_ s: SessionListItem) -> some View {
        let content = HStack(spacing: 12) {
            Avatar(name: s.agent, size: 40)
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
        if selection != nil {
            content.tag(s.id)
        } else {
            NavigationLink(value: Route.session(s.id)) { content }
        }
    }
}

/// iPad: the list beside the open conversation (design: 11-ipad-chat).
struct ChatSplitView: View {
    @State private var selected: String?

    var body: some View {
        HStack(spacing: 0) {
            ChatListView(selection: $selected)
                .frame(width: 320)
            Rectangle().fill(GX.border).frame(width: 1).ignoresSafeArea()
            Group {
                if let selected {
                    ConversationView(id: selected).id(selected)
                } else {
                    EmptyState(title: t("chat.pick"), systemImage: "bubble.left.and.bubble.right")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .frame(maxWidth: .infinity)
        }
        .background(GX.bg.ignoresSafeArea())
    }
}

/// Start a conversation with an agent that has a computer.
struct PickAgentView: View {
    let started: (String) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Remote(load: { try await app.api.get("/api/orgs/\(app.org!.id)/agents") as [Agent] }) { agents, _ in
                List {
                    if agents.isEmpty { Text(t("chat.noAgents")).font(.gx(14)).foregroundStyle(GX.text2).gxRow() }
                    ForEach(agents) { a in
                        ActionButton(action: {
                            let s: Created = try await app.api.post("/api/agents/\(a.id)/sessions")
                            dismiss()
                            started(s.id)
                        }) {
                            HStack(spacing: 12) {
                                Avatar(name: a.name, size: 32)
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
            .navigationTitle(t("chat.new"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
            }
            .safeAreaInset(edge: .top) {
                Text(t("chat.chooseAgent")).font(.gx(13)).foregroundStyle(GX.text2).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 20).padding(.vertical, 6)
            }
        }
        .presentationDetents([.medium, .large])
    }
}
