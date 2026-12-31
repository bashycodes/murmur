package dev.murmur.data

import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A1/A2: every status line, the mic row and the privacy footer come from the Functions map. */
class FunctionStatusTest {
    private fun d(vararg m: Pair<Fn, Engine>) = DevSettings.defaults().copy(functions = m.toMap())

    private fun leaves(d: DevSettings, web: List<String> = emptyList()) = FunctionStatus.leaves(d, web).joinToString("\n") { it.text }

    @Test fun lineNamesTheEngineAndItsModelWithoutTheRulesFallback() {
        val or = d(Fn.CLEANUP to Engine.OPENROUTER)
        val model = or.cloud.cleanup.model.substringAfter('/')
        assertEquals("AI cleanup: OpenRouter · $model", FunctionStatus.line(Fn.CLEANUP, or))
        assertFalse("rules" in FunctionStatus.line(Fn.CLEANUP, or))
        assertEquals("OpenRouter · " + or.cloud.stt.model.substringAfter('/'), FunctionStatus.text(Fn.SPEECH, d(Fn.SPEECH to Engine.OPENROUTER)))
        assertEquals("This phone", FunctionStatus.text(Fn.CLEANUP, d(Fn.CLEANUP to Engine.DEVICE)))
        // No choice reads as Off; Calls always run on the phone.
        assertEquals("Off", FunctionStatus.text(Fn.CLEANUP, d()))
        assertEquals("This phone", FunctionStatus.text(Fn.CALLS, d()))
        val own = d(Fn.CLEANUP to Engine.OWN_AI).let { it.copy(cloud = it.cloud.copy(customCleanup = it.cloud.customCleanup.copy(model = "qwen3-8b"))) }
        assertEquals("AI server · qwen3-8b", FunctionStatus.text(Fn.CLEANUP, own))
        assertEquals("AI server", FunctionStatus.text(Fn.READ_ALOUD, own.copy(functions = mapOf(Fn.READ_ALOUD to Engine.OWN_AI))))
    }

    @Test fun usedByListsTheFunctionsOnAnEngine() {
        val m = d(Fn.SPEECH to Engine.DEVICE, Fn.READ_ALOUD to Engine.SERVER)
        assertEquals(listOf(Fn.READ_ALOUD), FunctionStatus.usedBy(m, Engine.SERVER))
        assertEquals(emptyList<Fn>(), FunctionStatus.usedBy(m, Engine.OPENROUTER))
        assertEquals(listOf(Fn.SPEECH, Fn.CALLS), FunctionStatus.usedBy(m, Engine.DEVICE))
    }

    /** Every place, number of recordings, "keep nothing" and debug audio: each sentence is true for its row. */
    @Test fun whereSpeechGoesAndWhatIsKeptAreTwoFacts() {
        val goes = mapOf(
            null to "Speech to text is off.", Engine.OFF to "Speech to text is off.", Engine.DEVICE to "Speech stays on this phone.",
            Engine.SERVER to "Speech is sent to the Murmur server.", Engine.OPENROUTER to "Speech is sent to OpenRouter.",
        )
        for ((e, where) in goes) for (n in listOf(0, 20)) for (keep in Retention.entries) for (debug in listOf(false, true)) {
            val m = if (e == null) d() else d(Fn.SPEECH to e, Fn.HEBREW_SPEECH to e)
            val s = Settings(retryAudioKeep = n, retention = keep)
            val kept = if (n == 0 || keep == Retention.NEVER) (if (debug) "Murmur keeps only debug audio on this phone." else "Murmur keeps no recordings.")
            else "Murmur keeps the newest 20 recordings${if (debug) " and debug audio" else ""} on this phone."
            assertEquals(where, FunctionStatus.speechGoes(m))
            assertEquals(kept, FunctionStatus.recordingsKept(s, debug))
            assertEquals("the setup says nothing of a job that is off", if (e == null || e == Engine.OFF) kept else "$where $kept", FunctionStatus.mic(m, s, debug))
        }
    }

    @Test fun hebrewIsNamedOnlyWhenItGoesElsewhere() {
        fun goes(speech: Engine, hebrew: Engine) = FunctionStatus.speechGoes(d(Fn.SPEECH to speech, Fn.HEBREW_SPEECH to hebrew))
        assertEquals("Speech stays on this phone. Hebrew speech is sent to the Murmur server.", goes(Engine.DEVICE, Engine.SERVER))
        assertEquals("Speech is sent to OpenRouter. Hebrew speech stays on this phone.", goes(Engine.OPENROUTER, Engine.DEVICE))
        assertEquals("Speech is sent to the Murmur server. Hebrew speech is off.", goes(Engine.SERVER, Engine.OFF))
        assertEquals("Speech is sent to the Murmur server.", goes(Engine.SERVER, Engine.SERVER))
        assertEquals("no choice of its own: it goes along", "Speech is sent to the Murmur server.", FunctionStatus.speechGoes(d(Fn.SPEECH to Engine.SERVER)))
    }

