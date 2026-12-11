import GXKit
import SwiftUI

// MARK: - Channels

struct Channel: Codable, Hashable, Identifiable {
    let id: String
    let kind: String
    let name: String
    let allowed: [String]
    let groups: Bool
    let enabled: Bool
    let status: String?
    let last_error: String?
    let last_event_at: String?
    let conversations: Int
    let request_url: String?
    /// Telegram, Slack, or the title of a plugin's channel (e.g. Matrix).
    let service: String?

    var serviceName: String { service ?? (kind == "telegram" ? "Telegram" : "Slack") }

    var describe: String {
        let who = !allowed.isEmpty ? (allowed.count == 1 ? t("channels.onePerson") : t("channels.people", ["n": "\(allowed.count)"]))
            : kind == "slack" ? t("channels.anyoneSlack") : t("channels.nobody")
        let where_ = kind == "telegram" ? (groups ? t("channels.tgGroups") : t("channels.tgPrivate"))
            : kind == "slack" ? (groups ? t("channels.slackMentions") : t("channels.slackDms"))
            : (groups ? t("channels.pluginGroups") : t("channels.tgPrivate"))
        return "\(serviceName) · \(where_) · \(who)"
    }
}

struct RefusedUser: Codable, Hashable {
    let channel_id: String
    let user_key: String
    let display: String
    let at: String
}

struct ChannelList: Codable {
    let channels: [Channel]
    let refused: [RefusedUser]
}

/// Telegram and Slack bots that talk to the agent.
struct AgentChannelsView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @State private var adding = false
    @State private var editing: Channel?
    @State private var slackUrl: (name: String, url: String)?
    @State private var tick = 0

    var body: some View {
        let base = "/api/agents/\(agent.id)/channels"
        Remote(id: tick, every: .seconds(10), load: { try await app.api.get(base) as ChannelList }) { d, reload in
            List {
                Section {
                    ForEach(d.channels) { c in
                        VStack(alignment: .leading, spacing: 5) {
                            HStack(spacing: 10) {
                                IconTile(systemName: c.kind == "telegram" ? "paperplane" : c.kind == "slack" ? "number" : "bubble.left.and.bubble.right", size: 30)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(c.name).font(.gx(14.5, .medium))
                                    Text(c.describe).font(.gx(12)).foregroundStyle(GX.text3).lineLimit(2)
                                }
                                Spacer()
                                Toggle("", isOn: Binding(get: { c.enabled }, set: { _ in
                                    Task {
                                        let _: JSONValue? = try? await app.api.patch("\(base)/\(c.id)", ["enabled": .bool(!c.enabled)] as JSONValue)
                                        await reload()
                                    }
                                }))
                                .labelsHidden()
                            }
                            HStack(spacing: 6) {
                                StatusDot(color: !c.enabled ? GX.text3 : c.status == "connected" ? GX.ok : c.status == "error" ? GX.err : GX.warn)
                                Text(!c.enabled ? t("channels.off") : L.tr("channels.status", c.status ?? "starting") + (c.last_event_at.map { " · " + Fmt.ago($0) } ?? ""))
                                    .font(.mono(11)).foregroundStyle(GX.text2)
                            }
                            if c.enabled, c.status == "error", let e = c.last_error { Text(e).font(.mono(11.5)).foregroundStyle(GX.err) }
                        }
                        .padding(.vertical, 3)
                        .contextMenu {
                            Button(t("common.edit")) { editing = c }
                            if let u = c.request_url { Button(t("channels.copyUrl")) { Clipboard.copy(u) } }
                            ActionButton(t("common.delete"), role: .destructive, confirm: t("channels.deleteConfirm", ["name": c.name])) {
                                let _: JSONValue = try await app.api.delete("\(base)/\(c.id)")
                                await reload()
                            }
                        }
                        .swipeActions { Button(t("common.edit")) { editing = c } }
                    }
                    Button { adding = true } label: { Label(t("channels.add"), systemImage: "plus") }
                } header: { Text(t("channels.title")) } footer: { Text("Telegram · Slack") }
                .listRowBackground(GX.surface)

                if !d.refused.isEmpty {
                    Section(t("channels.refused")) {
                        ForEach(d.refused, id: \.self) { r in
                            let ch = d.channels.first { $0.id == r.channel_id }
                            VStack(alignment: .leading, spacing: 4) {
                                Text(r.display).font(.gx(14))
                                Text(t("channels.refusedSub", ["kind": ch?.serviceName ?? "", "id": r.user_key, "bot": ch?.name ?? "", "when": Fmt.ago(r.at)]))
                                    .font(.gx(12)).foregroundStyle(GX.text3)
                            }
                            .swipeActions {
                                ActionButton(t("channels.dismiss")) {
                                    let _: JSONValue = try await app.api.post("\(base)/\(r.channel_id)/dismiss", ["user_key": .string(r.user_key)] as JSONValue)
                                    await reload()
                                }
                                ActionButton(t("channels.allow")) {
                                    let _: JSONValue = try await app.api.post("\(base)/\(r.channel_id)/allow", ["user_key": .string(r.user_key)] as JSONValue)
                                    await reload()
                                }
                                .tint(GX.ok)
                            }
                        }
                    }
                    .listRowBackground(GX.surface)
                }

                Section(t("channels.how")) {
                    Text(t("channels.how1")).font(.gx(13)).foregroundStyle(GX.text2)
                    Text(t("channels.commands")).font(.mono(11.5)).foregroundStyle(GX.text3)
                    Text(t("channels.how2")).font(.gx(13)).foregroundStyle(GX.text2)
                }
                .listRowBackground(GX.surface)
            }
            .groupedList()
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.channels"))
        .disabled(agent.can_manage == false)
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { ChannelForm(agent: agent, channel: nil) { slackUrl = $0 } }
        .sheet(item: $editing, onDismiss: { tick += 1 }) { ChannelForm(agent: agent, channel: $0) { _ in } }
        .alert(t("channels.slackNext"), isPresented: Binding(get: { slackUrl != nil }, set: { if !$0 { slackUrl = nil } })) {
            Button(t("common.copy")) { Clipboard.copy(slackUrl?.url) }
            Button(t("common.done"), role: .cancel) {}
        } message: {
            // Joined rather than added: a chain of + here is too slow for the type checker.
            let parts: [String] = [t("channels.slackNextSub", ["name": slackUrl?.name ?? ""]), slackUrl?.url ?? "", t("channels.slackSetup")]
            Text(parts.joined(separator: "\n\n"))
        }
    }
}

