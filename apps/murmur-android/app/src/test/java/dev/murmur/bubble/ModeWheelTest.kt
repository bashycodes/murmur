package dev.murmur.bubble

import dev.murmur.bubble.BubblePositioner.Side
import dev.murmur.bubble.ModeWheel.Hit
import dev.murmur.bubble.WheelSession.Outcome
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.hypot

class ModeWheelTest {
    private val dp = 2.625f
    /** A 411×891dp phone, the bubble's 56dp tile 20dp from either edge. */
    private val area = ModeWheel.Area(0f, 24 * dp, 411 * dp, 891 * dp)
    private fun cx(side: Side) = if (side == Side.LEFT) 48 * dp else (411 - 48) * dp
    private fun plugins(n: Int) = List(n) { WheelItem.Plugin("p$it", "Plugin $it", "webhook") }
    private fun content(n: Int, command: Boolean = true, translate: Boolean = true) = wheel(command, translate, plugins(n))

    // ---- pages ----

    @Test fun upToThreePluginsGetASliceEach() {
        assertEquals(listOf(WheelItem.Command, WheelItem.Translate) + plugins(1), ModeWheel.page(content(1), 0))
        assertEquals(listOf(WheelItem.Command, WheelItem.Translate) + plugins(3), ModeWheel.page(content(3), 0))
    }

    @Test fun sixSlicesFitThenFiveAndMore() {
        assertEquals(listOf(WheelItem.Command, WheelItem.Translate) + plugins(4), ModeWheel.page(content(4), 0))
        assertEquals(listOf(WheelItem.Command, WheelItem.Translate) + plugins(3) + WheelItem.More, ModeWheel.page(content(5), 0))
        assertEquals(plugins(6).drop(3) + WheelItem.Back, ModeWheel.page(content(6), 1))
    }

    @Test fun manyPluginsPageOnWithMoreUntilTheLast() {
        val c = content(12)
        assertEquals(plugins(12).subList(3, 7) + WheelItem.More + WheelItem.Back, ModeWheel.page(c, 1))
        assertEquals(plugins(12).subList(7, 12) + WheelItem.Back, ModeWheel.page(c, 2))
    }

    @Test fun everyPageHasAtMostSixSlicesAndEveryItemIsOnExactlyOne() {
        for (n in 0..30) {
            val c = WheelContent(listOf(WheelItem.CopyLast, WheelItem.Command, WheelItem.Translate) + plugins(n))
            val pages = ModeWheel.pages(c)
            assertTrue("$n", pages.all { it.size <= ModeWheel.PAGE_SLICES })
            assertEquals("$n", c.shown, pages.flatten().filter { it != WheelItem.More && it != WheelItem.Back })
            assertEquals("$n: More on all pages but the last", pages.size - 1, pages.count { WheelItem.More in it })
        }
    }

    @Test fun modesFollowTheirSettings() {
        assertEquals(plugins(2), ModeWheel.page(content(2, command = false, translate = false), 0))
        assertEquals(listOf(WheelItem.Translate), ModeWheel.page(content(0, command = false), 0))
        assertTrue(content(0, command = false, translate = false).isEmpty)
    }

    // ---- with a selection (slice 11) ----

    private fun sel(editable: Boolean) = dev.murmur.command.SelectionRead.Selection("Sample selected words", editable, 21)
    private val mixed = listOf(
        WheelItem.Plugin("w", "Add a task", "webhook"), WheelItem.Plugin("c", "Show it", "popup"),
        WheelItem.Plugin("p", "Paste it", "paste"), WheelItem.Plugin("s", "Script", "script"),
    )

    @Test fun withoutASelectionTheWheelIsUnchanged() {
        val c = wheel(true, true, mixed)
        assertEquals(c, ModeWheel.forSelection(c, null))
        assertEquals(listOf(WheelItem.Command, WheelItem.Translate) + mixed, ModeWheel.page(c, 0))
    }

    @Test fun aSelectionInAFieldOffersReadAloudCommandModeAndTextPlugins() {
        val c = ModeWheel.forSelection(wheel(true, true, mixed), sel(editable = true))
        assertEquals(listOf(WheelItem.ReadAloud, WheelItem.Command) + mixed.take(2), ModeWheel.page(c, 0))
    }

