package io.genesisx.app.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AddToHomeScreen
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Widgets
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Agent
import io.genesisx.app.core.Created
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.deleteWidget
import io.genesisx.app.core.refreshWidget
import io.genesisx.app.core.renameWidget
import io.genesisx.app.core.setWidgetRefresh
import io.genesisx.app.core.t
import io.genesisx.app.core.widget
import io.genesisx.app.core.widgets
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Group
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.ListRow
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans
import io.genesisx.app.ui.toast
import io.genesisx.app.widgets.Preview
import io.genesisx.app.widgets.Widgets
import kotlinx.serialization.json.JsonElement

fun everyLabel(m: Int): String = when {
    m == 1 -> t("widgets.everyMinute")
    m < 60 -> t("widgets.everyMinutes", "n" to m)
    m == 1440 -> t("widgets.everyDay")
    else -> t("widgets.everyHours", "n" to m / 60)
}

/** Widgets your agents made, to put on the home screen (design 19-widgets). */
@Composable
fun WidgetsScreen() {
    val app = LocalApp.current
    val nav = LocalNav.current
    var making by remember { mutableStateOf(false) }
    val remote = rememberRemote(app.org?.id) { app.api.widgets(app.org!!.id) }
    Column(Modifier.fillMaxSize()) {
        TopBar(t("nav.widgets")) {
            IconButton({ making = true }) { Icon(Icons.Outlined.AutoAwesome, t("widgets.make"), tint = GX.text1) }
        }
        RemoteView(remote) { list ->
            if (list.isEmpty()) EmptyState(t("widgets.none"), t("widgets.noneBody"), Icons.Outlined.Widgets) { PrimaryButton(t("widgets.make"), icon = Icons.Outlined.AutoAwesome) { making = true } }
            else LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                items(list, key = { it.id }) { w ->
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Preview(w) { nav.push(Route.Widget(w.id)) }
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(w.name, style = sans(15.sp, FontWeight.Medium), modifier = Modifier.weight(1f))
                            Text(t("widgets.updated", "ago" to Fmt.ago(w.data_updated_at)), style = mono(11.sp, color = GX.text3))
                        }
                    }
                }
                item { Text(t("android.widgets.howTo"), style = sans(12.5.sp, color = GX.text3)) }
            }
        }
    }
    if (making) MakeWidget({ making = false }) { sid -> making = false; nav.push(Route.Conversation(sid)) }
}

/** Asks an agent for a widget in a new chat (design 19-widgets). */
@Composable
private fun MakeWidget(dismiss: () -> Unit, started: (String) -> Unit) {
    val app = LocalApp.current
    var what by remember { mutableStateOf("") }
    var picked by remember { mutableStateOf<String?>(null) }
    val act = rememberAction()
    val run = act.runner()
    val agents = rememberRemote(app.org?.id) { app.api.get<List<Agent>>("/api/orgs/${app.org!!.id}/agents").filter { it.vms.isNotEmpty() } }
    AlertDialog(dismiss, containerColor = GX.surface,
        title = { Text(t("widgets.makeTitle"), style = sans(18.sp, FontWeight.SemiBold)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Field(t("widgets.what"), what, { what = it }, placeholder = t("widgets.whatPlaceholder"), singleLine = false)
                SectionLabel(t("widgets.agent"))
                agents.value?.let { list ->
                    if (picked == null) picked = list.firstOrNull()?.id
                    list.forEach { a ->
                        ListRow(a.name, leading = { AgentAvatar(a.id, a.name, 26.dp) },
                            trailing = { if (picked == a.id) Icon(Icons.Outlined.Check, null, tint = GX.text1) }, onClick = { picked = a.id })
                    }
                    val chosen = list.firstOrNull { it.id == picked }
                    Text(if (chosen != null && "shell" !in chosen.tools && chosen.tools.isNotEmpty()) t("widgets.noShell") else t("widgets.makeSubtitle"), style = sans(12.5.sp, color = GX.text3))
                }
                act.error?.let { ErrorText(it) }
            }
        },
        confirmButton = {
            TextButton({
                val a = picked ?: return@TextButton
                run {
                    val s: Created = app.api.post("/api/agents/$a/sessions")
                    app.api.post<JsonElement>("/api/sessions/${s.id}/messages", mapOf("text" to t("widgets.prompt", "what" to what.trim()), "images" to emptyList<String>(), "attachments" to emptyList<String>()))
                    started(s.id)
                }
            }, enabled = what.isNotBlank() && picked != null && !act.busy) { Text(t("ios.widgets.start")) }
        },
        dismissButton = { TextButton(dismiss) { Text(t("common.cancel")) } })
}

