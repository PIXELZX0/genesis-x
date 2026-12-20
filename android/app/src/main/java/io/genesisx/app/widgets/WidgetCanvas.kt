package io.genesisx.app.widgets

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import android.text.format.DateUtils
import androidx.core.content.res.ResourcesCompat
import androidx.core.graphics.PathParser
import io.genesisx.app.R
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.WidgetFamily
import io.genesisx.app.core.WidgetTemplate
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import kotlin.math.max
import kotlin.math.min

/**
 * Draws a widget layout (the JSON format in crates/gx-server/src/widgets.rs) on a Canvas, for
 * the home screen and the app's previews. It follows the same rules as the panel's renderer
 * (web/src/components/widget/Widget.tsx) and the Apple one (ios/Shared/Widgets/WidgetRenderer.swift):
 * stacks hug their content unless a spacer or a `grow` child makes them take the room along
 * their direction; bars, charts, dividers and lists take the whole width; the top node fills
 * the widget. Glance has no gauges, charts or custom fonts, so the widget is one picture.
 */
class WidgetCanvas(private val context: Context, private val layout: JsonElement, private val data: JsonElement, private val family: WidgetFamily, private val density: Float) {
    private val tint = ((layout as? JsonObject)?.get("tint") as? JsonPrimitive)?.contentOrNull

