import GXKit
import SwiftUI

/// Tabs on iPhone and in narrow iPad windows; a sidebar on iPad.
struct MainView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.isWide) private var wide
    @Environment(\.openURL) private var openURL
    @State private var linked: Linked?

    var body: some View {
        Group {
            if wide {
                SplitMain()
            } else {
                TabMain()
            }
        }
        .task(id: app.orgId) { await app.pollApprovals() }
        .task(id: app.orgId) { await app.followRooms() }
        .onOpenURL { url in Task { await open(url) } }
        .sheet(item: $linked) { l in
            NavigationStack {
                RouteView(route: l.route)
                    .withRoutes()
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) { Button(t("common.close")) { linked = nil } }
                    }
            }
        }
    }

    /// What a widget opened, shown over whatever was on screen.
    struct Linked: Identifiable {
        let id = UUID()
        let route: Route
    }

    /// Opens a genesisx:// link from a widget (Shared/Widgets/DeepLink.swift).
    @MainActor private func open(_ url: URL) async {
        guard let link = DeepLink(url) else { return }
        switch link {
        case .web(let u): openURL(u)
        case .approvals: linked = Linked(route: .section(.approvals))
        case .widgets: linked = Linked(route: .section(.widgets))
        case .widget(let id): linked = Linked(route: .widget(id))
        case .chat(let id): linked = Linked(route: .session(id))
        case .ask(let agent):
            // A new chat with the agent.
            if let s: Created = try? await app.api.post("/api/agents/\(agent)/sessions") {
                linked = Linked(route: .session(s.id))
            }
        }
    }
}

/// The web panel of the server the app is signed in to: organization and server
/// settings live there, not in the app.
extension AppModel {
    var webPanel: URL? { current?.url }
}

private struct TabMain: View {
    enum Tab: Hashable { case overview, chat, agents, approvals, more }

    @Environment(AppModel.self) private var app
    @State private var tab: Tab = .overview

    var body: some View {
        TabView(selection: $tab) {
            Stack { OverviewView() }
                .tabItem { Label(t("nav.overview"), systemImage: "square.grid.2x2") }.tag(Tab.overview)
            Stack { ChatListView() }
                .tabItem { Label(t("nav.chat"), systemImage: "bubble.left") }.tag(Tab.chat)
                .badge(app.unreadRooms)
            Stack { AgentsView() }
                .tabItem { Label(t("nav.agents"), systemImage: "cpu") }.tag(Tab.agents)
            // What waits for the person is one tap away; computers are under More.
            Stack { ApprovalsView() }
                .tabItem { Label(t("nav.approvals"), systemImage: "checkmark.shield") }.tag(Tab.approvals)
                .badge(app.pendingApprovals)
            Stack { MoreView() }
                .tabItem { Label(t("ios.more"), systemImage: "ellipsis") }.tag(Tab.more)
        }
    }
}

/// A navigation stack that can open every route.
struct Stack<Root: View>: View {
    @ViewBuilder let root: Root
    @State private var path = NavigationPath()

    var body: some View {
        NavigationStack(path: $path) {
            root.withRoutes()
        }
    }
}

extension View {
    func withRoutes() -> some View {
        navigationDestination(for: Route.self) { RouteView(route: $0) }
    }
}

struct RouteView: View {
    let route: Route

    var body: some View {
        switch route {
        case .agent(let id): AgentDetailView(id: id)
        case .session(let id): ConversationView(id: id)
        case .room(let id): RoomView(id: id)
        case .computer(let id): ComputerDetailView(id: id)
        case .skill(let id): SkillDetailView(id: id)
        case .widget(let id): WidgetDetailView(id: id)
        case .section(let s): SectionView(section: s)
        }
    }
}

struct SectionView: View {
    let section: AppSection

    var body: some View {
        switch section {
        case .overview: OverviewView()
        case .agents: AgentsView()
        case .chat: ChatListView()
        case .computers: ComputersView()
        case .automation: AutomationView()
        case .approvals: ApprovalsView()
        case .skills: SkillsView()
        case .widgets: WidgetsView()
        case .vault: VaultView()
        case .account: AccountView()
        }
    }
}

private struct SplitMain: View {
    @Environment(AppModel.self) private var app
    @State private var section: AppSection? = .overview
    @State private var path = NavigationPath()
    @State private var columns: NavigationSplitViewVisibility = .all

