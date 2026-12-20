package io.genesisx.app.core

/** The blocks of the Markdown agents write (a port of ios/App/Core/Markdown.swift's MarkdownBlock). */
sealed interface MdBlock {
    data class Heading(val level: Int, val text: String) : MdBlock
    data class Paragraph(val text: String) : MdBlock
    data class Quote(val text: String) : MdBlock
    data class Item(val text: String, val indent: Int)
    data class ListBlock(val items: List<Item>, val ordered: Boolean) : MdBlock
    data class Code(val lang: String, val text: String) : MdBlock
    data object Rule : MdBlock
    enum class Align { Left, Center, Right }
    /** A GitHub-style table, each row padded or cut to the header's width. */
    data class Table(val header: List<String>, val align: List<Align>, val rows: List<List<String>>) : MdBlock

    companion object {
        fun parse(text: String): List<MdBlock> {
            val out = mutableListOf<MdBlock>()
            val para = mutableListOf<String>()
            val items = mutableListOf<Item>()
            var ordered = false
            val quote = mutableListOf<String>()
            val lines = text.replace("\r\n", "\n").split("\n")
            var i = 0

            fun flush() {
                if (para.isNotEmpty()) { out += Paragraph(para.joinToString("\n")); para.clear() }
                if (items.isNotEmpty()) { out += ListBlock(items.toList(), ordered); items.clear() }
                if (quote.isNotEmpty()) { out += Quote(quote.joinToString("\n")); quote.clear() }
            }

            while (i < lines.size) {
                val line = lines[i++]
                val trimmed = line.trim()
                if (trimmed.startsWith("```")) {
                    flush()
                    val lang = trimmed.drop(3).trim()
                    val code = mutableListOf<String>()
                    while (i < lines.size) {
                        val l = lines[i++]
                        if (l.trim().startsWith("```")) break
                        code += l
                    }
                    out += Code(lang, code.joinToString("\n"))
                    continue
                }
                if (trimmed.isEmpty()) { flush(); continue }
                if (trimmed.contains("|") && i < lines.size) {
                    val align = tableAlign(lines[i])
                    val header = tableCells(trimmed)
                    if (align != null && header.size == align.size) {
                        flush()
                        i++
                        val rows = mutableListOf<List<String>>()
                        while (i < lines.size) {
                            val t = lines[i].trim()
                            if (t.isEmpty() || !t.contains("|")) break
                            i++
                            val cells = tableCells(t)
                            rows += header.indices.map { cells.getOrElse(it) { "" } }
                        }
                        out += Table(header, align, rows)
                        continue
                    }
                }
                if (trimmed == "---" || trimmed == "***" || trimmed == "___") { flush(); out += Rule; continue }
                val hashes = trimmed.takeWhile { it == '#' }.length
                if (hashes in 1..6 && trimmed.length > hashes && trimmed[hashes] == ' ') {
                    flush()
                    out += Heading(hashes, trimmed.drop(hashes).trim())
                    continue
                }
                if (trimmed.startsWith("> ") || trimmed == ">") {
                    if (para.isNotEmpty() || items.isNotEmpty()) flush()
                    quote += trimmed.drop(if (trimmed == ">") 1 else 2)
                    continue
                }
                val indent = line.takeWhile { it == ' ' }.length / 2
                val item = listItem(trimmed)
                if (item != null) {
                    if (para.isNotEmpty() || quote.isNotEmpty()) flush()
                    if (items.isEmpty()) ordered = item.second
                    items += Item(item.first, minOf(indent, 4))
                    continue
                }
                if (items.isNotEmpty() && line.startsWith("  ")) {
                    // A continuation of the last list item.
                    val last = items.removeAt(items.size - 1)
                    items += Item(last.text + " " + trimmed, last.indent)
                    continue
                }
                if (items.isNotEmpty() || quote.isNotEmpty()) flush()
                para += line
            }
            flush()
            return out
        }

        /** The cells of a table line, without the outer pipes. A pipe written `\|` or inside backticks stays in its cell. */
        fun tableCells(line: String): List<String> {
            var s = line.trim()
            if (s.startsWith("|")) s = s.drop(1)
            if (s.endsWith("|") && !s.endsWith("\\|")) s = s.dropLast(1)
            val cells = mutableListOf<String>()
            val cur = StringBuilder()
            var code = false
            var escaped = false
            for (c in s) {
                when {
                    escaped -> { if (c == '|') cur.append('|') else cur.append('\\').append(c); escaped = false }
                    c == '\\' -> escaped = true
                    c == '`' -> { code = !code; cur.append(c) }
                    c == '|' && !code -> { cells += cur.toString().trim(); cur.clear() }
                    else -> cur.append(c)
                }
            }
            if (escaped) cur.append('\\')
            cells += cur.toString().trim()
            return cells
        }

        /** The alignments a table's separator line (`|---|:--:|--:|`) sets, or null when the line is not one. */
        fun tableAlign(line: String): List<Align>? {
            val t = line.trim()
            if (!t.contains("-") || !t.all { it in "|:- " } || !t.contains("|")) return null
            return tableCells(t).map { c ->
                val dashes = c.trim(':')
                if (dashes.isEmpty() || !dashes.all { it == '-' }) return null
                when {
                    c.startsWith(":") && c.endsWith(":") -> Align.Center
                    c.endsWith(":") -> Align.Right
                    else -> Align.Left
                }
            }
        }

        fun listItem(s: String): Pair<String, Boolean>? {
            for (m in listOf("- ", "* ", "+ ")) if (s.startsWith(m)) return s.drop(2) to false
            val digits = s.takeWhile { it.isDigit() }
            if (digits.isNotEmpty() && digits.length <= 3) {
                val rest = s.drop(digits.length)
                if (rest.startsWith(". ") || rest.startsWith(") ")) return rest.drop(2) to true
            }
            return null
        }
    }
}

