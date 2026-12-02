package dev.murmur.service

import android.media.AudioAttributes
import android.media.MediaDataSource
import android.media.MediaPlayer
import dev.murmur.data.Settings
import java.util.Locale

/**
 * Read aloud: with the own AI server's speech model set, its voice played by [audio], one [split] chunk per request
 * ([fetch], blocking, on [background]); the next chunk is fetched while one plays, and they play in order. Without a
 * model, or when nothing has played yet (the first chunk fails, or its audio won't play), the phone's voice ([system])
 * reads the whole text; a later chunk failing stops the reading with [SpeechPlayer.FAILED]. Stop or a new read drops
 * audio that arrives late and asks for nothing more; a Pause before it arrives holds it. Main thread.
 */
class ReadAloud(
    private val system: Voice,
    private val audio: Audio,
    private val fetch: (text: String, model: String, voice: String, speed: Float) -> ByteArray?,
    private val split: (String) -> List<String>,
    private val background: (() -> Unit) -> Unit,
    private val main: (() -> Unit) -> Unit,
) {
    /** The phone's voice ([SpeechPlayer]). */
    interface Voice {
        fun speak(text: String, lang: String, speed: Float, voiceName: String, notice: (String) -> Unit, done: (String?) -> Unit)
        fun pause(hold: Boolean)
        fun stop()
    }

    /** Plays MP3 bytes; [play]'s done gets null at the end, else why it failed. */
    interface Audio {
        fun play(audio: ByteArray, done: (String?) -> Unit)
        fun pause(hold: Boolean)
        fun stop()
    }

    @Volatile private var turn = 0
    private var paused = false

    /** Read [text] in [lang] with the voices and speed of [s]; [notice] and [done] as `Host.speak`. */
    fun speak(text: String, lang: String, s: Settings, notice: (String) -> Unit, done: (String?) -> Unit) {
        stop()
        val t = turn
        val chosen = s.readAloudVoices[Settings.voiceLanguage(Locale.forLanguageTag(lang))].orEmpty()
        val phone = { system.speak(text, lang, s.readAloudSpeed, chosen, notice, done) }
        val model = s.readAloudServerModel.trim()
        if (model.isEmpty()) return phone()
        val speed = SpeechPlayer.rate(s.readAloudSpeed)
        val voice = s.readAloudServerVoice.trim()
        ServerRead(t, split(text).ifEmpty { listOf(text) }, model, voice, speed, phone, done).request(0)
    }

    /** One read in the own server's voice: [parts] in order, the next one fetched while one plays. */
    private inner class ServerRead(
        private val t: Int,
        private val parts: List<String>,
        private val model: String,
        private val voice: String,
        private val speed: Float,
        private val phone: () -> Unit,
        private val done: (String?) -> Unit,
    ) {
        private var played = 0
        private var playing = false
        /** The next chunk's answer came while one played: [next] (null = it failed). */
        private var arrived = false
        private var next: ByteArray? = null

        fun request(i: Int) = background {
            if (t != turn) return@background
            val mp3 = runCatching { fetch(parts[i], model, voice, speed) }.getOrNull()
            main {
                if (t != turn) return@main
                if (playing) { arrived = true; next = mp3 } else take(mp3)
            }
        }

        /** The next chunk's answer (null = it failed), once the chunk before it ended. */
        private fun take(mp3: ByteArray?) {
            if (mp3 == null) return if (played == 0) fallback() else end(SpeechPlayer.FAILED)
            playing = true
            played++
            if (played < parts.size) request(played)
            audio.play(mp3) { error ->
                if (t != turn) return@play
                playing = false
                when {
                    error != null -> if (played == 1) fallback() else end(error)
                    played == parts.size -> done(null)
                    arrived -> { arrived = false; take(next.also { next = null }) }
                }
            }
            if (paused) pause(true)
        }

        /** Nothing played yet: the phone reads the whole text, and this read asks for nothing more. */
        private fun fallback() {
            val held = paused
            stop()
            phone()
            if (held) pause(true)
        }

        private fun end(error: String) {
            stop()
            done(error)
        }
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
