import GXKit
import SwiftUI

/// How the runtime manages the agent: context, policy, approvals, fallbacks, budgets,
/// cache and subagents. Saved together, like the panel's Harness tab.
struct AgentHarnessView: View {
    let store: AgentStore
    @Environment(AppModel.self) private var app
    @State private var h: Harness?
    @State private var saved = false

    static let compactAt: [Double] = [0.5, 0.6, 0.75, 0.9]
    static let tools = ["*", "bash", "read_file", "write_file", "edit_file", "glob", "grep", "browser", "computer", "mcp", "send_email", "read_email", "memory", "long_term_memory", "session_history", "create_computer", "destroy_computer"]

    var body: some View {
        let a = store.agent!
        let ro = a.can_manage == false
        Remote(load: { () async throws -> ([Provider], [Agent]) in
            async let p: [Provider] = app.api.chatProviders(org: app.org!.id)
            async let g: [Agent] = app.api.get("/api/orgs/\(app.org!.id)/agents")
            return try await (p, g)
        }) { data, _ in
            Form {
                if h != nil {
                    Group { sections(a, providers: data.0, agents: data.1) }.disabled(ro)
                }
            }
            .scrollContentBackground(.hidden)
        }
        .gxBackground()
        .navigationTitle(t("agent.tab.harness"))
        .onAppear { if h == nil { h = a.harness ?? Harness() } }
        .toolbar {
            if !ro {
                ToolbarItem(placement: .confirmationAction) {
                    ActionButton(action: {
                        let _: JSONValue = try await app.api.patch("/api/agents/\(a.id)", ["harness": try JSONValue(encoding: h ?? Harness())] as JSONValue)
                        await store.reload(app)
                        h = store.agent?.harness ?? Harness()
                        saved = true
                    }) { Text(saved ? t("agent.saved") : t("common.save")).bold() }
                    .disabled(h == nil || h == (a.harness ?? Harness()))
                }
            }
        }
    }

    var hb: Binding<Harness> { Binding(get: { h ?? Harness() }, set: { h = $0; saved = false }) }

