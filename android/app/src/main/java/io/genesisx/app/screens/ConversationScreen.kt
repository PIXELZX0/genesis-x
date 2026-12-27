package io.genesisx.app.screens

import android.graphics.Bitmap
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.CallSplit
import androidx.compose.material.icons.outlined.AddComment
import androidx.compose.material.icons.outlined.AttachFile
import androidx.compose.material.icons.outlined.Bolt
import androidx.compose.material.icons.outlined.CameraAlt
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.HourglassEmpty
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.StopCircle
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.produceState
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.ConversationState
import io.genesisx.app.core.FileLimits
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.ImageData
import io.genesisx.app.core.Images
import io.genesisx.app.core.L
import io.genesisx.app.core.SessionDetail
import io.genesisx.app.core.SteerItem
import io.genesisx.app.core.ThreadPage
import io.genesisx.app.core.ThreadSession
import io.genesisx.app.core.TranscriptItem
import io.genesisx.app.core.Uploaded
import io.genesisx.app.core.str
import io.genesisx.app.core.t
import io.genesisx.app.ui.JumpToBottom
import io.genesisx.app.ui.AgentAvatar
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.MarkdownText
import io.genesisx.app.ui.MessageBox
import io.genesisx.app.ui.MessageText
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SecondaryButton
import io.genesisx.app.ui.SendButton
import io.genesisx.app.ui.StopButton
import io.genesisx.app.ui.TopBar
import io.genesisx.app.ui.copy
import io.genesisx.app.ui.decodeImage
import io.genesisx.app.ui.expandable
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.sans
import io.genesisx.app.ui.toast
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A conversation with an agent (design 10-conversation). A person's chat reads as one conversation: earlier sessions above, the latest to write in. */
@Composable
fun ConversationScreen(sessionId: String) {
    val app = LocalApp.current
    val nav = LocalNav.current
    var id by remember { mutableStateOf(sessionId) }
    val model = remember(id) { ConversationModel(id, app) }
    var thread by remember { mutableStateOf<List<ThreadSession>>(emptyList()) }
    var threadMore by remember { mutableStateOf(false) }
    var loadingEarlier by remember { mutableStateOf(false) }
    var replyTo by remember { mutableStateOf<Pair<Long, String>?>(null) }
    var draft by rememberSaveable(id) { mutableStateOf("") }
    val scope = rememberCoroutineScope()

    LaunchedEffect(model) {
        model.reload()
        val d = model.detail
        if (d != null && d.threaded) {
            if (thread.lastOrNull()?.id != model.id) {
                val (all, more) = loadThread(app, d.agent.id, model.id)
                thread = all; threadMore = more
            }
            // Opened at an earlier session: the conversation goes on in its latest one.
            val last = thread.lastOrNull()
            if (last != null && last.id != model.id && thread.any { it.id == model.id }) { id = last.id; return@LaunchedEffect }
        }
        model.follow()
    }

    val voice by produceState(false, app.org?.id) { value = hasVoice(app) }
    DisposableEffect(Unit) { onDispose { Speaker.stop() } }

    val d = model.detail
    Column(Modifier.fillMaxSize().background(GX.bg).imePadding()) {
        TopBar(
            title = d?.agent?.name ?: "",
            subtitle = d?.title,
            status = model.state.status,
            leading = d?.let { { AgentAvatar(it.agent.id, it.agent.name, 30.dp, working = model.state.busy) } },
        ) {
            var menu by remember { mutableStateOf(false) }
            if (model.state.busy && (d?.parent != null || d?.channel != null)) {
                IconButton({ scope.launch { runCatching { model.cancel() }.onFailure(app::check) } }) { Icon(Icons.Outlined.StopCircle, t("vm.stop"), tint = GX.text1) }
            }
            if (d?.threaded == true) IconButton({
                scope.launch {
                    runCatching { model.send("/new", emptyList(), emptyList(), false) }.onSuccess { next -> next?.let { id = it } }.onFailure(app::check)
                }
            }) { Icon(Icons.Outlined.AddComment, t("chat.new"), tint = GX.text1) }
            Box {
                IconButton({ menu = true }) { Icon(Icons.Outlined.MoreVert, t("common.more"), tint = GX.text1) }
                DropdownMenu(menu, { menu = false }) {
                    d?.agent?.id?.let { aid -> DropdownMenuItem({ Text(t("android.chat.openAgent")) }, { menu = false; nav.push(Route.Agent(aid)) }) }
                    if (model.state.busy) DropdownMenuItem({ Text(t("vm.stop")) }, { menu = false; scope.launch { runCatching { model.cancel() }.onFailure(app::check) } })
                }
            }
        }
        when {
            d != null -> {
                val earlier = if (d.threaded) thread.filter { it.id != model.id } else emptyList()
                CompositionLocalProvider(LocalVoice provides voice) { Transcript(model, d, earlier, threadMore, loadingEarlier, Modifier.weight(1f),
                    onEarlier = {
                        val first = thread.firstOrNull() ?: return@Transcript
                        scope.launch {
                            loadingEarlier = true
                            runCatching { app.api.get<ThreadPage>("/api/agents/${d.agent.id}/thread", mapOf("limit" to "10", "before" to first.id)) }
                                .onSuccess { thread = it.sessions + thread; threadMore = it.has_more }
                            loadingEarlier = false
                        }
                    },
                    onReply = { replyTo = it },
                    onFork = { nav.push(Route.Conversation(it)) },
                    onStart = { draft = it }) }
                if (d.parent == null && d.channel == null) Composer(model, d.agent.name, draft, { draft = it }, replyTo, { replyTo = null }) { next ->
                    if (d.threaded) id = next else nav.push(Route.Conversation(next))
                }
            }
            model.loadError != null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { ErrorText(model.loadError!!, Modifier.padding(24.dp)) }
            else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = GX.text3, strokeWidth = 2.dp, modifier = Modifier.size(22.dp)) }
        }
    }
    model.openArtifact?.let { aid ->
        LaunchedEffect(aid) { model.openArtifact = null; model.artifacts.values.firstOrNull { it.id == aid }?.let { nav.push(Route.Artifact(it.id, null)) } }
    }
}