    /** The whole widget at `w`×`h` px: background, 16 points of padding, and the layout. */
    fun render(w: Int, h: Int, corner: Float = 0f): Bitmap {
        val bmp = Bitmap.createBitmap(max(w, 1), max(h, 1), Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        val r = RectF(0f, 0f, w.toFloat(), h.toFloat())
        val bg = Paint(Paint.ANTI_ALIAS_FLAG)
        val stops = (((layout as? JsonObject)?.get("background") as? JsonObject)?.get("gradient") as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
        val solid = ((layout as? JsonObject)?.get("background") as? JsonPrimitive)?.contentOrNull
        if (stops != null && stops.size >= 2) bg.shader = LinearGradient(0f, 0f, 0f, h.toFloat(), stops.map { color(it) }.toIntArray(), null, Shader.TileMode.CLAMP)
        else bg.color = solid?.let { color(it) } ?: 0xFF161616.toInt()
        c.drawRoundRect(r, corner, corner, bg)
        val pad = 16 * density
        val node = WidgetTemplate.body(layout, family) ?: return bmp
        root(c, node, RectF(pad, pad, w - pad, h - pad))
        return bmp
    }

    // ---- Colours, numbers, text

    fun color(name: String): Int = WidgetTemplate.hex(name, tint)?.let(WidgetTemplate::argb) ?: 0xFFFAFAFA.toInt()

    private fun color(v: JsonElement?, scope: JsonElement, fallback: String = "primary"): Int {
        val n = WidgetTemplate.text(WidgetTemplate.resolve(v ?: JsonPrimitive(fallback), scope)).ifEmpty { fallback }
        return color(n)
    }

    private fun JsonObject.str(k: String) = (this[k] as? JsonPrimitive)?.contentOrNull
    private fun JsonObject.num(k: String) = WidgetTemplate.number(this[k])
    private fun JsonObject.kids() = (this["children"] as? JsonArray)?.mapNotNull { it as? JsonObject } ?: emptyList()
    private fun dp(v: Double?, d: Double) = ((v ?: d) * density).toFloat()

    private val fonts = HashMap<String, Typeface>()

    private fun font(mono: Boolean, weight: String): Typeface = fonts.getOrPut("$mono$weight") {
        val res = when {
            mono && weight == "regular" -> R.font.geist_mono_regular
            mono && weight == "medium" -> R.font.geist_mono_medium
            mono -> R.font.geist_mono_semibold
            weight == "regular" -> R.font.geist_regular
            weight == "medium" -> R.font.geist_medium
            else -> R.font.geist_semibold
        }
        runCatching { ResourcesCompat.getFont(context, res) }.getOrNull() ?: Typeface.DEFAULT
    }

    private val styles = mapOf(
        "caption" to (11.0 to "regular"), "footnote" to (12.5 to "regular"), "body" to (14.0 to "regular"), "headline" to (15.0 to "semibold"),
        "title" to (22.0 to "semibold"), "large" to (36.0 to "medium"), "number" to (44.0 to "medium"),
    )

    // ---- Layout: each node is measured, then drawn in the room its parent gives it.

    /** A measured node: its natural size, and whether it takes extra room across or down. */
    private inner class M(val n: JsonObject, val scope: JsonElement, val w: Float, val h: Float, val flexW: Boolean, val flexH: Boolean, val kids: List<M> = emptyList(), val text: StaticLayout? = null, val axisGrow: Boolean = false)

    private fun visible(n: JsonObject, scope: JsonElement) = n["if"]?.let { WidgetTemplate.truthy(WidgetTemplate.resolve(it, scope)) } ?: true

    /** `axis`: 'h' or 'v' for the stack the node is in, or null. */
    private fun measure(n: JsonObject, scope: JsonElement, maxW: Float, axis: Char?): M? {
        if (!visible(n, scope)) return null
        val pad = n.num("padding")?.let { (it * density).toFloat() } ?: 0f
        val inner = measureInner(n, scope, max(0f, maxW - 2 * pad))
        val grow = (n["grow"] as? JsonPrimitive)?.booleanOrNull == true
        return M(n, scope, inner.w + 2 * pad, inner.h + 2 * pad,
            inner.flexW || (grow && axis == 'h'), inner.flexH || (grow && axis == 'v'), inner.kids, inner.text, grow)
    }

    private fun measureInner(n: JsonObject, scope: JsonElement, maxW: Float): M {
        val type = n.str("type") ?: ""
        fun s(k: String) = WidgetTemplate.resolve(n[k], scope)
        return when (type) {
            "vstack" -> {
                val gap = dp(n.num("spacing"), 8.0)
                val kids = n.kids().mapNotNull { measure(it, scope, maxW, 'v') }
                M(n, scope, kids.maxOfOrNull { it.w } ?: 0f, kids.sumOf { it.h.toDouble() }.toFloat() + gap * max(0, kids.size - 1),
                    kids.any { it.flexW }, kids.any { it.flexH }, kids)
            }
            "hstack" -> {
                val gap = dp(n.num("spacing"), 8.0)
                // Fixed children first; what they leave goes to the flexible ones.
                val src = n.kids().filter { visible(it, scope) }
                var left = maxW - gap * max(0, src.size - 1)
                val measured = arrayOfNulls<M>(src.size)
                src.forEachIndexed { i, k -> if (!isFlexW(k)) measure(k, scope, max(0f, left), 'h')?.let { measured[i] = it; left -= it.w } }
                val flex = src.indices.filter { measured[it] == null }
                flex.forEach { i -> measured[i] = measure(src[i], scope, max(0f, left / max(1, flex.size)), 'h') }
                val kids = measured.filterNotNull()
                M(n, scope, kids.sumOf { it.w.toDouble() }.toFloat() + gap * max(0, kids.size - 1), kids.maxOfOrNull { it.h } ?: 0f,
                    kids.any { it.flexW }, kids.any { it.flexH }, kids)
            }
            "zstack" -> {
                val kids = n.kids().mapNotNull { measure(it, scope, maxW, null) }
                M(n, scope, kids.maxOfOrNull { it.w } ?: 0f, kids.maxOfOrNull { it.h } ?: 0f, kids.any { it.flexW }, kids.any { it.flexH }, kids)
            }
            "text", "date" -> {
                val str = if (type == "text") WidgetTemplate.text(s("text")) else dateText(n, scope)
                val l = textLayout(n, scope, str, maxW)
                M(n, scope, (0 until l.lineCount).maxOfOrNull { l.getLineWidth(it) } ?: 0f, l.height.toFloat(), false, false, text = l)
            }
            "icon" -> dp(n.num("size"), 16.0).let { M(n, scope, it, it, false, false) }
            "spacer" -> n.num("size")?.let { val d = (it * density).toFloat(); M(n, scope, d, d, false, false) } ?: M(n, scope, 0f, 0f, true, true)
            "divider" -> M(n, scope, 0f, max(1f, density * 0.5f), true, false)
            "progress" -> M(n, scope, 0f, 4 * density, true, false)
            "gauge" -> dp(n.num("size"), 56.0).let { M(n, scope, it, it, false, false) }
            "chart" -> M(n, scope, 0f, dp(n.num("height"), 40.0), true, false)
            "list" -> {
                val items = ((s("items") as? JsonArray) ?: JsonArray(emptyList())).take((n.num("max") ?: 5.0).toInt())
                val gap = dp(n.num("spacing"), 6.0)
                val item = n["item"] as? JsonObject
                val kids = if (item == null) emptyList() else items.mapIndexedNotNull { i, it -> measure(item, itemScope(scope, it, i + 1), maxW, 'v') }
                M(n, scope, maxW, kids.sumOf { it.h.toDouble() }.toFloat() + gap * max(0, kids.size - 1), true, false, kids)
            }
            else -> M(n, scope, 0f, 0f, false, false)
        }
    }

    private fun isFlexW(n: JsonObject): Boolean = when (n.str("type")) {
        "spacer" -> n["size"] == null
        "divider", "progress", "chart", "list" -> true
        "vstack", "hstack", "zstack" -> (n["grow"] as? JsonPrimitive)?.booleanOrNull == true || n.kids().any(::isFlexW)
        else -> (n["grow"] as? JsonPrimitive)?.booleanOrNull == true
    }

    private fun itemScope(data: JsonElement, item: JsonElement, index: Int): JsonElement =
        JsonObject(((data as? JsonObject) ?: JsonObject(emptyMap())) + mapOf("item" to item, "index" to JsonPrimitive(index)))

    private fun textLayout(n: JsonObject, scope: JsonElement, str: String, maxW: Float): StaticLayout {
        val style = styles[n.str("style") ?: "body"] ?: styles.getValue("body")
        var size = (n.num("size") ?: style.first).toFloat()
        val weight = n.str("weight")?.takeIf { it in setOf("regular", "medium", "semibold", "bold") } ?: style.second
        val mono = (n["mono"] as? JsonPrimitive)?.booleanOrNull == true
        val lines = n.num("lines")?.toInt()?.takeIf { it > 0 }
        val p = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            typeface = font(mono, weight)
            color = color(n["color"], scope)
            letterSpacing = if (size >= 22) -0.02f else 0f
            if (mono || n.str("style") == "number") fontFeatureSettings = "tnum"
        }
        p.textSize = size * density
        // Big text shrinks to fit (to 60%) before it wraps or is cut.
        val natural = p.measureText(str)
        if (natural > maxW && maxW > 0) {
            val floor = if (size >= 22) 0.6f else 0.9f
            size *= max(floor, maxW / natural)
            p.textSize = size * density
        }
        val align = when (n.str("align")) { "center" -> Layout.Alignment.ALIGN_CENTER; "end" -> Layout.Alignment.ALIGN_OPPOSITE; else -> Layout.Alignment.ALIGN_NORMAL }
        val width = max(1, min(kotlin.math.ceil(p.measureText(str)).toInt(), maxW.toInt()))
        return StaticLayout.Builder.obtain(str, 0, str.length, p, width).setAlignment(align).setIncludePad(false)
            .setMaxLines(lines ?: Int.MAX_VALUE).setEllipsize(if (lines != null) TextUtils.TruncateAt.END else null).build()
    }

    /** Dates as of now: the widget shows them as it was drawn. */
    private fun dateText(n: JsonObject, scope: JsonElement): String {
        val at = WidgetTemplate.date(WidgetTemplate.resolve(n["at"], scope)) ?: return ""
        val z = at.atZone(ZoneId.systemDefault())
        return when (n.str("format") ?: "relative") {
            "timer" -> {
                val s = kotlin.math.abs(at.epochSecond - Instant.now().epochSecond)
                if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
            }
            "time" -> DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).format(z)
            "date" -> DateUtils.formatDateTime(context, at.toEpochMilli(), DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH or DateUtils.FORMAT_NO_YEAR)
            "datetime" -> DateUtils.formatDateTime(context, at.toEpochMilli(), DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH or DateUtils.FORMAT_NO_YEAR)
            else -> DateUtils.getRelativeTimeSpanString(at.toEpochMilli(), System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS, DateUtils.FORMAT_ABBREV_RELATIVE).toString()
        }
    }

