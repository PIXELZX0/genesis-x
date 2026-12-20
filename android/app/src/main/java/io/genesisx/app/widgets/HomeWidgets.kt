package io.genesisx.app.widgets

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.ColorFilter
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.Image
import androidx.glance.ImageProvider
import androidx.glance.LocalContext
import androidx.glance.LocalSize
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.background
import androidx.glance.layout.Alignment
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.size
import androidx.glance.layout.width
import androidx.glance.text.FontFamily
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import androidx.glance.unit.ColorProvider
import io.genesisx.app.R
import io.genesisx.app.core.L
import io.genesisx.app.core.WidgetHome
import io.genesisx.app.core.t
import io.genesisx.app.ui.Characters

// The built-in home-screen widgets, drawn as in design/screens-android/19-home.png.

private val bg = ColorProvider(Color(0xFF161616))
private val text1 = ColorProvider(Color(0xFFFAFAFA))
private val text2 = ColorProvider(Color(0xFFA3A3A3))
private val text3 = ColorProvider(Color(0xFF6B6B6B))
private val warn = ColorProvider(Color(0xFFF59E0B))
private val ok = ColorProvider(Color(0xFF22C55E))
private val idle = ColorProvider(Color(0xFF6B6B6B))

private fun character(c: Context, id: String?, color: String?): Bitmap? = Characters.picture(c, id, color, false)

@Composable
private fun Card(link: String, content: @Composable () -> Unit) {
    val c = LocalContext.current
    Box(
        GlanceModifier.fillMaxSize().background(bg).cornerRadius(24.dp).padding(16.dp).clickable(actionStartActivity(Widgets.open(c, link))),
        contentAlignment = Alignment.TopStart,
    ) { content() }
}

@Composable
private fun SignedOut() {
    Card("genesisx://") {
        Column(GlanceModifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically, horizontalAlignment = Alignment.CenterHorizontally) {
            Image(ImageProvider(R.drawable.ic_mark), null, GlanceModifier.size(28.dp), colorFilter = ColorFilter.tint(text2))
            Spacer(GlanceModifier.height(8.dp))
            Text(t("android.widget.signIn"), style = TextStyle(color = text2, fontSize = 13.sp))
        }
    }
}

@Composable
private fun Dot(color: ColorProvider) = Box(GlanceModifier.size(7.dp).background(color).cornerRadius(4.dp)) {}

abstract class HomeWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Exact

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        L.init(context)
        val home = Widgets.home(context)
        provideContent { if (home == null) SignedOut() else Content(home) }
    }

    @Composable abstract fun Content(home: WidgetHome)
}

/** How many approvals wait for the person, and the newest. */
class ApprovalsWidget : HomeWidget() {
    @Composable
    override fun Content(home: WidgetHome) {
        val c = LocalContext.current
        val a = home.approvals
        Card("genesisx://approvals") {
            Column(GlanceModifier.fillMaxSize()) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Image(ImageProvider(R.drawable.ic_shield), null, GlanceModifier.size(16.dp), colorFilter = ColorFilter.tint(warn))
                    Spacer(GlanceModifier.width(6.dp))
                    Text(t("approvals.title"), style = TextStyle(color = warn, fontSize = 14.sp, fontWeight = FontWeight.Medium))
                }
                Spacer(GlanceModifier.defaultWeight())
                Text("${a.count}", style = TextStyle(color = text1, fontSize = 44.sp, fontWeight = FontWeight.Medium))
                Text(if (a.count == 0) t("android.widget.nothingWaiting") else t("android.widget.waitingForYou"), style = TextStyle(color = text2, fontSize = 13.sp))
                a.items.firstOrNull()?.let { item ->
                    Spacer(GlanceModifier.height(8.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        character(c, item.character, item.character_color)?.let { Image(ImageProvider(it), null, GlanceModifier.size(16.dp)); Spacer(GlanceModifier.width(6.dp)) }
                        Text(item.summary, style = TextStyle(color = text2, fontSize = 12.sp, fontFamily = FontFamily.Monospace), maxLines = 1)
                    }
                }
            }
        }
    }
}

