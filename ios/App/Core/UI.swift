import GXKit
import SwiftUI

// Small building blocks shared by every screen, after web/src/components/ui.tsx.

struct StatusDot: View {
    var color: Color
    var size: CGFloat = 7

    init(_ status: String, size: CGFloat = 7) {
        color = GX.status(status)
        self.size = size
    }

    init(color: Color, size: CGFloat = 7) {
        self.color = color
        self.size = size
    }

    var body: some View {
        Circle().fill(color).frame(width: size, height: size)
    }
}

/// Where a run stands, in coloured words; the colour only repeats them.
struct RunState: View {
    let status: String
    var size: CGFloat

    init(_ status: String, size: CGFloat = 13) {
        self.status = status
        self.size = size
    }

    var body: some View {
        Text(runState(status)).font(.gx(size, .medium)).foregroundStyle(GX.runState(status)).lineLimit(1).fixedSize()
    }
}

/// "● running" in mono, as the panel's Status.
struct StatusLabel: View {
    let status: String
    var label: String?

    var body: some View {
        HStack(spacing: 6) {
            StatusDot(status)
            Text(label ?? L.tr("status", status)).font(.mono(12)).foregroundStyle(GX.text2)
        }
    }
}

struct TagView: View {
    enum Tone { case plain, warn, err, ok }
    let text: String
    var tone: Tone = .plain

    init(_ text: String, tone: Tone = .plain) {
        self.text = text
        self.tone = tone
    }

    var color: Color {
        switch tone {
        case .plain: return GX.text2
        case .warn: return GX.warn
        case .err: return GX.err
        case .ok: return GX.ok
        }
    }

    var body: some View {
        Text(text)
            .font(.mono(11.5))
            .foregroundStyle(color)
            .lineLimit(1)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(tone == .plain ? GX.borderStrong : color.opacity(0.5), lineWidth: 1))
    }
}

struct Avatar: View {
    let name: String
    var size: CGFloat = 32

    var body: some View {
        Text(name.prefix(1).uppercased())
            .font(.gx(size * 0.4, .medium))
            .foregroundStyle(GX.text1)
            .frame(width: size, height: size)
            .background(Circle().fill(GX.raised))
    }
}

/// An icon in a rounded square, for list rows.
struct IconTile: View {
    let systemName: String
    var size: CGFloat = 36

    var body: some View {
        Image(systemName: systemName)
            .font(.system(size: size * 0.45))
            .foregroundStyle(GX.text2)
            .frame(width: size, height: size)
            .background(RoundedRectangle(cornerRadius: 9).fill(GX.surface))
            .overlay(RoundedRectangle(cornerRadius: 9).stroke(GX.border, lineWidth: 1))
    }
}

/// "ACTIVE RUNS": the mono caption above a group.
struct SectionLabel: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text.uppercased())
            .font(.mono(11))
            .tracking(0.6)
            .foregroundStyle(GX.text3)
            .accessibilityLabel(text)
            .accessibilityAddTraits(.isHeader)
    }
}

/// The title of a part of a page.
struct SectionTitle: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.gx(17, .semibold, relativeTo: .headline)).foregroundStyle(GX.text1)
            .frame(minHeight: 40)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Rows on one rounded card, with a hairline between them.
struct RowGroup<Item: Identifiable, Row: View>: View {
    let items: [Item]
    @ViewBuilder let row: (Item) -> Row

    var body: some View {
        VStack(spacing: 0) {
            ForEach(items) { item in
                row(item)
                if item.id != items.last?.id { Rectangle().fill(GX.border).frame(height: 1).padding(.leading, 64) }
            }
        }
        .background(RoundedRectangle(cornerRadius: 16).fill(GX.surface))
        .clipShape(RoundedRectangle(cornerRadius: 16))
    }
}

struct EmptyState: View {
    let title: String
    var message: String?
    var systemImage: String = "tray"

