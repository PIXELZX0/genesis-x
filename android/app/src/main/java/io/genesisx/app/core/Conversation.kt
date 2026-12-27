package io.genesisx.app.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull

@Serializable
data class ImageData(val media_type: String, val data: String)

/** A tool call as the session's event stream reports it, before (or besides) the stored messages. */
data class LiveTool(
    val name: String = "",
    val input: JsonObject? = null,
    val vm: String? = null,
    val result: Result? = null,
    /** Order of first sight, so live calls show in the order they started. */
    val seq: Int = 0,
) {
    data class Result(val text: String, val images: List<ImageData>, val files: List<FileRef>, val isError: Boolean, val durationMs: Long?)
}

/** One step of the agent's work, shown folded together with its neighbours. */
sealed interface Step {
    val id: String

    data class Thinking(override val id: String, val text: String) : Step
    /** What the agent said between two steps. */
    data class Text(override val id: String, val text: String) : Step
    data class Tool(override val id: String, val name: String, val input: JsonObject) : Step
}

/** One row of the chat. */
sealed interface TranscriptItem {
    val key: String

    data class CompactionRow(val compaction: Compaction) : TranscriptItem { override val key get() = "c${compaction.id}" }
    data class User(val message: ChatMessage) : TranscriptItem { override val key get() = "u${message.id}" }
    /** Copy and fork, after the message that ends a turn. */
    data class Actions(val index: Int, val message: ChatMessage) : TranscriptItem { override val key get() = "a${message.id}" }
    data class Text(val id: String, val text: String) : TranscriptItem { override val key get() = id }
    data class Delegate(val id: String, val input: JsonObject) : TranscriptItem { override val key get() = id }
    data class SentFiles(val id: String, val input: JsonObject) : TranscriptItem { override val key get() = id }
    /** An `artifact` call: the card that opens what it made. */
    data class Artifact(val id: String, val input: JsonObject) : TranscriptItem { override val key get() = id }
    /** A run of thinking and tool calls; `active` while the agent is still on it. */
    data class Steps(val id: String, val steps: List<Step>, val active: Boolean) : TranscriptItem { override val key get() = id }
    /** A `message` call to another agent or another session. */
    data class Message(val id: String, val input: JsonObject) : TranscriptItem { override val key get() = id }
    /** A message another agent wrote to this one. */
    data class FromAgent(val id: String, val from: String, val conversation: String, val text: String) : TranscriptItem { override val key get() = id }
    /** What the agent sent here from another of its sessions. */
    data class SentFromRow(val id: String, val session: String, val kind: String, val title: String, val text: String) : TranscriptItem { override val key get() = id }
}

/** What an event asks of the screen besides the state change. */
sealed interface Effect {
    data object None : Effect
    /** Fetch the session again (approvals, subagents, end of a run, missed events). */
    data object Reload : Effect
    /** The agent made or changed this artifact: fetch the session's artifacts and show it. */
    data class OpenArtifact(val id: String) : Effect
}

/**
 * What the chat screen shows for one session: the stored conversation plus what the
 * `/api/sessions/{id}/events` WebSocket streams on top of it. A port of GXKit's
 * ConversationState (itself from web/src/pages/Chat.tsx), kept free of UI so it can be tested.
 */