    // ---- Drawing

    /** The top node fills the widget. A stack starts at its top or leading edge as its alignment says; anything else is centred. */
    private fun root(c: Canvas, n: JsonObject, r: RectF) {
        val m = measure(n, data, r.width(), null) ?: return
        val w = if (m.flexW) r.width() else min(m.w, r.width())
        val h = if (m.flexH) r.height() else min(m.h, r.height())
        val align = n.str("align")
        val (fx, fy) = when (n.str("type")) {
            "vstack" -> (if (align == "center") 0.5f else if (align == "end") 1f else 0f) to 0f
            "hstack" -> 0f to (if (align == "start") 0f else if (align == "end") 1f else 0.5f)
            else -> 0.5f to 0.5f
        }
        draw(c, m, RectF(r.left + (r.width() - w) * fx, r.top + (r.height() - h) * fy, r.left + (r.width() - w) * fx + w, r.top + (r.height() - h) * fy + h))
    }

    private fun draw(c: Canvas, m: M, room: RectF) {
        val n = m.n
        // A `grow` frame keeps the node's own size at its leading or top edge, unless the node itself stretches.
        val w = if (m.flexW && (!m.axisGrow || isFlexContentW(m))) room.width() else min(m.w, room.width())
        val h = if (m.flexH && (!m.axisGrow || isFlexContentH(m))) room.height() else min(m.h, room.height())
        val r = RectF(room.left, room.top, room.left + w, room.top + h)
        n["background"]?.let { bg ->
            val radius = (n.num("radius") ?: 0.0).toFloat() * density
            c.drawRoundRect(r, radius, radius, Paint(Paint.ANTI_ALIAS_FLAG).apply { color = color(bg, m.scope) })
        }
        val pad = n.num("padding")?.let { (it * density).toFloat() } ?: 0f
        val inner = RectF(r.left + pad, r.top + pad, r.right - pad, r.bottom - pad)
        when (n.str("type")) {
            "vstack" -> stack(c, m, inner, vertical = true)
            "hstack" -> stack(c, m, inner, vertical = false)
            "list" -> stack(c, m, inner, vertical = true, gap = dp(n.num("spacing"), 6.0), list = true)
            "zstack" -> m.kids.forEach { k ->
                val kw = if (k.flexW) inner.width() else min(k.w, inner.width())
                val kh = if (k.flexH) inner.height() else min(k.h, inner.height())
                val f = when (n.str("align")) { "start" -> 0f; "end" -> 1f; else -> 0.5f }
                val x = inner.left + (inner.width() - kw) * f; val y = inner.top + (inner.height() - kh) * f
                draw(c, k, RectF(x, y, x + kw, y + kh))
            }
            "text", "date" -> m.text?.let { l ->
                c.save(); c.translate(inner.left, inner.top); l.draw(c); c.restore()
            }
            "icon" -> icon(c, WidgetTemplate.text(WidgetTemplate.resolve(n["name"], m.scope)), inner, color(n["color"], m.scope))
            "divider" -> c.drawRect(inner.left, inner.top, inner.right, inner.top + max(1f, density * 0.5f),
                Paint().apply { color = if (n["color"] == null) 0x21FFFFFF else color(n["color"], m.scope) })
            "progress" -> {
                val f = WidgetTemplate.fraction(WidgetTemplate.resolve(n["value"], m.scope), n.num("min") ?: 0.0, n.num("max") ?: 1.0).toFloat()
                val rad = inner.height() / 2
                c.drawRoundRect(inner, rad, rad, Paint(Paint.ANTI_ALIAS_FLAG).apply { color = 0x1FFFFFFF })
                if (f > 0) c.drawRoundRect(RectF(inner.left, inner.top, inner.left + inner.width() * f, inner.bottom), rad, rad,
                    Paint(Paint.ANTI_ALIAS_FLAG).apply { color = color(n["color"], m.scope, "accent") })
            }
            "gauge" -> gauge(c, n, m.scope, inner)
            "chart" -> chart(c, n, m.scope, inner)
        }
    }

