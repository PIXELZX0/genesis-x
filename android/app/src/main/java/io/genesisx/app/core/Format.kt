package io.genesisx.app.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull
import java.time.Instant
import java.time.LocalDate
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.roundToLong

/** Times, sizes and counts as the panel shows them (ports of web/src/format.ts via GXKit). */
object Fmt {
    /** Parses the server's RFC 3339 timestamps, with any number of fractional digits. */
    fun date(iso: String?): Instant? = if (iso.isNullOrEmpty()) null else runCatching { OffsetDateTime.parse(iso).toInstant() }.getOrNull()

    fun ago(iso: String?, now: Instant = Instant.now()): String {
        val d = date(iso) ?: return "—"
        val s = max(0L, now.epochSecond - d.epochSecond)
        return when {
            s < 60 -> t("time.s", "n" to s)
            s < 3600 -> t("time.m", "n" to s / 60)
            s < 86400 -> t("time.h", "n" to s / 3600)
            else -> t("time.d", "n" to s / 86400)
        }
    }

    fun until(iso: String?, now: Instant = Instant.now()): String {
        val d = date(iso) ?: return "—"
        val s = (d.toEpochMilli() - now.toEpochMilli()) / 1000.0
        return when {
            s <= 0 -> t("time.now")
            s < 3600 -> t("time.inM", "n" to ceil(s / 60).toLong())
            s < 86400 -> t("time.inHM", "h" to (s / 3600).toLong(), "m" to ((s % 3600) / 60).toLong())
            else -> t("time.inD", "n" to (s / 86400).toLong())
        }
    }

    /** "09:41" today, "Yesterday", otherwise "Dec 7". */
    fun clock(iso: String?, now: Instant = Instant.now()): String {
        val d = date(iso) ?: return "—"
        val zone = ZoneId.systemDefault()
        val day = d.atZone(zone).toLocalDate()
        val today = now.atZone(zone).toLocalDate()
        return when (day) {
            today -> DateTimeFormatter.ofPattern("HH:mm", L.locale).format(d.atZone(zone))
            today.minusDays(1) -> t("time.yesterday")
            else -> DateTimeFormatter.ofPattern(if (L.current == L.Lang.Ko) "M월 d일" else "MMM d", L.locale).format(d.atZone(zone))
        }
    }

    /** The day a message was sent, for the separators in a chat ("Today", "Dec 7"). */
    fun day(iso: String?): String {
        val d = date(iso) ?: return ""
        val day = d.atZone(ZoneId.systemDefault()).toLocalDate()
        val today = LocalDate.now()
        return when (day) {
            today -> t("rooms.today")
            today.minusDays(1) -> t("time.yesterday")
            else -> DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(L.locale).format(day)
        }
    }

    fun dateTime(iso: String?): String {
        val d = date(iso) ?: return "—"
        return DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM).withLocale(L.locale).format(d.atZone(ZoneId.systemDefault()))
    }

    /** 1234 → "1.2K", 1240000 → "1.24M". */
    fun compact(n: Long): String = when {
        n >= 1_000_000 -> trim(String.format(Locale.US, "%.2f", n / 1e6)) + "M"
        n >= 1_000 -> String.format(Locale.US, "%.1f", n / 1e3).removeSuffix(".0") + "K"
        else -> n.toString()
    }

    private fun trim(s: String): String = if (!s.contains('.')) s else s.trimEnd('0').trimEnd('.')

    fun bytes(b: Long): String = when {
        b < 1024 -> "$b B"
        b < 1024 * 1024 -> "${(b / 1024.0).roundToLong()} KB"
        b < 1024L * 1024 * 1024 -> trim(String.format(Locale.US, "%.1f", b / 1048576.0)) + " MB"
        else -> trim(String.format(Locale.US, "%.1f", b / 1073741824.0)) + " GB"
    }

    fun duration(ms: Long?): String {
        if (ms == null) return ""
        if (ms < 60000) return String.format(Locale.US, "%.1fs", ms / 1000.0)
        return t("time.minSec", "m" to ms / 60000, "s" to ((ms % 60000) / 1000.0).roundToLong())
    }

    fun percent(x: Double) = "${(x * 100).roundToLong()}%"

    fun number(n: Long): String = java.text.NumberFormat.getIntegerInstance(L.locale).format(n)
}

