@file:Suppress("PropertyName")

package io.genesisx.app.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

// Wire types for the Genesis X REST API, ported from GXKit's Models.swift (which mirrors
// web/src/api.ts) in the server's snake_case. Fields the server may leave out have defaults.

@Serializable
data class Me(
    val id: String,
    val name: String,
    val email: String,
    val is_superadmin: Boolean = false,
    val orgs: List<Org> = emptyList(),
) {
    @Serializable
    data class Org(val id: String, val name: String, val role: String = "member", val teams: List<Team> = emptyList()) {
        val isAdmin get() = role == "owner" || role == "admin"
    }

    @Serializable
    data class Team(val id: String, val name: String, val role: String = "member")
}

@Serializable
data class NamedRef(val id: String, val name: String)

@Serializable
data class Agent(
    val id: String,
    val org_id: String = "",
    val team_id: String? = null,
    val name: String,
    val description: String = "",
    val model: String = "",
    val tools: List<String> = emptyList(),
    val created_at: String = "",
    val vms: List<AgentVm> = emptyList(),
    val provider: ProviderRef? = null,
    val last_active: String? = null,
    val status: String = "idle",
    val can_manage: Boolean? = null,
    val usage_today: Usage? = null,
    val character: String? = null,
    val character_color: String? = null,
) {
    @Serializable
    data class AgentVm(val id: String, val name: String, val status: String = "", val is_default: Boolean = false, val node: String? = null)

    @Serializable
    data class ProviderRef(val name: String, val kind: String)

    @Serializable
    data class Usage(val input_tokens: Long = 0, val output_tokens: Long? = null, val cache_read_tokens: Long? = null, val cache_write_tokens: Long? = null)

    val defaultVm get() = vms.firstOrNull { it.is_default } ?: vms.firstOrNull()
}

@Serializable
data class Approval(
    val id: String,
    val agent: NamedRef,
    val session: SessionRef,
    val tool_call_id: String = "",
    val tool: String,
    val input: JsonObject = JsonObject(emptyMap()),
    val rule: String = "",
    val status: String = "pending",
    val note: String? = null,
    val decided_by: String? = null,
    val decided_at: String? = null,
    val created_at: String = "",
    val expires_at: String = "",
    val can_decide: Boolean = false,
    /** `tool`, or a request for a person to act: `secret`, `takeover` or `question`. */
    val kind: String? = null,
) {
    @Serializable
    data class SessionRef(val id: String, val kind: String = "", val title: String = "", val started_by: String? = null)

    /** A secret or the screen, answered in the web panel rather than approved. */
    val asksPerson get() = kind == "secret" || kind == "takeover"

    /** Questions with options (`ask_user`), answered in the card. */
    val isQuestion get() = kind == "question"

    val questions: List<AskedQuestion> get() = askedQuestions(input)
}

/** One question of an `ask_user` call. */
@Serializable
data class AskedQuestion(val question: String, val options: List<Option>, val multiple: Boolean? = null) {
    @Serializable
    data class Option(val label: String, val description: String? = null)
}

fun askedQuestions(input: JsonObject): List<AskedQuestion> =
    input.arr("questions")?.mapNotNull { runCatching { GXJson.decodeFromJsonElement(AskedQuestion.serializer(), it) }.getOrNull() } ?: emptyList()

/** What a person picks or writes for one question. */
data class AnswerDraft(val selected: List<String> = emptyList(), val other: Boolean = false, val text: String = "") {
    val given get() = selected.isNotEmpty() || (other && text.isNotBlank())

    /** Picks an option: another one too when the question allows several, else this one instead. */
    fun pick(label: String, multiple: Boolean) = when {
        !multiple -> copy(selected = listOf(label), other = false)
        label in selected -> copy(selected = selected - label)
        else -> copy(selected = selected + label)
    }

    /** Answers in one's own words: besides the options when several may be picked, else instead of one. */
    fun pickOther(multiple: Boolean) = if (multiple) copy(other = !other) else copy(other = true, selected = emptyList())

    fun body(): Map<String, Any?> = if (other && text.isNotBlank()) mapOf("selected" to selected, "text" to text.trim()) else mapOf("selected" to selected)
}

/** How a person answers what waits: a call, or an agent's questions. */
sealed interface Reply {
    data object Approve : Reply
    data object Deny : Reply
    data class Answers(val drafts: List<AnswerDraft>) : Reply
}

@Serializable
data class Compaction(
    val id: Long,
    val through_message_id: Long,
    val summary: String = "",
    val tokens_before: Long = 0,
    val tokens_after: Long = 0,
    val fallback: Boolean = false,
    val created_at: String? = null,
)