    private fun isFlexContentW(m: M) = m.kids.any { it.flexW } || m.n.str("type") in setOf("divider", "progress", "chart", "list") || (m.n.str("type") == "spacer" && m.n["size"] == null)
    private fun isFlexContentH(m: M) = m.kids.any { it.flexH } || (m.n.str("type") == "spacer" && m.n["size"] == null)

    private fun stack(c: Canvas, m: M, r: RectF, vertical: Boolean, gap: Float = dp(m.n.num("spacing"), 8.0), list: Boolean = false) {
        val kids = m.kids
        if (kids.isEmpty()) return
        val used = kids.sumOf { (if (vertical) it.h else it.w).toDouble() }.toFloat() + gap * (kids.size - 1)
        val flex = kids.filter { if (vertical) it.flexH else it.flexW }
        val extra = max(0f, (if (vertical) r.height() else r.width()) - used) / max(1, flex.size)
        val align = m.n.str("align")
        var pos = if (vertical) r.top else r.left
        for (k in kids) {
            val along = (if (vertical) k.h else k.w) + if (k in flex) extra else 0f
            if (vertical) {
                val kw = if (k.flexW || list) r.width() else min(k.w, r.width())
                val f = if (list) 0f else when (align) { "center" -> 0.5f; "end" -> 1f; else -> 0f }
                val x = r.left + (r.width() - kw) * f
                draw(c, k, RectF(x, pos, x + kw, pos + along))
            } else {
                val kh = if (k.flexH) r.height() else min(k.h, r.height())
                val f = when (align) { "start" -> 0f; "end" -> 1f; else -> 0.5f }
                val y = r.top + (r.height() - kh) * f
                draw(c, k, RectF(pos, y, pos + along, y + kh))
            }
            pos += along + gap
        }
    }

