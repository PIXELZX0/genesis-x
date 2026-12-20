package io.genesisx.app.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Agent
import io.genesisx.app.core.Created
import io.genesisx.app.core.Member
import io.genesisx.app.core.t
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.Avatar
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SearchField
import io.genesisx.app.ui.Segmented
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans

/** Start a chat: with an agent (yours reopens), or with people (design 06-new-chat). */
@Composable
fun NewChatScreen() {
    var mode by remember { mutableStateOf(0) }
    Column(Modifier.fillMaxSize()) {
        TopBar(t("rooms.newTitle"))
        Segmented(listOf(0 to t("rooms.agent"), 1 to t("rooms.people")), mode, { mode = it }, Modifier.padding(horizontal = 16.dp, vertical = 10.dp))
        if (mode == 0) AgentPicker() else PeoplePick()
    }
}

@Composable
private fun AgentPicker() {
    val app = LocalApp.current
    val nav = LocalNav.current
    val act = rememberAction()
    val run = act.runner()
    var opening by remember { mutableStateOf<String?>(null) }
    val remote = rememberRemote(app.org?.id) { app.api.get<List<Agent>>("/api/orgs/${app.org!!.id}/agents") }
    RemoteView(remote) { agents ->
        LazyColumn(Modifier.fillMaxSize()) {
            if (agents.isEmpty()) item { Text(t("chat.noAgents"), style = sans(14.sp, color = GX.text2), modifier = Modifier.padding(20.dp)) }
            items(agents, key = { it.id }) { a ->
                val usable = a.vms.isNotEmpty()
                ListRow(a.name, Modifier.alpha(if (usable) 1f else 0.4f),
                    subtitle = "${a.model} · ${if (a.vms.isEmpty()) t("agents.noVm") else a.vms.joinToString(", ") { it.name }}",
                    leading = { AgentAvatar(a.id, a.name, 36.dp) },
                    trailing = { if (opening == a.id && act.busy) CircularProgressIndicator(Modifier.size(16.dp), color = GX.text3, strokeWidth = 2.dp) },
                    onClick = if (usable) ({
                        opening = a.id
                        run { val id = app.openChat(a.id); nav.replace(Route.Conversation(id)) }
                    }) else null)
            }
            act.error?.let { e -> item { ErrorText(e, Modifier.padding(20.dp)) } }
        }
    }
}

@Composable
private fun PeoplePick() {
    val app = LocalApp.current
    val nav = LocalNav.current
    var picked by remember { mutableStateOf(setOf<String>()) }
    var query by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    val act = rememberAction()
    val run = act.runner()
    val remote = rememberRemote(app.org?.id) { app.api.get<List<Member>>("/api/orgs/${app.org!!.id}/members") }
    Column(Modifier.fillMaxSize()) {
        SearchField(query, { query = it }, t("rooms.searchPeople"), Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp))
        RemoteView(remote, Modifier.weight(1f)) { members ->
            val q = query.trim().lowercase()
            val people = members.filter { it.user_id != app.me?.id && (q.isEmpty() || "${it.name} ${it.email}".lowercase().contains(q)) }
            LazyColumn(Modifier.fillMaxSize()) {
                if (people.isEmpty()) item { Text(t("rooms.noPeople"), style = sans(14.sp, color = GX.text2), modifier = Modifier.padding(20.dp)) }
                items(people, key = { it.user_id }) { m ->
                    val on = m.user_id in picked
                    ListRow(m.name, subtitle = m.email, leading = { Avatar(m.name, 32.dp) },
                        trailing = { Icon(if (on) Icons.Outlined.CheckCircle else Icons.Outlined.RadioButtonUnchecked, null, tint = if (on) GX.text1 else GX.text3) },
                        onClick = { picked = if (on) picked - m.user_id else picked + m.user_id })
                }
            }
        }
        HorizontalDivider(color = GX.border)
        Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (picked.size > 1) Field(t("rooms.groupName"), name, { name = it }, placeholder = t("rooms.groupNamePlaceholder"), hint = t("rooms.groupNameHint"))
            else Text(t("rooms.pickHint"), style = mono(12.5.sp, color = GX.text3))
            act.error?.let { ErrorText(it) }
            PrimaryButton(if (picked.size > 1) t("rooms.startGroup") else t("rooms.startDirect"), Modifier.fillMaxWidth(), enabled = picked.isNotEmpty(), busy = act.busy) {
                run {
                    val r: Created = app.api.post("/api/orgs/${app.org!!.id}/rooms", mapOf("user_ids" to picked.toList(), "name" to name.trim()))
                    app.reloadRooms()
                    nav.replace(Route.Room(r.id))
                }
            }
        }
    }
}
