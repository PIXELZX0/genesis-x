// Draws a widget layout (the JSON format in crates/gx-server/src/widgets.rs) with SwiftUI,
// for the Home Screen, the Lock Screen, the Mac desktop and the app's own previews. The
// panel's renderer (web/src/components/widget/Widget.tsx) follows the same rules: stacks hug
// their content unless a spacer or a `grow` child makes them take the room along their
// direction; bars, charts, dividers and lists take the whole width; the top node fills the
// widget. WidgetKit runs no code and no web views, so this is all a widget can be.
import GXKit
import SwiftUI

/// One widget's content in one size, without its background (see `WidgetBackground`).
struct WidgetLayoutView: View {
    let layout: JSONValue
    let data: JSONValue
    let family: WidgetFamilyName

    var body: some View {
        let ctx = WidgetRenderContext(tint: layout["tint"]?.string, mono: family.isAccessory)
        if let node = WidgetTemplate.body(layout, family) {
            WidgetNodeRenderer(ctx: ctx).root(node, scope: data)
        }
    }
}

/// A layout's `background`: a colour or `{ "gradient": [top, …, bottom] }`.
struct WidgetBackground: View {
    let layout: JSONValue

    var body: some View {
        let tint = layout["tint"]?.string
        if let stops = layout["background"]?["gradient"]?.array?.compactMap(\.string), stops.count >= 2 {
            LinearGradient(colors: stops.map { WidgetRenderContext.color($0, tint: tint) }, startPoint: .top, endPoint: .bottom)
        } else if let c = layout["background"]?.string {
            WidgetRenderContext.color(c, tint: tint)
        } else {
            WidgetRenderContext.color("#161616", tint: nil)
        }
    }
}

/// A widget drawn at its real size with its background and corners, as on a Home Screen:
/// for previews in the app.
struct WidgetPreview: View {
    let layout: JSONValue
    let data: JSONValue
    let family: WidgetFamilyName

    var body: some View {
        let size = family.size
        Group {
            switch family {
            case .inline:
                WidgetLayoutView(layout: layout, data: data, family: family)
                    .frame(width: size.width, height: size.height, alignment: .leading)
            case .circular:
                WidgetLayoutView(layout: layout, data: data, family: family)
                    .padding(4)
                    .frame(width: size.width, height: size.height)
                    .background(Circle().fill(.white.opacity(0.14)))
            case .rectangular:
                WidgetLayoutView(layout: layout, data: data, family: family)
                    .padding(8)
                    .frame(width: size.width, height: size.height)
                    .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(.white.opacity(0.14)))
            default:
                WidgetLayoutView(layout: layout, data: data, family: family)
                    .padding(16)
                    .frame(width: size.width, height: size.height)
                    .background(WidgetBackground(layout: layout))
                    .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
            }
        }
        .foregroundStyle(Color(white: 0.98))
        .environment(\.colorScheme, .dark)
    }
}

struct WidgetRenderContext {
    var tint: String?
    /// The Lock Screen: one tint, which the system turns into its own.
    var mono: Bool

    static func color(_ name: String, tint: String?) -> Color {
        guard let hex = WidgetTemplate.hex(name, tint: tint), let c = WidgetTemplate.rgba(hex) else { return Color(white: 0.98) }
        return Color(.sRGB, red: c.0, green: c.1, blue: c.2, opacity: c.3)
    }

    func color(_ v: JSONValue?, _ scope: JSONValue, fallback: String = "primary") -> Color {
        let name = WidgetTemplate.text(WidgetTemplate.resolve(v ?? .string(fallback), scope))
        let n = name.isEmpty ? fallback : name
        if mono { return .white.opacity(n == "secondary" ? 0.7 : n == "tertiary" ? 0.5 : 1) }
        return Self.color(n, tint: tint)
    }
}

/// Turns nodes into views. Recursion goes through `AnyView`, which WidgetKit draws like any other.
struct WidgetNodeRenderer {
    let ctx: WidgetRenderContext

    private static let styles: [String: (CGFloat, Font.Weight)] = [
        "caption": (11, .regular), "footnote": (12.5, .regular), "body": (14, .regular), "headline": (15, .semibold),
        "title": (22, .semibold), "large": (36, .medium), "number": (44, .medium),
    ]
    private static let weights: [String: Font.Weight] = ["regular": .regular, "medium": .medium, "semibold": .semibold, "bold": .bold]

    private func kids(_ n: JSONValue) -> [JSONValue] { n["children"]?.array ?? [] }
    private func type(_ n: JSONValue) -> String { n["type"]?.string ?? "" }
    private func num(_ v: JSONValue?, _ d: Double) -> CGFloat { CGFloat(WidgetTemplate.number(v) ?? d) }