private struct ChannelForm: View {
    let agent: Agent
    let channel: Channel?
    let created: ((name: String, url: String)) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var kind = "telegram"
    @State private var token = ""
    @State private var secret = ""
    @State private var allowed = ""
    @State private var groups = true

    var body: some View {
        let tg = kind == "telegram"
        // A plugin's channel keeps its settings here; they are changed in the web panel.
        let plugin = kind == "plugin"
        let ready = channel != nil || (!token.trimmingCharacters(in: .whitespaces).isEmpty && (tg || !secret.trimmingCharacters(in: .whitespaces).isEmpty))
        SheetStack {
            Form {
                if channel == nil {
                    Section {
                        Picker(t("channels.service"), selection: $kind) {
                            Text("Telegram").tag("telegram")
                            Text("Slack").tag("slack")
                        }
                        .pickerStyle(.segmented)
                    } footer: { Text(t("channels.modalSub", ["name": agent.name])) }
                }
                if !plugin {
                    Section {
                        SecureField(tg ? "8124432210:AAH…" : "xoxb-…", text: $token).font(.mono(14))
                    } header: { Text(t("channels.token")) } footer: { Text(channel != nil ? t("channels.keepToken") : tg ? t("channels.tokenHintTg") : t("channels.tokenHintSlack")) }
                }
                if !tg && !plugin {
                    Section {
                        SecureField("", text: $secret).font(.mono(14))
                    } header: { Text(t("channels.signingSecret")) } footer: { Text(channel != nil ? t("channels.keepToken") : t("channels.signingHint")) }
                }
                Section {
                    TextField(tg ? "518274113, @name" : plugin ? "" : "U024BE7LH", text: $allowed).font(.mono(14)).plainInput()
                } header: { Text(t("channels.allowed")) } footer: { Text(tg ? t("channels.allowedHintTg") : plugin ? t("channels.allowedHintPlugin") : t("channels.allowedHintSlack")) }
                Section {
                    Toggle(isOn: $groups) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(tg ? t("channels.groups") : plugin ? t("channels.rooms") : t("channels.mentions"))
                            Text(tg || plugin ? t("channels.groupsSub") : t("channels.mentionsSub")).font(.gx(12)).foregroundStyle(GX.text3)
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(channel == nil ? t("channels.add") : t("channels.edit"))
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: save) { Text(channel == nil ? t("channels.add") : t("common.save")).bold() }.disabled(!ready)
                }
            }
        }
        .onAppear {
            guard let c = channel else { return }
            kind = c.kind
            allowed = c.allowed.joined(separator: ", ")
            groups = c.groups
        }
    }

    func save() async throws {
        var body: [String: JSONValue] = [
            "kind": .string(kind),
            "allowed": .array(allowed.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.map { .string($0) }),
            "groups": .bool(groups),
        ]
        let tok = token.trimmingCharacters(in: .whitespaces), sec = secret.trimmingCharacters(in: .whitespaces)
        if !tok.isEmpty { body["bot_token"] = .string(tok) }
        if !sec.isEmpty { body["signing_secret"] = .string(sec) }
        let base = "/api/agents/\(agent.id)/channels"
        if let c = channel {
            let _: JSONValue = try await app.api.patch("\(base)/\(c.id)", JSONValue.object(body))
            dismiss()
        } else {
            struct R: Decodable { let name: String; let request_url: String? }
            let r: R = try await app.api.post(base, JSONValue.object(body))
            dismiss()
            if let u = r.request_url { created((r.name, u)) }
        }
    }
}

