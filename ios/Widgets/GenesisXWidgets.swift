// The Home Screen, Lock Screen and Mac desktop widgets: approvals waiting, the agents,
// a shortcut to ask one, and the custom widgets agents make (crates/gx-server/src/widgets.rs).
// They sign in with the account the app shares (SharedAccount) and open the app with
// genesisx:// links (DeepLink).
import GXKit
import SwiftUI
import WidgetKit

@main
struct GenesisXWidgets: WidgetBundle {
    var body: some Widget {
        CustomWidgetWidget()
        ApprovalsWidget()
        AgentsWidget()
        AskWidget()
    }
}

/// What a widget shows when it has nothing of its own: signed out, or the server failed.
enum Trouble: Hashable {
    case signedOut
    case pick
    case failed(String)

    var text: String {
        switch self {
        case .signedOut: t("ios.widget.signIn")
        case .pick: t("ios.widget.pick")
        case .failed(let m): m
        }
    }
}

/// How often widgets that show the server's state ask again. WidgetKit may wait longer.
private let every: TimeInterval = 15 * 60

private extension View {
    /// The panel's dark surface behind a built-in widget.
    func gxBackground() -> some View {
        containerBackground(for: .widget) { Color(red: 0.086, green: 0.086, blue: 0.086) }
    }
}

struct CharacterImage: View {
    let character: String?
    let color: String?
    var size: CGFloat

    var body: some View {
        Characters.picture(character, color: color, blink: false)
            .resizable()
            .interpolation(.high)
            .scaledToFit()
            .frame(width: size, height: size)
    }
}

struct TroubleView: View {
    let trouble: Trouble

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Image(systemName: trouble == .pick ? "square.grid.2x2" : "exclamationmark.triangle")
                .font(.system(size: 16, weight: .medium))
                .foregroundStyle(.secondary)
            Text(trouble.text)
                .font(.custom("Geist", size: 13))
                .foregroundStyle(.secondary)
                .lineLimit(4)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

// MARK: - Custom widgets

struct CustomEntry: TimelineEntry {
    let date: Date
    let widget: CustomWidget?
    var trouble: Trouble?
}

struct CustomProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> CustomEntry { CustomEntry(date: .now, widget: Self.sample) }

    func snapshot(for configuration: PickWidgetIntent, in context: Context) async -> CustomEntry {
        if context.isPreview, configuration.widget == nil { return CustomEntry(date: .now, widget: Self.sample) }
        return await entry(configuration)
    }

    func timeline(for configuration: PickWidgetIntent, in context: Context) async -> Timeline<CustomEntry> {
        let e = await entry(configuration)
        // Ask again soon after its refresh command runs on the server, or every half hour
        // for data its agent sets.
        var next = Date.now.addingTimeInterval(30 * 60)
        if let at = e.widget?.refresh?.next_at.flatMap({ WidgetTemplate.date(.string($0)) }), e.widget?.refresh?.every_minutes != nil {
            next = max(at.addingTimeInterval(60), Date.now.addingTimeInterval(every))
        }
        if e.trouble != nil { next = Date.now.addingTimeInterval(every) }
        return Timeline(entries: [e], policy: .after(next))
    }

    private func entry(_ c: PickWidgetIntent) async -> CustomEntry {
        guard let a = SharedAccount.load() else { return CustomEntry(date: .now, widget: nil, trouble: .signedOut) }
        do {
            // Until one is picked, the newest the person has.
            if let id = c.widget?.id { return CustomEntry(date: .now, widget: try await a.client.widget(id)) }
            guard let first = try await a.client.widgets(org: a.orgId).last else { return CustomEntry(date: .now, widget: nil, trouble: .pick) }
            return CustomEntry(date: .now, widget: first)
        } catch {
            return CustomEntry(date: .now, widget: nil, trouble: .failed(error.localizedDescription))
        }
    }