data class ConversationState(
    val messages: List<ChatMessage> = emptyList(),
    val status: String = "idle",
    /** Text of the assistant turn being written. */
    val streaming: String = "",
    /** Reasoning of the assistant turn being written, as the model shows it. */
    val thinking: String = "",
    val live: Map<String, LiveTool> = emptyMap(),
    val error: String? = null,
    val compactions: List<Compaction> = emptyList(),
    val compacting: Boolean = false,
    /** The model a run fell back to, while it runs. */
    val fallback: String? = null,
    val inbox: List<SteerItem> = emptyList(),
    val plan: Plan? = null,
    val context: ContextBreakdown? = null,
    private val seq: Int = 0,
) {
    val busy get() = status == "running" || status == "queued"

    /** Takes in a freshly fetched session. */
    fun load(s: SessionDetail): ConversationState {
        var n = seq
        val live = live.toMutableMap()
        for (c in s.tool_calls ?: emptyList()) {
            val l = live[c.id] ?: LiveTool(seq = ++n)
            live[c.id] = l.copy(vm = c.vm ?: l.vm)
        }
        return copy(
            messages = s.messages, compactions = s.compactions ?: emptyList(), status = s.status, error = s.error,
            inbox = s.inbox ?: emptyList(), plan = s.plan, context = s.context, live = live, seq = n,
        )
    }

    private fun tool(id: String): Pair<LiveTool, Int> = live[id]?.let { it to seq } ?: (LiveTool(seq = seq + 1) to seq + 1)

    /** Applies one event from the stream. */
    fun apply(ev: JsonObject): Pair<ConversationState, Effect> {
        val none = Effect.None
        return when (ev.str("type")) {
            "status" -> {
                val st = ev.str("status") ?: status
                val next = copy(status = st)
                (if (next.busy) next.copy(error = null) else next) to none
            }
            "text_delta" -> copy(streaming = streaming + (ev.str("text") ?: "")) to none
            "thinking_delta" -> copy(thinking = thinking + (ev.str("text") ?: "")) to none
            "message" -> {
                val m = ev.obj("message")?.let { runCatching { GXJson.decodeFromJsonElement(ChatMessage.serializer(), it) }.getOrNull() }
                    ?: return this to none
                var next = if (messages.any { it.id == m.id }) this else copy(messages = messages + m)
                if (!m.isUser) next = next.copy(streaming = "", thinking = "")
                next to none
            }
            "tool_start" -> {
                val id = ev.str("id") ?: return this to none
                val (l, s) = tool(id)
                copy(live = live + (id to l.copy(name = ev.str("name") ?: l.name)), seq = s) to none
            }
            "tool_call" -> {
                val id = ev.str("id") ?: return this to none
                val (l, s) = tool(id)
                copy(live = live + (id to l.copy(name = ev.str("name") ?: l.name, input = ev.obj("input"), vm = ev.str("vm"))), seq = s) to none
            }
            "tool_result" -> {
                val id = ev.str("id") ?: return this to none
                val (l, s) = tool(id)
                val images = ev.arr("images")?.mapNotNull { runCatching { GXJson.decodeFromJsonElement(ImageData.serializer(), it) }.getOrNull() } ?: emptyList()
                val files = ev.arr("files")?.mapNotNull { runCatching { GXJson.decodeFromJsonElement(ToolResultPart.serializer(), it).file }.getOrNull() } ?: emptyList()
                val r = LiveTool.Result(ev.str("text") ?: "", images, files, ev.bool("is_error") ?: false, ev.long("duration_ms"))
                copy(live = live + (id to l.copy(result = r)), seq = s) to none
            }
            "steer" -> {
                val item = ev.obj("item")?.let { runCatching { GXJson.decodeFromJsonElement(SteerItem.serializer(), it) }.getOrNull() }
                if (item != null && inbox.none { it.id == item.id }) copy(inbox = inbox + item) to none else this to none
            }
            "steer_delivered" -> {
                val ids = ev.arr("ids")?.mapNotNull { (it as? JsonPrimitive)?.longOrNull }?.toSet() ?: emptySet()
                copy(inbox = inbox.filterNot { it.id in ids }) to none
            }
            "plan" -> (ev.obj("plan")?.let { runCatching { GXJson.decodeFromJsonElement(Plan.serializer(), it) }.getOrNull() }?.let { copy(plan = it) } ?: this) to none
            "artifact" -> this to (ev.obj("artifact")?.str("id")?.let { Effect.OpenArtifact(it) } ?: none)
            "delegate", "approval", "approval_decided" -> this to Effect.Reload
            // The streamed turn failed: drop what it showed before it is tried again.
            "retry" -> copy(streaming = "", thinking = "", live = live.filterValues { it.input != null || it.result != null }) to none
            "model_fallback" -> copy(fallback = ev.str("to")) to none
            "compacting" -> copy(compacting = true) to none
            "context" -> (ev.obj("context")?.let { runCatching { GXJson.decodeFromJsonElement(ContextBreakdown.serializer(), it) }.getOrNull() }?.let { copy(context = it) } ?: this) to none
            "compaction" -> {
                val c = ev.obj("compaction")?.let { runCatching { GXJson.decodeFromJsonElement(Compaction.serializer(), it) }.getOrNull() }
                copy(compacting = false, compactions = if (c != null && compactions.none { it.id == c.id }) compactions + c else compactions) to none
            }
            "error" -> copy(error = ev.str("message")) to none
            "done", "resync" -> copy(streaming = "", thinking = "", compacting = false, fallback = null) to Effect.Reload
            else -> this to none
        }
    }

    /** Results of tool calls, by call id, from the stored messages. */
    val results: Map<String, Pair<List<ToolResultPart>, Boolean>>
        get() = buildMap {
            for (m in messages) for (b in m.blocks) if (b is Block.ToolResult && !isStillWorking(b.content.firstOrNull()?.text)) put(b.toolUseId, b.content to b.isError)
        }

    /** Calls the stream reported that no stored message has yet, oldest first. */
    val pendingTools: List<Pair<String, LiveTool>>
        get() {
            val stored = messages.flatMap { m -> m.blocks.mapNotNull { (it as? Block.ToolUse)?.id } }.toSet()
            return live.filter { it.value.name.isNotEmpty() && it.key !in stored }.map { it.key to it.value }.sortedBy { it.second.seq }
        }

    /** Computers the session's tool calls ran on. */
    val usedVms: List<String> get() = live.values.sortedBy { it.seq }.mapNotNull { it.vm }.distinct()

    /** Whether message `i` ends a turn: followed by nothing or by a user message with words. */
    fun turnEnd(i: Int): Boolean {
        val m = messages.getOrNull(i) ?: return false
        if (m.isUser && m.hasWords) return false
        val next = messages.getOrNull(i + 1) ?: return true
        return next.isUser && next.hasWords
    }

    /** The assistant's text in the turn that ends at message `i`, for copying. */
    fun turnText(i: Int): String {
        var start = i
        while (start > 0 && !(messages[start - 1].isUser && messages[start - 1].hasWords)) start--
        return messages.subList(start, i + 1).filter { !it.isUser }
            .flatMap { m -> m.blocks.mapNotNull { it.text?.trim() } }
            .filter { it.isNotEmpty() }
            .joinToString("\n\n")
    }

    private sealed interface Node {
        data class S(val step: Step) : Node
        data class T(val id: String, val text: String) : Node
        data class O(val item: TranscriptItem) : Node
    }

    /**
     * What the chat shows, in order: the agent's thinking and tool calls folded into one
     * group per run of steps. Text between two steps goes inside the group; the answer
     * after the last step stays out. `after` leaves out messages up to this id (what a
     * fork copied).
     */
    fun transcript(actions: Boolean, after: Long? = null): List<TranscriptItem> {
        val results = results
        fun failed(id: String, default: Boolean) = results[id]?.second ?: live[id]?.result?.isError ?: default
        val nodes = mutableListOf<Node>()
        messages.forEachIndexed { i, m ->
            if (after != null && m.id <= after) return@forEachIndexed
            compactions.filter { it.through_message_id == m.id }.forEach { nodes += Node.O(TranscriptItem.CompactionRow(it)) }
            val sent = if (m.isUser) null else m.sentFrom
            when {
                m.isUser -> {
                    // Messages other agents wrote come out of the person's.
                    val (agents, rest) = m.fromAgents()
                    agents.forEachIndexed { k, a -> nodes += Node.O(TranscriptItem.FromAgent("u${m.id}.a$k", a.from, a.conversation, a.text)) }
                    if (rest.hasWords) nodes += Node.O(TranscriptItem.User(rest))
                }
                sent != null -> nodes += Node.O(TranscriptItem.SentFromRow("m${m.id}", sent.session, sent.kind, sent.title, sent.text))
                else -> m.blocks.forEachIndexed { k, b ->
                    val key = "m${m.id}.$k"
                    val th = b.thought
                    if (th != null) {
                        if (th.isNotBlank()) nodes += Node.S(Step.Thinking(key, th))
                        return@forEachIndexed
                    }
                    when {
                        b is Block.Text && b.text.isNotBlank() -> nodes += Node.T(key, b.text)
                        b is Block.ToolUse -> {
                            val inp = b.input
                            nodes += when {
                                b.name == "delegate_task" -> Node.O(TranscriptItem.Delegate(b.id, inp))
                                isArtifactCall(b.name, inp) && !failed(b.id, false) -> Node.O(TranscriptItem.Artifact(b.id, inp))
                                b.name == "message" && isSaid(b.id, inp, results, live) -> Node.O(TranscriptItem.Text(b.id, inp.str("text") ?: ""))
                                b.name == "message" && inp.str("to") != null && inp.str("action") != "list" && !failed(b.id, true) -> Node.O(TranscriptItem.Message(b.id, inp))
                                (b.name == "send_file" || b.name == "speak") && !failed(b.id, false) -> Node.O(TranscriptItem.SentFiles(b.id, inp))
                                else -> Node.S(Step.Tool(b.id, b.name, inp))
                            }
                        }
                        else -> {}
                    }
                }
            }
            if (actions && turnEnd(i) && !(busy && i == messages.size - 1)) nodes += Node.O(TranscriptItem.Actions(i, m))
        }
        // What the model is producing right now.
        if (thinking.isNotBlank()) nodes += Node.S(Step.Thinking("live-thinking", thinking))
        if (streaming.isNotEmpty()) nodes += Node.T("live-text", streaming)
        for ((id, tl) in pendingTools) {
            nodes += if (isArtifactCall(tl.name, tl.input) && tl.result?.isError != true) Node.O(TranscriptItem.Artifact(id, tl.input ?: JsonObject(emptyMap())))
            else Node.S(Step.Tool(id, tl.name, tl.input ?: JsonObject(emptyMap())))
        }

        val out = mutableListOf<TranscriptItem>()
        var group = mutableListOf<Step>()
        var held = mutableListOf<Step.Text>()
        fun flush() {
            group.firstOrNull()?.let { out += TranscriptItem.Steps("g" + it.id, group.toList(), false) }
            held.forEach { out += TranscriptItem.Text(it.id, it.text) }
            group = mutableListOf(); held = mutableListOf()
        }
        for (n in nodes) when (n) {
            is Node.S -> { group.addAll(held); group += n.step; held = mutableListOf() }
            is Node.T -> if (group.isEmpty()) out += TranscriptItem.Text(n.id, n.text) else held += Step.Text(n.id, n.text)
            is Node.O -> { flush(); out += n.item }
        }
        flush()
        // The group still being worked on: the last one, with no message from a person after it.
        if (busy) {
            val g = out.indexOfLast { it is TranscriptItem.Steps }
            if (g >= 0 && out.subList(g, out.size).none { it is TranscriptItem.User }) out[g] = (out[g] as TranscriptItem.Steps).copy(active = true)
        }
        return out
    }

    companion object {
        /**
         * Whether a `delegate_task` call was answered while its subagent goes on. The
         * subagent's result later takes this one's place.
         */
        fun isStillWorking(text: String?) = text?.startsWith("This subagent is still working.") == true

        /** An artifact call that makes a version (not one that only reads it). */
        fun isArtifactCall(name: String, input: JsonObject?) = name == "artifact" && input?.str("action") != "view"

        /** A `message` call to whoever the agent talks with here (no `to`) that went through. */
        fun isSaid(id: String, input: JsonObject, results: Map<String, Pair<List<ToolResultPart>, Boolean>>, live: Map<String, LiveTool>): Boolean {
            if (input.str("to") != null || input.str("action") == "list" || input.str("text") == null) return false
            val isError = results[id]?.second ?: live[id]?.result?.isError ?: return false
            return !isError
        }
    }
}

/**
 * The visible text of a provider's reasoning block (Anthropic thinking, OpenAI reasoning
 * summaries, Bedrock reasoning): null when the block is not one, empty when the provider
 * hides the text.
 */
val Block.thought: String?
    get() {
        val v = (this as? Block.Other)?.raw as? JsonObject ?: return null
        if (v.str("type") != "opaque") return null
        val r = v.obj("raw") ?: return null
        return when (r.str("type")) {
            "thinking" -> r.str("thinking") ?: ""
            "redacted_thinking" -> ""
            "reasoning" -> (r.arr("summary") ?: JsonArray(emptyList())).mapNotNull { (it as? JsonObject)?.str("text") }.joinToString("\n\n")
            else -> if (r.str("kind") == "reasoning" || r["reasoningContent"] != null)
                r.obj("reasoningContent")?.obj("reasoningText")?.str("text") ?: r.str("text") ?: ""
            else null
        }
    }
