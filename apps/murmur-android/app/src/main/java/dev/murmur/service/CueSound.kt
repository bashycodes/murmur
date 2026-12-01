package dev.murmur.service

import dev.murmur.session.FeedbackEvent
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.pow
import kotlin.math.round
import kotlin.math.sin

/**
 * The dictation cues, the "Pop soft" set (same notes, voice and envelope as the Windows app): a near-pure tone
 * with a faint octave that bends up slightly, under a short raised-cosine attack. Rendered here as PCM.
 */
enum class CueSound(val ms: Int, recipePeakDb: Double, private vararg val notes: Note) {
    // G major: a fifth up, a fifth down, a low falling third.
    START(220, -10.0, Note(0, G4, 0.8), Note(90, D5, 1.0)),
    STOP(220, -10.0, Note(0, D5, 1.0), Note(90, G4, 0.8)),
    ERROR(360, -12.0, Note(0, D4, 1.0), Note(140, B3, 0.9));

    /** The recipe's peak less [QUIETER_DB]: no louder than the old tones (ToneGenerator volume 60 peaks at -20 dBFS). */
    val peakDb = recipePeakDb - QUIETER_DB

    /** Onset in ms, fundamental in Hz, relative gain. */
    class Note(val onsetMs: Int, val hz: Double, val gain: Double)

    /** Mono PCM16 at [RATE]: notes summed, a raised-cosine fade over the last [FADE_MS], scaled to [peakDb]. */
    fun render(): ShortArray {
        val n = RATE * ms / 1000
        val x = DoubleArray(n)
        for (note in notes) {
            val start = RATE * note.onsetMs / 1000
            val v = voice(note.hz, n - start)
            for (i in v.indices) x[start + i] += note.gain * v[i]
        }
        val nf = RATE * FADE_MS / 1000
        for (j in 0 until nf) x[n - nf + j] *= raisedCos(nf - 1 - j, nf)
        val scale = 10.0.pow(peakDb / 20) / x.maxOf { abs(it) } * 32767
        return ShortArray(n) { round(x[it] * scale).toInt().toShort() }
    }

    companion object {
        const val RATE = 22_050

        /** The cue an event plays; null where nothing played before. */
        fun of(e: FeedbackEvent): CueSound? = when (e) {
            FeedbackEvent.StartSound -> START
            FeedbackEvent.StopSound -> STOP
            FeedbackEvent.CommandFailed -> ERROR
            FeedbackEvent.CancelHaptic, FeedbackEvent.CapWarning, FeedbackEvent.CapReached,
            FeedbackEvent.NeedMicPermission, FeedbackEvent.PasteRetryFailed, FeedbackEvent.NoSpeech,
            FeedbackEvent.TargetChanged, FeedbackEvent.TargetProtected, FeedbackEvent.MicLost -> null
        }

        /** One note of the Pop soft voice: fundamental (80 ms decay) + octave at 0.04 (30 ms), pitch rising 15%. */
        private fun voice(hz: Double, n: Int): DoubleArray {
            val out = DoubleArray(n)
            var phase = 0.0
            val na = RATE * ATTACK_MS / 1000
            for (i in 0 until n) {
                val t = i.toDouble() / RATE
                val s = sin(phase) * exp(-t / 0.08) + 0.04 * sin(2 * phase) * exp(-t / 0.03)
                out[i] = if (i < na) s * raisedCos(i, na) else s
                phase += 2 * PI * hz * (1 + GLIDE * (1 - exp(-t / GLIDE_TAU_S))) / RATE
            }
            return out
        }

        /** 0 -> 1 over [n] samples; exactly 0 at [i] = 0. */
        private fun raisedCos(i: Int, n: Int) = 0.5 - 0.5 * cos(PI * i / n)
    }
}

private const val QUIETER_DB = 10.0
private const val FADE_MS = 30
private const val ATTACK_MS = 6
private const val GLIDE = 0.15
private const val GLIDE_TAU_S = 0.03
private const val B3 = 246.94
private const val D4 = 293.66
private const val G4 = 392.00
private const val D5 = 587.33
