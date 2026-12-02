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

    private data class N(val name: String, val tag: String, val offline: Boolean = true)

    private fun choose(chosen: String, lang: String, voices: List<N>, default: N? = null) =
        SpeechPlayer.choose(chosen, lang, voices, default, N::name, { Locale.forLanguageTag(it.tag) }, N::offline)

    /** A fixed sentence's length at speech rate [rate]: the engine reads `rate` times as fast as normal (1). */
    private fun sentenceMs(rate: Float) = 3_200f / rate

    @Test fun speedTwoHalvesASentence() {
        val normal = sentenceMs(SpeechPlayer.rate(1f))
        val fast = sentenceMs(SpeechPlayer.rate(2f))
        assertEquals(normal / 2, fast, normal / 2 * 0.15f)
        assertEquals(0.5f, SpeechPlayer.rate(0.1f))
        assertEquals("held to the setting's range", 2f, SpeechPlayer.rate(9f))
        assertEquals(1f, SpeechPlayer.rate(Float.NaN))
    }

    @Test fun aHebrewSelectionUsesAHebrewVoiceElseTheDefaultAndSaysSo() {
        val en = N("en-us-x-local", "en-US")
        val he = N("he-il-x-local", "he-IL")
        assertEquals(he to false, choose("", "he", listOf(en, he), default = en))
        assertEquals("none installed: the default reads, the pill says so", en to true, choose("", "he", listOf(en), default = en))
        assertEquals("No Hebrew voice installed", SpeechPlayer.noVoice("he"))
        assertEquals("No German voice installed", SpeechPlayer.noVoice("de-AT"))
    }

    @Test fun aChosenVoiceWinsWhenInstalled() {
        val en = N("en-us-x-local", "en-US")
        val he = N("he-il-x-local", "he-IL")
        assertEquals(en to false, choose("en-us-x-local", "he", listOf(en, he)))
        assertEquals("uninstalled = automatic", he to false, choose("gone", "he", listOf(en, he)))
        assertEquals("a network voice is never chosen", he to false, choose("net", "he", listOf(N("net", "en-US", offline = false), he)))
        assertEquals("nothing offline at all", null to true, choose("", "he", listOf(N("net", "en-US", offline = false))))
    }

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

    @Test fun voicesGetFriendlyNamesNumberedWithinTheirLocale() {
        val us = Locale.forLanguageTag("en-US")
        val labels = SpeechPlayer.labels(
            listOf(
                SpeechPlayer.Installed("en-us-x-iob-local", us, 400),
                SpeechPlayer.Installed("en-us-x-iol-local", us, 300),
                SpeechPlayer.Installed("he-il-x-heb-local", Locale.forLanguageTag("he-IL"), 500),
            ),
        )
        assertEquals("English (US) · Voice 1 · high quality", labels["en-us-x-iob-local"])
        assertEquals("English (US) · Voice 2", labels["en-us-x-iol-local"])
        assertEquals("one voice in its locale: no number", "Hebrew (IL) · very high quality", labels["he-il-x-heb-local"])
    }

    @Test fun aSampleSentenceInTheLanguageElseEnglish() {
        assertTrue(SpeechPlayer.sample("he").any { it in 'א'..'ת' })
        assertEquals(SpeechPlayer.sample("en"), SpeechPlayer.sample("xx"))
    }

    @Test fun noLanguageUsesTheDefaultVoicesLanguage() {
        assertEquals(V("fr-FR"), pick("", listOf(V("en-US"), V("fr-FR")), default = V("fr-CA", offline = false)))
    }
}