// MARK: - Evals

struct EvalCheck: Codable, Hashable {
    var type: String
    var value: String
}

struct EvalCase: Codable, Hashable {
    var name: String
    var prompt: String
    var checks: [EvalCheck]
}

struct EvalRunSummary: Codable, Hashable, Identifiable {
    let id: String
    let status: String
    let model: String
    let passed: Int
    let total: Int
    let started_at: String
    let finished_at: String?
}

struct EvalSuite: Codable, Hashable, Identifiable {
    let id: String
    let name: String
    let cases: [EvalCase]
    let updated_at: String
    let last_run: EvalRunSummary?
}

struct EvalResult: Codable, Hashable {
    struct Check: Codable, Hashable {
        let type: String
        let value: String
        let pass: Bool
        let detail: String
    }

    let idx: Int
    let name: String
    let session_id: String?
    let status: String
    let checks: [Check]
    let error: String?
    let tokens: Int?
    let duration_ms: Int?
}

struct EvalRunDetail: Codable, Hashable {
    let id: String
    let status: String
    let model: String
    let results: [EvalResult]
}

enum EvalTypes {
    static let all = ["contains", "not_contains", "regex", "tool", "not_tool", "judge"]
    static func label(_ type: String, _ value: String) -> String { t("evals.check.\(type)", ["value": value]) }
}

/// Score as a bar and "3 / 4".
struct EvalScore: View {
    let passed: Int
    let total: Int

    var body: some View {
        let p = total > 0 ? Double(passed) / Double(total) : 0
        HStack(spacing: 6) {
            Bar(value: p, color: p == 1 ? GX.ok : p == 0 ? GX.err : GX.warn).frame(width: 60)
            Text("\(passed) / \(total)").font(.mono(11.5)).foregroundStyle(GX.text2)
        }
    }
}

/// Suites of prompts with checks, run against the agent.
struct AgentEvalsView: View {
    let agent: Agent
    @Environment(AppModel.self) private var app
    @State private var editing: EvalSuite?
    @State private var adding = false
    @State private var tick = 0

    var body: some View {
        Remote(id: tick, every: .seconds(5), load: { try await app.api.get("/api/agents/\(agent.id)/evals") as [EvalSuite] }) { list, reload in
            List {
                Section {
                    ForEach(list) { s in
                        NavigationLink { EvalSuiteView(agent: agent, suiteId: s.id) } label: {
                            VStack(alignment: .leading, spacing: 4) {
                                HStack {
                                    Text(s.name).font(.mono(14))
                                    Spacer()
                                    if let r = s.last_run { EvalScore(passed: r.passed, total: r.total) }
                                }
                                Text((s.cases.count == 1 ? t("evals.oneCase") : t("evals.cases", ["n": "\(s.cases.count)"])) + " · " +
                                     (s.last_run.map { $0.status == "running" ? t("evals.runningNow") : t("evals.lastRun", ["when": Fmt.ago($0.started_at)]) } ?? t("evals.neverRun")))
                                    .font(.gx(12)).foregroundStyle(s.last_run?.status == "running" ? GX.run : GX.text3)
                            }
                        }
                        .swipeActions {
                            if agent.can_manage != false {
                                ActionButton(t("common.delete"), role: .destructive, confirm: t("evals.deleteConfirm", ["name": s.name])) {
                                    let _: JSONValue = try await app.api.delete("/api/evals/\(s.id)")
                                    await reload()
                                }
                                Button(t("common.edit")) { editing = s }
                                if s.last_run?.status != "running" {
                                    ActionButton(t("evals.run")) {
                                        let _: Created = try await app.api.post("/api/evals/\(s.id)/runs")
                                        await reload()
                                    }
                                    .tint(GX.run)
                                }
                            }
                        }
                    }
                    if agent.can_manage != false {
                        Button { adding = true } label: { Label(t("evals.new"), systemImage: "plus") }
                    }
                } header: { Text(t("evals.suites")) } footer: { if list.isEmpty { Text(t("evals.empty")) } }
                .listRowBackground(GX.surface)

                Section(t("evals.how")) {
                    Text(t("evals.how1")).font(.gx(13)).foregroundStyle(GX.text2)
                    Text(EvalTypes.all.map { t("evals.type.\($0)") }.joined(separator: " · ")).font(.mono(11.5)).foregroundStyle(GX.text3)
                    Text(t("evals.how2")).font(.gx(13)).foregroundStyle(GX.text2)
                }
                .listRowBackground(GX.surface)
            }
            .groupedList()
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.evals"))
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { EvalSuiteForm(agent: agent, suite: nil) }
        .sheet(item: $editing, onDismiss: { tick += 1 }) { EvalSuiteForm(agent: agent, suite: $0) }
    }
}

/// A suite's latest run, results and history.
private struct EvalSuiteView: View {
    let agent: Agent
    let suiteId: String
    @Environment(AppModel.self) private var app