    /// The top node: it fills the widget. A stack starts at its top or leading edge as its
    /// alignment says; anything else is centred.
    func root(_ n: JSONValue, scope: JSONValue) -> some View {
        let align = n["align"]?.string
        let frame: Alignment = switch type(n) {
        case "vstack": align == "center" ? .top : align == "end" ? .topTrailing : .topLeading
        case "hstack": align == "start" ? .topLeading : align == "end" ? .bottomLeading : .leading
        default: .center
        }
        return node(n, scope: scope, axis: nil).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: frame)
    }

    /// `axis` is the direction of the stack the node is in.
    func node(_ n: JSONValue, scope: JSONValue, axis: Axis?) -> AnyView {
        if let cond = n["if"], !WidgetTemplate.truthy(WidgetTemplate.resolve(cond, scope)) { return AnyView(EmptyView()) }
        var v = AnyView(inner(n, scope: scope))
        if let p = WidgetTemplate.number(n["padding"]) { v = AnyView(v.padding(CGFloat(p))) }
        if let bg = n["background"] {
            let r = num(n["radius"], 0)
            v = AnyView(v.background(RoundedRectangle(cornerRadius: r, style: .continuous).fill(ctx.color(bg, scope))))
        }
        if n["grow"]?.bool == true, let axis {
            v = AnyView(axis == .horizontal ? v.frame(maxWidth: .infinity, alignment: .leading) : v.frame(maxHeight: .infinity, alignment: .top))
        }
        return v
    }

    @ViewBuilder
    private func inner(_ n: JSONValue, scope: JSONValue) -> some View {
        let s = { (k: String) in WidgetTemplate.resolve(n[k], scope) }
        switch type(n) {
        case "vstack":
            VStack(alignment: n["align"]?.string == "center" ? .center : n["align"]?.string == "end" ? .trailing : .leading,
                   spacing: num(n["spacing"], 8)) {
                ForEach(Array(kids(n).enumerated()), id: \.offset) { _, c in node(c, scope: scope, axis: .vertical) }
            }
        case "hstack":
            HStack(alignment: n["align"]?.string == "start" ? .top : n["align"]?.string == "end" ? .bottom : .center,
                   spacing: num(n["spacing"], 8)) {
                ForEach(Array(kids(n).enumerated()), id: \.offset) { _, c in node(c, scope: scope, axis: .horizontal) }
            }
        case "zstack":
            ZStack(alignment: n["align"]?.string == "start" ? .topLeading : n["align"]?.string == "end" ? .bottomTrailing : .center) {
                ForEach(Array(kids(n).enumerated()), id: \.offset) { _, c in node(c, scope: scope, axis: nil) }
            }
        case "text":
            styled(Text(WidgetTemplate.text(s("text"))), n, scope)
        case "date":
            styled(date(n, scope), n, scope)
        case "icon":
            let size = num(n["size"], 16)
            Image(systemName: WidgetIcons.symbol(WidgetTemplate.text(s("name"))))
                .font(.system(size: size * 0.85, weight: .medium))
                .foregroundStyle(ctx.color(n["color"], scope))
                .frame(width: size, height: size)
        case "spacer":
            if let size = WidgetTemplate.number(n["size"]) {
                Color.clear.frame(width: CGFloat(size), height: CGFloat(size))
            } else {
                Spacer(minLength: 0)
            }
        case "divider":
            Rectangle()
                .fill(n["color"] == nil ? Color.white.opacity(0.13) : ctx.color(n["color"], scope))
                .frame(maxWidth: .infinity, maxHeight: 1)
                .frame(height: 1)
        case "progress":
            let f = WidgetTemplate.fraction(value: s("value"), min: WidgetTemplate.number(n["min"]) ?? 0, max: WidgetTemplate.number(n["max"]) ?? 1)
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    Capsule().fill(.white.opacity(ctx.mono ? 0.25 : 0.12))
                    Capsule().fill(ctx.color(n["color"], scope, fallback: "accent")).frame(width: g.size.width * CGFloat(f))
                }
            }
            .frame(height: 4)
            .frame(maxWidth: .infinity)
        case "gauge":
            gauge(n, scope)
        case "chart":
            chart(n, scope)
        case "list":
            let items = (s("items")?.array ?? []).prefix(Int(WidgetTemplate.number(n["max"]) ?? 5))
            VStack(alignment: .leading, spacing: num(n["spacing"], 6)) {
                ForEach(Array(items.enumerated()), id: \.offset) { i, item in
                    node(n["item"] ?? .null, scope: Self.scope(scope, item: item, index: i + 1), axis: .vertical)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        default:
            EmptyView()
        }
    }

    /// The data with `item` and `index` added, for a list's rows.
    static func scope(_ data: JSONValue, item: JSONValue, index: Int) -> JSONValue {
        var o = data.object ?? [:]
        o["item"] = item
        o["index"] = .number(Double(index))
        return .object(o)
    }

    private func styled(_ text: Text, _ n: JSONValue, _ scope: JSONValue) -> some View {
        let style = Self.styles[n["style"]?.string ?? "body"] ?? Self.styles["body"]!
        let size = WidgetTemplate.number(n["size"]).map { CGFloat($0) } ?? style.0
        let weight = n["weight"]?.string.flatMap { Self.weights[$0] } ?? style.1
        let mono = n["mono"]?.bool == true
        let lines = WidgetTemplate.number(n["lines"]).map { Int($0) }
        let align: TextAlignment = n["align"]?.string == "center" ? .center : n["align"]?.string == "end" ? .trailing : .leading
        var font = Font.custom(mono ? "Geist Mono" : "Geist", size: size).weight(weight)
        if mono || n["style"]?.string == "number" { font = font.monospacedDigit() }
        return text
            .font(font)
            .tracking(size >= 22 ? -size * 0.02 : 0)
            .foregroundStyle(ctx.color(n["color"], scope))
            .lineLimit(lines.flatMap { $0 > 0 ? $0 : nil })
            .multilineTextAlignment(align)
            .minimumScaleFactor(size >= 22 ? 0.6 : 0.9)
    }

    /// Live dates: timers and relative times count without a new timeline entry.
    private func date(_ n: JSONValue, _ scope: JSONValue) -> Text {
        guard let at = WidgetTemplate.date(WidgetTemplate.resolve(n["at"], scope)) else { return Text("") }
        switch n["format"]?.string ?? "relative" {
        case "timer": return Text(at, style: .timer)
        case "time": return Text(at, style: .time)
        case "date": return Text(at.formatted(.dateTime.month(.abbreviated).day()))
        case "datetime": return Text(at.formatted(.dateTime.month(.abbreviated).day().hour().minute()))
        default: return Text(at, style: .relative)
        }
    }

    private func gauge(_ n: JSONValue, _ scope: JSONValue) -> some View {
        let size = num(n["size"], 56)
        let f = WidgetTemplate.fraction(value: WidgetTemplate.resolve(n["value"], scope), min: WidgetTemplate.number(n["min"]) ?? 0, max: WidgetTemplate.number(n["max"]) ?? 1)
        let line = max(4, (size / 10).rounded())
        let label = WidgetTemplate.text(WidgetTemplate.resolve(n["label"], scope))
        return ZStack {
            Circle().stroke(.white.opacity(ctx.mono ? 0.25 : 0.14), lineWidth: line)
            Circle()
                .trim(from: 0, to: CGFloat(f))
                .stroke(ctx.color(n["color"], scope, fallback: "accent"), style: StrokeStyle(lineWidth: line, lineCap: .round))
                .rotationEffect(.degrees(-90))
            if !label.isEmpty {
                Text(label)
                    .font(.custom("Geist", size: max(10, (size * 0.24).rounded())).weight(.semibold))
                    .foregroundStyle(ctx.mono ? .white : Color(white: 0.98))
                    .minimumScaleFactor(0.6)
                    .lineLimit(1)
                    .padding(line)
            }
        }
        .padding(line / 2)
        .frame(width: size, height: size)
    }

    private func chart(_ n: JSONValue, _ scope: JSONValue) -> some View {
        let values = (WidgetTemplate.resolve(n["values"], scope)?.array ?? []).compactMap { WidgetTemplate.number($0) }.map { CGFloat($0) }
        let h = num(n["height"], 40)
        let color = ctx.color(n["color"], scope, fallback: "accent")
        let lo = values.min() ?? 0
        let span = max((values.max() ?? 0) - lo, CGFloat(1e-9))
        return Group {
            if values.isEmpty {
                Color.clear
            } else if n["kind"]?.string == "bar" {
                HStack(alignment: .bottom, spacing: 2) {
                    ForEach(Array(values.enumerated()), id: \.offset) { _, v in
                        RoundedRectangle(cornerRadius: 1.5).fill(color).frame(height: max(4, (v - lo) / span * h))
                    }
                }
            } else {
                GeometryReader { g in
                    Path { p in
                        for (i, v) in values.enumerated() {
                            let x = values.count > 1 ? g.size.width * CGFloat(i) / CGFloat(values.count - 1) : g.size.width / 2
                            let y = h - 2 - (v - lo) / span * (h - 4)
                            i == 0 ? p.move(to: CGPoint(x: x, y: y)) : p.addLine(to: CGPoint(x: x, y: y))
                        }
                    }
                    .stroke(color, style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                }
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: h)
    }
}