    @Test fun aSelectionOutsideAFieldHasNoCommandMode() {
        val c = ModeWheel.forSelection(wheel(true, true, mixed), sel(editable = false))
        assertEquals(listOf(WheelItem.ReadAloud) + mixed.take(2), ModeWheel.page(c, 0))
        // No field focused at all: Command Mode was already off.
        assertEquals(listOf(WheelItem.ReadAloud), ModeWheel.page(ModeWheel.forSelection(wheel(false, false, emptyList()), sel(true)), 0))
    }

    @Test fun aSelectedTextPluginShowsOnlyWithASelectionWhateverItsOutput() {
        // D187: a paste one too (its answer replaces the selection); hidden, not dropped, without one.
        val shorter = WheelItem.Plugin("t", "Make it shorter", "paste", onSelection = true)
        val c = wheel(true, true, mixed + shorter)
        assertEquals(listOf(WheelItem.Command, WheelItem.Translate) + mixed, ModeWheel.page(c, 0))
        assertEquals(listOf(WheelItem.ReadAloud, WheelItem.Command) + mixed.take(2) + shorter, ModeWheel.page(ModeWheel.forSelection(c, sel(true)), 0))
        assertTrue("nothing else: an empty wheel", WheelContent(listOf(shorter)).isEmpty)
    }

    @Test fun aSelectionAloneIsNotAnEmptyWheel() {
        assertTrue(!ModeWheel.forSelection(wheel(false, false, emptyList()), sel(false)).isEmpty)
    }

    @Test fun theTipSaysTheSelectionIsSent() {
        val c = ModeWheel.forSelection(wheel(false, false, mixed), sel(false))
        val s = WheelSession(c, dp) { n -> ModeWheel.layout(n, cx(Side.RIGHT), 500 * dp, Side.RIGHT, area, dp) }
        s.layout.slices[0].let { s.move(it.x, it.y, 0) }
        assertEquals("Release to read the selection aloud", s.tip())
        s.layout.slices[1].let { s.move(it.x, it.y, 0) }
        assertEquals("Release to send the selection to Add a task", s.tip())
    }

    @Test fun theCarouselOrderIsKeptAcrossPages() {
        // D168: a mode the user put after the plugins stays there.
        val ps = plugins(5)
        val c = WheelContent(listOf(ps[0], WheelItem.CopyLast, ps[1], ps[2], WheelItem.Command, ps[3], ps[4], WheelItem.Translate))
        assertEquals(listOf(ps[0], WheelItem.CopyLast, ps[1], ps[2], WheelItem.Command, WheelItem.More), ModeWheel.page(c, 0))
        assertEquals(listOf(ps[3], ps[4], WheelItem.Translate, WheelItem.Back), ModeWheel.page(c, 1))
        // Read aloud keeps its place but needs the selection.
        val r = WheelContent(listOf(ps[0], WheelItem.ReadAloud))
        assertEquals(listOf(ps[0]), ModeWheel.page(r, 0))
        assertEquals(listOf(ps[0], WheelItem.ReadAloud), ModeWheel.page(ModeWheel.forSelection(r, sel(false)), 0))
    }

    @Test fun carouselKeysBecomeTheItemsThatCanShowNow() {
        // D168: Command Mode in any text field (selection or not); Translate in a field with a target; Copy last after a dictation.
        val keys = listOf(dev.murmur.data.Carousel.COPY_LAST, dev.murmur.data.Carousel.READ_ALOUD, "plugin:p1", dev.murmur.data.Carousel.TRANSLATE, dev.murmur.data.Carousel.COMMAND, "plugin:gone")
        val ps = plugins(2).associateBy { it.id }
        assertEquals(listOf(WheelItem.CopyLast, WheelItem.ReadAloud, ps["p1"], WheelItem.Translate, WheelItem.Command), ModeWheel.items(keys, ps, field = true, translateTarget = true, lastText = true))
        assertEquals("no target: no Translate", listOf(WheelItem.ReadAloud, ps["p1"], WheelItem.Command), ModeWheel.items(keys, ps, field = true, translateTarget = false, lastText = false))
        assertEquals("no field", listOf(WheelItem.ReadAloud, ps["p1"]), ModeWheel.items(keys, ps, field = false, translateTarget = true, lastText = false))
    }

    @Test fun talkBackGetsOneActionPerFirstPageSlice() {
        assertEquals(
            listOf("Command Mode", "Translate", "Run Plugin 0", "Run Plugin 1", "Run Plugin 2", "More modes"),
            ModeWheel.accessibilityActions(content(6)).map { it.action },
        )
        assertEquals(listOf("Run Plugin 0"), ModeWheel.accessibilityActions(content(1, command = false, translate = false)).map { it.action })
    }