    var body: some View {
        NavigationSplitView(columnVisibility: $columns) {
            Sidebar(selection: $section)
                .navigationSplitViewColumnWidth(min: 220, ideal: 250, max: 300)
        } detail: {
            NavigationStack(path: $path) {
                Group {
                    if section == .chat {
                        ChatSplitView()
                    } else {
                        SectionView(section: section ?? .overview)
                    }
                }
                .withRoutes()
            }
            .id(section)
        }
        .navigationSplitViewStyle(.balanced)
        .onChange(of: section) { path = NavigationPath() }
    }
}

private struct Sidebar: View {
    @Binding var selection: AppSection?
    @Environment(AppModel.self) private var app

    var body: some View {
        List(selection: $selection) {
            Section {
                ForEach(AppSection.main, id: \.self) { item($0) }
            } header: {
                HStack(spacing: 10) {
                    Logo(size: 22)
                    Text("Genesis X").font(.gx(16, .semibold)).foregroundStyle(GX.text1)
                }
                .textCase(nil)
                .padding(.bottom, 8)
            }
        }
        .listStyle(.sidebar)
        .gxBackground()
        .safeAreaInset(edge: .bottom) { AccountButton(selection: $selection).padding(12) }
    }

    func item(_ s: AppSection) -> some View {
        Label(s.title, systemImage: s.icon)
            .font(.gx(14.5))
            .badge(s == .approvals ? app.pendingApprovals : s == .chat ? app.unreadRooms : 0)
            .tag(s)
            .listRowBackground(selection == s ? RoundedRectangle(cornerRadius: 8).fill(GX.surface) : nil)
    }
}

private struct AccountButton: View {
    @Binding var selection: AppSection?
    @Environment(AppModel.self) private var app

    var body: some View {
        Button { selection = .account } label: {
            HStack(spacing: 10) {
                Avatar(name: app.me?.name ?? "?", size: 30)
                VStack(alignment: .leading, spacing: 1) {
                    Text(app.me?.name ?? "").font(.gx(13.5, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                    Text(app.current?.host ?? "").font(.mono(10.5)).foregroundStyle(GX.text3).lineLimit(1)
                }
                Spacer()
                Image(systemName: "chevron.up.chevron.down").font(.system(size: 12)).foregroundStyle(GX.text3)
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: 10).fill(selection == .account ? GX.surface : GX.bg))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(GX.border, lineWidth: 1))
        }
        .buttonStyle(.plain)
    }
}

/// The iPhone's More tab (design: 09-iphone-more).
struct MoreView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        List {
            NavigationLink(value: Route.section(.account)) {
                HStack(spacing: 12) {
                    Avatar(name: app.me?.name ?? "?", size: 40)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(app.me?.name ?? "").font(.gx(16, .medium)).foregroundStyle(GX.text1)
                        Text([app.org?.name, app.org.map { L.tr("role", $0.role.rawValue) }, app.current?.host].compactMap { $0 }.joined(separator: " · "))
                            .font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                    }
                }
                .padding(.vertical, 4)
            }
            .gxRow()
            Section {
                ForEach(AppSection.more, id: \.self) { row($0) }
            }
            WebPanelSection()
        }
        .groupedList()
        .gxBackground()
        .navigationTitle(t("ios.more"))
    }

    func row(_ s: AppSection) -> some View {
        NavigationLink(value: Route.section(s)) {
            Label(s.title, systemImage: s.icon).font(.gx(15.5)).foregroundStyle(GX.text1)
        }
        .listRowBackground(GX.surface)
    }
}

/// A link to the web panel, and what is only there (design: 09-iphone-more).
private struct WebPanelSection: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        if let url = app.webPanel {
            Section {
                Link(destination: url) {
                    HStack(spacing: 12) {
                        Label(t("ios.web.open"), systemImage: "globe").font(.gx(15.5)).foregroundStyle(GX.text1)
                        Spacer()
                        Text(app.current?.host ?? "").font(.mono(13)).foregroundStyle(GX.text3).lineLimit(1)
                        Image(systemName: "arrow.up.right").font(.system(size: 13)).foregroundStyle(GX.text3)
                    }
                }
                .listRowBackground(GX.surface)
            } header: {
                SectionLabel(t("ios.web.title"))
            } footer: {
                Text(t("ios.web.note")).font(.gx(13)).foregroundStyle(GX.text3)
            }
        }
    }
}

