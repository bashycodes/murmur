package dev.murmur.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** D180: a plugin run's trace for History, its JSON and its redaction. */
class PluginTraceTest {
    @Test fun roundTripsThroughJson() {
        val t = PluginTrace(
            "Shopping list", PluginTrace.Auto("Shopping list", 820), "Your AI server",
            listOf(
                PluginTrace.Step(PluginTrace.AI_FIELDS_BY_AUTO, true, fields = listOf("item" to "milk")),
                PluginTrace.Step("Sends to hooks.example.com", false, 1_240, "Webhook failed (HTTP 500)"),
            ),
        )
        assertEquals(t, PluginTrace.parse(t.toJson()))
        assertEquals(PluginTrace("Auto", PluginTrace.Auto(null, 5, "no AI")), PluginTrace.parse(PluginTrace("Auto", PluginTrace.Auto(null, 5, "no AI")).toJson()))
    }

    @Test fun oldOrBrokenRowsHaveNone() {
        assertNull(PluginTrace.parse(null))
        assertNull(PluginTrace.parse("not json"))
        assertNull(PluginTrace.parse("{}"))
    }

    @Test fun redactKeepsOnlyTheHostOfAUrlAndMasksKeys() {
        assertEquals("failed at https://hooks.example.com/…", PluginTrace.redact("failed at https://user:pw@hooks.example.com/api/webhook/abc123?token=s3cret"))
        assertEquals("Authorization: …", PluginTrace.redact("Authorization: s3cret"))
        assertEquals("Bearer … rejected", PluginTrace.redact("Bearer abc.def-123 rejected"))
        assertEquals("token=…", PluginTrace.redact("token=s3cret"))
        assertEquals("Buy a key ring", PluginTrace.redact("Buy a key ring"))
        assertEquals("posted to hooks.example.com/…", PluginTrace.redact("posted to hooks.example.com/api/webhook/abc123"))
        assertEquals("ask ann@example.com about it", PluginTrace.redact("ask ann@example.com about it"))
    }

    @Test fun fieldsShowNullsAsADashAndAreRedacted() {
        assertEquals(
            listOf("due" to "—", "link" to "https://example.com/…", "title" to "Call the plumber"),
            PluginTrace.fields("""{"title":"Call the plumber","due":null,"link":"https://example.com/a?key=1"}""").sortedBy { it.first },
        )
        assertEquals(emptyList<Pair<String, String>>(), PluginTrace.fields(null))
        assertEquals("values are kept as read, but for links and tokens", listOf("note" to "the gate code: 1234, token=…"),
            PluginTrace.fields("""{"note":"the gate code: 1234, token=abc"}"""))
    }

    @Test fun storedTextsAreCapped() {
        val long = "x".repeat(2_000)
        val t = PluginTrace.parse(PluginTrace("P", steps = listOf(PluginTrace.Step("Out", false, error = long, fields = listOf("f" to long)))).toJson())!!
        assertEquals(PluginTrace.MAX_CHARS, t.steps[0].error!!.length)
        assertEquals(PluginTrace.MAX_CHARS, t.steps[0].fields[0].second.length)
    }

    @Test fun theEngineIsCommandsChoiceOnFunctions() {
        assertEquals("OpenRouter", PluginTrace.engineName(DevSettings(allowServer = true, allowClient = true, functions = mapOf(Functions.Fn.COMMANDS to Functions.Engine.OPENROUTER, Functions.Fn.CLEANUP to Functions.Engine.DEVICE))))
        assertEquals("Off", PluginTrace.engineName(DevSettings(allowServer = true, allowClient = true, functions = mapOf(Functions.Fn.COMMANDS to Functions.Engine.OFF))))
        assertNull(PluginTrace.engineName(DevSettings(allowServer = true, allowClient = true)))
    }
}
