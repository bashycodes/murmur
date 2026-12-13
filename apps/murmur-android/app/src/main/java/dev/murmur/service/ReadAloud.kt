package dev.murmur.service

import android.media.AudioAttributes
import android.media.MediaDataSource
import android.media.MediaPlayer
import dev.murmur.data.Functions
import dev.murmur.data.Settings
import java.util.Locale

/**
 * Read aloud on one engine (D173; the one chosen on Settings → Functions wins, D178): murmur-server's voice ([serverSpeech]) when [serverKey] says its address and token
 * are saved and a server voice is picked (D137, D151), else the own AI server's speech model ([fetch]) when set, else
 * the phone's voice. A server voice plays by [audio], one [split] chunk per request (blocking, on [background]); the
 * next chunk is fetched while one plays, and they play in order. Each chunk has its language ([chunkLang]): one the
 * server's voice doesn't read (murmur-server reads English only) is read by the phone's voice for that language, and
 * the reading goes on. A chunk the server fails, or whose audio won't play, stops the reading with a sentence naming
 * the engine ([failed]); no other voice takes over. Stop or a new read drops audio that arrives late and asks for
 * nothing more (requests [background] had not started yet are skipped); a Pause before it arrives holds it. Main
 * thread.
 */
class ReadAloud(
    private val system: Voice,
    private val audio: Audio,
    private val fetch: (text: String, model: String, voice: String, speed: Float) -> ByteArray?,
    /** murmur-server's voice for [serverKey]'s server. */
    private val serverSpeech: (server: String, text: String, voice: String, lang: String, speed: Float) -> ByteArray?,
    /**
     * The saved murmur-server settings (a change = a new server), null = no address or token. Blocking (it may decrypt
     * the token): called on [background].
     */
    private val serverKey: () -> String?,
    private val split: (String) -> List<String>,
    private val background: (() -> Unit) -> Unit,
    private val main: (() -> Unit) -> Unit,
    /** D178: the engine chosen on Settings → Functions; null = none yet (the voices above decide, D173). Main thread. */
    private val chosen: () -> Functions.Engine? = { null },
) {
    /** The phone's voice ([SpeechPlayer]). */
    interface Voice {
        fun speak(text: String, lang: String, speed: Float, voiceName: String, notice: (String) -> Unit, done: (String?) -> Unit)
        fun pause(hold: Boolean)
        fun stop()
    }

    /** Plays MP3 or WAV bytes; [play]'s done gets null at the end, else why it failed. */
    interface Audio {
        fun play(audio: ByteArray, done: (String?) -> Unit)
        fun pause(hold: Boolean)
        fun stop()
    }

    /** A server voice: the chunk languages it [reads], its [fetch] (null = failed), and its [failed] sentence. */
    private class Source(val reads: (String) -> Boolean, val failed: String, val fetch: (text: String, lang: String) -> ByteArray?)

    @Volatile private var turn = 0
    private var paused = false

    /** Read [text] in [lang] with the voices and speed of [s]; [notice] and [done] as `Host.speak`. */
    fun speak(text: String, lang: String, s: Settings, notice: (String) -> Unit, done: (String?) -> Unit) {
        stop()
        val t = turn
        val engine = chosen()
        val wantServer = if (engine != null) engine == Functions.Engine.SERVER else s.readAloudMurmurVoice != Settings.SERVER_VOICE_OFF
        background {
            if (t != turn) return@background
            val key = if (wantServer) runCatching { serverKey() }.getOrNull() else null
            main { if (t == turn) start(text, lang, s, key, engine, notice, done) }
        }
    }

    /** [speak] once the server settings ([key]) are loaded. */
    private fun start(text: String, lang: String, s: Settings, key: String?, engine: Functions.Engine?, notice: (String) -> Unit, done: (String?) -> Unit) {
        val speed = SpeechPlayer.rate(s.readAloudSpeed)
        val server = s.readAloudMurmurVoice
        val model = s.readAloudServerModel.trim()
        val voice = s.readAloudServerVoice.trim()
        val serverSource = key?.let { k -> Source(::serverReads, failed("the Murmur server")) { t, l -> serverSpeech(k, t, server, l, speed) } }
        val ownSource = model.takeIf { it.isNotEmpty() }?.let { m -> Source({ true }, failed("the AI server")) { t, _ -> fetch(t, m, voice, speed) } }
        // D178: the chosen engine reads, or the reading fails naming it; nothing else takes over.
        val source = when (engine) {
            Functions.Engine.SERVER -> serverSource ?: return done(notSetUp("the Murmur server"))
            Functions.Engine.OWN_AI -> ownSource ?: return done(notSetUp("the AI server"))
            Functions.Engine.OFF -> return done(Functions.noEngine(Functions.Fn.READ_ALOUD))
            Functions.Engine.DEVICE, Functions.Engine.OPENROUTER -> null
            null -> serverSource.takeIf { server != Settings.SERVER_VOICE_OFF } ?: ownSource
        }
        fun phone(l: String, end: (String?) -> Unit) = { ps: List<Part> ->
            val chosen = s.readAloudVoices[Settings.voiceLanguage(Locale.forLanguageTag(l))].orEmpty()
            system.speak(ps.joinToString(" ") { it.first }, l, s.readAloudSpeed, chosen, notice, end)
            if (paused) pause(true)
        }
        val parts = split(text).ifEmpty { listOf(text) }.map { it to chunkLang(it, lang) }
        // The whole text in the selection's language when the phone reads it all, as before.
        if (source == null || parts.none { source.reads(it.second) }) return phone(lang, done)(listOf(text to lang))
        ServerRead(turn, parts, source, { l, end -> phone(l, end) }, done).request(0)
    }

    /** One read in a server's voice: [parts] in order, the next one fetched while one plays. */
    private inner class ServerRead(
        private val t: Int,
        private val parts: List<Part>,
        private val source: Source,
        /** The phone's voice for language l, for a chunk [source] doesn't read. */
        private val phoneFor: (String, (String?) -> Unit) -> (List<Part>) -> Unit,
        private val done: (String?) -> Unit,
    ) {
        private var played = 0
        private var playing = false
        /** This read ended. */
        private var dead = false
        /** The next chunk's answer came while one played: [waiting] (null = it failed). */
        private var arrived = false
        private var waiting: ByteArray? = null

        private fun live() = t == turn && !dead

        fun request(i: Int) = background {
            if (!live()) return@background
            val (part, l) = parts[i]
            val mp3 = if (source.reads(l)) runCatching { source.fetch(part, l) }.getOrNull() else ELSEWHERE
            main {
                if (!live()) return@main
                if (playing) { arrived = true; waiting = mp3 } else take(mp3)
            }
        }

        /** The next chunk's answer (null = it failed, [ELSEWHERE] = another voice reads it), once the one before ended. */
        private fun take(mp3: ByteArray?) {
            val i = played
            if (mp3 == null) return end(source.failed)
            playing = true
            played++
            if (played < parts.size) request(played)
            if (mp3 === ELSEWHERE) {
                val (_, l) = parts[i]
                val end: (String?) -> Unit = { error -> if (live()) ended(error, here = true) }
                return phoneFor(l, end)(listOf(parts[i]))
            }
            audio.play(mp3) { error -> if (live()) ended(error, here = false) }
            if (paused) pause(true)
        }

        private fun ended(error: String?, here: Boolean) {
            playing = false
            when {
                error != null -> end(if (here) error else source.failed)
                played == parts.size -> done(null)
                arrived -> { arrived = false; take(waiting.also { waiting = null }) }
            }
        }

        private fun end(error: String) {
            dead = true
            audio.stop()
            done(error)
        }
    }

    companion object {
        /** D173: Read aloud's engine [name] failed; nothing else reads. */
        fun failed(name: String) = "Read aloud is set to $name, which failed."

        /** D178: the chosen engine has no address, token or speech model. */
        fun notSetUp(name: String) = "Read aloud is set to $name, which isn't set up."

        /** A chunk answer meaning "another voice reads this chunk". */
        private val ELSEWHERE = ByteArray(0)

        /** [part]'s language: Hebrew or Arabic when it has those letters (a Hebrew sentence in English text), else [lang]. */
        fun chunkLang(part: String, lang: String): String = when {
            part.any { it in '\u0590'..'\u05FF' } -> "he"
            part.any { it in '\u0600'..'\u06FF' } -> "ar"
            else -> lang
        }

        // shortcut: the phone has no server hello, so murmur-server is sent English only (no language = its English
        // default); upgrade by reading the hello's voice languages to send the others it reads.
        fun serverReads(lang: String): Boolean = Settings.voiceLanguage(Locale.forLanguageTag(lang)) in setOf("en", "")

        /** The curated murmur-server voice to ask for: [saved] when still in [curated] (ids, default first), else the default. */
        fun serverVoiceId(saved: String, curated: List<String>): String = saved.takeIf { it in curated } ?: curated.firstOrNull().orEmpty()
    }

    fun pause(hold: Boolean) {
        paused = hold
        audio.pause(hold)
        system.pause(hold)
    }

    /** Silence it now; its done is never called. */
    fun stop() {
        turn++
        paused = false
        audio.stop()
        system.stop()
    }
}