/** The conversation's latest sessions, with earlier pages until `target` is in them. */
private suspend fun loadThread(app: AppModel, agent: String, target: String): Pair<List<ThreadSession>, Boolean> = try {
    var page: ThreadPage = app.api.get("/api/agents/$agent/thread", mapOf("limit" to "10"))
    var all = page.sessions
    var pages = 0
    while (page.has_more && all.none { it.id == target } && pages < 20) {
        val first = all.firstOrNull() ?: break
        page = app.api.get("/api/agents/$agent/thread", mapOf("limit" to "10", "before" to first.id))
        all = page.sessions + all
        pages++
    }
    all to page.has_more
} catch (e: CancellationException) { throw e } catch (_: Exception) { emptyList<ThreadSession>() to false }

@Composable
private fun Transcript(
    model: ConversationModel, d: SessionDetail, earlier: List<ThreadSession>, threadMore: Boolean, loadingEarlier: Boolean, modifier: Modifier,
    onEarlier: () -> Unit, onReply: (Pair<Long, String>) -> Unit, onFork: (String) -> Unit, onStart: (String) -> Unit,
) {
    val nav = LocalNav.current
    val s = model.state
    val items = remember(s, d) { s.transcript(actions = d.parent == null, after = if (d.threaded) d.forked_from?.copied_through else null) }
    val list = rememberLazyListState()
    val atBottom by remember { derivedStateOf { val info = list.layoutInfo; (info.visibleItemsInfo.lastOrNull()?.index ?: 0) >= info.totalItemsCount - 2 } }
    val tail = items.size + s.streaming.length / 40 + s.inbox.size + (if (s.busy) 1 else 0)
    var first by remember(model) { mutableStateOf(true) }
    LaunchedEffect(tail, earlier.size) {
        if (first || atBottom) list.scrollToItem((list.layoutInfo.totalItemsCount - 1).coerceAtLeast(0))
        first = false
    }
    Box(modifier.fillMaxWidth()) {
        LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            if (d.threaded && threadMore) item("earlier") {
                Box(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onEarlier).heightIn(min = 48.dp).padding(8.dp), contentAlignment = Alignment.Center) {
                    if (loadingEarlier) CircularProgressIndicator(Modifier.size(16.dp), color = GX.text3, strokeWidth = 2.dp)
                    else Text(t("rooms.older"), style = sans(13.sp, color = GX.text2))
                }
            }
            earlier.forEachIndexed { i, e -> item("session-${e.id}") { EarlierSession(e.id, i == 0 && !threadMore, d.agent.name, onReply, onFork) } }
            d.parent?.let { p ->
                item("parent") { Banner(t("chat.subagentOf", "agent" to p.agent, "title" to p.title.ifEmpty { t("chat.new") })) { nav.push(Route.Conversation(p.id)) } }
            }
            item("start-${model.id}") { SessionStart(earlier.isEmpty() && !threadMore, d) }
            if (s.messages.isEmpty() && earlier.isEmpty()) item("empty") {
                Column(Modifier.fillMaxWidth().padding(vertical = 32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    AgentAvatar(d.agent.id, d.agent.name, 72.dp)
                    Text(t("chat.sendToStart", "name" to d.agent.name), style = sans(15.sp, color = GX.text2), textAlign = TextAlign.Center)
                    // A suggestion fills the box below; the person sends it, or changes it first.
                    if (d.parent == null && d.channel == null) listOf("chat.starter.1", "chat.starter.2", "chat.starter.3").forEach { k ->
                        val said = L.t(k)
                        SecondaryButton(said) { onStart(said) }
                    }
                }
            }
            items(items, key = { "${model.id}-${it.key}" }) { TranscriptRow(model, s, it, d.agent.name, onReply, onFork) }
            items(s.inbox, key = { "q${it.id}" }) { Queued(it, model) }
            item("status") {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (s.status == "waiting") Text(t("chat.waiting"), style = sans(14.sp, FontWeight.Medium, GX.warn))
                    if (s.fallback != null && s.busy) Text(t("chat.fallback", "model" to s.fallback), style = mono(12.sp, color = GX.warn))
                    if (s.busy && s.streaming.isEmpty() && items.none { it is TranscriptItem.Steps && it.active }) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        CircularProgressIndicator(Modifier.size(12.dp), color = GX.text3, strokeWidth = 1.5.dp)
                        Text(if (s.compacting) t("chat.compacting") else if (s.status == "queued") t("chat.queued") else t("chat.working"), style = mono(12.sp, color = GX.text3))
                    }
                    if (s.error != null && !s.busy) ErrorText(s.error)
                }
            }
        }
        JumpToBottom(list)
    }
}

