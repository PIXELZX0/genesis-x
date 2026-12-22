package io.genesisx.app.screens

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.Memory
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Agent
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.L
import io.genesisx.app.core.SessionSummary
import io.genesisx.app.core.runState
import io.genesisx.app.core.t
import io.genesisx.app.ui.Card
import io.genesisx.app.ui.CharacterView
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Group
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.IconTile
import io.genesisx.app.ui.LargeHeader
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.RunState
import io.genesisx.app.ui.SearchField
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.StatusDot
import io.genesisx.app.ui.Tag
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans
import kotlinx.coroutines.delay

/** The agents tab (design 08-agents). */
@Composable
fun AgentsScreen() {
    val app = LocalApp.current
    val nav = LocalNav.current
    var query by remember { mutableStateOf("") }
    val remote = rememberRemote(app.org?.id) { app.api.get<List<Agent>>("/api/orgs/${app.org!!.id}/agents") }
    LaunchedEffect(remote) { while (true) { delay(10_000); remote.fetch() } }
    Column(Modifier.fillMaxSize()) {
        LargeHeader(t("nav.agents"))
        SearchField(query, { query = it }, modifier = Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp))
        RemoteView(remote) { agents ->
            val q = query.trim().lowercase()
            val shown = agents.filter { q.isEmpty() || it.name.lowercase().contains(q) || it.description.lowercase().contains(q) }
            if (shown.isEmpty()) EmptyState(if (agents.isEmpty()) t("agents.none") else t("common.tryOtherSearch"), if (agents.isEmpty()) t("agents.noneBody") else null, Icons.Outlined.Memory)
            else LazyColumn(Modifier.fillMaxSize()) {
                items(shown, key = { it.id }) { a -> AgentRow(a) { nav.push(Route.Agent(a.id)) } }
                item { Spacer(Modifier.size(24.dp)) }
            }
        }
    }
}

@Composable
private fun AgentRow(a: Agent, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickableNoRipple(onClick).padding(horizontal = 20.dp, vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        CharacterView(a.character, a.character_color, 46.dp, a.status == "running")
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                Text(a.name, style = sans(16.sp, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, false))
                if (a.status == "running") RunState("running")
            }
            if (a.description.isNotEmpty()) Text(a.description, style = sans(13.5.sp, color = GX.text2), maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text("${a.model} · ${if (a.vms.isEmpty()) t("agents.noVm") else a.vms.joinToString(", ") { it.name }}", style = mono(11.5.sp, color = if (a.vms.isEmpty()) GX.warn else GX.text3), maxLines = 1)
        }
    }
}

private fun Modifier.clickableNoRipple(onClick: () -> Unit) = this.clickable(onClick = onClick)

