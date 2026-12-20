package io.genesisx.app.screens

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.CallMade
import androidx.compose.material.icons.outlined.Category
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.HourglassEmpty
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Psychology
import androidx.compose.material.icons.outlined.Send
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Approval
import io.genesisx.app.core.Block
import io.genesisx.app.core.ChatMessage
import io.genesisx.app.core.FileRef
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.L
import io.genesisx.app.core.LiveTool
import io.genesisx.app.core.Step
import io.genesisx.app.core.ToolResultPart
import io.genesisx.app.core.str
import io.genesisx.app.core.t
import io.genesisx.app.core.toolSummary
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.MarkdownText
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.SecondaryButton
import io.genesisx.app.ui.Tag
import io.genesisx.app.ui.Tone
import io.genesisx.app.ui.cachedFile
import io.genesisx.app.ui.decodeImage
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.openFile
import io.genesisx.app.ui.rememberAction
import io.genesisx.app.ui.runner
import io.genesisx.app.ui.sans
import io.genesisx.app.ui.toolIcon
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** What a person wrote: a light bubble on the right, with its pictures and files. */
@Composable
fun UserBubble(m: ChatMessage, pending: Boolean = false) {
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        m.blocks.filterIsInstance<Block.Image>().forEach { ImageBlock(it.data) }
        m.blocks.filterIsInstance<Block.File>().forEach { FileCard(it.file) }
        val text = m.blocks.mapNotNull { it.text }.joinToString("\n").trim()
        if (text.isNotEmpty()) Text(
            text, style = sans(16.sp, color = GX.onInk).copy(lineHeight = 23.sp),
            modifier = Modifier.widthIn(max = 320.dp).clip(RoundedCornerShape(22.dp)).background(if (pending) GX.ink.copy(alpha = 0.6f) else GX.ink).padding(horizontal = 16.dp, vertical = 11.dp),
        )
        if (pending) Text(t("chat.queued"), style = mono(11.sp, color = GX.text3))
    }
}

@Composable
fun ImageBlock(b64: String, modifier: Modifier = Modifier) {
    val bmp = remember(b64) { decodeImage(b64)?.asImageBitmap() } ?: return
    Image(bmp, null, modifier.widthIn(max = 260.dp).heightIn(max = 260.dp).clip(RoundedCornerShape(14.dp)), contentScale = ContentScale.Fit)
}

