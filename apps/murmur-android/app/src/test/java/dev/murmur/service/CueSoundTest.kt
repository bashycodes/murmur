package dev.murmur.service

import dev.murmur.session.FeedbackEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.math.log10

class CueSoundTest {
    private fun ms(pcm: ShortArray) = 1000.0 * pcm.size / CueSound.RATE
    private fun peakDb(pcm: ShortArray) = 20 * log10(pcm.maxOf { abs(it.toInt()) } / 32768.0)

    @Test fun cuesAreShort() {
        assertTrue(ms(CueSound.START.render()) <= 300)
        assertTrue(ms(CueSound.STOP.render()) <= 300)
        assertTrue(ms(CueSound.ERROR.render()) <= 400)
    }

    /** -6 dBFS is the cue-set limit; -20 dBFS is the old ToneGenerator(volume 60) peak, so no louder than before. */
    @Test fun peaksAreQuiet() = CueSound.entries.forEach { c ->
        val db = peakDb(c.render())
        assertTrue("$c peak $db", db <= -20.0 + 0.01)
        assertEquals("$c peak $db", c.peakDb, db, 0.1)
    }

    @Test fun startsAndEndsAtSilenceSoNoClick() = CueSound.entries.forEach { c ->
        val pcm = c.render()
        assertTrue("$c first ${pcm.first()}", abs(pcm.first().toInt()) <= 1)
        assertTrue("$c last ${pcm.last()}", abs(pcm.last().toInt()) <= 1)
        assertTrue("$c DC", abs(pcm.average()) / 32768 < 1e-3)
    }

    @Test fun sameEventsPlaySameCuesAsTheOldTones() {
        assertEquals(CueSound.START, CueSound.of(FeedbackEvent.StartSound))
        assertEquals(CueSound.STOP, CueSound.of(FeedbackEvent.StopSound))
        assertEquals(CueSound.ERROR, CueSound.of(FeedbackEvent.CommandFailed))
        (FeedbackEvent.entries - setOf(FeedbackEvent.StartSound, FeedbackEvent.StopSound, FeedbackEvent.CommandFailed))
            .forEach { assertNull(it.name, CueSound.of(it)) }
    }
}
