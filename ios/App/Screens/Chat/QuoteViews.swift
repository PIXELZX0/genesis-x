import GXKit
import SwiftUI

/// A quoted message: who wrote it and how it starts, behind a bar on the left
/// (design: web 102 and 104). On a person's bubble it is drawn dark on light.
struct QuoteView: View {
    let who: String
    let text: String
    var onInk = false

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(who).font(.gx(12, .semibold)).foregroundStyle(onInk ? Color(hex: 0x404040) : GX.text2).lineLimit(1)
            Text(text).font(.gx(13)).foregroundStyle(onInk ? Color(hex: 0x525252) : GX.text3).lineLimit(2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10).padding(.vertical, 6)
        .background(RoundedRectangle(cornerRadius: 4).fill(onInk ? Color(hex: 0xE9E9E9) : Color(hex: 0x141414)))
        .overlay(alignment: .leading) { Rectangle().fill(onInk ? Color(hex: 0xA3A3A3) : GX.borderStrong).frame(width: 2) }
        .clipShape(RoundedRectangle(cornerRadius: 4))
    }
}

/// A message forwarded from elsewhere: who wrote it, then all of it.
struct ForwardedView: View {
    let from: String
    let text: String
    var onInk = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label(t("chat.forwardedFrom", ["name": from]), systemImage: "arrowshape.turn.up.right")
                .font(.mono(11)).foregroundStyle(onInk ? Color(hex: 0x525252) : GX.text3)
            Text(text).font(.gx(15)).foregroundStyle(onInk ? GX.onInk : GX.text2).textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.leading, 10).padding(.vertical, 4)
        .overlay(alignment: .leading) { Rectangle().fill(onInk ? Color(hex: 0xA3A3A3) : GX.borderStrong).frame(width: 2) }
    }
}

/// The reply quotes and forwarded messages in front of a message.
struct FramingViews: View {
    let framing: [Framing]
    var onInk = false

    var body: some View {
        ForEach(Array(framing.enumerated()), id: \.offset) { _, f in
            switch f {
            case .reply(_, let from, let text): QuoteView(who: from, text: text, onInk: onInk)
            case .forwarded(let from, _, let text): ForwardedView(from: from, text: text, onInk: onInk)
            }
        }
    }
}
