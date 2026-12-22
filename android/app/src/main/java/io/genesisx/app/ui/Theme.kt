package io.genesisx.app.ui

import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import io.genesisx.app.R

/** The design tokens the panel and the iOS app use (web/src/index.css, ios/App/Core/Theme.swift). */
object GX {
    val bg = Color(0xFF0A0A0A)
    val surface = Color(0xFF161616)
    val raised = Color(0xFF1F1F1F)
    val border = Color(0xFF262626)
    val borderStrong = Color(0xFF404040)
    /** Around what can be typed in or pressed: 3:1 against the background, so its edge can be seen. */
    val field = Color(0xFF6E6E6E)
    val ink = Color(0xFFFAFAFA)
    val onInk = Color(0xFF0A0A0A)
    val text1 = Color(0xFFFAFAFA)
    val text2 = Color(0xFFB4B4B4)
    val text3 = Color(0xFF8F8F8F)
    val ok = Color(0xFF22C55E)
    val run = Color(0xFF60A5FA)
    val warn = Color(0xFFF59E0B)
    val err = Color(0xFFF87171)
    val idle = Color(0xFF8F8F8F)
    val brand = Color(0xFFF5402C)
    val terminal = Color(0xFF050505)

    /** The colour of a status dot. */
    fun status(s: String?): Color = when (s) {
        "running", "online", "done", "completed", "approved", "ok" -> ok
        "active", "queued", "working" -> run
        "creating", "pending", "waiting", "starting", "provisioning" -> warn
        "error", "failed", "denied", "expired", "offline" -> err
        else -> idle
    }

    /** The words of a run's state ([RunState]). */
    fun runState(s: String): Color = when (s) {
        "running", "queued" -> run
        "waiting" -> warn
        "error", "failed" -> err
        "idle", "done", "completed" -> ok
        else -> text2
    }

    /** A session's status: running or queued shows as working. */
    fun session(s: String?): Color = if (s == "running" || s == "queued") run else status(s)

    val sans = FontFamily(
        Font(R.font.geist_regular, FontWeight.Normal),
        Font(R.font.geist_medium, FontWeight.Medium),
        Font(R.font.geist_semibold, FontWeight.SemiBold),
        Font(R.font.geist_semibold, FontWeight.Bold),
    )
    val mono = FontFamily(
        Font(R.font.geist_mono_regular, FontWeight.Normal),
        Font(R.font.geist_mono_medium, FontWeight.Medium),
        Font(R.font.geist_mono_semibold, FontWeight.SemiBold),
    )
}

private val scheme: ColorScheme = darkColorScheme(
    primary = GX.ink,
    onPrimary = GX.onInk,
    secondary = GX.text2,
    onSecondary = GX.onInk,
    background = GX.bg,
    onBackground = GX.text1,
    surface = GX.bg,
    onSurface = GX.text1,
    surfaceVariant = GX.surface,
    onSurfaceVariant = GX.text2,
    surfaceContainerLowest = GX.bg,
    surfaceContainerLow = GX.surface,
    surfaceContainer = GX.surface,
    surfaceContainerHigh = GX.raised,
    surfaceContainerHighest = GX.raised,
    secondaryContainer = GX.border,
    onSecondaryContainer = GX.text1,
    outline = GX.borderStrong,
    outlineVariant = GX.border,
    error = GX.err,
    onError = GX.ink,
    scrim = Color(0xB8000000),
)

private fun type(): Typography {
    val base = TextStyle(fontFamily = GX.sans, color = GX.text1)
    return Typography(
        displayLarge = base.copy(fontSize = 34.sp, fontWeight = FontWeight.SemiBold),
        headlineLarge = base.copy(fontSize = 28.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.3).sp),
        headlineMedium = base.copy(fontSize = 24.sp, fontWeight = FontWeight.SemiBold),
        headlineSmall = base.copy(fontSize = 22.sp, fontWeight = FontWeight.SemiBold),
        titleLarge = base.copy(fontSize = 20.sp, fontWeight = FontWeight.SemiBold),
        titleMedium = base.copy(fontSize = 16.sp, fontWeight = FontWeight.Medium),
        titleSmall = base.copy(fontSize = 14.sp, fontWeight = FontWeight.Medium),
        bodyLarge = base.copy(fontSize = 16.sp, lineHeight = 23.sp),
        bodyMedium = base.copy(fontSize = 14.sp, lineHeight = 20.sp),
        bodySmall = base.copy(fontSize = 12.sp, lineHeight = 16.sp, color = GX.text2),
        labelLarge = base.copy(fontSize = 14.sp, fontWeight = FontWeight.Medium),
        labelMedium = base.copy(fontSize = 12.sp, fontWeight = FontWeight.Medium),
        labelSmall = base.copy(fontSize = 11.sp, fontWeight = FontWeight.Medium),
    )
}

@Composable
fun GXTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = scheme, typography = type()) {
        CompositionLocalProvider(
            androidx.compose.foundation.text.selection.LocalTextSelectionColors provides TextSelectionColors(GX.ink, GX.ink.copy(alpha = 0.3f)),
            content = content,
        )
    }
}
