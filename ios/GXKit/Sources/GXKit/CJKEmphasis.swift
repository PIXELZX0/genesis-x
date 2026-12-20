/// Lets `**bold**` and `~~struck~~` work next to Korean, Chinese and Japanese text.
///
/// CommonMark only lets `**` close after punctuation when a space or more punctuation
/// follows, so `**렌더러(Widget.tsx)**로` keeps its asterisks: Korean puts the particle
/// right after the word. The same goes for `**` opening before punctuation right after
/// a word, as in `이것은**(중요)**`. Apple's Markdown parser follows CommonMark and takes
/// no extensions, so `prepare` puts an invisible `marker` between the punctuation and a
/// delimiter run whose other side is CJK text; the parser then pairs the run as the web
/// panel's remark-cjk-friendly does. Remove every `marker` from the parsed text.
public enum CJKEmphasis {
    /// U+2063 INVISIBLE SEPARATOR: neither space nor punctuation to the parser, and not
    /// something people write.
    public static let marker = "\u{2063}"

    public static func prepare(_ s: String) -> String {
        guard s.contains("*") || s.contains("~"), s.unicodeScalars.contains(where: isCJK) else { return s }
        let cs = Array(s)
        var out = ""
        var i = 0
        while i < cs.count {
            let c = cs[i]
            if c == "\\", i + 1 < cs.count {
                out.append(c)
                out.append(cs[i + 1])
                i += 2
                continue
            }
            let n = run(cs, i)
            if c == "`" {
                // A code span is copied as it is, up to the backtick run of the same length.
                var j = i + n
                while j < cs.count {
                    let m = cs[j] == "`" ? run(cs, j) : 0
                    if m == n { break }
                    j += max(m, 1)
                }
                let end = j < cs.count ? j + n : i + n
                out += String(cs[i..<end])
                i = end
                continue
            }
            if c == "*" || c == "~", i > 0, i + n < cs.count {
                let prev = cs[i - 1], next = cs[i + n]
                if isPunctuation(prev), next.unicodeScalars.first.map(isCJK) == true { out += marker }
                out += String(cs[i..<i + n])
                if isPunctuation(next), prev.unicodeScalars.last.map(isCJK) == true { out += marker }
                i += n
                continue
            }
            out += String(cs[i..<i + n])
            i += n
        }
        return out
    }

    /// How many times `cs[i]` repeats from `i` (1 for any character but `*`, `~` and `` ` ``).
    static func run(_ cs: [Character], _ i: Int) -> Int {
        guard "*~`".contains(cs[i]) else { return 1 }
        var j = i
        while j < cs.count, cs[j] == cs[i] { j += 1 }
        return j - i
    }

    /// Punctuation as CommonMark counts it: ASCII punctuation, or a Unicode punctuation or
    /// symbol character (the spec's newer versions count symbols too; counting them here
    /// only adds a marker that changes nothing).
    static func isPunctuation(_ c: Character) -> Bool {
        guard let u = c.unicodeScalars.last else { return false }
        if u.isASCII { return "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~".unicodeScalars.contains(u) }
        switch u.properties.generalCategory {
        case .connectorPunctuation, .dashPunctuation, .openPunctuation, .closePunctuation,
             .initialPunctuation, .finalPunctuation, .otherPunctuation,
             .mathSymbol, .currencySymbol, .modifierSymbol, .otherSymbol:
            return true
        default:
            return false
        }
    }

    /// Hangul, kana, Han and the CJK and full-width punctuation around them.
    static func isCJK(_ u: Unicode.Scalar) -> Bool {
        switch u.value {
        case 0x1100...0x11FF, 0x2E80...0x9FFF, 0xA960...0xA97F, 0xAC00...0xD7FF,
             0xF900...0xFAFF, 0xFE30...0xFE4F, 0xFF00...0xFFEF, 0x20000...0x3FFFF:
            return true
        default:
            return false
        }
    }
}
