package io.genesisx.app.screens

import android.content.Context
import android.media.AudioAttributes
import android.media.MediaPlayer
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material.icons.outlined.Pause
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.FileRef
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.t
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.cachedFile
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.sans
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import java.io.File

/** Whether the organization has a voice, so replies can be read aloud. */
val LocalVoice = compositionLocalOf { false }

/** Servers before 1.2.0 have no text to speech. */
suspend fun hasVoice(app: AppModel): Boolean = try {
    val org = app.org?.id
    val cfg = org?.let { app.api.get<JsonObject>("/api/orgs/$it/speech") }
    ((cfg?.get("voice") as? JsonObject)?.get("enabled") as? JsonPrimitive)?.booleanOrNull == true
} catch (e: CancellationException) { throw e } catch (_: Exception) { false }

/** Plays speech, one thing at a time: replies read aloud and voice messages. */
object Speaker {
    var key by mutableStateOf<String?>(null); private set
    var loading by mutableStateOf(false); private set
    var playing by mutableStateOf(false); private set
    var position by mutableStateOf(0); private set
    var duration by mutableStateOf(0); private set
    var failed by mutableStateOf<Pair<String, String>?>(null); private set
    private var player: MediaPlayer? = null

    fun stop() {
        player?.release()
        player = null
        key = null
        loading = false
        playing = false
        position = 0
        duration = 0
    }

    /** Plays what `load` gets, or pauses and resumes it when it is already on. */
    suspend fun toggle(what: String, load: suspend () -> File) {
        if (key == what) {
            val p = player ?: return stop()
            if (p.isPlaying) p.pause() else p.start()
            playing = p.isPlaying
            return
        }
        stop()
        failed = null
        key = what
        loading = true
        try {
            val file = load()
            val p = withContext(Dispatchers.IO) {
                MediaPlayer().apply {
                    setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
                    setDataSource(file.path)
                    prepare()
                }
            }
            // Something else was started, or this was stopped, while it loaded.
            if (key != what || player != null) return p.release()
            p.setOnCompletionListener { stop() }
            p.start()
            player = p
            loading = false
            playing = true
            duration = p.duration
        } catch (e: CancellationException) {
            if (key == what) stop()
            throw e
        } catch (e: Exception) {
            if (key == what) {
                stop()
                failed = what to (e.message ?: e.toString())
            }
        }
    }

    fun tick() {
        player?.let { position = it.currentPosition }
    }
}

/** A reply in the organization's voice. */
private suspend fun readAloud(ctx: Context, app: AppModel, name: String, text: String): File {
    val (bytes, resp) = app.api.send("POST", "/api/orgs/${app.org?.id}/speech/synthesize",
        json = GXJson.encodeToString(JsonObject.serializer(), JsonObject(mapOf("text" to JsonPrimitive(text)))), timeoutSecs = 600)
    val ext = when (resp.header("content-type")) { "audio/mpeg" -> "mp3"; "audio/ogg" -> "ogg"; else -> "wav" }
    return withContext(Dispatchers.IO) { File(ctx.cacheDir, "speech-$name.$ext").apply { writeBytes(bytes) } }
}

/** The read-aloud button under a reply. */
@Composable
fun ListenButton(id: String, text: String) {
    val app = LocalApp.current
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    if (!LocalVoice.current || text.isBlank()) return
    val key = "reply/$id"
    val mine = Speaker.key == key
    IconButton({ scope.launch { if (mine) Speaker.stop() else Speaker.toggle(key) { readAloud(ctx, app, id.replace('/', '-'), text) } } }, Modifier.size(44.dp)) {
        when {
            mine && Speaker.loading -> CircularProgressIndicator(Modifier.size(16.dp), color = GX.text2, strokeWidth = 2.dp)
            mine -> Icon(Icons.Outlined.Stop, t("chat.stopListening"), tint = GX.text1, modifier = Modifier.size(18.dp))
            else -> Icon(Icons.AutoMirrored.Outlined.VolumeUp, t("chat.listen"), tint = GX.text2, modifier = Modifier.size(18.dp))
        }
    }
    Speaker.failed?.takeIf { it.first == key }?.let { Text(t("chat.listenFailed", "error" to it.second), style = sans(12.sp, color = GX.err)) }
}

/** The play button, name and progress of an audio file, inside its card. */
@Composable
fun AudioRow(f: FileRef) {
    val app = LocalApp.current
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val key = "file/${f.id}"
    val mine = Speaker.key == key
    val on = mine && Speaker.playing
    if (on) LaunchedEffect(key) { while (true) { Speaker.tick(); delay(200) } }
    val clock = { ms: Int -> "%d:%02d".format(ms / 60000, ms / 1000 % 60) }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        IconButton({ scope.launch { Speaker.toggle(key) { cachedFile(ctx, app.api, f) } } }, Modifier.size(40.dp)) {
            if (mine && Speaker.loading) CircularProgressIndicator(Modifier.size(16.dp), color = GX.text2, strokeWidth = 2.dp)
            else Icon(if (on) Icons.Outlined.Pause else Icons.Outlined.PlayArrow, t(if (on) "chat.pause" else "chat.play"), tint = GX.text1)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(f.name, style = sans(14.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            val time = if (mine && Speaker.duration > 0) "${clock(Speaker.position)} / ${clock(Speaker.duration)}" else t("chat.voiceMessage")
            Text(Speaker.failed?.takeIf { it.first == key }?.second ?: time, style = mono(11.sp, color = GX.text3))
            LinearProgressIndicator(
                progress = { if (mine && Speaker.duration > 0) Speaker.position.toFloat() / Speaker.duration else 0f },
                modifier = Modifier.fillMaxWidth(), color = GX.text1, trackColor = GX.borderStrong,
                gapSize = 0.dp, drawStopIndicator = {},
            )
        }
    }
}
