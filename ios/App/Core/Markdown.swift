import SwiftUI

/// Renders the Markdown agents write: headings, lists, quotes, fenced code and
/// paragraphs, with inline styles (bold, italic, code, links) inside each block.
struct MarkdownText: View {
    let text: String
    var size: CGFloat = 15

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
        }
    }

    func inline(_ s: String) -> Text {
        let opts = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace, failurePolicy: .returnPartiallyParsedIfPossible)
        guard var a = try? AttributedString(markdown: s, options: opts) else { return Text(s) }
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
