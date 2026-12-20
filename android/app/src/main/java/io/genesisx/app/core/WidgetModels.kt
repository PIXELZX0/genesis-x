@file:Suppress("PropertyName")

package io.genesisx.app.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import java.time.Instant
import java.time.LocalDate
import java.time.OffsetDateTime
import java.time.ZoneId

/** A custom widget an agent made for the signed-in person (crates/gx-server/src/widgets.rs). */
@Serializable
data class CustomWidget(
    val id: String,
    val org_id: String = "",
    val name: String,
    val description: String = "",
    val layout: JsonElement = JsonObject(emptyMap()),
    val data: JsonElement = JsonObject(emptyMap()),
    val agent: Agent? = null,
    val session_id: String? = null,
    val refresh: Refresh? = null,
    val data_updated_at: String = "",
    val last_error: String? = null,
    val created_at: String = "",
    val updated_at: String = "",
) {
    @Serializable data class Agent(val id: String, val name: String? = null, val character: String? = null, val character_color: String? = null)
    @Serializable data class Refresh(val command: String, val every_minutes: Int? = null, val next_at: String? = null, val computer: NamedRef? = null)

    val families get() = WidgetFamily.of(layout)
}

/** The sizes of the widget format, by their names in layouts. Width and height in points, as the guide gives them to agents. */
enum class WidgetFamily(val id: String, val width: Float, val height: Float) {
    Small("small", 158f, 158f), Medium("medium", 338f, 158f), Large("large", 338f, 354f), ExtraLarge("extra_large", 715f, 354f),
    Circular("circular", 76f, 76f), Rectangular("rectangular", 172f, 76f), Inline("inline", 234f, 22f);

    val isAccessory get() = this == Circular || this == Rectangular || this == Inline

    companion object {
        /** A layout's `families`; small, medium and large when it names none. */
        fun of(layout: JsonElement): List<WidgetFamily> {
            val named = ((layout as? JsonObject)?.get("families") as? JsonArray)?.mapNotNull { v -> entries.firstOrNull { it.id == (v as? JsonPrimitive)?.contentOrNull } } ?: emptyList()
            return named.ifEmpty { listOf(Small, Medium, Large) }
        }

        /** The family a home-screen cell of `w`×`h` dp shows, among those a layout has. */
        fun pick(available: List<WidgetFamily>, w: Float, h: Float): WidgetFamily {
            val home = available.filterNot { it.isAccessory }.ifEmpty { listOf(Small) }
            val want = when {
                h >= 250 && w >= 560 -> ExtraLarge
                h >= 250 -> Large
                w >= 250 -> Medium
                else -> Small
            }
            if (want in home) return want
            // The nearest by shape: the one whose aspect is closest.
            return home.minBy { kotlin.math.abs(kotlin.math.ln((it.width / it.height) / (w / h.coerceAtLeast(1f)))) }
        }
    }
}

/** What the built-in widgets show: one call. */
@Serializable
data class WidgetHome(val org: String, val approvals: Approvals, val agents: List<Agent>, val widgets: Int = 0) {
    @Serializable data class Approvals(val count: Int, val items: List<Item> = emptyList())
    @Serializable data class Item(
        val id: String, val agent: String? = null, val character: String? = null, val character_color: String? = null,
        val summary: String = "", val kind: String? = null, val session_id: String? = null, val created_at: String? = null,
    )
    @Serializable data class Chat(val id: String, val title: String? = null, val updated_at: String? = null)
    @Serializable data class Agent(
        val id: String, val name: String, val description: String? = null, val character: String? = null, val character_color: String? = null,
        val working: Boolean = false, val last_chat: Chat? = null,
    )
}

suspend fun GXClient.widgets(org: String): List<CustomWidget> = get("/api/orgs/$org/widgets")
suspend fun GXClient.widget(id: String): CustomWidget = get("/api/widgets/$id")
suspend fun GXClient.widgetHome(org: String): WidgetHome = get("/api/orgs/$org/widgets/home")
suspend fun GXClient.refreshWidget(id: String): CustomWidget = post("/api/widgets/$id/refresh")
suspend fun GXClient.renameWidget(id: String, name: String): CustomWidget = patch("/api/widgets/$id", mapOf("name" to name))
suspend fun GXClient.setWidgetRefresh(id: String, everyMinutes: Int?): CustomWidget = patch("/api/widgets/$id", mapOf("every_minutes" to everyMinutes))
suspend fun GXClient.deleteWidget(id: String) { delete<JsonElement>("/api/widgets/$id") }

