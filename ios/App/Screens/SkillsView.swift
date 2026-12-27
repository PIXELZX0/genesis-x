import GXKit
import SwiftUI
import UniformTypeIdentifiers

/// The organization's skill library.
struct SkillsView: View {
    enum Tab: String { case all, drafts, unused }

    @Environment(AppModel.self) private var app
    @State private var tab: Tab = .all
    @State private var creating = false
    @State private var importing = false
    @State private var opened: String?
    @State private var tick = 0
    @State private var error: String?

    static let staleDays = 30.0

    static func stale(_ s: Skill) -> Bool {
        guard s.status == "active", let d = Fmt.date(s.last_used_at ?? s.created_at) else { return false }
        return Date().timeIntervalSince(d) > staleDays * 86400
    }

    var body: some View {
        let org = app.screenOrg
        Remote(id: "\(org.id)-\(tick)", load: { try await app.api.get("/api/orgs/\(org.id)/skills") as SkillLibrary }) { lib, reload in
            let review = { (s: Skill) in s.status == "draft" || s.pending != nil }
            let rows = lib.skills.filter { tab == .drafts ? review($0) : tab == .unused ? Self.stale($0) : true }
            let drafts = lib.skills.filter(review).count
            List {
                Picker("", selection: $tab) {
                    Text("\(t("skills.all")) · \(lib.skills.count)").tag(Tab.all)
                    Text(drafts > 0 ? "\(t("skills.drafts")) · \(drafts)" : t("skills.drafts")).tag(Tab.drafts)
                    Text(t("skills.unused")).tag(Tab.unused)
                }
                .pickerStyle(.segmented)
                .listRowSeparator(.hidden)
                .gxRow()
                if rows.isEmpty {
                    EmptyState(title: tab == .drafts ? t("skills.noDrafts") : tab == .unused ? t("skills.noUnused") : t("skills.none"),
                               message: tab == .all ? t("skills.noneBody") : nil, systemImage: "book").gxRow()
                }
                ForEach(rows) { s in
                    NavigationLink(value: Route.skill(s.id)) {
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 6) {
                                Text(s.name).font(.mono(14, .medium)).foregroundStyle(GX.text1)
                                if s.status == "draft" { TagView(t("skills.draft"), tone: .warn) }
                                if s.pending != nil { TagView(t("skills.changeProposed"), tone: .warn) }
                                if s.learned_from != nil { TagView(t("skills.learned")) }
                            }
                            Text(s.description).font(.gx(13)).foregroundStyle(GX.text2).lineLimit(2)
                            HStack(spacing: 6) {
                                Image(systemName: s.author_kind == "agent" ? "cpu" : "person").font(.system(size: 10))
                                Text(s.source == "import" && s.author == nil ? t("skills.imported") : s.author ?? "—")
                                Text("· \(s.status == "draft" ? "—" : "\(s.agent_count)") \(t("skills.agents").lowercased())")
                                Text("· " + (s.use_count > 0 ? "\(s.use_count) · \(Fmt.ago(s.last_used_at))" : t("skills.never")))
                            }
                            .font(.gx(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                        }
                        .padding(.vertical, 4)
                    }
                    .gxRow()
                }
                Text(tab == .unused ? t("skills.unusedHelp", ["n": "\(Int(Self.staleDays))"]) : t("skills.help")).font(.gx(12)).foregroundStyle(GX.text3).gxRow()
            }
            .listStyle(.plain)
            .refreshable { await reload() }
            .toolbar {
                if lib.can_create == true {
                    ToolbarItem(placement: .primaryAction) {
                        Menu {
                            Button { creating = true } label: { Label(t("skills.new"), systemImage: "plus") }
                            Button { importing = true } label: { Label(t("skills.import"), systemImage: "square.and.arrow.down") }
                        } label: { Image(systemName: "plus") }
                    }
                }
            }
        }
        .gxBackground()
        .navigationTitle(t("skills.title"))
        .sheet(isPresented: $creating, onDismiss: { tick += 1 }) { NewSkillView { opened = $0 } }
        .fileImporter(isPresented: $importing, allowedContentTypes: [UTType(filenameExtension: "md") ?? .plainText, .plainText]) { result in
            guard case .success(let url) = result else { return }
            Task {
                do {
                    let ok = url.startAccessingSecurityScopedResource()
                    defer { if ok { url.stopAccessingSecurityScopedResource() } }
                    let md = try String(contentsOf: url, encoding: .utf8)
                    let r: Created = try await app.api.post("/api/orgs/\(app.screenOrg.id)/skills", ["skill_md": .string(md)] as JSONValue)
                    tick += 1
                    opened = r.id
                } catch {
                    app.check(error)
                    self.error = error.localizedDescription
                }
            }
        }
        .navigationDestination(item: $opened) { SkillDetailView(id: $0) }
        .errorAlert($error)
    }
}

