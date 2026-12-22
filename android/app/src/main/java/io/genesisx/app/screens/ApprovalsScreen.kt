package io.genesisx.app.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.VerifiedUser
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Approval
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.Reply
import io.genesisx.app.core.t
import io.genesisx.app.core.toolSummary
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.Card
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.LargeHeader
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.Tag
import io.genesisx.app.ui.Tone
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.sans

suspend fun decide(app: io.genesisx.app.core.AppModel, a: Approval, reply: Reply) {
    if (reply is Reply.Answers) app.api.post<kotlinx.serialization.json.JsonElement>("/api/approvals/${a.id}/answer", mapOf("answers" to reply.drafts.map { it.body() }))
    else app.api.post<kotlinx.serialization.json.JsonElement>("/api/approvals/${a.id}", mapOf("approve" to (reply == Reply.Approve)))
    app.refreshApprovalCount()
    app.reloadWidgets()
}

fun decision(a: Approval) = when (a.status) {
    "approved" -> if (a.isQuestion) t("human.question.answered", "by" to (a.decided_by ?: "—")) else t("approval.approved", "by" to (a.decided_by ?: "—"))
    "denied" -> if (a.isQuestion) t("human.question.skipped", "by" to (a.decided_by ?: "—")) else t("approval.denied", "by" to (a.decided_by ?: "—"))
    else -> t(if (a.isQuestion) "human.expired" else "approval.expired")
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
        LargeHeader(t("approvals.title"), t("approvals.subtitle"))
        TabRow(if (decided) 1 else 0, containerColor = GX.bg, contentColor = GX.text1, indicator = { pos ->
            TabRowDefaults.PrimaryIndicator(Modifier.tabIndicatorOffset(pos[if (decided) 1 else 0]), color = GX.ink)
        }, divider = { androidx.compose.material3.HorizontalDivider(color = GX.border) }) {
            Tab(!decided, { decided = false }, text = { Text(if (app.pendingApprovals > 0) "${t("approvals.pending")} · ${app.pendingApprovals}" else t("approvals.pending"), style = sans(15.sp)) })
            Tab(decided, { decided = true }, text = { Text(t("approvals.decided"), style = sans(15.sp)) })
        }
        RemoteView(r) { list ->
            LazyColumn(Modifier.fillMaxWidth(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                if (list.isEmpty()) item { EmptyState(if (decided) t("approvals.noneDecided") else t("approvals.none"), icon = Icons.Outlined.VerifiedUser) }
                items(list, key = { it.id }) { a -> if (decided) DecidedRow(a) else ApprovalCard(a) { reply -> decide(app, a, reply); r.fetch(app::check) } }
                if (list.isNotEmpty()) item { Text(t("approvals.who"), style = sans(13.sp, color = GX.text3)) }
            }
        }
    }
}

/** A call someone decided: what it was, by whom, and the way to its chat. */
@Composable
private fun DecidedRow(a: Approval) {
    val nav = LocalNav.current
    Card(onClick = { nav.push(Route.Conversation(a.session.id)) }) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            AgentAvatar(a.agent.id, a.agent.name, 34.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("${a.agent.name} · ${a.tool}", style = sans(15.sp, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(toolSummary(a.tool, a.input).ifEmpty { a.input.toString() }, style = mono(12.5.sp), maxLines = 2, overflow = TextOverflow.Ellipsis)
                a.note?.let { Text(it, style = sans(13.sp, color = GX.text2)) }
            }
            Text(Fmt.ago(a.decided_at), style = sans(12.5.sp, color = GX.text3))
        }
        Row(Modifier.padding(start = 46.dp, top = 8.dp)) { Tag(decision(a), if (a.status == "approved") Tone.Ok else if (a.status == "denied") Tone.Err else Tone.Warn) }
    }
}