    var body: some View {
        Remote(every: .seconds(2), load: { () async throws -> (EvalSuite?, EvalRunDetail?, [EvalRunSummary]) in
            let suites: [EvalSuite] = try await app.api.get("/api/agents/\(agent.id)/evals")
            let s = suites.first { $0.id == suiteId }
            var run: EvalRunDetail?
            if let r = s?.last_run { run = try await app.api.get("/api/eval-runs/\(r.id)") as EvalRunDetail }
            let history: [EvalRunSummary] = s?.last_run == nil ? [] : try await app.api.get("/api/evals/\(suiteId)/runs")
            return (s, run, history)
        }) { data, reload in
            let (s, run, history) = data
            List {
                if let s {
                    Section {
                        if let run, run.status == "running" {
                            ActionButton(t("evals.cancel"), role: .destructive) {
                                let _: JSONValue = try await app.api.post("/api/eval-runs/\(run.id)/cancel")
                                await reload()
                            }
                        } else if agent.can_manage != false {
                            ActionButton(action: {
                                let _: Created = try await app.api.post("/api/evals/\(s.id)/runs")
                                await reload()
                            }) { Label(t("evals.run"), systemImage: "play") }
                        }
                    }
                    .listRowBackground(GX.surface)
                    if let run, let last = s.last_run {
                        Section([t("evals.runOf", ["name": s.name]), Fmt.ago(last.started_at), run.model].joined(separator: " · ")) {
                            ForEach(run.results, id: \.idx) { x in result(x) }
                        }
                        .listRowBackground(GX.surface)
                    }
                    if !history.isEmpty {
                        Section(t("evals.history", ["name": s.name])) {
                            ForEach(history.prefix(8)) { r in
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(Fmt.clock(r.started_at)).font(.gx(13))
                                        Text(r.model + (r.status != "done" ? " · " + t("evals.status.\(r.status)") : "")).font(.mono(11)).foregroundStyle(GX.text3)
                                    }
                                    Spacer()
                                    EvalScore(passed: r.passed, total: r.total)
                                }
                            }
                        }
                        .listRowBackground(GX.surface)
                    }
                    Section {
                        Button(t("evals.copyJson")) {
                            let data = try? JSONEncoder.pretty.encode(["name": JSONValue.string(s.name), "cases": try JSONValue(encoding: s.cases)])
                            Clipboard.copy(data.flatMap { String(data: $0, encoding: .utf8) })
                        }
                    }
                    .listRowBackground(GX.surface)
                }
            }
            .groupedList()
            .navigationTitle(s?.name ?? "")
        }
        .gxBackground()
        .inlineTitle()
    }

    @ViewBuilder func result(_ x: EvalResult) -> some View {
        let bad = x.status == "fail" || x.status == "error"
        let line = x.error ?? (x.checks.isEmpty
            ? (x.status == "pending" ? t("evals.waiting") : x.status == "running" ? t("evals.running") : t("evals.noChecks"))
            : (x.status == "fail" ? x.checks.filter { !$0.pass } : x.checks).map { EvalTypes.label($0.type, $0.value) + ($0.type == "judge" || !$0.pass ? ": \($0.detail)" : "") }.joined(separator: " · "))
        let row = HStack(alignment: .top, spacing: 10) {
            Group {
                switch x.status {
                case "pass": Image(systemName: "checkmark").foregroundStyle(GX.ok)
                case "fail", "error": Image(systemName: "xmark").foregroundStyle(GX.err)
                case "running": ProgressView().controlSize(.mini)
                default: Image(systemName: "circle").foregroundStyle(GX.text3)
                }
            }
            .font(.system(size: 13, weight: .semibold)).frame(width: 16)
            VStack(alignment: .leading, spacing: 3) {
                Text(x.name).font(.mono(13))
                Text(line).font(.gx(12)).foregroundStyle(bad ? GX.err : GX.text3).lineLimit(4)
                Text([x.tokens.map { Fmt.compact($0) }, x.duration_ms.map { Fmt.duration($0) }].compactMap { $0 }.joined(separator: " · ")).font(.mono(11)).foregroundStyle(GX.text3)
            }
        }
        if let sid = x.session_id {
            NavigationLink(value: Route.session(sid)) { row }
        } else {
            row
        }
    }
}

