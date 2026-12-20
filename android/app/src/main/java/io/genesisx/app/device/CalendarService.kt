package io.genesisx.app.device

import android.Manifest
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.database.Cursor
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import android.provider.CalendarContract.Reminders
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset

/** The `calendar` tool, through Android's calendar provider (ios EventsService). */
class CalendarService(private val context: Context) {
    private val cr get() = context.contentResolver
    private val zone get() = ZoneId.systemDefault()

    private fun allowed() = context.checkSelfPermission(Manifest.permission.READ_CALENDAR) == PackageManager.PERMISSION_GRANTED &&
        context.checkSelfPermission(Manifest.permission.WRITE_CALENDAR) == PackageManager.PERMISSION_GRANTED

    suspend fun run(action: String, a: DeviceArgs): JsonElement = withContext(Dispatchers.IO) {
        if (!allowed()) throw notAllowed("Calendar")
        when (action) {
            "list_calendars" -> JsonArray(calendars().map { c ->
                buildJsonObject {
                    put("id", c.id.toString()); put("title", c.title); put("account", c.account)
                    put("writable", c.writable); put("default", c.primary)
                }
            })
            "list_events" -> listEvents(a)
            "create_event" -> create(a)
            "update_event" -> update(a)
            "delete_event" -> delete(a)
            else -> throw unknownAction("calendar", action)
        }
    }

    private data class Cal(val id: Long, val title: String, val account: String, val writable: Boolean, val primary: Boolean)

    private fun calendars(): List<Cal> {
        val out = mutableListOf<Cal>()
        cr.query(Calendars.CONTENT_URI, arrayOf(Calendars._ID, Calendars.CALENDAR_DISPLAY_NAME, Calendars.ACCOUNT_NAME, Calendars.CALENDAR_ACCESS_LEVEL, Calendars.IS_PRIMARY, Calendars.VISIBLE), null, null, null)?.use { c ->
            while (c.moveToNext()) {
                if (c.getInt(5) == 0) continue
                out += Cal(c.getLong(0), c.getString(1) ?: "", c.getString(2) ?: "", c.getInt(3) >= Calendars.CAL_ACCESS_CONTRIBUTOR, c.getInt(4) == 1)
            }
        }
        return out
    }

    private fun findCalendar(id: String): Cal = calendars().firstOrNull { it.id.toString() == id } ?: throw DeviceError("no calendar with id $id")

    private fun defaultCalendar(): Cal = calendars().let { list -> list.firstOrNull { it.primary && it.writable } ?: list.firstOrNull { it.writable } }
        ?: throw DeviceError("there is no calendar to write to; pass calendar_id from list_calendars")

    private val instanceCols = arrayOf(
        Instances.EVENT_ID, Instances.BEGIN, Instances.END, Instances.TITLE, Instances.EVENT_LOCATION, Instances.DESCRIPTION,
        Instances.ALL_DAY, Instances.CALENDAR_ID, Instances.CALENDAR_DISPLAY_NAME, Instances.RRULE, Instances.CUSTOM_APP_URI,
    )

    private fun endOfDay(i: Instant): Instant = i.atZone(zone).toLocalDate().plusDays(1).atStartOfDay(zone).toInstant()

    private fun listEvents(a: DeviceArgs): JsonElement {
        val start = a.date("start", zone)?.instant ?: LocalDate.now(zone).atStartOfDay(zone).toInstant()
        var end = a.date("end", zone)?.let { if (it.dateOnly) endOfDay(it.instant) else it.instant } ?: LocalDate.now(zone).plusDays(8).atStartOfDay(zone).toInstant()
        if (end <= start) end = endOfDay(start)
        val cal = a.string("calendar_id")?.let { findCalendar(it) }
        val q = a.string("query")?.lowercase()
        val uri = Instances.CONTENT_URI.buildUpon().also { ContentUris.appendId(it, start.toEpochMilli()); ContentUris.appendId(it, end.toEpochMilli()) }.build()
        val events = mutableListOf<JsonObject>()
        cr.query(uri, instanceCols, cal?.let { "${Instances.CALENDAR_ID} = ?" }, cal?.let { arrayOf(it.id.toString()) }, "${Instances.BEGIN} ASC")?.use { c ->
            while (c.moveToNext()) {
                if (q != null && listOf(3, 4, 5).none { c.getString(it)?.lowercase()?.contains(q) == true }) continue
                events += json(c)
            }
        }
        val limit = a.limit(100)
        return buildJsonObject {
            put("time_zone", zone.id); put("from", DeviceDates.format(start, zone)); put("to", DeviceDates.format(end, zone))
            put("events", JsonArray(events.take(limit)))
            if (events.size > limit) put("more", events.size - limit)
        }
    }