/** The parts of the widget format every renderer shares: bindings, conditions, numbers and dates (GXKit WidgetTemplate). */
object WidgetTemplate {
    /** The value at a dotted path: `city`, `hourly.0`, `item.name`. */
    fun lookup(data: JsonElement?, path: String): JsonElement? {
        var v: JsonElement? = data
        for (part in path.split(".")) {
            v = when (val cur = v) {
                is JsonArray -> part.toIntOrNull()?.let { cur.getOrNull(it) } ?: return null
                is JsonObject -> cur[part]
                else -> return null
            }
        }
        return v
    }

    private val binding = Regex("""\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}""")

    /** The path of a string that is one binding and nothing else. */
    fun whole(s: String): String? = binding.matchEntire(s.trim())?.groupValues?.get(1)

    /** A value with its bindings filled in. A string that is one binding keeps the value's type. */
    fun resolve(v: JsonElement?, scope: JsonElement): JsonElement? {
        val s = (v as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return v
        whole(s)?.let { return lookup(scope, it) }
        return JsonPrimitive(fill(s, scope))
    }

    /** A string with each binding replaced by its value's text; a missing value is empty. */
    fun fill(s: String, scope: JsonElement): String = binding.replace(s) { text(lookup(scope, it.groupValues[1])) }

    /** How a value reads in a text node. */
    fun text(v: JsonElement?): String = when (v) {
        null, JsonNull -> ""
        is JsonPrimitive -> if (v.isString) v.content else v.doubleOrNull?.let { d -> if (d == Math.floor(d) && kotlin.math.abs(d) < 1e15) d.toLong().toString() else d.toString() } ?: v.content
        else -> v.toString()
    }

    /** Whether `if` shows the node: everything but nothing, null, false, 0, "" and []. */
    fun truthy(v: JsonElement?): Boolean = when (v) {
        null, JsonNull -> false
        is JsonPrimitive -> if (v.isString) v.content.isNotEmpty() else v.booleanOrNull ?: ((v.doubleOrNull ?: 0.0) != 0.0)
        is JsonArray -> v.isNotEmpty()
        is JsonObject -> true
    }

    fun number(v: JsonElement?): Double? {
        val p = v as? JsonPrimitive ?: return null
        return if (p.isString) p.content.trim().toDoubleOrNull() else p.doubleOrNull?.takeIf { it.isFinite() }
    }

    /** How full a gauge or progress bar is, 0 to 1. */
    fun fraction(value: JsonElement?, min: Double = 0.0, max: Double = 1.0): Double {
        val v = number(value) ?: return 0.0
        if (max == min) return 0.0
        return ((v - min) / (max - min)).coerceIn(0.0, 1.0)
    }

    /** The node drawn for a family: the layout's own for it, or `body`. */
    fun body(layout: JsonElement, family: WidgetFamily): JsonObject? = (layout as? JsonObject)?.let { (it[family.id] ?: it["body"]) as? JsonObject }

    /** An ISO 8601 time, with or without fractional seconds, or a date alone; numbers are Unix seconds or milliseconds. */
    fun date(v: JsonElement?): Instant? {
        val p = v as? JsonPrimitive ?: return null
        if (!p.isString) return p.doubleOrNull?.let { n -> Instant.ofEpochMilli((if (n > 1e11) n else n * 1000).toLong()) }
        val s = p.content
        return runCatching { OffsetDateTime.parse(s).toInstant() }.getOrNull()
            ?: runCatching { Instant.parse(s) }.getOrNull()
            ?: runCatching { LocalDate.parse(s).atStartOfDay(ZoneId.systemDefault()).toInstant() }.getOrNull()
    }

    /** The colours of the format; `accent` is the layout's tint. */
    val colors = mapOf(
        "primary" to "#FAFAFA", "secondary" to "#A3A3A3", "tertiary" to "#6B6B6B", "green" to "#22C55E", "red" to "#EF4444",
        "orange" to "#F97316", "yellow" to "#EAB308", "blue" to "#3B82F6", "purple" to "#A855F7", "pink" to "#EC4899", "teal" to "#14B8A6",
    )

    /** `#rrggbb` or `#rrggbbaa` for a colour name or hex value; null for one it does not know. */
    fun hex(name: String, tint: String?): String? {
        if (name == "accent") return tint?.let { hex(it, null) } ?: colors["primary"]
        colors[name]?.let { return it }
        val ok = name.startsWith("#") && (name.length == 7 || name.length == 9) && name.drop(1).all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }
        return if (ok) name else null
    }

    /** ARGB of `#rrggbb` or `#rrggbbaa`. */
    fun argb(hex: String): Int? {
        val v = hex.drop(1).toLongOrNull(16) ?: return null
        return when (hex.length) {
            7 -> (0xFF000000 or v).toInt()
            9 -> (((v and 0xFF) shl 24) or (v ushr 8)).toInt()
            else -> null
        }
    }
}
