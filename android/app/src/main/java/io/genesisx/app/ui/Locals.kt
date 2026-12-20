package io.genesisx.app.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.size
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.t
import kotlinx.coroutines.delay

val LocalApp = staticCompositionLocalOf<AppModel> { error("no app") }

fun Context.copy(text: String, sensitive: Boolean = false) {
    val cm = getSystemService(ClipboardManager::class.java)
    val clip = ClipData.newPlainText("Genesis X", text)
    if (sensitive) clip.description.extras = android.os.PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
    cm.setPrimaryClip(clip)
    // Android 13+ shows its own confirmation.
    if (android.os.Build.VERSION.SDK_INT < 33) Toast.makeText(this, t("common.copied"), Toast.LENGTH_SHORT).show()
}

fun Context.toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

@Composable
fun CopyButton(text: String, modifier: Modifier = Modifier) {
    val ctx = LocalContext.current
    var done by remember { mutableStateOf(false) }
    LaunchedEffect(done) { if (done) { delay(1500); done = false } }
    IconButton({ ctx.copy(text); done = true }, modifier.size(32.dp)) {
        Icon(if (done) Icons.Outlined.Check else Icons.Outlined.ContentCopy, t("common.copy"), tint = GX.text3, modifier = Modifier.size(15.dp))
    }
}

/** For screens outside the main activity (autofill, passkeys): a toast without a composable in reach. */
var toastContext: Context? = null

fun toastLater(text: String) {
    val c = toastContext ?: return
    android.os.Handler(android.os.Looper.getMainLooper()).post { Toast.makeText(c, text, Toast.LENGTH_LONG).show() }
}