    private fun icon(c: Canvas, name: String, r: RectF, color: Int) {
        val paths = icons(context)[name] ?: icons(context)["info"] ?: return
        val s = min(r.width(), r.height()) / 24f
        val p = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE; strokeWidth = 2f; strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND; this.color = color
        }
        c.save()
        c.translate(r.left + (r.width() - 24 * s) / 2, r.top + (r.height() - 24 * s) / 2)
        c.scale(s, s)
        paths.forEach { c.drawPath(it, p) }
        c.restore()
    }

    private fun gauge(c: Canvas, n: JsonObject, scope: JsonElement, r: RectF) {
        val size = min(r.width(), r.height())
        val f = WidgetTemplate.fraction(WidgetTemplate.resolve(n["value"], scope), n.num("min") ?: 0.0, n.num("max") ?: 1.0).toFloat()
        val line = max(4f * density, Math.round(size / density / 10f) * density)
        val o = RectF(r.left + line, r.top + line, r.left + size - line, r.top + size - line)
        val p = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = line; strokeCap = Paint.Cap.ROUND; color = 0x24FFFFFF }
        c.drawOval(o, p)
        p.color = color(n["color"], scope, "accent")
        if (f > 0) c.drawArc(o, -90f, 360f * f, false, p)
        val label = WidgetTemplate.text(WidgetTemplate.resolve(n["label"], scope))
        if (label.isNotEmpty()) {
            val tp = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
                typeface = font(false, "semibold"); color = 0xFFFAFAFA.toInt(); textAlign = Paint.Align.CENTER
                textSize = max(10f, Math.round(size / density * 0.24f).toFloat()) * density
            }
            val room = size - 4 * line
            val tw = tp.measureText(label)
            if (tw > room) tp.textSize *= max(0.6f, room / tw)
            c.drawText(label, r.left + size / 2, r.top + size / 2 - (tp.descent() + tp.ascent()) / 2, tp)
        }
    }

    private fun chart(c: Canvas, n: JsonObject, scope: JsonElement, r: RectF) {
        val values = ((WidgetTemplate.resolve(n["values"], scope) as? JsonArray) ?: return).mapNotNull { WidgetTemplate.number(it)?.toFloat() }
        if (values.isEmpty()) return
        val lo = values.min()
        val span = max(values.max() - lo, 1e-9f)
        val h = r.height()
        val p = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = color(n["color"], scope, "accent") }
        if (n.str("kind") == "bar") {
            val gap = 2 * density
            val bw = (r.width() - gap * (values.size - 1)) / values.size
            values.forEachIndexed { i, v ->
                val bh = max(4 * density, (v - lo) / span * h)
                val x = r.left + i * (bw + gap)
                c.drawRoundRect(RectF(x, r.bottom - bh, x + bw, r.bottom), 1.5f * density, 1.5f * density, p)
            }
        } else {
            p.style = Paint.Style.STROKE; p.strokeWidth = 2 * density; p.strokeCap = Paint.Cap.ROUND; p.strokeJoin = Paint.Join.ROUND
            val path = Path()
            values.forEachIndexed { i, v ->
                val x = r.left + if (values.size > 1) r.width() * i / (values.size - 1) else r.width() / 2
                val y = r.top + h - 2 * density - (v - lo) / span * (h - 4 * density)
                if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
            }
            c.drawPath(path, p)
        }
    }

    companion object {
        @Volatile private var iconPaths: Map<String, List<Path>>? = null

        /** The lucide icons of the format (assets/widget-icons.json, from tools/widget-icons.mjs). */
        fun icons(context: Context): Map<String, List<Path>> = iconPaths ?: synchronized(this) {
            iconPaths ?: runCatching {
                val o = GXJson.parseToJsonElement(context.assets.open("widget-icons.json").bufferedReader().readText()) as JsonObject
                o.mapValues { (_, v) -> (v as JsonArray).mapNotNull { d -> runCatching { PathParser.createPathFromPathData((d as JsonPrimitive).content) }.getOrNull() } }
            }.getOrDefault(emptyMap()).also { iconPaths = it }
        }

        /** Whether a JSON value is null or missing. */
        fun JsonElement?.isNothing() = this == null || this is JsonNull
    }
}
