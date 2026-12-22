package io.genesisx.app.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Agent
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.Approval
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.L
import io.genesisx.app.core.Overview
import io.genesisx.app.core.t
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.LargeHeader
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.MessageBox
import io.genesisx.app.ui.MessageText
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.RunState
import io.genesisx.app.ui.SectionTitle
import io.genesisx.app.ui.SendButton
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.TextStyle

/** Lines of text stay readable on a tablet. */
private val WIDTH = 720.dp

private fun greeting(name: String): String {
    val h = LocalTime.now().hour
    return t(if (h < 5) "home.night" else if (h < 12) "home.morning" else if (h < 18) "home.afternoon" else "home.evening", "name" to name)
}

/** The home page: what waits for you, what is being worked on, what is done, and a place to hand out the next task (design 03-overview). */
@Composable
fun OverviewScreen(openApprovals: () -> Unit) {
    val app = LocalApp.current
    val nav = LocalNav.current
    val org = app.org ?: return
    val r = rememberRemote(org.id) { app.api.get<Overview>("/api/orgs/${org.id}/overview") }
    val approvals = rememberRemote(org.id) { app.api.get<List<Approval>>("/api/orgs/${org.id}/approvals") }
    val agents = rememberRemote(org.id) { app.api.get<List<Agent>>("/api/orgs/${org.id}/agents") }
    LaunchedEffect(r) { app.reloadCharacters() }
    LaunchedEffect(r) { while (true) { delay(5000); r.fetch(app::check); approvals.fetch() } }

    val waiting = approvals.value.orEmpty().filter { it.status == "pending" && it.can_decide }
    LaunchedEffect(approvals.value) { if (approvals.value != null) app.pendingApprovals = waiting.size }
    val unread = app.rooms.filter { it.unread > 0 }
    val runs = r.value?.runs.orEmpty()
    val working = runs.filter { it.status == "running" || it.status == "queued" }
    // What waits is above, with what it asks.
    val asked = waiting.map { it.session.id }.toSet()
    val recent = runs.filter { it !in working && it.session_id !in asked }
    val summary = listOfNotNull(
        if (waiting.isNotEmpty()) t("home.nWaiting", "n" to waiting.size) else null,
        if (working.isNotEmpty()) t("home.nWorking", "n" to working.size) else null,
        if (unread.isNotEmpty()) t("home.nUnread", "n" to unread.size) else null,
    ).joinToString(" · ")

    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        RemoteView(r, Modifier.weight(1f)) { d ->
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                item("head") {
                    LargeHeader(greeting(app.me?.name ?: ""), summary.ifEmpty { t("home.allQuiet") }) {
                        IconButton({ nav.push(Route.NewChat) }) { Icon(Icons.Outlined.Edit, t("rooms.newTitle"), tint = GX.text1) }
                    }
                }
                val part = Modifier.widthIn(max = WIDTH).padding(horizontal = 16.dp)
                if (waiting.isNotEmpty() || unread.isNotEmpty()) item("needs") {
                    SectionTitle(t("home.needsYou"), part.padding(start = 4.dp)) {
                        if (waiting.size > 2) TextButton(openApprovals) { Text(t("home.seeAll", "n" to waiting.size), style = sans(14.sp, FontWeight.Medium, GX.text2)) }
                    }
                }
                itemsIndexed(waiting.take(2), key = { _, a -> "a${a.id}" }) { _, a ->
                    Box(part.animateItem().padding(bottom = 12.dp)) { ApprovalCard(a) { reply -> decide(app, a, reply); approvals.fetch(app::check) } }
                }
                itemsIndexed(unread, key = { _, x -> "u${x.id}" }) { i, room -> Box(part.rows(i, unread.size)) { RoomRow(room, app.me?.id ?: "") { nav.push(Route.Room(room.id)) } } }
                if (working.isNotEmpty()) item("working") { SectionTitle(t("home.working"), part.padding(start = 4.dp, top = 20.dp)) }
                itemsIndexed(working, key = { _, x -> "w${x.session_id}" }) { i, x -> Box(part.rows(i, working.size)) { RunRow(x) } }
                item("recent") { SectionTitle(t("home.recent"), part.padding(start = 4.dp, top = 20.dp)) }
                if (recent.isEmpty()) item("none") {
                    if (runs.isEmpty()) EmptyState(t("overview.noRuns"), t("overview.noRunsBody"), Icons.Outlined.ChatBubbleOutline)
                    else Text(t("home.nothingElse"), style = sans(14.sp, color = GX.text2), modifier = part.fillMaxWidth().padding(start = 4.dp))
                }
                itemsIndexed(recent, key = { _, x -> "r${x.session_id}" }) { i, x -> Box(part.rows(i, recent.size)) { RunRow(x) } }
                item("workspace") {
                    Column(part.padding(top = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        SectionTitle(t("home.workspace"), Modifier.padding(start = 4.dp))
                        Counts(d)
                        Week(d.usage)
                    }
                }
            }
        }
        val ready = agents.value.orEmpty().filter { it.vms.isNotEmpty() }
        if (ready.isNotEmpty()) TaskBox(ready, Modifier.widthIn(max = WIDTH))
    }
}