    // ---- geometry ----

    private fun assertOnScreenAndApart(l: ModeWheel.Layout, why: String) {
        val r = ModeWheel.SLICE_DP * ModeWheel.HOVER_SCALE * dp
        for (p in l.slices) {
            assertTrue("$why: $p off-screen", p.x - r >= area.left && p.x + r <= area.right && p.y - r >= area.top && p.y + r <= area.bottom)
        }
        for (i in l.slices.indices) for (j in i + 1 until l.slices.size) {
            val d = hypot(l.slices[i].x - l.slices[j].x, l.slices[i].y - l.slices[j].y)
            assertTrue("$why: slices $i and $j overlap ($d)", d >= 2 * ModeWheel.SLICE_DP * dp)
        }
    }

    @Test fun neverOffScreenNorOverlappingAtAnyEdgeHeightOrCount() {
        for (side in Side.entries) for (n in listOf(1, 2, 3, 4, 5, 6, 7)) {
            var y = area.top + 28 * dp
            while (y <= area.bottom - 28 * dp) {
                assertOnScreenAndApart(ModeWheel.layout(n, cx(side), y, side, area, dp), "$side n=$n y=${y / dp}dp")
                y += 13 * dp
            }
        }
    }

    @Test fun opensAwayFromTheDockedEdge() {
        for (n in listOf(3, 6)) {
            val right = ModeWheel.layout(n, cx(Side.RIGHT), 450 * dp, Side.RIGHT, area, dp)
            assertTrue(right.slices.all { it.x < right.cx })
            val left = ModeWheel.layout(n, cx(Side.LEFT), 450 * dp, Side.LEFT, area, dp)
            assertTrue(left.slices.all { it.x > left.cx })
        }
    }

    @Test fun midScreenItIsASymmetricHalfCircleTopToBottom() {
        val l = ModeWheel.layout(5, cx(Side.RIGHT), 450 * dp, Side.RIGHT, area, dp)
        assertEquals(ModeWheel.RADIUS_DP * dp, l.radius, 0.01f)
        assertTrue("first slice on top", l.slices.first().y < l.cy && l.slices.last().y > l.cy)
        assertEquals(l.cy, l.slices[2].y, 0.5f) // the middle one straight out
        assertEquals(l.cx - l.radius, l.slices[2].x, 0.5f)
    }

    @Test fun nearTheTopOrBottomTheArcTurnsToTheMiddle() {
        val top = ModeWheel.layout(6, cx(Side.RIGHT), area.top + 60 * dp, Side.RIGHT, area, dp)
        assertTrue(top.slices.count { it.y > top.cy } > top.slices.count { it.y < top.cy })
        val bottom = ModeWheel.layout(6, cx(Side.LEFT), area.bottom - 60 * dp, Side.LEFT, area, dp)
        assertTrue(bottom.slices.count { it.y < bottom.cy } > bottom.slices.count { it.y > bottom.cy })
    }

    @Test fun aKeyboardIsTheBottomEdge() {
        val kb = area.copy(bottom = 560 * dp)
        val l = ModeWheel.layout(6, cx(Side.RIGHT), 500 * dp, Side.RIGHT, kb, dp)
        assertTrue(l.slices.all { it.y + ModeWheel.SLICE_DP * ModeWheel.HOVER_SCALE * dp <= kb.bottom })
    }

    // ---- hit-testing ----

    private val mid = ModeWheel.layout(5, cx(Side.RIGHT), 450 * dp, Side.RIGHT, area, dp)

    @Test fun hitByDistanceThenNearestSlice() {
        assertEquals(Hit.Centre, ModeWheel.hit(mid, mid.cx + 10 * dp, mid.cy, dp))
        assertEquals(Hit.Outside, ModeWheel.hit(mid, mid.cx - mid.radius - 80 * dp, mid.cy, dp))
        for ((i, p) in mid.slices.withIndex()) {
            assertEquals(Hit.Slice(i), ModeWheel.hit(mid, p.x, p.y, dp))
            assertEquals(Hit.Slice(i), ModeWheel.hit(mid, p.x + 20 * dp, p.y - 10 * dp, dp))
        }
        // Inside the ring, past the centre zone, but far from every slice (behind the bubble, toward the edge).
        assertEquals(Hit.Gap, ModeWheel.hit(mid, mid.cx + 90 * dp, mid.cy, dp))
    }