    /// What the gallery shows before anything loads.
    static let sample: CustomWidget? = {
        let json = #"""
        {"id":"sample","org_id":"","name":"Seoul weather","description":"","session_id":null,"refresh":null,"agent":null,
         "data_updated_at":"","last_error":null,"created_at":"","updated_at":"",
         "data":{"city":"Seoul","temp":21,"summary":"Partly cloudy","high":24,"low":15},
         "layout":{"background":{"gradient":["#1E3A5F","#0F1B2D"]},"tint":"#93C5FD","body":{"type":"vstack","spacing":4,"children":[
          {"type":"text","text":"{{city}}","style":"headline"},{"type":"text","text":"{{temp}}°","style":"large"},{"type":"spacer"},
          {"type":"icon","name":"cloud_sun","color":"yellow","size":18},{"type":"text","text":"{{summary}}","style":"footnote","weight":"medium"},
          {"type":"text","text":"H:{{high}}°  L:{{low}}°","style":"footnote","color":"secondary"}]}}}
        """#
        return try? JSONDecoder().decode(CustomWidget.self, from: Data(json.utf8))
    }()
}

struct CustomWidgetView: View {
    let entry: CustomEntry
    @Environment(\.widgetFamily) private var family

    private var name: WidgetFamilyName {
        switch family {
        case .systemSmall: .small
        case .systemMedium: .medium
        case .systemLarge: .large
        case .systemExtraLarge: .extra_large
        #if os(iOS)
        case .accessoryCircular: .circular
        case .accessoryRectangular: .rectangular
        case .accessoryInline: .inline
        #endif
        default: .medium
        }
    }

    var body: some View {
        if let w = entry.widget {
            WidgetLayoutView(layout: w.layout, data: w.data, family: name)
                .foregroundStyle(Color(white: 0.98))
                .widgetURL(DeepLink.forWidget(id: w.id, link: w.layout["link"]?.string))
                .containerBackground(for: .widget) {
                    #if os(iOS)
                    if name.isAccessory { AccessoryWidgetBackground() } else { WidgetBackground(layout: w.layout) }
                    #else
                    WidgetBackground(layout: w.layout)
                    #endif
                }
        } else {
            TroubleView(trouble: entry.trouble ?? .pick)
                .widgetURL(DeepLink.widgets.url)
                .gxBackground()
        }
    }
}

struct CustomWidgetWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "custom", intent: PickWidgetIntent.self, provider: CustomProvider()) { e in
            CustomWidgetView(entry: e).environment(\.colorScheme, .dark)
        }
        .configurationDisplayName(t("ios.widget.custom"))
        .description(t("ios.widget.customBody"))
        .supportedFamilies(customFamilies)
    }

    private var customFamilies: [WidgetFamily] {
        #if os(iOS)
        [.systemSmall, .systemMedium, .systemLarge, .systemExtraLarge, .accessoryCircular, .accessoryRectangular, .accessoryInline]
        #else
        [.systemSmall, .systemMedium, .systemLarge, .systemExtraLarge]
        #endif
    }
}

// MARK: - Approvals, agents and Ask, from one call

struct HomeEntry: TimelineEntry {
    let date: Date
    let home: WidgetHome?
    var trouble: Trouble?
}

enum HomeLoader {
    static func load() async -> HomeEntry {
        guard let a = SharedAccount.load() else { return HomeEntry(date: .now, home: nil, trouble: .signedOut) }
        do {
            return HomeEntry(date: .now, home: try await a.client.widgetHome(org: a.orgId))
        } catch {
            return HomeEntry(date: .now, home: nil, trouble: .failed(error.localizedDescription))
        }
    }

    /// What the gallery shows before anything loads.
    static let sample: WidgetHome = {
        let json = #"""
        {"org":"Acme","widgets":0,
         "approvals":{"count":3,"items":[{"id":"1","agent":"orchestrator","character":"exi","character_color":null,"summary":"bash · rm -rf ./build"}]},
         "agents":[
          {"id":"1","name":"orchestrator","character":"exi","character_color":null,"working":true,"last_chat":{"id":"1","title":"Fix flaky billing tests"}},
          {"id":"2","name":"research","character":"bean","character_color":null,"working":true,"last_chat":null},
          {"id":"3","name":"support","character":"dew","character_color":null,"working":false,"last_chat":null},
          {"id":"4","name":"digest","character":"puff","character_color":null,"working":false,"last_chat":null}]}
        """#
        return try! JSONDecoder().decode(WidgetHome.self, from: Data(json.utf8))
    }()
}

struct HomeProvider: TimelineProvider {
    func placeholder(in context: Context) -> HomeEntry { HomeEntry(date: .now, home: HomeLoader.sample) }

    func getSnapshot(in context: Context, completion: @escaping (HomeEntry) -> Void) {
        if context.isPreview { return completion(placeholder(in: context)) }
        Task { completion(await HomeLoader.load()) }
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<HomeEntry>) -> Void) {
        Task { completion(Timeline(entries: [await HomeLoader.load()], policy: .after(.now.addingTimeInterval(every)))) }
    }
}

struct ApprovalsView: View {
    let entry: HomeEntry
    @Environment(\.widgetFamily) private var family

    var body: some View {
        Group {
            if let h = entry.home {
                switch family {
                #if os(iOS)
                case .accessoryCircular:
                    VStack(spacing: 1) {
                        Image(systemName: "checkmark.shield").font(.system(size: 16, weight: .medium))
                        Text("\(h.approvals.count)").font(.system(size: 20, weight: .semibold))
                    }
                    .containerBackground(for: .widget) { AccessoryWidgetBackground() }
                case .accessoryInline:
                    Label(t("ios.widget.approvalsInline", ["n": h.approvals.count]), systemImage: "checkmark.shield")
                        .containerBackground(for: .widget) { Color.clear }
                #endif
                case .systemMedium:
                    medium(h).gxBackground()
                default:
                    small(h).gxBackground()
                }
            } else {
                TroubleView(trouble: entry.trouble ?? .signedOut).gxBackground()
            }
        }
        .widgetURL(DeepLink.approvals.url)
    }

    private func header() -> some View {
        Label {
            Text(t("nav.approvals")).font(.custom("Geist", size: 15).weight(.semibold))
        } icon: {
            Image(systemName: "checkmark.shield").font(.system(size: 14, weight: .medium))
        }
        .foregroundStyle(Color(red: 0.98, green: 0.62, blue: 0.04))
    }

    private func small(_ h: WidgetHome) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            header()
            Spacer(minLength: 0)
            Text("\(h.approvals.count)").font(.custom("Geist", size: 44).weight(.medium)).monospacedDigit()
            Text(h.approvals.count == 0 ? t("ios.widget.allClear") : t("ios.widget.waiting"))
                .font(.custom("Geist", size: 13)).foregroundStyle(.secondary)
            if let first = h.approvals.items.first {
                HStack(spacing: 6) {
                    CharacterImage(character: first.character, color: first.character_color, size: 16)
                    Text(first.summary).font(.custom("Geist Mono", size: 11)).foregroundStyle(.tertiary).lineLimit(1)
                }
                .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(Color(white: 0.98))
    }

    private func medium(_ h: WidgetHome) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                header()
                Spacer()
                Text("\(h.approvals.count)").font(.custom("Geist", size: 15).weight(.semibold)).monospacedDigit()
            }
            if h.approvals.items.isEmpty {
                Spacer(minLength: 0)
                Text(t("ios.widget.allClear")).font(.custom("Geist", size: 13)).foregroundStyle(.secondary)
                Spacer(minLength: 0)
            } else {
                ForEach(h.approvals.items.prefix(3)) { i in
                    Link(destination: i.session_id.map { DeepLink.chat(session: $0).url } ?? DeepLink.approvals.url) {
                        HStack(spacing: 8) {
                            CharacterImage(character: i.character, color: i.character_color, size: 20)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(i.agent ?? "").font(.custom("Geist", size: 13).weight(.medium)).lineLimit(1)
                                Text(i.summary).font(.custom("Geist Mono", size: 11)).foregroundStyle(.secondary).lineLimit(1)
                            }
                        }
                    }
                }
                Spacer(minLength: 0)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(Color(white: 0.98))
    }
}

struct ApprovalsWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "approvals", provider: HomeProvider()) { e in
            ApprovalsView(entry: e).environment(\.colorScheme, .dark)
        }
        .configurationDisplayName(t("nav.approvals"))
        .description(t("ios.widget.approvalsBody"))
        .supportedFamilies(families)
    }

    private var families: [WidgetFamily] {
        #if os(iOS)
        [.systemSmall, .systemMedium, .accessoryCircular, .accessoryInline]
        #else
        [.systemSmall, .systemMedium]
        #endif
    }
}

struct AgentsView: View {
    let entry: HomeEntry
    @Environment(\.widgetFamily) private var family

    var body: some View {
        Group {
            if let h = entry.home {
                let shown = Array(h.agents.prefix(family == .systemLarge ? 8 : 4))
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Text(t("nav.agents")).font(.custom("Geist", size: 15).weight(.medium)).foregroundStyle(.secondary)
                        Spacer()
                        Text(h.org).font(.custom("Geist Mono", size: 11)).foregroundStyle(.tertiary).lineLimit(1)
                    }
                    if shown.isEmpty {
                        Text(t("ios.widget.noAgents")).font(.custom("Geist", size: 13)).foregroundStyle(.secondary)
                    }
                    ForEach(Array(stride(from: 0, to: shown.count, by: 4)), id: \.self) { row in
                        HStack(alignment: .top, spacing: 4) {
                            ForEach(shown[row..<min(row + 4, shown.count)]) { a in
                            Link(destination: a.last_chat.map { DeepLink.chat(session: $0.id).url } ?? DeepLink.ask(agent: a.id).url) {
                                VStack(spacing: 4) {
                                    CharacterImage(character: a.character, color: a.character_color, size: 38)
                                    Text(a.name).font(.custom("Geist", size: 12).weight(.medium)).lineLimit(1).minimumScaleFactor(0.8)
                                    HStack(spacing: 4) {
                                        Circle().fill(a.working ? Color.green : Color.gray).frame(width: 6, height: 6)
                                        Text(a.working ? t("ios.widget.working") : t("ios.widget.idle"))
                                            .font(.custom("Geist", size: 11)).foregroundStyle(.secondary)
                                    }
                                }
                                .frame(maxWidth: .infinity)
                            }
                            }
                            // Keeps a short last row in the same columns.
                            ForEach(0..<(4 - min(4, shown.count - row)), id: \.self) { _ in Color.clear.frame(maxWidth: .infinity, maxHeight: 1) }
                        }
                    }
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .foregroundStyle(Color(white: 0.98))
            } else {
                TroubleView(trouble: entry.trouble ?? .signedOut)
            }
        }
        .gxBackground()
    }
}

struct AgentsWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "agents", provider: HomeProvider()) { e in
            AgentsView(entry: e).environment(\.colorScheme, .dark)
        }
        .configurationDisplayName(t("nav.agents"))
        .description(t("ios.widget.agentsBody"))
        .supportedFamilies([.systemMedium, .systemLarge])
    }
}

struct AskEntry: TimelineEntry {
    let date: Date
    let agent: WidgetHome.Agent?
    var trouble: Trouble?
}

struct AskProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> AskEntry { AskEntry(date: .now, agent: HomeLoader.sample.agents.first) }

    func snapshot(for configuration: PickAgentIntent, in context: Context) async -> AskEntry {
        if context.isPreview { return placeholder(in: context) }
        return await entry(configuration)
    }

    func timeline(for configuration: PickAgentIntent, in context: Context) async -> Timeline<AskEntry> {
        Timeline(entries: [await entry(configuration)], policy: .after(.now.addingTimeInterval(every)))
    }

    private func entry(_ c: PickAgentIntent) async -> AskEntry {
        let e = await HomeLoader.load()
        guard let h = e.home else { return AskEntry(date: .now, agent: nil, trouble: e.trouble) }
        // Until one is picked, the agent the person chatted with last.
        let pick = c.agent.flatMap { p in h.agents.first { $0.id == p.id } }
            ?? h.agents.max { ($0.last_chat?.updated_at ?? "") < ($1.last_chat?.updated_at ?? "") }
        return AskEntry(date: .now, agent: pick, trouble: pick == nil ? .failed(t("ios.widget.noAgents")) : nil)
    }
}

struct AskView: View {
    let entry: AskEntry

    var body: some View {
        Group {
            if let a = entry.agent {
                VStack(alignment: .leading, spacing: 2) {
                    CharacterImage(character: a.character, color: a.character_color, size: 44)
                    Spacer(minLength: 0)
                    Text(a.name).font(.custom("Geist", size: 15).weight(.semibold)).lineLimit(1)
                    Text(a.last_chat?.title ?? a.description ?? "").font(.custom("Geist", size: 12)).foregroundStyle(.secondary).lineLimit(1)
                    Label(t("ios.widget.ask"), systemImage: "message")
                        .font(.custom("Geist", size: 13).weight(.medium))
                        .foregroundStyle(.black)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(Capsule().fill(.white))
                        .padding(.top, 6)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .foregroundStyle(Color(white: 0.98))
                .widgetURL(DeepLink.ask(agent: a.id).url)
            } else {
                TroubleView(trouble: entry.trouble ?? .signedOut)
            }
        }
        .gxBackground()
    }
}

struct AskWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "ask", intent: PickAgentIntent.self, provider: AskProvider()) { e in
            AskView(entry: e).environment(\.colorScheme, .dark)
        }
        .configurationDisplayName(t("ios.widget.askTitle"))
        .description(t("ios.widget.askBody"))
        .supportedFamilies([.systemSmall])
    }
}
