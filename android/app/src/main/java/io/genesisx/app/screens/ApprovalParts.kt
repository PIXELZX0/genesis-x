package io.genesisx.app.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Approval
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.L
import io.genesisx.app.core.Reply
import io.genesisx.app.core.callFields
import io.genesisx.app.core.str
import io.genesisx.app.core.t
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SecondaryButton
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans
import kotlinx.serialization.json.JsonObject

/** What the agent wants, as the question the person answers. */
fun approvalQuestion(a: Approval): String {
    val tool = a.tool.removePrefix("mcp__")
    val asked = L.tr("approval.ask", a.tool)
    return when {
        a.asksPerson || a.isQuestion -> L.tr("human.needs", a.kind ?: "")
        asked != a.tool -> asked
        else -> t("approval.ask", "tool" to tool)
    }
}

/** Everything a call would do, none of it cut off: people approve only what they can read. Long ones scroll in place. */
@Composable
fun CallPreview(tool: String, input: JsonObject) {
    val shape = RoundedCornerShape(12.dp)
    val code = when (tool) { "bash" -> input.str("command"); "script" -> input.str("code"); else -> null }
    val fields = if (code == null) callFields(input) else emptyList()
    if (code == null && fields.isEmpty()) return
    SelectionContainer {
        Column(Modifier.fillMaxWidth().clip(shape).background(GX.bg).border(1.dp, GX.border, shape).heightIn(max = 280.dp).verticalScroll(rememberScrollState())) {
            if (code != null) Text(code, style = mono(13.5.sp, color = GX.text1).copy(lineHeight = 20.sp), modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp))
            fields.forEachIndexed { i, (k, v) ->
                if (i > 0) Hairline()
                val name = L.tr("approval.field", k)
                // Read as one: "To, minseo@example.com".
                val row = Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}.padding(horizontal = 14.dp, vertical = 10.dp)
                if (v.length > 60 || '\n' in v) Column(row, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(name, style = sans(13.sp, color = GX.text3))
                    Text(v, style = sans(14.5.sp).copy(lineHeight = 21.sp))
                } else Row(row, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(name, style = sans(13.sp, color = GX.text3), modifier = Modifier.alignByBaseline())
                    Text(v, style = sans(14.5.sp), modifier = Modifier.weight(1f).alignByBaseline())
                }
            }
        }
    }
}

/**
 * One thing an agent waits for: what it asks, all of what it would do, and the answer (design 07-approvals).
 * Deny and approve are the same size, so neither is pressed for being bigger. In the chat (`inChat`) the
 * agent and the conversation are already around it.
 */
@Composable
fun ApprovalCard(a: Approval, inChat: Boolean = false, onDecide: (suspend (Reply) -> Unit)?) {
    val nav = LocalNav.current
    val view = LocalView.current
    val act = rememberAction()
    val run = act.runner()
    val shape = RoundedCornerShape(20.dp)
    val asked = t("time.ago", "t" to Fmt.ago(a.created_at))
    // With large text the time goes under the question, which then has the whole width.
    val large = LocalDensity.current.fontScale > 1.3f
    fun answer(reply: Reply) = run {
        onDecide!!(reply)
        val said = when {
            reply is Reply.Answers -> "human.question.sent"
            a.isQuestion -> null
            reply == Reply.Approve -> "approval.saidYes"
            else -> "approval.saidNo"
        }
        @Suppress("DEPRECATION")
        if (said != null) view.announceForAccessibility(t(said, "agent" to a.agent.name))
    }
    Column(Modifier.fillMaxWidth().clip(shape).background(GX.surface).border(1.dp, if (inChat) GX.warn.copy(alpha = 0.7f) else GX.borderStrong, shape).padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            if (!inChat) AgentAvatar(a.agent.id, a.agent.name, 42.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                Text(approvalQuestion(a), style = sans(17.sp, FontWeight.SemiBold), modifier = Modifier.semantics { heading() })
                if (!inChat) Text(
                    "${a.agent.name} · ${a.session.title.ifEmpty { t("chat.new") }}", style = sans(13.5.sp, color = GX.text2), maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.clickable(role = Role.Button, onClickLabel = t("ios.approvals.openChat")) { nav.push(Route.Conversation(a.session.id)) }.padding(vertical = 2.dp),
                )
                if (large) Text(asked, style = sans(12.5.sp, color = GX.text3))
            }
            if (!large) Text(asked, style = sans(12.5.sp, color = GX.text3))
        }
        val answers = a.isQuestion && a.can_decide && onDecide != null
        when {
            answers -> QuestionForm(a, act.busy, act.error) { answer(it) }
            a.isQuestion -> a.questions.forEach { Text(it.question, style = sans(15.sp)) }
            a.asksPerson -> a.input.str("reason")?.takeIf { it.isNotEmpty() }?.let { Text(it, style = sans(15.sp)) }
            else -> CallPreview(a.tool, a.input)
        }
        if (answers) return@Column
        Text(if (a.isQuestion) t("human.question.until", "when" to Fmt.until(a.expires_at)) else t("approval.rule", "rule" to a.rule, "when" to Fmt.until(a.expires_at)), style = sans(12.5.sp, color = GX.text3))
        act.error?.let { ErrorText(it) }
        when {
            a.asksPerson -> Text(t("ios.human.inPanel"), style = sans(13.5.sp, color = GX.text2))
            a.can_decide && onDecide != null -> Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                SecondaryButton(t("approval.deny"), Modifier.weight(1f), enabled = !act.busy) { answer(Reply.Deny) }
                PrimaryButton(t("approval.approve"), Modifier.weight(1f), busy = act.busy) { answer(Reply.Approve) }
            }
            else -> Text(t("approval.waitManager"), style = sans(13.5.sp, color = GX.text2))
        }
    }
}
