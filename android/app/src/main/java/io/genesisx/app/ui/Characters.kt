package io.genesisx.app.ui

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.provider.Settings
import androidx.compose.animation.core.EaseInOut
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.genesisx.app.core.t
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.random.Random
import kotlinx.coroutines.delay

/** The characters agents appear as, in the server's order (ios/Shared/Characters.swift). */
object Characters {
    val all = listOf("exi", "nova", "puff", "dew", "tofu", "mochi", "boo", "bean")
    /** Each character's own colour, used until someone picks another. */
    val own = mapOf(
        "exi" to "#f5402c", "nova" to "#ffc21a", "puff" to "#afcbff", "dew" to "#16b8d8",
        "tofu" to "#f1dfc0", "mochi" to "#ff8db4", "boo" to "#9a7bff", "bean" to "#2fbf8f",
    )

    fun known(id: String?) = id?.takeIf { it in all } ?: "exi"
    fun name(id: String) = t("character.${known(id)}")

    /** Red, green and blue of `#rrggbb`, 0 to 1. */
    fun rgb(hex: String): DoubleArray? {
        if (hex.length != 7 || !hex.startsWith("#")) return null
        val v = hex.substring(1).toIntOrNull(16) ?: return null
        return doubleArrayOf(((v shr 16) and 255) / 255.0, ((v shr 8) and 255) / 255.0, (v and 255) / 255.0)
    }

    private val painted = HashMap<String, Bitmap>()

    /** The picture of a character in a colour (its own when null). */
    fun picture(context: Context, id: String?, color: String?, blink: Boolean): Bitmap? {
        val c = known(id)
        val body = color?.let(::rgb) ?: rgb(own.getValue(c))!!
        val file = if (blink) "character_${c}_blink" else "character_$c"
        val key = "$file ${body.joinToString()}"
        synchronized(painted) { painted[key]?.let { return it } }
        val res = context.resources.getIdentifier(file, "drawable", context.packageName).takeIf { it != 0 } ?: return null
        val src = BitmapFactory.decodeResource(context.resources, res, BitmapFactory.Options().apply { inScaled = false }) ?: return null
        val out = paint(src, body)
        synchronized(painted) {
            if (painted.size > 100) painted.clear()
            painted[key] = out
        }
        return out
    }

    /**
     * Colours a paint map (design/characters/render.c): channel = 1.25 * body * R + G + eyes * B,
     * on premultiplied values. Android hands out straight alpha, so it is multiplied in and out.
     */
    fun paint(map: Bitmap, body: DoubleArray): Bitmap {
        val w = map.width; val h = map.height
        val px = IntArray(w * h)
        map.getPixels(px, 0, w, 0, 0, w, h)
        val linear = body.map { if (it <= 0.04045) it / 12.92 else ((it + 0.055) / 1.055).pow(2.4) }
        // Dark eyes do not show on a dark body.
        val dark = 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2] < 0.05
        val eyes = rgb(if (dark) "#f4efe8" else "#17131a")!!
        for (i in px.indices) {
            val p = px[i]
            val a = (p ushr 24) and 255
            if (a == 0) continue
            val r = ((p shr 16) and 255) * a / 255.0
            val g = ((p shr 8) and 255) * a / 255.0
            val b = (p and 255) * a / 255.0
            val ch = IntArray(3) { k -> min(1.25 * body[k] * r + g + eyes[k] * b, a.toDouble()).roundToInt() }
            fun straight(x: Int) = min(255, (x * 255.0 / a).roundToInt())
            px[i] = (a shl 24) or (straight(ch[0]) shl 16) or (straight(ch[1]) shl 8) or straight(ch[2])
        }
        return Bitmap.createBitmap(px, w, h, Bitmap.Config.ARGB_8888)
    }
}

/** A character, in its own colour unless given another. It blinks now and then, and bobs while `working`. */
@Composable
fun CharacterView(character: String?, color: String? = null, size: Dp = 32.dp, working: Boolean = false, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    var blink by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        // Someone who turned animations off gets a still picture.
        if (Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f) return@LaunchedEffect
        while (true) {
            delay(Random.nextLong(3000, 7000))
            blink = true
            delay(160)
            blink = false
        }
    }
    val open: ImageBitmap? = remember(character, color) { Characters.picture(context, character, color, false)?.asImageBitmap() }
    val shut: ImageBitmap? = remember(character, color) { Characters.picture(context, character, color, true)?.asImageBitmap() }
    var dy = 0f
    if (working) {
        val bob by rememberInfiniteTransition(label = "bob").animateFloat(
            initialValue = 0.03f, targetValue = -0.06f,
            animationSpec = infiniteRepeatable(tween(900, easing = EaseInOut), RepeatMode.Reverse), label = "bob",
        )
        dy = bob
    }
    val img = (if (blink) shut else open) ?: open ?: return
    Image(img, contentDescription = null, modifier = modifier.size(size).offset(y = size * dy))
}