/** An earlier session of the conversation, as it ended (or as it goes, while it runs). */
@Composable
private fun EarlierSession(id: String, first: Boolean, agentName: String, onReply: (Pair<Long, String>) -> Unit, onFork: (String) -> Unit) {
    val app = LocalApp.current
    val m = remember(id) { ConversationModel(id, app) }
    LaunchedEffect(m) {
        m.reload()
        while (m.state.busy) { delay(3000); m.reload() }
    }
    val d = m.detail ?: return Spacer(Modifier.size(40.dp))
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        SessionStart(first, d)
        m.state.transcript(actions = true, after = d.forked_from?.copied_through).forEach { TranscriptRow(m, m.state, it, agentName, onReply, onFork) }
        if (m.state.busy) Text(t("chat.working"), style = mono(12.sp, color = GX.text3))
    }
}

@Composable
private fun SessionStart(first: Boolean, d: SessionDetail) {
    val nav = LocalNav.current
    val f = d.forked_from
    when {
        f != null -> Banner("${t("chat.forkedFrom")} ${f.title ?: t("chat.new")} · ${Fmt.clock(d.created_at)}", if (f.id != null) t("chat.openOriginal") else null, f.id?.let { fid -> { nav.push(Route.Conversation(fid)) } })
        !first -> Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            Text("/new", style = sans(15.sp, color = GX.onInk), modifier = Modifier.clip(RoundedCornerShape(14.dp)).background(GX.ink).padding(horizontal = 14.dp, vertical = 10.dp))
        }
    }
}

