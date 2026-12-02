package dev.murmur.service

import dev.murmur.data.Settings
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Read aloud with the own AI server's voice, at the seam: a fake server call and a fake player get the bytes. */
class ReadAloudTest {
    private val log = mutableListOf<String>()
    private var audioDone: ((String?) -> Unit)? = null
    private var reply: ByteArray? = MP3
    /** The server's answer for one chunk. */
    private var answer: (String) -> ByteArray? = { reply }
    private val jobs = ArrayDeque<() -> Unit>()
    private val voices = mutableListOf<String>()

    private val system = object : ReadAloud.Voice {
        override fun speak(text: String, lang: String, speed: Float, voiceName: String, notice: (String) -> Unit, done: (String?) -> Unit) {
            log += "phone $lang $text $speed"; voices += voiceName
        }
        override fun pause(hold: Boolean) { log += "phone pause $hold" }
        override fun stop() = Unit
    }
    private val audio = object : ReadAloud.Audio {
        override fun play(audio: ByteArray, done: (String?) -> Unit) { log += "play ${String(audio)}"; audioDone = done }
        override fun pause(hold: Boolean) { log += "audio pause $hold" }
        override fun stop() = Unit
    }
    private val read = ReadAloud(
        system, audio,
        fetch = { text, model, voice, speed -> log += "fetch $model $voice $speed $text"; answer(text) },
        split = { it.split('|') },
        background = { jobs += it }, main = { jobs += it },
    )
    private val own = Settings(readAloudSpeed = 2f, readAloudServerModel = " tts-1 ", readAloudServerVoice = "alloy")

    private fun speak(s: Settings, done: (String?) -> Unit = {}) = read.speak(TEXT, "en", s, {}, done)
    private fun runJobs() { while (jobs.isNotEmpty()) jobs.removeFirst()() }

    @Test fun theOwnServerVoicePlaysItsAudioAtTheReadingSpeed() {
        var ended: String? = "not yet"
        speak(own) { ended = it }
        runJobs()
        assertEquals(listOf("fetch tts-1 alloy 2.0 $TEXT", "play synthetic-mp3"), log.filter { !it.contains("pause") })
        audioDone!!(null)
        assertEquals(null, ended)
    }

    @Test fun offByDefaultNothingIsSentAndThePhoneReads() {
        speak(Settings())
        runJobs()
        assertEquals(listOf("phone en $TEXT 1.0"), log.filter { !it.contains("pause") })
    }

    @Test fun noAnswerOrAudioThatWontPlayReadsWithThePhone() {
        reply = null
        speak(own)
        runJobs()
        assertTrue(log.toString(), log.contains("phone en $TEXT 2.0"))
        log.clear()
        reply = MP3
        speak(own)
        runJobs()
        audioDone!!(SpeechPlayer.FAILED)
        assertEquals(listOf("play synthetic-mp3", "phone en $TEXT 2.0"), log.filter { !it.startsWith("fetch") && !it.contains("pause") })
    }

    @Test fun thePhoneReadsWithTheVoiceSavedForTheSelectionsLanguageElseAutomatic() {
        val s = Settings(readAloudVoices = mapOf("he" to "he-il-x-heb-local", "en" to "en-gb-x-local"))
        for (lang in listOf("he", "iw-IL", "en-US", "de", "")) read.speak(TEXT, lang, s, {}) {}
        assertEquals(listOf("he-il-x-heb-local", "he-il-x-heb-local", "en-gb-x-local", "", ""), voices)
    }

    @Test fun stopBeforeTheAnswerPlaysNothing() {
        speak(own)
        read.stop()
        runJobs()
        assertTrue(log.toString(), log.none { it.startsWith("play") || it.startsWith("phone en") })
    }

    @Test fun pauseBeforeTheAnswerHoldsTheAudio() {
        speak(own)
        read.pause(true)
        log.clear()
        runJobs()
        assertEquals(listOf("play synthetic-mp3", "audio pause true"), log.filter { !it.startsWith("fetch") && !it.startsWith("phone") })
    }

    /** Read "one|two|three" (the fake split's three chunks); each chunk's audio is "mp3-<chunk>". */
    private fun speakChunks(done: (String?) -> Unit = {}) {
        answer = { "mp3-$it".toByteArray() }
        read.speak("one|two|three", "en", own, {}, done)
    }
    private fun plays() = log.filter { it.startsWith("play") || it.startsWith("phone en") }
    private fun fetches() = log.filter { it.startsWith("fetch") }.map { it.substringAfterLast(' ') }

    @Test fun theOwnServerReadsChunkByChunkOneAheadInOrder() {
        var ended: String? = "not yet"
        speakChunks { ended = it }
        runJobs()
        assertEquals(listOf("play mp3-one"), plays())
        assertEquals("the next chunk is asked for while one plays, no more", listOf("one", "two"), fetches())
        audioDone!!(null)
        runJobs()
        assertEquals(listOf("one", "two", "three"), fetches())
        audioDone!!(null)
        assertEquals("not yet", ended)
        audioDone!!(null)
        assertEquals(listOf("play mp3-one", "play mp3-two", "play mp3-three"), plays())
        assertEquals(null, ended)
    }

    @Test fun aChunkThatArrivesLatePlaysWhenItComes() {
        speakChunks()
        jobs.removeFirst()() // fetch one
        jobs.removeFirst()() // play one, ask for two
        audioDone!!(null) // one ends before two is in
        assertEquals(listOf("play mp3-one"), plays())
        runJobs()
        assertEquals(listOf("play mp3-one", "play mp3-two"), plays())
    }

    @Test fun aLaterChunkFailingStopsWithTheErrorNoticeAndNoSkip() {
        var ended: String? = "not yet"
        speakChunks { ended = it }
        answer = { if (it == "two") null else "mp3-$it".toByteArray() }
        runJobs()
        assertEquals("not yet", ended)
        audioDone!!(null)
        assertEquals(SpeechPlayer.FAILED, ended)
        runJobs()
        assertEquals(listOf("play mp3-one"), plays())
        assertEquals(listOf("one", "two"), fetches())
    }

    @Test fun aLaterChunksAudioFailingStopsWithItsErrorNotThePhone() {
        var ended: String? = "not yet"
        speakChunks { ended = it }
        runJobs()
        audioDone!!(null)
        runJobs()
        audioDone!!("bad audio")
        assertEquals("bad audio", ended)
        assertEquals(listOf("play mp3-one", "play mp3-two"), plays())
    }

    @Test fun stopAsksForNothingMoreAndPlaysNothingMore() {
        speakChunks()
        runJobs()
        audioDone!!(null) // two plays, three is queued to be fetched
        read.stop()
        runJobs()
        assertEquals(listOf("one", "two"), fetches())
        assertEquals(listOf("play mp3-one", "play mp3-two"), plays())
    }

    private companion object {
        const val TEXT = "A synthetic sentence to read."
        val MP3 = "synthetic-mp3".toByteArray()
    }
}