private struct NewSkillView: View {
    let created: (String) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var description = ""
    @State private var text = ""

    var body: some View {
        SheetStack {
            Form {
                Section {
                    TextField("deploy-preview", text: $name).font(.mono(15)).plainInput()
                        .onChange(of: name) { _, v in name = String(v.lowercased().map { $0.isLetter && $0.isASCII || $0.isNumber || $0 == "-" ? $0 : "-" }) }
                } header: { Text(t("skills.name")) } footer: { Text(t("skills.nameHint")) }
                Section {
                    TextField(t("skills.description"), text: $description, axis: .vertical).lineLimit(1...4)
                } header: { Text(t("skills.description")) } footer: { Text(t("skills.descriptionHint")) }
                Section(t("skills.body")) {
                    TextField(t("skills.bodyPlaceholder"), text: $text, axis: .vertical).font(.mono(13)).lineLimit(10...40)
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("skills.new"))
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: {
                        let r: Created = try await app.api.post("/api/orgs/\(app.screenOrg.id)/skills", ["name": .string(name), "description": .string(description), "body": .string(text)] as JSONValue)
                        dismiss()
                        created(r.id)
                    }) { Text(t("skills.create")).bold() }
                    .disabled(name.isEmpty || description.isEmpty || text.isEmpty)
                }
            }
        }
    }
}

/// A skill's SKILL.md: edit, publish a draft, review a proposed change.
struct SkillDetailView: View {
    let id: String
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var skill: Skill?
    @State private var error: Error?
    @State private var name = ""
    @State private var description = ""
    @State private var text = ""