@Composable
private fun Banner(text: String, trailing: String? = null, onClick: (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(GX.surface).then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier).padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(Icons.AutoMirrored.Outlined.CallSplit, null, tint = GX.text3, modifier = Modifier.size(14.dp))
        Text(text, style = sans(12.5.sp, color = GX.text2), maxLines = 2, modifier = Modifier.weight(1f))
        trailing?.let { Text(it, style = mono(11.sp, color = GX.text3)) }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TranscriptRow(model: ConversationModel, s: ConversationState, item: TranscriptItem, agentName: String, onReply: (Pair<Long, String>) -> Unit, onFork: (String) -> Unit) {
    val app = LocalApp.current
    val nav = LocalNav.current
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val results = s.results
    when (item) {
        is TranscriptItem.User -> {
            var menu by remember { mutableStateOf(false) }
            val text = item.message.blocks.mapNotNull { it.text }.joinToString("\n")
            Box(Modifier.fillMaxWidth().combinedClickable(role = Role.Button, onClickLabel = t("chat.messageActions"), onClick = { menu = true }, onLongClick = { menu = true })) {
                UserBubble(item.message)
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text(t("common.copy")) }, { menu = false; ctx.copy(text) }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) })
                    DropdownMenuItem({ Text(t("chat.reply")) }, { menu = false; onReply(item.message.id to text) })
                    DropdownMenuItem({ Text(t("chat.fork")) }, { menu = false; scope.launch { runCatching { model.fork(item.message.id) }.onSuccess(onFork).onFailure(app::check) } })
                }
            }
        }
        is TranscriptItem.Text -> MarkdownText(item.text, size = 16f)
        is TranscriptItem.Steps -> StepsGroup(item.steps, item.active, results, s.live, model.approvals) { a, ok -> model.decide(a, ok) }
        is TranscriptItem.Actions -> Row(horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.CenterVertically) {
            val text = s.turnText(item.index)
            IconButton({ ctx.copy(text); ctx.toast(t("common.copied")) }, Modifier.size(44.dp)) { Icon(Icons.Outlined.ContentCopy, t("common.copy"), tint = GX.text2, modifier = Modifier.size(18.dp)) }
            IconButton({ scope.launch { runCatching { model.fork(item.message.id) }.onSuccess(onFork).onFailure(app::check) } }, Modifier.size(44.dp)) {
                Icon(Icons.AutoMirrored.Outlined.CallSplit, t("chat.fork"), tint = GX.text2, modifier = Modifier.size(18.dp))
            }
            ListenButton("${model.id}/${item.message.id}", text)
        }
        is TranscriptItem.CompactionRow -> {
            val c = item.compaction
            var open by remember { mutableStateOf(false) }
            Column(Modifier.fillMaxWidth().expandable(open) { open = !open }, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    HorizontalDivider(Modifier.weight(1f), color = GX.border)
                    Text(t(if (c.fallback) "chat.compactionFallback" else "chat.compaction", "before" to Fmt.compact(c.tokens_before), "after" to Fmt.compact(c.tokens_after)), style = mono(11.sp, color = GX.text3))
                    HorizontalDivider(Modifier.weight(1f), color = GX.border)
                }
                if (open && c.summary.isNotEmpty()) Text(c.summary, style = sans(13.sp, color = GX.text2))
            }
        }
        is TranscriptItem.Delegate -> {
            val run = model.children[item.id]
            ToolCard(item.id, "delegate_task", item.input, results[item.id], s.live[item.id]?.takeUnless { ConversationState.isStillWorking(it.result?.text) }, null, null)
            run?.let { r -> Banner(t("chat.planSubagent", "agent" to r.agent) + " · " + io.genesisx.app.core.L.tr("status", r.status), t("chat.openSession")) { nav.push(Route.Conversation(r.id)) } }
        }
        is TranscriptItem.SentFiles -> {
            val files = results[item.id]?.first?.mapNotNull { it.file } ?: s.live[item.id]?.result?.files
            if (files != null) Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { files.forEach { FileCard(it, s.live[item.id]?.vm) } }
            else Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                CircularProgressIndicator(Modifier.size(14.dp), color = GX.text3, strokeWidth = 2.dp)
                Text(if (item.input.str("path") == null && item.input.str("text") != null) t("chat.makingVoice")
                    else t("chat.sendingFile", "name" to (item.input.str("name") ?: item.input.str("path")?.substringAfterLast('/') ?: "")), style = sans(14.sp, color = GX.text2))
            }
        }
        is TranscriptItem.Artifact -> {
            val a = model.artifacts[(item.input.str("id") ?: "").lowercase()]
            val version = a?.calls?.get(item.id)
            val done = results[item.id] != null || s.live[item.id]?.result != null
            ArtifactCard(a?.title ?: item.input.str("title") ?: item.input.str("id") ?: "",
                listOfNotNull(a?.kind ?: item.input.str("type") ?: "html", version?.let { "v$it" }).joinToString(" · "), !done,
                a?.let { { nav.push(Route.Artifact(it.id, if (version == it.version) null else version)) } })
        }
        is TranscriptItem.Message -> {
            val to = model.messaged[item.id]
            MessageCallCard(item.input, to?.session?.let { sid -> { nav.push(Route.Conversation(sid)) } })
        }
        is TranscriptItem.FromAgent -> FromAgentRow(item.from, item.text)
        is TranscriptItem.SentFromRow -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Banner(t("chat.sentFrom", "title" to item.title.ifEmpty { t("chat.untitled") }, "kind" to io.genesisx.app.core.L.tr("kind", item.kind)), t("chat.openSession")) { nav.push(Route.Conversation(item.session)) }
            MarkdownText(item.text, size = 16f)
        }
    }
}

