package dev.murmur.service

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.util.Locale

/** Read aloud picks only installed (offline) voices, by the selection's language. */
class SpeechPlayerTest {
    private data class V(val tag: String, val offline: Boolean = true)

    private fun pick(lang: String, voices: List<V>, default: V? = null) =
        SpeechPlayer.pick(lang, voices, default, { Locale.forLanguageTag(it.tag) }, V::offline)

    @Test fun aNetworkVoiceIsNeverPicked() {
        assertNull(pick("he", listOf(V("he-IL", offline = false), V("en-US"))))
        assertEquals(V("he-IL"), pick("he", listOf(V("he-IL", offline = false), V("he-IL"))))
    }

    @Test fun theOldHebrewCodeMatches() {
        assertEquals(V("iw-IL"), pick("he", listOf(V("en-US"), V("iw-IL"))))
    }

    @Test fun theDefaultVoiceThenTheExactTagWin() {
        val voices = listOf(V("en-GB"), V("en-US"), V("en-AU"))
        assertEquals(V("en-AU"), pick("en-US", voices, default = V("en-AU")))
        assertEquals(V("en-US"), pick("en-US", voices, default = V("fr-FR")))
        assertEquals(V("en-GB"), pick("en", voices))
    }

    @Test fun anUnknownLanguageUsesTheDefaultVoice() {
        assertEquals(V("fr-FR"), pick("x-the", listOf(V("en-US"), V("fr-FR")), default = V("fr-FR")))
    }

    @Test fun noLanguageUsesTheDefaultVoicesLanguage() {
        assertEquals(V("fr-FR"), pick("", listOf(V("en-US"), V("fr-FR")), default = V("fr-CA", offline = false)))
    }
}
