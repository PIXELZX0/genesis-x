package io.genesisx.app.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Inbox
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.L
import io.genesisx.app.core.runState
import io.genesisx.app.core.t
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

// Small building blocks shared by every screen, after web/src/components/ui.tsx and ios/App/Core/UI.swift.

fun mono(size: TextUnit, weight: FontWeight = FontWeight.Normal, color: Color = GX.text2) = TextStyle(fontFamily = GX.mono, fontSize = size, fontWeight = weight, color = color)
fun sans(size: TextUnit, weight: FontWeight = FontWeight.Normal, color: Color = GX.text1) = TextStyle(fontFamily = GX.sans, fontSize = size, fontWeight = weight, color = color)

@Composable
fun StatusDot(status: String?, size: Dp = 7.dp, color: Color = GX.status(status), label: String? = null) {
    Box(Modifier.size(size).clip(CircleShape).background(color).then(if (label != null) Modifier.semantics { contentDescription = label } else Modifier))
}

/** Where a run stands, in coloured words; the colour only repeats them. With `live`, a screen reader hears it change. */
@Composable
fun RunState(status: String, size: TextUnit = 13.sp, live: Boolean = false) {
    Text(runState(status), style = sans(size, FontWeight.Medium, GX.runState(status)), maxLines = 1,
        modifier = if (live) Modifier.semantics { liveRegion = LiveRegionMode.Polite } else Modifier)
}

/** A row that shows or hides what is under it, for hands and for screen readers. */
fun Modifier.expandable(open: Boolean, toggle: () -> Unit) = this.clickable(role = Role.Button, onClick = toggle)
    .semantics { if (open) collapse { toggle(); true } else expand { toggle(); true } }

/** "● running" in mono, as the panel's Status. */
@Composable
fun StatusLabel(status: String, label: String? = null) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        StatusDot(status)
        Text(label ?: L.tr("status", status), style = mono(12.sp))
    }
}

enum class Tone { Plain, Warn, Err, Ok, Run }

@Composable
fun Tag(text: String, tone: Tone = Tone.Plain) {
    val c = when (tone) { Tone.Plain -> GX.text2; Tone.Warn -> GX.warn; Tone.Err -> GX.err; Tone.Ok -> GX.ok; Tone.Run -> GX.run }
    Text(
        text, style = mono(11.5.sp, color = c), maxLines = 1,
        modifier = Modifier.border(1.dp, if (tone == Tone.Plain) GX.borderStrong else c.copy(alpha = 0.5f), RoundedCornerShape(4.dp)).padding(horizontal = 6.dp, vertical = 2.dp),
    )
}

@Composable
fun Avatar(name: String, size: Dp = 32.dp) {
    Box(Modifier.size(size).clip(CircleShape).background(GX.raised), contentAlignment = Alignment.Center) {
        Text(name.take(1).uppercase(), style = sans((size.value * 0.4f).sp, FontWeight.Medium))
    }
}

/** The character of an agent known by its id; its initial until the character is known. */
@Composable
fun AgentAvatar(id: String, name: String, size: Dp = 32.dp, working: Boolean = false) {
    val app = LocalApp.current
    val c = app.characters[id]
    if (c != null) CharacterView(c.id, c.color, size, working) else Avatar(name, size)
}

/** An icon in a rounded square, for list rows. */
@Composable
fun IconTile(icon: ImageVector, size: Dp = 36.dp, tint: Color = GX.text2) {
    Box(
        Modifier.size(size).clip(RoundedCornerShape(9.dp)).background(GX.surface).border(1.dp, GX.border, RoundedCornerShape(9.dp)),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, null, tint = tint, modifier = Modifier.size(size * 0.5f)) }
}

/** "ACTIVE RUNS": the mono caption above a group. */
@Composable
fun SectionLabel(text: String, modifier: Modifier = Modifier) {
    Text(text.uppercase(), style = mono(11.sp, color = GX.text3).copy(letterSpacing = 0.6.sp), modifier = modifier.semantics { heading() })
}