/** The organization's agents and whether each is working. */
class AgentsWidget : HomeWidget() {
    @Composable
    override fun Content(home: WidgetHome) {
        val c = LocalContext.current
        val size = LocalSize.current
        val per = (size.width.value / 84f).toInt().coerceIn(2, 6)
        val rows = if (size.height.value >= 250) 2 else 1
        Card("genesisx://agents") {
            Column(GlanceModifier.fillMaxSize()) {
                Row(GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(t("agents.title"), style = TextStyle(color = text2, fontSize = 14.sp, fontWeight = FontWeight.Medium), modifier = GlanceModifier.defaultWeight())
                    Text(home.org, style = TextStyle(color = text3, fontSize = 12.sp, fontFamily = FontFamily.Monospace), maxLines = 1)
                }
                Spacer(GlanceModifier.defaultWeight())
                if (home.agents.isEmpty()) Text(t("agents.empty"), style = TextStyle(color = text2, fontSize = 13.sp))
                home.agents.take(per * rows).chunked(per).forEach { row ->
                    Row(GlanceModifier.fillMaxWidth().padding(vertical = 4.dp)) {
                        row.forEach { a ->
                            Column(
                                GlanceModifier.defaultWeight().clickable(actionStartActivity(Widgets.open(c, "genesisx://agents/${a.id}/chat"))),
                                horizontalAlignment = Alignment.CenterHorizontally,
                            ) {
                                character(c, a.character, a.character_color)?.let { Image(ImageProvider(it), a.name, GlanceModifier.size(44.dp)) }
                                Spacer(GlanceModifier.height(6.dp))
                                Text(a.name, style = TextStyle(color = text1, fontSize = 13.sp, fontWeight = FontWeight.Medium), maxLines = 1)
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Dot(if (a.working) ok else idle)
                                    Spacer(GlanceModifier.width(4.dp))
                                    Text(if (a.working) t("android.widget.working") else t("android.widget.idle"), style = TextStyle(color = text2, fontSize = 12.sp))
                                }
                            }
                        }
                        repeat(per - row.size) { Spacer(GlanceModifier.defaultWeight()) }
                    }
                }
                Spacer(GlanceModifier.defaultWeight())
            }
        }
    }
}

/** The agent you talked with last, and a button to ask it something. */
class AskWidget : HomeWidget() {
    @Composable
    override fun Content(home: WidgetHome) {
        val c = LocalContext.current
        val a = home.agents.filter { it.last_chat != null }.maxByOrNull { it.last_chat?.updated_at ?: "" } ?: home.agents.firstOrNull()
        if (a == null) { SignedOut(); return }
        Card("genesisx://agents/${a.id}/chat") {
            Column(GlanceModifier.fillMaxSize()) {
                character(c, a.character, a.character_color)?.let { Image(ImageProvider(it), null, GlanceModifier.size(48.dp)) }
                Spacer(GlanceModifier.defaultWeight())
                Text(a.name, style = TextStyle(color = text1, fontSize = 16.sp, fontWeight = FontWeight.Medium), maxLines = 1)
                (a.last_chat?.title ?: a.description)?.let { Text(it, style = TextStyle(color = text2, fontSize = 13.sp), maxLines = 1) }
                Spacer(GlanceModifier.height(10.dp))
                Row(
                    GlanceModifier.background(text1).cornerRadius(18.dp).padding(horizontal = 14.dp, vertical = 7.dp)
                        .clickable(actionStartActivity(Widgets.open(c, "genesisx://agents/${a.id}/chat"))),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Image(ImageProvider(R.drawable.ic_message), null, GlanceModifier.size(15.dp), colorFilter = ColorFilter.tint(ColorProvider(Color(0xFF0A0A0A))))
                    Spacer(GlanceModifier.width(6.dp))
                    Text(t("android.widget.ask"), style = TextStyle(color = ColorProvider(Color(0xFF0A0A0A)), fontSize = 14.sp, fontWeight = FontWeight.Medium))
                }
            }
        }
    }
}

/** A widget an agent made, drawn as the panel draws it. */
class CustomGlanceWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Exact

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        L.init(context)
        val appWidgetId = androidx.glance.appwidget.GlanceAppWidgetManager(context).getAppWidgetId(id)
        val pick = Widgets.customFor(context, appWidgetId)
        val w = pick?.let { Widgets.custom(context, it) }
        provideContent {
            val size = LocalSize.current
            val ctx = LocalContext.current
            if (w == null) {
                Card("genesisx://widgets") {
                    Column(GlanceModifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically, horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(t(if (pick == null) "android.widget.pick" else "android.widget.gone"), style = TextStyle(color = text2, fontSize = 13.sp))
                    }
                }
                return@provideContent
            }
            val d = ctx.resources.displayMetrics.density
            val family = io.genesisx.app.core.WidgetFamily.pick(w.families, size.width.value, size.height.value)
            val bmp = WidgetCanvas(ctx, w.layout, w.data, family, d).render((size.width.value * d).toInt(), (size.height.value * d).toInt(), 24 * d)
            val link = ((w.layout as? kotlinx.serialization.json.JsonObject)?.get("link") as? kotlinx.serialization.json.JsonPrimitive)?.content
                ?.takeIf { it.startsWith("https://") || it.startsWith("http://") || it.startsWith("genesisx://") } ?: "genesisx://widgets/${w.id}"
            Image(ImageProvider(bmp), w.name, GlanceModifier.fillMaxSize().clickable(actionStartActivity(Widgets.open(ctx, link))))
        }
    }
}

class ApprovalsWidgetReceiver : GlanceAppWidgetReceiver() { override val glanceAppWidget: GlanceAppWidget = ApprovalsWidget() }
class AgentsWidgetReceiver : GlanceAppWidgetReceiver() { override val glanceAppWidget: GlanceAppWidget = AgentsWidget() }
class AskWidgetReceiver : GlanceAppWidgetReceiver() { override val glanceAppWidget: GlanceAppWidget = AskWidget() }
class CustomWidgetReceiver : GlanceAppWidgetReceiver() { override val glanceAppWidget: GlanceAppWidget = CustomGlanceWidget() }

@Suppress("unused") private val keepDpSize = DpSize.Zero
