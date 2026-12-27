import GXKit
import SwiftUI

/// The custom widgets agents made for the signed-in person (design: Widgets on the iPhone page).
/// They go on the Home Screen, the Lock Screen and the Mac desktop as Genesis X › Custom widget.
struct WidgetsView: View {
    @Environment(AppModel.self) private var app
    @State private var making = false

    var body: some View {
        let org = app.screenOrg
        Remote(id: org.id, every: .seconds(60), load: { try await app.api.widgets(org: org.id) }) { list, reload in
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    if list.isEmpty {
                        EmptyState(title: t("widgets.none"), message: t("widgets.noneBody"), systemImage: "rectangle.grid.2x2")
                    }
                    WidgetRows(widgets: list)
                    Button { making = true } label: {
                        Label(t("widgets.make"), systemImage: "sparkles").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PrimaryButtonStyle(full: true))
                    Text(t("ios.widgets.howTo")).font(.gx(13)).foregroundStyle(GX.text3)
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 8)
                .frame(maxWidth: 780)
                .frame(maxWidth: .infinity)
            }
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.widgets"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { making = true } label: { Image(systemName: "plus") }
            }
        }
        .sheet(isPresented: $making) { MakeWidgetSheet() }
    }
}

/// Medium and larger widgets one to a row; small ones two to a row.
private struct WidgetRows: View {
    let widgets: [CustomWidget]

    var body: some View {
        var rows: [[CustomWidget]] = []
        for w in widgets {
            if Self.main(w) == .small, let last = rows.last, last.count == 1, Self.main(last[0]) == .small {
                rows[rows.count - 1].append(w)
            } else {
                rows.append([w])
            }
        }
        return VStack(alignment: .leading, spacing: 24) {
            ForEach(rows, id: \.first!.id) { row in
                HStack(alignment: .top, spacing: 22) {
                    ForEach(row) { w in WidgetCell(w: w) }
                }
            }
        }
    }

    static func main(_ w: CustomWidget) -> WidgetFamilyName {
        w.families.first { !$0.isAccessory && $0 != .extra_large } ?? w.families.first ?? .medium
    }
}

private struct WidgetCell: View {
    let w: CustomWidget

    var body: some View {
        let family = WidgetRows.main(w)
        NavigationLink(value: Route.widget(w.id)) {
            VStack(alignment: .leading, spacing: 10) {
                WidgetPreview(layout: w.layout, data: w.data, family: family)
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(w.name).font(.gx(15, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                        HStack(spacing: 6) {
                            if let a = w.agent { CharacterView(character: a.character, color: a.character_color, size: 16) }
                            Text(WidgetMeta.line(w)).font(.mono(11.5)).foregroundStyle(w.last_error != nil && w.refresh != nil ? GX.err : GX.text3).lineLimit(1)
                        }
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.system(size: 13, weight: .medium)).foregroundStyle(GX.text3)
                }
                .frame(width: family.size.width)
            }
        }
        .buttonStyle(.plain)
    }
}

enum WidgetMeta {
    static func line(_ w: CustomWidget) -> String {
        let who = w.agent?.name ?? t("widgets.agentGone")
        if w.last_error != nil, w.refresh != nil { return "\(who) · \(t("widgets.refreshFailed"))" }
        let how = w.refresh?.every_minutes.map { t("widgets.every", ["n": $0]) }
        return [who, how, Fmt.ago(w.data_updated_at)].compactMap { $0 }.joined(separator: " · ")
    }
}

/// One widget: its sizes, what it shows and how it stays up to date (design: iPhone — Widget).
struct WidgetDetailView: View {
    let id: ID
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var family: WidgetFamilyName?
    @State private var renaming = false
    @State private var name = ""
    @State private var confirmDelete = false
    @State private var busy = false
    @State private var error: String?
    @State private var changed: CustomWidget?

