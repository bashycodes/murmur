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
        fetch = { text, model, voice, speed -> log += "fetch $model $voice $speed $text"; reply },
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

    private companion object {
        const val TEXT = "A synthetic sentence to read."
        val MP3 = "synthetic-mp3".toByteArray()
    }
}
