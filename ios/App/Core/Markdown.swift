import GXKit
import SwiftUI

/// Renders the Markdown agents write: headings, lists, quotes, fenced code, tables and
/// paragraphs, with inline styles (bold, italic, code, links) inside each block.
struct MarkdownText: View {
    let text: String
    var size: CGFloat = 15
    /// The width a table has on screen, measured once it is shown: its columns share it.
    @State private var tableWidth: CGFloat?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(MarkdownBlock.parse(text).enumerated()), id: \.offset) { _, b in
                block(b)
            }
        }
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder func block(_ b: MarkdownBlock) -> some View {
        switch b {
        case .heading(let level, let s):
            inline(s).font(.gx(level <= 1 ? size + 5 : level == 2 ? size + 3 : size + 1, .semibold)).foregroundStyle(GX.text1).padding(.top, 4)
        case .paragraph(let s):
            inline(s).font(.gx(size)).foregroundStyle(GX.text1).lineSpacing(3)
        case .quote(let s):
            inline(s).font(.gx(size)).foregroundStyle(GX.text2).padding(.leading, 12)
                .overlay(alignment: .leading) { Rectangle().fill(GX.borderStrong).frame(width: 2) }
        case .list(let items, let ordered):
            VStack(alignment: .leading, spacing: 5) {
                ForEach(Array(items.enumerated()), id: \.offset) { i, item in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(ordered ? "\(i + 1)." : "•").font(.mono(size - 2)).foregroundStyle(GX.text3)
                            .frame(minWidth: ordered ? 18 : 10, alignment: .trailing)
                        inline(item.text).font(.gx(size)).foregroundStyle(GX.text1)
                    }
                    .padding(.leading, CGFloat(item.indent) * 16)
                }
            }
        case .code(let lang, let s):
            VStack(alignment: .leading, spacing: 0) {
                if !lang.isEmpty {
                    HStack {
                        Text(lang).font(.mono(11)).foregroundStyle(GX.text3)
                        Spacer()
                        CopyButton(text: s).labelStyle(.iconOnly).font(.system(size: 12)).foregroundStyle(GX.text3)
                    }
                    .padding(.horizontal, 12).padding(.top, 8)
                }
                ScrollView(.horizontal, showsIndicators: false) {
                    Text(s).font(.mono(12.5)).foregroundStyle(GX.text1).fixedSize(horizontal: true, vertical: false).padding(12)
                }
            }
            .background(RoundedRectangle(cornerRadius: 8).fill(GX.terminal))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(GX.border, lineWidth: 1))
        case .rule:
            Rectangle().fill(GX.border).frame(height: 1)
        case .table(let header, let align, let rows):
            ScrollView(.horizontal, showsIndicators: false) {
                MarkdownTableLayout(columns: header.count, available: tableWidth) {
                    ForEach(Array(([header] + rows).enumerated()), id: \.offset) { r, row in
                        ForEach(Array(row.enumerated()), id: \.offset) { i, cell in
                            tableCell(cell, align: align[i], header: r == 0)
                        }
                    }
                }
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(GX.border, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8))
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { tableWidth = $0 }
        }
    }

    /// One cell: it fills the width and height the table layout gives it, so the header's
    /// background and the line above each row span the whole row.
    func tableCell(_ s: String, align: MarkdownBlock.Align, header: Bool) -> some View {
        let h: HorizontalAlignment = align == .right ? .trailing : align == .center ? .center : .leading
        return inline(s).font(.gx(size - 1, header ? .semibold : .regular)).foregroundStyle(GX.text1)
            .multilineTextAlignment(align == .right ? .trailing : align == .center ? .center : .leading)
            .padding(.horizontal, 10).padding(.vertical, 7)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: Alignment(horizontal: h, vertical: .top))
            .background(header ? GX.raised : Color.clear)
            .overlay(alignment: .top) {
                if !header { Rectangle().fill(GX.border).frame(height: 1) }
            }
    }

    func inline(_ s: String) -> Text {
        let opts = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace, failurePolicy: .returnPartiallyParsedIfPossible)
        // CJKEmphasis lets `**…)**로` close, as the web panel does; its markers go once parsed.
        guard var a = try? AttributedString(markdown: CJKEmphasis.prepare(s), options: opts) else { return Text(s) }
        while let r = a.range(of: CJKEmphasis.marker) { a.removeSubrange(r) }
        for run in a.runs where run.inlinePresentationIntent?.contains(.code) == true {
            a[run.range].font = .mono(size - 1.5)
            a[run.range].backgroundColor = GX.raised
        }
        for run in a.runs where run.link != nil {
            a[run.range].underlineStyle = .single
        }
        return Text(a)
    }
}

