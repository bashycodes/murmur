package dev.murmur.service

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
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

    @Test fun aLongSelectionIsReadFullyInChunksUnderTheMaximum() {
        val text = "Der kurze Satz endet hier. ".repeat(160).take(4000)
        val parts = SpeechPlayer.chunks(text, 3999)
        assertTrue(parts.size > 1 && parts.all { it.length <= 3999 })
        assertEquals("one sentence a chunk", "Der kurze Satz endet hier.", parts.first())
        assertEquals("nothing lost", text.replace(" ", ""), parts.joinToString("").replace(" ", ""))
    }

    @Test fun hebrewSplitsAtItsSentences() {
        assertEquals(listOf("שלום לכולם.", "מה שלומכם?", "טוב מאוד!"), SpeechPlayer.chunks("שלום לכולם. מה שלומכם? טוב מאוד!", 3999))
    }

    @Test fun aSentenceWithNoPunctuationIsCutAtSpacesElseHard() {
        val words = "eins zwei drei vier fünf sechs sieben acht neun zehn ".repeat(100)
        val parts = SpeechPlayer.chunks(words, 50)
        assertTrue(parts.all { it.length <= 50 && it == it.trim() })
        assertEquals(words.split(" ").filter(String::isNotEmpty), parts.flatMap { it.split(" ") })
        val solid = "x".repeat(121) + "😀".repeat(30)
        val hard = SpeechPlayer.chunks(solid, 50)
        assertTrue(hard.all { it.length <= 50 && !Character.isHighSurrogate(it.last()) })
        assertEquals(solid, hard.joinToString(""))
    }

    @Test fun aTinyMaximumStillEndsAndKeepsPairsWhole() {
        assertEquals(listOf("a", "😀", "b"), SpeechPlayer.chunks("a😀b", 1))
        assertEquals(listOf("ab", "cd"), SpeechPlayer.chunks("ab\tcd", 3))
    }

    @Test fun nothingToReadIsNoChunks() {
        assertEquals(emptyList<String>(), SpeechPlayer.chunks("", 3999))
        assertEquals(emptyList<String>(), SpeechPlayer.chunks(" \n ", 3999))
    }

    @Test fun noLanguageUsesTheDefaultVoicesLanguage() {
        assertEquals(V("fr-FR"), pick("", listOf(V("en-US"), V("fr-FR")), default = V("fr-CA", offline = false)))
    }
}
