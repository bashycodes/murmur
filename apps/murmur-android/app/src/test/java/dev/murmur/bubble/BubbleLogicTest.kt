package dev.murmur.bubble

import dev.murmur.bubble.BubbleGesture.Action
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ErrorTapTest {
    @Test fun aStillLoadingBubbleChecksAgainInsteadOfOpeningTheApp() =
        assertEquals(ErrorTap.Action.RECHECK, ErrorTap.of(dev.murmur.session.DictationState.ErrorKind.EngineLoading("Loading…")))

    @Test fun onlyARealEngineErrorOpensTheApp() {
        assertEquals(ErrorTap.Action.OPEN_APP, ErrorTap.of(dev.murmur.session.DictationState.ErrorKind.EngineUnavailable("missing")))
        assertEquals(ErrorTap.Action.DISMISS, ErrorTap.of(dev.murmur.session.DictationState.ErrorKind.MicUnavailable))
        assertEquals(ErrorTap.Action.DISMISS, ErrorTap.of(dev.murmur.session.DictationState.ErrorKind.FailedToTranscribe))
    }
}

class BubbleGestureTest {
    private var blocked = false
    private val g = BubbleGesture(touchSlopPx = 10f) { blocked }

    @Test fun quickReleaseIsTap() {
        g.down(0f, 0f)
        g.move(3f, 3f)
        assertEquals(listOf(Action.Tap), g.up(3f, 3f))
    }

    @Test fun longPressOpensTheWheelAndReleaseReportsWhere() {
        g.down(0f, 0f)
        assertEquals(listOf(Action.HoldStart), g.longPressTimeout())
        assertEquals(listOf(Action.HoldEnd(0f, 0f)), g.up(0f, 0f))
    }

    @Test fun slidingAfterTheHoldAimsTheWheelAndNeverDragsTheBubble() {
        g.down(0f, 0f)
        g.longPressTimeout()
        assertEquals(listOf(Action.HoldMove(-120f, 30f)), g.move(-120f, 30f))
        assertEquals(listOf(Action.HoldEnd(-120f, 30f)), g.up(-120f, 30f))
    }

    @Test fun movePastSlopBeforeTimeoutIsDragNotTapOrHold() {
        g.down(0f, 0f)
        assertEquals(listOf(Action.DragStart, Action.DragBy(15f, 0f)), g.move(15f, 0f))
        assertEquals(listOf(Action.DragBy(5f, 5f)), g.move(20f, 5f))
        assertTrue("timeout after drag is ignored", g.longPressTimeout().isEmpty())
        assertEquals(listOf(Action.DragEnd), g.up(20f, 5f))
    }

    @Test fun blockedStateOnlyDragsAndReportsTapLocation() {
        blocked = true
        g.down(5f, 6f)
        assertTrue(g.longPressTimeout().isEmpty())
        assertEquals(listOf(Action.BlockedTap(5f, 6f)), g.up(5f, 6f))
    }

    @Test fun blockedStateCanStillBeDragged() {
        blocked = true
        g.down(0f, 0f)
        assertEquals(listOf(Action.DragStart, Action.DragBy(0f, 30f)), g.move(0f, 30f))
        assertEquals(listOf(Action.DragEnd), g.up(0f, 30f))
    }

    @Test fun upWithoutDownIsIgnored() = assertTrue(g.up(0f, 0f).isEmpty())
}

class BubblePositionerTest {
    // 1080x2400 px at density 2.75 (≈ 393dp wide)
    private val store = object : BubblePositioner.Store {
        var saved: BubblePositioner.Saved? = null
        override fun load() = saved
        override fun save(s: BubblePositioner.Saved) { saved = s }
    }
    private val p = BubblePositioner(screenW = 1080, screenH = 2400, density = 2.75f, store = store)
    private val w = (56 * 2.75f).toInt()

    @Test fun defaultsToRightAnchorAndYIndex35() {
        val pos = p.position(w, w)
        assertEquals(1080 - w - (20 * 2.75f).toInt(), pos.x)
        assertEquals(p.yForIndex(35, w), pos.y)
    }

