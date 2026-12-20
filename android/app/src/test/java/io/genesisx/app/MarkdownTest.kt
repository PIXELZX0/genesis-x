package io.genesisx.app

import io.genesisx.app.core.MdBlock
import io.genesisx.app.core.MdInline
import io.genesisx.app.core.MdSpan
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownTest {
    @Test fun blocks() {
        val b = MdBlock.parse("# Title\n\nSome text\nmore\n\n- one\n- two\n  cont\n\n1. a\n2. b\n\n```kt\nval x = 1\n```\n> quote\n\n---")
        assertEquals(MdBlock.Heading(1, "Title"), b[0])
        assertEquals(MdBlock.Paragraph("Some text\nmore"), b[1])
        assertEquals(MdBlock.ListBlock(listOf(MdBlock.Item("one", 0), MdBlock.Item("two cont", 0)), false), b[2])
        assertEquals(true, (b[3] as MdBlock.ListBlock).ordered)
        assertEquals(MdBlock.Code("kt", "val x = 1"), b[4])
        assertEquals(MdBlock.Quote("quote"), b[5])
        assertEquals(MdBlock.Rule, b[6])
    }

    @Test fun table() {
        val b = MdBlock.parse("| a | b |\n|---|--:|\n| 1 | `x|y` |\n| 2 |\n")
        val t = b.single() as MdBlock.Table
        assertEquals(listOf("a", "b"), t.header)
        assertEquals(listOf(MdBlock.Align.Left, MdBlock.Align.Right), t.align)
        assertEquals(listOf(listOf("1", "`x|y`"), listOf("2", "")), t.rows)
    }

    @Test fun inline() {
        assertEquals(listOf(MdSpan("a "), MdSpan("b", bold = true), MdSpan(" "), MdSpan("c", italic = true), MdSpan(" "), MdSpan("d", code = true)), MdInline.parse("a **b** *c* `d`"))
        assertEquals(listOf(MdSpan("site", link = "https://x.com")), MdInline.parse("[site](https://x.com)"))
        assertEquals(listOf(MdSpan("see "), MdSpan("https://x.com/a", link = "https://x.com/a"), MdSpan(".")), MdInline.parse("see https://x.com/a."))
        assertEquals(listOf(MdSpan("snake_case_name")), MdInline.parse("snake_case_name"))
        assertEquals(listOf(MdSpan("2 * 3 = 6")), MdInline.parse("2 * 3 = 6"))
    }

    @Test fun cjkBold() {
        // The web panel's remark-cjk-friendly closes these; CommonMark alone does not.
        val s = MdInline.parse("**설정(Settings)**로 가세요")
        assertEquals(MdSpan("설정(Settings)", bold = true), s[0])
        assertTrue(s[1].text == "로 가세요" && !s[1].bold)
    }
}