/** A row of a list drawn as one rounded card, though each row is its own item. */
private fun Modifier.rows(i: Int, n: Int): Modifier {
    val top = if (i == 0) 16.dp else 0.dp; val end = if (i == n - 1) 16.dp else 0.dp
    return this.clip(RoundedCornerShape(top, top, end, end)).background(GX.surface)
}

@Composable
private fun RunRow(run: Overview.Run) {
    val app = LocalApp.current
    val nav = LocalNav.current
    Column {
        Row(
            Modifier.fillMaxWidth().clickable { nav.push(Route.Conversation(run.session_id)) }.heightIn(min = 64.dp).padding(horizontal = 14.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            AgentAvatar(app.agentIds[run.agent] ?: "", run.agent, 38.dp, working = run.status == "running")
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(run.title.ifEmpty { t("common.untitled") }, style = sans(15.5.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Row {
                    RunState(run.status)
                    Text(" · " + listOfNotNull(run.agent, if (run.kind == "chat" || run.kind.isEmpty()) null else L.tr("trigger", run.kind)).joinToString(" · "), style = sans(13.sp, color = GX.text2), maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            Text(Fmt.ago(run.updated_at), style = sans(12.5.sp, color = GX.text3))
        }
        Hairline(64.dp)
    }
}

@Composable
private fun Counts(d: Overview) {
    val cells = listOf(
        "${d.agents}" to t("overview.agents"), "${d.vms_running}/${d.vms_total}" to t("overview.vmsRunning"),
        "${d.runs_today}" to t("overview.runsToday"), Fmt.compact(d.tokens_today) to t("overview.tokensToday"),
    )
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        cells.chunked(2).forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                row.forEach { (v, label) ->
                    // Read as "4, agents", not as two stops.
                    Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}.clip(RoundedCornerShape(16.dp)).background(GX.surface).padding(horizontal = 14.dp, vertical = 12.dp)) {
                        Text(v, style = mono(20.sp, FontWeight.Medium, GX.text1))
                        Text(label, style = sans(13.sp, color = GX.text2))
                    }
                }
            }
        }
    }
}

