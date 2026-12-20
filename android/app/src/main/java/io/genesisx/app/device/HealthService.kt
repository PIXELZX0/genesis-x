package io.genesisx.app.device

import android.content.Context
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.aggregate.AggregateMetric
import androidx.health.connect.client.aggregate.AggregationResult
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.ActiveCaloriesBurnedRecord
import androidx.health.connect.client.records.DistanceRecord
import androidx.health.connect.client.records.ExerciseSessionRecord
import androidx.health.connect.client.records.HeartRateRecord
import androidx.health.connect.client.records.Record
import androidx.health.connect.client.records.RestingHeartRateRecord
import androidx.health.connect.client.records.SleepSessionRecord
import androidx.health.connect.client.records.StepsRecord
import androidx.health.connect.client.records.WeightRecord
import androidx.health.connect.client.request.AggregateGroupByDurationRequest
import androidx.health.connect.client.request.AggregateGroupByPeriodRequest
import androidx.health.connect.client.request.AggregateRequest
import androidx.health.connect.client.request.ReadRecordsRequest
import androidx.health.connect.client.time.TimeRangeFilter
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.Period
import java.time.ZoneId
import kotlin.reflect.KClass

/**
 * The `health` tool through Health Connect (ios HealthService): a day's summary, and values
 * by period or by sample. Android reads only; the iPhone app also logs values.
 */
class HealthService(private val context: Context) {
    /** One kind of value: its record, how it adds up, and the unit the tool shows. */
    private class Kind(
        val record: KClass<out Record>,
        val unit: String,
        val total: AggregateMetric<*>? = null,
        val avg: AggregateMetric<*>? = null,
        val min: AggregateMetric<*>? = null,
        val max: AggregateMetric<*>? = null,
    ) {
        val cumulative get() = total != null
    }

    private val kinds = mapOf(
        "steps" to Kind(StepsRecord::class, "steps", total = StepsRecord.COUNT_TOTAL),
        "distance" to Kind(DistanceRecord::class, "km", total = DistanceRecord.DISTANCE_TOTAL),
        "active_energy" to Kind(ActiveCaloriesBurnedRecord::class, "kcal", total = ActiveCaloriesBurnedRecord.ACTIVE_CALORIES_TOTAL),
        "heart_rate" to Kind(HeartRateRecord::class, "bpm", avg = HeartRateRecord.BPM_AVG, min = HeartRateRecord.BPM_MIN, max = HeartRateRecord.BPM_MAX),
        "resting_heart_rate" to Kind(RestingHeartRateRecord::class, "bpm", avg = RestingHeartRateRecord.BPM_AVG, min = RestingHeartRateRecord.BPM_MIN, max = RestingHeartRateRecord.BPM_MAX),
        "body_mass" to Kind(WeightRecord::class, "kg", avg = WeightRecord.WEIGHT_AVG, min = WeightRecord.WEIGHT_MIN, max = WeightRecord.WEIGHT_MAX),
    )

    /** What the switch asks Health Connect for. */
    val permissions: Set<String> = (kinds.values.map { it.record } + SleepSessionRecord::class + ExerciseSessionRecord::class)
        .map { HealthPermission.getReadPermission(it) }.toSet()

    val available get() = HealthConnectClient.getSdkStatus(context) == HealthConnectClient.SDK_AVAILABLE

    private fun client(): HealthConnectClient {
        if (!available) throw DeviceError("Health Connect is not available on this phone")
        return HealthConnectClient.getOrCreate(context)
    }

    suspend fun granted(): Set<String> = if (available) client().permissionController.getGrantedPermissions() else emptySet()

    private val zone get() = ZoneId.systemDefault()

    suspend fun run(action: String, a: DeviceArgs): JsonElement {
        val c = client()
        if (granted().isEmpty()) throw DeviceError("Health Connect access for Genesis X is off. The person can turn it on in Health Connect › App permissions.")
        return when (action) {
            "summary" -> summary(c, a)
            "query" -> query(c, a)
            "log" -> throw DeviceError("logging health values is not available on Android yet; only summary and query are")
            else -> throw unknownAction("health", action)
        }
    }

    private fun number(v: Any?): Double? = when (v) {
        null -> null
        is Long -> v.toDouble()
        is Double -> v
        is androidx.health.connect.client.units.Length -> v.inKilometers
        is androidx.health.connect.client.units.Energy -> v.inKilocalories
        is androidx.health.connect.client.units.Mass -> v.inKilograms
        else -> null
    }?.round1()

