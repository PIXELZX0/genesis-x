package io.genesisx.app.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Group
import androidx.compose.material.icons.outlined.Tag
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.Room
import io.genesisx.app.core.SessionListItem
import io.genesisx.app.core.t
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.Avatar
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.LargeHeader
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SearchField
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.RunState
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.sans
import kotlinx.coroutines.delay

/** One row per agent. Older servers ignore `per_agent`, so the first of each agent is kept here too. */
suspend fun agentRows(app: AppModel): List<SessionListItem> {
    val all: List<SessionListItem> = app.api.get("/api/orgs/${app.org!!.id}/sessions", mapOf("per_agent" to "true"))
    val seen = mutableSetOf<String>()
    return all.filter { seen.add(it.agent_id) }
}

/** The chat tab: your conversations with agents, then team, group and direct chats (design 05-chats). */
@Composable
fun ChatsScreen() {
    val app = LocalApp.current
    val nav = LocalNav.current
    var query by remember { mutableStateOf("") }
    val remote = rememberRemote(app.org?.id) { agentRows(app) }
    LaunchedEffect(remote) { while (true) { delay(10_000); remote.fetch() } }
    Column(Modifier.fillMaxSize()) {
        LargeHeader(t("chat.conversations")) {
            IconButton({ nav.push(Route.NewChat) }) { Icon(Icons.Outlined.Edit, t("rooms.newTitle"), tint = GX.text1) }
        }
        SearchField(query, { query = it }, modifier = Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp))
        RemoteView(remote) { all ->
            val q = query.trim().lowercase()
            val agents = all.filter { q.isEmpty() || it.agent.lowercase().contains(q) || it.title.lowercase().contains(q) }
            val rooms = app.rooms.filter { q.isEmpty() || it.title.lowercase().contains(q) }
            val teams = rooms.filter { it.kind == "team" }
            val others = rooms.filter { it.kind != "team" }
            val me = app.me?.id ?: ""
            if (agents.isEmpty() && rooms.isEmpty()) EmptyState(t("chat.none"), if (q.isEmpty()) t("chat.pick") else t("common.tryOtherSearch"), Icons.Outlined.ChatBubbleOutline)
            else LazyColumn(Modifier.fillMaxSize()) {
                if (agents.isNotEmpty()) item("h-agents") { SectionLabel(t("rooms.agents"), Modifier.padding(start = 20.dp, top = 10.dp, bottom = 4.dp)) }
                items(agents, key = { "s" + it.id }) { s -> AgentChatRow(s) { nav.push(Route.Conversation(s.id)) } }
                if (teams.isNotEmpty()) item("h-teams") { SectionLabel(t("rooms.teams"), Modifier.padding(start = 20.dp, top = 16.dp, bottom = 4.dp)) }
                items(teams, key = { "r" + it.id }) { r -> RoomRow(r, me) { nav.push(Route.Room(r.id)) } }
                if (others.isNotEmpty()) item("h-direct") { SectionLabel(t("rooms.direct"), Modifier.padding(start = 20.dp, top = 16.dp, bottom = 4.dp)) }
                items(others, key = { "r" + it.id }) { r -> RoomRow(r, me) { nav.push(Route.Room(r.id)) } }
                item { Spacer(Modifier.size(24.dp)) }
            }
        }
    }
}

@Composable
private fun AgentChatRow(s: SessionListItem, onClick: () -> Unit) {
    ChatRow(onClick, { AgentAvatar(s.agent_id, s.agent, 44.dp, working = s.status == "running") }, s.agent, Fmt.clock(s.updated_at)) {
        // Said in words only when there is something to say; most chats are simply done.
        if (s.status in setOf("running", "queued", "waiting", "error", "failed")) RunState(s.status)
        Text(s.title.ifEmpty { t("chat.new") }, style = sans(14.sp, color = GX.text2), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
fun RoomRow(r: Room, me: String, onClick: () -> Unit) {
    val unread = r.unread > 0
    ChatRow(onClick, { RoomAvatar(r.kind, r.title, 44.dp) }, r.title, r.last?.let { Fmt.clock(it.created_at) }, if (unread) GX.text1 else GX.text3) {
        Text(r.preview(me), style = sans(14.sp, color = if (unread) GX.text1 else GX.text2), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        if (unread) UnreadBadge(r.unread)
    }
}

@Composable
private fun ChatRow(onClick: () -> Unit, avatar: @Composable () -> Unit, title: String, time: String?, timeColor: androidx.compose.ui.graphics.Color = GX.text3, second: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit) {
    Row(Modifier.fillMaxWidth().clickableRow(onClick).padding(horizontal = 20.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        avatar()
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(title, style = sans(16.sp, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                time?.let { Text(it, style = mono(12.sp, color = timeColor)) }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp), content = second)
        }
    }
}

private fun Modifier.clickableRow(onClick: () -> Unit) = this.clickable(onClick = onClick)

@Composable
fun RoomAvatar(kind: String, title: String, size: Dp = 32.dp) {
    when (kind) {
        "team", "group" -> Box(Modifier.size(size).clip(CircleShape).background(GX.raised), contentAlignment = Alignment.Center) {
            Icon(if (kind == "team") Icons.Outlined.Tag else Icons.Outlined.Group, null, tint = GX.text2, modifier = Modifier.size(size * 0.45f))
        }
        else -> Avatar(title, size)
    }
}

@Composable
fun UnreadBadge(count: Int) {
    Box(Modifier.widthIn(min = 18.dp).clip(CircleShape).background(GX.ink).padding(horizontal = 6.dp, vertical = 1.dp), contentAlignment = Alignment.Center) {
        Text(if (count > 99) "99+" else "$count", style = mono(11.sp, FontWeight.SemiBold, GX.onInk))
    }
}