    /** The microphone row is one line, and still names both places. */
    @Test fun theMicRowStaysShortWhenHebrewGoesElsewhere() {
        val places = listOf(Engine.OFF, Engine.DEVICE, Engine.SERVER, Engine.OPENROUTER)
        for (a in places) for (b in places - a) for (n in listOf(0, 1, RetryLogic.MAX_KEEP)) for (debug in listOf(false, true)) {
            val t = FunctionStatus.mic(d(Fn.SPEECH to a, Fn.HEBREW_SPEECH to b), Settings(retryAudioKeep = n), debug)
            assertTrue(t, t.length <= 100)
        }
        assertEquals(
            "Speech: Murmur server. Hebrew: OpenRouter. Murmur keeps the newest 20 recordings and debug audio.",
            FunctionStatus.mic(d(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.OPENROUTER), Settings(retryAudioKeep = 20), true),
        )
    }

    @Test fun footerListsWhatLeavesThePhone() {
        assertEquals("Nothing leaves this phone", leaves(d(Fn.SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.OFF)))
        assertEquals(
            "Speech is sent to the Murmur server.\nSent to OpenRouter: AI cleanup and Commands & plugins",
            leaves(d(Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OPENROUTER, Fn.COMMANDS to Engine.OPENROUTER, Fn.TRANSLATE to Engine.DEVICE)),
        )
        assertEquals("Hebrew speech is sent to the Murmur server.\nSpeech is sent to OpenRouter.",
            leaves(d(Fn.SPEECH to Engine.OPENROUTER, Fn.HEBREW_SPEECH to Engine.SERVER)))
        assertEquals("Speech is sent to the Murmur server.", leaves(d(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER)))
        assertEquals("Sent to the Murmur server: Speech to text and Read aloud", leaves(d(Fn.SPEECH to Engine.SERVER, Fn.READ_ALOUD to Engine.SERVER)))
        assertEquals("Sent to the AI server: Read aloud", leaves(d(Fn.READ_ALOUD to Engine.OWN_AI)))
    }

    @Test fun eachFooterLineKnowsTheJobItComesFrom() {
        fun jobs(d: DevSettings) = FunctionStatus.leaves(d, listOf("Tasks")).map { it.job to it.plugins }
        assertEquals(
            listOf(Fn.HEBREW_SPEECH to false, Fn.CLEANUP to false, null to true),
            jobs(d(Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OPENROUTER, Fn.COMMANDS to Engine.OPENROUTER)),
        )
        assertEquals("nothing to open", listOf(null to false), FunctionStatus.leaves(d(Fn.SPEECH to Engine.DEVICE)).map { it.job to it.plugins })
    }

    @Test fun webhookPluginsCountAsLeaving() {
        val rows = listOf(
            PluginRow("1", "Tasks", enabled = true, sink = "webhook", host = "hooks.example.com"),
            PluginRow("2", "Off hook", enabled = false, sink = "webhook"),
            PluginRow("3", "Paste", enabled = true, sink = "paste"),
        )
        val web = FunctionStatus.webPlugins(rows)
        assertEquals(listOf("Tasks"), web)
        val local = d(Fn.SPEECH to Engine.DEVICE)
        assertEquals("Plugins send to web addresses: Tasks", leaves(local, web))
        assertFalse("example.com" in leaves(local, web))
    }

    @Test fun noChoicesYetIsNeutral() {
        // Unmigrated: the router still uses the old settings, so never "Nothing leaves this phone".
        val t = leaves(d())
        assertEquals("Pick where things run in Settings", t)
        assertFalse("Nothing leaves" in leaves(d(), listOf("Tasks")))
    }

    @Test fun everyFooterLineFitsOneShortLine() {
        val all = DevSettings.defaults().copy(functions = Fn.entries.filter { it != Fn.CALLS && it != Fn.READ_ALOUD }.associateWith { Engine.OPENROUTER })
        val line = leaves(all)
        assertTrue(line, line.length <= 90 && line.startsWith("Sent to OpenRouter: ") && line.endsWith(" more"))
        val many = leaves(d(Fn.SPEECH to Engine.DEVICE), (1..9).map { "Plugin number $it" })
        assertTrue(many, many.length <= 90)
    }
}
