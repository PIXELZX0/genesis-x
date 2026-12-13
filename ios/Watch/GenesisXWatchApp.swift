import GXKit
import SwiftUI

/// Genesis X on the Apple Watch: the agents of the organization the iPhone app is on,
/// chats with them by voice (the organization's speech-to-text model) or dictation,
/// and approvals to decide. The iPhone app gives the watch its sign-in.
@main
struct GenesisXWatchApp: App {
    @State private var model = WatchModel()

    var body: some Scene {
        WindowGroup {
            WatchRoot()
                .environment(model)
                .environment(\.locale, L.locale)
                .tint(.white)
        }
    }
}
