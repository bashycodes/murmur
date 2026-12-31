package dev.murmur.bubble

import dev.murmur.session.DictationState
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ShakeDetectorTest {
    private val g = 9.81f
    private fun still(d: ShakeDetector, t: Long) = d.onSample(0f, 0f, g, t)
    private fun jolt(d: ShakeDetector, t: Long) = d.onSample(0f, 0f, 2.2f * g, t) // |a|/g − 1 = 1.2 > 1.0

    @Test fun twoImpulsesWithin1200msTrigger() {
        val d = ShakeDetector()
        assertFalse(jolt(d, 1000))
        assertFalse(still(d, 1100))
        assertTrue(jolt(d, 1900))
    }

    @Test fun impulsesFurtherApartThan1200msDoNotTrigger() {
        val d = ShakeDetector()
        assertFalse(jolt(d, 1000))
        assertFalse(jolt(d, 2300))
        assertTrue(jolt(d, 3000)) // chained from the 2300 impulse
    }

    @Test fun cooldownSwallowsTheSameJolt() {
        val d = ShakeDetector()
        assertFalse(jolt(d, 1000))
        assertFalse(jolt(d, 1050)) // < 100 ms cooldown: same physical impulse
        assertTrue(jolt(d, 1200))
    }

    @Test fun gentleMotionIsIgnored() {
        val d = ShakeDetector()
        repeat(20) { assertFalse(d.onSample(0f, 0f, 1.9f * g, 1000L + it * 150)) }
    }

    @Test fun resetsAfterTrigger() {
        val d = ShakeDetector()
        jolt(d, 1000); assertTrue(jolt(d, 1300))
        assertFalse(jolt(d, 1500))
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class BubblePresenceTest {
    private fun TestScope.presence(minimise: Boolean = true) =
        BubblePresence(backgroundScope, minimiseEnabled = { minimise })

    @Test fun readyBubbleMinimisesAfter5s() = runTest {
        val p = presence()
        p.onState(DictationState.Ready); runCurrent()
        advanceTimeBy(4_999); runCurrent()
        assertFalse(p.presence.value.minimized)
        advanceTimeBy(2); runCurrent()
        assertTrue(p.presence.value.minimized)
    }

    @Test fun minimiseDisabledNeverShrinks() = runTest {
        val p = presence(minimise = false)
        p.onState(DictationState.Ready)
        advanceTimeBy(60_000); runCurrent()
        assertFalse(p.presence.value.minimized)
    }

    @Test fun touchRestoresAndRestartsTimer() = runTest {
        val p = presence()
        p.onState(DictationState.Ready)
        advanceTimeBy(6_000); runCurrent()
        assertTrue(p.touch())
        assertFalse(p.presence.value.minimized)
        assertFalse(p.touch()) // already full size
        advanceTimeBy(5_001); runCurrent()
        assertTrue(p.presence.value.minimized)
    }

    @Test fun recordingNeverMinimised() = runTest {
        val p = presence()
        p.onState(DictationState.Ready)
        advanceTimeBy(6_000); runCurrent()
        p.onState(DictationState.Recording(hold = false, startedAt = 0))
        assertFalse(p.presence.value.minimized)
        advanceTimeBy(60_000); runCurrent()
        assertFalse(p.presence.value.minimized)
    }

    @Test fun snoozeHidesFor15MinutesThenReturns() = runTest {
        val p = presence()
        p.onState(DictationState.Ready)
        assertTrue(p.snooze())
        assertTrue(p.presence.value.snoozed)
        assertFalse(p.visible(DictationState.Ready, ownScreenInFront = false))
        advanceTimeBy(899_000); runCurrent()
        assertTrue(p.presence.value.snoozed)
        advanceTimeBy(1_000); runCurrent()
        assertFalse(p.presence.value.snoozed)
        assertTrue(p.visible(DictationState.Ready, ownScreenInFront = false))
    }

    /** Hidden at 12:00, asleep 12:02 to 12:10: back at 12:15. */
    @Test fun aSleepCountsForTheSnooze() = runTest {
        var asleep = 0L; var ended = 0
        val p = BubblePresence(backgroundScope, now = { testScheduler.currentTime + asleep }) { true }
        p.onTimeUp = { ended++ }
        p.onState(DictationState.Ready); p.snooze()
        advanceTimeBy(120_000); runCurrent()
        asleep = 480_000; p.onWake()
        advanceTimeBy(299_000); runCurrent()
        assertTrue(p.presence.value.snoozed); assertEquals(0, ended)
        advanceTimeBy(1_000); runCurrent()
        assertFalse(p.presence.value.snoozed); assertEquals(1, ended)
        // Slept through the end.
        p.snooze(); asleep += 1_000_000; p.onWake(); runCurrent()
        assertFalse(p.presence.value.snoozed)
        p.onWake(); runCurrent(); assertEquals("nothing to end", 2, ended)
    }

    @Test fun snoozeOnlyWhileResting() = runTest {
        val p = presence()
        p.onState(DictationState.Recording(false, 0))
        assertFalse(p.snooze())
        p.onState(DictationState.Error(DictationState.ErrorKind.FailedToTranscribe))
        assertFalse(p.snooze())
        p.onState(DictationState.Ready)
        p.repair = true
        assertFalse(p.snooze()) // refused in Repair
    }

    /** Asked for on a page: a run or an error stays until it ends, then the rest of the 15 minutes is hidden. */
    @Test fun snoozeAskedForElsewhereHidesOnceItRests() = runTest {
        for (busy in listOf(DictationState.Recording(false, 0), DictationState.Processing(false, 0), DictationState.Error(DictationState.ErrorKind.FailedToTranscribe))) {
            val p = presence()
            p.onState(busy)
            assertTrue(p.snooze(asked = true))
            assertTrue("$busy", p.visible(busy, ownScreenInFront = false, anywhere = true))
            p.onState(DictationState.Ready)
            for (s in listOf(DictationState.Ready, DictationState.Idle)) assertFalse("$busy, then $s", p.visible(s, ownScreenInFront = false, anywhere = true))
            p.unsnooze()
        }
    }

    @Test fun shakeWhileSnoozedUnsnoozes() = runTest {
        val p = presence()
        p.onState(DictationState.Ready); p.snooze()
        assertEquals(BubblePresence.ShakeOutcome.UNSNOOZED, p.onShake(locked = false))
        assertFalse(p.presence.value.snoozed)
    }

    @Test fun shakeOnLockScreenIgnored() = runTest {
        val p = presence()
        p.onState(DictationState.Ready); p.snooze()
        assertEquals(BubblePresence.ShakeOutcome.IGNORED, p.onShake(locked = true))
        assertTrue(p.presence.value.snoozed)
    }

    @Test fun shakeWhenIdleRevealsFor10s() = runTest {
        val p = presence()
        p.onState(DictationState.Idle)
        assertFalse(p.visible(DictationState.Idle, ownScreenInFront = false))
        assertEquals(BubblePresence.ShakeOutcome.REVEALED, p.onShake(locked = false))
        assertTrue(p.visible(DictationState.Idle, ownScreenInFront = false))
        advanceTimeBy(BubblePresence.REVEAL_MS + 1); runCurrent()
        assertFalse(p.visible(DictationState.Idle, ownScreenInFront = false))
    }

    /** In "text fields only" the resting bubble has nowhere to come back to: it shows for a moment. */
    @Test fun aShakeShowsAHiddenBubbleAlsoWhereItOnlyRestsInTextFields() = runTest {
        val p = presence()
        p.onState(DictationState.Ready); p.snooze()
        p.onState(DictationState.Idle)
        assertEquals(BubblePresence.ShakeOutcome.UNSNOOZED, p.onShake(locked = false, mayReveal = false))
        assertTrue(p.visible(DictationState.Idle, ownScreenInFront = false))
        advanceTimeBy(BubblePresence.REVEAL_MS + 1); runCurrent()
        assertFalse(p.visible(DictationState.Idle, ownScreenInFront = false))
    }

    @Test fun aShakeRevealsNothingWhereTheBubbleMustStayAway() = runTest {
        val p = presence()
        assertEquals(BubblePresence.ShakeOutcome.IGNORED, p.onShake(locked = false, mayReveal = false))
        assertFalse(p.presence.value.revealed)
        // Revealed elsewhere, then that app came to the front.
        p.onShake(locked = false)
        assertTrue(p.visible(DictationState.Idle, ownScreenInFront = false))
        assertEquals(BubblePresence.Hidden.IDLE, p.hidden(DictationState.Idle, ownScreenInFront = false, allowed = false))
    }

    @Test fun aDictationWhileHiddenShowsAndKeepsTheEndTime() = runTest {
        val p = presence()
        p.onState(DictationState.Ready); p.snooze()
        advanceTimeBy(600_000); runCurrent()
        val recording = DictationState.Recording(hold = false, startedAt = 0)
        p.onState(recording)
        assertTrue(p.visible(recording, ownScreenInFront = false))
        advanceTimeBy(60_000); runCurrent()
        p.onState(DictationState.Ready)
        assertFalse(p.visible(DictationState.Ready, ownScreenInFront = false))
        advanceTimeBy(239_000); runCurrent()
        assertFalse(p.visible(DictationState.Ready, ownScreenInFront = false))
        advanceTimeBy(1_000); runCurrent()
        assertTrue(p.visible(DictationState.Ready, ownScreenInFront = false))
    }

    @Test fun shakeWhenReadyDoesNothing() = runTest {
        val p = presence()
        p.onState(DictationState.Ready)
        assertEquals(BubblePresence.ShakeOutcome.IGNORED, p.onShake(locked = false))
    }

    @Test fun activeDictationIsAlwaysVisibleEvenIfSnoozedEarlier() = runTest {
        val p = presence()
        p.onState(DictationState.Ready); p.snooze()
        assertTrue(p.visible(DictationState.Processing(false, 0), ownScreenInFront = false))
    }

    @Test fun repairIsVisibleWithoutField() = runTest {
        val p = presence()
        p.repair = true
        assertTrue(p.visible(DictationState.Idle, ownScreenInFront = false))
    }

    @Test fun ownScreenInFrontHidesEveryRestingBubble() = runTest {
        val p = presence()
        assertFalse(p.visible(DictationState.Ready, ownScreenInFront = true))
        val error = DictationState.Error(DictationState.ErrorKind.FailedToTranscribe)
        assertFalse(p.visible(error, ownScreenInFront = true))
        assertTrue(p.visible(error, ownScreenInFront = false)) // an error raised in Settings shows on leaving
        p.repair = true
        assertFalse(p.visible(DictationState.Idle, ownScreenInFront = true))
        p.repair = false
        p.onShake(locked = false)
        assertFalse(p.visible(DictationState.Idle, ownScreenInFront = true))
        assertTrue(p.visible(DictationState.Idle, ownScreenInFront = false)) // back on leaving the app
    }

    @Test fun theHiddenReasonIsTheOneVisibleDecidesBy() = runTest {
        val p = presence()
        p.onState(DictationState.Ready)
        assertEquals(null, p.hidden(DictationState.Ready, ownScreenInFront = false))
        assertTrue(p.snooze())
        assertEquals(BubblePresence.Hidden.SNOOZED, p.hidden(DictationState.Ready, ownScreenInFront = false))
        assertEquals(BubblePresence.Hidden.OWN_SCREEN, p.hidden(DictationState.Ready, ownScreenInFront = true)) // own screen wins
        p.unsnooze()
        assertEquals(BubblePresence.Hidden.IDLE, p.hidden(DictationState.Idle, ownScreenInFront = false))
        assertEquals(null, p.hidden(DictationState.Recording(hold = false, startedAt = 0), ownScreenInFront = true))
    }

    @Test fun everywhereShowsTheIdleBubbleExceptOverOwnScreensOrSnoozed() = runTest {
        val p = presence()
        assertEquals(null, p.hidden(DictationState.Idle, ownScreenInFront = false, anywhere = true))
        assertEquals(BubblePresence.Hidden.IDLE, p.hidden(DictationState.Idle, ownScreenInFront = false, anywhere = false))
        assertEquals(BubblePresence.Hidden.OWN_SCREEN, p.hidden(DictationState.Idle, ownScreenInFront = true, anywhere = true))
        assertTrue("the resting dot can be snoozed too", p.snooze())
        assertEquals(BubblePresence.Hidden.SNOOZED, p.hidden(DictationState.Idle, ownScreenInFront = false, anywhere = true))
    }

    @Test fun runningDictationStaysVisibleOverOwnScreens() = runTest {
        val p = presence()
        assertTrue(p.visible(DictationState.Recording(false, 0), ownScreenInFront = true))
        assertTrue(p.visible(DictationState.Processing(false, 0), ownScreenInFront = true))
    }
}

class SnoozeTargetTest {
    @Test fun nearWithin100dp() {
        val t = SnoozeTarget(screenW = 1080, bottom = 2400, density = 3f)
        val (cx, cy) = t.center()
        assertEquals(540f, cx, 0.1f)
        assertTrue(t.isNear(cx + 299f, cy))
        assertFalse(t.isNear(cx + 301f, cy))
    }

    /** A bubble docked at the height of the pill on the narrowest phone can be let go of there. */
    @Test fun movingAlongTheEdgeIsNotNear() {
        val t = SnoozeTarget(screenW = 360, bottom = 640, density = 1f)
        assertFalse(t.isNear(360f - BubblePositioner.EDGE_DP - 28f, t.center().second))
    }
}