    // ---- one hold ----

    private fun session(c: WheelContent) =
        WheelSession(c, dp) { n -> ModeWheel.layout(n, cx(Side.RIGHT), 450 * dp, Side.RIGHT, area, dp) }

    @Test fun releaseOnASlicePicksIt() {
        val s = session(content(3))
        val p = s.layout.slices[2]
        assertTrue("hover change ticks", s.move(p.x, p.y, 0))
        assertTrue("same slice: no second tick", !s.move(p.x + 2, p.y, 10))
        assertEquals("Release to start Plugin 0", s.tip())
        assertEquals(Outcome.Pick(plugins(1)[0]), s.release(p.x, p.y, 20))
    }

    @Test fun releaseAtTheCentreOrOutsideCancels() {
        val s = session(content(3))
        assertEquals(Outcome.Cancel, s.release(s.layout.cx, s.layout.cy, 0))
        val o = session(content(3))
        o.move(0f, 0f, 0)
        assertEquals("Release to cancel", o.tip())
        assertEquals(Outcome.Cancel, o.release(0f, 0f, 0))
        assertEquals(Outcome.Cancel, session(content(3)).release(mid.cx + 90 * dp, mid.cy, 0))
    }

    /** Leave the slice for the centre zone and come back: a real re-entry. */
    private fun reenter(s: WheelSession, p: ModeWheel.Pt, now: Long) { s.move(s.layout.cx, s.layout.cy, now); s.move(p.x, p.y, now) }

    @Test fun dwellOnMorePagesToTheNextAndBackReturnsAfterAReentry() {
        val s = session(content(6))
        val more = s.layout.slices.last()
        s.move(more.x, more.y, 1000)
        assertTrue("not yet", !s.tick(1000 + ModeWheel.DWELL_MS - 1))
        assertTrue(s.tick(1000 + ModeWheel.DWELL_MS))
        assertEquals(plugins(6).drop(3) + WheelItem.Back, s.items)
        val back = s.layout.slices.last()
        reenter(s, back, 2000)
        assertEquals("Hold to go back", s.tip())
        assertTrue(s.tick(2000 + ModeWheel.DWELL_MS))
        assertEquals(0, s.page)
    }

    @Test fun aStationaryFingerOnMorePagesOnceAndNeverPingPongs() {
        val s = session(content(6))
        val more = s.layout.slices.last()
        s.move(more.x, more.y, 0)
        assertTrue(s.tick(ModeWheel.DWELL_MS))
        // The finger stays put (wiggles inside the same spot): whatever sits under it, the page holds.
        for (t in 1..10) {
            s.move(more.x + 1, more.y, t * ModeWheel.DWELL_MS)
            assertTrue("no flip at tick $t", !s.tick(t * ModeWheel.DWELL_MS + ModeWheel.DWELL_MS))
        }
        assertEquals(1, s.page)
        assertEquals("Release for the list, or slide to a mode", s.tip())
        assertEquals("rested on More, never left: the list", Outcome.List, s.release(more.x, more.y, 20_000))
    }

    @Test fun releaseOnMoreOpensTheListAndOnAReenteredBackCancels() {
        val s = session(content(6))
        val more = s.layout.slices.last()
        assertEquals(Outcome.List, s.release(more.x, more.y, 0))
        val b = session(content(6))
        val m = b.layout.slices.last()
        b.move(m.x, m.y, 0); b.tick(ModeWheel.DWELL_MS)
        val back = b.layout.slices.last()
        reenter(b, back, ModeWheel.DWELL_MS + 1)
        assertEquals(Outcome.Cancel, b.release(back.x, back.y, ModeWheel.DWELL_MS + 2))
    }

    @Test fun afterPagingAPluginUnderTheFingerIsPickedOnceItIsReached() {
        val s = session(content(6))
        val m = s.layout.slices.last()
        s.move(m.x, m.y, 0); s.tick(ModeWheel.DWELL_MS)
        val p = s.layout.slices[0]
        s.move(p.x, p.y, 500)
        assertEquals(Outcome.Pick(plugins(6)[3]), s.release(p.x, p.y, 600))
    }

    @Test fun aPluginSliceDoesNotDwell() {
        val s = session(content(6))
        val p = s.layout.slices[2]
        s.move(p.x, p.y, 0)
        assertTrue(!s.tick(10_000))
        assertEquals(0, s.page)
    }
}