    var body: some View {
        VStack(spacing: 8) {
            Image(systemName: systemImage).font(.system(size: 22)).foregroundStyle(GX.text3)
            Text(title).font(.gx(15, .medium)).foregroundStyle(GX.text1).multilineTextAlignment(.center)
            if let message { Text(message).font(.gx(13.5)).foregroundStyle(GX.text2).multilineTextAlignment(.center) }
        }
        .frame(maxWidth: 420)
        .padding(32)
        .frame(maxWidth: .infinity)
    }
}

struct ErrorText: View {
    let message: String

    init(_ error: Error) { message = error.localizedDescription }
    init(_ message: String) { self.message = message }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(systemName: "exclamationmark.circle").font(.system(size: 12)).accessibilityHidden(true)
            Text(message).font(.gx(13)).textSelection(.enabled)
        }
        .foregroundStyle(GX.err)
    }
}

/// A label and a value on one line, as in detail panels.
struct KeyValueRow: View {
    let key: String
    let value: String
    var mono = true

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(key).font(.gx(14)).foregroundStyle(GX.text2)
            Spacer(minLength: 8)
            Text(value).font(mono ? .mono(13) : .gx(14)).foregroundStyle(GX.text1).lineLimit(2).multilineTextAlignment(.trailing).textSelection(.enabled)
        }
    }
}

struct Card<Content: View>: View {
    var padding: CGFloat = 14
    @ViewBuilder let content: Content

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 12).fill(GX.surface))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.border, lineWidth: 1))
    }
}

struct PrimaryButtonStyle: ButtonStyle {
    var full = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.gx(15, .medium))
            .foregroundStyle(enabled ? GX.onInk : GX.text2)
            .padding(.horizontal, 16)
            .padding(.vertical, 11)
            .frame(maxWidth: full ? .infinity : nil, minHeight: 46)
            .background(Capsule().fill(enabled ? GX.ink.opacity(configuration.isPressed ? 0.8 : 1) : GX.borderStrong))
            .contentShape(Capsule())
    }
}

struct SecondaryButtonStyle: ButtonStyle {
    var full = false
    var tone: Color = GX.text1

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.gx(15, .medium))
            .foregroundStyle(tone)
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .frame(maxWidth: full ? .infinity : nil, minHeight: 46)
            .background(Capsule().fill(configuration.isPressed ? GX.raised : Color.clear))
            .overlay(Capsule().stroke(GX.field, lineWidth: 1))
            .contentShape(Capsule())
    }
}

/// A smaller button for rows and cards ("Show code").
struct SmallButtonStyle: ButtonStyle {
    var primary = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.gx(14, .medium))
            .foregroundStyle(primary ? GX.onInk : GX.text1)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(RoundedRectangle(cornerRadius: 7).fill(primary ? GX.ink.opacity(configuration.isPressed ? 0.8 : 1) : (configuration.isPressed ? GX.raised : Color.clear)))
            .overlay(RoundedRectangle(cornerRadius: 7).stroke(primary ? Color.clear : GX.field, lineWidth: 1))
            // Looks small, presses like the others.
            .contentShape(Rectangle().inset(by: -6))
    }
}

/// A button that is only its words or icon, with room around them for a thumb.
struct QuietButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(.horizontal, 8)
            .frame(minWidth: 40, minHeight: 40)
            .background(RoundedRectangle(cornerRadius: 8).fill(configuration.isPressed ? GX.raised : .clear))
            .contentShape(Rectangle())
    }
}

/// A text field in the panel's style, with a label above it.
struct FieldBox<Field: View>: View {
    let label: String
    var hint: String?
    var icon: String?
    @ViewBuilder let field: Field

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.gx(13, .medium)).foregroundStyle(GX.text2)
            HStack(spacing: 8) {
                if let icon { Image(systemName: icon).font(.system(size: 15)).foregroundStyle(GX.text3) }
                field.font(.gx(15)).foregroundStyle(GX.text1).tint(GX.text1)
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 46)
            .background(RoundedRectangle(cornerRadius: GX.radius).fill(GX.surface))
            .overlay(RoundedRectangle(cornerRadius: GX.radius).stroke(GX.field, lineWidth: 1))
            if let hint { Text(hint).font(.gx(12.5)).foregroundStyle(GX.text3) }
        }
    }
}