extension JSONEncoder {
    static var pretty: JSONEncoder {
        let e = JSONEncoder()
        e.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return e
    }
}

private struct EvalSuiteForm: View {
    let agent: Agent
    let suite: EvalSuite?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var cases: [EvalCase] = [EvalCase(name: "case-1", prompt: "", checks: [EvalCheck(type: "contains", value: "")])]
    @State private var importing = false
    @State private var importText = ""

    var body: some View {
        SheetStack {
            Form {
                Section {
                    TextField("release-checks", text: $name).font(.mono(15)).plainInput()
                } header: { Text(t("col.name")) } footer: { Text(t("evals.editSub")) }
                ForEach(cases.indices, id: \.self) { i in
                    Section {
                        TextField("case", text: $cases[i].name).font(.mono(14)).plainInput()
                        TextField(t("evals.promptPh"), text: $cases[i].prompt, axis: .vertical).lineLimit(2...8)
                        ForEach(cases[i].checks.indices, id: \.self) { j in
                            VStack(alignment: .leading) {
                                Picker(t("ios.evals.check"), selection: $cases[i].checks[j].type) {
                                    ForEach(EvalTypes.all, id: \.self) { Text(t("evals.type.\($0)")).tag($0) }
                                }
                                TextField(t("evals.ph.\(cases[i].checks[j].type)"), text: $cases[i].checks[j].value).font(.mono(13)).plainInput()
                            }
                            .deleteMenu { cases[i].checks.remove(at: j) }
                        }
                        .onDelete { cases[i].checks.remove(atOffsets: $0) }
                        Button { cases[i].checks.append(EvalCheck(type: "contains", value: "")) } label: { Label(t("evals.addCheck"), systemImage: "plus") }
                        if cases.count > 1 {
                            Button(t("common.delete"), role: .destructive) { cases.remove(at: i) }
                        }
                    } header: { Text("\(i + 1)") }
                }
                Section {
                    Button { cases.append(EvalCase(name: "case-\(cases.count + 1)", prompt: "", checks: [EvalCheck(type: "contains", value: "")])) } label: {
                        Label(t("evals.addCase"), systemImage: "plus")
                    }
                    if suite == nil { Button(t("evals.import")) { importing = true } }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(suite == nil ? t("evals.new") : t("evals.edit"))
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: save) { Text(t("evals.save")).bold() }.disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .alert(t("evals.import"), isPresented: $importing) {
                TextField("{ \"name\": …, \"cases\": [ … ] }", text: $importText)
                Button(t("common.add")) { importJSON() }
                Button(t("common.cancel"), role: .cancel) {}
            } message: { Text(t("evals.importPrompt")) }
        }
        .onAppear {
            guard let s = suite else { return }
            name = s.name
            if !s.cases.isEmpty { cases = s.cases }
        }
    }

    func importJSON() {
        struct Doc: Decodable { let name: String?; let cases: [EvalCase] }
        guard let data = importText.data(using: .utf8) else { return }
        if let d = try? JSONDecoder().decode(Doc.self, from: data) {
            if let n = d.name { name = n }
            cases = d.cases
        } else if let c = try? JSONDecoder().decode([EvalCase].self, from: data) {
            cases = c
        }
        importText = ""
    }

    func save() async throws {
        var clean = cases
        for i in clean.indices { clean[i].checks = clean[i].checks.filter { !$0.value.trimmingCharacters(in: .whitespaces).isEmpty } }
        let body: JSONValue = ["name": .string(name.trimmingCharacters(in: .whitespaces)), "cases": try JSONValue(encoding: clean)]
        if let s = suite {
            let _: JSONValue = try await app.api.put("/api/evals/\(s.id)", body)
        } else {
            let _: JSONValue = try await app.api.post("/api/agents/\(agent.id)/evals", body)
        }
        dismiss()
    }
}