/// Who is signed in, where, and in which organization; language; sign out.
struct AccountView: View {
    @Environment(AppModel.self) private var app
    @State private var confirmSignOut = false

    var body: some View {
        List {
            Section {
                HStack(spacing: 12) {
                    Avatar(name: app.me?.name ?? "?", size: 44)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(app.me?.name ?? "").font(.gx(17, .semibold)).foregroundStyle(GX.text1)
                        Text(app.me?.email ?? "").font(.mono(12.5)).foregroundStyle(GX.text2)
                        if app.isSuperadmin { TagView(t("ios.account.sysadmin")) }
                    }
                }
                .padding(.vertical, 6)
            }
            .listRowBackground(GX.surface)

            if let me = app.me, me.orgs.count > 1 {
                Section {
                    ForEach(me.orgs) { o in
                        Button { app.setOrg(o.id) } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(o.name).font(.gx(15)).foregroundStyle(GX.text1)
                                    Text(L.tr("role", o.role.rawValue)).font(.mono(11.5)).foregroundStyle(GX.text3)
                                }
                                Spacer()
                                if o.id == app.org?.id { Image(systemName: "checkmark").foregroundStyle(GX.text1) }
                            }
                        }
                    }
                } header: { SectionLabel(t("ios.account.org")) }
                .listRowBackground(GX.surface)
            } else if let o = app.org {
                Section {
                    KeyValueRow(key: t("ios.account.org"), value: o.name, mono: false)
                    KeyValueRow(key: t("ios.account.role"), value: L.tr("role", o.role.rawValue), mono: false)
                }
                .listRowBackground(GX.surface)
            }

            Section {
                Picker(t("ios.account.language"), selection: Binding(get: { L.followsSystem ? nil : L.current }, set: { app.setLanguage($0) })) {
                    Text(t("ios.account.system")).tag(L.Lang?.none)
                    ForEach(L.Lang.allCases, id: \.self) { Text($0.label).tag(L.Lang?.some($0)) }
                }
                .font(.gx(15))
            }
            .listRowBackground(GX.surface)

            #if os(iOS)
            Section {
                NavigationLink {
                    AgentAccessView()
                } label: {
                    HStack {
                        Text(t("ios.device.title")).font(.gx(15)).foregroundStyle(GX.text1)
                        Spacer()
                        let n = DeviceBridge.shared.services.count
                        Text(n == 0 ? t("ios.device.none") : t("ios.device.count", ["n": n])).font(.gx(14)).foregroundStyle(GX.text2)
                    }
                }
            } footer: {
                Text(t("ios.device.link")).font(.gx(12.5)).foregroundStyle(GX.text3)
            }
            .listRowBackground(GX.surface)
            #endif

            Section {
                KeyValueRow(key: t("ios.account.server"), value: app.current?.host ?? "")
                KeyValueRow(key: t("ios.account.signedInWith"), value: app.usesAPIKey ? t("ios.signIn.apiKey") : t("login.password"), mono: false)
                if let url = app.webPanel {
                    Link(destination: url) {
                        HStack {
                            Text(t("ios.web.open")).font(.gx(15)).foregroundStyle(GX.text1)
                            Spacer()
                            Image(systemName: "arrow.up.right").font(.system(size: 13)).foregroundStyle(GX.text3)
                        }
                    }
                }
                Button(t("ios.account.switch")) { app.switchServer() }.foregroundStyle(GX.text1)
                Button(t("ios.account.signOut"), role: .destructive) { confirmSignOut = true }
            }
            .listRowBackground(GX.surface)

            // Passkeys belong to a person's sign-ins, not to API keys.
            if !app.usesAPIKey { AccountPasskeysSection() }

            Section {
                KeyValueRow(key: t("ios.account.app"), value: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")
            }
            .listRowBackground(GX.surface)
        }
        .groupedList()
        .gxBackground()
        .navigationTitle(t("ios.account"))
        .confirmationDialog(t("ios.account.signOutQ"), isPresented: $confirmSignOut, titleVisibility: .visible) {
            Button(t("ios.account.signOut"), role: .destructive) { Task { await app.signOut() } }
        }
    }
}
