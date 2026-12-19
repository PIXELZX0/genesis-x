import GXKit
import SwiftUI

/// Provider kinds the server supports, with what each needs (mirrors web/src/providers.ts).
struct ProviderKind: Identifiable {
    struct Secret {
        let label: String
        let placeholder: String
        var hint: String?
        var optional = false
        var multiline = false
    }

    let id: String
    let label: String
    let sub: String
    let name: String
    let base: String?
    let secret: Secret?
    var region: (placeholder: String, hint: String)?
    let models: (placeholder: String, hint: String)
    /// Set for providers agents cannot chat with: "embeddings" or "speech".
    var only: String?
    /// Not offered under Add provider; still shown for ones that exist (tests).
    var hidden = false

    static func gateway(_ extra: String) -> (placeholder: String, hint: String) { (t("prov.optionalList"), "\(t("prov.gatewayHint")) \(extra)".trimmingCharacters(in: .whitespaces)) }

    /// Built per call so the strings follow the current language.
    static func all() -> [ProviderKind] {
        let key = { (p: String) in Secret(label: t("prov.apiKey"), placeholder: p) }
        return [
            ProviderKind(id: "anthropic", label: "Anthropic", sub: t("prov.sub.anthropic"), name: "Anthropic · prod", base: "https://api.anthropic.com",
                         secret: key("sk-ant-…"), models: ("", t("prov.anthropic.models"))),
            ProviderKind(id: "gemini", label: "Google Gemini", sub: t("prov.sub.gemini"), name: "Gemini", base: "https://generativelanguage.googleapis.com/v1beta",
                         secret: Secret(label: t("prov.apiKey"), placeholder: "AIza…", hint: t("prov.gemini.secretHint")), models: (t("prov.optionalList"), t("prov.gemini.models"))),
            ProviderKind(id: "chatgpt_codex", label: "ChatGPT", sub: t("prov.sub.chatgpt"), name: "ChatGPT", base: nil,
                         secret: Secret(label: t("prov.tokens"), placeholder: #"{ "tokens": { "access_token": "…", "refresh_token": "…" } }"#, hint: t("prov.chatgpt.secretHint"), multiline: true),
                         models: (t("prov.optionalList"), t("prov.chatgpt.models"))),
            ProviderKind(id: "vertex", label: "Vertex AI", sub: t("prov.sub.vertex"), name: "Vertex · prod", base: nil,
                         secret: Secret(label: t("prov.credentials"), placeholder: #"{ "type": "service_account", … }"#, hint: t("prov.vertex.secretHint"), multiline: true),
                         region: ("global", t("prov.vertex.region")), models: (t("prov.optionalList"), t("prov.vertex.models"))),
            ProviderKind(id: "bedrock", label: "Amazon Bedrock", sub: "AWS", name: "Bedrock", base: nil,
                         secret: Secret(label: t("prov.credentials"), placeholder: "ABSK… or AKIA…:secret", hint: t("prov.bedrock.secretHint")),
                         region: ("us-east-1", t("prov.bedrock.region")), models: ("us.anthropic.claude-sonnet-5-5-v1:0", t("prov.bedrock.models"))),
            ProviderKind(id: "openrouter", label: "OpenRouter", sub: "openrouter.ai", name: "OpenRouter", base: "https://openrouter.ai/api",
                         secret: key("sk-or-…"), models: ("anthropic/claude-sonnet-5.5, openai/gpt-5.5", t("prov.openrouter.models"))),
            ProviderKind(id: "opencode_zen", label: "OpenCode Zen", sub: t("prov.sub.zen"), name: "OpenCode Zen", base: "https://opencode.ai/inference",
                         secret: Secret(label: t("prov.apiKey"), placeholder: "sk-…", hint: t("prov.zen.secretHint")), models: gateway(t("prov.zen.models"))),
            ProviderKind(id: "opencode_go", label: "OpenCode Go", sub: t("prov.sub.go"), name: "OpenCode Go", base: "https://opencode.ai/inference/go",
                         secret: Secret(label: t("prov.apiKey"), placeholder: "sk-…", hint: t("prov.go.secretHint")), models: gateway(t("prov.go.models"))),
            ProviderKind(id: "openscale", label: "OpenScale", sub: "openscale.so", name: "OpenScale", base: "https://api.openscale.so",
                         secret: key(""), models: gateway(t("prov.claudeNative"))),
            ProviderKind(id: "orcarouter", label: "OrcaRouter", sub: "orcarouter.ai", name: "OrcaRouter", base: "https://api.orcarouter.ai",
                         secret: key(""), models: gateway(t("prov.orca.models"))),
            ProviderKind(id: "crowllm", label: "CrowLLM", sub: "crowllm.com", name: "CrowLLM", base: "https://crowllm.com",
                         secret: key(""), models: gateway(t("prov.claudeNative"))),
            ProviderKind(id: "experiential", label: "Experiential", sub: "experientiallabs.ai", name: "Experiential", base: "https://api.experientiallabs.ai",
                         secret: key(""), models: gateway(t("prov.claudeNative"))),
            ProviderKind(id: "venice", label: "Venice", sub: t("prov.sub.venice"), name: "Venice", base: "https://api.venice.ai/api",
                         secret: Secret(label: t("prov.apiKey"), placeholder: "", hint: t("prov.venice.secretHint")), models: gateway(t("prov.venice.models"))),
            ProviderKind(id: "openai_compat", label: "OpenAI-compatible", sub: t("prov.sub.compat"), name: t("prov.compat.name"), base: nil,
                         secret: Secret(label: t("prov.apiKey"), placeholder: "", optional: true), models: ("qwen3-coder, llama-3.3-70b", t("prov.compat.models"))),
            ProviderKind(id: "voyage", label: "Voyage AI", sub: t("prov.sub.voyage"), name: "Voyage AI", base: "https://api.voyageai.com",
                         secret: Secret(label: t("prov.apiKey"), placeholder: "pa-…", hint: t("prov.voyage.secretHint")), models: ("", ""), only: "embeddings"),
            ProviderKind(id: "elevenlabs", label: "ElevenLabs", sub: t("prov.sub.elevenlabs"), name: "ElevenLabs", base: "https://api.elevenlabs.io",
                         secret: Secret(label: t("prov.apiKey"), placeholder: "sk_…", hint: t("prov.elevenlabs.secretHint")), models: ("", ""), only: "speech"),
            ProviderKind(id: "echo", label: "Echo", sub: t("prov.sub.echo"), name: "Echo", base: nil, secret: nil, models: ("", ""), hidden: true),
        ]
    }

    static func label(_ id: String) -> String { all().first { $0.id == id }?.label ?? id }
}

/// Model providers and the embedding model for memory search.
struct ProvidersView: View {
    @Environment(AppModel.self) private var app
    @State private var adding = false
    @State private var tests: [String: (ok: Bool?, text: String)] = [:]
    @State private var tick = 0

    var body: some View {
        let org = app.org!
        let admin = app.isAdmin
        Remote(id: "\(org.id)-\(tick)", load: { try await app.api.get("/api/orgs/\(org.id)/providers") as [Provider] }) { list, reload in
            List {
                Section {
                    if list.isEmpty { EmptyState(title: t("providers.none"), message: t("providers.noneBody"), systemImage: "wrench.and.screwdriver") }
                    ForEach(list) { p in
                        VStack(alignment: .leading, spacing: 5) {
                            HStack {
                                Text(p.name).font(.gx(15, .medium))
                                Spacer()
                                Text("\(p.agent_count) \(t("col.agents").lowercased())").font(.mono(11.5)).foregroundStyle(GX.text3)
                            }
                            Text([ProviderKind.label(p.kind), ProviderKind.all().first { $0.id == p.kind }?.only.map { t("providers.use.\($0)") }, p.region, p.base_url, p.key_hint].compactMap { $0 }.joined(separator: " · "))
                                .font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(2)
                            if !p.models.isEmpty { FlowTags(tags: Array(p.models.prefix(3)) + (p.models.count > 3 ? ["+\(p.models.count - 3)"] : [])) }
                            if let r = tests[p.id] {
                                Text(r.text).font(.mono(11.5)).foregroundStyle(r.ok == nil ? GX.text3 : r.ok! ? GX.ok : GX.err)
                            }
                        }
                        .padding(.vertical, 3)
                        .swipeActions {
                            if admin {
                                ActionButton(t("common.delete"), role: .destructive, confirm: t("providers.deleteConfirm", ["name": p.name])) {
                                    let _: JSONValue = try await app.api.delete("/api/providers/\(p.id)")
                                    await reload()
                                }
                                Button(t("providers.test")) { test(p.id) }.tint(GX.run)
                            }
                        }
                        .contextMenu {
                            if admin { Button(t("providers.test")) { test(p.id) } }
                        }
                    }
                } footer: { Text(t("providers.subtitle")) }
                .listRowBackground(GX.surface)
                if !list.isEmpty {
                    EmbeddingSection(providers: list, admin: admin)
                    SpeechSection(providers: list, admin: admin)
                }
            }
            .groupedList()
            .refreshable { await reload() }
        }
        .gxBackground()
        .navigationTitle(t("nav.providers"))
        .toolbar {
            if admin { ToolbarItem(placement: .primaryAction) { Button { adding = true } label: { Image(systemName: "plus") } } }
        }
        .sheet(isPresented: $adding, onDismiss: { tick += 1 }) { AddProviderView() }
    }

    func test(_ id: String) {
        tests[id] = (nil, t("providers.testing"))
        Task {
            struct R: Decodable { let ok: Bool; let error: String?; let latency_ms: Int?; let models: [String]? }
            do {
                let r: R = try await app.api.post("/api/providers/\(id)/test")
                tests[id] = r.ok
                    ? (true, t("providers.ok", ["ms": "\(r.latency_ms ?? 0)"]) + ((r.models ?? []).isEmpty ? "" : t("providers.okModels", ["n": "\(r.models!.count)"])))
                    : (false, t("providers.failed", ["error": r.error ?? ""]))
            } catch {
                tests[id] = (false, t("providers.failed", ["error": error.localizedDescription]))
            }
        }
    }
}

private struct EmbeddingSection: View {
    let providers: [Provider]
    let admin: Bool
    @Environment(AppModel.self) private var app
    @State private var credential = ""
    @State private var model = ""
    @State private var cfg: EmbeddingConfig?
    @State private var dims: Int?

    var body: some View {
        let eligible = providers.filter { $0.embeds == true }
        let picked = providers.first { $0.id == credential }
        let placeholder = picked.flatMap { cfg?.defaults?[$0.kind] ?? nil } ?? t("embeddings.modelPh")
        Section {
            if eligible.isEmpty && credential.isEmpty {
                Text(t("embeddings.none")).font(.gx(13)).foregroundStyle(GX.text2)
            } else {
                Picker(t("embeddings.provider"), selection: Binding(get: { credential }, set: { credential = $0; model = "" })) {
                    Text(t("embeddings.off")).tag("")
                    ForEach(eligible) { Text("\($0.name) · \(ProviderKind.label($0.kind))").tag($0.id) }
                }
                .disabled(!admin)
                TextField(credential.isEmpty ? "" : placeholder, text: $model).font(.mono(13)).plainInput().disabled(!admin || credential.isEmpty)
                if admin {
                    ActionButton(t("common.save")) {
                        struct R: Decodable { let ok: Bool; let dimensions: Int? }
                        let r: R = try await app.api.put("/api/orgs/\(app.org!.id)/embedding", [
                            "credential_id": credential.isEmpty ? .null : .string(credential),
                            "model": model.trimmingCharacters(in: .whitespaces).isEmpty ? .null : .string(model.trimmingCharacters(in: .whitespaces)),
                        ] as JSONValue)
                        dims = r.dimensions
                    }
                }
            }
        } header: {
            HStack {
                Text(t("embeddings.title"))
                Spacer()
                Text(t("embeddings.meta")).font(.mono(10.5)).textCase(nil)
            }
        } footer: { Text(dims.map { t("embeddings.saved", ["dims": "\($0)"]) } ?? t("embeddings.hint")) }
        .listRowBackground(GX.surface)
        .task {
            guard cfg == nil else { return }
            cfg = try? await app.api.get("/api/orgs/\(app.org!.id)/embedding")
            credential = cfg?.credential_id ?? ""
            model = cfg?.model ?? ""
        }
    }
}

/// The organization's speech-to-text model: dictation in chats and the apps, and
/// voice messages to agents' channels.
private struct SpeechSection: View {
    let providers: [Provider]
    let admin: Bool
    @Environment(AppModel.self) private var app
    @State private var credential = ""
    @State private var model = ""
    @State private var liveModel = ""
    @State private var language = ""
    @State private var cfg: SpeechConfig?
    @State private var saved: String?

    var body: some View {
        let eligible = providers.filter { $0.transcribes == true }
        let picked = providers.first { $0.id == credential }
        let defaults = picked.flatMap { cfg?.defaults?[$0.kind] }
        let live = picked?.transcribes_live == true
        Section {
            if eligible.isEmpty && credential.isEmpty {
                Text(t("speech.none")).font(.gx(13)).foregroundStyle(GX.text2)
            } else {
                Picker(t("speech.provider"), selection: Binding(get: { credential }, set: { credential = $0; model = ""; liveModel = "" })) {
                    Text(t("speech.off")).tag("")
                    ForEach(eligible) { Text("\($0.name) · \(ProviderKind.label($0.kind))").tag($0.id) }
                }
                .disabled(!admin)
                if !credential.isEmpty {
                    LabeledContent(t("speech.model")) {
                        TextField(defaults?.model ?? t("speech.modelPh"), text: $model).font(.mono(13)).plainInput().multilineTextAlignment(.trailing).disabled(!admin)
                    }
                    if live {
                        LabeledContent(t("speech.liveModel")) {
                            TextField(defaults?.live_model ?? "", text: $liveModel).font(.mono(13)).plainInput().multilineTextAlignment(.trailing).disabled(!admin)
                        }
                    }
                    LabeledContent(t("speech.language")) {
                        TextField(t("speech.languagePh"), text: $language).font(.mono(13)).plainInput().multilineTextAlignment(.trailing).disabled(!admin)
                    }
                }
                if admin {
                    ActionButton(t("common.save")) {
                        struct R: Decodable { let ok: Bool; let model: String? }
                        let v = { (s: String) -> JSONValue in s.trimmingCharacters(in: .whitespaces).isEmpty ? .null : .string(s.trimmingCharacters(in: .whitespaces)) }
                        let r: R = try await app.api.put("/api/orgs/\(app.org!.id)/speech", [
                            "credential_id": credential.isEmpty ? .null : .string(credential),
                            "model": v(model), "live_model": v(liveModel), "language": v(language),
                        ] as JSONValue)
                        saved = r.model
                        app.speech = nil
                    }
                }
            }
        } header: {
            HStack {
                Text(t("speech.title"))
                Spacer()
                Text(t("speech.meta")).font(.mono(10.5)).textCase(nil)
            }
        } footer: {
            Text([saved.map { t("speech.saved", ["model": $0]) }, t("speech.hint"),
                  picked.map { $0.transcribes_live == true ? t("speech.liveHint") : t("speech.recordOnly", ["name": $0.name]) }]
                .compactMap { $0 }.joined(separator: " "))
        }
        .listRowBackground(GX.surface)
        .task {
            guard cfg == nil else { return }
            cfg = try? await app.api.speechConfig(org: app.org!.id)
            credential = cfg?.credential_id ?? ""
            model = cfg?.model ?? ""
            liveModel = cfg?.live_model ?? ""
            language = cfg?.language ?? ""
        }
    }
}

private struct AddProviderView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var kind = "anthropic"
    @State private var name = ""
    @State private var baseURL = ""
    @State private var region = ""
    @State private var apiKey = ""
    @State private var models = ""
    @State private var customBase = false
    @State private var pasteTokens = false
    @State private var code: DeviceCode?
    @State private var waiting: Task<Void, Never>?
    @State private var error: String?

    struct DeviceCode: Decodable {
        let device_auth_id: String
        let user_code: String
        let interval: Int
        let verification_url: String
    }

    var body: some View {
        let kinds = ProviderKind.all().filter { !$0.hidden }
        let info = kinds.first { $0.id == kind } ?? kinds[0]
        let deviceFlow = kind == "chatgpt_codex" && !pasteTokens
        SheetStack {
            Form {
                Section {
                    Picker(t("common.provider"), selection: Binding(get: { kind }, set: { pick($0) })) {
                        ForEach(kinds) { k in Text(k.label).tag(k.id) }
                    }
                    Text(info.sub).font(.gx(12.5)).foregroundStyle(GX.text3)
                } footer: { Text(t("providers.addSub")) }
                Section {
                    TextField(info.name, text: $name)
                    if let r = info.region {
                        TextField(r.placeholder, text: $region).font(.mono(14)).plainInput()
                    }
                } footer: { if let r = info.region { Text(r.hint) } }
                if kind == "openai_compat" {
                    Section {
                        TextField("http://localhost:11434/v1", text: $baseURL).font(.mono(14)).plainInput().keyboard(.url)
                    } header: { Text(t("providers.baseUrl")) } footer: { Text(t("providers.baseUrlHint")) }
                }
                if deviceFlow {
                    Section {
                        if let c = code {
                            Button { if let u = URL(string: c.verification_url) { openURL(u) } } label: {
                                Text(c.verification_url.replacingOccurrences(of: "https://", with: "")).underline()
                            }
                            HStack {
                                Text(c.user_code).font(.mono(22, .medium)).tracking(2.5)
                                Spacer()
                                CopyButton(text: c.user_code)
                            }
                            HStack(spacing: 6) {
                                ProgressView().controlSize(.mini)
                                Text(t("providers.waitingSignIn")).font(.gx(12.5)).foregroundStyle(GX.text2)
                            }
                        } else {
                            Text(t("providers.signInBody")).font(.gx(13)).foregroundStyle(GX.text2)
                        }
                        Button(t("providers.pasteInstead")) { reset(); pasteTokens = true }.font(.gx(12.5))
                    }
                } else if let s = info.secret {
                    Section {
                        if s.multiline {
                            TextField(s.placeholder, text: $apiKey, axis: .vertical).font(.mono(12.5)).lineLimit(3...10).plainInput()
                        } else {
                            SecureField(s.placeholder, text: $apiKey).font(.mono(14))
                        }
                    } header: { Text(s.optional ? t("providers.optional", ["label": s.label]) : s.label) } footer: { if let h = s.hint { Text(h) } }
                }
                if kind == "echo" {
                    Section { Text(t("providers.echoBody", ["code": "run:"])).font(.gx(13)).foregroundStyle(GX.text2) }
                } else if let only = info.only {
                    Section { Text(t(only == "embeddings" ? "prov.onlyEmbeddings" : "prov.onlySpeech", ["name": info.label])).font(.gx(13)).foregroundStyle(GX.text2) }
                } else {
                    Section {
                        TextField(info.models.placeholder, text: $models).font(.mono(13)).plainInput()
                    } header: { Text(t("col.models")) } footer: { Text(info.models.hint) }
                }
                if let base = info.base {
                    Section {
                        if customBase {
                            TextField(base, text: $baseURL).font(.mono(13)).plainInput().keyboard(.url)
                        } else {
                            Button(t("providers.customEndpoint")) { customBase = true }.font(.gx(13))
                        }
                    } header: { if customBase { Text(t("providers.baseOptional")) } } footer: { if customBase { Text(t("providers.leaveEmptyFor", ["url": base])) } }
                }
            }
            .scrollContentBackground(.hidden)
            .background(GX.bg)
            .navigationTitle(t("providers.add"))
            .inlineTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(t("common.cancel")) { reset(); dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if deviceFlow {
                        ActionButton(action: { try await startSignIn(info) }) { Text(code != nil ? t("providers.waiting") : t("providers.signIn")).bold() }
                            .disabled(code != nil)
                    } else {
                        ActionButton(action: { try await add(info) }) { Text(t("providers.add")).bold() }
                    }
                }
            }
            .errorAlert($error)
        }
        .onDisappear { waiting?.cancel() }
    }

