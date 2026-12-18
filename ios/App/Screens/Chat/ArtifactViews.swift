import GXKit
import SwiftUI
import WebKit

/// What opens when someone taps an artifact: which one, and the version a card made.
struct ArtifactRef: Identifiable, Hashable {
    let id: String
    let version: Int?
}

/// An artifact call in the conversation (design: 41-iphone-conversation-artifact).
struct ArtifactCardView: View {
    let title: String
    let kind: String
    let meta: String
    let running: Bool
    let open: (() -> Void)?

    var body: some View {
        Button { open?() } label: {
            HStack(spacing: 12) {
                Image(systemName: ArtifactSheet.symbol(kind)).font(.system(size: 16)).foregroundStyle(GX.text1)
                    .frame(width: 40, height: 40).background(RoundedRectangle(cornerRadius: 8).fill(GX.raised))
                VStack(alignment: .leading, spacing: 3) {
                    Text(title.isEmpty ? t("common.untitled") : title).font(.gx(15, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                    Text(running ? t("artifact.writing") : meta).font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                        .opacity(running ? 0.7 : 1)
                }
                Spacer(minLength: 4)
                if running {
                    ProgressView().controlSize(.small).tint(GX.text3)
                } else if open != nil {
                    Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(GX.text3)
                }
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .background(RoundedRectangle(cornerRadius: 10).fill(GX.surface))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(GX.borderStrong, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(open == nil)
        .accessibilityIdentifier("artifact-card")
    }
}

/// One artifact, full screen (design: 42-iphone-artifact): the document or its source,
/// its versions, and sharing.
struct ArtifactSheet: View {
    let ref: ArtifactRef
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var detail: ArtifactDetail?
    @State private var version: Int?
    @State private var tab = 0
    @State private var source: ArtifactSource?
    @State private var sharing = false
    @State private var copied = false
    @State private var error: String?

    static func symbol(_ kind: String) -> String {
        switch kind {
        case "html": return "chevron.left.forwardslash.chevron.right"
        case "react": return "atom"
        case "markdown": return "doc.richtext"
        case "mermaid": return "point.3.connected.trianglepath.dotted"
        case "svg": return "photo"
        default: return "doc.text"
        }
    }

    private var latest: Int { detail?.version ?? 0 }
    private var shown: Int { min(version ?? latest, latest) }

    var body: some View {
        VStack(spacing: 0) {
            if let d = detail {
                HStack(spacing: 10) {
                    Picker("", selection: $tab) {
                        Text(t("artifact.preview")).tag(0)
                        Text(t("artifact.code")).tag(1)
                    }
                    .pickerStyle(.segmented)
                    HStack(spacing: 8) {
                        Button { version = shown - 1 } label: { Image(systemName: "chevron.left") }.disabled(shown <= 1)
                        Menu {
                            ForEach(d.versions.reversed()) { v in
                                let line = "v\(v.version) · \(t("artifact.action.\(v.action)")) · \(Fmt.clock(v.created_at))"
                                Button { version = v.version >= latest ? nil : v.version } label: {
                                    if v.version == shown { Label(line, systemImage: "checkmark") } else { Text(line) }
                                }
                            }
                        } label: {
                            Text("v\(shown)").font(.mono(13)).foregroundStyle(GX.text1)
                        }
                        Button { version = shown + 1 >= latest ? nil : shown + 1 } label: { Image(systemName: "chevron.right") }.disabled(shown >= latest)
                    }
                    .font(.system(size: 14, weight: .semibold)).foregroundStyle(GX.text2)
                    .padding(.horizontal, 10).padding(.vertical, 6)
                    .background(RoundedRectangle(cornerRadius: 9).fill(GX.surface))
                }
                .padding(.horizontal, 16).padding(.bottom, 10)
                if tab == 0 {
                    ArtifactWebView(client: app.api, id: d.id, version: shown).ignoresSafeArea(edges: .bottom)
                } else {
                    ScrollView([.vertical, .horizontal]) {
                        Text(source?.content ?? "").font(.mono(12)).foregroundStyle(GX.text1).textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading).padding(16)
                    }
                    .background(GX.terminal)
                    .task(id: shown) { await loadSource() }
                }
            } else if let error {
                ErrorText(error).padding(24).frame(maxHeight: .infinity)
            } else {
                ProgressView().tint(GX.text2).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(GX.bg.ignoresSafeArea())
        .inlineTitle()
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                Button(t("common.done")) { dismiss() }
            }
            ToolbarItem(placement: .principal) {
                VStack(spacing: 1) {
                    Text(detail?.versions.first { $0.version == shown }?.title ?? detail?.title ?? "").font(.gx(16, .semibold)).foregroundStyle(GX.text1).lineLimit(1)
                    if let d = detail {
                        Text("\(Artifact.label(d.kind, d.language)) · v\(shown)").font(.mono(11)).foregroundStyle(GX.text3)
                    }
                }
            }
            ToolbarItemGroup(placement: .primaryAction) {
                Button {
                    Task { await copy() }
                } label: { Image(systemName: copied ? "checkmark" : "doc.on.doc") }
                    .accessibilityLabel(t("artifact.copy"))
                if detail?.can_manage == true {
                    Button { sharing = true } label: { Image(systemName: "square.and.arrow.up") }
                        .accessibilityLabel(t("artifact.shareButton"))
                        .accessibilityIdentifier("artifact-share")
                } else if let url = detail?.share_url.flatMap(URL.init(string:)) {
                    ShareLink(item: url) { Image(systemName: "square.and.arrow.up") }
                }
            }
        }
        .sheet(isPresented: $sharing) {
            if let d = detail {
                SheetStack { ArtifactShareView(detail: d) { detail = $0 } }
            }
        }
        .task(id: ref.id) {
            version = ref.version
            await load()
        }
    }

    private func load() async {
        do {
            detail = try await app.api.artifact(ref.id)
        } catch {
            app.check(error)
            self.error = error.localizedDescription
        }
    }

    private func loadSource() async {
        guard source?.version != shown else { return }
        source = try? await app.api.artifactSource(ref.id, version: shown)
    }

    private func copy() async {
        if source?.version != shown { await loadSource() }
        guard let text = source?.content else { return }
        #if os(iOS)
        UIPasteboard.general.string = text
        #else
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #endif
        copied = true
        try? await Task.sleep(for: .seconds(1.5))
        copied = false
    }
}

extension Artifact {
    static func label(_ kind: String, _ language: String?) -> String {
        switch kind {
        case "html": return "HTML"
        case "markdown": return "Markdown"
        case "svg": return "SVG"
        case "mermaid": return "Mermaid"
        case "react": return "React"
        default: return language.map { $0.prefix(1).uppercased() + $0.dropFirst() } ?? t("artifact.kind.code")
        }
    }
}

/// Who may open an artifact, and its public link (design: 43-iphone-artifact-share).
struct ArtifactShareView: View {
    let detail: ArtifactDetail
    let changed: (ArtifactDetail) -> Void
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var share = "private"
    @State private var url: String?
    @State private var busy = false
    @State private var copied = false
    @State private var error: String?

    var body: some View {
        List {
            Section(t("artifact.shareSub")) {
                option("private", "lock", t("artifact.share.private"), t("artifact.share.privateSub"))
                option("org", "person.2", t("artifact.share.org", ["org": app.org?.name ?? ""]), t("artifact.share.orgSub"))
                option("public", "globe", t("artifact.share.public"), t("artifact.share.publicSub"))
            }
            if share == "public", let url, let link = URL(string: url) {
                Section {
                    Text(url).font(.mono(13)).foregroundStyle(GX.text1).textSelection(.enabled).lineLimit(2)
                    Button {
                        #if os(iOS)
                        UIPasteboard.general.string = url
                        #else
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(url, forType: .string)
                        #endif
                        copied = true
                    } label: { Label(copied ? t("common.copied") : t("artifact.copyLink"), systemImage: copied ? "checkmark" : "doc.on.doc") }
                    ShareLink(item: link) { Label(t("artifact.shareButton"), systemImage: "square.and.arrow.up") }
                    Button(role: .destructive) { set("public", reset: true) } label: { Text(t("artifact.resetLink")) }
                        .disabled(busy)
                } header: {
                    Text(t("artifact.publicLink"))
                } footer: {
                    Text(t("artifact.shareNote"))
                }
            }
            if let error { ErrorText(error) }
        }
        .groupedList()
        .navigationTitle(t("artifact.shareButton"))
        .inlineTitle()
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button(t("common.done")) { dismiss() } }
        }
        .onAppear {
            share = detail.share
            url = detail.share_url
        }
    }

    private func option(_ id: String, _ icon: String, _ title: String, _ sub: String) -> some View {
        Button { if id != share { set(id) } } label: {
            HStack(spacing: 12) {
                Image(systemName: icon).font(.system(size: 15)).foregroundStyle(GX.text1)
                    .frame(width: 30, height: 30).background(RoundedRectangle(cornerRadius: 7).fill(GX.raised))
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.gx(15.5)).foregroundStyle(GX.text1)
                    Text(sub).font(.gx(12.5)).foregroundStyle(GX.text3)
                }
                Spacer()
                if share == id { Image(systemName: "checkmark").font(.system(size: 15, weight: .semibold)).foregroundStyle(GX.text1) }
            }
        }
        .buttonStyle(.plain)
        .disabled(busy)
        .accessibilityIdentifier("share-\(id)")
    }

