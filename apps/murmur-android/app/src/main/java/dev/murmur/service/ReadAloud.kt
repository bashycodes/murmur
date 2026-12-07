package dev.murmur.service

import android.media.AudioAttributes
import android.media.MediaDataSource
import android.media.MediaPlayer
import dev.murmur.data.Settings
import java.util.Locale

/**
 * Read aloud through a chain of server voices, then the phone's: murmur-server's voice ([serverSpeech], when
 * [serverKey] says its address and token are saved and a server voice is picked, D137), then the own AI server's
 * speech model ([fetch], when set). Each plays by [audio], one [split] chunk per request (blocking, on [background]);
 * the next chunk is fetched while one plays, and they play in order. Each chunk has its language ([chunkLang]): one a
 * voice doesn't read (murmur-server reads English only, D151) is read by the next voice that does, the phone last,
 * and the reading goes on. When a voice has played nothing yet (its first chunk fails, or its audio won't play), the
 * next voice reads from that chunk on; a later chunk failing stops the reading with [SpeechPlayer.FAILED]. A
 * murmur-server that fails a chunk is skipped for [REFUSED_MS] while its settings stay the same. Stop or a new read
 * drops audio that arrives late and asks for nothing more (requests [background] had not started yet are skipped); a
 * Pause before it arrives holds it. Main thread.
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
    private val now: () -> Long = System::currentTimeMillis,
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

    /** A server voice: the chunk languages it [reads], its [fetch] (null = failed), and [failed] when a chunk did. */
    private class Source(val reads: (String) -> Boolean, val failed: () -> Unit, val fetch: (text: String, lang: String) -> ByteArray?)

    @Volatile private var turn = 0
    private var paused = false
    /** The murmur-server (its [serverKey]) where a chunk failed, and when. */
    private var refused: Pair<String, Long>? = null

    /** Read [text] in [lang] with the voices and speed of [s]; [notice] and [done] as `Host.speak`. */
    fun speak(text: String, lang: String, s: Settings, notice: (String) -> Unit, done: (String?) -> Unit) {
        stop()
        val t = turn
        val wantServer = s.readAloudMurmurVoice != Settings.SERVER_VOICE_OFF
        background {
            if (t != turn) return@background
            val key = if (wantServer) runCatching { serverKey() }.getOrNull() else null
            main { if (t == turn) start(text, lang, s, key, notice, done) }
        }
    }

    /** [speak] once the server settings ([key]) are loaded. */
    private fun start(text: String, lang: String, s: Settings, key: String?, notice: (String) -> Unit, done: (String?) -> Unit) {
        val speed = SpeechPlayer.rate(s.readAloudSpeed)
        val sources = buildList {
            val server = s.readAloudMurmurVoice
            val skip = refused?.let { (k, at) -> k == key && now() - at in 0 until REFUSED_MS } == true
            if (server != Settings.SERVER_VOICE_OFF && key != null && !skip) {
                add(Source(::serverReads, { refused = key to now() }) { t, l -> serverSpeech(key, t, server, l, speed) })
            }
            val model = s.readAloudServerModel.trim()
            val voice = s.readAloudServerVoice.trim()
            if (model.isNotEmpty()) add(Source({ true }, {}) { t, _ -> fetch(t, model, voice, speed) })
        }
        fun phone(l: String, end: (String?) -> Unit) = { ps: List<Part> ->
            val chosen = s.readAloudVoices[Settings.voiceLanguage(Locale.forLanguageTag(l))].orEmpty()
            system.speak(ps.joinToString(" ") { it.first }, l, s.readAloudSpeed, chosen, notice, end)
            if (paused) pause(true)
        }
        val parts = split(text).ifEmpty { listOf(text) }.map { it to chunkLang(it, lang) }
        // The whole text in the selection's language when the phone reads it all, as before.
        read(parts, sources, { ps -> phone(lang, done)(if (ps == parts) listOf(text to lang) else ps) }, { l, end -> phone(l, end) }, done)
    }

    /** [parts] with the first of [sources] that reads any of them; it played nothing = the rest of them, the phone last. */
    private fun read(
        parts: List<Part>,
        sources: List<Source>,
        phone: (List<Part>) -> Unit,
        phoneFor: (String, (String?) -> Unit) -> (List<Part>) -> Unit,
        done: (String?) -> Unit,
    ) {
        val rest = sources.dropWhile { src -> parts.none { src.reads(it.second) } }
        if (rest.isEmpty()) return phone(parts)
        ServerRead(turn, parts, rest.first(), rest.drop(1), phoneFor, { from -> read(from, rest.drop(1), phone, phoneFor, done) }, done).request(0)
    }

    /** One read in a server's voice: [parts] in order, the next one fetched while one plays. */
    private inner class ServerRead(
        private val t: Int,
        private val parts: List<Part>,
        private val source: Source,
        /** The voices after this one, for a chunk it doesn't read. */
        private val later: List<Source>,
        private val phoneFor: (String, (String?) -> Unit) -> (List<Part>) -> Unit,
        private val next: (List<Part>) -> Unit,
        private val done: (String?) -> Unit,
    ) {
        private var played = 0
        /** Chunks this voice played itself. */
        private var own = 0
        private var playing = false
        /** This read handed over or ended. */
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
            if (mp3 == null) {
                source.failed()
                return if (own > 0) end(SpeechPlayer.FAILED) else fallback(i)
            }
            playing = true
            played++
            if (played < parts.size) request(played)
            if (mp3 === ELSEWHERE) {
                val (_, l) = parts[i]
                val end: (String?) -> Unit = { error -> if (live()) ended(error, i, here = true) }
                return read(listOf(parts[i]), later, phoneFor(l, end), phoneFor, end)
            }
            own++
            audio.play(mp3) { error -> if (live()) ended(error, i, here = false) }
            if (paused) pause(true)
        }

        private fun ended(error: String?, i: Int, here: Boolean) {
            playing = false
            when {
                error != null -> if (!here && own == 1) fallback(i) else end(error)
                played == parts.size -> done(null)
                arrived -> { arrived = false; take(waiting.also { waiting = null }) }
            }
        }

        /** This voice played nothing: the next one reads from chunk [i] on, and this read asks for nothing more. */
        private fun fallback(i: Int) {
            dead = true
            audio.stop()
            next(parts.drop(i))
        }

        private fun end(error: String) {
            dead = true
            audio.stop()
            done(error)
        }
    }

    companion object {
        /** How long a murmur-server that failed a chunk is skipped (its settings unchanged). */
        const val REFUSED_MS = 10 * 60_000L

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