    @Test fun releaseOnLeftHalfSnapsLeft() {
        val pos = p.snap(x = 100, y = 1000, bubbleW = w, bubbleH = w)
        assertEquals((20 * 2.75f).toInt(), pos.x)
        assertEquals(BubblePositioner.Side.LEFT, store.saved!!.side)
    }

    @Test fun releaseOnRightHalfSnapsRight() {
        val pos = p.snap(x = 900, y = 1000, bubbleW = w, bubbleH = w)
        assertEquals(1080 - w - (20 * 2.75f).toInt(), pos.x)
    }

    @Test fun ySnapsToNearestOf100AnchorsWithinMargins() {
        val top = p.snap(x = 900, y = -500, bubbleW = w, bubbleH = w)
        assertEquals((56 * 2.75f).toInt(), top.y)
        assertEquals(0, store.saved!!.yIndex)
        val bottom = p.snap(x = 900, y = 99_999, bubbleW = w, bubbleH = w)
        assertEquals(99, store.saved!!.yIndex)
        assertEquals(2400 - (56 * 2.75f).toInt() - w, bottom.y)
    }

    @Test fun positionIsRememberedAcrossInstances() {
        p.snap(x = 10, y = 300, bubbleW = w, bubbleH = w)
        val again = BubblePositioner(1080, 2400, 2.75f, store).position(w, w)
        assertEquals((20 * 2.75f).toInt(), again.x)
    }

    @Test fun rightDockedBubbleGrowsLeftwards() {
        val small = p.position(w, w)
        val wide = p.position(230 * 3, w)
        assertEquals(small.x + w - 230 * 3, wide.x)
    }

    @Test fun marginsScaleWithBubbleSize() {
        val big = BubblePositioner(1080, 2400, 2.75f, store, scale = 1.5f)
        val bw = (84 * 2.75f).toInt()
        assertEquals((30 * 2.75f).toInt(), big.xFor(BubblePositioner.Side.LEFT, bw))
        assertEquals(1080 - bw - (30 * 2.75f).toInt(), big.xFor(BubblePositioner.Side.RIGHT, bw))
        assertEquals((84 * 2.75f).toInt(), big.yForIndex(0, bw))
        assertEquals(2400 - (84 * 2.75f).toInt() - bw, big.yForIndex(99, bw))
        val small = BubblePositioner(1080, 2400, 2.75f, store, scale = 0.75f)
        assertEquals((15 * 2.75f).toInt(), small.xFor(BubblePositioner.Side.LEFT, bw))
    }

    @Test fun snappedBubbleAt150PercentIsFullyOnScreenInEveryState() {
        // A small 360dp phone at density 3: the 345dp recording row is wider than screen − 30dp.
        val sw = 1080; val sh = 1920; val d = 3f
        val big = BubblePositioner(sw, sh, d, store, scale = 1.5f)
        for (wDp in listOf(36f, 56f, 120f, 160f, 176f, 230f)) for (hDp in listOf(36f, 56f)) {
            val bw = (wDp * 1.5f * d).toInt(); val bh = (hDp * 1.5f * d).toInt()
            for ((x, y) in listOf(-500 to -500, 99_999 to 99_999, 10 to 900, 900 to 10)) {
                val pos = big.snap(x, y, bw, bh)
                assertTrue("$wDp×$hDp from $x,$y → $pos", pos.x >= 0 && pos.x + bw <= sw && pos.y >= 0 && pos.y + bh <= sh)
            }
        }
    }

    @Test fun savedAnchorSurvivesASizeChange() {
        p.snap(x = 10, y = 1200, bubbleW = w, bubbleH = w)
        val saved = store.saved!!
        val big = BubblePositioner(1080, 2400, 2.75f, store, scale = 1.5f)
        val bw = (84 * 2.75f).toInt()
        val pos = big.position(bw, bw)
        assertEquals(big.xFor(BubblePositioner.Side.LEFT, bw), pos.x)
        assertEquals(big.yForIndex(saved.yIndex, bw), pos.y)
        assertEquals(saved, store.saved)
    }

