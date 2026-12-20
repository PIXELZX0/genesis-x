package io.genesisx.app.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.CallMade
import androidx.compose.material.icons.outlined.VerifiedUser
import androidx.compose.material3.Icon
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.TabRowDefaults
import androidx.compose.material3.TabRowDefaults.tabIndicatorOffset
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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Approval
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.L
import io.genesisx.app.core.t
import io.genesisx.app.core.toolSummary
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.LargeHeader
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SecondaryButton
import io.genesisx.app.ui.Tag
import io.genesisx.app.ui.Tone
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans
import io.genesisx.app.ui.toolIcon

suspend fun decide(app: io.genesisx.app.core.AppModel, a: Approval, approve: Boolean, note: String? = null) {
    app.api.post<kotlinx.serialization.json.JsonElement>("/api/approvals/${a.id}", mapOf("approve" to approve, "note" to note))
    app.refreshApprovalCount()
    io.genesisx.app.widgets.Widgets.reloadAll(app.api.let { io.genesisx.app.ui.toastContext } ?: return)
}

fun decision(a: Approval) = when (a.status) {
    "approved" -> t("approval.approved", "by" to (a.decided_by ?: "—"))
    "denied" -> t("approval.denied", "by" to (a.decided_by ?: "—"))
    else -> t("approval.expired")
}

/** Tool calls waiting for the person, and those decided (design 07-approvals). */
@Composable
fun ApprovalsScreen() {
    val app = LocalApp.current
    val org = app.org ?: return
    var decided by remember { mutableStateOf(false) }
    val r = rememberRemote(org.id, decided) {
        app.api.get<List<Approval>>("/api/orgs/${org.id}/approvals", mapOf("status" to if (decided) "decided" else null))
    }
    LaunchedEffect(Unit) { app.reloadCharacters() }
    Column {
        LargeHeader(t("approvals.title"))
        TabRow(if (decided) 1 else 0, containerColor = GX.bg, contentColor = GX.text1, indicator = { pos ->
            TabRowDefaults.PrimaryIndicator(Modifier.tabIndicatorOffset(pos[if (decided) 1 else 0]), color = GX.ink)
        }, divider = { androidx.compose.material3.HorizontalDivider(color = GX.border) }) {
            Tab(!decided, { decided = false }, text = { Text(if (app.pendingApprovals > 0) "${t("approvals.pending")} · ${app.pendingApprovals}" else t("approvals.pending"), style = sans(15.sp)) })
            Tab(decided, { decided = true }, text = { Text(t("approvals.decided"), style = sans(15.sp)) })
        }
        RemoteView(r) { list ->
            LazyColumn(Modifier.fillMaxWidth(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                if (list.isEmpty()) item { EmptyState(if (decided) t("approvals.noneDecided") else t("approvals.none"), icon = Icons.Outlined.VerifiedUser) }
                items(list, key = { it.id }) { a -> ApprovalCard(a, decided) { r.reload() } }
                if (list.isNotEmpty()) item { Text(t("approvals.who"), style = sans(13.sp, color = GX.text3)) }
            }
        }
    }
}

@Composable
fun ApprovalCard(a: Approval, decided: Boolean, changed: () -> Unit) {
    val app = LocalApp.current
    val nav = LocalNav.current
    val act = rememberAction()
    val run = act.runner()
    val shape = RoundedCornerShape(18.dp)
    Column(Modifier.fillMaxWidth().clip(shape).border(1.dp, if (decided) GX.border else GX.warn.copy(alpha = 0.6f), shape)) {
        Row(Modifier.fillMaxWidth().background(GX.surface).padding(horizontal = 14.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Icon(toolIcon(a.tool), null, tint = GX.text2, modifier = Modifier.size(18.dp))
            Text(a.tool, style = mono(15.sp, color = GX.text1), modifier = Modifier.weight(1f))
            if (decided) Tag(decision(a), if (a.status == "approved") Tone.Ok else if (a.status == "denied") Tone.Err else Tone.Warn)
            else Text(t("ios.approvals.deniedIn", "when" to Fmt.until(a.expires_at)), style = mono(12.sp, color = GX.warn))
        }
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(toolSummary(a.tool, a.input).ifEmpty { a.input.toString() }, style = mono(14.sp, color = GX.text1))
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AgentAvatar(a.agent.id, a.agent.name, 20.dp)
                Text("${a.agent.name} · ${a.rule}", style = mono(12.sp, color = GX.text3))
            }
            Text(listOfNotNull(a.session.title.ifEmpty { t("chat.new") }, L.tr("trigger", a.session.kind), a.session.started_by, Fmt.ago(if (decided) a.decided_at else a.created_at)).joinToString(" · "),
                style = sans(12.sp, color = GX.text3))
            a.note?.let { Text(it, style = sans(13.sp, color = GX.text2)) }
            act.error?.let { Text(it, style = sans(13.sp, color = GX.err)) }
        }
        androidx.compose.material3.HorizontalDivider(color = GX.border)
        Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.weight(1f).clickable { nav.push(Route.Conversation(a.session.id)) }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Icon(Icons.AutoMirrored.Outlined.CallMade, null, tint = GX.text2, modifier = Modifier.size(16.dp))
                Text(t("ios.approvals.openChat"), style = sans(15.sp, color = GX.text2))
            }
            if (!decided) when {
                a.asksPerson -> Text(t("ios.human.inPanel"), style = sans(12.sp, color = GX.text3))
                a.can_decide -> {
                    SecondaryButton(t("approval.deny"), enabled = !act.busy) { run { decide(app, a, false); changed() } }
                    PrimaryButton(t("approval.approve"), busy = act.busy) { run { decide(app, a, true); changed() } }
                }
                else -> Text(t("approval.waitManager"), style = sans(12.sp, color = GX.text3))
            }
        }
    }
}
