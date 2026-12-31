package dev.murmur.data

import dev.murmur.core.CoreException
import dev.murmur.core.Lockout
import dev.murmur.core.RouterErrors
import dev.murmur.session.DictationController
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** D241: the reason a failed dictation keeps, and what a row without text shows. */
class FailReasonTest {
    @Test fun theRoutersSentenceIsKept() {
        for (why in listOf(
            "OpenRouter, which has no zero-retention provider for this model", "OpenRouter, which is out of credits",
            "OpenRouter, which refused the key", "the Murmur server, which refused the key", "the Murmur server, which can't be reached",
            "the AI server, which took too long", "this device, which has no model loaded",
        )) {
            val s = "Speech to text is set to $why."
            assertEquals(s, FailReason.of("server_unavailable", "server_unavailable: $s"))
            assertEquals("a start error has no prefix", s, FailReason.of(null, s))
        }
        for (s in listOf(
            "Hebrew speech is set to the Murmur server, which is busy.", "Speech to text has no engine chosen. Pick one in Settings › Functions.",
            "Speech to text is off. Choose where it runs in Settings.", "Hebrew speech needs your OK to send to OpenRouter. Pick it again in Settings.",
            "Speech to text needs your OK to send to OpenRouter — pick OpenRouter again in Settings › Functions.",
        )) assertEquals(s, FailReason.of("server_unavailable", s))
    }

    @Test fun theOtherWaysToFail() {
        for ((kind, message, want) in listOf(
            Triple(null, "local_not_ready: local model not loaded", "On-device speech model is not ready."),
            Triple(null, "server_not_configured: no server host set", "No server configured — set it up in Settings."),
            Triple("no_engine_enabled", "both off", "Dictation disabled — choose where it runs in Settings."),
            Triple("model_not_found", "model not found: /data/x.bin", "The speech model is missing on this phone."),
            Triple("load", "model load failed: bad magic", FailReason.NOT_LOADED),
            Triple(null, "${DictationController.PHONE_LOAD_FAILED}: out of memory", FailReason.NOT_LOADED),
            Triple(null, DictationController.LOAD_TIMEOUT, "The speech model took too long to load."),
            Triple("bad_config", "https:// is required for http://user:pw@example.com", RouterErrors.CLOUD_NEEDS_TLS + "."),
            Triple("bad_config", "bad host user:pw@example.com", "The engine settings aren't valid."),
            Triple(RouterErrors.THROTTLED, Lockout.text(42), "Too many wrong keys from this address."),
            Triple(null, Lockout.text(42), "Too many wrong keys from this address."),
        )) assertEquals(want, FailReason.of(kind, message))
    }

    /** Neither the detail in brackets nor a message nobody here wrote gets in: it can hold anything. */
    @Test fun noKeysAddressesOrDictatedText() {
        val secret = "https://user:sk-synthetic@example.com said (call the florist)"
        for (m in listOf(
            "server_unavailable: Speech to text is set to the Murmur server, which failed ($secret).",
            "server_unavailable: Speech to text is set to this device, which couldn't load its speech model ($secret).",
            "server_unavailable: connect_failed: $secret; failover failed", "error: $secret", "bad commit json: $secret",
            "model not found: $secret", "${DictationController.PHONE_LOAD_FAILED}: $secret", secret, "session superseded", "",
        )) {
            val r = FailReason.of(null, m)
            assertFalse(r, listOf("sk-", "user", "example", "florist", "(").any { it in r })
        }
        assertEquals("Speech to text is set to the Murmur server, which failed.", FailReason.of(null, "server_unavailable: Speech to text is set to the Murmur server, which failed ($secret)."))
        assertEquals(FailReason.OTHER, FailReason.of(CoreException("x").kind, null))
    }

    private fun row(status: String, reason: String? = null, text: String = "") =
        HistoryRow(1, 0, "com.example.notes", status, text, text, false, 1_500, fallbackReason = reason)

    @Test fun onlyADictationWithoutSpeechSaysSo() {
        val failed = row("ERROR", FailReason.TIMEOUT)
        for (show in listOf<(HistoryRow) -> String>(
            { ShellPages.cardText(it) }, { HistoryPages.cardText(it, false) }, { HistoryPages.cardText(it, true) },
            { HistoryPages.title(it, false) }, { HistoryView.text(it, false) },
        )) {
            assertEquals("Not transcribed. It took too long.", show(failed))
            assertEquals("saved before D241", "Not transcribed", show(row("ERROR")))
            assertEquals("(no speech)", show(row("EMPTY")))
            assertEquals("Hello.", show(row("ERROR", FailReason.TIMEOUT, "Hello.")))
        }
        assertEquals("Not transcribed", RetryLogic.original(failed).shown)
        assertEquals("(no speech)", RetryLogic.original(row("EMPTY")).shown)
    }

    /** The reason is no text of the dictation and nothing about AI cleanup. */
    @Test fun theReasonIsNeitherCopiedNorCountedNorACleanupNote() {
        val failed = row("ERROR", FailReason.TIMEOUT)
        assertEquals("", HistoryPages.copyText(failed))
        assertEquals("0", HistoryPages.details(failed).toMap()["Words"])
        assertEquals("1.5 s audio", HistoryPages.timings(failed))
    }
}