/** The title of a part of a screen, with what else belongs on its line. */
@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier, trailing: (@Composable () -> Unit)? = null) {
    Row(modifier.fillMaxWidth().heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, style = sans(17.sp, FontWeight.SemiBold), modifier = Modifier.weight(1f).semantics { heading() })
        trailing?.invoke()
    }
}

@Composable
fun EmptyState(title: String, message: String? = null, icon: ImageVector = Icons.Outlined.Inbox, action: (@Composable () -> Unit)? = null) {
    Column(Modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(icon, null, tint = GX.text3, modifier = Modifier.size(24.dp))
        Text(title, style = sans(15.sp, FontWeight.Medium), textAlign = TextAlign.Center)
        if (message != null) Text(message, style = sans(13.5.sp, color = GX.text2), textAlign = TextAlign.Center, modifier = Modifier.widthIn(max = 420.dp))
        action?.invoke()
    }
}

@Composable
fun ErrorText(message: String, modifier: Modifier = Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.Top) {
        Icon(Icons.Outlined.ErrorOutline, null, tint = GX.err, modifier = Modifier.size(14.dp).padding(top = 2.dp))
        Text(message, style = sans(13.sp, color = GX.err))
    }
}

/** A label and a value on one line, as in detail panels. */
@Composable
fun KeyValueRow(key: String, value: String, mono: Boolean = true) {
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(key, style = sans(14.sp, color = GX.text2))
        Spacer(Modifier.weight(1f).widthIn(min = 8.dp))
        Text(value, style = if (mono) mono(13.sp, color = GX.text1) else sans(14.sp), maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.End)
    }
}

@Composable
fun Card(modifier: Modifier = Modifier, padding: Dp = 14.dp, onClick: (() -> Unit)? = null, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Column(
        modifier.fillMaxWidth().clip(shape).background(GX.surface).border(1.dp, GX.border, shape)
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier).padding(padding),
        content = content,
    )
}

/** Rows in one card, split by hairlines. */
@Composable
fun Group(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Column(modifier.fillMaxWidth().clip(shape).background(GX.surface).border(1.dp, GX.border, shape), content = content)
}

@Composable
fun Hairline(start: Dp = 0.dp) = HorizontalDivider(Modifier.padding(start = start), thickness = 1.dp, color = GX.border)