    var body: some View {
        Remote(id: id, load: { try await app.api.widget(id) }) { loaded, _ in
            let w = changed ?? loaded
            let shown = family ?? WidgetRows.main(w)
            List {
                Section {
                    VStack(spacing: 14) {
                        if w.families.count > 1 {
                            Picker("", selection: Binding(get: { shown }, set: { family = $0 })) {
                                ForEach(w.families, id: \.self) { Text(t("widgets.size.\($0.rawValue)")).tag($0) }
                            }
                            .pickerStyle(.segmented)
                            .frame(maxWidth: 340)
                        }
                        WidgetPreview(layout: w.layout, data: w.data, family: shown)
                            .scaleEffect(shown == .extra_large ? 0.5 : 1)
                            .frame(width: shown == .extra_large ? shown.size.width / 2 : shown.size.width,
                                   height: shown == .extra_large ? shown.size.height / 2 : shown.size.height)
                        Text(t("widgets.updated", ["ago": Fmt.ago(w.data_updated_at)])).font(.mono(11.5)).foregroundStyle(GX.text3)
                    }
                    .frame(maxWidth: .infinity)
                    .listRowBackground(GX.bg)
                }
                Section {
                    if !w.description.isEmpty {
                        Text(w.description).font(.gx(15)).foregroundStyle(GX.text1)
                    }
                    if let a = w.agent {
                        Group {
                            if let s = w.session_id {
                                NavigationLink(value: Route.session(s)) { agentRow(a, chat: true) }
                            } else {
                                agentRow(a, chat: false)
                            }
                        }
                    }
                }
                .listRowBackground(GX.surface)
                if let r = w.refresh {
                    Section {
                        LabeledContent(t("ios.widgets.command")) {
                            Text(r.command).font(.mono(13)).foregroundStyle(GX.text2).lineLimit(2).multilineTextAlignment(.trailing)
                        }
                        if let c = r.computer?.name {
                            LabeledContent(t("ios.widgets.computer")) { Text(c).font(.mono(13)).foregroundStyle(GX.text2) }
                        }
                        Picker(t("ios.widgets.every"), selection: Binding(get: { r.every_minutes ?? 0 }, set: { m in run { changed = try await app.api.setWidgetRefresh(w.id, everyMinutes: m == 0 ? nil : m) } })) {
                            ForEach([1, 5, 15, 30, 60, 180, 360, 720, 1440], id: \.self) { Text(Self.every($0)).tag($0) }
                            Text(t("widgets.paused")).tag(0)
                        }
                        Button {
                            run { changed = try await app.api.refreshWidget(w.id) }
                        } label: {
                            Label(t("widgets.refreshNow"), systemImage: "arrow.clockwise").foregroundStyle(GX.text1)
                        }
                        .disabled(busy)
                        if let e = w.last_error {
                            Text(e).font(.mono(12)).foregroundStyle(GX.err)
                        }
                    } header: {
                        SectionLabel(t("widgets.refresh"))
                    } footer: {
                        Text(t("ios.widgets.refreshFooter")).font(.gx(12.5)).foregroundStyle(GX.text3)
                    }
                    .listRowBackground(GX.surface)
                }
                Section {
                    Text(w.data.prettyText).font(.mono(12.5)).foregroundStyle(GX.text2).lineLimit(12).textSelection(.enabled)
                } header: {
                    SectionLabel(t("widgets.data"))
                }
                .listRowBackground(GX.surface)
                Section {
                    Button(t("ios.widgets.delete"), role: .destructive) { confirmDelete = true }
                }
                .listRowBackground(GX.surface)
            }
            .groupedList()
            .gxBackground()
            .navigationTitle(w.name)
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button(t("ios.widgets.rename")) { name = w.name; renaming = true }
                }
            }
            .alert(t("ios.widgets.rename"), isPresented: $renaming) {
                TextField(t("col.name"), text: $name)
                Button(t("common.cancel"), role: .cancel) {}
                Button(t("common.save")) {
                    let n = name.trimmingCharacters(in: .whitespaces)
                    if !n.isEmpty { run { changed = try await app.api.renameWidget(w.id, name: n) } }
                }
            }
            .confirmationDialog(t("widgets.deleteConfirm", ["name": w.name]), isPresented: $confirmDelete, titleVisibility: .visible) {
                Button(t("common.delete"), role: .destructive) {
                    run {
                        try await app.api.deleteWidget(w.id)
                        dismiss()
                    }
                }
            }
        }
        .errorAlert($error)
    }

    private func agentRow(_ a: CustomWidget.Agent, chat: Bool) -> some View {
        HStack(spacing: 12) {
            CharacterView(character: a.character, color: a.character_color, size: 26)
            Text(a.name ?? t("widgets.agentGone")).font(.gx(15.5)).foregroundStyle(GX.text1)
            Spacer()
            if chat { Text(t("widgets.openChat")).font(.gx(15)).foregroundStyle(GX.text2) }
        }
    }

    static func every(_ m: Int) -> String {
        m == 1 ? t("widgets.everyMinute") : m < 60 ? t("widgets.everyMinutes", ["n": m]) : m == 1440 ? t("widgets.everyDay") : t("widgets.everyHours", ["n": m / 60])
    }

    /// Runs a change, then has the Home Screen widgets load again.
    @MainActor private func run(_ work: @escaping @MainActor () async throws -> Void) {
        busy = true
        Task {
            defer { busy = false }
            do {
                try await work()
                app.reloadWidgets()
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}

/// Pick an agent and say what the widget should show; the agent makes it in a new chat
/// (design: iPhone — Make a widget).
struct MakeWidgetSheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var agent: ID?
    @State private var what = ""
    @State private var busy = false
    @State private var error: String?
    @State private var opened: ID?

    private static let ideas = ["widgets.idea.weather", "widgets.idea.countdown", "widgets.idea.ci", "widgets.idea.server", "widgets.idea.today", "widgets.idea.price"]

    var body: some View {
        NavigationStack {
            Remote(load: { try await app.api.get("/api/orgs/\(app.screenOrg.id)/agents") as [Agent] }) { agents, _ in
                let picked = agent ?? agents.first?.id
                List {
                    Section {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 4) {
                                ForEach(agents) { a in
                                    Button { agent = a.id } label: {
                                        VStack(spacing: 6) {
                                            CharacterView(character: a.character, color: a.character_color, size: 40)
                                            Text(a.name).font(.gx(12)).foregroundStyle(a.id == picked ? GX.text1 : GX.text2).lineLimit(1)
                                        }
                                        .frame(width: 80)
                                        .padding(.vertical, 10)
                                        .background(RoundedRectangle(cornerRadius: 12).fill(a.id == picked ? GX.surface : .clear))
                                        .overlay(RoundedRectangle(cornerRadius: 12).stroke(a.id == picked ? GX.ink : .clear, lineWidth: 1.5))
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                        .listRowInsets(EdgeInsets())
                        .listRowBackground(GX.bg)
                    } header: {
                        SectionLabel(t("widgets.agent"))
                    }
                    Section {
                        TextField(t("widgets.whatPlaceholder"), text: $what, axis: .vertical)
                            .lineLimit(3...6)
                            .font(.gx(16))
                    } header: {
                        SectionLabel(t("widgets.what"))
                    } footer: {
                        Text(agents.first { $0.id == picked }?.tools.contains("shell") == false ? t("widgets.noShell") : t("widgets.makeSubtitle"))
                            .font(.gx(12.5)).foregroundStyle(GX.text3)
                    }
                    .listRowBackground(GX.surface)
                    Section {
                        ForEach(Self.ideas, id: \.self) { k in
                            Button { what = t(k) } label: {
                                Label(t(k), systemImage: "sparkles").font(.gx(15.5)).foregroundStyle(GX.text1)
                            }
                        }
                    } header: {
                        SectionLabel(t("widgets.ideas"))
                    }
                    .listRowBackground(GX.surface)
                }
                .groupedList()
                .gxBackground()
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button(t("ios.widgets.start")) { start(picked) }
                            .disabled(picked == nil || what.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || busy)
                    }
                }
            }
            .navigationTitle(t("widgets.makeTitle"))
            .inlineTitle()
            .navigationDestination(item: $opened) { ConversationView(id: $0) }
        }
        .errorAlert($error)
    }

    @MainActor private func start(_ agent: ID?) {
        guard let agent else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                let s: Created = try await app.api.post("/api/agents/\(agent)/sessions")
                struct Body: Encodable { let text: String; let images: [String]; let attachments: [String] }
                let _: JSONValue = try await app.api.post("/api/sessions/\(s.id)/messages",
                                                          Body(text: t("widgets.prompt", ["what": what.trimmingCharacters(in: .whitespacesAndNewlines)]), images: [], attachments: []))
                opened = s.id
            } catch {
                self.error = error.localizedDescription
            }
        }
    }
}
