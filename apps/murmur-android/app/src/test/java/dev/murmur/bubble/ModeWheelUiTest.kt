package dev.murmur.bubble

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.command.SelectionRead
import dev.murmur.session.DictationState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper
import java.io.File

/**
 * The mode wheel on a real (Robolectric) bubble: a hold never records, only the wheel answers it; TalkBack's
 * custom actions; and the screenshots the design asks for, drawn to app/build/reports/screens/wheel/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ModeWheelUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val names = listOf("Add a task", "Log expense", "Ask my notes", "Reply politely", "Home lights", "Daily journal")
    private val sinks = listOf("webhook", "webhook", "popup", "paste", "webhook", "webhook")
    private fun plugins(n: Int) = List(n) { WheelItem.Plugin("sample-$it", names[it], sinks[it], "Sends to hooks.example.com") }

    private class Host(var content: WheelContent?, val selection: SelectionRead.Selection? = null) : BubbleOverlay.WheelHost {
        val picks = mutableListOf<WheelItem>()
        val picked = mutableListOf<SelectionRead.Selection?>()
        var opened = 0
        var reads = 0
        override fun wheelContent() = content
        override fun onWheelOpen(): Boolean { opened++; return false }
        override fun onWheelEmpty(notice: Boolean) = Unit
        override fun onWheelTick() = Unit
        override fun readSelection(): SelectionRead.Selection? { reads++; return selection }
        override fun onWheelPick(item: WheelItem, selection: SelectionRead.Selection?) { picks += item; picked += selection }
    }

    private class Listener : BubbleView.Listener {
        val taps = mutableListOf<BubbleButton>()
        override fun onTap(button: BubbleButton) { taps += button }
        override fun onDragStart() = Unit
        override fun onDragBy(dx: Float, dy: Float) = Unit
        override fun onDragEnd() = Unit
    }

    private val noStore = object : BubblePositioner.Store {
        override fun load(): BubblePositioner.Saved? = null
        override fun save(s: BubblePositioner.Saved) = Unit
    }

    private fun overlay(host: Host, l: Listener = Listener()) =
        BubbleOverlay(ctx, noStore, l, { false }, { _, _ -> }, host).apply {
            attach()
            render(BubbleUi(DictationState.Ready))
            ShadowLooper.idleMainLooper()
        }

    private fun touch(v: View, action: Int, x: Float, y: Float, down: Long) {
        val e = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0)
        v.dispatchTouchEvent(e)
        e.recycle()
    }

    /** D179: over the covered lock screen Android shows only windows with FLAG_SHOW_WHEN_LOCKED; on for that run only. */
    @Suppress("DEPRECATION")
    @Test fun theBubbleShowsOverTheLockScreenOnlyWhileAsked() {
        val o = overlay(Host(wheel(true, true, plugins(3))))
        val f = android.view.WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
        fun flags() = (o.view.rootView.layoutParams as android.view.WindowManager.LayoutParams).flags and f
        assertEquals(0, flags())
        o.showOverLockScreen(true)
        assertEquals(f, flags())
        o.showOverLockScreen(false)
        assertEquals(0, flags())
    }

    @Test fun aHoldOpensTheWheelAndNeverRecordsReleaseAtTheCentreCancels() {
        val host = Host(wheel(true, true, plugins(3)))
        val l = Listener()
        val o = overlay(host, l)
        val v = o.view
        val t = SystemClock.uptimeMillis()
        touch(v, MotionEvent.ACTION_DOWN, 20f, 20f, t)
        ShadowLooper.idleMainLooper(ViewConfiguration.getLongPressTimeout() + 50L, java.util.concurrent.TimeUnit.MILLISECONDS)
        touch(v, MotionEvent.ACTION_UP, 20f, 20f, t)
        assertEquals(1, host.opened)
        assertEquals("no pick at the centre", emptyList<WheelItem>(), host.picks)
        assertEquals("a hold is not a tap (no dictation)", emptyList<BubbleButton>(), l.taps)
    }

    private val selected = SelectionRead.Selection("Buy oat milk and bread", editable = false, chars = 22, app = "com.example.notes")

    /** Hold on the bubble, slide to first-page slice [index] (or stay put with null), release. The slices shown. */
    private fun holdAndRelease(o: BubbleOverlay, index: Int?): List<WheelItem> {
        val v = o.view
        val t = SystemClock.uptimeMillis()
        touch(v, MotionEvent.ACTION_DOWN, 20f, 20f, t)
        ShadowLooper.idleMainLooper(ViewConfiguration.getLongPressTimeout() + 50L, java.util.concurrent.TimeUnit.MILLISECONDS)
        val s = o.wheelSession!!
        val items = s.items
        // The wheel hit-tests raw screen px, which an obtained event's x / y are here.
        val (x, y) = index?.let { s.layout.slices[it] }?.let { it.x to it.y } ?: (20f to 20f)
        touch(v, MotionEvent.ACTION_MOVE, x, y, t)
        touch(v, MotionEvent.ACTION_UP, x, y, t)
        return items
    }

    @Test fun theSelectionIsReadOncePerOpenAndRidesWithThePick() {
        val host = Host(wheel(true, true, plugins(3)), selected)
        val o = overlay(host)
        val shown = holdAndRelease(o, null)
        assertEquals(1, host.reads)
        assertEquals(listOf(WheelItem.ReadAloud) + plugins(3).filter { it.sink != "paste" }, shown)
        holdAndRelease(o, 1)
        assertEquals("one read per hold", 2, host.reads)
        assertEquals(listOf<WheelItem>(plugins(1)[0]), host.picks)
        assertEquals(listOf<SelectionRead.Selection?>(selected), host.picked)
        // TalkBack's actions never read the screen.
        o.view.createAccessibilityNodeInfo()
        assertEquals(2, host.reads)
    }

    @Test fun withoutASelectionTheWheelIsUnchanged() {
        val host = Host(wheel(true, true, plugins(3)))
        val o = overlay(host)
        val shown = holdAndRelease(o, 0)
        assertEquals(1, host.reads)
        assertEquals(listOf(WheelItem.Command, WheelItem.Translate) + plugins(3), shown)
        assertEquals(listOf<WheelItem>(WheelItem.Command), host.picks)
        assertEquals(listOf<SelectionRead.Selection?>(null), host.picked)
    }

    @Test fun aTapStillDictates() {
        val host = Host(wheel(true, true, plugins(3)))
        val l = Listener()
        val v = overlay(host, l).view
        val t = SystemClock.uptimeMillis()
        touch(v, MotionEvent.ACTION_DOWN, 20f, 20f, t)
        touch(v, MotionEvent.ACTION_UP, 20f, 20f, t)
        assertEquals(listOf(BubbleButton.MAIN), l.taps)
        assertEquals(0, host.opened)
    }

    @Test fun talkBackHasOneActionPerSliceAndRunsItWithoutADrag() {
        val host = Host(wheel(true, true, plugins(6)))
        val v = overlay(host).view
        val info = v.createAccessibilityNodeInfo()
        val labels = info.actionList.filter { it.id in WHEEL_IDS }.map { it.label.toString() }
        assertEquals(listOf("Command Mode", "Translate", "Run Add a task", "Run Log expense", "Run Ask my notes", "More modes"), labels)
        assertTrue(info.actionList.any { it.id == AccessibilityNodeInfo.ACTION_LONG_CLICK })
        assertTrue(v.performAccessibilityAction(R.id.wheel_action_2, null))
        assertTrue(v.performAccessibilityAction(R.id.wheel_action_0, null))
        assertEquals(listOf<WheelItem>(plugins(1)[0], WheelItem.Command), host.picks)
    }

    @Test fun talkBackMoreListsEveryItemBuiltInsAfterThePluginsToo() {
        // D168: a built-in the user put after the plugins is past page 0, so More's list must offer it.
        val host = Host(WheelContent(plugins(6) + WheelItem.Translate))
        val o = overlay(host)
        val v = o.view
        assertEquals(6, v.createAccessibilityNodeInfo().actionList.count { it.id in WHEEL_IDS })
        assertTrue(v.performAccessibilityAction(R.id.wheel_action_5, null))
        ShadowLooper.idleMainLooper()
        val chooser = walk(o.chooserView!!).filterIsInstance<WheelChooserView>().single()
        val rows = walk(chooser).filter { it.isClickable && it.contentDescription != null }.map { it.contentDescription.toString() }
        assertTrue(rows.toString(), "Translate" in rows)
        walk(chooser).first { it.isClickable && it.contentDescription == "Translate" }.performClick()
        assertEquals(listOf<WheelItem>(WheelItem.Translate), host.picks)
    }

    private fun walk(v: View): List<View> = listOf(v) + ((v as? android.view.ViewGroup)?.let { g -> (0 until g.childCount).flatMap { walk(g.getChildAt(it)) } } ?: emptyList())

    @Test fun noTalkBackActionsWhileTheBubbleIgnoresHolds() {
        val v = overlay(Host(null)).view
        assertTrue(v.createAccessibilityNodeInfo().actionList.none { it.id in WHEEL_IDS })
    }

    private val WHEEL_IDS = setOf(R.id.wheel_action_0, R.id.wheel_action_1, R.id.wheel_action_2, R.id.wheel_action_3, R.id.wheel_action_4, R.id.wheel_action_5)

    // ---- screenshots ----

    private val outDir = File("build/reports/screens/wheel").apply { mkdirs() }

    /** A plain chat app behind the bubble, the bubble docked on [side] at [cyDp], the wheel round it. */
    private fun shot(
        name: String, side: BubblePositioner.Side, cyDp: Float, content: WheelContent,
        keyboardTopDp: Float? = null, notice: Boolean = false, prepare: (WheelSession) -> Unit = {},
    ) {
        val m = ctx.resources.displayMetrics
        val d = m.density
        val w = m.widthPixels; val h = m.heightPixels
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(Color.parseColor("#1a1a1a"))
        val p = Paint(Paint.ANTI_ALIAS_FLAG)
        p.color = Color.parseColor("#2a2a29")
        for ((i, y) in listOf(180f, 260f, 340f, 420f).withIndex()) {
            val left = if (i % 2 == 0) 16 * d else w - 260 * d
            c.drawRoundRect(RectF(left, y * d, left + 240 * d, (y + 56) * d), 18 * d, 18 * d, p)
        }
        p.color = Color.parseColor("#30302f"); c.drawRect(0f, 0f, w.toFloat(), 80 * d, p)
        if (keyboardTopDp != null) { p.color = Color.parseColor("#262626"); c.drawRect(0f, keyboardTopDp * d, w.toFloat(), h.toFloat(), p) }
        // The bubble's resting tile.
        val bubble = BubbleView(ctx, Listener())
        bubble.update(BubbleUi(DictationState.Ready))
        bubble.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED)
        bubble.layout(0, 0, bubble.measuredWidth, bubble.measuredHeight)
        val bx = if (side == BubblePositioner.Side.LEFT) 20 * d else w - 20 * d - bubble.measuredWidth
        val by = cyDp * d - bubble.measuredHeight / 2f
        c.save(); c.translate(bx, by); bubble.draw(c); c.restore()
        val cx = bx + bubble.measuredHeight / 2f; val cy = by + bubble.measuredHeight / 2f
        val area = ModeWheel.Area(0f, 24 * d, w.toFloat(), keyboardTopDp?.times(d) ?: h.toFloat())
        val s = WheelSession(content, d) { n -> ModeWheel.layout(n, cx, cy, side, area, d) }
        prepare(s)
        val wheel = ModeWheelView(ctx)
        wheel.area = area; wheel.notice = notice; wheel.session = s
        wheel.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        wheel.layout(0, 0, w, h)
        wheel.draw(c)
        File(outDir, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun hover(s: WheelSession, i: Int) { val p = s.layout.slices[i]; s.move(p.x, p.y, 0) }

    @Test fun drawTheWheelScreens() {
        val three = wheel(true, true, plugins(3))
        val six = wheel(true, true, plugins(6))
        shot("01-right-3-plugins", BubblePositioner.Side.RIGHT, 520f, three)
        shot("02-left-3-plugins-hover", BubblePositioner.Side.LEFT, 520f, three) { hover(it, 2) }
        shot("03-right-6-plugins-hover-more", BubblePositioner.Side.RIGHT, 520f, six) { hover(it, 5) }
        shot("04-right-more-page", BubblePositioner.Side.RIGHT, 520f, six) {
            hover(it, 5); it.tick(ModeWheel.DWELL_MS); hover(it, 1)
        }
        shot("05-left-top-6-plugins", BubblePositioner.Side.LEFT, 110f, six) { hover(it, 0) }
        shot("06-right-above-keyboard-6-plugins", BubblePositioner.Side.RIGHT, 560f, six, keyboardTopDp = 600f) { hover(it, 3) }
        shot("07-notice", BubblePositioner.Side.RIGHT, 520f, three, notice = true)
        shot("08-right-1-plugin-no-modes", BubblePositioner.Side.RIGHT, 520f, wheel(false, false, plugins(1))) { hover(it, 0) }
        // Slice 11: with a selection (Read aloud first, text plugins only; Command Mode only in a field).
        val inField = SelectionRead.Selection("Buy oat milk and bread", editable = true, chars = 22)
        val onPage = inField.copy(editable = false)
        shot("10-selection-in-field", BubblePositioner.Side.RIGHT, 520f, ModeWheel.forSelection(three, inField)) { hover(it, 0) }
        shot("11-selection-on-page-hover-plugin", BubblePositioner.Side.RIGHT, 520f, ModeWheel.forSelection(six, onPage)) { hover(it, 1) }
        shot("12-selection-left-no-plugins", BubblePositioner.Side.LEFT, 520f, ModeWheel.forSelection(wheel(false, false, emptyList()), onPage)) { hover(it, 0) }
        // D187: selected-text plugins (a paste one replaces the selection) next to a card plugin, one hovered.
        val selected = listOf(WheelItem.Plugin("va_ar", "Arabic letters", "paste", onSelection = true), WheelItem.Plugin("va_sh", "Make it shorter", "paste", onSelection = true))
        shot("14-selection-selected-text-plugins", BubblePositioner.Side.RIGHT, 520f, ModeWheel.forSelection(wheel(true, false, plugins(1) + selected), inField)) { hover(it, 3) }
        // D170: Auto's slice, the lightning bolt, hovered.
        val auto = ModeWheel.items(listOf(dev.murmur.data.Carousel.AUTO), emptyMap(), field = false, translateTarget = false, lastText = false)
        shot("13-right-auto-hover", BubblePositioner.Side.RIGHT, 520f, wheel(false, false, plugins(2) + auto.filterIsInstance<WheelItem.Plugin>())) { hover(it, 2) }
        // D191: plugins with their own icons (the last one's id is unknown here: its output's icon).
        val icons = listOf("task_alt", "payments", "psychology", "", "lightbulb", "from_a_newer_list")
        shot("15-right-6-plugin-icons-hover", BubblePositioner.Side.RIGHT, 520f, wheel(true, true, plugins(6).mapIndexed { i, p -> p.copy(icon = icons[i]) })) { hover(it, 4) }
        // The list chooser behind More.
        val d = ctx.resources.displayMetrics.density
        val card = WheelChooserView(ctx, listOf(WheelItem.Command, WheelItem.Translate) + plugins(4), {}, {})
        card.measure(View.MeasureSpec.makeMeasureSpec((280 * d).toInt(), View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        card.layout(0, 0, card.measuredWidth, card.measuredHeight)
        val bmp = Bitmap.createBitmap(card.measuredWidth + (32 * d).toInt(), card.measuredHeight + (32 * d).toInt(), Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(Color.parseColor("#121212"))
        c.translate(16 * d, 16 * d); card.draw(c)
        File(outDir, "09-list-chooser.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        assertTrue(File(outDir, "01-right-3-plugins.png").length() > 0)
    }
}