extension View {
    /// The dark page background behind lists and scroll views.
    func gxBackground() -> some View {
        scrollContentBackground(.hidden).background(GX.bg.ignoresSafeArea())
    }

    /// A list row on the dark background with the panel's separators.
    func gxRow() -> some View {
        listRowBackground(GX.bg).listRowSeparatorTint(GX.border)
    }

    /// A button that shows or hides what is under it: VoiceOver says which it is.
    func opens(_ open: Bool) -> some View {
        accessibilityValue(t(open ? "ios.expanded" : "ios.collapsed"))
    }

    /// Runs `action` and shows its error in an alert; expired sessions sign out.
    func errorAlert(_ error: Binding<String?>) -> some View {
        alert(t("ios.error"), isPresented: Binding(get: { error.wrappedValue != nil }, set: { if !$0 { error.wrappedValue = nil } })) {
            Button(t("common.close"), role: .cancel) {}
        } message: {
            Text(error.wrappedValue ?? "")
        }
    }
}

/// Loads a value, shows progress, errors with a retry, and optionally refreshes it on
/// an interval while on screen. `content` gets the value and a reload action.
struct Remote<T, Content: View>: View {
    var id: AnyHashable = 0
    var every: Duration?
    let load: () async throws -> T
    @ViewBuilder let content: (T, @escaping () async -> Void) -> Content

    @Environment(AppModel.self) private var app
    @State private var value: T?
    @State private var error: Error?

    var body: some View {
        Group {
            if let value {
                content(value, { await reload() })
            } else if let error {
                VStack(spacing: 12) {
                    ErrorText(error)
                    Button(t("ios.retry")) { Task { await reload() } }.buttonStyle(SecondaryButtonStyle())
                }
                .padding(24)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ProgressView().tint(GX.text2).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: id) {
            value = nil
            error = nil
            await reload()
            guard let every else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: every)
                if Task.isCancelled { break }
                await reload(quiet: true)
            }
        }
    }

    func reload(quiet: Bool = false) async {
        do {
            value = try await load()
            error = nil
        } catch is CancellationError {
        } catch {
            app.check(error)
            // A failed background refresh keeps what is shown.
            if !quiet || value == nil { self.error = error }
        }
    }
}

/// A button that runs async work, shows progress while it runs and reports errors.
struct ActionButton<Label: View>: View {
    var role: ButtonRole?
    var confirm: String?
    let action: () async throws -> Void
    @ViewBuilder let label: Label

    @Environment(AppModel.self) private var app
    @State private var running = false
    @State private var error: String?
    @State private var asking = false

    var body: some View {
        Button(role: role) {
            if confirm != nil { asking = true } else { run() }
        } label: {
            if running {
                ProgressView().controlSize(.small).tint(GX.text2)
            } else {
                label
            }
        }
        .disabled(running)
        .confirmationDialog(confirm ?? "", isPresented: $asking, titleVisibility: .visible) {
            Button(t("ios.confirm"), role: role) { run() }
            Button(t("common.cancel"), role: .cancel) {}
        }
        .errorAlert($error)
    }

    func run() {
        running = true
        Task {
            defer { running = false }
            do {
                try await action()
            } catch {
                app.check(error)
                self.error = error.localizedDescription
            }
        }
    }
}

extension ActionButton where Label == Text {
    init(_ title: String, role: ButtonRole? = nil, confirm: String? = nil, action: @escaping () async throws -> Void) {
        self.role = role
        self.confirm = confirm
        self.action = action
        label = Text(title)
    }
}