/** A run of inline text with its styles. */
data class MdSpan(val text: String, val bold: Boolean = false, val italic: Boolean = false, val code: Boolean = false, val strike: Boolean = false, val link: String? = null)

/**
 * Inline Markdown: `**bold**`, `*italic*`/`_italic_`, `` `code` ``, `~~strike~~`, `[text](url)`
 * and bare links. Markers close wherever they meet their pair, so `**…)**로` stays bold as the
 * web panel shows it (CommonMark's flanking rules would leave the asterisks).
 */
object MdInline {
    fun parse(s: String): List<MdSpan> {
        val out = mutableListOf<MdSpan>()
        parseInto(s, MdSpan(""), out)
        return merge(out)
    }

    private fun merge(spans: List<MdSpan>): List<MdSpan> {
        val out = mutableListOf<MdSpan>()
        for (sp in spans) {
            if (sp.text.isEmpty()) continue
            val last = out.lastOrNull()
            if (last != null && last.copy(text = "") == sp.copy(text = "")) out[out.size - 1] = last.copy(text = last.text + sp.text) else out += sp
        }
        return out
    }

    private val urlRe = Regex("""https?://[^\s<>()\[\]]+[^\s<>()\[\].,;:!?'"]""")

    private fun parseInto(s: String, style: MdSpan, out: MutableList<MdSpan>) {
        val buf = StringBuilder()
        fun text() { if (buf.isNotEmpty()) { out += style.copy(text = buf.toString()); buf.clear() } }
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c == '\\' && i + 1 < s.length && s[i + 1] in "\\`*_~[]()#+-.!|>") { buf.append(s[i + 1]); i += 2; continue }
            if (c == '`') {
                val ticks = s.drop(i).takeWhile { it == '`' }.length
                val fence = "`".repeat(ticks)
                val end = s.indexOf(fence, i + ticks)
                if (end > 0) {
                    text()
                    out += style.copy(text = s.substring(i + ticks, end).let { if (it.startsWith(" ") && it.endsWith(" ") && it.isNotBlank()) it.substring(1, it.length - 1) else it }, code = true)
                    i = end + ticks
                    continue
                }
            }
            if (c == '[') {
                val close = matching(s, i, '[', ']')
                if (close > 0 && close + 1 < s.length && s[close + 1] == '(') {
                    val end = s.indexOf(')', close + 2)
                    if (end > 0) {
                        text()
                        val url = s.substring(close + 2, end).trim().substringBefore(' ')
                        parseInto(s.substring(i + 1, close), style.copy(link = url), out)
                        i = end + 1
                        continue
                    }
                }
            }
            if (c == 'h' && style.link == null && (s.startsWith("http://", i) || s.startsWith("https://", i)) && (i == 0 || !s[i - 1].isLetterOrDigit())) {
                val m = urlRe.matchAt(s, i)
                if (m != null) {
                    text()
                    out += style.copy(text = m.value, link = m.value)
                    i += m.value.length
                    continue
                }
            }
            val marker = when {
                s.startsWith("**", i) -> "**"
                s.startsWith("__", i) -> "__"
                s.startsWith("~~", i) -> "~~"
                c == '*' || c == '_' -> c.toString()
                else -> null
            }
            if (marker != null) {
                // `_` inside a word (snake_case) is not emphasis.
                val wordy = marker[0] == '_' && i > 0 && s[i - 1].isLetterOrDigit()
                val start = i + marker.length
                val end = if (wordy || start >= s.length || s[start].isWhitespace()) -1 else closing(s, start, marker)
                if (end > start) {
                    text()
                    val inner = s.substring(start, end)
                    val st = when (marker) {
                        "**", "__" -> style.copy(bold = true)
                        "~~" -> style.copy(strike = true)
                        else -> style.copy(italic = true)
                    }
                    parseInto(inner, st, out)
                    i = end + marker.length
                    continue
                }
            }
            buf.append(c)
            i++
        }
        text()
    }

    /** Where `marker` closes, skipping code spans; -1 when it does not. */
    private fun closing(s: String, from: Int, marker: String): Int {
        var i = from
        while (i < s.length) {
            if (s[i] == '`') {
                val e = s.indexOf('`', i + 1)
                if (e > 0) { i = e + 1; continue }
            }
            if (s.startsWith(marker, i) && !s[i - 1].isWhitespace()) {
                // A single `*` is not the first half of `**`.
                if (marker.length == 1 && s.startsWith(marker + marker, i)) {
                    val inner = closing(s, i + 2, marker + marker)
                    if (inner > 0) { i = inner + 2; continue }
                }
                if (marker[0] == '_' && i + 1 < s.length && s[i + marker.length].isLetterOrDigit()) { i++; continue }
                return i
            }
            i++
        }
        return -1
    }

    private fun matching(s: String, from: Int, open: Char, close: Char): Int {
        var depth = 0
        for (i in from until s.length) {
            if (s[i] == open) depth++
            if (s[i] == close) { depth--; if (depth == 0) return i }
        }
        return -1
    }
}
