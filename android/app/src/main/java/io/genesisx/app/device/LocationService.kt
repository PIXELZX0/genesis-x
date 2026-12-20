package io.genesisx.app.device

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.location.Address
import android.location.Geocoder
import android.location.Location
import android.location.LocationManager
import android.os.CancellationSignal
import androidx.core.location.LocationManagerCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.time.ZoneId
import kotlin.coroutines.resume

/** The `location` tool (ios LocationService). */
class LocationService(private val context: Context) {
    private val lm get() = context.getSystemService(LocationManager::class.java)

    private fun allowed() = context.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED
    private fun precise() = context.checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED

    suspend fun run(action: String, a: DeviceArgs): JsonElement = when (action) {
        "current" -> current()
        "geocode" -> withContext(Dispatchers.IO) {
            val q = a.require("address")
            JsonArray(geocoder().getFromLocationName(q, 5).orEmpty().map { p ->
                buildJsonObject { put("latitude", p.latitude); put("longitude", p.longitude); put("address", address(p)) }
            })
        }
        "reverse_geocode" -> withContext(Dispatchers.IO) {
            val lat = a.double("latitude"); val lon = a.double("longitude")
            if (lat == null || lon == null) throw DeviceError("latitude and longitude are required")
            val p = geocoder().getFromLocation(lat, lon, 1)?.firstOrNull()
            buildJsonObject { put("address", p?.let(::address) ?: JsonNull) }
        }
        else -> throw unknownAction("location", action)
    }

    private fun geocoder(): Geocoder {
        if (!Geocoder.isPresent()) throw DeviceError("this phone has no geocoder")
        return Geocoder(context)
    }

    @SuppressLint("MissingPermission")
    private suspend fun fix(): Location {
        val provider = when {
            precise() && lm.isProviderEnabled(LocationManager.GPS_PROVIDER) -> LocationManager.GPS_PROVIDER
            lm.isProviderEnabled(LocationManager.NETWORK_PROVIDER) -> LocationManager.NETWORK_PROVIDER
            lm.isProviderEnabled(LocationManager.FUSED_PROVIDER) -> LocationManager.FUSED_PROVIDER
            else -> throw DeviceError("location is off on this phone (Settings › Location)")
        }
        lm.getLastKnownLocation(provider)?.let { if (System.currentTimeMillis() - it.time < 15_000 && it.accuracy <= 100) return it }
        return withTimeout(30_000) {
            suspendCancellableCoroutine { c ->
                val cancel = CancellationSignal()
                c.invokeOnCancellation { cancel.cancel() }
                LocationManagerCompat.getCurrentLocation(lm, provider, cancel, context.mainExecutor) { l ->
                    if (l != null) c.resume(l) else c.cancel(DeviceError("no location fix"))
                }
            }
        }
    }

    private suspend fun current(): JsonElement {
        if (!allowed()) throw notAllowed("Location")
        val l = fix()
        val addr = withContext(Dispatchers.IO) { runCatching { geocoder().getFromLocation(l.latitude, l.longitude, 1)?.firstOrNull() }.getOrNull() }
        return buildJsonObject {
            put("latitude", l.latitude); put("longitude", l.longitude)
            put("accuracy_m", Math.round(l.accuracy.toDouble()))
            put("at", DeviceDates.format(l.time))
            put("time_zone", ZoneId.systemDefault().id)
            put("precise", precise())
            if (l.hasAltitude()) put("altitude_m", Math.round(l.altitude))
            if (l.hasSpeed()) put("speed_mps", l.speed.toDouble().round1())
            if (l.hasBearing()) put("course_deg", Math.round(l.bearing.toDouble()))
            addr?.let { put("address", address(it)) }
        }
    }

    private fun address(p: Address): JsonObject = buildJsonObject {
        val parts = listOf(
            "name" to p.featureName, "street" to listOfNotNull(p.subThoroughfare, p.thoroughfare).joinToString(" "),
            "district" to p.subLocality, "city" to p.locality, "region" to p.adminArea, "postal_code" to p.postalCode,
            "country" to p.countryName, "country_code" to p.countryCode,
        )
        for ((k, v) in parts) if (!v.isNullOrEmpty()) put(k, v)
        if (p.maxAddressLineIndex >= 0) put("formatted", (0..p.maxAddressLineIndex).joinToString(", ") { p.getAddressLine(it) })
    }
}
