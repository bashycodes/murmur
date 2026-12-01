package dev.murmur.service

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack

/**
 * Plays [CueSound]s from pre-rendered static AudioTracks on the notification usage, the stream the old
 * ToneGenerator(STREAM_NOTIFICATION) used: same volume slider, same Do Not Disturb behaviour.
 */
class CuePlayer {
    @Volatile private var tracks: Map<CueSound, AudioTrack> = emptyMap()
    private var released = false

    /** Renders and loads every cue; call off the main thread. A cue asked for before it finishes is skipped. */
    fun prepare() {
        val built = CueSound.entries.mapNotNull { c -> runCatching { c to track(c.render()) }.getOrNull() }.toMap()
        synchronized(this) { if (released) built.values.forEach { it.release() } else tracks = built }
    }

    fun play(c: CueSound) {
        val t = tracks[c] ?: return
        runCatching { t.stop(); t.reloadStaticData(); t.play() }
    }

    fun release() = synchronized(this) {
        released = true
        tracks.values.forEach { it.release() }
        tracks = emptyMap()
    }

    private fun track(pcm: ShortArray) = AudioTrack.Builder()
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_NOTIFICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build(),
        )
        .setAudioFormat(
            AudioFormat.Builder()
                .setSampleRate(CueSound.RATE)
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                .build(),
        )
        .setTransferMode(AudioTrack.MODE_STATIC)
        .setBufferSizeInBytes(pcm.size * 2)
        .build()
        .also {
            // A short or failed write leaves a broken cue: drop the track, so the cue is skipped.
            if (it.write(pcm, 0, pcm.size) != pcm.size) { it.release(); error("AudioTrack write failed") }
        }
}
