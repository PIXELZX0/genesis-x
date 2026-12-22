package io.genesisx.app

import io.genesisx.app.core.GXJson
import io.genesisx.app.core.callFields
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

/** What an approval shows of a call: all of it, with who and what before the long text. */
class CallFieldsTest {
    private fun fields(json: String) = callFields(GXJson.parseToJsonElement(json).jsonObject)

    @Test fun ordersAndKeepsEverything() {
        val long = "x".repeat(5000)
        val f = fields("""{"body":"$long","subject":"Q3","to":["a@x.io","b@x.io"],"cc":[],"reply_to":null,"urgent":true}""")
        assertEquals(listOf("to", "subject", "urgent", "body"), f.map { it.first })
        assertEquals("a@x.io, b@x.io", f.first().second)
        assertEquals(long, f.last().second)
    }

    @Test fun nestedValuesStayReadable() {
        assertEquals(listOf("args" to """{"id":1}"""), fields("""{"args":{"id":1},"none":{}}"""))
    }
}
