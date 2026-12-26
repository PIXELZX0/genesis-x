package io.genesisx.app.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import io.genesisx.app.core.t
import kotlinx.coroutines.launch

/** The button back to the end of a chat, shown while the reader is further up. */
@Composable
fun BoxScope.JumpToBottom(list: LazyListState) {
    val scope = rememberCoroutineScope()
    val slack = with(LocalDensity.current) { 80.dp.roundToPx() }
    val away by remember(list) {
        derivedStateOf {
            val info = list.layoutInfo
            val last = info.visibleItemsInfo.lastOrNull()
            last != null && (last.index < info.totalItemsCount - 1 || last.offset + last.size - info.viewportEndOffset > slack)
        }
    }
    if (!away) return
    Surface(
        onClick = {
            scope.launch {
                list.scrollToItem((list.layoutInfo.totalItemsCount - 1).coerceAtLeast(0))
                // The last item may be taller than the screen: on to its end.
                list.scrollBy(1_000_000f)
            }
        },
        modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 10.dp).size(44.dp),
        shape = CircleShape, color = GX.raised, contentColor = GX.text1, border = BorderStroke(1.dp, GX.borderStrong), shadowElevation = 6.dp,
    ) {
        Box(contentAlignment = Alignment.Center) { Icon(Icons.Outlined.ArrowDownward, t("chat.toBottom"), Modifier.size(20.dp)) }
    }
}
