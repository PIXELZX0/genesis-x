package io.genesisx.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.t

// The box a message is written in, on the home page and in chats: the text over a row of buttons.

/** The frame of a message being written; its edge brightens while the keyboard is in it. */
@Composable
fun MessageBox(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    var focused by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(24.dp)
    Column(
        modifier.fillMaxWidth().onFocusChanged { focused = it.hasFocus }.clip(shape).background(GX.surface).border(1.dp, if (focused) GX.text2 else GX.field, shape),
        content = content,
    )
}

/** The text of a message, growing up to six lines. The placeholder is inside it, so a screen reader reads it as the field's name. */
@Composable
fun MessageText(value: String, onChange: (String) -> Unit, placeholder: String, modifier: Modifier = Modifier) {
    BasicTextField(
        value, onChange, modifier.fillMaxWidth(), textStyle = sans(16.sp), cursorBrush = SolidColor(GX.text1), maxLines = 6,
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        decorationBox = { field ->
            Box {
                if (value.isEmpty()) Text(placeholder, style = sans(16.sp, color = GX.text3), maxLines = 1, overflow = TextOverflow.Ellipsis)
                field()
            }
        },
    )
}

/** The round light button that sends. A long press offers what `onLongClick` does, named by `longLabel`. */
@Composable
fun SendButton(enabled: Boolean, busy: Boolean = false, longLabel: String? = null, onLongClick: (() -> Unit)? = null, onClick: () -> Unit) {
    Box(
        Modifier.size(40.dp).clip(CircleShape).background(if (enabled || busy) GX.ink else GX.borderStrong)
            .combinedClickable(enabled = enabled, role = Role.Button, onLongClickLabel = longLabel, onLongClick = onLongClick, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        if (busy) CircularProgressIndicator(Modifier.size(16.dp), color = GX.onInk, strokeWidth = 2.dp)
        else Icon(Icons.Outlined.ArrowUpward, t("ios.chat.send"), tint = if (enabled) GX.onInk else GX.text2, modifier = Modifier.size(20.dp))
    }
}

/** Takes the send button's place while the agent works and nothing is written. */
@Composable
fun StopButton(busy: Boolean, onClick: () -> Unit) {
    val label = t("vm.stop")
    Box(
        Modifier.size(40.dp).clip(CircleShape).background(GX.ink).combinedClickable(enabled = !busy, role = Role.Button, onClick = onClick).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        if (busy) CircularProgressIndicator(Modifier.size(16.dp), color = GX.onInk, strokeWidth = 2.dp)
        else Box(Modifier.padding(2.dp).size(13.dp).clip(RoundedCornerShape(2.dp)).background(GX.onInk))
    }
}