    /** One instance as the tool shows it. Repeating events get `|` and when the occurrence starts, so a change can be for it alone. */
    private fun json(c: Cursor): JsonObject {
        val id = c.getLong(0)
        val begin = c.getLong(1); val end = c.getLong(2)
        val allDay = c.getInt(6) == 1
        val repeats = !c.getString(9).isNullOrEmpty()
        return buildJsonObject {
            put("id", if (repeats) "$id|${begin / 1000}" else "$id")
            put("title", c.getString(3) ?: "")
            // All-day events are stored at UTC midnight.
            put("start", if (allDay) Instant.ofEpochMilli(begin).atOffset(ZoneOffset.UTC).toLocalDate().toString() else DeviceDates.format(begin, zone))
            put("end", if (allDay) Instant.ofEpochMilli(end).atOffset(ZoneOffset.UTC).toLocalDate().toString() else DeviceDates.format(end, zone))
            put("all_day", allDay)
            put("calendar", c.getString(8) ?: "")
            put("calendar_id", c.getLong(7).toString())
            c.getString(4)?.takeIf { it.isNotEmpty() }?.let { put("location", it) }
            c.getString(5)?.takeIf { it.isNotEmpty() }?.let { put("notes", it.take(2000)) }
            c.getString(10)?.takeIf { it.isNotEmpty() }?.let { put("url", it) }
            if (repeats) put("repeats", true)
            val alerts = alerts(id)
            if (alerts.isNotEmpty()) put("alerts", JsonArray(alerts.map { JsonPrimitive(it) }))
        }
    }

    private fun alerts(event: Long): List<Int> {
        val out = mutableListOf<Int>()
        cr.query(Reminders.CONTENT_URI, arrayOf(Reminders.MINUTES), "${Reminders.EVENT_ID} = ?", arrayOf(event.toString()), null)?.use { c -> while (c.moveToNext()) out += c.getInt(0) }
        return out
    }

    private fun one(eventId: Long, begin: Long?): JsonObject {
        val from = begin ?: eventStart(eventId)
        val uri = Instances.CONTENT_URI.buildUpon().also { ContentUris.appendId(it, from - 86_400_000L * 366); ContentUris.appendId(it, from + 86_400_000L * 366) }.build()
        cr.query(uri, instanceCols, "${Instances.EVENT_ID} = ?", arrayOf(eventId.toString()), "${Instances.BEGIN} ASC")?.use { c ->
            var best: JsonObject? = null
            while (c.moveToNext()) { if (best == null || c.getLong(1) == from) best = json(c); if (c.getLong(1) == from) break }
            best?.let { return it }
        }
        throw DeviceError("no event with id $eventId; list_events gives the ids")
    }

    private fun eventStart(id: Long): Long = cr.query(ContentUris.withAppendedId(Events.CONTENT_URI, id), arrayOf(Events.DTSTART), null, null, null)?.use { c ->
        if (c.moveToFirst()) c.getLong(0) else null
    } ?: throw DeviceError("no event with id $id; list_events gives the ids")

    /** The event id and, for one occurrence of a repeating event, when it starts (ms). */
    private fun parseId(id: String): Pair<Long, Long?> {
        val p = id.split("|", limit = 2)
        val ev = p[0].toLongOrNull() ?: throw DeviceError("no event with id $id; list_events gives the ids")
        return ev to p.getOrNull(1)?.toLongOrNull()?.times(1000)
    }

    /** Fields shared by create and update. */
    private fun values(a: DeviceArgs, v: ContentValues, allDay: Boolean, start: DeviceDates.Parsed?, end: DeviceDates.Parsed?, duration: Long) {
        a.string("title")?.let { v.put(Events.TITLE, it) }
        if (a.has("location")) v.put(Events.EVENT_LOCATION, a.string("location"))
        if (a.has("notes")) v.put(Events.DESCRIPTION, a.string("notes"))
        if (a.has("url")) v.put(Events.CUSTOM_APP_URI, a.string("url"))
        if (start != null || a.has("all_day")) v.put(Events.ALL_DAY, if (allDay) 1 else 0)
        if (start != null) {
            val s = if (allDay) start.day.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() else start.instant.toEpochMilli()
            val e = when {
                end != null && allDay -> end.day.plusDays(if (end.day == start.day) 1 else 0).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
                end != null -> end.instant.toEpochMilli()
                allDay -> start.day.plusDays(1).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
                else -> s + duration
            }
            if (e < s) throw DeviceError("end is before start")
            v.put(Events.DTSTART, s)
            v.put(Events.DTEND, e)
            v.put(Events.EVENT_TIMEZONE, if (allDay) "UTC" else zone.id)
        } else if (end != null) {
            v.put(Events.DTEND, end.instant.toEpochMilli())
        }
    }