/** A tappable row in a [Group]. */
@Composable
fun ListRow(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable RowScope.() -> Unit)? = null,
    titleColor: Color = GX.text1,
    onClick: (() -> Unit)? = null,
) {
    Row(
        modifier.fillMaxWidth().then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier).heightIn(min = 52.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        leading?.invoke()
        Column(Modifier.weight(1f)) {
            Text(title, style = sans(15.sp, color = titleColor), maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (subtitle != null) Text(subtitle, style = sans(13.sp, color = GX.text2), maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        trailing?.invoke(this)
    }
}

@Composable
fun PrimaryButton(text: String, modifier: Modifier = Modifier, enabled: Boolean = true, busy: Boolean = false, icon: ImageVector? = null, onClick: () -> Unit) {
    Button(
        onClick, modifier.heightIn(min = 48.dp), enabled = enabled && !busy, shape = CircleShape,
        colors = ButtonDefaults.buttonColors(containerColor = GX.ink, contentColor = GX.onInk, disabledContainerColor = GX.borderStrong, disabledContentColor = GX.text2),
        contentPadding = PaddingValues(horizontal = 16.dp),
    ) {
        if (busy) CircularProgressIndicator(Modifier.size(16.dp), color = GX.onInk, strokeWidth = 2.dp)
        else {
            if (icon != null) { Icon(icon, null, Modifier.size(18.dp)); Spacer(Modifier.width(8.dp)) }
            Text(text, style = sans(15.sp, FontWeight.Medium, GX.onInk))
        }
    }
}

@Composable
fun SecondaryButton(text: String, modifier: Modifier = Modifier, enabled: Boolean = true, busy: Boolean = false, icon: ImageVector? = null, color: Color = GX.text1, onClick: () -> Unit) {
    OutlinedButton(
        onClick, modifier.heightIn(min = 48.dp), enabled = enabled && !busy, shape = CircleShape,
        border = BorderStroke(1.dp, GX.field), colors = ButtonDefaults.outlinedButtonColors(containerColor = Color.Transparent, contentColor = color),
        contentPadding = PaddingValues(horizontal = 16.dp),
    ) {
        if (busy) CircularProgressIndicator(Modifier.size(16.dp), color = color, strokeWidth = 2.dp)
        else {
            if (icon != null) { Icon(icon, null, Modifier.size(18.dp)); Spacer(Modifier.width(8.dp)) }
            Text(text, style = sans(15.sp, FontWeight.Medium, color))
        }
    }
}

@Composable
fun SmallButton(text: String, modifier: Modifier = Modifier, enabled: Boolean = true, color: Color = GX.text1, onClick: () -> Unit) {
    TextButton(onClick, modifier.heightIn(min = 40.dp).border(1.dp, GX.field, CircleShape), enabled = enabled, shape = CircleShape,
        contentPadding = PaddingValues(horizontal = 10.dp)) {
        Text(text, style = sans(13.sp, FontWeight.Medium, color))
    }
}

/** A labelled text field, as the panel's Field. */
@Composable
fun Field(
    label: String?,
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    password: Boolean = false,
    keyboard: KeyboardType = KeyboardType.Text,
    singleLine: Boolean = true,
    monoText: Boolean = false,
    hint: String? = null,
    icon: ImageVector? = null,
    enabled: Boolean = true,
    onDone: (() -> Unit)? = null,
) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        OutlinedTextField(
            value, onChange, Modifier.fillMaxWidth(), singleLine = singleLine, enabled = enabled,
            textStyle = if (monoText) mono(15.sp, color = GX.text1) else sans(16.sp),
            label = label?.let { { Text(it, style = sans(13.sp, color = GX.text2)) } },
            leadingIcon = icon?.let { { Icon(it, null, tint = GX.text2, modifier = Modifier.size(20.dp)) } },
            keyboardActions = androidx.compose.foundation.text.KeyboardActions(onDone = { onDone?.invoke() }, onGo = { onDone?.invoke() }),
            placeholder = placeholder?.let { { Text(it, style = sans(15.sp, color = GX.text3)) } },
            visualTransformation = if (password) PasswordVisualTransformation() else VisualTransformation.None,
            keyboardOptions = KeyboardOptions(
                keyboardType = if (password) KeyboardType.Password else keyboard, autoCorrectEnabled = !password && keyboard == KeyboardType.Text,
                imeAction = if (onDone != null) androidx.compose.ui.text.input.ImeAction.Go else androidx.compose.ui.text.input.ImeAction.Default,
            ),
            shape = RoundedCornerShape(10.dp),
            colors = OutlinedTextFieldDefaults.colors(
                focusedBorderColor = GX.ink, unfocusedBorderColor = GX.field, focusedContainerColor = GX.bg, unfocusedContainerColor = GX.bg,
                focusedLabelColor = GX.text2, cursorColor = GX.ink,
            ),
        )
        if (hint != null) Text(hint, style = sans(12.sp, color = GX.text3))
    }
}

@Composable
fun SearchField(value: String, onChange: (String) -> Unit, placeholder: String = t("common.search"), modifier: Modifier = Modifier) {
    OutlinedTextField(
        value, onChange, modifier.fillMaxWidth().heightIn(min = 44.dp), singleLine = true, textStyle = sans(15.sp),
        leadingIcon = { Icon(Icons.Outlined.Search, null, tint = GX.text2) },
        placeholder = { Text(placeholder, style = sans(15.sp, color = GX.text3)) },
        shape = RoundedCornerShape(10.dp),
        colors = OutlinedTextFieldDefaults.colors(focusedBorderColor = GX.ink, unfocusedBorderColor = GX.field, focusedContainerColor = GX.surface, unfocusedContainerColor = GX.surface, cursorColor = GX.ink),
    )
}

/** What a screen loads: a spinner first, the error with a retry, or the content (kept while it loads again). */
class Remote<T>(private val load: suspend () -> T) {
    var value by mutableStateOf<T?>(null)
    var error by mutableStateOf<String?>(null)
    var loading by mutableStateOf(false)
    var version by mutableIntStateOf(0)
        private set

    fun reload() { version++ }

    suspend fun fetch(onError: (Throwable) -> Unit = {}) {
        loading = true
        try {
            value = load()
            error = null
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            onError(e)
            error = e.message ?: e.toString()
        } finally {
            loading = false
        }
    }
}

@Composable
fun <T> rememberRemote(vararg keys: Any?, load: suspend () -> T): Remote<T> {
    val app = LocalApp.current
    val r = remember(*keys) { Remote(load) }
    LaunchedEffect(r, r.version) { r.fetch(app::check) }
    return r
}

/** Shows a [Remote]: pull to refresh, a spinner, its error, or its content. */
@Composable
fun <T> RemoteView(r: Remote<T>, modifier: Modifier = Modifier, content: @Composable (T) -> Unit) {
    val scope = rememberCoroutineScope()
    val app = LocalApp.current
    PullToRefreshBox(r.loading && r.value != null, { scope.launch { r.fetch(app::check) } }, modifier.fillMaxSize()) {
        val v = r.value
        when {
            v != null -> content(v)
            r.error != null -> Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
                ErrorText(r.error!!, Modifier.padding(24.dp))
                SmallButton(t("ios.retry")) { r.reload() }
            }
            else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = GX.text3, strokeWidth = 2.dp, modifier = Modifier.size(22.dp)) }
        }
    }
}