/** Where a run stands, in words ("Working", "Needs approval"). */
fun runState(status: String): String = if (L.has("run.$status")) L.tr("run", status) else L.tr("status", status)

private val FIRST = listOf("to", "cc", "bcc", "subject", "name", "path", "url", "action")

/** Everything a call would do, as named fields: who and what come first, the long text last. Empty ones are left out. */
fun callFields(input: JsonObject): List<Pair<String, String>> {
    fun words(v: kotlinx.serialization.json.JsonElement): String = when (v) {
        is JsonNull -> ""
        is JsonPrimitive -> v.content
        is JsonArray -> if (v.all { it is JsonPrimitive }) v.joinToString(", ") { (it as JsonPrimitive).content } else v.toString()
        is JsonObject -> if (v.isEmpty()) "" else v.toString()
    }
    fun rank(k: String) = FIRST.indexOf(k).takeIf { it >= 0 } ?: if (k == "body" || k == "content") 99 else 50
    return input.map { (k, v) -> k to words(v) }.filter { it.second.isNotEmpty() }.sortedBy { rank(it.first) }
}

/** One line saying what a tool call does, for headers and lists (port of web/src/toolSummary.ts). */
fun toolSummary(name: String, input: JsonObject): String {
    fun s(k: String) = input.str(k) ?: ""
    fun join(parts: List<String>, sep: String = " ") = parts.filter { it.isNotEmpty() }.joinToString(sep)
    return when (name) {
        "bash" -> s("command")
        "mcp" -> join(listOf(s("command"), input["args"]?.let { if (it is JsonNull) "" else it.toString() } ?: ""))
        "memory" -> join(listOf(s("action"), s("name").ifEmpty { s("query") }))
        "long_term_memory" -> s("action")
        "session_history" -> join(listOf(s("action"), s("query").ifEmpty { s("session_id") }))
        "read_file", "write_file", "edit_file" -> s("path")
        "send_email" -> {
            val to = listOf("to", "cc", "bcc").flatMap { k -> (input[k] as? JsonArray)?.mapNotNull { it.stringOrNull } ?: emptyList() }
            join(listOf(to.joinToString(", "), s("subject")), " · ")
        }
        "read_email" -> {
            val filter = listOf(s("from"), s("subject"), s("text")).firstOrNull { it.isNotEmpty() } ?: ""
            val uid = (input["uid"] as? JsonPrimitive)?.doubleOrNull?.toLong()?.toString() ?: ""
            join(listOf(s("action").ifEmpty { "list" }, s("folder"), uid, filter, if (input.bool("unread") == true) "unread" else ""))
        }
        "create_computer", "destroy_computer" -> s("name").ifEmpty { s("computer") }
        "glob", "grep" -> s("pattern")
        "browser", "computer" -> {
            val keys = listOf("url", "selector", "text", "keys", "key", "query", "window", "tab", "gone")
            var target = keys.map { s(it) }.firstOrNull { it.isNotEmpty() } ?: ""
            val x = input["x"]
            if (target.isEmpty() && x != null && x !is JsonNull) target = "${x.display()},${input["y"]?.display() ?: ""}"
            if (target.isEmpty()) target = s("direction")
            join(listOf(s("action"), target))
        }
        "delegate_task" -> s("task")
        "skill" -> s("name")
        "update_plan" -> {
            val steps = input.arr("steps") ?: JsonArray(emptyList())
            val done = steps.count { (it as? JsonObject)?.str("status") == "done" }
            join(listOf(s("goal"), if (steps.isEmpty()) "" else "$done/${steps.size}"), " · ")
        }
        else -> ""
    }
}
