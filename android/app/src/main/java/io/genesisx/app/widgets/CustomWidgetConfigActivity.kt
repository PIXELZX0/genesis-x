package io.genesisx.app.widgets

import android.appwidget.AppWidgetManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.appwidget.GlanceAppWidgetManager
import io.genesisx.app.core.CustomWidget
import io.genesisx.app.core.L
import io.genesisx.app.core.Servers
import io.genesisx.app.core.WidgetFamily
import io.genesisx.app.core.t
import io.genesisx.app.core.widgets
import io.genesisx.app.ui.Card
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.GXTheme
import io.genesisx.app.ui.sans
import kotlinx.coroutines.launch

/** Picks which of the person's custom widgets a newly placed home-screen widget shows. */
class CustomWidgetConfigActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        L.init(this)
        val appWidgetId = intent?.extras?.getInt(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID) ?: AppWidgetManager.INVALID_APPWIDGET_ID
        setResult(RESULT_CANCELED, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, appWidgetId))
        if (appWidgetId == AppWidgetManager.INVALID_APPWIDGET_ID) { finish(); return }
        setContent {
            GXTheme {
                val scope = rememberCoroutineScope()
                Picker { w ->
                    Widgets.setCustomFor(this, appWidgetId, w.id)
                    scope.launch {
                        val glanceId = GlanceAppWidgetManager(this@CustomWidgetConfigActivity).getGlanceIdBy(appWidgetId)
                        CustomGlanceWidget().update(this@CustomWidgetConfigActivity, glanceId)
                        setResult(RESULT_OK, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, appWidgetId))
                        finish()
                    }
                }
            }
        }
    }
}

@Composable
private fun Picker(pick: (CustomWidget) -> Unit) {
    var list by remember { mutableStateOf<List<CustomWidget>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        val shared = Servers.sharedClient()
        if (shared == null) { error = t("android.widget.signIn"); return@LaunchedEffect }
        runCatching { shared.first.widgets(shared.second) }.onSuccess { list = it }.onFailure { error = it.message }
    }
    Column(Modifier.fillMaxSize().safeDrawingPadding().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(t("android.widget.pickTitle"), style = sans(24.sp, androidx.compose.ui.text.font.FontWeight.SemiBold))
        Text(t("android.widget.pickSub"), style = sans(14.sp, color = GX.text2))
        when {
            error != null -> ErrorText(error!!)
            list == null -> Box(Modifier.fillMaxWidth().padding(40.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = GX.text3) }
            list!!.isEmpty() -> EmptyState(t("widgets.empty"), t("android.widget.askAgent"))
            else -> LazyColumn(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                items(list!!, key = { it.id }) { w -> Preview(w) { pick(w) } }
            }
        }
    }
}

/** A widget drawn at its medium (or first) size, with its name. */
@Composable
fun Preview(w: CustomWidget, onClick: (() -> Unit)? = null) {
    val ctx = LocalContext.current
    val d = LocalDensity.current.density
    val family = w.families.firstOrNull { it == WidgetFamily.Medium } ?: w.families.firstOrNull { !it.isAccessory } ?: WidgetFamily.Small
    val img = remember(w.id, w.data_updated_at, family) {
        WidgetCanvas(ctx, w.layout, w.data, family, d).render((family.width * d).toInt(), (family.height * d).toInt(), 22 * d).asImageBitmap()
    }
    Card(onClick = onClick) {
        Image(img, w.name, Modifier.fillMaxWidth().aspectRatio(family.width / family.height).clip(RoundedCornerShape(16.dp)))
        Text(w.name, style = sans(15.sp, androidx.compose.ui.text.font.FontWeight.Medium), modifier = Modifier.padding(top = 10.dp))
        w.agent?.name?.let { Text(it, style = sans(13.sp, color = GX.text2)) }
    }
}
