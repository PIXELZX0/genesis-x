package io.genesisx.app.screens

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.RoomDetail
import io.genesisx.app.core.RoomMessage
import io.genesisx.app.core.t
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.Avatar
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.MarkdownText
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.copy
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.sans
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

/** A team's chat, a group chat or a direct chat (design 07-room). */
@Composable
fun RoomScreen(id: String) {
    val app = LocalApp.current
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    var room by remember { mutableStateOf<RoomDetail?>(null) }
    var messages by remember { mutableStateOf<List<RoomMessage>>(emptyList()) }
    var hasMore by remember { mutableStateOf(false) }
    var loadingOlder by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var reply by remember { mutableStateOf<RoomMessage?>(null) }
    var info by remember { mutableStateOf(false) }
    val list = rememberLazyListState()

    suspend fun markRead() {
        val last = messages.lastOrNull()?.id ?: return
        runCatching { app.api.post<JsonElement>("/api/rooms/$id/read", mapOf("upto" to last)) }
    }

    suspend fun refresh() {
        try {
            val d: RoomDetail = app.api.get("/api/rooms/$id")
            val known = messages.associateBy { it.id }
            // Keep older pages already loaded; the latest page replaces its own range.
            val first = d.messages.firstOrNull()?.id
            messages = (if (first == null) messages else messages.filter { it.id < first }) + d.messages
            if (room == null) hasMore = d.has_more
            room = d
            error = null
            if (d.messages.any { it.id !in known }) list.animateScrollToItem((messages.size).coerceAtLeast(0))
            markRead()
        } catch (e: CancellationException) { throw e } catch (e: Exception) { app.check(e); if (room == null) error = e.message }
    }

    LaunchedEffect(id, app.roomVersions[id]) { refresh() }

    val r = room
    Column(Modifier.fillMaxSize().background(GX.bg).imePadding()) {
        TopBar(r?.title ?: "", r?.let {
            when (it.kind) {
                "team" -> t("rooms.kindTeam", "n" to it.members.size)
                "group" -> t("rooms.kindGroup", "n" to it.members.size)
                else -> t("rooms.kindDirect")
            }
        }, leading = r?.let { { RoomAvatar(it.kind, it.title, 30.dp) } }) {
            if (r != null) IconButton({ info = true }) { Icon(Icons.Outlined.Info, t("rooms.members"), tint = GX.text1) }
        }
        when {
            r != null -> {
                LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = list, contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (hasMore) item("older") {
                        Box(Modifier.fillMaxWidth().clickable {
                            val first = messages.firstOrNull() ?: return@clickable
                            scope.launch {
                                loadingOlder = true
                                runCatching { app.api.get<RoomDetail>("/api/rooms/$id", mapOf("before" to first.id.toString())) }
                                    .onSuccess { d -> messages = d.messages + messages; hasMore = d.has_more }
                                loadingOlder = false
                            }
                        }.padding(8.dp), contentAlignment = Alignment.Center) {
                            if (loadingOlder) CircularProgressIndicator(Modifier.size(16.dp), color = GX.text3, strokeWidth = 2.dp)
                            else Text(t("rooms.older"), style = sans(13.sp, color = GX.text2))
                        }
                    }
                    if (messages.isEmpty()) item("empty") {
                        Text(if (r.kind == "team") t("rooms.teamEmptyBody", "team" to r.title) else t("rooms.emptyBody"),
                            style = sans(14.sp, color = GX.text3), modifier = Modifier.fillMaxWidth().padding(vertical = 40.dp))
                    }
                    messages.forEachIndexed { i, m ->
                        val prev = messages.getOrNull(i - 1)
                        val day = dayOf(m.created_at)
                        if (prev == null || dayOf(prev.created_at) != day) item("d$day") { DayDivider(m.created_at) }
                        val header = prev == null || prev.user_id != m.user_id || prev.agent_id != m.agent_id || dayOf(prev.created_at) != day
                        item(m.id) {
                            Box(Modifier.padding(top = if (header) 10.dp else 0.dp)) {
                                RoomMessageRow(m, m.user_id != null && m.user_id == app.me?.id && m.agent_id == null, header) { reply = m }
                            }
                        }
                    }
                }
                RoomComposer(r, reply, { reply = null }) { m -> messages = messages + m; scope.launch { list.animateScrollToItem(messages.size) } }
            }
            error != null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { ErrorText(error!!, Modifier.padding(24.dp)) }
            else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = GX.text3, strokeWidth = 2.dp, modifier = Modifier.size(22.dp)) }
        }
    }
    if (info && r != null) RoomInfo(r, { info = false }, { scope.launch { refresh() } }) { nav.pop() }
}