/** One widget: its preview, data, refresh command and the way onto the home screen. */
@Composable
fun WidgetScreen(id: String) {
    val app = LocalApp.current
    val nav = LocalNav.current
    val ctx = LocalContext.current
    var renaming by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var everyMenu by remember { mutableStateOf(false) }
    val act = rememberAction()
    val run = act.runner()
    val remote = rememberRemote(id) { app.api.widget(id) }
    Column(Modifier.fillMaxSize()) {
        TopBar(remote.value?.name ?: "") {
            IconButton({ run { remote.value = app.api.refreshWidget(id); Widgets.reloadAll(ctx) } }, enabled = remote.value?.refresh != null) {
                Icon(Icons.Outlined.Refresh, t("widgets.refreshNow"), tint = if (remote.value?.refresh != null) GX.text1 else GX.text3)
            }
        }
        RemoteView(remote) { w ->
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                Preview(w)
                PrimaryButton(t("widgets.addToHome"), Modifier.fillMaxWidth(), icon = Icons.Outlined.AddToHomeScreen) {
                    if (!Widgets.pin(ctx, w.id)) ctx.toast(t("android.widgets.howTo"))
                }
                act.error?.let { ErrorText(it) }
                w.last_error?.let { Text("${t("widgets.refreshFailed")}: $it", style = mono(12.sp, color = GX.err)) }
                Group {
                    ListRow(t("widgets.agent"), subtitle = w.agent?.name ?: t("widgets.agentGone"), leading = { w.agent?.let { AgentAvatar(it.id, it.name ?: "", 28.dp) } })
                    w.session_id?.let { sid -> Hairline(14.dp); ListRow(t("widgets.openChat"), onClick = { nav.push(Route.Conversation(sid)) }) }
                }
                val r = w.refresh
                if (r != null) Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    SectionLabel(t("widgets.refresh"))
                    Group {
                        androidx.compose.foundation.layout.Box {
                            ListRow(t("ios.widgets.every"), trailing = { Text(r.every_minutes?.let(::everyLabel) ?: t("widgets.paused"), style = sans(14.sp, color = GX.text2)) }, onClick = { everyMenu = true })
                            DropdownMenu(everyMenu, { everyMenu = false }) {
                                listOf(0, 1, 5, 15, 30, 60, 180, 360, 1440).forEach { m ->
                                    DropdownMenuItem({ Text(if (m == 0) t("widgets.paused") else everyLabel(m)) }, {
                                        everyMenu = false
                                        run { remote.value = app.api.setWidgetRefresh(w.id, if (m == 0) null else m) }
                                    })
                                }
                            }
                        }
                        Hairline(14.dp)
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(t("ios.widgets.command"), style = sans(12.sp, color = GX.text3))
                            Text(r.command, style = mono(12.5.sp, color = GX.text1))
                            r.computer?.let { Text("${t("ios.widgets.computer")}: ${it.name}", style = mono(11.5.sp, color = GX.text3)) }
                        }
                    }
                    Text(t("ios.widgets.refreshFooter"), style = sans(12.sp, color = GX.text3))
                }
                Group {
                    ListRow(t("ios.widgets.rename"), onClick = { renaming = true })
                    Hairline(14.dp)
                    ListRow(t("ios.widgets.delete"), titleColor = GX.err, onClick = { deleting = true })
                }
            }
            if (renaming) {
                var name by remember { mutableStateOf(w.name) }
                AlertDialog({ renaming = false }, containerColor = GX.surface, title = { Text(t("ios.widgets.rename")) },
                    text = { Field(null, name, { name = it }) },
                    confirmButton = { TextButton({ renaming = false; run { remote.value = app.api.renameWidget(w.id, name.trim()); Widgets.reloadAll(ctx) } }) { Text(t("common.save")) } },
                    dismissButton = { TextButton({ renaming = false }) { Text(t("common.cancel")) } })
            }
            if (deleting) AlertDialog({ deleting = false }, containerColor = GX.surface, text = { Text(t("widgets.deleteConfirm", "name" to w.name)) },
                confirmButton = { TextButton({ deleting = false; run { app.api.deleteWidget(w.id); Widgets.reloadAll(ctx); nav.pop() } }) { Text(t("common.delete"), color = GX.err) } },
                dismissButton = { TextButton({ deleting = false }) { Text(t("common.cancel")) } })
        }
    }
}

