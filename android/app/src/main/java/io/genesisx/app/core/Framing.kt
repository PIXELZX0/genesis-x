package io.genesisx.app.core

/**
 * What the server puts in front of a message: the message it replies to, or a message
 * forwarded from elsewhere. Each is a text block of its own, and the app shows it as a
 * quote instead of the tags.
 */
sealed interface Framing {
    val from: String
    val text: String

    data class Reply(val message: Long, override val from: String, override val text: String) : Framing
    data class Forwarded(override val from: String, val at: String, override val text: String) : Framing

    companion object {
        /** The framing a text block is, or null when it is words someone wrote. */
        fun parse(text: String): Framing? {
            block(text, "reply_to")?.let { (a, body) ->
                val id = a["message"]?.toLongOrNull(); val from = a["from"]
                if (id != null && from != null) return Reply(id, from, body)
            }
            block(text, "forwarded")?.let { (a, body) -> a["from"]?.let { return Forwarded(it, a["at"] ?: "", body) } }
            return null
        }

        /** What the agent is told when `/new` starts a session: the app never shows it. */
        fun isSessionStart(text: String) = text.startsWith("<session_start>")

        /** `<tag a="…" b="…">\n body \n</tag>`, the whole text and nothing else. */
        private fun block(raw: String, tag: String): Pair<Map<String, String>, String>? {
            val s = raw.trim()
            if (!s.startsWith("<$tag ") || !s.endsWith("</$tag>")) return null
            val headEnd = s.indexOf(">\n").takeIf { it >= 0 } ?: return null
            val head = s.substring(tag.length + 2, headEnd)
            val closing = s.length - (tag.length + 3)
            if (headEnd + 2 > closing) return null
            return attrs(head) to s.substring(headEnd + 2, closing).removeSuffix("\n")
        }

        internal fun attrs(head: String): Map<String, String> {
            val out = mutableMapOf<String, String>()
            var rest = head
            while (true) {
                val eq = rest.indexOf("=\"").takeIf { it >= 0 } ?: break
                val key = rest.substring(0, eq).trim()
                val after = rest.substring(eq + 2)
                val close = after.indexOf('"').takeIf { it >= 0 } ?: break
                out[key] = after.substring(0, close)
                rest = after.substring(close + 1)
            }
            return out
        }
    }
}

/**
 * Who wrote a message, as the server puts it in front of it (the `message` tool): another
 * agent, or the agent itself from another of its sessions. The header is a text block of
 * its own; the message's text is the block after it.
 */
sealed interface Sender {
    data class Agent(val from: String, val conversation: String, val hops: Int) : Sender
    data class Sent(val session: String, val kind: String, val title: String) : Sender

    companion object {
        fun parse(text: String): Sender? {
            head(text, "agent_message")?.let { a ->
                val from = a["from"]; val conv = a["conversation"]
                if (from != null && conv != null) return Agent(from, conv, a["hops"]?.toIntOrNull() ?: 0)
            }
            head(text, "sent_from")?.let { a -> a["session"]?.let { return Sent(it, a["kind"] ?: "", a["title"] ?: "") } }
            return null
        }

        private fun head(s: String, tag: String): Map<String, String>? {
            if (!s.startsWith("<$tag ") || !s.endsWith(">") || s.contains('\n')) return null
            return Framing.attrs(s.substring(tag.length + 2, s.length - 1))
        }
    }
}

/** A message another agent wrote, inside a user message. */
data class AgentWrote(val from: String, val conversation: String, val text: String)

/** What the agent sent here from another of its sessions. */
data class SentFrom(val session: String, val kind: String, val title: String, val text: String)

/** The messages other agents wrote in this user message, and the rest of it: what a person wrote. */
fun ChatMessage.fromAgents(): Pair<List<AgentWrote>, ChatMessage> {
    val agents = mutableListOf<AgentWrote>()
    val rest = mutableListOf<Block>()
    var i = 0
    while (i < blocks.size) {
        val tx = blocks[i].text
        val sender = tx?.let(Sender::parse)
        if (sender is Sender.Agent) {
            var text = ""
            val next = blocks.getOrNull(i + 1)?.text
            if (next != null && Sender.parse(next) == null) { text = next; i++ }
            agents += AgentWrote(sender.from, sender.conversation, text)
        } else rest += blocks[i]
        i++
    }
    return agents to ChatMessage.of(id, role, rest)
}

/** What the agent sent here from another of its sessions, when this is that. */
val ChatMessage.sentFrom: SentFrom?
    get() {
        for (b in blocks) {
            val s = b.text?.let(Sender::parse) as? Sender.Sent ?: continue
            val text = blocks.mapNotNull { it.text }.filter { Sender.parse(it) == null }.joinToString("\n\n")
            return SentFrom(s.session, s.kind, s.title, text)
        }
        return null
    }

/** The reply quote and forwarded messages in front of this message. */
val ChatMessage.framing: List<Framing> get() = blocks.mapNotNull { it.text?.let(Framing::parse) }

/** The words someone wrote, without the framing blocks. */
val ChatMessage.ownTexts: List<String>
    get() = blocks.mapNotNull { it.text }.filter { Framing.parse(it) == null && Sender.parse(it) == null && !Framing.isSessionStart(it) }
