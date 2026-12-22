import GXKit
import SwiftUI

// The box a message is written in, on the home page and in chats: the text over a row
// of buttons, each big enough for a thumb.

/// The frame of a message being written; its edge brightens while the keyboard is in it.
struct MessageBox<Content: View>: View {
    let focused: Bool
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) { content }
            .background(RoundedRectangle(cornerRadius: 24).fill(GX.surface))
            .overlay(RoundedRectangle(cornerRadius: 24).stroke(focused ? GX.text2 : GX.field, lineWidth: 1))
    }
}

extension View {
    /// The text of a message, growing up to six lines.
    func messageText() -> some View {
        font(.gx(16))
            .foregroundStyle(GX.text1)
            .tint(GX.text1)
            .lineLimit(1...6)
            .padding(.horizontal, 18)
            .padding(.top, 14)
            .padding(.bottom, 4)
    }
}

/// The face of the round button that sends or stops; 44 points to press, 36 to see.
struct RoundAction: View {
    enum Look { case send, stop }
    var look: Look = .send
    var busy = false
    var enabled = true

    var body: some View {
        Group {
            if busy {
                ProgressView().controlSize(.small).tint(GX.onInk)
            } else if look == .stop {
                RoundedRectangle(cornerRadius: 2).fill(GX.onInk).frame(width: 13, height: 13)
            } else {
                Image(systemName: "arrow.up").font(.system(size: 16, weight: .semibold))
            }
        }
        .foregroundStyle(enabled || busy ? GX.onInk : GX.text2)
        .frame(width: 36, height: 36)
        .background(Circle().fill(enabled || busy ? GX.ink : GX.borderStrong))
        .frame(width: 44, height: 44)
        .contentShape(Rectangle())
    }
}
