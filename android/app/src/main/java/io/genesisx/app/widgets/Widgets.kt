package io.genesisx.app.widgets

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetManager
import androidx.glance.appwidget.updateAll
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import io.genesisx.app.MainActivity
import io.genesisx.app.core.CustomWidget
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.Servers
import io.genesisx.app.core.WidgetHome
import io.genesisx.app.core.widget
import io.genesisx.app.core.widgetHome
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import java.util.concurrent.TimeUnit

/** What the home-screen widgets show, fetched for the server and organization the app is on, with the last answer kept for when that fails. */
object Widgets {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private fun prefs(c: Context) = c.getSharedPreferences("gx.widgets", Context.MODE_PRIVATE)

    /** The approvals, agents and widget count, or null when the app is signed out. */
    suspend fun home(c: Context): WidgetHome? {
        val (client, org) = Servers.sharedClient() ?: return null
        return runCatching { client.widgetHome(org) }.onSuccess {
            prefs(c).edit().putString("home.$org", GXJson.encodeToString(WidgetHome.serializer(), it)).apply()
        }.getOrElse {
            prefs(c).getString("home.$org", null)?.let { s -> runCatching { GXJson.decodeFromString(WidgetHome.serializer(), s) }.getOrNull() }
        }
    }

    suspend fun custom(c: Context, id: String): CustomWidget? {
        val (client, _) = Servers.sharedClient() ?: return null
        return runCatching { client.widget(id) }.onSuccess {
            prefs(c).edit().putString("custom.$id", GXJson.encodeToString(CustomWidget.serializer(), it)).apply()
        }.getOrElse {
            prefs(c).getString("custom.$id", null)?.let { s -> runCatching { GXJson.decodeFromString(CustomWidget.serializer(), s) }.getOrNull() }
        }
    }

    /** Which custom widget a home-screen widget shows (picked when it was placed). */
    fun customFor(c: Context, appWidgetId: Int): String? = prefs(c).getString("pick.$appWidgetId", null)
    fun setCustomFor(c: Context, appWidgetId: Int, id: String) = prefs(c).edit().putString("pick.$appWidgetId", id).apply()

    /**
     * Asks the launcher to place a custom widget showing `id`. The launcher answers through
     * [PinReceiver] with the new widget's id; launchers without pinning return false.
     */
    fun pin(c: Context, id: String): Boolean {
        val m = android.appwidget.AppWidgetManager.getInstance(c)
        if (!m.isRequestPinAppWidgetSupported) return false
        val done = android.app.PendingIntent.getBroadcast(c, id.hashCode(), Intent(c, PinReceiver::class.java).putExtra("custom", id),
            android.app.PendingIntent.FLAG_UPDATE_CURRENT or android.app.PendingIntent.FLAG_MUTABLE)
        return m.requestPinAppWidget(android.content.ComponentName(c, CustomWidgetReceiver::class.java), null, done)
    }

    /** Told the id of a widget placed by [pin]: it shows the custom widget asked for. */
    class PinReceiver : android.content.BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val wid = intent.getIntExtra(android.appwidget.AppWidgetManager.EXTRA_APPWIDGET_ID, -1)
            val custom = intent.getStringExtra("custom") ?: return
            if (wid == -1) return
            setCustomFor(context, wid, custom)
            reloadAll(context)
        }
    }

    /** Opens the app at a genesisx:// link. */
    fun open(c: Context, link: String): Intent = Intent(Intent.ACTION_VIEW, Uri.parse(link), c, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)

    val all: List<GlanceAppWidget> get() = listOf(ApprovalsWidget(), AgentsWidget(), AskWidget(), CustomGlanceWidget())

    /** Asks every placed widget to load again (after sign-in, sign-out, an organization change or a decision). */
    fun reloadAll(c: Context) {
        val app = c.applicationContext
        scope.launch { all.forEach { w -> runCatching { w.updateAll(app) } } }
    }

    /** Keeps placed widgets current every 15 minutes, the shortest period Android allows in the background. */
    fun schedule(c: Context) {
        WorkManager.getInstance(c).enqueueUniquePeriodicWork(
            "gx.widgets", ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<RefreshWorker>(15, TimeUnit.MINUTES).build(),
        )
    }

    suspend fun anyPlaced(c: Context): Boolean {
        val m = GlanceAppWidgetManager(c)
        return all.any { m.getGlanceIds(it.javaClass).isNotEmpty() }
    }

    class RefreshWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
        override suspend fun doWork(): Result {
            if (!anyPlaced(applicationContext)) return Result.success()
            all.forEach { runCatching { it.updateAll(applicationContext) } }
            return Result.success()
        }
    }
}