@Serializable
data class ToolResultPart(
    val type: String,
    val text: String? = null,
    val media_type: String? = null,
    val data: String? = null,
    val id: String? = null,
    val name: String? = null,
    val size: Long? = null,
) {
    /** The file a `file` part offers for download. */
    val file: FileRef?
        get() = if (type == "file" && id != null && name != null) FileRef(id, name, media_type ?: "application/octet-stream", size ?: 0) else null
}

/** A file a person attached to a message, copied onto the agent's computer at `path`. */
@Serializable
data class FileRef(
    val id: String,
    val name: String,
    val media_type: String = "application/octet-stream",
    val size: Long = 0,
    val path: String? = null,
    val computer: String? = null,
    val error: String? = null,
)

/** `GET /api/system/files`: how large chat files may be. */
@Serializable
data class FileLimits(val max_attachment_mb: Int = 500, val max_attachment_bytes: Long = 500L shl 20, val max_per_message: Int = 10)

/** What `POST /api/sessions/{id}/attachments` returns. */
@Serializable
data class Uploaded(val id: String, val name: String, val media_type: String, val size: Long)

/** One block of a message's content. */
sealed interface Block {
    data class Text(override val text: String) : Block
    data class Image(val mediaType: String, val data: String) : Block
    data class File(val file: FileRef) : Block
    data class ToolUse(val id: String, val name: String, val input: JsonObject) : Block
    data class ToolResult(val toolUseId: String, val content: List<ToolResultPart>, val isError: Boolean) : Block
    data class Other(val raw: JsonElement) : Block

    val text: String? get() = null

    companion object {
        fun parse(e: JsonElement): Block {
            val o = e as? JsonObject ?: return Other(e)
            fun s(k: String) = (o[k] as? JsonPrimitive)?.contentOrNull
            return when (s("type")) {
                "text" -> Text(s("text") ?: "")
                "image" -> Image(s("media_type") ?: "image/png", s("data") ?: "")
                "file" -> runCatching { File(GXJson.decodeFromJsonElement(FileRef.serializer(), o)) }.getOrElse { Other(o) }
                "tool_use" -> ToolUse(s("id") ?: "", s("name") ?: "", o["input"] as? JsonObject ?: JsonObject(emptyMap()))
                "tool_result" -> {
                    // Older results store plain text instead of parts.
                    val parts = when (val c = o["content"]) {
                        is JsonArray -> c.mapNotNull { runCatching { GXJson.decodeFromJsonElement(ToolResultPart.serializer(), it) }.getOrNull() }
                        is JsonPrimitive -> listOf(ToolResultPart("text", c.contentOrNull))
                        else -> emptyList()
                    }
                    ToolResult(s("tool_use_id") ?: "", parts, (o["is_error"] as? JsonPrimitive)?.booleanOrNull ?: false)
                }
                else -> Other(o)
            }
        }

        fun parseAll(e: JsonElement?): List<Block> = when (e) {
            is JsonArray -> e.map(::parse)
            is JsonPrimitive -> e.contentOrNull?.let { listOf(Text(it)) } ?: emptyList()
            else -> emptyList()
        }
    }
}

@Serializable
data class ChatMessage(val id: Long, val role: String, val content: JsonElement = JsonArray(emptyList())) {
    @Transient val blocks: List<Block> = Block.parseAll(content)
    val isUser get() = role == "user"

    /** Text, images and files: what a person wrote or the agent said, not tool traffic. */
    val hasWords
        get() = blocks.any {
            when (it) {
                is Block.Text -> it.text.isNotBlank()
                is Block.Image, is Block.File -> true
                else -> false
            }
        }

    companion object {
        /** A message built in the app (a live text stream) rather than read from the server. */
        fun of(id: Long, role: String, blocks: List<Block>) = ChatMessage(id, role, JsonArray(blocks.map(::blockJson)))
    }
}

fun blockJson(b: Block): JsonElement = when (b) {
    is Block.Text -> JsonObject(mapOf("type" to JsonPrimitive("text"), "text" to JsonPrimitive(b.text)))
    is Block.Image -> JsonObject(mapOf("type" to JsonPrimitive("image"), "media_type" to JsonPrimitive(b.mediaType), "data" to JsonPrimitive(b.data)))
    is Block.File -> GXJson.encodeToJsonElement(FileRef.serializer(), b.file).let { JsonObject((it as JsonObject) + ("type" to JsonPrimitive("file"))) }
    is Block.ToolUse -> JsonObject(mapOf("type" to JsonPrimitive("tool_use"), "id" to JsonPrimitive(b.id), "name" to JsonPrimitive(b.name), "input" to b.input))
    is Block.ToolResult -> JsonObject(mapOf(
        "type" to JsonPrimitive("tool_result"), "tool_use_id" to JsonPrimitive(b.toolUseId),
        "content" to JsonArray(b.content.map { GXJson.encodeToJsonElement(ToolResultPart.serializer(), it) }), "is_error" to JsonPrimitive(b.isError),
    ))
    is Block.Other -> b.raw
}