/** A file in a message or sent by the agent: tap to download and open it. */
@Composable
fun FileCard(f: FileRef, vm: String? = null) {
    val app = LocalApp.current
    val ctx = LocalContext.current
    val act = rememberAction()
    val run = act.runner()
    Row(
        Modifier.widthIn(max = 340.dp).clip(RoundedCornerShape(14.dp)).border(1.dp, GX.borderStrong, RoundedCornerShape(14.dp))
            .clickable { run { ctx.openFile(cachedFile(ctx, app.api, f), f.media_type) } }.padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Icon(Icons.Outlined.Description, null, tint = GX.text2, modifier = Modifier.size(20.dp))
        Column(Modifier.weight(1f, false)) {
            Text(f.name, style = sans(14.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(listOfNotNull(Fmt.bytes(f.size), f.path?.let { t("chat.fileOn", "computer" to (f.computer ?: vm ?: ""), "path" to it) }).joinToString(" · "),
                style = mono(11.sp, color = GX.text3), maxLines = 1, overflow = TextOverflow.Ellipsis)
            act.error?.let { Text(it, style = sans(12.sp, color = GX.err)) }
        }
        if (act.busy) CircularProgressIndicator(Modifier.size(16.dp), color = GX.text3, strokeWidth = 2.dp)
    }
}

/** One tool call: its icon, name, computer, what it did and how it ended. Tap to see the input and the result. */
@Composable
fun ToolCard(id: String, name: String, input: JsonObject, result: Pair<List<ToolResultPart>, Boolean>?, live: LiveTool?, approval: Approval?, onDecide: (suspend (Boolean) -> Unit)?) {
    var open by remember { mutableStateOf(false) }
    val done = result != null || live?.result != null
    val failed = result?.second ?: live?.result?.isError ?: false
    val waiting = approval?.status == "pending" && !done
    val shape = RoundedCornerShape(16.dp)
    if (waiting && approval != null) return ApprovalInline(approval, onDecide)
    Column(Modifier.fillMaxWidth().clip(shape).border(1.dp, GX.border, shape).clickable { open = !open }.animateContentSize()) {
        Row(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Icon(toolIcon(name), null, tint = GX.text2, modifier = Modifier.size(18.dp))
            Text(name, style = mono(14.sp, color = GX.text1))
            live?.vm?.let { Tag(it) }
            Text(toolSummary(name, input), style = mono(13.sp, color = GX.text3), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            live?.result?.durationMs?.let { Text(Fmt.duration(it), style = mono(12.sp, color = GX.text3)) }
            when {
                !done -> CircularProgressIndicator(Modifier.size(14.dp), color = GX.text3, strokeWidth = 2.dp)
                failed -> Icon(Icons.Outlined.Close, null, tint = GX.err, modifier = Modifier.size(16.dp))
                else -> Icon(Icons.Outlined.Check, null, tint = GX.ok, modifier = Modifier.size(16.dp))
            }
        }
        if (open) {
            Column(Modifier.fillMaxWidth().background(GX.terminal).padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(io.genesisx.app.core.GXJson.encodeToString(JsonObject.serializer(), input).take(4000), style = mono(12.sp, color = GX.text2), modifier = Modifier.horizontalScroll(rememberScrollState()))
                val text = result?.first?.mapNotNull { it.text }?.joinToString("\n") ?: live?.result?.text
                if (!text.isNullOrEmpty()) Text(text.take(8000), style = mono(12.sp, color = if (failed) GX.err else GX.text1))
                result?.first?.filter { it.type == "image" && it.data != null }?.forEach { ImageBlock(it.data!!) }
                live?.result?.images?.forEach { ImageBlock(it.data) }
                (result?.first?.mapNotNull { it.file } ?: live?.result?.files ?: emptyList()).forEach { FileCard(it, live?.vm) }
            }
        }
    }
}

/** A call waiting for a person's yes or no, in the chat (design 10-conversation). */
@Composable
fun ApprovalInline(a: Approval, onDecide: (suspend (Boolean) -> Unit)?) {
    val act = rememberAction()
    val run = act.runner()
    val shape = RoundedCornerShape(18.dp)
    Column(Modifier.fillMaxWidth().clip(shape).border(1.dp, GX.warn.copy(alpha = 0.7f), shape)) {
        Row(Modifier.fillMaxWidth().background(GX.warn.copy(alpha = 0.08f)).padding(horizontal = 14.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Icon(toolIcon(a.tool), null, tint = GX.text2, modifier = Modifier.size(18.dp))
            Text(a.tool, style = mono(14.sp, color = GX.text1))
            Tag(t("approval.needs"), Tone.Warn)
            Box(Modifier.weight(1f))
            Icon(Icons.Outlined.HourglassEmpty, null, tint = GX.warn, modifier = Modifier.size(18.dp))
        }
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            val fields = a.input.entries.take(6)
            fields.forEach { (k, v) ->
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(k, style = mono(13.sp, color = GX.text3), modifier = Modifier.width(76.dp), maxLines = 1)
                    val s = (v as? JsonPrimitive)?.content ?: v.toString()
                    Text(if (s.length > 160) L.t("android.chars", "n" to Fmt.number(s.length.toLong())) else s, style = mono(13.sp, color = GX.text1), maxLines = 3, overflow = TextOverflow.Ellipsis)
                }
            }
            act.error?.let { Text(it, style = sans(13.sp, color = GX.err)) }
        }
        androidx.compose.material3.HorizontalDivider(color = GX.border)
        Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(t("ios.approvals.deniedIn", "when" to Fmt.until(a.expires_at)), style = mono(12.sp, color = GX.text3), modifier = Modifier.weight(1f))
            when {
                a.asksPerson -> Text(t("ios.human.inPanel"), style = sans(12.sp, color = GX.text3))
                a.can_decide && onDecide != null -> {
                    SecondaryButton(t("approval.deny"), enabled = !act.busy) { run { onDecide(false) } }
                    PrimaryButton(t("approval.approve"), busy = act.busy) { run { onDecide(true) } }
                }
                else -> Text(t("approval.waitManager"), style = sans(12.sp, color = GX.text3))
            }
        }
    }
}

/** A run of thinking and tool calls, folded into one line until opened (ios StepsGroup). */
@Composable
fun StepsGroup(
    steps: List<Step>, active: Boolean, results: Map<String, Pair<List<ToolResultPart>, Boolean>>, live: Map<String, LiveTool>,
    approvals: Map<String, Approval>, onDecide: suspend (Approval, Boolean) -> Unit,
) {
    val tools = steps.filterIsInstance<Step.Tool>()
    val failed = tools.count { results[it.id]?.second ?: live[it.id]?.result?.isError ?: false }
    val waiting = tools.any { approvals[it.id]?.status == "pending" && results[it.id] == null && live[it.id]?.result == null }
    var open by remember { mutableStateOf<Boolean?>(null) }
    val expanded = open ?: (active || waiting)
    val reads = setOf("read_file", "glob", "grep"); val edits = setOf("write_file", "edit_file")
    val commands = tools.count { it.name == "bash" }
    val read = tools.count { it.name in reads }
    val edited = tools.count { it.name in edits }
    val planned = tools.count { it.name == "update_plan" }
    val other = tools.size - commands - read - edited - planned
    val thought = steps.any { it is Step.Thinking }
    val thinkingNow = active && steps.lastOrNull() is Step.Thinking
    val line = listOfNotNull(
        if (thought) t(if (thinkingNow) "chat.steps.thinking" else "chat.steps.thought") else null,
        if (planned > 0) t("chat.steps.planned") else null,
        if (commands > 0) L.n("chat.steps.commands", commands.toLong()) else null,
        if (read > 0) L.n("chat.steps.read", read.toLong()) else null,
        if (edited > 0) L.n("chat.steps.edited", edited.toLong()) else null,
        if (other > 0) L.n("chat.steps.tools", other.toLong()) else null,
    ).joinToString(", ").replaceFirstChar { it.uppercase() }
    val ms = tools.sumOf { live[it.id]?.result?.durationMs ?: 0L }
    Column(Modifier.fillMaxWidth().animateContentSize(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(Modifier.fillMaxWidth().clickable { open = !expanded }.padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(if (expanded) Icons.Outlined.KeyboardArrowDown else Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = GX.text3, modifier = Modifier.size(16.dp))
            Text(line, style = sans(14.sp, color = GX.text2), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, false))
            if (waiting) Tag(t("approval.needs"), Tone.Warn)
            if (failed > 0) Text(t("chat.steps.failed", "n" to failed), style = mono(11.sp, color = GX.err))
            Box(Modifier.weight(1f))
            if (active) CircularProgressIndicator(Modifier.size(12.dp), color = GX.text3, strokeWidth = 1.5.dp)
            else if (ms > 0) Text(Fmt.duration(ms), style = mono(12.sp, color = GX.text3))
        }
        if (expanded) Row(Modifier.height(IntrinsicSize.Min)) {
            Box(Modifier.width(1.dp).fillMaxHeight().background(GX.border))
            Column(Modifier.padding(start = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                steps.forEach { s ->
                    when (s) {
                        is Step.Thinking -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Icon(Icons.Outlined.Psychology, null, tint = GX.text3, modifier = Modifier.size(16.dp))
                            Text(s.text.trim(), style = sans(13.5.sp, color = GX.text3).copy(lineHeight = 19.sp), maxLines = if (active && s == steps.last()) Int.MAX_VALUE else 12, overflow = TextOverflow.Ellipsis)
                        }
                        is Step.Text -> MarkdownText(s.text, size = 14.5f)
                        is Step.Tool -> ToolCard(s.id, s.name, s.input, results[s.id], live[s.id], approvals[s.id]) { ok -> approvals[s.id]?.let { onDecide(it, ok) } }
                    }
                }
            }
        }
    }
}

/** An `artifact` call: the card that opens what it made. */
@Composable
fun ArtifactCard(title: String, kind: String, running: Boolean, open: (() -> Unit)?) {
    val shape = RoundedCornerShape(16.dp)
    Row(Modifier.fillMaxWidth().clip(shape).border(1.dp, GX.borderStrong, shape).then(if (open != null) Modifier.clickable(onClick = open) else Modifier).padding(14.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Icon(Icons.Outlined.Category, null, tint = GX.text2, modifier = Modifier.size(22.dp))
        Column(Modifier.weight(1f)) {
            Text(title.ifEmpty { t("common.untitled") }, style = sans(15.sp, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(kind, style = mono(12.sp, color = GX.text3))
        }
        if (running) CircularProgressIndicator(Modifier.size(16.dp), color = GX.text3, strokeWidth = 2.dp)
        else if (open != null) Icon(Icons.AutoMirrored.Outlined.CallMade, null, tint = GX.text3, modifier = Modifier.size(16.dp))
    }
}

/** A `message` call to another agent or another session. */
@Composable
fun MessageCallCard(input: JsonObject, open: (() -> Unit)?) {
    val shape = RoundedCornerShape(16.dp)
    Column(Modifier.fillMaxWidth().clip(shape).border(1.dp, GX.border, shape).then(if (open != null) Modifier.clickable(onClick = open) else Modifier).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(Icons.Outlined.Send, null, tint = GX.text3, modifier = Modifier.size(15.dp))
            Text(input.str("to") ?: "", style = mono(13.sp, color = GX.text1), modifier = Modifier.weight(1f))
            Text(t("chat.messageSent"), style = mono(11.sp, color = GX.text3))
        }
        input.str("text")?.let { Text(it, style = sans(14.sp, color = GX.text2), maxLines = 6, overflow = TextOverflow.Ellipsis) }
    }
}

/** A message another agent wrote into this conversation. */
@Composable
fun FromAgentRow(from: String, text: String) {
    val app = LocalApp.current
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        AgentAvatar(app.agentIds[from] ?: "", from, 26.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(from, style = mono(12.sp, color = GX.text3))
            MarkdownText(text, size = 15f)
        }
    }
}

@Composable
fun NoteRow(text: String, trailing: String? = null) {
    Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, style = mono(12.sp, color = GX.text3), modifier = Modifier.weight(1f))
        trailing?.let { Text(it, style = mono(11.sp, color = GX.text3)) }
    }
}
