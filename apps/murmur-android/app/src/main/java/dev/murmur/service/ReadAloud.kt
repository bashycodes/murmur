package dev.murmur.service

import android.media.AudioAttributes
import android.media.MediaDataSource
import android.media.MediaPlayer
import dev.murmur.data.Settings
import java.util.Locale

/**
 * Read aloud: with the own AI server's speech model set, its voice ([fetch], blocking, on [background]) played by
 * [audio]; without one, or on any failure (no answer, an error, audio that won't play), the phone's voice ([system]).
 * Stop or a new read drops audio that arrives late; a Pause before it arrives holds it. Main thread.
 */
class ReadAloud(
    private val system: Voice,
    private val audio: Audio,
    private val fetch: (text: String, model: String, voice: String, speed: Float) -> ByteArray?,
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

    private var turn = 0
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
        background {
            val mp3 = runCatching { fetch(text, model, voice, speed) }.getOrNull()
            main {
                if (t != turn) return@main
                if (mp3 == null) phone() else audio.play(mp3) { error ->
                    if (t != turn) return@play
                    if (error == null) done(null) else phone()
                }
                if (paused) pause(true)
            }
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