@Composable
private fun Queued(item: SteerItem, model: ConversationModel) {
    val app = LocalApp.current
    val scope = rememberCoroutineScope()
    var interrupting by remember { mutableStateOf(false) }
    val now = item.interrupt || interrupting
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(item.blocks.mapNotNull { it.text }.joinToString("\n"), style = sans(15.sp, color = GX.text2),
            modifier = Modifier.widthIn(max = 320.dp).border(1.dp, GX.borderStrong, RoundedCornerShape(14.dp)).padding(horizontal = 14.dp, vertical = 10.dp))
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(Icons.Outlined.HourglassEmpty, null, tint = GX.text3, modifier = Modifier.size(12.dp))
            Text(if (now) t("chat.interrupting") else t("chat.queuedNext"), style = mono(11.sp, color = GX.text3))
            if (!now) Text(t("chat.interruptNow"), style = sans(13.sp, FontWeight.Medium), modifier = Modifier.clickable(role = Role.Button) {
                interrupting = true
                scope.launch { runCatching { model.interrupt() }.onFailure { interrupting = false; app.check(it) } }
            })
        }
    }
}

/** A file picked for the next message, uploaded as soon as it is picked. */
private class PendingFile(val key: Int, val name: String, val type: String, val size: Long) {
    var uploaded by mutableStateOf<Uploaded?>(null)
    var error by mutableStateOf<String?>(null)
}

