import GXKit
import SwiftUI

/// The same categorical order as the web panel (web/src/components/ContextBreakdown.tsx).
enum ContextColors {
    static func of(_ id: String) -> Color {
        switch id {
        case "system": return Color(hex: 0x338CED)
        case "instructions": return Color(hex: 0xE76624)
        case "skills": return Color(hex: 0x00A888)
        case "memory": return Color(hex: 0xD28E05)
        case "tools": return Color(hex: 0xE24D8B)
        case "summary": return Color(hex: 0x0AAC23)
        case "messages": return Color(hex: 0x9887EF)
        default: return Color(hex: 0xEB6263)
        }
    }
}

/// What fills the model's context: one bar split into parts, then each part with its
/// tokens and share of the window, then the largest tools (design: iPhone 55).
struct ContextSection: View {
    let context: ContextBreakdown

    private func share(_ n: Int) -> String {
        guard context.window > 0 else { return "—" }
        let p = Double(n) / Double(context.window) * 100
        return p > 0 && p < 1 ? "<1%" : "\(Int(p.rounded()))%"
    }

    var body: some View {
        let c = context
        Section {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text(c.model).font(.mono(12)).foregroundStyle(GX.text2).lineLimit(1)
                    Spacer()
                    Text(t("context.used", ["used": Fmt.compact(c.used), "window": Fmt.compact(c.window), "pct": Int((c.usedShare * 100).rounded())]))
                        .font(.mono(12)).foregroundStyle(c.usedShare >= c.compact_at ? GX.warn : GX.text1)
                }
                ContextBar(context: c).frame(height: 8)
            }
            .padding(.vertical, 4)
            ForEach(c.filled, id: \.id) { p in
                row(color: ContextColors.of(p.id), label: L.tr("context.part", p.id), tokens: p.tokens)
            }
            row(color: nil, label: t("context.free"), tokens: c.free)
            row(color: GX.borderStrong, label: t("context.buffer"), tokens: c.buffer)
            if !c.tools.isEmpty {
                DisclosureGroup(t("context.largestTools", ["n": c.tool_count])) {
                    ForEach(c.tools, id: \.name) { tool in
                        HStack {
                            Text(tool.name).font(.mono(12.5)).foregroundStyle(GX.text2)
                            Spacer()
                            Text(Fmt.compact(tool.tokens)).font(.mono(12.5)).foregroundStyle(GX.text3)
                        }
                    }
                }
                .font(.gx(14)).foregroundStyle(GX.text1).tint(GX.text2)
            }
        } header: {
            SectionLabel(t("context.title"))
        } footer: {
            Text(c.reported_input_tokens.map { t("context.noteReported", ["n": Fmt.compact($0), "pct": Int((c.compact_at * 100).rounded())]) }
                ?? t("context.note", ["pct": Int((c.compact_at * 100).rounded())]))
                .font(.gx(12)).foregroundStyle(GX.text3)
        }
        .listRowBackground(GX.surface)
    }

    func row(color: Color?, label: String, tokens: Int) -> some View {
        HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: 2)
                .fill(color ?? .clear)
                .overlay(RoundedRectangle(cornerRadius: 2).stroke(color == nil ? GX.borderStrong : .clear, lineWidth: 1))
                .frame(width: 9, height: 9)
            Text(label).font(.gx(14)).foregroundStyle(GX.text1)
            Spacer()
            Text(Fmt.compact(tokens)).font(.mono(13)).foregroundStyle(GX.text1)
            Text(share(tokens)).font(.mono(12)).foregroundStyle(GX.text3).frame(width: 40, alignment: .trailing)
        }
        .accessibilityElement(children: .combine)
    }
}

/// The parts side by side with 2 pt gaps, then free room, then the compaction buffer.
struct ContextBar: View {
    let context: ContextBreakdown

    var body: some View {
        GeometryReader { g in
            let w = max(1, Double(context.window))
            let gaps = CGFloat(context.filled.count + 1) * 2
            let width = max(0, g.size.width - gaps)
            HStack(spacing: 2) {
                ForEach(context.filled, id: \.id) { p in
                    Rectangle().fill(ContextColors.of(p.id)).frame(width: max(2, width * CGFloat(Double(p.tokens) / w)))
                }
                Rectangle().fill(Color.clear).frame(width: width * CGFloat(Double(context.free) / w))
                Rectangle().fill(GX.borderStrong).frame(width: width * CGFloat(Double(context.buffer) / w))
            }
            .frame(width: g.size.width, alignment: .leading)
            .background(GX.border)
            .clipShape(Capsule())
        }
        .accessibilityElement()
        .accessibilityLabel(t("context.title"))
        .accessibilityValue(context.filled.map { "\(L.tr("context.part", $0.id)) \(Fmt.compact($0.tokens))" }.joined(separator: ", "))
    }
}
