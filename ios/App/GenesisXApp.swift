import GXKit
import SwiftUI

@main
struct GenesisXApp: App {
    @State private var app = AppModel()

    init() {
        Appearance.apply()
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(app)
                .preferredColorScheme(.dark)
                .tint(GX.text1)
                .environment(\.locale, L.locale)
                #if os(macOS)
                .frame(minWidth: 900, minHeight: 600)
                .textFieldStyle(.plain)
                .formStyle(.grouped)
                #endif
                // Redraw everything when the language changes.
                .id(app.lang)
        }
        #if os(macOS)
        .defaultSize(width: 1280, height: 800)
        .commands { AppCommands(app: app) }
        #endif

        #if os(macOS)
        // Genesis X › Settings… (⌘,): the account, organization, language and server.
        Settings {
            SettingsView()
                .environment(app)
                .preferredColorScheme(.dark)
                .tint(GX.text1)
                .environment(\.locale, L.locale)
                .id(app.lang)
        }
        #endif
    }
}

#if os(macOS)
/// The Mac's menu bar: one window, so no New Window; the sidebar can be toggled; the
/// Account menu switches servers and signs out.
struct AppCommands: Commands {
    let app: AppModel

    var body: some Commands {
        CommandGroup(replacing: .newItem) {}
        SidebarCommands()
        CommandMenu(t("ios.account")) {
            Button(t("ios.account.switch")) { app.switchServer() }
                .disabled(app.phase != .ready)
            Button(t("ios.account.signOut")) { Task { await app.signOut() } }
                .disabled(app.phase != .ready)
        }
    }
}

struct SettingsView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        Group {
            if app.phase == .ready {
                NavigationStack { AccountView() }
            } else {
                Text(t("ios.account.signedOut")).font(.gx(14)).foregroundStyle(GX.text2).padding(40)
            }
        }
        .frame(width: 480, height: 560)
        .background(GX.bg)
    }
}
#endif

struct RootView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        ZStack {
            GX.bg.ignoresSafeArea()
            switch app.phase {
            case .launching:
                ProgressView().tint(GX.text2)
            case .connect:
                ConnectView()
            case .signIn(let url, let options):
                SignInView(url: url, options: options)
            case .ready:
                MainView()
            }
        }
        .task { if app.phase == .launching { await app.launch() } }
        #if os(iOS)
        // Agent access answers while the app is open, and briefly after.
        .onChange(of: scenePhase) { _, phase in DeviceBridge.shared.setActive(phase == .active) }
        #endif
    }
}

/// The Genesis X mark.
struct Logo: View {
    var size: CGFloat = 28

    var body: some View {
        Image("Mark").resizable().scaledToFit().frame(width: size, height: size).accessibilityLabel("Genesis X")
    }
}