@Serializable
data class SteerItem(val id: Long, val content: JsonElement = JsonArray(emptyList()), val interrupt: Boolean = false, val created_at: String = "") {
    @Transient val blocks: List<Block> = Block.parseAll(content)
}

@Serializable
data class SubagentRun(val id: String, val tool_call_id: String? = null, val agent: String, val status: String, val error: String? = null, val tokens: Long = 0, val turns: Int = 0)

/** Where a `message` call went: an agent's conversation (`kind` agent) or another session. */
@Serializable
data class AgentMessageCall(val tool_call_id: String, val session: String? = null, val agent: String, val kind: String? = null)

@Serializable
data class SessionDetail(
    val id: String,
    val agent: AgentRef,
    val kind: String = "chat",
    val title: String = "",
    val status: String = "",
    val error: String? = null,
    val input_tokens: Long = 0,
    val output_tokens: Long = 0,
    val cache_read_tokens: Long? = null,
    val created_at: String = "",
    val result: String? = null,
    val messages: List<ChatMessage> = emptyList(),
    val compactions: List<Compaction>? = null,
    val approvals: List<Approval>? = null,
    val inbox: List<SteerItem>? = null,
    val children: List<SubagentRun>? = null,
    val parent: Parent? = null,
    val tool_calls: List<ToolCallInfo>? = null,
    val forked_from: ForkedFrom? = null,
    val channel: Channel? = null,
    val plan: Plan? = null,
    val mine: Boolean? = null,
    val agent_messages: List<AgentMessageCall>? = null,
    val context: ContextBreakdown? = null,
) {
    @Serializable data class AgentRef(val id: String, val name: String, val model: String = "")
    @Serializable data class Parent(val id: String, val agent: String, val title: String = "")
    @Serializable data class ToolCallInfo(val id: String, val vm: String? = null, val duration_ms: Long? = null, val started_at: String = "")
    @Serializable data class ForkedFrom(val id: String? = null, val title: String? = null, val message_id: Long = 0, val copied_through: Long? = null)
    @Serializable data class Channel(val kind: String, val name: String, val service: String? = null)

    /** A person's chat with the agent that reads as one conversation with the others. */
    val threaded get() = mine == true && kind == "chat" && parent == null
}

/** What filled the model's context window on a request (server: runtime/context.rs). */
@Serializable
data class ContextBreakdown(
    val model: String = "",
    val window: Long = 0,
    val compact_at: Double = 0.8,
    val parts: List<Part> = emptyList(),
    val tools: List<Tool> = emptyList(),
    val tool_count: Int = 0,
    val used: Long = 0,
    val buffer: Long = 0,
    val free: Long = 0,
    val reported_input_tokens: Long? = null,
) {
    @Serializable data class Part(val id: String, val tokens: Long)
    @Serializable data class Tool(val name: String, val tokens: Long)

    val usedShare get() = if (window > 0) used.toDouble() / window else 0.0
}

/** The goal of a session and the steps to reach it, as the agent keeps them current. */
@Serializable
data class Plan(val goal: String = "", val steps: List<Step> = emptyList()) {
    @Serializable data class Step(val title: String, val status: String = "pending", val note: String? = null, val call: String? = null)

    val done get() = steps.count { it.status == "done" }
    val current get() = steps.firstOrNull { it.status == "in_progress" } ?: steps.firstOrNull { it.status == "pending" }
}

/** A conversation in the organization-wide list. */
@Serializable
data class SessionListItem(
    val id: String,
    val agent_id: String,
    val agent: String,
    val kind: String = "chat",
    val title: String = "",
    val status: String = "",
    val created_by: String? = null,
    val updated_at: String = "",
    val mine: Boolean? = null,
)

/** A session in an agent's run history. */
@Serializable
data class SessionSummary(
    val id: String,
    val kind: String = "",
    val title: String = "",
    val status: String = "",
    val error: String? = null,
    val created_by: String? = null,
    val input_tokens: Long = 0,
    val output_tokens: Long = 0,
    val created_at: String = "",
    val updated_at: String = "",
)

@Serializable
data class Overview(
    val agents: Int = 0,
    val vms_total: Int = 0,
    val vms_running: Int = 0,
    val nodes_total: Int = 0,
    val nodes_online: Int = 0,
    val runs_today: Int = 0,
    val tokens_today: Long = 0,
    val runs: List<Run> = emptyList(),
    val usage: List<Day> = emptyList(),
) {
    @Serializable
    data class Run(val session_id: String, val agent: String, val kind: String = "", val title: String = "", val status: String = "", val updated_at: String = "", val tokens: Long? = null)

    @Serializable
    data class Day(val date: String, val tokens: Long = 0)
}