    private fun setAlerts(event: Long, a: DeviceArgs) {
        val alerts = a.ints("alerts") ?: return
        cr.delete(Reminders.CONTENT_URI, "${Reminders.EVENT_ID} = ?", arrayOf(event.toString()))
        for (m in alerts) cr.insert(Reminders.CONTENT_URI, ContentValues().apply {
            put(Reminders.EVENT_ID, event); put(Reminders.MINUTES, m); put(Reminders.METHOD, Reminders.METHOD_ALERT)
        })
    }

    private fun create(a: DeviceArgs): JsonElement {
        a.require("title")
        val start = a.date("start", zone) ?: throw DeviceError("start is required")
        val cal = a.string("calendar_id")?.let { findCalendar(it) } ?: defaultCalendar()
        if (!cal.writable) throw DeviceError("the calendar ${cal.title} is read-only")
        val v = ContentValues().apply { put(Events.CALENDAR_ID, cal.id) }
        values(a, v, a.bool("all_day") ?: start.dateOnly, start, a.date("end", zone), 3_600_000L)
        val uri = cr.insert(Events.CONTENT_URI, v) ?: throw DeviceError("the calendar did not save the event")
        val id = ContentUris.parseId(uri)
        setAlerts(id, a)
        return one(id, null)
    }

    private fun update(a: DeviceArgs): JsonElement {
        val (id, occurrence) = parseId(a.require("id"))
        val cur = cr.query(ContentUris.withAppendedId(Events.CONTENT_URI, id), arrayOf(Events.DTSTART, Events.DTEND, Events.ALL_DAY, Events.RRULE, Events.DURATION), null, null, null)?.use { c ->
            if (c.moveToFirst()) arrayOf(c.getLong(0), c.getLong(1), c.getInt(2).toLong()) to c.getString(3) else null
        } ?: throw DeviceError("no event with id $id; list_events gives the ids")
        val duration = (cur.first[1] - cur.first[0]).takeIf { it > 0 } ?: 3_600_000L
        val allDay = a.bool("all_day") ?: (cur.first[2] == 1L)
        val v = ContentValues()
        values(a, v, allDay, a.date("start", zone), a.date("end", zone), duration)
        a.string("calendar_id")?.let { v.put(Events.CALENDAR_ID, findCalendar(it).id) }
        if (occurrence != null && a.string("span") != "future" && !cur.second.isNullOrEmpty()) {
            // Only this occurrence: an exception to the series.
            v.put(Events.ORIGINAL_INSTANCE_TIME, occurrence)
            val ex = cr.insert(ContentUris.withAppendedId(Events.CONTENT_EXCEPTION_URI, id), v) ?: throw DeviceError("the calendar did not save the change")
            val newId = ContentUris.parseId(ex)
            setAlerts(newId, a)
            return one(newId, null)
        }
        if (v.size() > 0) cr.update(ContentUris.withAppendedId(Events.CONTENT_URI, id), v, null, null)
        setAlerts(id, a)
        return one(id, occurrence)
    }

    private fun delete(a: DeviceArgs): JsonElement {
        val (id, occurrence) = parseId(a.require("id"))
        val ev = one(id, occurrence)
        val title = (ev["title"] as? JsonPrimitive)?.content ?: ""
        if (occurrence != null && a.string("span") != "future") {
            cr.insert(ContentUris.withAppendedId(Events.CONTENT_EXCEPTION_URI, id), ContentValues().apply {
                put(Events.ORIGINAL_INSTANCE_TIME, occurrence); put(Events.STATUS, Events.STATUS_CANCELED)
            })
        } else {
            cr.delete(ContentUris.withAppendedId(Events.CONTENT_URI, id), null, null)
        }
        return buildJsonObject { put("deleted", title) }
    }
}