/** Runs an action with a spinner and shows what went wrong. */
class Action {
    var busy by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)
}

@Composable
fun rememberAction() = remember { Action() }

@Composable
fun Action.runner(onError: (Throwable) -> Unit = LocalApp.current::check): (suspend () -> Unit) -> Unit {
    val scope = rememberCoroutineScope()
    return { block ->
        if (!busy) scope.launch {
            busy = true; error = null
            try { block() } catch (e: CancellationException) { throw e } catch (e: Throwable) { onError(e); error = e.message ?: e.toString() } finally { busy = false }
        }
    }
}

/** A pill that counts, for tabs and rows. */
@Composable
fun CountBadge(n: Int, color: Color = GX.brand) {
    if (n <= 0) return
    Box(Modifier.clip(CircleShape).background(color).padding(horizontal = 6.dp, vertical = 1.dp), contentAlignment = Alignment.Center) {
        Text(if (n > 99) "99+" else "$n", style = mono(11.sp, FontWeight.Medium, Color.White))
    }
}

/** A segmented choice, as the panel's tabs within a card. */
@Composable
fun <T> Segmented(options: List<Pair<T, String>>, selected: T, onSelect: (T) -> Unit, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(9.dp)
    Row(modifier.clip(shape).background(GX.surface).border(1.dp, GX.border, shape).padding(3.dp).selectableGroup(), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        options.forEach { (v, label) ->
            val on = v == selected
            Box(
                Modifier.weight(1f).clip(RoundedCornerShape(7.dp)).background(if (on) GX.raised else Color.Transparent).selectable(on, role = Role.RadioButton) { onSelect(v) }.heightIn(min = 40.dp).padding(vertical = 7.dp),
                contentAlignment = Alignment.Center,
            ) { Text(label, style = sans(13.sp, FontWeight.Medium, if (on) GX.text1 else GX.text2), maxLines = 1) }
        }
    }
}
