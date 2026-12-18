import CoreGraphics
import GXKit
import SwiftUI

/// The characters agents appear as, in the server's order. Assets.xcassets/Characters has a
/// paint map of each, rendered by design/characters/render.sh and colored here.
enum Characters {
    static let all = ["exi", "nova", "puff", "dew", "tofu", "mochi", "boo", "bean"]
    /// Each character's own color, used until someone picks another.
    static let own = [
        "exi": "#f5402c", "nova": "#ffc21a", "puff": "#afcbff", "dew": "#16b8d8",
        "tofu": "#f1dfc0", "mochi": "#ff8db4", "boo": "#9a7bff", "bean": "#2fbf8f",
    ]
    static let colors: [(name: String, hex: String)] = [
        ("red", "#f5402c"), ("orange", "#ff8a3d"), ("yellow", "#ffc21a"), ("green", "#2fbf8f"),
        ("cyan", "#16b8d8"), ("blue", "#4f8dff"), ("sky", "#afcbff"), ("purple", "#9a7bff"),
        ("pink", "#ff8db4"), ("cream", "#f1dfc0"), ("white", "#f7f7f7"), ("black", "#2a2a30"),
    ]

    static func known(_ id: String?) -> String { id.flatMap { all.contains($0) ? $0 : nil } ?? "exi" }
    static func name(_ id: String) -> String { t("character.\(known(id))") }

    /// Red, green and blue of `#rrggbb`, 0 to 1.
    static func rgb(_ hex: String) -> [Double]? {
        guard hex.count == 7, hex.hasPrefix("#"), let v = UInt32(hex.dropFirst(), radix: 16) else { return nil }
        return [16, 8, 0].map { Double((v >> $0) & 255) / 255 }
    }

    static func color(_ hex: String) -> Color {
        let c = rgb(hex) ?? [0, 0, 0]
        return Color(.sRGB, red: c[0], green: c[1], blue: c[2])
    }

    static func hex(_ color: Color) -> String {
        let c = color.resolve(in: EnvironmentValues())
        let byte = { (x: Float) in Int((min(max(x, 0), 1) * 255).rounded()) }
        return String(format: "#%02x%02x%02x", byte(c.red), byte(c.green), byte(c.blue))
    }

    @MainActor private static var painted: [String: Image] = [:]

    /// The picture of a character in a color (its own when nil).
    @MainActor static func picture(_ id: String?, color: String?, blink: Bool) -> Image {
        let c = known(id), body = color.flatMap(rgb) ?? rgb(own[c]!)!
        let file = blink ? "\(c)-blink" : c
        let key = "\(file) \(body)"
        if let done = painted[key] { return done }
        let map = PlatformImage(named: "Characters/\(file)")
        #if os(macOS)
        let source = map?.cgImage(forProposedRect: nil, context: nil, hints: nil)
        #else
        let source = map?.cgImage
        #endif
        guard let source, let out = paint(source, body: body) else { return Image("Characters/\(file)") }
        // Dragging through the color wheel makes many; only a few are ever on screen.
        if painted.count > 200 { painted.removeAll() }
        let image = Image(decorative: out, scale: 1)
        painted[key] = image
        return image
    }

    /// Colors a paint map (see design/characters/render.c): channel = 1.25 * body * R + G + eyes * B.
    /// Premultiplied alpha leaves the formula as it is.
    static func paint(_ map: CGImage, body: [Double]) -> CGImage? {
        let w = map.width, h = map.height
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.draw(map, in: CGRect(x: 0, y: 0, width: w, height: h))
        guard let data = ctx.data else { return nil }
        let linear = body.map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
        // Dark eyes do not show on a dark body.
        let dark = 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2] < 0.05
        let eyes = rgb(dark ? "#f4efe8" : "#17131a")!
        let px = data.bindMemory(to: UInt8.self, capacity: w * h * 4)
        for i in stride(from: 0, to: w * h * 4, by: 4) where px[i + 3] > 0 {
            let r = Double(px[i]), g = Double(px[i + 1]), b = Double(px[i + 2]), a = Double(px[i + 3])
            for k in 0..<3 { px[i + k] = UInt8(min(1.25 * body[k] * r + g + eyes[k] * b, a).rounded()) }
        }
        return ctx.makeImage()
    }
}