    @Test fun clampKeepsDragOnScreen() {
        val c = p.clampDrag(x = -50, y = 5000, bubbleW = w, bubbleH = w)
        assertEquals(0, c.x)
        assertEquals(2400 - w, c.y)
    }

    @Test fun aRotationPutsTheBubbleBackOnScreen() {
        // Snapped to the right edge in landscape (2400 wide), then the phone turns to portrait.
        val land = BubblePositioner(2400, 1080, 2.75f, store)
        val placed = land.snap(2400 - w, 700, w, w)
        val port = BubblePositioner(1080, 2400, 2.75f, store)
        assertTrue("off-screen in portrait before", placed.x + w > 1080)
        val now = port.refit(2400, 1080, w, w)!!
        assertEquals(port.position(w, w), now)
        assertTrue(now.x in 0..1080 - w && now.y in 0..2400 - w)
        assertEquals(BubblePositioner.Side.RIGHT, store.saved!!.side) // the anchor, not the pixels, carries over
    }

    @Test fun theSameScreenKeepsWhereTheBubbleIs() {
        assertEquals(null, p.refit(1080, 2400, w, w))
    }
}

class WindowAttachmentTest {
    private var held = false // the window manager holds the view
    private var laidOut = false
    private var addThrows: RuntimeException? = null
    private var clock = 0L
    private val w = WindowAttachment(
        add = {
            addThrows?.let { throw it }
            check(!held) { "View x has already been added to the window manager." }
            held = true
        },
        remove = { require(held) { "not attached" }; held = false; laidOut = false },
        laidOut = { laidOut },
        now = { clock },
    )

    @Test fun anAddThatThrowsAlreadyAddedCountsAsAttached() {
        held = true // the window manager kept it although we lost track
        w.attach()
        assertTrue(w.attached)
    }

    @Test fun anyOtherIllegalStateIsNotAttached() {
        addThrows = IllegalStateException("window manager is gone")
        w.attach()
        assertFalse(w.attached)
    }

    @Test fun aRejectedAddIsRetriedByTheWatchdog() {
        addThrows = RuntimeException("bad token")
        w.attach(); assertFalse(w.attached); assertFalse(held)
        addThrows = null
        assertEquals(WindowAttachment.Tick.LOST, w.tick(visible = true))
        repeat(WindowAttachment.MISSING_TICKS - 2) { assertEquals(WindowAttachment.Tick.STILL_LOST, w.tick(visible = true)) }
        assertFalse(w.attached)
        assertEquals(WindowAttachment.Tick.READDED, w.tick(visible = true))
        assertTrue(w.attached); assertTrue(held)
    }

    @Test fun ensureLeavesAJustAddedWindowAlone() {
        w.attach() // added, not laid out yet
        clock += WindowAttachment.ADD_GRACE_MS - 1
        assertFalse(w.ensure())
        assertTrue(w.attached); assertTrue(held)
    }

    @Test fun ensureReAddsAWindowHeldButNeverShown() {
        w.attach()
        clock += WindowAttachment.ADD_GRACE_MS
        // Before, the re-add threw "already added", attached went false and every later
        // update and watchdog tick skipped the window for good.
        assertTrue(w.ensure())
        assertTrue(w.attached); assertTrue(held)
    }

    @Test fun aDroppedWindowIsReAddedAfterThreeTicks() {
        w.attach(); laidOut = true
        assertEquals(WindowAttachment.Tick.OK, w.tick(visible = true))
        held = false; laidOut = false // the system dropped the window
        clock += 15_000
        repeat(WindowAttachment.MISSING_TICKS - 1) { w.tick(visible = true) }
        assertEquals(WindowAttachment.Tick.READDED, w.tick(visible = true))
        assertTrue(w.attached); assertTrue(held)
    }

    @Test fun anInvisibleBubbleIsNotReAdded() {
        w.attach(); held = false
        repeat(WindowAttachment.MISSING_TICKS * 2) { assertEquals(WindowAttachment.Tick.OK, w.tick(visible = false)) }
        assertFalse(held)
    }