    private fun AggregationResult.num(m: AggregateMetric<*>?) = m?.let { number(this[it]) }

    private fun valueJson(r: AggregationResult, k: Kind): JsonObject? = if (k.cumulative) {
        r.num(k.total)?.let { buildJsonObject { put("value", it); put("unit", k.unit) } }
    } else {
        r.num(k.avg)?.let { avg -> buildJsonObject { put("average", avg); put("unit", k.unit); r.num(k.min)?.let { put("min", it) }; r.num(k.max)?.let { put("max", it) } } }
    }

    private suspend fun summary(c: HealthConnectClient, a: DeviceArgs): JsonElement {
        val day = a.date("date")?.day ?: LocalDate.now(zone)
        val start = day.atStartOfDay(zone).toInstant()
        val end = day.plusDays(1).atStartOfDay(zone).toInstant()
        val granted = granted()
        val usable = kinds.filter { HealthPermission.getReadPermission(it.value.record) in granted }
        val metrics = usable.values.flatMap { listOfNotNull(it.total, it.avg, it.min, it.max) }.toSet()
        val r = if (metrics.isEmpty()) null else c.aggregate(AggregateRequest(metrics, TimeRangeFilter.between(start, end)))
        return buildJsonObject {
            put("date", day.toString()); put("time_zone", zone.id)
            if (r != null) for ((key, k) in usable) valueJson(r, k)?.let { put(key, it) }
            // The night that ended this morning: from 6 pm the day before.
            if (HealthPermission.getReadPermission(SleepSessionRecord::class) in granted) {
                sleep(c, start.minus(Duration.ofHours(6)), start.plus(Duration.ofHours(18)), 10).firstOrNull()?.let { put("sleep", it) }
            }
            if (HealthPermission.getReadPermission(ExerciseSessionRecord::class) in granted) {
                val w = workouts(c, start, end, 20)
                if (w.isNotEmpty()) put("workouts", JsonArray(w))
            }
        }
    }

    private suspend fun query(c: HealthConnectClient, a: DeviceArgs): JsonElement {
        val type = a.require("type")
        val end = a.date("end")?.instant ?: Instant.now()
        val start = a.date("start")?.instant ?: end.atZone(zone).toLocalDate().minusDays(7).atStartOfDay(zone).toInstant()
        if (start >= end) throw DeviceError("start must be before end")
        val interval = a.string("interval") ?: "day"
        val limit = a.limit(100, 1000)
        return buildJsonObject {
            put("type", type); put("from", DeviceDates.format(start)); put("to", DeviceDates.format(end)); put("time_zone", zone.id)
            when (type) {
                "sleep" -> put("nights", JsonArray(sleep(c, start, end, limit)))
                "workouts" -> put("workouts", JsonArray(workouts(c, start, end, limit)))
                else -> {
                    val k = kinds[type] ?: throw DeviceError("health on Android has the types ${(kinds.keys + listOf("sleep", "workouts")).joinToString()}; $type is not one")
                    put("unit", k.unit)
                    if (interval == "none") put("samples", JsonArray(samples(c, k, start, end, limit)))
                    else put(if (k.cumulative) "totals" else "averages", JsonArray(periods(c, k, start, end, interval)))
                }
            }
        }
    }

    /** Totals or averages per period, oldest first, leaving out empty periods. */
    private suspend fun periods(c: HealthConnectClient, k: Kind, start: Instant, end: Instant, interval: String): List<JsonObject> {
        val metrics = listOfNotNull(k.total, k.avg, k.min, k.max).toSet()
        val rows: List<Pair<Instant, AggregationResult>> = when (interval) {
            "hour" -> c.aggregateGroupByDuration(AggregateGroupByDurationRequest(metrics, TimeRangeFilter.between(start, end), Duration.ofHours(1)))
                .map { it.startTime to it.result }
            "day", "week", "month" -> {
                val p = when (interval) { "day" -> Period.ofDays(1); "week" -> Period.ofWeeks(1); else -> Period.ofMonths(1) }
                val from = LocalDateTime.ofInstant(start, zone); val to = LocalDateTime.ofInstant(end, zone)
                c.aggregateGroupByPeriod(AggregateGroupByPeriodRequest(metrics, TimeRangeFilter.between(from, to), p))
                    .map { it.startTime.atZone(zone).toInstant() to it.result }
            }
            else -> throw DeviceError("interval is hour, day, week, month or none")
        }
        return rows.mapNotNull { (at, r) ->
            val v = valueJson(r, k) ?: return@mapNotNull null
            buildJsonObject {
                put("start", if (interval == "hour") DeviceDates.format(at) else DeviceDates.day(at))
                v.forEach { (key, value) -> if (key != "unit") put(key, value) }
            }
        }
    }