    @ViewBuilder func sections(_ a: Agent, providers: [Provider], agents: [Agent]) -> some View {
        let d = a.harness_defaults
        let at = hb.wrappedValue.compact_at ?? d?.compact_at ?? 0.75

        Section {
            NumberField(t("harness.window"), value: hb.context_window, placeholder: d.map { Fmt.number($0.context_window) } ?? "")
            Picker(t("harness.compactAt"), selection: Binding(get: { at }, set: { hb.wrappedValue.compact_at = $0 })) {
                ForEach(Self.compactAt, id: \.self) { Text(Fmt.percent($0)).tag($0) }
            }
            .pickerStyle(.segmented)
            Toggle(isOn: Binding(get: { hb.wrappedValue.compress_results ?? true }, set: { hb.wrappedValue.compress_results = $0 ? nil : false })) {
                Text(t("harness.compressResults"))
            }
        } header: { Text(t("harness.context")) } footer: {
            Text(t(d?.context_window_source == "provider" ? "harness.windowHintProvider" : "harness.windowHint", ["model": a.model, "n": Fmt.number(d?.context_window ?? 0)]) + "\n" + t("harness.compactBody", ["pct": "\(Int((at * 100).rounded()))"]) + "\n" + t("harness.compressResultsSub"))
        }

        policy

        Section {
            NumberField(t("harness.timeout"), value: hb.approval_timeout_mins, placeholder: "30", unit: t("harness.min"))
            Picker(t("harness.unattended"), selection: Binding(get: { hb.wrappedValue.unattended ?? "wait" }, set: { hb.wrappedValue.unattended = $0 })) {
                Text(t("harness.wait")).tag("wait")
                Text(t("harness.deny")).tag("deny")
            }
        } header: { Text(t("harness.approvals")) } footer: { Text(t("harness.timeoutSub") + " " + t("harness.unattendedSub")) }

        fallbacks(providers)

        Section {
            NumberField(t("harness.maxTurns"), value: hb.max_turns, placeholder: "\(d?.max_turns ?? 0)", allowsUnlimited: true)
            NumberField(t("harness.sessionTokens"), value: hb.session_tokens, placeholder: t("harness.noLimit"))
            NumberField(t("harness.dailyTokens"), value: hb.daily_tokens, placeholder: t("harness.noLimit"))
            let used = (a.usage_today?.input_tokens ?? 0) + (a.usage_today?.output_tokens ?? 0)
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(t("harness.today")).font(.gx(13)).foregroundStyle(GX.text2)
                    Spacer()
                    Text(hb.wrappedValue.daily_tokens.map { t("harness.usedOf", ["used": Fmt.compact(used), "cap": Fmt.compact($0)]) } ?? t("harness.used", ["used": Fmt.compact(used)]))
                        .font(.mono(12)).foregroundStyle(GX.text2)
                }
                if let cap = hb.wrappedValue.daily_tokens, cap > 0 {
                    let f = Double(used) / Double(cap)
                    Bar(value: min(1, f), color: f >= 1 ? GX.err : f >= 0.8 ? GX.warn : GX.text1)
                }
            }
        } header: { Text(t("harness.budgets")) } footer: { Text(t("harness.budgetHelp")) }

        Section {
            Picker(t("harness.cacheTtl"), selection: Binding(get: { hb.wrappedValue.cache_ttl ?? "5m" }, set: { hb.wrappedValue.cache_ttl = $0 == "5m" ? nil : $0 })) {
                Text(t("harness.cache5m")).tag("5m")
                Text(t("harness.cache1h")).tag("1h")
            }
            if let w = a.usage_week {
                let p = w.input_tokens > 0 ? Double(w.cache_read_tokens ?? 0) / Double(w.input_tokens) : 0
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text(t("harness.cacheRead")).font(.gx(13))
                        Spacer()
                        Text(w.input_tokens > 0 ? Fmt.percent(p) : "—").font(.mono(12)).foregroundStyle(GX.text2)
                    }
                    Bar(value: p, color: GX.ok)
                    Text(w.input_tokens > 0 ? t("harness.cacheStats", ["read": Fmt.compact(w.cache_read_tokens ?? 0), "input": Fmt.compact(w.input_tokens), "written": Fmt.compact(w.cache_write_tokens ?? 0)]) : t("harness.cacheNone"))
                        .font(.mono(11.5)).foregroundStyle(GX.text3)
                }
            }
        } header: { Text(t("harness.cache")) } footer: { Text(t("harness.cacheTtlSub") + " " + t("harness.cacheHelp")) }

        subagents(a, agents)
    }

    @ViewBuilder var policy: some View {
        let rules = hb.wrappedValue.policy ?? []
        Section {
            ForEach(Array(rules.enumerated()), id: \.offset) { i, _ in
                let rule = Binding(get: { (hb.wrappedValue.policy ?? [])[safe: i] ?? PolicyRule(tool: "bash", pattern: "", action: .ask) },
                                   set: { var p = hb.wrappedValue.policy ?? []; if i < p.count { p[i] = $0 }; hb.wrappedValue.policy = p })
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        TextField(t("harness.tool"), text: rule.tool).font(.mono(13.5)).plainInput()
                        Menu {
                            ForEach(Self.tools, id: \.self) { tool in Button(tool) { rule.wrappedValue.tool = tool } }
                        } label: { Image(systemName: "chevron.up.chevron.down").font(.system(size: 12)) }
                        ActionPicker(value: rule.action)
                    }
                    TextField("*", text: rule.pattern).font(.mono(12.5)).foregroundStyle(GX.text2).plainInput()
                }
                .deleteMenu { var p = hb.wrappedValue.policy ?? []; if i < p.count { p.remove(at: i) }; hb.wrappedValue.policy = p }
            }
            .onDelete { idx in hb.wrappedValue.policy = rules.enumerated().filter { !idx.contains($0.offset) }.map(\.element) }
            .onMove { from, to in var p = rules; p.move(fromOffsets: from, toOffset: to); hb.wrappedValue.policy = p }
            HStack {
                Text(t("harness.everythingElse")).font(.gx(14)).foregroundStyle(GX.text2)
                Spacer()
                ActionPicker(value: Binding(get: { hb.wrappedValue.policy_default ?? .allow }, set: { hb.wrappedValue.policy_default = $0 }))
            }
            Button { hb.wrappedValue.policy = rules + [PolicyRule(tool: "bash", pattern: "", action: .ask)] } label: { Label(t("harness.addRule"), systemImage: "plus") }
        } header: {
            HStack {
                Text(t("harness.policy"))
                Spacer()
                #if os(iOS)
                if !rules.isEmpty { EditButton().font(.gx(12)) }
                #endif
            }
        } footer: { Text(t("harness.firstMatch") + ". " + t("harness.policyHelp")) }
    }

    @ViewBuilder func fallbacks(_ providers: [Provider]) -> some View {
        let list = hb.wrappedValue.fallbacks ?? []
        Section {
            ForEach(Array(list.enumerated()), id: \.offset) { i, f in
                let fb = Binding(get: { (hb.wrappedValue.fallbacks ?? [])[safe: i] ?? f },
                                 set: { var l = hb.wrappedValue.fallbacks ?? []; if i < l.count { l[i] = $0 }; hb.wrappedValue.fallbacks = l })
                Picker("\(i + 1). " + t("common.provider"), selection: Binding(get: { fb.wrappedValue.credential_id }, set: { id in
                    fb.wrappedValue = Fallback(credential_id: id, model: providers.first { $0.id == id }?.models.first ?? "")
                })) {
                    ForEach(providers) { Text($0.name).tag($0.id) }
                }
                ModelPicker(models: providers.first { $0.id == fb.wrappedValue.credential_id }?.models ?? [], value: fb.model)
                    .deleteMenu { var l = hb.wrappedValue.fallbacks ?? []; if i < l.count { l.remove(at: i) }; hb.wrappedValue.fallbacks = l }
            }
            .onDelete { idx in hb.wrappedValue.fallbacks = list.enumerated().filter { !idx.contains($0.offset) }.map(\.element) }
            if list.count < 5, let first = providers.first {
                Button { hb.wrappedValue.fallbacks = list + [Fallback(credential_id: first.id, model: first.models.first ?? "")] } label: {
                    Label(t("harness.addFallback"), systemImage: "plus")
                }
            }
        } header: { Text(t("harness.fallbacks")) } footer: {
            Text(t("harness.fallbackWhen") + (list.isEmpty ? ". " + t("harness.fallbackHelp") : ""))
        }
    }

    @ViewBuilder func subagents(_ a: Agent, _ agents: [Agent]) -> some View {
        let d = hb.wrappedValue.delegation
        let chosen = d?.agents ?? []
        let others = agents.filter { $0.id != a.id && !chosen.contains($0.id) }
        let setD: (Delegation) -> Void = { hb.wrappedValue.delegation = $0 }
        Section {
            Toggle(isOn: Binding(get: { d != nil }, set: { hb.wrappedValue.delegation = $0 ? Delegation() : nil })) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(t("harness.delegate"))
                    Text(t("harness.delegateSub")).font(.gx(12)).foregroundStyle(GX.text3)
                }
            }
            if let d {
                ForEach(chosen, id: \.self) { id in
                    HStack {
                        Image(systemName: "cpu").foregroundStyle(GX.text3)
                        Text(agents.first { $0.id == id }?.name ?? String(id.prefix(8)))
                        Spacer()
                        Button { var n = d; n.agents = chosen.filter { $0 != id }; setD(n) } label: { Image(systemName: "xmark").foregroundStyle(GX.text3) }
                            .buttonStyle(.plain)
                    }
                }
                if !others.isEmpty {
                    Menu {
                        ForEach(others) { o in Button(o.name) { var n = d; n.agents = chosen + [o.id]; setD(n) } }
                    } label: { Label(t("common.add"), systemImage: "plus") }
                } else if chosen.isEmpty {
                    Text(t("harness.onlyItself")).font(.gx(13)).foregroundStyle(GX.text3)
                }
                NumberField(t("harness.subTurns"), value: Binding(get: { d.max_turns }, set: { var n = d; n.max_turns = $0; setD(n) }), placeholder: "30", allowsUnlimited: true)
                NumberField(t("harness.subTokens"), value: Binding(get: { d.session_tokens }, set: { var n = d; n.session_tokens = $0; setD(n) }), placeholder: t("harness.noLimit"))
            }
        } header: { Text(t("harness.subagents")) } footer: { Text(t("harness.subagentHelp")) }
    }
}