    var body: some View {
        Group {
            if let s = skill {
                content(s)
            } else if let error {
                ErrorText(error).padding(24)
            } else {
                ProgressView().tint(GX.text2)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .gxBackground()
        .navigationTitle(skill?.name ?? "")
        .inlineTitle()
        .task(id: id) { await load() }
    }

    func load() async {
        do {
            let s: Skill = try await app.api.get("/api/skills/\(id)")
            skill = s
            name = s.name
            description = s.pending?.description ?? s.description
            text = s.pending?.body ?? s.body ?? ""
        } catch {
            app.check(error)
            self.error = error
        }
    }

    var dirty: Bool {
        guard let s = skill else { return false }
        return name != s.name || description != (s.pending?.description ?? s.description) || text != (s.pending?.body ?? s.body ?? "")
    }

    var form: JSONValue { ["name": .string(name), "description": .string(description), "body": .string(text)] }

    @ViewBuilder func content(_ s: Skill) -> some View {
        let review = s.status == "draft" || s.pending != nil
        let edit = s.can_edit == true
        Form {
            if review {
                Section {
                    Label(s.pending != nil ? t("skills.pendingNote", ["agent": s.pending?.agent ?? "—"]) : t("skills.draftNote", ["agent": s.author ?? "—"]), systemImage: "cpu")
                        .font(.gx(13)).foregroundStyle(GX.warn)
                }
                .listRowBackground(GX.warn.opacity(0.08))
            }
            if let from = s.learned_from {
                Section {
                    NavigationLink(value: Route.session(from)) {
                        Label(t("skills.learnedNote"), systemImage: "graduationcap").font(.gx(13)).foregroundStyle(GX.text2)
                    }
                }
            }
            Section("SKILL.md") {
                TextField(t("skills.name"), text: $name).font(.mono(14)).plainInput().disabled(!edit || s.pending != nil)
                TextField(t("skills.description"), text: $description, axis: .vertical).lineLimit(1...4).disabled(!edit)
                TextField("", text: $text, axis: .vertical).font(.mono(12.5)).lineLimit(12...200).disabled(!edit)
            }
            Section(t("skills.details")) {
                LabeledContent(t("skills.source")) {
                    Text((s.source == "import" && s.author == nil ? t("skills.imported") : s.author ?? "—") + " · " + Fmt.dateTime(s.created_at))
                }
                LabeledContent(t("skills.used"), value: s.use_count > 0 ? t("skills.usedTimes", ["n": "\(s.use_count)", "when": Fmt.ago(s.last_used_at)]) : t("skills.never"))
                LabeledContent(t("skills.size"), value: t("skills.sizeValue", ["chars": Fmt.number(text.count), "tokens": Fmt.number((text.count + 3) / 4)]))
            }
            .font(.gx(13.5))
            Section(t("skills.agents")) {
                if s.status == "draft" {
                    Text(t("skills.draftAgents")).foregroundStyle(GX.text3)
                } else if (s.agents ?? []).isEmpty {
                    Text(t("skills.noAgents")).foregroundStyle(GX.text3)
                }
                ForEach(s.status == "draft" ? [] : s.agents ?? []) { a in
                    NavigationLink(value: Route.agent(a.id)) {
                        LabeledContent(a.name, value: a.all ? t("skills.viaAll") : t("skills.chosen"))
                    }
                }
            }
            if edit {
                Section {
                    if review {
                        ActionButton(action: {
                            if dirty && s.pending == nil { let _: JSONValue = try await app.api.patch("/api/skills/\(id)", form) }
                            let _: JSONValue = try await app.api.post("/api/skills/\(id)/publish")
                            if dirty && s.pending != nil { let _: JSONValue = try await app.api.patch("/api/skills/\(id)", form) }
                            await load()
                        }) { Label(t("skills.publish"), systemImage: "checkmark") }
                        ActionButton(t("skills.discard"), role: .destructive) {
                            struct R: Decodable { let deleted: Bool }
                            let r: R = try await app.api.post("/api/skills/\(id)/discard")
                            if r.deleted { dismiss() } else { await load() }
                        }
                    } else {
                        ActionButton(t("common.delete"), role: .destructive, confirm: t("skills.deleteConfirm", ["name": s.name])) {
                            let _: JSONValue = try await app.api.delete("/api/skills/\(id)")
                            dismiss()
                        }
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
        .toolbar {
            if edit && (!review || s.pending == nil) {
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: {
                        let _: JSONValue = try await app.api.patch("/api/skills/\(id)", form)
                        await load()
                    }) { Text(t("common.save")).bold() }
                    .disabled(!dirty)
                }
            }
            ToolbarItem(placement: .secondaryAction) {
                ShareLink(item: "---\nname: \(name)\ndescription: \(description)\n---\n\n\(text)", preview: SharePreview("\(name).md")) {
                    Label(t("skills.export"), systemImage: "square.and.arrow.up")
                }
            }
        }
    }
}

/// Schedules, webhooks and the runs they started, across all agents.
struct AutomationView: View {
    @Environment(AppModel.self) private var app
    @State private var opened: String?

    var body: some View {
        let org = app.screenOrg
        Remote(id: org.id, every: .seconds(10), load: { try await app.api.get("/api/orgs/\(org.id)/automation") as Automation }) { d, reload in
            List {
                Section(t("automation.schedules")) {
                    if d.schedules.isEmpty { EmptyState(title: t("automation.noSchedules"), message: t("automation.noSchedulesBody"), systemImage: "timer") }
                    ForEach(d.schedules) { s in
                        ScheduleRow(s: s, manage: false, showAgent: true, changed: reload) { opened = $0 }
                    }
                }
                .listRowBackground(GX.surface)
                Section(t("automation.webhooks")) {
                    if d.webhooks.isEmpty { EmptyState(title: t("automation.noWebhooks"), message: t("automation.noWebhooksBody"), systemImage: "link") }
                    ForEach(d.webhooks) { w in WebhookRow(w: w, manage: false, showAgent: true, changed: reload) }
                }
                .listRowBackground(GX.surface)
                Section(t("automation.recent")) {
                    if d.runs.isEmpty { EmptyState(title: t("automation.noRuns"), message: t("automation.noRunsBody"), systemImage: "clock") }
                    ForEach(d.runs) { r in
                        NavigationLink(value: Route.session(r.session_id)) {
                            VStack(alignment: .leading, spacing: 4) {
                                HStack {
                                    Text(r.agent).font(.gx(14, .medium))
                                    TagView(L.tr("trigger", r.kind))
                                    Spacer()
                                    StatusLabel(status: GX.sessionStatus(r.status), label: L.tr("status", r.status))
                                }
                                Text(r.title).font(.gx(13)).foregroundStyle(GX.text2).lineLimit(1)
                                Text("\(Fmt.compact(r.tokens ?? 0)) · \(Fmt.ago(r.updated_at))").font(.mono(11)).foregroundStyle(GX.text3)
                            }
                        }
                    }
                }
                .listRowBackground(GX.surface)
            }
            .groupedList()
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.automation"))
        .navigationDestination(item: $opened) { ConversationView(id: $0) }
    }
}