@Serializable
data class Member(val user_id: String, val name: String, val email: String = "", val role: String = "member", val teams: List<Me.Team> = emptyList(), val last_active: String? = null)

/** Who sent an invitation link (`/api/auth/invite`). */
@Serializable
data class Invitation(val email: String, val role: String = "", val org: String = "", val invited_by: String? = null)

@Serializable
data class Created(val id: String)

// ---- Chat between people

@Serializable
data class RoomMember(val user_id: String, val name: String, val role: String = "")

@Serializable
data class RoomMessage(
    val id: Long,
    val user_id: String? = null,
    val user: String? = null,
    val agent_id: String? = null,
    val agent: String? = null,
    val body: String = "",
    val created_at: String = "",
    val reply_to: Reply? = null,
    val forwarded: Forwarded? = null,
) {
    @Serializable data class Reply(val id: Long, val who: String? = null, val body: String? = null)
    @Serializable data class Forwarded(val from: String, val text: String)
}

/** A row of `GET /api/orgs/{org}/rooms`. */
@Serializable
data class Room(
    val id: String,
    val kind: String,
    val name: String = "",
    val title: String = "",
    val team_id: String? = null,
    val created_at: String = "",
    val members: List<RoomMember> = emptyList(),
    val unread: Int = 0,
    val last: Last? = null,
) {
    @Serializable data class Last(val body: String, val user_id: String? = null, val user: String? = null, val created_at: String = "")

    val isTeam get() = kind == "team"

    /** The list's second line: the last message, with who wrote it where that helps. */
    fun preview(me: String): String {
        val l = last ?: return if (isTeam) L.t("rooms.teamEmpty") else L.t("rooms.empty")
        val who = if (l.user_id == me) L.t("rooms.you") else if (kind == "direct") null else l.user
        return who?.let { "$it: ${l.body}" } ?: l.body
    }
}

/** `GET /api/rooms/{id}`: the room and a page of messages, oldest first. */
@Serializable
data class RoomDetail(
    val id: String,
    val kind: String,
    val name: String = "",
    val title: String = "",
    val team_id: String? = null,
    val members: List<RoomMember> = emptyList(),
    val last_read_id: Long = 0,
    val messages: List<RoomMessage> = emptyList(),
    val has_more: Boolean = false,
) {
    val isTeam get() = kind == "team"
}

/** One event of `GET /api/orgs/{org}/rooms/events`. */
sealed interface RoomEvent {
    data class Message(val room: String, val message: RoomMessage) : RoomEvent
    data class Read(val room: String) : RoomEvent
    data class Changed(val room: String) : RoomEvent
    data object Resync : RoomEvent

    companion object {
        fun parse(v: JsonObject): RoomEvent? {
            val room = v.str("room_id")
            return when (v.str("type")) {
                "message" -> room?.let { r -> (v["message"] as? JsonObject)?.let { runCatching { Message(r, GXJson.decodeFromJsonElement(RoomMessage.serializer(), it)) }.getOrNull() } }
                "read" -> room?.let(::Read)
                "room" -> room?.let(::Changed)
                "resync" -> Resync
                else -> null
            }
        }
    }
}

/** One session of a person's conversation with an agent (`GET /api/agents/{id}/thread`). */
@Serializable
data class ThreadSession(val id: String, val title: String = "", val status: String = "", val created_at: String = "", val forked: Boolean? = null)

@Serializable
data class ThreadPage(val sessions: List<ThreadSession> = emptyList(), val has_more: Boolean = false)

@Serializable
data class Passkey(val id: String, val name: String = "", val created_at: String = "", val last_used_at: String? = null)

// ---- JSON helpers

fun JsonObject.str(k: String): String? = (this[k] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull
fun JsonObject.long(k: String): Long? = (this[k] as? JsonPrimitive)?.longOrNull
fun JsonObject.bool(k: String): Boolean? = (this[k] as? JsonPrimitive)?.booleanOrNull
fun JsonObject.obj(k: String): JsonObject? = this[k] as? JsonObject
fun JsonObject.arr(k: String): JsonArray? = this[k] as? JsonArray
val JsonElement.stringOrNull: String? get() = (this as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull

/** A value as one line, for an input field or a card: strings as they are, the rest as JSON. */
fun JsonElement.display(): String = when (this) {
    is JsonPrimitive -> if (this is JsonNull) "" else content
    else -> toString()
}