    var modelList: [String] { models.split(whereSeparator: { $0 == "," || $0.isWhitespace }).map(String.init) }

    func pick(_ k: String) {
        kind = k
        customBase = false
        pasteTokens = false
        reset()
    }

    func reset() {
        waiting?.cancel()
        waiting = nil
        code = nil
    }

    func add(_ info: ProviderKind) async throws {
        let n = name.trimmingCharacters(in: .whitespaces).isEmpty ? info.label : name.trimmingCharacters(in: .whitespaces)
        let body: JSONValue = [
            "kind": .string(kind), "name": .string(n),
            "base_url": baseURL.isEmpty ? .null : .string(baseURL), "region": region.isEmpty ? .null : .string(region),
            "api_key": apiKey.isEmpty ? .null : .string(apiKey), "models": .array(modelList.map { .string($0) }),
        ]
        let _: JSONValue = try await app.api.post("/api/orgs/\(app.org!.id)/providers", body)
        dismiss()
    }

    /// ChatGPT device-code sign-in: start, then poll until the server has created the provider.
    func startSignIn(_ info: ProviderKind) async throws {
        let org = app.org!.id
        let c: DeviceCode = try await app.api.post("/api/orgs/\(org)/providers/chatgpt/device")
        code = c
        if let u = URL(string: c.verification_url) { openURL(u) }
        let n = name.trimmingCharacters(in: .whitespaces).isEmpty ? info.label : name.trimmingCharacters(in: .whitespaces)
        let body: JSONValue = ["device_auth_id": .string(c.device_auth_id), "user_code": .string(c.user_code), "name": .string(n), "models": .array(modelList.map { .string($0) })]
        waiting = Task {
            let deadline = Date().addingTimeInterval(15 * 60)
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(max(c.interval, 3)))
                if Task.isCancelled { return }
                if Date() > deadline {
                    code = nil
                    error = t("providers.expired")
                    return
                }
                do {
                    struct R: Decodable { let status: String }
                    let r: R = try await app.api.post("/api/orgs/\(org)/providers/chatgpt/device/poll", body)
                    if r.status == "done" {
                        dismiss()
                        return
                    }
                } catch {
                    code = nil
                    self.error = error.localizedDescription
                    return
                }
            }
        }
    }
}
