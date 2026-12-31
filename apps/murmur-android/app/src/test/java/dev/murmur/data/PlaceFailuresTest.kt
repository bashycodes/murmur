package dev.murmur.data

import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PlaceFailuresTest {
    private val f = PlaceFailures()
    private val away = DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.OPENROUTER, Fn.CLEANUP to Engine.OPENROUTER))
    private val phone = DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.DEVICE))

    private fun row(status: String, reason: String? = null) =
        HistoryRow(0, 1, "com.example.notes", status, "hello", if (status == "ERROR") "" else "Hello.", false, 1_000, fallbackReason = reason, route = "remote")

    @Test fun anErrorSetsSpeechAndTheNextGoodOneThereClearsIt() {
        f.after(away, row("ERROR", "The speech engine stopped."), hebrew = false, 7)
        assertEquals(PlaceFailure(Fn.SPEECH, Engine.SERVER, "The speech engine stopped.", 7), f.speech.value)
        f.after(away, row("RAW_TRANSCRIPT"), hebrew = true, 8)
        assertEquals("Hebrew ran in another place", Engine.SERVER, f.speech.value?.engine)
        f.after(away, row("RAW_TRANSCRIPT"), hebrew = false, 9)
        assertNull(f.speech.value)
        f.after(away, row("ERROR"), hebrew = true, 10)
        assertEquals(PlaceFailure(Fn.HEBREW_SPEECH, Engine.OPENROUTER, FailReason.OTHER, 10), f.speech.value)
    }

    /** Text an automation app sent to a plugin is saved as a transcript, but nothing was transcribed. */
    @Test fun textThatWasNeverSpokenClearsNothing() {
        f.after(away, row("ERROR", "x"), hebrew = false, 1)
        f.after(away, row("RAW_TRANSCRIPT").copy(route = null), hebrew = false, 2)
        assertEquals(1L, f.speech.value?.atMs)
    }

    @Test fun anAiErrorSetsCleanupAndFormattedTextClearsIt() {
        f.after(away, row("RAW_TRANSCRIPT", "llm_error:no_key"), hebrew = false, 7)
        assertEquals(PlaceFailure(Fn.CLEANUP, Engine.OPENROUTER, "OpenRouter gave an error.", 7), f.cleanup.value)
        assertNull(f.speech.value)
        for (t in listOf("llm_timeout", "llm_error:timeout")) f.after(away, row("RAW_TRANSCRIPT", t), hebrew = false, 8)
        assertEquals("a timeout changes nothing", 7L, f.cleanup.value?.atMs)
        f.after(away, row("RAW_TRANSCRIPT", "llm_error:auth_failed"), hebrew = false, 8)
        assertEquals("Key rejected.", f.cleanup.value?.reason)
        f.after(away, row("FORMATTED"), hebrew = false, 9)
        assertNull(f.cleanup.value)
    }

    @Test fun timeoutsCommandsAndThisPhoneChangeNothing() {
        f.after(away, row("ERROR", FailReason.TIMEOUT), hebrew = false, 1)
        f.after(away, row("RAW_TRANSCRIPT", "llm_timeout"), hebrew = false, 1)
        f.after(away, row(HistoryRow.COMMAND, "llm_error:no_key"), hebrew = false, 1)
        f.after(phone, row("ERROR", "x"), hebrew = false, 1)
        f.after(phone, row("RAW_TRANSCRIPT", "llm_error:x"), hebrew = false, 1)
        assertNull(f.speech.value); assertNull(f.cleanup.value)
        f.after(away, row("ERROR", "x"), hebrew = false, 2)
        f.after(phone, row("FORMATTED"), hebrew = false, 3)
        assertEquals(2L, f.speech.value?.atMs)
    }

    @Test fun clearIsForOnePlace() {
        f.after(away, row("ERROR", "x"), hebrew = false, 1)
        f.after(away, row("RAW_TRANSCRIPT", "llm_error:no_key"), hebrew = true, 1)
        f.clear(Engine.SERVER)
        assertNull(f.speech.value)
        assertEquals(Engine.OPENROUTER, f.cleanup.value?.engine)
        f.clear(Engine.OPENROUTER)
        assertNull(f.cleanup.value)
    }

    @Test fun hebrewHasARowOnlyWhileItsPlaceDiffersAndMatters() {
        fun shown(speech: Engine, hebrew: Engine, inUse: Boolean) =
            Functions.hebrewShown(phone.copy(functions = mapOf(Fn.SPEECH to speech, Fn.HEBREW_SPEECH to hebrew)), inUse)
        for (e in listOf(Engine.DEVICE, Engine.SERVER)) for (u in listOf(true, false)) assertEquals("same place", false, shown(e, e, u))
        assertEquals("on this phone, and nobody speaks it", false, shown(Engine.SERVER, Engine.DEVICE, false))
        assertEquals(true, shown(Engine.SERVER, Engine.DEVICE, true))
        assertEquals("it leaves the phone", true, shown(Engine.DEVICE, Engine.SERVER, false))
    }
}
