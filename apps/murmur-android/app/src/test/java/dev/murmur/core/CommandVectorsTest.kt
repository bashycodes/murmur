package dev.murmur.core

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * [CommandOutcome.decode] against murmur-core's Command Mode wire vectors
 * (crates/murmur-core/fixtures/command/command_results.json, on the test classpath; the Rust
 * test crates/murmur-core/tests/command_vectors.rs checks the encoder against the same file).
 */
class CommandVectorsTest {
    private val fixture by lazy {
        JSONObject(javaClass.classLoader!!.getResource("command/command_results.json")!!.readText())
    }

    @Test fun everyVectorDecodesToItsOutcome() {
        val cases = fixture.getJSONArray("cases")
        val kinds = mutableSetOf<String>()
        var answers = 0
        var speaks = 0
        for (i in 0 until cases.length()) {
            val c = cases.getJSONObject(i)
            val input = c.getJSONObject("input")
            val want = c.getJSONObject("json")
            val got = CommandOutcome.decode(want.toString())
            if (input.has("ok")) {
                assertEquals(CommandOutcome.Text(input.getString("ok")), got)
            } else if (input.has("answer")) {
                assertEquals(CommandOutcome.Answer(input.getString("answer")), got)
                answers++
            } else if (input.has("speak")) {
                assertEquals(CommandOutcome.Speak(input.getString("speak")), got)
                speaks++
            } else {
                got as CommandOutcome.Failed
                assertEquals(input.getString("err"), got.kind)
                assertEquals(want.getString("error"), got.message)
                kinds += got.kind
            }
        }
        val all = setOf(
            CommandOutcome.NO_INSTRUCTION, CommandOutcome.SELECTION_TOO_LONG, CommandOutcome.NO_LLM,
            CommandOutcome.SELECTION_NOT_ALLOWED, CommandOutcome.TIMEOUT, CommandOutcome.EMPTY,
            CommandOutcome.LANGUAGE_CHANGED, CommandOutcome.BACKEND, CommandOutcome.UNAVAILABLE,
        )
        assertEquals("the Kotlin kind constants are the core's", all, kinds)
        assertTrue("an answer to a question has a vector", answers > 0)
        assertTrue("read aloud has a vector", speaks > 0)
    }

    @Test fun theShellsNoLlmTextIsTheCores() {
        val cases = fixture.getJSONArray("cases")
        val noLlm = (0 until cases.length()).map { cases.getJSONObject(it).getJSONObject("json") }
            .first { it.optString("kind") == CommandOutcome.NO_LLM }
        assertEquals(noLlm.getString("error"), CommandOutcome.NO_LLM_MESSAGE)
    }

    /** D78: the pill names the active Cloud provider (and LiteLLM's host), else "the cloud". */
    @Test fun theSelectionRefusalNamesTheActiveProvider() {
        val cases = fixture.getJSONArray("cases")
        val refusals = (0 until cases.length()).map { cases.getJSONObject(it) }
            .filter { it.getJSONObject("input").optString("err") == CommandOutcome.SELECTION_NOT_ALLOWED }
            .associate { it.getJSONObject("input").optString("to") to CommandOutcome.decode(it.getJSONObject("json").toString()) }
        assertEquals(setOf("OpenRouter", "LiteLLM (10.0.0.5)", ""), refusals.keys)
        for ((to, got) in refusals) {
            got as CommandOutcome.Failed
            val where = to.ifEmpty { "the cloud" }
            assertTrue(got.message, got.message.startsWith("Command Mode would send the selection to $where:"))
        }
        assertTrue(!(refusals.getValue("LiteLLM (10.0.0.5)") as CommandOutcome.Failed).message.contains("OpenRouter"))
        assertTrue(!CommandOutcome.NO_LLM_MESSAGE.contains("OpenRouter"))
    }

    @Test fun speakWithoutALanguageStillSpeaks() {
        assertEquals(CommandOutcome.Speak(""), CommandOutcome.decode("""{"ok":true,"speak":{}}"""))
        assertTrue(CommandOutcome.decode("""{"ok":true,"speak":"he"}""") is CommandOutcome.Failed)
    }

    /** The decoder before read aloud (main at 51aa098c), verbatim in shape: it must not write a speak reply. */
    private fun oldDecode(json: String): CommandOutcome {
        val o = JSONObject(json)
        val text = o.optString("text", "")
        val answer = o.optString("answer", "")
        return if (o.optBoolean("ok") && text.isNotEmpty()) CommandOutcome.Text(text)
        else if (o.optBoolean("ok") && answer.isNotEmpty()) CommandOutcome.Answer(answer)
        else if (o.optBoolean("ok")) CommandOutcome.Failed(CommandOutcome.EMPTY, "AI returned no text")
        else CommandOutcome.Failed(o.optString("kind", CommandOutcome.BACKEND), o.optString("error", ""))
    }

    @Test fun anOldDecoderWritesNothingForASpeakReply() {
        val cases = fixture.getJSONArray("cases")
        val speaks = (0 until cases.length()).map { cases.getJSONObject(it) }.filter { it.getJSONObject("input").has("speak") }
        assertTrue(speaks.isNotEmpty())
        for (c in speaks) assertTrue(c.toString(), oldDecode(c.getJSONObject("json").toString()) is CommandOutcome.Failed)
    }

    @Test fun garbageNeverWritesText() {
        for (bad in listOf(null, "", "not json", """{"ok":true}""", """{"ok":true,"text":""}""", """{"ok":true,"answer":""}""", "{}")) {
            assertTrue(bad.toString(), CommandOutcome.decode(bad) is CommandOutcome.Failed)
        }
    }
}