private fun dayOf(iso: String): LocalDate? = Fmt.date(iso)?.atZone(ZoneId.systemDefault())?.toLocalDate()

@Composable
private fun DayDivider(iso: String) {
    val d = dayOf(iso) ?: return
    val label = if (d == LocalDate.now()) t("rooms.today") else d.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(io.genesisx.app.core.L.locale))
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        HorizontalDivider(Modifier.weight(1f), color = GX.border)
        Text(label, style = mono(11.sp, color = GX.text3))
        HorizontalDivider(Modifier.weight(1f), color = GX.border)
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun RoomMessageRow(m: RoomMessage, mine: Boolean, header: Boolean, onReply: () -> Unit) {
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(16.dp)
    Box(Modifier.fillMaxWidth().combinedClickable(onClick = {}, onLongClick = { menu = true })) {
        if (mine) Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Column(Modifier.widthIn(max = 300.dp).clip(shape).background(GX.ink).padding(horizontal = 13.dp, vertical = 9.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Extras(m, onInk = true)
                if (m.body.isNotEmpty()) Text(m.body, style = sans(15.sp, color = GX.onInk))
            }
            if (header) Text(Fmt.clock(m.created_at), style = mono(11.sp, color = GX.text3))
        } else {
            val who = m.agent ?: m.user ?: t("rooms.formerMember")
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                if (header) { if (m.agent_id != null) AgentAvatar(m.agent_id, who, 30.dp) else Avatar(who, 30.dp) } else Spacer(Modifier.width(30.dp))
                Column(verticalArrangement = Arrangement.spacedBy(4.dp), modifier = Modifier.weight(1f, false).padding(end = 40.dp)) {
                    if (header) Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(who, style = sans(13.5.sp, FontWeight.Medium, if (m.user == null && m.agent == null) GX.text3 else GX.text1))
                        Text(Fmt.clock(m.created_at), style = mono(11.sp, color = GX.text3))
                    }
                    Column(Modifier.clip(shape).background(GX.surface).border(1.dp, GX.border, shape).padding(horizontal = 13.dp, vertical = 9.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Extras(m, onInk = false)
                        // Agents reply in Markdown; people's messages show as written.
                        if (m.body.isNotEmpty()) { if (m.agent_id != null) MarkdownText(m.body) else Text(m.body, style = sans(15.sp)) }
                    }
                }
            }
        }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem({ Text(t("chat.reply")) }, { menu = false; onReply() })
            if (m.body.isNotEmpty()) DropdownMenuItem({ Text(t("common.copy")) }, { menu = false; ctx.copy(m.body) })
        }
    }
}

@Composable
private fun Extras(m: RoomMessage, onInk: Boolean) {
    val c = if (onInk) GX.onInk else GX.text1
    m.reply_to?.let { r -> Quote(r.who ?: t("rooms.formerMember"), r.body ?: t("chat.replyGone"), c) }
    m.forwarded?.let { f -> Quote(t("chat.forwardedFrom", "name" to f.from), f.text, c) }
}

@Composable
private fun Quote(who: String, text: String, color: androidx.compose.ui.graphics.Color) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(Modifier.width(2.dp).size(2.dp, 34.dp).background(color.copy(alpha = 0.4f)))
        Column {
            Text(who, style = sans(12.sp, FontWeight.Medium, color.copy(alpha = 0.8f)), maxLines = 1)
            Text(text, style = sans(13.sp, color = color.copy(alpha = 0.7f)), maxLines = 2)
        }
    }
}

