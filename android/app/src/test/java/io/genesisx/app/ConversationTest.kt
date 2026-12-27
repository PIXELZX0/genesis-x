package io.genesisx.app

import io.genesisx.app.core.ConversationState
import io.genesisx.app.core.Effect
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.SessionDetail
import io.genesisx.app.core.Step
import io.genesisx.app.core.TranscriptItem
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ConversationTest {
    private fun ev(s: String) = GXJson.parseToJsonElement(s) as JsonObject

    private fun ConversationState.feed(vararg events: String): ConversationState = events.fold(this) { st, e -> st.apply(ev(e)).first }

    private val detail = GXJson.decodeFromString(SessionDetail.serializer(), """
        {"id":"s1","agent":{"id":"a1","name":"bot"},"status":"idle","messages":[
          {"id":1,"role":"user","content":[{"type":"text","text":"list files"}]},
          {"id":2,"role":"assistant","content":[{"type":"opaque","raw":{"type":"thinking","thinking":"use ls"}},{"type":"tool_use","id":"t1","name":"bash","input":{"command":"ls"}}]},
          {"id":3,"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"a b"}],"is_error":false}]},
          {"id":4,"role":"assistant","content":[{"type":"text","text":"Two files: a and b."}]}
        ]}
    """.trimIndent())

    @Test fun storedTurnFoldsStepsAndKeepsTheAnswerOut() {
        val st = ConversationState().load(detail)
        val items = st.transcript(actions = true)
        assertTrue(items[0] is TranscriptItem.User)
        val steps = items[1] as TranscriptItem.Steps
        assertEquals(listOf("Thinking", "Tool"), steps.steps.map { it::class.simpleName })
        assertEquals(false, steps.active)
        assertEquals("Two files: a and b.", (items[2] as TranscriptItem.Text).text)
        assertTrue(items[3] is TranscriptItem.Actions)
        assertEquals(false, st.results["t1"]?.second)
    }

    @Test fun subagentResultTakesThePlaceOfStillWorking() {
        fun result(id: Int, text: String) = """{"type":"message","message":{"id":$id,"role":"user","content":[{"type":"tool_result","tool_use_id":"d","content":[{"type":"text","text":"$text"}],"is_error":false}]}}"""
        val st = ConversationState().load(detail).feed(result(5, "This subagent is still working. Its result comes later."))
        assertEquals(null, st.results["d"])
        assertEquals("Yuna finished", st.feed(result(6, "Yuna finished")).results["d"]?.first?.first()?.text)
    }

    @Test fun voiceMessageIsASentFile() {
        val st = ConversationState().load(detail).feed(
            """{"type":"message","message":{"id":5,"role":"assistant","content":[{"type":"tool_use","id":"v","name":"speak","input":{"text":"Done."}}]}}""",
        )
        assertTrue(st.transcript(actions = false).last() is TranscriptItem.SentFiles)
    }

    @Test fun liveEventsStreamThenSettle() {
        var st = ConversationState().load(detail).feed(
            """{"type":"status","status":"running"}""",
            """{"type":"thinking_delta","text":"hmm"}""",
            """{"type":"tool_call","id":"t2","name":"read_file","input":{"path":"a"},"vm":"box"}""",
        )
        assertTrue(st.busy)
        var items = st.transcript(actions = true)
        // No copy and fork row while the last turn runs.
        val live = items.last() as TranscriptItem.Steps
        assertTrue(live.active)
        assertTrue(live.steps.any { it is Step.Tool && it.id == "t2" })
        assertEquals("box", st.usedVms.single())

        // The model's turn is stored before its tools finish; then the next turn streams.
        st = st.feed(
            """{"type":"message","message":{"id":5,"role":"assistant","content":[{"type":"tool_use","id":"t2","name":"read_file","input":{"path":"a"}}]}}""",
            """{"type":"tool_result","id":"t2","text":"x","is_error":true,"duration_ms":12}""",
            """{"type":"text_delta","text":"Done"}""",
        )
        assertEquals(true, st.live["t2"]?.result?.isError)
        items = st.transcript(actions = true)
        assertEquals("Done", (items.last() as TranscriptItem.Text).text)

        val (end, effect) = st.apply(ev("""{"type":"done"}"""))
        assertEquals(Effect.Reload, effect)
        assertEquals("", end.streaming)
    }

    @Test fun approvalsAndArtifactsAskTheScreen() {
        val st = ConversationState()
        assertEquals(Effect.Reload, st.apply(ev("""{"type":"approval"}""")).second)
        assertEquals(Effect.OpenArtifact("x1"), st.apply(ev("""{"type":"artifact","artifact":{"id":"x1"}}""")).second)
    }

    @Test fun steerQueueAddsAndDelivers() {
        val st = ConversationState().feed(
            """{"type":"steer","item":{"id":7,"content":[{"type":"text","text":"also b"}]}}""",
            """{"type":"steer","item":{"id":7,"content":[{"type":"text","text":"also b"}]}}""",
        )
        assertEquals(1, st.inbox.size)
        assertEquals(0, st.feed("""{"type":"steer_delivered","ids":[7]}""").inbox.size)
    }
}