    @Test fun detachRemovesAWindowWeLostTrackOf() {
        held = true
        w.detach()
        assertFalse(held); assertFalse(w.attached)
    }
}

class WaveformTest {
    @Test fun tenBarsWithSymmetricScale() = assertEquals(10, Waveform.SCALE.size)

    @Test fun silentLevelGivesMinimumHeights() {
        val h = Waveform.barHeightsDp(tMs = 123, level = 0f)
        assertTrue(h.all { it == 3f })
    }

    @Test fun fullLevelCentreBarsReachBaseHeightAtPeakKeyframe() {
        // kf(0.4) = 1 → bar 4 (scale 1) at t where (t + 0.1·4) mod 1 = 0.4 → t = 0
        val h = Waveform.barHeightsDp(tMs = 0, level = 1f)
        assertEquals(32f, h[4], 0.01f)
    }

    @Test fun keyframesInterpolateLinearly() {
        assertEquals(0.57f, Waveform.keyframe(0f), 1e-4f)
        assertEquals(0.655f, Waveform.keyframe(0.1f), 1e-3f)
        assertEquals(1f, Waveform.keyframe(0.4f), 1e-4f)
        assertEquals(0.57f, Waveform.keyframe(1f), 1e-4f)
    }

    @Test fun smoothingMoves15PercentPerFrame() {
        val s = Waveform.Smoother()
        assertEquals(0.15f, s.step(1f), 1e-5f)
        assertEquals(0.2775f, s.step(1f), 1e-4f)
    }
}

class BubbleKeyboardTest {
    private val store = object : BubblePositioner.Store {
        override fun load(): BubblePositioner.Saved? = null
        override fun save(s: BubblePositioner.Saved) = Unit
    }
    private val h = 150
    private val gap = BubblePositioner.KEYBOARD_GAP_DP // density 1, scale 1

    /** A 1000x[screenH] px screen at density 1 with the keyboard's top edge at [top]. */
    private fun p(top: Int?, screenH: Int = 2000) = BubblePositioner(1000, screenH, 1f, store, keyboardTop = top)

    @Test fun noKeyboardKeepsTheSavedSpot() = assertEquals(1700, p(null).shownY(1700, h))

    @Test fun aBubbleUnderTheKeyboardSitsFullyAboveIt() {
        val y = p(1200).shownY(1700, h)
        assertEquals(1200 - gap - h, y)
        assertTrue(y + h <= 1200)
    }

    @Test fun aBubbleOverlappingTheKeyboardTopIsLiftedToo() = assertEquals(1200 - gap - h, p(1200).shownY(1100, h))

    @Test fun aBubbleAlreadyAboveTheKeyboardStaysPut() {
        assertEquals(300, p(1200).shownY(300, h))
        assertEquals(1200 - gap - h, p(1200).shownY(1200 - gap - h, h))
    }

    @Test fun aTinyScreenClampsToTheTop() = assertEquals(0, p(150, screenH = 300).shownY(200, h))

    @Test fun aKeyboardTopBelowTheScreenIsClampedToIt() = assertEquals(2000 - gap - h, p(2400).shownY(1900, h))

    @Test fun anImplausiblyHighKeyboardTopIsIgnored() {
        assertEquals(1700, p(0).shownY(1700, h)) // full-height IME window
        assertEquals(1700, p(700).shownY(1700, h)) // floating keyboard above 40% of the screen
        assertEquals(800 - gap - h, p(800).shownY(1700, h)) // exactly 40%: a real keyboard
    }

    @Test fun aDragStaysAboveTheKeyboardSoItIsDrawnWhereItIs() {
        val c = p(1200).clampDrag(500, 1900, h, h, aboveKeyboard = true)
        assertEquals(1200 - gap - h, c.y)
        assertEquals(c.y, p(1200).shownY(c.y, h))
    }

    @Test fun aResizeClampIgnoresTheKeyboardSoTheRestingSpotStays() =
        assertEquals(1700, p(1200).clampDrag(500, 1700, h, h).y)
}
