package io.genesisx.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.t

/** A tab's big title, with its subtitle and actions (design 03-overview). */
@Composable
fun LargeHeader(title: String, subtitle: String? = null, actions: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.fillMaxWidth().statusBarsPadding().padding(start = 20.dp, end = 8.dp, top = 28.dp, bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(title, style = sans(30.sp, FontWeight.SemiBold).copy(letterSpacing = (-0.5).sp, lineHeight = 36.sp), modifier = Modifier.semantics { heading() })
            subtitle?.let { Text(it, style = sans(14.sp, color = GX.text2)) }
        }
        actions()
    }
}

/** A pushed screen's bar: back, a title, where its run stands in words with a subtitle, and actions (design 10-conversation). */
@Composable
fun TopBar(title: String, subtitle: String? = null, status: String? = null, leading: (@Composable () -> Unit)? = null, actions: @Composable RowScope.() -> Unit = {}) {
    val nav = LocalNav.current
    Column(Modifier.statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.pop() }) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, t("android.back"), tint = GX.text1) }
            leading?.let { it(); androidx.compose.foundation.layout.Spacer(Modifier.padding(start = 8.dp)) }
            Column(Modifier.weight(1f).padding(start = 4.dp)) {
                Text(title, style = sans(18.sp, FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.semantics { heading() })
                if (status != null || !subtitle.isNullOrEmpty()) Row(verticalAlignment = Alignment.CenterVertically) {
                    status?.let { RunState(it, live = true) }
                    if (!subtitle.isNullOrEmpty()) Text((if (status != null) " · " else "") + subtitle, style = sans(13.sp, color = GX.text2), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            actions()
        }
        HorizontalDivider(color = GX.border)
    }
}
