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
                // Redraw everything when the language changes.
                .id(app.lang)
        }
    }
}

struct RootView: View {
    @Environment(AppModel.self) private var app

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
    }
}

/// The Genesis X mark.
struct Logo: View {
    var size: CGFloat = 28

    var body: some View {
        Image("Mark").resizable().scaledToFit().frame(width: size, height: size).accessibilityLabel("Genesis X")
    }
}
