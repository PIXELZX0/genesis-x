package io.genesisx.app

import io.genesisx.app.core.AnswerDraft
import io.genesisx.app.core.GXClient
import io.genesisx.app.core.GXJson
import io.genesisx.app.core.askedQuestions
import io.genesisx.app.core.toolSummary
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The questions of ask_user, and the answers sent back. */
class QuestionTest {
    private val input = GXJson.parseToJsonElement(
        """{"questions":[{"question":"Which?","options":[{"label":"A","description":"first"},{"label":"B"}]},{"question":"When?","options":[{"label":"Now"},{"label":"Later"}],"multiple":true}]}""",
    ).jsonObject

    @Test fun readsTheQuestions() {
        val q = askedQuestions(input)
        assertEquals(listOf("Which?", "When?"), q.map { it.question })
        assertEquals("first", q[0].options[0].description)
        assertEquals(true, q[1].multiple)
        assertEquals("Which? · When?", toolSummary("ask_user", input))
    }

    @Test fun oneAnswerReplacesTheOther() {
        val d = AnswerDraft().pick("A", false).pick("B", false)
        assertEquals(listOf("B"), d.selected)
        val other = d.pickOther(false)
        assertTrue(other.selected.isEmpty())
        assertFalse(other.given)
        assertEquals("""{"selected":[],"text":"C"}""", GXClient.toJson(other.copy(text = " C ").body()).toString())
        // Back to an option: what was written is left out.
        assertEquals("""{"selected":["A"]}""", GXClient.toJson(other.copy(text = "C").pick("A", false).body()).toString())
    }

    @Test fun severalAnswersAddUp() {
        val d = AnswerDraft().pick("Now", true).pick("Later", true).pickOther(true).copy(text = "Sunday")
        assertEquals("""{"selected":["Now","Later"],"text":"Sunday"}""", GXClient.toJson(d.body()).toString())
        assertEquals(listOf("Later"), d.pick("Now", true).selected)
    }
}