    private func set(_ id: String, reset: Bool = false) {
        busy = true
        Task {
            defer { busy = false }
            do {
                let r = try await app.api.shareArtifact(detail.id, share: id, resetLink: reset)
                share = r.share
                url = r.share_url
                copied = false
                error = nil
                if let d = try? await app.api.artifact(detail.id) { changed(d) }
            } catch {
                app.check(error)
                self.error = error.localizedDescription
            }
        }
    }
}

#if os(iOS)
private typealias WebRepresentable = UIViewRepresentable
#else
private typealias WebRepresentable = NSViewRepresentable
#endif

/// The rendered document in a web view of its own, with a throwaway data store. The
/// server serves it under a sandbox policy, so what runs in it cannot use the sign-in.
private struct ArtifactWebView: WebRepresentable {
    let client: GXClient
    let id: String
    let version: Int

    final class Coordinator {
        var loaded: Int?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func make(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        let web = WKWebView(frame: .zero, configuration: config)
        #if os(iOS)
        web.isOpaque = false
        web.backgroundColor = .white
        #endif
        load(web, context.coordinator)
        return web
    }

    func update(_ web: WKWebView, context: Context) {
        if context.coordinator.loaded != version { load(web, context.coordinator) }
    }

    private func load(_ web: WKWebView, _ c: Coordinator) {
        c.loaded = version
        let req = client.artifactDocumentRequest(id, version: version)
        if let cookie = client.webSessionCookie {
            web.configuration.websiteDataStore.httpCookieStore.setCookie(cookie) { web.load(req) }
        } else {
            web.load(req)
        }
    }

    #if os(iOS)
    func makeUIView(context: Context) -> WKWebView { make(context: context) }
    func updateUIView(_ uiView: WKWebView, context: Context) { update(uiView, context: context) }
    #else
    func makeNSView(context: Context) -> WKWebView { make(context: context) }
    func updateNSView(_ nsView: WKWebView, context: Context) { update(nsView, context: context) }
    #endif
}