/// Lays a table's cells out row by row. Each column is as wide as its widest cell, up to a
/// cap; when the columns do not fit the width the table has, the wide ones share what is
/// left (TableColumns). Every row is then measured at those widths, so text that wraps
/// makes its row taller instead of running into the next one.
struct MarkdownTableLayout: Layout {
    let columns: Int
    /// The width on screen, when known. Inside a horizontal scroll view the proposal has
    /// no width, so the table is told it, and goes by it alone so that sizing and placing
    /// always agree.
    var available: CGFloat?

    struct Measure {
        var widths: [CGFloat] = []
        var heights: [CGFloat] = []
    }

    func measure(_ subviews: Subviews) -> Measure {
        let n = max(columns, 1)
        var natural = Array(repeating: 0.0, count: n)
        for (i, s) in subviews.enumerated() {
            natural[i % n] = max(natural[i % n], Double(s.sizeThatFits(.unspecified).width))
        }
        let widths = TableColumns.widths(natural: natural, available: available.map(Double.init)).map { CGFloat($0) }
        var heights = Array(repeating: CGFloat(0), count: (subviews.count + n - 1) / n)
        for (i, s) in subviews.enumerated() {
            let size = s.sizeThatFits(ProposedViewSize(width: widths[i % n], height: nil))
            heights[i / n] = max(heights[i / n], size.height)
        }
        return Measure(widths: widths, heights: heights)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let m = measure(subviews)
        return CGSize(width: m.widths.reduce(0, +), height: m.heights.reduce(0, +))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let m = measure(subviews)
        let n = max(columns, 1)
        var y = bounds.minY
        for r in m.heights.indices {
            var x = bounds.minX
            for c in 0..<n {
                let i = r * n + c
                guard i < subviews.count else { break }
                subviews[i].place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: m.widths[c], height: m.heights[r]))
                x += m.widths[c]
            }
            y += m.heights[r]
        }
    }
}

enum MarkdownBlock: Equatable {
    struct Item: Equatable {
        let text: String
        let indent: Int
    }

    case heading(Int, String)
    case paragraph(String)
    case quote(String)
    case list([Item], ordered: Bool)
    case code(String, String)
    case rule
    /// A GitHub-style table: header cells, one alignment per column, then the rows,
    /// each padded or cut to the header's width.
    case table([String], [Align], [[String]])

    enum Align: Equatable {
        case left, center, right
    }