/** An agent: who it is, today's use, its computers and recent runs (design 09-agent). Settings stay in the web panel. */
@Composable
fun AgentScreen(id: String) {
    val app = LocalApp.current
    val nav = LocalNav.current
    val ctx = LocalContext.current
    val act = rememberAction()
    val run = act.runner()
    var task by remember { mutableStateOf(false) }
    val agent = rememberRemote(id) { app.api.get<Agent>("/api/agents/$id") }
    val runs = rememberRemote(id) { app.api.get<List<SessionSummary>>("/api/agents/$id/sessions", mapOf("limit" to "30")) }
    LaunchedEffect(agent) { while (true) { delay(10_000); agent.fetch(); runs.fetch() } }
    Column(Modifier.fillMaxSize()) {
        TopBar(agent.value?.name ?: "") {
            IconButton({ run { nav.push(Route.Conversation(app.openChat(id))) } }) { Icon(Icons.Outlined.ChatBubbleOutline, t("agent.openChat"), tint = GX.text1) }
            IconButton({ task = true }) { Icon(Icons.Outlined.PlayArrow, t("agent.runTask"), tint = GX.text1) }
        }
        RemoteView(agent) { a ->
            LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                item("head") {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        CharacterView(a.character, a.character_color, 88.dp, a.status == "running")
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Text(a.name, style = sans(26.sp, FontWeight.SemiBold))
                            if (a.status == "running") RunState("running", 14.sp)
                        }
                        if (a.description.isNotEmpty()) Text(a.description, style = sans(15.sp, color = GX.text2))
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            listOfNotNull(a.model.ifEmpty { null }, a.provider?.name, a.team_id?.let { tid -> app.org?.teams?.firstOrNull { it.id == tid }?.name }).forEach { Tag(it) }
                        }
                        act.error?.let { ErrorText(it) }
                    }
                }
                item("stats") {
                    val u = a.usage_today
                    val input = (u?.input_tokens ?: 0) + (u?.cache_read_tokens ?: 0)
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Stat(Fmt.compact((u?.input_tokens ?: 0) + (u?.output_tokens ?: 0)), t("ios.agent.tokensToday"), Modifier.weight(1f))
                        Stat(if (input > 0) Fmt.percent((u?.cache_read_tokens ?: 0).toDouble() / input) else "—", t("chat.cache"), Modifier.weight(1f))
                        Stat(a.last_active?.let { Fmt.ago(it) } ?: "—", t("col.active"), Modifier.weight(1f))
                    }
                }
                item("vms") {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        SectionLabel(t("col.vms"))
                        Group {
                            if (a.vms.isEmpty()) Text(t("agent.noVmAttached"), style = sans(14.sp, color = GX.warn), modifier = Modifier.padding(14.dp))
                            a.vms.forEachIndexed { i, v ->
                                if (i > 0) Hairline(14.dp)
                                ListRow(v.name, subtitle = v.node ?: t("agent.unplaced"), leading = { StatusDot(v.status, label = L.tr("status", v.status ?: "")) },
                                    trailing = { if (v.is_default) Tag(t("agent.default")) })
                            }
                        }
                    }
                }
                item("web") {
                    Group {
                        ListRow(t("agent.tab.settings"), subtitle = t("android.agent.settingsWeb"), leading = { IconTile(Icons.AutoMirrored.Outlined.OpenInNew) }, onClick = {
                            app.client?.let { c -> ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(c.url("/agents/$id").toString()))) }
                        })
                    }
                }
                item("runs-h") { SectionLabel(t("agent.tab.runs")) }
                val list = runs.value.orEmpty()
                if (list.isEmpty() && runs.value != null) item { Text(t("android.agent.noRuns"), style = sans(14.sp, color = GX.text3)) }
                items(list, key = { "r" + it.id }) { s ->
                    Card(onClick = { nav.push(Route.Conversation(s.id)) }) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            StatusDot(null, 7.dp, GX.session(s.status), runState(s.status))
                            Text(s.title.ifEmpty { t("chat.new") }, style = sans(14.5.sp), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                            Text(Fmt.ago(s.updated_at.ifEmpty { s.created_at }), style = mono(11.sp, color = GX.text3))
                        }
                        Text("${L.tr("kind", s.kind)} · ${Fmt.compact(s.input_tokens + s.output_tokens)} ${t("col.tokens").lowercase()}", style = mono(11.sp, color = GX.text3))
                    }
                }
            }
        }
    }
    if (task) agent.value?.let { a -> RunTask(a, { task = false }) { sid -> task = false; nav.push(Route.Conversation(sid)) } }
}

@Composable
private fun Stat(value: String, label: String, modifier: Modifier) {
    Card(modifier, padding = 12.dp) {
        Text(value, style = sans(18.sp, FontWeight.SemiBold), maxLines = 1)
        Text(label, style = mono(11.sp, color = GX.text3), maxLines = 1)
    }
}

/** Starts a one-off task for the agent; its session opens. */
@Composable
private fun RunTask(a: Agent, dismiss: () -> Unit, started: (String) -> Unit) {
    val app = LocalApp.current
    var prompt by remember { mutableStateOf("") }
    val act = rememberAction()
    val run = act.runner()
    AlertDialog(dismiss, containerColor = GX.surface,
        title = { Text(t("agent.runTaskTitle", "name" to a.name), style = sans(18.sp, FontWeight.SemiBold)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Field(null, prompt, { prompt = it }, placeholder = t("agent.describeTask"), singleLine = false)
                Text(t("agent.runTaskSub"), style = sans(12.5.sp, color = GX.text3))
                act.error?.let { ErrorText(it) }
            }
        },
        confirmButton = {
            TextButton({ run { started(app.api.post<TaskStarted>("/api/agents/${a.id}/tasks", mapOf("prompt" to prompt)).session_id) } }, enabled = prompt.isNotBlank() && !act.busy) { Text(t("agent.startTask")) }
        },
        dismissButton = { TextButton(dismiss) { Text(t("common.cancel")) } })
}

@kotlinx.serialization.Serializable
private data class TaskStarted(val session_id: String)
