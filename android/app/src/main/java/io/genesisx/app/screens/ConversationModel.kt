package io.genesisx.app.screens

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.genesisx.app.core.Agent
import io.genesisx.app.core.AgentMessageCall
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.Approval
import io.genesisx.app.core.ConversationState
import io.genesisx.app.core.Created
import io.genesisx.app.core.Effect
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.ImageData
import io.genesisx.app.core.Reply
import io.genesisx.app.core.SessionDetail
import io.genesisx.app.core.SubagentRun
import io.genesisx.app.core.Uploaded
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject

/** An artifact of the session, by the agent's name for it. */
@Serializable
data class ArtifactInfo(val id: String, val slug: String, val title: String = "", val kind: String = "html", val version: Int = 1, val calls: Map<String, Int>? = null)

/** One open conversation: the stored session plus its live event stream (ios ConversationModel). */
class ConversationModel(val id: String, private val app: AppModel) {
    var state by mutableStateOf(ConversationState()); private set
    var detail by mutableStateOf<SessionDetail?>(null); private set
    var agent by mutableStateOf<Agent?>(null); private set
    var loadError by mutableStateOf<String?>(null); private set
    /** Approvals, subagent runs and message calls by the tool call that made them. */
    var approvals by mutableStateOf<Map<String, Approval>>(emptyMap()); private set
    var children by mutableStateOf<Map<String, SubagentRun>>(emptyMap()); private set
    var messaged by mutableStateOf<Map<String, AgentMessageCall>>(emptyMap()); private set
    var artifacts by mutableStateOf<Map<String, ArtifactInfo>>(emptyMap()); private set
    var connected by mutableStateOf(false); private set
    /** An artifact the agent just made or changed, for the screen to offer. */
    var openArtifact by mutableStateOf<String?>(null)

    suspend fun reload() {
        val api = app.client ?: return
        try {
            val d: SessionDetail = api.get("/api/sessions/$id")
            detail = d
            state = state.load(d)
            approvals = (d.approvals ?: emptyList()).associateBy { it.tool_call_id }
            children = (d.children ?: emptyList()).associateBy { it.tool_call_id ?: it.id }
            messaged = (d.agent_messages ?: emptyList()).associateBy { it.tool_call_id }
            loadError = null
            if (agent?.id != d.agent.id) agent = runCatching { api.get<Agent>("/api/agents/${d.agent.id}") }.getOrNull()
            loadArtifacts()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            app.check(e)
            if (detail == null) loadError = e.message ?: e.toString()
        }
    }

    suspend fun loadArtifacts() {
        val list = runCatching { app.api.get<List<ArtifactInfo>>("/api/sessions/$id/artifacts") }.getOrNull() ?: return
        artifacts = list.associateBy { it.slug.lowercase() }
    }

    /** Loads the session, then follows `/api/sessions/{id}/events`, reconnecting after drops, until cancelled. */
    suspend fun follow() {
        reload()
        while (currentCoroutineContext().isActive) {
            val api = app.client ?: return
            try {
                api.socket("/api/sessions/$id/events").collect { text ->
                    connected = true
                    val ev = runCatching { GXJson.parseToJsonElement(text) as? JsonObject }.getOrNull() ?: return@collect
                    val (next, effect) = state.apply(ev)
                    state = next
                    when (effect) {
                        Effect.Reload -> reload()
                        is Effect.OpenArtifact -> { loadArtifacts(); openArtifact = effect.id }
                        Effect.None -> {}
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {}
            connected = false
            delay(2000)
            // Catch up on anything missed while disconnected.
            reload()
        }
    }

    @Serializable private data class Sent(val status: String? = null, val session: String? = null)

    /** Sends a message. `/new` starts the next session instead of a run; its id comes back. */
    suspend fun send(text: String, images: List<ImageData>, attachments: List<String>, interrupt: Boolean, replyTo: Long? = null): String? {
        val body = mapOf(
            "text" to text, "images" to images.map { mapOf("media_type" to it.media_type, "data" to it.data) },
            "attachments" to attachments, "interrupt" to interrupt, "reply_to" to replyTo,
        )
        val r: Sent = app.api.post("/api/sessions/$id/messages", body)
        return if (r.status == "new") r.session else null
    }

    suspend fun upload(name: String, length: Long, type: String, open: () -> java.io.InputStream): Uploaded =
        app.api.upload("/api/sessions/$id/attachments", mapOf("name" to name), length, type, open)

    suspend fun cancel() { app.api.post<JsonElement>("/api/sessions/$id/cancel") }
    suspend fun interrupt() { app.api.post<JsonElement>("/api/sessions/$id/interrupt") }

    /** A new conversation with the messages up to `messageId`; returns its id. */
    suspend fun fork(messageId: Long): String = app.api.post<Created>("/api/sessions/$id/fork", mapOf("message_id" to messageId)).id

    suspend fun decide(a: Approval, reply: Reply) {
        decide(app, a, reply)
        reload()
    }
}