/** Tokens per day, the last seven days; today is lighter. */
@Composable
private fun Week(days: List<Overview.Day>) {
    if (days.isEmpty()) return
    val max = (days.maxOf { it.tokens }).coerceAtLeast(1)
    val read = days.joinToString(", ") { t("overview.tokensTitle", "date" to it.date, "n" to Fmt.number(it.tokens)) }
    // The bars are one picture: a screen reader gets the numbers instead of fourteen stops.
    Column(Modifier.clip(RoundedCornerShape(16.dp)).background(GX.surface).padding(14.dp).clearAndSetSemantics { contentDescription = "${t("overview.tokens7d")}. $read" }, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(t("overview.tokens7d"), style = sans(13.sp, color = GX.text2))
        Row(Modifier.fillMaxWidth().height(72.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) {
            days.forEachIndexed { i, d ->
                val f = (d.tokens.toFloat() / max).coerceAtLeast(0.03f)
                Box(Modifier.weight(1f).fillMaxHeight(f).clip(RoundedCornerShape(5.dp)).background(if (i == days.size - 1) GX.text2 else GX.field))
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            days.forEach { d ->
                val label = runCatching { LocalDate.parse(d.date.take(10)).dayOfWeek.getDisplayName(TextStyle.NARROW, L.locale) }.getOrDefault("")
                Text(label, style = sans(12.sp, color = GX.text3), modifier = Modifier.weight(1f), textAlign = TextAlign.Center)
            }
        }
    }
}

/** Starts `text` in your conversation with the agent; returns the session it goes on in. */
private suspend fun startTask(app: AppModel, agent: String, text: String): String {
    val chat = app.openChat(agent)
    val sent = app.api.post<JsonElement>("/api/sessions/$chat/messages", mapOf("text" to text, "images" to emptyList<Any>(), "attachments" to emptyList<Any>(), "interrupt" to false))
    return ((sent as? JsonObject)?.get("session") as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.isString }?.content ?: chat
}

/** Gives an agent something to do without opening its chat first; stays at the bottom, under the thumb. */
@Composable
private fun TaskBox(agents: List<Agent>, modifier: Modifier) {
    val app = LocalApp.current
    val nav = LocalNav.current
    val prefs = LocalContext.current.getSharedPreferences("gx", android.content.Context.MODE_PRIVATE)
    var text by rememberSaveable { mutableStateOf("") }
    var picked by remember { mutableStateOf(prefs.getString("home.agent", null)) }
    var menu by remember { mutableStateOf(false) }
    val agent = agents.firstOrNull { it.id == picked } ?: agents.first()
    val act = rememberAction()
    val run = act.runner()
    Column(modifier.padding(start = 12.dp, end = 12.dp, top = 6.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        act.error?.let { ErrorText(it, Modifier.padding(horizontal = 8.dp)) }
        MessageBox {
            MessageText(text, { text = it }, t("home.taskPlaceholder"), Modifier.padding(start = 18.dp, end = 18.dp, top = 14.dp, bottom = 4.dp))
            Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                Box {
                    val label = t("home.agent")
                    Row(
                        Modifier.clip(CircleShape).clickable(role = Role.DropdownList) { menu = true }.clearAndSetSemantics { contentDescription = label; stateDescription = agent.name }
                            .heightIn(min = 48.dp).padding(start = 8.dp, end = 10.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        AgentAvatar(agent.id, agent.name, 28.dp)
                        Text(agent.name, style = sans(14.5.sp, FontWeight.Medium, GX.text2), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 180.dp))
                        Icon(Icons.Outlined.KeyboardArrowDown, null, tint = GX.text2, modifier = Modifier.size(18.dp))
                    }
                    DropdownMenu(menu, { menu = false }) {
                        agents.forEach { a ->
                            DropdownMenuItem({ Text(a.name, style = sans(15.sp)) }, { menu = false; picked = a.id; prefs.edit().putString("home.agent", a.id).apply() }, leadingIcon = { AgentAvatar(a.id, a.name, 26.dp) })
                        }
                    }
                }
                Spacer(Modifier.weight(1f))
                Box(Modifier.padding(4.dp)) {
                    SendButton(text.isNotBlank() && !act.busy, act.busy) { run { val id = startTask(app, agent.id, text.trim()); text = ""; nav.push(Route.Conversation(id)) } }
                }
            }
        }
    }
}
