package io.genesisx.app.device

import android.content.Context
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.GXClient
import io.genesisx.app.core.GXError
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.long
import io.genesisx.app.core.obj
import io.genesisx.app.core.str
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.time.Instant

/**
 * Lets agents that work for the signed-in person use what the person shares from this phone:
 * calendar, contacts, location and Health Connect (ios/App/Device/DeviceBridge.swift).
 *
 * While the app is in use (and a minute after it goes to the background) it holds a
 * connection to `/api/orgs/{org}/devices/connect`, tells the server which services are on,
 * and answers the agents' calls. Each service is off until the person turns it on under
 * Account › Agent access. Nothing connects while every service is off. The choices are kept
 * per server.
 */
object DeviceBridge {
    sealed interface Status {
        data object Off : Status
        data object Connecting : Status
        data object Connected : Status
        /** The server is older than 0.8.0 and has no device connection. */
        data object Unsupported : Status
        data class Failed(val message: String) : Status
    }

    data class Recent(val tool: String, val action: String, val at: Instant, val ok: Boolean)

    var status by mutableStateOf<Status>(Status.Off); private set
    var services by mutableStateOf<Set<DeviceService>>(emptySet()); private set
    val recent = mutableStateListOf<Recent>()

    private lateinit var context: Context
    lateinit var handlers: DeviceHandlers; private set
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var client: GXClient? = null
    private var org: String? = null
    private var server: String? = null
    private var foreground = false
    private var lingering: Job? = null
    private var loop: Job? = null
    private var socket: WebSocket? = null

    fun init(context: Context) {
        this.context = context.applicationContext
        handlers = DeviceHandlers(this.context)
        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                foreground = true
                lingering?.cancel()
                ensure()
            }

            override fun onStop(owner: LifecycleOwner) {
                foreground = false
                // Keep answering for a minute after the app goes away, then let go.
                lingering = scope.launch { delay(60_000); ensure() }
            }
        })
    }

    private fun prefs() = context.getSharedPreferences("gx.device", Context.MODE_PRIVATE)

    /** Called when the app signs in, launches signed in, or changes organization. */
    fun update(app: AppModel) {
        val s = app.current
        val c = app.client
        val o = app.orgId
        if (app.phase != AppModel.Phase.Ready || s == null || c == null || o == null) return stop()
        if (s.id != server) services = prefs().getStringSet("services.${s.id}", emptySet())!!.mapNotNull(DeviceService::of).toSet()
        val changed = c !== client || o != org || s.id != server
        client = c; org = o; server = s.id
        if (changed) disconnect()
        ensure()
    }

    /** Signed out, or left the server. */
    fun stop() {
        disconnect()
        client = null; org = null; server = null
        services = emptySet()
        status = Status.Off
    }

    /** Turns a service on or off. The screen asks Android for the permission first. */
    fun set(service: DeviceService, on: Boolean) {
        services = if (on) services + service else services - service
        server?.let { prefs().edit().putStringSet("services.$it", services.map { s -> s.id }.toSet()).apply() }
        if (status == Status.Connected && services.isNotEmpty()) socket?.send(hello())
        ensure()
    }

    private val wanted get() = client != null && org != null && services.isNotEmpty() && (foreground || lingering?.isActive == true)

    private fun ensure() {
        if (!wanted) disconnect()
        else if (loop == null) {
            status = Status.Connecting
            val c = client!!; val o = org!!
            loop = scope.launch { run(c, o) }
        }
    }

    private fun disconnect() {
        loop?.cancel(); loop = null
        socket?.close(1000, null); socket = null
        if (status != Status.Unsupported) status = Status.Off
    }

    private fun hello() = DeviceMessage.hello(
        android.provider.Settings.Global.getString(context.contentResolver, android.provider.Settings.Global.DEVICE_NAME) ?: Build.MODEL,
        "${Build.MANUFACTURER} ${Build.MODEL}".trim(),
        DeviceService.entries.filter { it in services },
    )

    private suspend fun run(c: GXClient, org: String) {
        var wait = 2_000L
        while (scope.isActive && loop?.isActive != false) {
            try {
                // Servers before 0.8.0 have no device connection.
                c.get<JsonElement>("/api/orgs/$org/devices")
                val closed = kotlinx.coroutines.CompletableDeferred<Throwable?>()
                val ws = c.webSocket("/api/orgs/$org/devices/connect", object : WebSocketListener() {
                    override fun onOpen(webSocket: WebSocket, response: Response) {
                        webSocket.send(hello())
                        scope.launch { status = Status.Connected }
                    }

                    override fun onMessage(webSocket: WebSocket, text: String) {
                        val v = runCatching { GXJson.parseToJsonElement(text) as? JsonObject }.getOrNull() ?: return
                        if (v.str("type") != "call") return
                        val id = v.long("id") ?: return
                        scope.launch { answer(id, v.str("service") ?: "", v.str("action") ?: "", DeviceArgs(v.obj("args") ?: JsonObject(emptyMap())), webSocket) }
                    }

                    override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { closed.complete(null) }
                    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) { closed.complete(t) }
                })
                socket = ws
                val failure = closed.await()
                if (status == Status.Connected) wait = 2_000L
                failure?.let { status = Status.Failed(it.message ?: it.toString()) }
            } catch (e: GXError) {
                if (e.status == 404 || e.status == 405) { status = Status.Unsupported; loop = null; return }
                status = Status.Failed(e.message ?: "")
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                status = Status.Failed(e.message ?: e.toString())
            }
            socket = null
            delay(wait)
            wait = minOf(wait * 2, 30_000L)
            if (status == Status.Connected) status = Status.Connecting
        }
    }

    private suspend fun answer(id: Long, serviceName: String, action: String, args: DeviceArgs, ws: WebSocket) {
        val service = DeviceService.of(serviceName)
        val reply = try {
            if (service == null) throw DeviceError("this version of the app does not know $serviceName")
            if (service !in services) throw DeviceError("$serviceName is turned off on this device")
            DeviceMessage.result(id, handlers.run(service, action, args))
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            DeviceMessage.error(id, e.message ?: e.toString())
        }
        recent.add(0, Recent(serviceName, action, Instant.now(), !reply.contains("\"error\"")))
        while (recent.size > 20) recent.removeAt(recent.size - 1)
        ws.send(reply)
    }
}

/** Runs each service's calls. */
class DeviceHandlers(context: Context) {
    val calendar = CalendarService(context)
    val contacts = ContactsService(context)
    val location = LocationService(context)
    val health = HealthService(context)

    /** The Android permissions a service needs (Health Connect asks through its own screen). */
    fun permissions(s: DeviceService): Array<String> = when (s) {
        DeviceService.Calendar -> arrayOf(android.Manifest.permission.READ_CALENDAR, android.Manifest.permission.WRITE_CALENDAR)
        DeviceService.Contacts -> arrayOf(android.Manifest.permission.READ_CONTACTS, android.Manifest.permission.WRITE_CONTACTS)
        DeviceService.Location -> arrayOf(android.Manifest.permission.ACCESS_FINE_LOCATION, android.Manifest.permission.ACCESS_COARSE_LOCATION)
        DeviceService.Health -> emptyArray()
    }

    suspend fun run(s: DeviceService, action: String, a: DeviceArgs): JsonElement = when (s) {
        DeviceService.Calendar -> calendar.run(action, a)
        DeviceService.Contacts -> contacts.run(action, a)
        DeviceService.Location -> location.run(action, a)
        DeviceService.Health -> health.run(action, a)
    }
}