/** A chunk to read and its language. */
private typealias Part = Pair<String, String>

/** [ReadAloud.Audio] on a [MediaPlayer]. Main thread. */
class AudioPlayer : ReadAloud.Audio {
    private var player: MediaPlayer? = null
    private var prepared = false
    private var held = false

    override fun play(audio: ByteArray, done: (String?) -> Unit) {
        stop()
        val p = MediaPlayer()
        player = p
        val end = { error: String? -> if (player === p) { stop(); done(error) } }
        try {
            p.setAudioAttributes(
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build(),
            )
            p.setDataSource(Bytes(audio))
            p.setOnPreparedListener { if (player === p) { prepared = true; if (!held) p.start() } }
            p.setOnCompletionListener { end(null) }
            p.setOnErrorListener { _, _, _ -> end(SpeechPlayer.FAILED); true }
            p.prepareAsync()
        } catch (e: Exception) {
            end(SpeechPlayer.FAILED)
        }
    }

    override fun pause(hold: Boolean) {
        held = hold
        val p = player ?: return
        if (prepared) runCatching { if (hold) p.pause() else p.start() }
    }

    override fun stop() {
        prepared = false
        held = false
        val p = player ?: return
        player = null
        runCatching { p.release() }
    }

    private class Bytes(private val b: ByteArray) : MediaDataSource() {
        override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
            if (position >= b.size) return -1
            val n = minOf(size.toLong(), b.size - position).toInt()
            System.arraycopy(b, position.toInt(), buffer, offset, n)
            return n
        }
        override fun getSize(): Long = b.size.toLong()
        override fun close() = Unit
    }
}