@Composable
private fun Composer(model: ConversationModel, agentName: String, text: String, setText: (String) -> Unit, replyTo: Pair<Long, String>?, clearReply: () -> Unit, onNew: (String) -> Unit) {
    val app = LocalApp.current
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val images = remember { mutableStateListOf<ImageData>() }
    val files = remember { mutableStateListOf<PendingFile>() }
    var sending by remember { mutableStateOf(false) }
    var stopping by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var limits by remember { mutableStateOf(FileLimits()) }
    var attach by remember { mutableStateOf(false) }
    var interruptMenu by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { runCatching { app.api.get<FileLimits>("/api/system/files") }.onSuccess { limits = it } }
    val busy = model.state.busy
    val uploading = files.any { it.uploaded == null && it.error == null }
    val canSend = (text.isNotBlank() || images.isNotEmpty() || files.any { it.uploaded != null }) && !sending && !uploading
    val stopMode = busy && text.isBlank() && images.isEmpty() && files.isEmpty() && !sending

    fun addUris(uris: List<Uri>) {
        error = null
        val cr = ctx.contentResolver
        uris.forEach { uri ->
            var name = uri.lastPathSegment ?: "file"; var size = -1L
            cr.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                if (c.moveToFirst()) { c.getString(0)?.let { name = it }; if (!c.isNull(1)) size = c.getLong(1) }
            }
            val type = cr.getType(uri) ?: "application/octet-stream"
            if (size > limits.max_attachment_bytes) { error = t("chat.fileTooLarge", "name" to name, "max" to Fmt.bytes(limits.max_attachment_bytes)); return@forEach }
            if (type in VISION && size in 0..(5L shl 20)) {
                scope.launch {
                    val img = withContext(Dispatchers.IO) { cr.openInputStream(uri)?.use { it.readBytes() }?.let(Images::jpeg) }
                    if (img != null) images += img else error = t("ios.chat.cannotRead")
                }
                return@forEach
            }
            if (files.size >= limits.max_per_message) { error = t("chat.tooManyFiles", "n" to limits.max_per_message); return@forEach }
            val f = PendingFile(uri.hashCode() xor files.size, name, type, size)
            files += f
            scope.launch {
                try {
                    f.uploaded = withContext(Dispatchers.IO) {
                        model.upload(name, size, type) { cr.openInputStream(uri) ?: error(t("ios.chat.cannotRead")) }
                    }
                } catch (e: CancellationException) { throw e } catch (e: Exception) { f.error = e.message ?: e.toString() }
            }
        }
    }

    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(4)) { addUris(it) }
    val docs = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { addUris(it) }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicturePreview()) { bmp: Bitmap? -> bmp?.let { images += Images.jpeg(it) } }

    fun send(interrupt: Boolean) {
        if (!canSend) return
        val body = text.trim()
        val imgs = images.toList()
        val ready = files.filter { it.uploaded != null }
        sending = true; error = null
        scope.launch {
            try {
                val next = model.send(body, imgs, ready.mapNotNull { it.uploaded?.id }, interrupt, replyTo?.first)
                setText(""); images.clear(); files.removeAll(ready); clearReply()
                next?.let(onNew)
            } catch (e: CancellationException) { throw e } catch (e: Exception) { app.check(e); error = e.message ?: e.toString() }
            sending = false
        }
    }

    Column(Modifier.fillMaxWidth().background(GX.bg).navigationBarsPadding().padding(start = 12.dp, end = 12.dp, top = 8.dp, bottom = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (images.isNotEmpty() || files.isNotEmpty()) Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            images.forEachIndexed { i, img ->
                Box {
                    val bmp = remember(img) { decodeImage(img.data)?.asImageBitmap() }
                    if (bmp != null) androidx.compose.foundation.Image(bmp, null, Modifier.size(56.dp).clip(RoundedCornerShape(8.dp)), contentScale = ContentScale.Crop)
                    Icon(Icons.Outlined.Close, t("ios.chat.remove"), tint = GX.text1, modifier = Modifier.align(Alignment.TopEnd).size(24.dp).clip(CircleShape).background(GX.raised).clickable { images.removeAt(i) }.padding(4.dp))
                }
            }
            files.forEach { f ->
                Row(Modifier.clip(RoundedCornerShape(8.dp)).background(GX.surface).border(1.dp, if (f.error == null) GX.border else GX.err.copy(alpha = 0.6f), RoundedCornerShape(8.dp))
                    .clickable { f.error?.let { error = it } }.padding(horizontal = 8.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(f.name, style = mono(11.5.sp, color = GX.text1), maxLines = 1, modifier = Modifier.widthIn(max = 160.dp))
                    if (f.uploaded == null && f.error == null) CircularProgressIndicator(Modifier.size(10.dp), color = GX.text3, strokeWidth = 1.5.dp)
                    else if (f.error == null && f.size >= 0) Text(Fmt.bytes(f.size), style = mono(11.sp, color = GX.text3))
                    IconButton({ files.remove(f) }, Modifier.size(32.dp)) { Icon(Icons.Outlined.Close, t("chat.removeFile", "name" to f.name), tint = GX.text2, modifier = Modifier.size(16.dp)) }
                }
            }
        }
        replyTo?.let { (_, quote) ->
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(GX.surface).padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(t("chat.reply") + " · " + quote.lines().firstOrNull().orEmpty(), style = sans(12.5.sp, color = GX.text2), maxLines = 1, modifier = Modifier.weight(1f))
                IconButton(clearReply, Modifier.size(40.dp)) { Icon(Icons.Outlined.Close, t("ios.chat.remove"), tint = GX.text2, modifier = Modifier.size(18.dp)) }
            }
        }
        MessageBox {
            MessageText(text, setText, if (busy) t("chat.steerPlaceholder", "name" to agentName) else t("chat.message", "name" to agentName), Modifier.padding(start = 18.dp, end = 18.dp, top = 14.dp, bottom = 4.dp))
            Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                Box {
                    IconButton({ attach = true }) { Icon(Icons.Outlined.AttachFile, t("chat.attach"), tint = GX.text2, modifier = Modifier.size(22.dp)) }
                    DropdownMenu(attach, { attach = false }) {
                        DropdownMenuItem({ Text(t("ios.chat.photos")) }, { attach = false; photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }, leadingIcon = { Icon(Icons.Outlined.Image, null) })
                        DropdownMenuItem({ Text(t("ios.chat.camera")) }, { attach = false; runCatching { camera.launch(null) } }, leadingIcon = { Icon(Icons.Outlined.CameraAlt, null) })
                        DropdownMenuItem({ Text(t("ios.chat.files")) }, { attach = false; docs.launch(arrayOf("*/*")) }, leadingIcon = { Icon(Icons.Outlined.Folder, null) })
                    }
                }
                Spacer(Modifier.weight(1f))
                Box(Modifier.padding(4.dp)) {
                    if (stopMode) StopButton(stopping) {
                        stopping = true
                        scope.launch { runCatching { model.cancel() }.onFailure { error = it.message }; stopping = false }
                    } else {
                        SendButton(canSend, sending || uploading, if (busy) t("chat.interruptNow") else null, if (busy) ({ interruptMenu = true }) else null) { send(false) }
                        DropdownMenu(interruptMenu, { interruptMenu = false }) {
                            DropdownMenuItem({ Text(t("chat.interruptNow")) }, { interruptMenu = false; send(true) }, leadingIcon = { Icon(Icons.Outlined.Bolt, null) })
                        }
                    }
                }
            }
        }
        if (busy || model.state.inbox.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End)) {
            if (busy) Text(t("ios.chat.steerHint"), style = mono(11.sp, color = GX.text3))
            if (model.state.inbox.isNotEmpty()) Text(t("chat.queuedCount", "n" to model.state.inbox.size), style = mono(11.sp, color = GX.text3))
        }
        error?.let { ErrorText(it, Modifier.padding(horizontal = 8.dp)) }
    }
}

/** Pictures the model reads as images; other files go onto the agent's computer. */
private val VISION = setOf("image/png", "image/jpeg", "image/gif", "image/webp", "image/heic")
