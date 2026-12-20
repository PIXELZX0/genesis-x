package io.genesisx.app.device

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.put
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter

/** What the app can let agents use (ios GXKit Devices.swift). Each is off until the person turns it on. */
enum class DeviceService(val id: String) {
    Calendar("calendar"), Location("location"), Contacts("contacts"), Health("health");

    companion object {
        fun of(s: String) = entries.firstOrNull { it.id == s }
    }
}

/** An error the app reports to the agent, in words the agent can act on. */
class DeviceError(message: String) : Exception(message)

fun unknownAction(tool: String, action: String) = DeviceError("$tool has no action ${action.ifEmpty { "(none given)" }}")

/** The text for a permission Android was not given, saying where to give it. */
fun notAllowed(what: String) = DeviceError("$what access for Genesis X is off in Android Settings › Apps › Genesis X › Permissions. The person can turn it on there.")

/** A call's arguments, read the way the tools' schemas describe them. */
class DeviceArgs(val raw: JsonObject) {
    fun has(key: String) = raw.containsKey(key)
    fun string(key: String): String? = ((raw[key] as? JsonPrimitive)?.takeIf { it.isString || it !is JsonNull }?.contentOrNull)?.trim()?.takeIf { it.isNotEmpty() && raw[key] !is JsonNull }
    fun require(key: String) = string(key) ?: throw DeviceError("$key is required")
    fun double(key: String): Double? = (raw[key] as? JsonPrimitive)?.let { it.doubleOrNull ?: it.contentOrNull?.toDoubleOrNull() }
    fun int(key: String) = double(key)?.toInt()
    fun limit(default: Int, max: Int = 500) = (int("limit") ?: default).coerceIn(1, max)
    fun bool(key: String) = (raw[key] as? JsonPrimitive)?.booleanOrNull
    fun ints(key: String) = (raw[key] as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.doubleOrNull?.toInt() }

    /** `[{label, value}]` lists (phones, emails). */
    fun labelled(key: String): List<Pair<String?, String>>? = (raw[key] as? JsonArray)?.mapNotNull { item ->
        val o = item as? JsonObject ?: return@mapNotNull null
        val v = (o["value"] as? JsonPrimitive)?.contentOrNull?.trim()?.takeIf { it.isNotEmpty() } ?: return@mapNotNull null
        (o["label"] as? JsonPrimitive)?.contentOrNull to v
    }

    /** A date or date-time argument; throws when it is there but cannot be read. */
    fun date(key: String, zone: ZoneId = ZoneId.systemDefault()): DeviceDates.Parsed? {
        val s = string(key) ?: return null
        return DeviceDates.parse(s, zone) ?: throw DeviceError("$key must be an ISO 8601 date-time like 2026-03-01T09:30:00+09:00, or a date YYYY-MM-DD; got $s")
    }
}

/** Dates as the device tools read and write them. */
object DeviceDates {
    /** `dateOnly`: given as a day, the start of that day in the phone's time zone. */
    data class Parsed(val instant: Instant, val dateOnly: Boolean, val day: LocalDate)

    fun parse(text: String, zone: ZoneId = ZoneId.systemDefault()): Parsed? {
        val s = text.trim().replace(' ', 'T')
        if (s.length == 10) runCatching { LocalDate.parse(s) }.getOrNull()?.let { return Parsed(it.atStartOfDay(zone).toInstant(), true, it) }
        runCatching { OffsetDateTime.parse(s) }.getOrNull()?.let { return Parsed(it.toInstant(), false, it.atZoneSameInstant(zone).toLocalDate()) }
        runCatching { LocalDateTime.parse(s) }.getOrNull()?.let { val z = it.atZone(zone); return Parsed(z.toInstant(), false, z.toLocalDate()) }
        return null
    }

    /** `2026-03-01T09:30:00+09:00` in `zone`. */
    fun format(i: Instant, zone: ZoneId = ZoneId.systemDefault()): String = DateTimeFormatter.ISO_OFFSET_DATE_TIME.format(i.atZone(zone).withNano(0).toOffsetDateTime())

    fun format(ms: Long, zone: ZoneId = ZoneId.systemDefault()) = format(Instant.ofEpochMilli(ms), zone)

    /** `2026-03-01` in `zone`. */
    fun day(i: Instant, zone: ZoneId = ZoneId.systemDefault()): String = i.atZone(zone).toLocalDate().toString()
}

/** What the app sends back over the device connection. */
object DeviceMessage {
    fun hello(name: String, model: String, services: List<DeviceService>) = buildJsonObject {
        put("type", "hello"); put("name", name); put("model", model)
        put("services", JsonArray(services.map { JsonPrimitive(it.id) }))
    }.toString()

    fun result(id: Long, value: JsonElement) = buildJsonObject { put("type", "result"); put("id", id); put("result", value) }.toString()
    fun error(id: Long, message: String) = buildJsonObject { put("type", "result"); put("id", id); put("error", message) }.toString()
}

fun Double.round1() = Math.round(this * 10) / 10.0
