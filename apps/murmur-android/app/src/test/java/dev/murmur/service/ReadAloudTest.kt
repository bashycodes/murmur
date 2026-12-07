package dev.murmur.service

import dev.murmur.data.Settings
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Read aloud with the own AI server's voice, at the seam: a fake server call and a fake player get the bytes. */
class ReadAloudTest {
    private val log = mutableListOf<String>()
    private var audioDone: ((String?) -> Unit)? = null
    private var phoneDone: ((String?) -> Unit)? = null
    private var reply: ByteArray? = MP3
    /** The server's answer for one chunk. */
    private var answer: (String) -> ByteArray? = { reply }
    private val jobs = ArrayDeque<() -> Unit>()
    /** murmur-server's address and token are saved; its answer for one chunk. */
    private var saved = false
    private var serverKey = "server-a"
    private var clock = 1_000L
    private var keyLoads = 0
    private var serverAnswer: (String) -> ByteArray? = { WAV }
    private val voices = mutableListOf<String>()

    private val system = object : ReadAloud.Voice {
        override fun speak(text: String, lang: String, speed: Float, voiceName: String, notice: (String) -> Unit, done: (String?) -> Unit) {
            log += "phone $lang $text $speed"; voices += voiceName; phoneDone = done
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
        serverSpeech = { key, text, voice, lang, speed -> log += "server $voice $lang $speed $text"; assertEquals(serverKey, key); serverAnswer(text) },
        serverKey = { keyLoads++; if (saved) serverKey else null },
        split = { it.split('|') },
        background = { jobs += it }, main = { jobs += it },
        now = { clock },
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
        for (lang in listOf("he", "iw-IL", "en-US", "de", "")) { read.speak(TEXT, lang, s, {}) {}; runJobs() }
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
        jobs.removeFirst()() // load the server settings
        jobs.removeFirst()() // start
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

    private fun sent() = log.filter { it.startsWith("server") || it.startsWith("fetch") || it.startsWith("phone en") }

    @Test fun murmurServerReadsFirstWheneverItIsSavedEvenWithTheOwnServerSet() {
        saved = true
        var ended: String? = "not yet"
        speak(own) { ended = it }
        runJobs()
        assertEquals(listOf("server  en 2.0 $TEXT"), sent())
        assertEquals("play synthetic-wav", log.last { it.startsWith("play") })
        audioDone!!(null)
        assertEquals(null, ended)
    }

    @Test fun murmurServerFailingFallsToTheOwnServerThenThePhone() {
        saved = true
        serverAnswer = { null }
        reply = null
        speak(own)
        runJobs()
        assertEquals(listOf("server  en 2.0 $TEXT", "fetch tts-1 alloy 2.0 $TEXT", "phone en $TEXT 2.0"), sent())
        log.clear()
        serverKey = "server-b"
        speak(Settings(readAloudMurmurVoice = "M3"))
        runJobs()
        assertEquals("no own server: the phone right after", listOf("server M3 en 1.0 $TEXT", "phone en $TEXT 1.0"), sent())
    }

    @Test fun murmurServerAudioThatWontPlayFallsToTheNextVoice() {
        saved = true
        speak(own)
        runJobs()
        audioDone!!(SpeechPlayer.FAILED)
        runJobs()
        assertEquals(listOf("server  en 2.0 $TEXT", "fetch tts-1 alloy 2.0 $TEXT"), sent())
    }

    @Test fun notSavedOrTurnedOffNothingGoesToMurmurServer() {
        speak(Settings())
        runJobs()
        saved = true
        speak(Settings(readAloudMurmurVoice = Settings.SERVER_VOICE_OFF))
        runJobs()
        assertEquals(listOf("phone en $TEXT 1.0", "phone en $TEXT 1.0"), sent())
    }

    @Test fun theSavedServerVoiceIsAskedForWhileCuratedElseTheDefault() {
        val curated = listOf("F4", "F5", "M3", "M5")
        assertEquals("F4", ReadAloud.serverVoiceId("", curated))
        assertEquals("M5", ReadAloud.serverVoiceId("M5", curated))
        assertEquals("a voice no longer listed", "F4", ReadAloud.serverVoiceId("F1", curated))
        assertEquals("", ReadAloud.serverVoiceId("F4", emptyList()))
    }

    /** Each chunk's audio is "<voice>-<chunk>": murmur-server "wav", the own AI server "mp3". */
    private fun mixed(ownReadsHebrew: Boolean, done: (String?) -> Unit = {}) {
        saved = true
        serverAnswer = { "wav-$it".toByteArray() }
        answer = { if (it.startsWith("\u05e9") && !ownReadsHebrew) null else "mp3-$it".toByteArray() }
        read.speak("One.|\u05e9\u05dc\u05d5\u05dd.|Three.", "en", own, {}, done)
    }

    /** Play every chunk to its end, the phone's included. */
    private fun playThrough() {
        repeat(10) { runJobs(); audioDone?.let { d -> audioDone = null; d(null) }; phoneDone?.let { d -> phoneDone = null; d(null) } }
    }

    @Test fun aHebrewSentenceInAnEnglishSelectionGoesToTheOwnServerAndTheReadingGoesOn() {
        var ended: String? = "not yet"
        mixed(ownReadsHebrew = true) { ended = it }
        playThrough()
        // "Three." is asked for while the Hebrew sentence is read (one ahead); they play in order.
        assertEquals(listOf("server  en 2.0 One.", "server  en 2.0 Three.", "fetch tts-1 alloy 2.0 \u05e9\u05dc\u05d5\u05dd."), sent())
        assertEquals(listOf("play wav-One.", "play mp3-\u05e9\u05dc\u05d5\u05dd.", "play wav-Three."), log.filter { it.startsWith("play") })
        assertEquals(null, ended)
    }

    @Test fun aHebrewSentenceTheOwnServerCantReadIsThePhonesAndTheReadingGoesOn() {
        var ended: String? = "not yet"
        mixed(ownReadsHebrew = false) { ended = it }
        playThrough()
        assertEquals(
            listOf("server  en 2.0 One.", "server  en 2.0 Three.", "fetch tts-1 alloy 2.0 \u05e9\u05dc\u05d5\u05dd.", "phone he \u05e9\u05dc\u05d5\u05dd. 2.0"),
            log.filter { it.startsWith("server") || it.startsWith("fetch") || it.startsWith("phone he") },
        )
        assertEquals(
            listOf("play wav-One.", "phone he \u05e9\u05dc\u05d5\u05dd. 2.0", "play wav-Three."),
            log.filter { it.startsWith("play") || it.startsWith("phone he") },
        )
        assertEquals("murmur-server stays in use", "server  en 1.0 $TEXT", refusedAfter())
        assertEquals(null, ended)
    }

    @Test fun anAllHebrewSelectionNeverAsksMurmurServer() {
        saved = true
        read.speak("\u05e9\u05dc\u05d5\u05dd.", "he", Settings(), {}, {})
        runJobs()
        assertEquals(listOf("phone he \u05e9\u05dc\u05d5\u05dd. 1.0"), log.filter { it.startsWith("server") || it.startsWith("phone") })
    }

    /** The server request a plain read sends now (null = none). */
    private fun refusedAfter(): String? {
        log.clear()
        speak(Settings())
        runJobs()
        return log.firstOrNull { it.startsWith("server") }
    }

    @Test fun aServerThatFailedIsSkippedForTenMinutesOrUntilItsSettingsChange() {
        saved = true
        serverAnswer = { null }
        speak(Settings())
        runJobs()
        assertEquals("server  en 1.0 $TEXT", log.first())
        assertEquals("no failed request on the next reading", null, refusedAfter())
        clock += ReadAloud.REFUSED_MS - 1
        assertEquals(null, refusedAfter())
        clock += 1
        assertEquals("asked again after ten minutes", "server  en 1.0 $TEXT", refusedAfter())
        assertEquals(null, refusedAfter())
        serverKey = "server-b"
        assertEquals("new server settings: asked again", "server  en 1.0 $TEXT", refusedAfter())
    }

    @Test fun aFrenchSelectionNeverGoesToMurmurServerAndKeepsItInUse() {
        saved = true
        read.speak("Bonjour.", "fr-FR", own, {}, {})
        runJobs()
        assertEquals(listOf("fetch tts-1 alloy 2.0 Bonjour."), sent())
        assertEquals("not skipped afterwards", "server  en 1.0 $TEXT", refusedAfter())
    }

    @Test fun aLaterChunkFailingAlsoSkipsTheServer() {
        saved = true
        serverAnswer = { if (it == "two") null else "wav-$it".toByteArray() }
        var ended: String? = "not yet"
        read.speak("one|two|three", "en", Settings(), {}) { ended = it }
        runJobs()
        audioDone!!(null)
        runJobs()
        assertEquals(SpeechPlayer.FAILED, ended)
        assertEquals(null, refusedAfter())
    }

    @Test fun theServerSettingsLoadOffTheMainThreadAndStopStartAsksForNothing() {
        saved = true
        repeat(5) { speak(Settings()); read.stop() }
        assertEquals("nothing loaded or sent on the caller's thread", 0, keyLoads)
        runJobs()
        assertEquals("stopped reads load nothing and ask for nothing", 0, keyLoads)
        assertEquals(emptyList<String>(), sent())
        speak(Settings())
        runJobs()
        assertEquals(1, keyLoads)
        assertEquals(listOf("server  en 1.0 $TEXT"), sent())
    }

    @Test fun aChunksLanguageIsHebrewOrArabicByItsLetters() {
        assertEquals("en-US", ReadAloud.chunkLang("Plain English.", "en-US"))
        assertEquals("he", ReadAloud.chunkLang("Open the \u05e7\u05d5\u05d1\u05e5 now.", "en-US"))
        assertEquals("ar", ReadAloud.chunkLang("\u0645\u0631\u062d\u0628\u0627", "en"))
        assertTrue(ReadAloud.serverReads("en-GB") && ReadAloud.serverReads(""))
        for (l in listOf("he", "iw-IL", "ar", "fr", "ru", "de-DE")) assertTrue(l, !ReadAloud.serverReads(l))
    }

    private companion object {
        const val TEXT = "A synthetic sentence to read."
        val MP3 = "synthetic-mp3".toByteArray()
        val WAV = "synthetic-wav".toByteArray()
    }
}