    private suspend fun samples(c: HealthConnectClient, k: Kind, start: Instant, end: Instant, limit: Int): List<JsonObject> {
        val range = TimeRangeFilter.between(start, end)
        return when (k.record) {
            StepsRecord::class -> c.readRecords(ReadRecordsRequest(StepsRecord::class, range, pageSize = limit)).records.map { s(it.startTime, it.endTime, it.count.toDouble()) }
            DistanceRecord::class -> c.readRecords(ReadRecordsRequest(DistanceRecord::class, range, pageSize = limit)).records.map { s(it.startTime, it.endTime, it.distance.inKilometers) }
            ActiveCaloriesBurnedRecord::class -> c.readRecords(ReadRecordsRequest(ActiveCaloriesBurnedRecord::class, range, pageSize = limit)).records.map { s(it.startTime, it.endTime, it.energy.inKilocalories) }
            HeartRateRecord::class -> c.readRecords(ReadRecordsRequest(HeartRateRecord::class, range, pageSize = limit)).records.flatMap { r -> r.samples.map { s(it.time, null, it.beatsPerMinute.toDouble()) } }.take(limit)
            RestingHeartRateRecord::class -> c.readRecords(ReadRecordsRequest(RestingHeartRateRecord::class, range, pageSize = limit)).records.map { s(it.time, null, it.beatsPerMinute.toDouble()) }
            WeightRecord::class -> c.readRecords(ReadRecordsRequest(WeightRecord::class, range, pageSize = limit)).records.map { s(it.time, null, it.weight.inKilograms) }
            else -> emptyList()
        }
    }

    private fun s(start: Instant, end: Instant?, v: Double) = buildJsonObject {
        put("start", DeviceDates.format(start)); end?.let { put("end", DeviceDates.format(it)) }; put("value", v.round1())
    }

    private val stageNames = mapOf(
        SleepSessionRecord.STAGE_TYPE_AWAKE to "awake", SleepSessionRecord.STAGE_TYPE_LIGHT to "core", SleepSessionRecord.STAGE_TYPE_DEEP to "deep",
        SleepSessionRecord.STAGE_TYPE_REM to "rem", SleepSessionRecord.STAGE_TYPE_SLEEPING to "asleep", SleepSessionRecord.STAGE_TYPE_OUT_OF_BED to "awake",
    )

    /** Nights, newest first: when they started and ended, time asleep, and minutes per stage. */
    private suspend fun sleep(c: HealthConnectClient, start: Instant, end: Instant, limit: Int): List<JsonObject> =
        c.readRecords(ReadRecordsRequest(SleepSessionRecord::class, TimeRangeFilter.between(start, end), ascendingOrder = false, pageSize = limit)).records.map { r ->
            val stages = r.stages.groupBy { stageNames[it.stage] ?: "asleep" }.mapValues { (_, l) -> l.sumOf { Duration.between(it.startTime, it.endTime).toMinutes() } }
            val awake = stages["awake"] ?: 0
            val total = Duration.between(r.startTime, r.endTime).toMinutes()
            buildJsonObject {
                put("start", DeviceDates.format(r.startTime)); put("end", DeviceDates.format(r.endTime))
                put("in_bed_minutes", total)
                put("asleep_minutes", if (stages.isEmpty()) total else stages.filterKeys { it != "awake" }.values.sum())
                if (awake > 0) put("awake_minutes", awake)
                if (stages.isNotEmpty()) put("stages", buildJsonObject { stages.filterKeys { it != "awake" }.forEach { (k, v) -> put(k, v) } })
            }
        }

    private suspend fun workouts(c: HealthConnectClient, start: Instant, end: Instant, limit: Int): List<JsonObject> =
        c.readRecords(ReadRecordsRequest(ExerciseSessionRecord::class, TimeRangeFilter.between(start, end), ascendingOrder = false, pageSize = limit)).records.map { r ->
            buildJsonObject {
                put("type", ExerciseSessionRecord.EXERCISE_TYPE_INT_TO_STRING_MAP[r.exerciseType] ?: "other")
                r.title?.let { put("title", it) }
                put("start", DeviceDates.format(r.startTime)); put("end", DeviceDates.format(r.endTime))
                put("minutes", Duration.between(r.startTime, r.endTime).toMinutes())
            }
        }
}