@Composable
private fun RoomComposer(room: RoomDetail, reply: RoomMessage?, clearReply: () -> Unit, sent: (RoomMessage) -> Unit) {
    val app = LocalApp.current
    val scope = rememberCoroutineScope()
    var text by remember { mutableStateOf("") }
    var sending by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val can = text.isNotBlank() && !sending
    Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 12.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        reply?.let { r ->
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(GX.surface).padding(horizontal = 10.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(t("chat.reply") + " · " + (r.agent ?: r.user ?: "") + ": " + r.body.lines().firstOrNull().orEmpty(), style = sans(12.5.sp, color = GX.text2), maxLines = 1, modifier = Modifier.weight(1f))
                Icon(Icons.Outlined.Close, null, tint = GX.text3, modifier = Modifier.size(16.dp).clickable(onClick = clearReply))
            }
        }
        Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(24.dp)).background(GX.surface).border(1.dp, GX.border, RoundedCornerShape(24.dp)).padding(start = 16.dp, end = 5.dp, top = 3.dp, bottom = 3.dp),
            verticalAlignment = Alignment.Bottom) {
            Box(Modifier.weight(1f).padding(vertical = 10.dp)) {
                if (text.isEmpty()) Text(if (room.kind == "team") t("rooms.messageTeam", "name" to room.title) else t("chat.message", "name" to room.title), style = sans(15.sp, color = GX.text3), maxLines = 1)
                BasicTextField(text, { text = it }, Modifier.fillMaxWidth(), textStyle = sans(15.sp), cursorBrush = SolidColor(GX.text1), maxLines = 6)
            }
            Box(Modifier.padding(start = 6.dp, bottom = 3.dp).size(34.dp).clip(CircleShape).background(GX.ink.copy(alpha = if (can) 1f else 0.4f)).clickable(enabled = can) {
                val body = text.trim()
                sending = true; error = null
                scope.launch {
                    try {
                        val m: RoomMessage = app.api.post("/api/rooms/${room.id}/messages", mapOf("body" to body, "reply_to" to reply?.id))
                        text = ""; clearReply(); sent(m)
                    } catch (e: CancellationException) { throw e } catch (e: Exception) { app.check(e); error = e.message }
                    sending = false
                }
            }, contentAlignment = Alignment.Center) {
                if (sending) CircularProgressIndicator(Modifier.size(14.dp), color = GX.onInk, strokeWidth = 2.dp)
                else Icon(Icons.Outlined.ArrowUpward, t("ios.chat.send"), tint = GX.onInk, modifier = Modifier.size(18.dp))
            }
        }
        error?.let { ErrorText(it, Modifier.padding(horizontal = 8.dp)) }
    }
}

/** Who is in the chat, with rename and leave for a group (design 07-room). */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun RoomInfo(room: RoomDetail, dismiss: () -> Unit, changed: () -> Unit, left: () -> Unit) {
    val app = LocalApp.current
    val scope = rememberCoroutineScope()
    var renaming by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf(room.title) }
    ModalBottomSheet(dismiss, containerColor = GX.bg) {
        Column(Modifier.fillMaxWidth().padding(bottom = 24.dp)) {
            if (room.kind == "team") Text(t("rooms.teamNote", "team" to room.title), style = sans(13.sp, color = GX.text2), modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp))
            SectionLabel(t("rooms.members"), Modifier.padding(start = 20.dp, top = 8.dp, bottom = 4.dp))
            room.members.forEach { m ->
                ListRow(m.name + if (m.user_id == app.me?.id) " (${t("rooms.you")})" else "", leading = { Avatar(m.name, 32.dp) })
            }
            if (room.kind == "group") {
                HorizontalDivider(color = GX.border, modifier = Modifier.padding(vertical = 8.dp))
                ListRow(t("rooms.rename"), onClick = { renaming = true })
                ListRow(t("rooms.leave"), titleColor = GX.err, onClick = { leaving = true })
            }
        }
    }
    if (renaming) AlertDialog({ renaming = false }, containerColor = GX.surface, title = { Text(t("rooms.rename")) },
        text = { Field(null, name, { name = it }, placeholder = t("rooms.groupNamePlaceholder")) },
        confirmButton = { TextButton({ renaming = false; scope.launch { runCatching { app.api.patch<JsonElement>("/api/rooms/${room.id}", mapOf("name" to name.trim())) }; changed() } }) { Text(t("common.save")) } },
        dismissButton = { TextButton({ renaming = false }) { Text(t("common.cancel")) } })
    if (leaving) AlertDialog({ leaving = false }, containerColor = GX.surface, text = { Text(t("rooms.leaveConfirm")) },
        confirmButton = { TextButton({ leaving = false; scope.launch { runCatching { app.api.delete<JsonElement>("/api/rooms/${room.id}/members/me") }.onSuccess { app.reloadRooms(); dismiss(); left() }.onFailure(app::check) } }) { Text(t("rooms.leave"), color = GX.err) } },
        dismissButton = { TextButton({ leaving = false }) { Text(t("common.cancel")) } })
}