/// A search field in the panel's style.
struct SearchField: View {
    @Binding var text: String
    var placeholder = t("common.search")

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").font(.system(size: 14)).foregroundStyle(GX.text3)
            TextField(placeholder, text: $text).font(.gx(15)).foregroundStyle(GX.text1).tint(GX.text1)
                .noCapitalization().autocorrectionDisabled()
            if !text.isEmpty {
                Button { text = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(GX.text2).frame(width: 32, height: 40).contentShape(Rectangle()) }
                    .accessibilityLabel(t("ios.clear"))
            }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 44)
        .background(RoundedRectangle(cornerRadius: 12).fill(GX.surface))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.field, lineWidth: 1))
    }
}

/// Copies text and says so for a moment.
struct CopyButton: View {
    let text: String
    var label = t("common.copy")
    @State private var copied = false

    var body: some View {
        Button {
            Clipboard.copy(text)
            copied = true
            Task {
                try? await Task.sleep(for: .seconds(1.5))
                copied = false
            }
        } label: {
            Label(copied ? t("common.copied") : label, systemImage: copied ? "checkmark" : "doc.on.doc")
        }
    }
}

/// Decodes a base64 image from the API.
func decodeImage(_ base64: String) -> PlatformImage? {
    Data(base64Encoded: base64, options: .ignoreUnknownCharacters).flatMap(PlatformImage.init(data:))
}

/// Navigation targets shared by every stack.
enum Route: Hashable {
    case agent(ID)
    case session(ID)
    /// A chat with people.
    case room(ID)
    case computer(ID)
    case skill(ID)
    case widget(ID)
    case section(AppSection)
}

/// The app's areas, as the panel's sidebar.
enum AppSection: String, Hashable, CaseIterable, Identifiable {
    case overview, agents, chat, computers, automation, approvals, skills, widgets, vault
    case account

    var id: String { rawValue }

    var title: String {
        switch self {
        case .overview: return t("nav.overview")
        case .agents: return t("nav.agents")
        case .chat: return t("nav.chat")
        case .computers: return t("nav.vms")
        case .automation: return t("nav.automation")
        case .approvals: return t("nav.approvals")
        case .skills: return t("nav.skills")
        case .widgets: return t("nav.widgets")
        case .vault: return t("nav.vault")
        case .account: return t("ios.account")
        }
    }

    var icon: String {
        switch self {
        case .overview: return "square.grid.2x2"
        case .agents: return "cpu"
        case .chat: return "bubble.left"
        case .computers: return "server.rack"
        case .automation: return "timer"
        case .approvals: return "checkmark.shield"
        case .skills: return "book"
        case .widgets: return "rectangle.grid.2x2"
        case .vault: return "lock"
        case .account: return "person.crop.circle"
        }
    }

    /// The iPad and Mac sidebar, top to bottom. Organization and server settings
    /// (members, providers, plugins, email, API keys, nodes, audit log) are only in the web panel.
    static let main: [AppSection] = [.overview, .agents, .chat, .computers, .automation, .approvals, .skills, .widgets, .vault]
    /// The iPhone's More tab: what the tab bar has no room for.
    static let more: [AppSection] = [.computers, .automation, .skills, .widgets, .vault]
}

extension View {
    /// On a chat's scrolling content: says whether the reader is away from its end.
    func awayFromEnd(_ away: Binding<Bool>) -> some View {
        onGeometryChange(for: Bool.self) { p in
            guard let seen = p.bounds(of: .scrollView) else { return false }
            return p.size.height - seen.maxY > 80
        } action: { away.wrappedValue = $0 }
    }

    /// On a chat's scroll view: the button back to its end, while `shown`.
    func jumpToBottom(_ shown: Bool, action: @escaping () -> Void) -> some View {
        overlay(alignment: .bottom) {
            if shown {
                Button(action: action) {
                    Image(systemName: "arrow.down").font(.system(size: 16, weight: .semibold)).foregroundStyle(GX.text1)
                        .frame(width: 40, height: 40)
                        .background(Circle().fill(GX.raised))
                        .overlay(Circle().stroke(GX.borderStrong, lineWidth: 1))
                        .shadow(color: .black.opacity(0.45), radius: 6, y: 4)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .padding(.bottom, 10)
                .accessibilityLabel(t("chat.toBottom"))
            }
        }
    }
}