/// What an agent looks like.
struct CharacterLook: Hashable {
    let id: String
    let color: String?
}

/// A character, in its own color unless given another. It blinks now and then, and bobs while `working`.
struct CharacterView: View {
    let character: String?
    var color: String?
    var size: CGFloat = 32
    var working = false
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var blink = false
    @State private var up = false

    var body: some View {
        let bobs = working && !still
        Characters.picture(character, color: color, blink: blink)
            .resizable()
            .interpolation(.high)
            .scaledToFit()
            .frame(width: size, height: size)
            .offset(y: bobs ? (up ? -size * 0.06 : size * 0.03) : 0)
            .animation(bobs ? .easeInOut(duration: 0.9).repeatForever(autoreverses: true) : .default, value: up)
            .onAppear { up = bobs }
            .onChange(of: bobs) { up = bobs }
            .task(id: still) {
                guard !still else { blink = false; return }
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(Double.random(in: 3...7)))
                    if Task.isCancelled { break }
                    blink = true
                    try? await Task.sleep(for: .milliseconds(160))
                    blink = false
                }
            }
            .accessibilityHidden(true)
    }
}

/// The character of an agent known by its id; its initial until the character is known
/// (and on servers that have no characters).
struct AgentAvatar: View {
    let id: ID
    let name: String
    var size: CGFloat = 32
    var working = false
    @Environment(AppModel.self) private var app

    var body: some View {
        if let c = app.characters[id] {
            CharacterView(character: c.id, color: c.color, size: size, working: working)
        } else {
            Avatar(name: name, size: size)
        }
    }
}

/// Picks one of the characters.
struct CharacterPicker: View {
    @Binding var selection: String
    var color: String?

    var body: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 4), spacing: 10) {
            ForEach(Characters.all, id: \.self) { c in
                let on = c == selection
                Button { selection = c } label: {
                    CharacterView(character: c, color: color, size: 52)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(RoundedRectangle(cornerRadius: 9).fill(on ? GX.raised : .clear))
                        .overlay(RoundedRectangle(cornerRadius: 9).stroke(on ? GX.ink : GX.border, lineWidth: 1))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Characters.name(c))
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        .padding(.vertical, 4)
    }
}

/// The character's color: its own, one of ours, or any other.
struct CharacterColorPicker: View {
    let character: String
    @Binding var selection: String?

    var body: some View {
        let own = Characters.own[Characters.known(character)]!
        let now = selection == own ? nil : selection
        let others = Characters.colors.filter { $0.hex != own }
        let custom = now != nil && !others.contains { $0.hex == now }
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 7), spacing: 12) {
            swatch(t("color.own"), own, on: now == nil) { selection = nil }
            ForEach(others, id: \.hex) { c in
                swatch(t("color.\(c.name)"), c.hex, on: now == c.hex) { selection = c.hex }
            }
            ColorPicker(t("color.custom"), selection: Binding(
                get: { Characters.color(selection ?? own) },
                set: { selection = Characters.hex($0) }
            ), supportsOpacity: false)
                .labelsHidden()
                .overlay(Circle().stroke(custom ? GX.ink : .clear, lineWidth: 2).padding(-4).allowsHitTesting(false))
        }
        .padding(.vertical, 6)
    }

    func swatch(_ name: String, _ hex: String, on: Bool, pick: @escaping () -> Void) -> some View {
        Button(action: pick) {
            Circle()
                .fill(Characters.color(hex))
                .frame(width: 28, height: 28)
                .overlay(Circle().stroke(on ? GX.ink : .clear, lineWidth: 2).padding(-4))
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(name)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}
