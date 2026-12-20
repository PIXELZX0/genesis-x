package io.genesisx.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.MdBlock
import io.genesisx.app.core.MdInline

/** Inline Markdown as styled text, with tappable links. */
fun mdAnnotated(s: String, size: Float, color: androidx.compose.ui.graphics.Color = GX.text1): AnnotatedString = buildAnnotatedString {
    for (sp in MdInline.parse(s)) {
        val style = SpanStyle(
            fontWeight = if (sp.bold) FontWeight.SemiBold else null,
            fontStyle = if (sp.italic) FontStyle.Italic else null,
            fontFamily = if (sp.code) GX.mono else null,
            fontSize = if (sp.code) (size - 1.5f).sp else androidx.compose.ui.unit.TextUnit.Unspecified,
            background = if (sp.code) GX.raised else androidx.compose.ui.graphics.Color.Unspecified,
            textDecoration = if (sp.strike) TextDecoration.LineThrough else null,
            color = color,
        )
        val link = sp.link
        if (link != null) {
            withLink(LinkAnnotation.Url(link, TextLinkStyles(SpanStyle(textDecoration = TextDecoration.Underline)))) { withStyle(style) { append(sp.text) } }
        } else withStyle(style) { append(sp.text) }
    }
}

/** Renders the Markdown agents write: headings, lists, quotes, fenced code, tables and paragraphs. */
@Composable
fun MarkdownText(text: String, modifier: Modifier = Modifier, size: Float = 15f) {
    val blocks = remember(text) { MdBlock.parse(text) }
    SelectionContainer(modifier) {
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            for (b in blocks) Block(b, size)
        }
    }
}

@Composable
private fun Block(b: MdBlock, size: Float) {
    when (b) {
        is MdBlock.Heading -> Text(
            mdAnnotated(b.text, size), style = sans((if (b.level <= 1) size + 5 else if (b.level == 2) size + 3 else size + 1).sp, FontWeight.SemiBold),
            modifier = Modifier.padding(top = 4.dp),
        )
        is MdBlock.Paragraph -> Text(mdAnnotated(b.text, size), style = sans(size.sp).copy(lineHeight = (size * 1.45f).sp))
        is MdBlock.Quote -> Row(Modifier.height(IntrinsicSize.Min)) {
            Box(Modifier.width(2.dp).fillMaxHeight().background(GX.borderStrong))
            Spacer(Modifier.width(10.dp))
            Text(mdAnnotated(b.text, size, GX.text2), style = sans(size.sp, color = GX.text2))
        }
        is MdBlock.ListBlock -> Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
            b.items.forEachIndexed { i, item ->
                Row(Modifier.padding(start = (item.indent * 16).dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(if (b.ordered) "${i + 1}." else "•", style = mono((size - 1).sp, color = GX.text3), textAlign = TextAlign.End,
                        modifier = Modifier.widthIn(min = if (b.ordered) 18.dp else 10.dp))
                    Text(mdAnnotated(item.text, size), style = sans(size.sp).copy(lineHeight = (size * 1.4f).sp))
                }
            }
        }
        is MdBlock.Code -> {
            val shape = RoundedCornerShape(8.dp)
            Column(Modifier.fillMaxWidth().clip(shape).background(GX.terminal).border(1.dp, GX.border, shape)) {
                if (b.lang.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 4.dp, top = 4.dp)) {
                    Text(b.lang, style = mono(11.sp, color = GX.text3), modifier = Modifier.weight(1f).padding(top = 6.dp))
                    CopyButton(b.text)
                }
                Text(b.text, style = mono(12.5.sp, color = GX.text1), softWrap = false,
                    modifier = Modifier.horizontalScroll(rememberScrollState()).padding(12.dp))
            }
        }
        MdBlock.Rule -> Box(Modifier.fillMaxWidth().height(1.dp).background(GX.border))
        is MdBlock.Table -> {
            val shape = RoundedCornerShape(8.dp)
            Box(Modifier.horizontalScroll(rememberScrollState())) {
                Column(Modifier.clip(shape).border(1.dp, GX.border, shape).width(IntrinsicSize.Max)) {
                    (listOf(b.header) + b.rows).forEachIndexed { r, row ->
                        if (r > 0) Box(Modifier.fillMaxWidth().height(1.dp).background(GX.border))
                        Row(Modifier.height(IntrinsicSize.Min).background(if (r == 0) GX.raised else androidx.compose.ui.graphics.Color.Transparent)) {
                            row.forEachIndexed { i, cell ->
                                val align = when (b.align.getOrNull(i)) { MdBlock.Align.Right -> TextAlign.End; MdBlock.Align.Center -> TextAlign.Center; else -> TextAlign.Start }
                                Text(
                                    mdAnnotated(cell, size - 1), style = sans((size - 1).sp, if (r == 0) FontWeight.SemiBold else FontWeight.Normal), textAlign = align,
                                    modifier = Modifier.widthIn(min = 72.dp, max = 280.dp).weight(1f, fill = true).padding(horizontal = 10.dp, vertical = 7.dp),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
