package io.genesisx.app.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.core.content.FileProvider
import io.genesisx.app.core.FileRef
import io.genesisx.app.core.GXClient
import io.genesisx.app.core.t
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/** A base64 picture from a message or a tool result. */
fun decodeImage(b64: String): Bitmap? = runCatching {
    val bytes = Base64.decode(b64, Base64.DEFAULT)
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
}.getOrNull()

/** Downloads a chat file into the app's cache (once) and returns it. */
suspend fun cachedFile(context: Context, api: GXClient, f: FileRef): File = withContext(Dispatchers.IO) {
    val dir = File(context.cacheDir, "files/${f.id}").apply { mkdirs() }
    val out = File(dir, f.name.replace('/', '_').ifEmpty { "file" })
    if (!out.exists() || out.length() == 0L) api.download("/api/attachments/${f.id}", out)
    out
}

/** Opens a downloaded file in whatever app reads its type. */
fun Context.openFile(file: File, type: String) {
    val uri = FileProvider.getUriForFile(this, "$packageName.files", file)
    val i = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type.ifEmpty { "*/*" }).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
    try { startActivity(i) } catch (_: ActivityNotFoundException) {
        try { startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), file.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        catch (_: Exception) { toast(t("ios.chat.cannotRead")) }
    }
}
