package dev.murmur.data

import dev.murmur.core.RouterErrors
import dev.murmur.data.Functions.Fn
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** Sentences that name the pages Functions and Engines, which are gone: the router's (Windows shows them too) and rows saved before. */
class UiPathTest {
    @Test fun theRoutersSentencesNameTodaysPages() {
        for (arrow in listOf("›", "→")) {
            for (f in Fn.entries.map { it.title } + "Commands and plugins") {
                assertEquals("$f is off. Choose where it runs in Settings.", ShellPages.uiPath("$f has no engine chosen. Pick one in Settings $arrow Functions."))
                assertEquals(
                    "$f needs your OK to send to OpenRouter. Pick it again in Settings.",
                    ShellPages.uiPath("$f needs your OK to send to OpenRouter — pick OpenRouter again in Settings $arrow Functions."),
                )
            }
            for (old in listOf(
                "Dictation disabled — set up an engine in Settings $arrow Engines and choose it in Settings $arrow Functions",
                "No server configured — set it up in Settings $arrow Engines", "Set it up in Settings $arrow Engines $arrow Murmur server.",
            )) ShellPages.uiPath(old).let { assertFalse(it, "Engines" in it || "Functions" in it || arrow in it) }
        }
    }

    @Test fun ourOwnSentencesAreTheSameOnes() {
        for (f in Fn.entries) {
            assertEquals(Functions.noEngine(f), ShellPages.uiPath("${f.title} has no engine chosen. Pick one in Settings › Functions."))
            assertEquals(Functions.needsConsent(f), ShellPages.uiPath("${f.title} needs your OK to send to OpenRouter — pick OpenRouter again in Settings › Functions."))
        }
        for (s in listOf("Translate is set to the Murmur server, which can't be reached.", "Choose Murmur in Settings › Apps › Default apps.", "")) assertEquals(s, ShellPages.uiPath(s))
    }

    @Test fun anErrorAndASavedRowShowTheNewText() {
        val router = "Speech to text has no engine chosen. Pick one in Settings › Functions."
        val now = "Speech to text is off. Choose where it runs in Settings."
        assertEquals(now, RouterErrors.userMessage(RouterErrors.SERVER_UNAVAILABLE, "server_unavailable: $router"))
        assertEquals(now, RouterErrors.userMessage(null, router))
        fun card(reason: String) = ShellPages.cardText(HistoryRow(1, 0, null, "ERROR", "", "", false, 0, fallbackReason = reason))
        assertEquals("Not transcribed. $now", card(router))
        assertEquals("Not transcribed. No server configured — set it up in Settings.", card("No server configured — set it up in Settings → Engines."))
        assertEquals("our own sentence is kept as a reason too", now, FailReason.of(null, now))
    }
}