    static func parse(_ text: String) -> [MarkdownBlock] {
        var out: [MarkdownBlock] = []
        var para: [String] = []
        var items: [Item] = []
        var ordered = false
        var quote: [String] = []
        var lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")[...]

        func flush() {
            if !para.isEmpty { out.append(.paragraph(para.joined(separator: "\n"))); para = [] }
            if !items.isEmpty { out.append(.list(items, ordered: ordered)); items = [] }
            if !quote.isEmpty { out.append(.quote(quote.joined(separator: "\n"))); quote = [] }
        }

        while let line = lines.first {
            lines = lines.dropFirst()
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("```") {
                flush()
                let lang = String(trimmed.dropFirst(3)).trimmingCharacters(in: .whitespaces)
                var code: [String] = []
                while let l = lines.first {
                    lines = lines.dropFirst()
                    if l.trimmingCharacters(in: .whitespaces).hasPrefix("```") { break }
                    code.append(l)
                }
                out.append(.code(lang, code.joined(separator: "\n")))
                continue
            }
            if trimmed.isEmpty {
                flush()
                continue
            }
            if trimmed.contains("|"), let sep = lines.first, let align = tableAlign(sep) {
                let header = tableCells(trimmed)
                if header.count == align.count {
                    flush()
                    lines = lines.dropFirst()
                    var rows: [[String]] = []
                    while let l = lines.first {
                        let t = l.trimmingCharacters(in: .whitespaces)
                        if t.isEmpty || !t.contains("|") { break }
                        lines = lines.dropFirst()
                        let cells = tableCells(t)
                        rows.append((0..<header.count).map { $0 < cells.count ? cells[$0] : "" })
                    }
                    out.append(.table(header, align, rows))
                    continue
                }
            }
            if trimmed == "---" || trimmed == "***" || trimmed == "___" {
                flush()
                out.append(.rule)
                continue
            }
            if let h = trimmed.firstIndex(where: { $0 != "#" }), trimmed.hasPrefix("#"), trimmed[h] == " " {
                flush()
                let level = trimmed.distance(from: trimmed.startIndex, to: h)
                out.append(.heading(level, String(trimmed[h...]).trimmingCharacters(in: .whitespaces)))
                continue
            }
            if trimmed.hasPrefix("> ") || trimmed == ">" {
                if !para.isEmpty || !items.isEmpty { flush() }
                quote.append(String(trimmed.dropFirst(trimmed == ">" ? 1 : 2)))
                continue
            }
            let indent = line.prefix { $0 == " " }.count / 2
            if let item = listItem(trimmed) {
                if !para.isEmpty || !quote.isEmpty { flush() }
                if items.isEmpty { ordered = item.ordered }
                items.append(Item(text: item.text, indent: min(indent, 4)))
                continue
            }
            if !items.isEmpty, line.hasPrefix("  ") {
                // A continuation of the last list item.
                let last = items.removeLast()
                items.append(Item(text: last.text + " " + trimmed, indent: last.indent))
                continue
            }
            if !items.isEmpty || !quote.isEmpty { flush() }
            para.append(line)
        }
        flush()
        return out
    }

    /// The cells of a table line, without the outer pipes. A pipe written `\|` or inside
    /// backticks stays in its cell.
    static func tableCells(_ line: String) -> [String] {
        var s = Substring(line.trimmingCharacters(in: .whitespaces))
        if s.hasPrefix("|") { s = s.dropFirst() }
        if s.hasSuffix("|"), !s.hasSuffix("\\|") { s = s.dropLast() }
        var cells: [String] = []
        var cur = ""
        var code = false
        var escaped = false
        for c in s {
            if escaped {
                cur.append(c == "|" ? "|" : "\\\(c)")
                escaped = false
            } else if c == "\\" {
                escaped = true
            } else if c == "`" {
                code.toggle()
                cur.append(c)
            } else if c == "|", !code {
                cells.append(cur.trimmingCharacters(in: .whitespaces))
                cur = ""
            } else {
                cur.append(c)
            }
        }
        if escaped { cur.append("\\") }
        cells.append(cur.trimmingCharacters(in: .whitespaces))
        return cells
    }

    /// The alignments a table's separator line (`|---|:--:|--:|`) sets, or nil when the
    /// line is not one.
    static func tableAlign(_ line: String) -> [Align]? {
        let t = line.trimmingCharacters(in: .whitespaces)
        guard t.contains("-"), t.allSatisfy({ "|:- ".contains($0) }) else { return nil }
        let cells = tableCells(t)
        var out: [Align] = []
        for c in cells {
            let dashes = c.trimmingCharacters(in: CharacterSet(charactersIn: ":"))
            guard !dashes.isEmpty, dashes.allSatisfy({ $0 == "-" }) else { return nil }
            out.append(c.hasPrefix(":") && c.hasSuffix(":") ? .center : c.hasSuffix(":") ? .right : .left)
        }
        // A lone `---` is a rule, not a table.
        return t.contains("|") ? out : nil
    }

    static func listItem(_ s: String) -> (text: String, ordered: Bool)? {
        for m in ["- ", "* ", "+ "] where s.hasPrefix(m) { return (String(s.dropFirst(2)), false) }
        let digits = s.prefix { $0.isNumber }
        if !digits.isEmpty, digits.count <= 3 {
            let rest = s.dropFirst(digits.count)
            if rest.hasPrefix(". ") || rest.hasPrefix(") ") { return (String(rest.dropFirst(2)), true) }
        }
        return nil
    }
}