/// allow / ask / deny, colored like the panel.
struct ActionPicker: View {
    @Binding var value: PolicyAction

    var body: some View {
        Menu {
            ForEach(PolicyAction.allCases, id: \.self) { a in Button(L.tr("harness.action", a.rawValue)) { value = a } }
        } label: {
            Text(L.tr("harness.action", value.rawValue))
                .font(.mono(12))
                .foregroundStyle(value == .ask ? GX.warn : value == .deny ? GX.err : GX.text2)
                .padding(.horizontal, 8).padding(.vertical, 3)
                .overlay(RoundedRectangle(cornerRadius: 5).stroke(value == .ask ? GX.warn.opacity(0.6) : value == .deny ? GX.err.opacity(0.6) : GX.borderStrong, lineWidth: 1))
        }
    }
}

/// A whole number with a label; empty means unset.
struct NumberField: View {
    let label: String
    @Binding var value: Int?
    var placeholder = ""
    var unit: String?
    /// Also takes -1, meaning no limit.
    var allowsUnlimited = false
    /// Kept apart from `value` so a lone "-" survives while -1 is typed.
    @State private var draft: String?

    init(_ label: String, value: Binding<Int?>, placeholder: String = "", unit: String? = nil, allowsUnlimited: Bool = false) {
        self.label = label
        _value = value
        self.placeholder = placeholder
        self.unit = unit
        self.allowsUnlimited = allowsUnlimited
    }

    var body: some View {
        HStack {
            Text(label)
            Spacer()
            TextField(placeholder, text: Binding(get: { draft ?? value.map { Fmt.number($0) } ?? "" }, set: { s in
                let digits = s.filter(\.isNumber)
                let negative = allowsUnlimited && s.hasPrefix("-")
                draft = negative && digits.isEmpty ? "-" : nil
                if negative {
                    value = digits == "1" ? -1 : nil
                } else {
                    value = Int(digits).flatMap { $0 > 0 ? $0 : nil }
                }
            }))
            .font(.mono(14)).multilineTextAlignment(.trailing).keyboard(allowsUnlimited ? .signedNumber : .number).frame(maxWidth: 150)
            if let unit { Text(unit).font(.gx(12)).foregroundStyle(GX.text3) }
        }
    }
}

extension Array {
    subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}

/// A thin progress bar.
struct Bar: View {
    let value: Double
    var color: Color = GX.text1

    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule().fill(GX.borderStrong)
                Capsule().fill(color).frame(width: g.size.width * max(0, min(1, value)))
            }
        }
        .frame(height: 4)
    }
}
