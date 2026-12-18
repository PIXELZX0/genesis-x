// Shared by the app and its widgets: the characters agents appear as, painted in any colour.
import CoreGraphics
import GXKit
import SwiftUI
#if os(macOS)
import AppKit
#else
import UIKit
#endif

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
        #if os(macOS)
        let source = NSImage(named: "Characters/\(file)")?.cgImage(forProposedRect: nil, context: nil, hints: nil)
        #else
        let source = UIImage(named: "Characters/\(file)")?.cgImage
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

