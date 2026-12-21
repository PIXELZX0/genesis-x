import SwiftUI

/// The watch's design tokens: the "Watch" page of the "Genesis X — iOS app" design
/// (see design/README.md), the panel's monochrome on the watch's black.
enum W {
    static let raised = hex(0x1F1F1F)
    static let borderStrong = hex(0x404040)
    static let text1 = hex(0xFAFAFA)
    static let text2 = hex(0xA3A3A3)
    static let text3 = hex(0x6B6B6B)
    static let ok = hex(0x22C55E)
    static let err = hex(0xEF4444)
    static let run = hex(0x3B82F6)
    static let warn = hex(0xF59E0B)

    /// Rows of a list: agents, approvals.
    static let rowRadius: CGFloat = 14

    private static func hex(_ v: UInt32) -> Color {
        Color(.sRGB, red: Double((v >> 16) & 0xFF) / 255, green: Double((v >> 8) & 0xFF) / 255, blue: Double(v & 0xFF) / 255)
    }
}

extension Font {
    /// Geist, scaled with Dynamic Type relative to `style`.
    static func gx(_ size: CGFloat, _ weight: Font.Weight = .regular, relativeTo style: Font.TextStyle = .body) -> Font {
        .custom(weight.geistName("Geist"), size: size, relativeTo: style)
    }

    /// Geist Mono, for tools, commands and numbers.
    static func mono(_ size: CGFloat, _ weight: Font.Weight = .regular, relativeTo style: Font.TextStyle = .body) -> Font {
        .custom(weight.geistName("GeistMono"), size: size, relativeTo: style)
    }
}

private extension Font.Weight {
    func geistName(_ family: String) -> String {
        switch self {
        case .semibold, .bold, .heavy, .black: return "\(family)-SemiBold"
        case .medium: return "\(family)-Medium"
        default: return "\(family)-Regular"
        }
    }
}

/// The design's buttons: a full-width capsule, filled with `fill`.
struct PillButtonStyle: ButtonStyle {
    var fill: Color = W.raised
    var height: CGFloat = 38

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.gx(14, .medium))
            .foregroundStyle(W.text1)
            .frame(maxWidth: .infinity, minHeight: height)
            .background(Capsule().fill(fill))
            // Disabled buttons keep their look: they show a spinner or say what is going on.
            .opacity(configuration.isPressed ? 0.6 : 1)
            .contentShape(Capsule())
    }
}

extension ButtonStyle where Self == PillButtonStyle {
    static var pill: PillButtonStyle { PillButtonStyle() }
    static func filled(_ fill: Color, height: CGFloat = 38) -> PillButtonStyle { PillButtonStyle(fill: fill, height: height) }
}

extension View {
    /// A list row on the design's raised platter.
    func raisedRow() -> some View {
        listRowBackground(RoundedRectangle(cornerRadius: W.rowRadius).fill(W.raised))
    }
}
