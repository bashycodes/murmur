package dev.murmur.bubble

import dev.murmur.session.DictationHint
import dev.murmur.session.DictationState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PreviewLogicTest {
    private val rec = DictationState.Recording(false, 0)

    @Test fun partialWhileRecordingDimWhileProcessing() {
        assertEquals(PreviewContent.Line("hello there", false), PreviewContent.line(rec, " hello  there ", null, true))
        assertEquals(PreviewContent.Line("hello", true), PreviewContent.line(DictationState.Processing(false, 0), "hello", null, true))
        assertNull(PreviewContent.line(DictationState.Ready, "hello", null, true))
        assertNull(PreviewContent.line(rec, "hello", null, enabled = false))
    }

    @Test fun aCommandAlwaysSaysItIsACommand() {
        val cmd = DictationState.Recording(false, 0, command = true)
        assertEquals(PreviewContent.Line(PreviewContent.COMMAND_LISTENING, false), PreviewContent.line(cmd, null, null, enabled = false))
        assertEquals("instruction hidden with the preview off", PreviewContent.COMMAND_LISTENING, PreviewContent.line(cmd, "make it", null, false)!!.text)
        assertEquals("Command: make it shorter", PreviewContent.line(cmd, "make it shorter", null, true)!!.text)
        assertEquals(PreviewContent.Line(PreviewContent.COMMAND_WORKING, true), PreviewContent.line(DictationState.Processing(false, 0, command = true), "x", null, true))
    }

    @Test fun hintsBeatPartials() {
        assertEquals(PreviewContent.CANT_HEAR, PreviewContent.line(rec, "x", DictationHint.NoSpeechYet, true)!!.text)
        assertEquals(PreviewContent.NO_SPEECH, PreviewContent.line(DictationState.Ready, null, DictationHint.NoSpeechDetected, false)!!.text)
    }

    @Test fun aFailedTranslationSaysWhy() {
        val line = { kind: String, target: String ->
            PreviewContent.line(DictationState.Ready, null, DictationHint.NotTranslated(kind, target), false)!!.text
        }
        assertEquals("Couldn't translate to Hebrew. Typed as said.", line("not_translated", "he"))
        assertEquals("a regional code names the language", "Couldn't translate to Hebrew. Typed as said.", line("not_translated", "he-IL"))
        assertEquals("target unknown", "Not translated. Typed as said.", line("not_translated", ""))
        assertEquals("Translation timed out. Typed as said.", line("timeout", "he"))
        assertEquals("No AI set up for translation.", line("no_llm", ""))
        for (other in listOf("backend", "empty", "no_text", "no_target", "text_too_long")) {
            assertEquals(other, "Not translated. Typed as said.", line(other, "he"))
        }        // D173: the engine that failed, named by the core.
        val why = "Translate is set to the Murmur server, which can't be reached."
        assertEquals(
            "$why Typed as said.",
            PreviewContent.line(DictationState.Ready, null, DictationHint.NotTranslated("engine", "he", message = why), false)!!.text,
        )
    }

    @Test fun tailKeepsNewestWords() {
        val long = (1..100).joinToString(" ") { "word$it" }
        val t = PreviewContent.tail(long, 40)
        assertTrue(t.startsWith("…word"))
        assertTrue(t.endsWith("word100"))
        assertTrue(t.length <= 40)
    }

    @Test fun placementAboveRightDocked() {
        val p = PreviewPlacement.place(bubbleX = 900, bubbleY = 1000, bubbleW = 160, bubbleH = 168, previewH = 100, screenW = 1080, gapPx = 24, topMarginPx = 100)
        assertEquals(PreviewPlacement.Place(true, 20, 876), p)
    }

    @Test fun placementBelowWhenNoRoomLeftDocked() {
        val p = PreviewPlacement.place(bubbleX = 60, bubbleY = 150, bubbleW = 168, bubbleH = 168, previewH = 100, screenW = 1080, gapPx = 24, topMarginPx = 100)
        assertEquals(PreviewPlacement.Place(false, 60, 342), p)
    }

    @Test fun theUsualPlaceSaysNothing() {
        val local = dev.murmur.core.SessionRoute("local")
        assertNull(RouteLabel.of(local, usual = "local"))
        assertEquals("via phone", RouteLabel.of(local, usual = "remote"))
        assertEquals("via phone · server unreachable", RouteLabel.of(local.copy(fallback = "disconnected"), usual = "local"))
        assertEquals(RouteLabel.LOADING_PHONE_MODEL, RouteLabel.of(local.copy(loading = true), usual = "local"))
        assertEquals("hello", PreviewContent.line(rec, "hello", null, true, null)!!.text)
        assertNull(PreviewContent.line(rec, null, null, true))
    }

    @Test fun liveRouteLabels() {
        assertEquals("via phone", RouteLabel.of(dev.murmur.core.SessionRoute("local")))
        assertEquals("via server", RouteLabel.of(dev.murmur.core.SessionRoute("remote", server = "100.64.0.10:7313")))
        assertEquals(
            "via OpenRouter (openai/gpt-transcribe)",
            RouteLabel.of(dev.murmur.core.SessionRoute("cloud", provider = "openrouter-1", model = "openai/gpt-transcribe")) { if (it == "openrouter-1") "OpenRouter" else null },
        )
        assertEquals("via phone · server unreachable", RouteLabel.of(dev.murmur.core.SessionRoute("local", fallback = "disconnected")))
        assertEquals(null, RouteLabel.of(null))
    }

    @Test fun routeLabelLeadsTheLineWhileRecordingAndProcessing() {
        assertEquals(PreviewContent.Line("via server", dim = true), PreviewContent.line(rec, null, null, true, route = "via server"))
        assertEquals(PreviewContent.Line("via server · ask not", dim = false), PreviewContent.line(rec, "ask not", null, true, route = "via server"))
        assertEquals(
            PreviewContent.Line("via phone · ask not", dim = true),
            PreviewContent.line(DictationState.Processing(false, 0), "ask not", null, true, route = "via phone"),
        )
        assertEquals("idle: no route", null, PreviewContent.line(DictationState.Ready, null, null, true, route = "via phone"))
    }

    @Test fun loadingPhoneModelLabel() {
        assertEquals("Loading phone model… · server unreachable", RouteLabel.of(dev.murmur.core.SessionRoute("local", fallback = "connect_failed", loading = true)))
        assertEquals("Loading phone model… · paused after failures", RouteLabel.of(dev.murmur.core.SessionRoute("local", fallback = "circuit_open", loading = true)))
    }

    @Test fun aCommandsAnswerIsTheCardWhateverThePreviewSetting() {
        val answer = DictationState.Error(DictationState.ErrorKind.CommandAnswer("It asks to move the meeting.\nTo Friday."))
        for (enabled in listOf(true, false)) {
            assertEquals(
                PreviewContent.Line("It asks to move the meeting.\nTo Friday.", dim = false, card = true),
                PreviewContent.line(answer, "stale partial", null, enabled),
            )
        }
        assertNull("other errors have no card", PreviewContent.line(DictationState.Error(DictationState.ErrorKind.MicUnavailable), null, null, true))
    }

    @Test fun aTextNotSeenYetIsShownAboveItsButtons() {
        fun failed(show: Boolean) = DictationState.Error(DictationState.ErrorKind.FailedToPaste("Running late.", show))
        assertEquals(PreviewContent.Line("Running late.", dim = false, card = true), PreviewContent.line(failed(true), null, null, false))
        assertNull(PreviewContent.line(failed(false), null, null, false))
    }

    @Test fun readingAloudShowsTheStartOfTheText() {
        val long = "word ".repeat(40)
        val l = PreviewContent.line(DictationState.Error(DictationState.ErrorKind.Speaking(long)), null, null, false)!!
        assertTrue(l.card && l.text.startsWith("Reading aloud: word word"))
        assertTrue(l.text.endsWith("…") && l.text.length <= "Reading aloud: ".length + PreviewContent.READING_CHARS + 1)
        assertEquals("Reading aloud: Short.", PreviewContent.reading(" Short.\n"))
        val paused = PreviewContent.line(DictationState.Error(DictationState.ErrorKind.Speaking("Short.", paused = true)), null, null, false)!!
        assertEquals("Paused: Short.", paused.text)
        val missing = DictationState.ErrorKind.Speaking("Short.", notice = "No Hebrew voice installed")
        assertEquals("No Hebrew voice installed · Reading aloud: Short.", PreviewContent.line(DictationState.Error(missing), null, null, false)!!.text)
    }
}
