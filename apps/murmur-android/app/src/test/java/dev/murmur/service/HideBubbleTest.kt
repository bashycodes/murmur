package dev.murmur.service

import android.app.Activity
import android.app.Notification
import android.content.Intent
import android.graphics.Color
import android.hardware.Sensor
import android.hardware.SensorManager
import android.os.SystemClock
import android.view.MotionEvent
import android.widget.Button
import android.widget.TextView
import dev.murmur.TestMurmurApp
import dev.murmur.R
import dev.murmur.bubble.HideTargetView
import dev.murmur.session.DictationState
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.UiTestKit
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.SensorEventBuilder
import org.robolectric.shadows.ShadowSystemClock
import org.robolectric.util.ReflectionHelpers
import java.time.Duration

/**
 * Hiding the bubble for 15 minutes, on the real service: the drag to the target, the card, the notification and
 * every way back. Draws each step to app/build/reports/screens/ux-bubble/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w390dp-h844dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class HideBubbleTest : LiveBubble() {
    private inner class Drag(val s: MurmurService) {
        private val v = s.overlay.view
        private val down = SystemClock.uptimeMillis()
        private var x = 500f; private var y = 500f
        init { touch(MotionEvent.ACTION_DOWN); by(0f, 40f); looper.idleFor(Duration.ofMillis(300)) }
        private fun touch(action: Int) {
            val e = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0)
            v.dispatchTouchEvent(e); e.recycle(); looper.idle()
        }
        fun by(dx: Float, dy: Float) = apply { x += dx; y += dy; touch(MotionEvent.ACTION_MOVE) }
        fun overTarget() = apply {
            val (tx, ty) = centre(s.overlay.targetView!!)
            val (bx, by) = centre(v)
            by(tx - bx + 40, ty - by - 160) // beside it, not on it: near is enough
        }
        fun drop() { touch(MotionEvent.ACTION_UP); looper.idleFor(Duration.ofMillis(400)) }
    }

    private fun hide(s: MurmurService) {
        healthy(s)
        Drag(s).overTarget().drop()
        assertFalse("hidden at once", s.shown)
    }

    private companion object { const val SNOOZE_ID = 789 }

    private fun card(s: MurmurService) = s.overlay.hideCardView?.let { walk(it).filterIsInstance<TextView>().map { t -> t.text.toString() } }
    private fun tap(s: MurmurService, label: String) {
        walk(s.overlay.hideCardView!!).first { it is TextView && it.text.toString() == label }.performClick(); looper.idle()
    }

    private fun shake() {
        val sm = shadowOf(ctx.getSystemService(SensorManager::class.java))
        repeat(2) {
            looper.idleFor(Duration.ofMillis(300))
            sm.sendSensorEventToListeners(SensorEventBuilder.newBuilder().setSensor(ctx.getSystemService(SensorManager::class.java).getDefaultSensor(Sensor.TYPE_ACCELEROMETER)!!).setValues(floatArrayOf(0f, 0f, 25f)).build())
        }
        looper.idle()
    }

    private fun assertBack(s: MurmurService, how: String) {
        assertTrue("$how shows it", s.shown)
        assertNull("$how ends the time", app.bubbleStatus.value.snoozedUntilMs)
        assertNull("$how takes the notification", notes.getNotification(SNOOZE_ID))
    }

    // ---- 1: the target ----

    @Test fun aRestingBubbleCanBeDraggedToTheTargetAnywhere() {
        val s = start()
        assertEquals(DictationState.Idle, s.overlay.view.ui.state)
        assertNull(s.overlay.targetView)
        val d = Drag(s)
        val t = s.overlay.targetView as HideTargetView
        assertFalse(t.near)
        d.overTarget()
        assertTrue(t.near)
        d.by(0f, -600f).drop()
        assertNull("gone with the drag", s.overlay.targetView)
        assertTrue("dropped elsewhere it stays", s.shown)
        app.fieldFocus.value = dev.murmur.policy.BubbleVisibilityPolicy.Decision(true, null, false); looper.idle()
        assertEquals(DictationState.Ready, s.overlay.view.ui.state)
        Drag(s).let { assertNotNull("in a text field", s.overlay.targetView); it.drop() }
        app.fieldFocus.value = null
    }

    @Test fun aBusyOrBrokenBubbleHasNoTarget() {
        val s = start()
        for (st in listOf(DictationState.Recording(false, 0), DictationState.Processing(false, 0), DictationState.Error(DictationState.ErrorKind.FailedToTranscribe))) {
            s.state(st)
            Drag(s).let { assertNull("$st", s.overlay.targetView); it.drop() }
        }
        s.state(DictationState.Idle)
        field<MutableStateFlow<Boolean>>(s, "repair").value = true; looper.idle()
        Drag(s).let { assertNull("repair", s.overlay.targetView); it.drop() }
    }

    @Test fun aDictationThatStartsDuringTheDragTakesTheTargetAway() {
        val s = start()
        val d = Drag(s).overTarget()
        s.state(DictationState.Recording(false, 0))
        assertNull(s.overlay.targetView)
        d.drop()
        assertNull(app.bubbleStatus.value.snoozedUntilMs)
        s.state(DictationState.Idle)
        assertTrue(s.shown)
    }

    @Test fun theTargetIsAboveTheKeyboard() {
        app.keyboardTop.value = 1000
        val s = start()
        val d = Drag(s)
        assertTrue(lp(s.overlay.targetView!!).let { it.y + it.height } < 1000)
        d.overTarget().drop()
        assertFalse(s.shown)
        app.keyboardTop.value = null
    }

    @Test fun theTargetFollowsAKeyboardAndARotation() {
        val s = start()
        val d = Drag(s)
        val t = s.overlay.targetView!!
        val low = lp(t).y
        app.keyboardTop.value = 1000; looper.idle()
        assertTrue("above the keyboard: ${lp(t).y}", lp(t).y + lp(t).height < 1000)
        app.keyboardTop.value = null; looper.idle()
        assertEquals(low, lp(t).y)
        RuntimeEnvironment.setQualifiers("+land"); s.onConfigurationChanged(ctx.resources.configuration); looper.idle()
        val m = ctx.resources.displayMetrics
        assertEquals("the middle of the turned screen", m.widthPixels / 2f, centre(t).first, 2f)
        d.overTarget().drop()
        assertFalse("near is where the pill is", s.shown)
    }

    @Test fun aKeyboardMovesTheCardUp() {
        app.settings.bubblePosition.save(dev.murmur.bubble.BubblePositioner.Saved(dev.murmur.bubble.BubblePositioner.Side.RIGHT, 99))
        try {
            val s = start()
            hide(s)
            val before = lp(s.overlay.hideCardView!!).y
            app.keyboardTop.value = 1000; looper.idle()
            assertTrue(before + lp(s.overlay.hideCardView!!).height > 1000)
            lp(s.overlay.hideCardView!!).let { assertTrue("${it.y} + ${it.height}", it.y >= 0 && it.y + it.height <= 1000) }
        } finally {
            app.keyboardTop.value = null
            app.settings.bubblePosition.save(dev.murmur.bubble.BubblePositioner.Saved(dev.murmur.bubble.BubblePositioner.Side.RIGHT, dev.murmur.bubble.BubblePositioner.DEFAULT_Y_INDEX))
        }
    }

    @Test fun theDotIsTheWholeBubbleWhileDragged() {
        val s = start()
        val dot = centre(s.overlay.view)
        assertTrue(s.overlay.view.ui.minimized)
        val d = Drag(s)
        assertFalse(s.overlay.view.ui.minimized)
        assertEquals("under the finger", dot.first, centre(s.overlay.view).first, 2f)
        d.drop()
        assertTrue(s.overlay.view.ui.minimized)
        assertEquals("a dot at the edge again", dot.first, centre(s.overlay.view).first, 2f)
    }

    // ---- 2, 3: ways back ----

    @Test fun itIsBackAfter15Minutes() {
        val s = start()
        val from = System.currentTimeMillis()
        hide(s)
        assertTrue(app.bubbleStatus.value.snoozedUntilMs!! in from + 900_000..System.currentTimeMillis() + 900_000)
        assertNotNull(notes.getNotification(SNOOZE_ID))
        looper.idleFor(Duration.ofMillis(898_000))
        assertFalse(s.shown)
        looper.idleFor(Duration.ofMillis(2_000))
        assertBack(s, "the time")
    }

    /** The timer doesn't run while the phone sleeps. */
    @Test fun itIsBackOnTimeAfterThePhoneSlept() {
        fun sleep(minutes: Long) {
            ShadowSystemClock.simulateDeepSleep(Duration.ofMinutes(minutes))
            ctx.sendBroadcast(Intent(Intent.ACTION_SCREEN_ON)); looper.idle()
        }
        val am = shadowOf(ctx.getSystemService(android.view.accessibility.AccessibilityManager::class.java))
        am.setTouchExplorationEnabled(true) // the card stays, so it has to go with the time
        try {
            val s = start()
            hide(s)
            looper.idleFor(Duration.ofMinutes(2)); sleep(8)
            assertFalse("too early", s.shown); assertNotNull(card(s))
            looper.idleFor(Duration.ofMinutes(5))
            assertBack(s, "the time, asleep for some of it")
            assertNull("the card says it is hidden", card(s))
            hide(s); sleep(20)
            assertBack(s, "waking up late"); assertNull(card(s))
        } finally { am.setTouchExplorationEnabled(false) }
    }

    @Test fun aShakeBringsItBackButNotOnTheLockScreen() {
        val s = start()
        hide(s)
        keyguard.setKeyguardLocked(true)
        shake()
        assertFalse(s.shown)
        assertNotNull(app.bubbleStatus.value.snoozedUntilMs)
        keyguard.setKeyguardLocked(false)
        shake()
        assertBack(s, "a shake")
        assertNull("the card went too", card(s))
    }

    @Test fun showNowOnTheCardAndOnTheNotification() {
        val s = start()
        hide(s)
        assertEquals(listOf("Hidden for 15 minutes.", "Shake to bring it back.", "Show now", "Never in Example Video"), card(s))
        tap(s, "Show now")
        assertBack(s, "the card")
        assertNull(card(s))
        hide(s)
        val n = notes.getNotification(SNOOZE_ID)
        val time = android.text.format.DateFormat.getTimeFormat(ctx).format(java.util.Date(app.bubbleStatus.value.snoozedUntilMs!!))
        assertEquals("The bubble is hidden until $time", n.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Show now", n.actions.single().title.toString())
        send(shadowOf(n.actions.single().actionIntent).savedIntent.action!!)
        assertBack(s, "the notification")
        assertNull(card(s))
    }

    @Test fun theSettingsPageHidesItWithoutACard() {
        val s = start()
        send(MurmurService.ACTION_SNOOZE)
        assertFalse(s.shown)
        assertNotNull(app.bubbleStatus.value.snoozedUntilMs); assertNotNull(notes.getNotification(SNOOZE_ID))
        assertNull("the page says it", card(s))
        send(MurmurService.ACTION_UNSNOOZE)
        assertBack(s, "the page")
    }

    /** The button of Settings › Bubble, pressed on the page while the bubble is busy: it says so at once, and the bubble goes when that ends. */
    @Test fun theSettingsPageHidesABusyBubbleOnceItRests() {
        val s = start()
        for (busy in listOf(
            DictationState.Recording(false, 0), DictationState.Processing(false, 0),
            DictationState.Error(DictationState.ErrorKind.EngineUnavailable("Can't reach the Murmur server.")),
        )) {
            healthy(s); s.state(busy)
            val page = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.BUBBLE)).setup().visible()
            val a = page.get(); looper.idle()
            while (shadowOf(a).nextStartedService != null) Unit
            press(a, "Hide for 15 minutes")
            send(shadowOf(a).nextStartedService.action!!)
            assertTrue("$busy: ${texts(a)}", texts(a).any { it.startsWith("Hidden until") } && "Show now" in texts(a))
            page.pause().stop().destroy(); looper.idle()
            healthy(s)
            assertTrue("$busy stays", s.shown)
            s.state(DictationState.Idle)
            assertFalse("after $busy", s.shown)
            send(MurmurService.ACTION_UNSNOOZE)
            assertBack(s, "the page")
        }
    }

    /** A bubble that asks for a repair stays: the page offers no button that would do nothing. */
    @Test fun theSettingsPageOffersNoHidingDuringARepair() {
        val s = start()
        healthy(s)
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.BUBBLE)).setup().visible().get(); looper.idle()
        fun repair(on: Boolean) { field<MutableStateFlow<Boolean>>(s, "repair").value = on; looper.idle() }
        assertTrue("Hide for 15 minutes" in texts(a))
        repair(true); assertFalse("Hide for 15 minutes" in texts(a))
        repair(false); assertTrue("Hide for 15 minutes" in texts(a))
        send(MurmurService.ACTION_SNOOZE); repair(true)
        assertTrue("hidden before it broke: a way back", "Show now" in texts(a))
    }

    private fun press(a: Activity, label: String) { walk(a.window.decorView).first { it is Button && it.text.toString() == label && UiTestKit.visible(it) }.performClick(); looper.idle() }

    @Test fun talkBackHidesItWithoutADrag() {
        val s = start()
        val v = s.overlay.view
        assertEquals("Hide for 15 minutes", v.createAccessibilityNodeInfo().actionList.single { it.id == R.id.bubble_action_hide }.label.toString())
        assertTrue(v.performAccessibilityAction(R.id.bubble_action_hide, null)); looper.idle()
        assertFalse(s.shown)
        send(MurmurService.ACTION_UNSNOOZE)
        s.state(DictationState.Recording(false, 0))
        assertTrue(v.createAccessibilityNodeInfo().actionList.none { it.id == R.id.bubble_action_hide })
    }

    @Test fun stoppingTheServiceTakesTheNotification() {
        hide(start())
        service!!.destroy(); service = null
        assertNull(notes.getNotification(SNOOZE_ID))
    }

    // ---- 4: never in this app ----

    @Test fun neverInThisAppAndUndo() {
        app.settings.save(app.settings.load().copy(userDenylist = setOf("com.example.other")))
        val s = start()
        hide(s)
        tap(s, "Never in Example Video")
        assertEquals(setOf("com.example.other", VIDEO), app.settings.load().userDenylist)
        assertEquals(listOf("No bubble and no dictation in Example Video.", "Undo"), card(s))
        assertNull("the 15 minutes are over", app.bubbleStatus.value.snoozedUntilMs)
        assertFalse("but not here", s.shown)
        tap(s, "Undo")
        assertEquals(setOf("com.example.other"), app.settings.load().userDenylist)
        assertTrue(s.shown)
        assertNull(card(s))
        hide(s); tap(s, "Never in Example Video"); inFront("com.example.notes"); looper.idle()
        assertTrue("elsewhere it is back", s.shown)
    }

    @Test fun neverIsNotOfferedWhereItMeansNothing() {
        val s = start()
        fun offered(): Boolean {
            hide(s)
            return card(s)!!.any { it.startsWith("Never") }.also { assertTrue(card(s)!!.none { r -> "off" in r.lowercase() }); send(MurmurService.ACTION_UNSNOOZE) }
        }
        assertTrue(offered())
        inFront(VIDEO, home = true); assertFalse("launcher", offered())
        for (pkg in listOf(ctx.packageName, "com.android.systemui", "com.example.notinstalled")) { inFront(pkg); assertFalse(pkg, offered()) }
    }

    // ---- 5: shaking off ----

    @Test fun withShakingOffNothingSpeaksOfIt() {
        app.settings.save(app.settings.load().copy(shakeToReveal = false))
        val s = start()
        hide(s)
        val n = notes.getNotification(SNOOZE_ID)
        val said = card(s)!! + n.extras.getString(Notification.EXTRA_TITLE)!! + n.extras.getString(Notification.EXTRA_TEXT)!!
        assertTrue(said.toString(), said.none { "shak" in it.lowercase() })
        shake()
        assertFalse(s.shown)
        tap(s, "Show now")
        assertBack(s, "the card")
    }

    // ---- 6: a dictation while hidden ----

    @Test fun aDictationWhileHiddenShowsTheBubbleUntilItEnds() {
        val s = start()
        hide(s)
        val until = app.bubbleStatus.value.snoozedUntilMs
        s.state(DictationState.Recording(false, 0))
        assertTrue(s.shown)
        assertNull("the card makes room", card(s))
        s.state(DictationState.Processing(false, 0))
        assertTrue(s.shown)
        s.state(DictationState.Idle)
        assertFalse(s.shown)
        assertEquals(until, app.bubbleStatus.value.snoozedUntilMs)
    }

    // ---- 8: shake reveal ----

    @Test fun aShakeRevealsNothingInAHiddenApp() {
        val s = start()
        FrontApp.now.value = FrontApp.Now(VIDEO, bubbleAllowed = true); app.bubbleAnywhere.value = false; looper.idle()
        assertFalse(s.shown)
        shake()
        assertTrue("text fields only: a shake shows it", s.shown)
        FrontApp.now.value = FrontApp.Now(VIDEO, bubbleAllowed = false); looper.idle()
        assertFalse("a hidden app, a banking app or a refused field came up", s.shown)
        looper.idleFor(Duration.ofSeconds(11))
        shake()
        assertFalse(s.shown)
    }

    // ---- 13: how long the card stays ----

    private fun phoneWantsMessagesFor(ms: Int) =
        ReflectionHelpers.setField(ctx.getSystemService(android.view.accessibility.AccessibilityManager::class.java), "mInteractiveUiTimeout", ms)

    @Test fun theCardAndUndoStayAsLongAsThePhoneSays() {
        val s = start()
        for ((phone, stays) in listOf(0 to 6_000L, 30_000 to 30_000L)) try {
            phoneWantsMessagesFor(phone)
            hide(s) // 400 ms of it pass
            looper.idleFor(Duration.ofMillis(stays - 600)); assertNotNull("$stays", card(s))
            looper.idleFor(Duration.ofMillis(400)); assertNull("$stays", card(s))
            assertFalse("still hidden", s.shown)
            send(MurmurService.ACTION_UNSNOOZE)
            hide(s); tap(s, "Never in Example Video")
            looper.idleFor(Duration.ofMillis(stays - 200)); assertNotNull("undo $stays", card(s))
            looper.idleFor(Duration.ofMillis(400)); assertNull("undo $stays", card(s))
            app.settings.save(app.settings.load().copy(userDenylist = emptySet())); inFront(VIDEO); looper.idle()
        } finally { phoneWantsMessagesFor(0) }
    }

    @Test fun aFingerOnTheCardHoldsItAndATapOutsideClosesIt() {
        val s = start()
        hide(s)
        val v = s.overlay.hideCardView!!
        fun touch(a: Int) = MotionEvent.obtain(0, SystemClock.uptimeMillis(), a, 20f, 20f, 0).let { v.dispatchTouchEvent(it); it.recycle() }
        touch(MotionEvent.ACTION_DOWN)
        looper.idleFor(Duration.ofSeconds(20)); assertNotNull(card(s))
        touch(MotionEvent.ACTION_CANCEL)
        looper.idleFor(Duration.ofSeconds(7)); assertNull(card(s))
        send(MurmurService.ACTION_UNSNOOZE); hide(s)
        s.overlay.hideCardView!!.dispatchTouchEvent(MotionEvent.obtain(0, 0, MotionEvent.ACTION_OUTSIDE, 0f, 0f, 0))
        assertNull(card(s))
        assertFalse(s.shown)
    }

    @Test fun withTalkBackTheCardWaitsToBeClosed() {
        val am = shadowOf(ctx.getSystemService(android.view.accessibility.AccessibilityManager::class.java))
        am.setTouchExplorationEnabled(true)
        try {
            val s = start()
            hide(s)
            looper.idleFor(Duration.ofMinutes(5)); assertNotNull(card(s))
            tap(s, "Close")
            assertNull(card(s))
            assertFalse(s.shown)
        } finally { am.setTouchExplorationEnabled(false) }
    }

    // ---- pictures ----

    private fun draw(look: String, dark: Boolean, font: Float = 1f) {
        RuntimeEnvironment.setFontScale(font)
        try {
            val s = start()
            val dot = shot(s, "hide-1-resting-dot-$look", dark)
            val (x, y) = centre(s.overlay.view)
            val page = dot.getPixel(1, dot.height - 1)
            val best = (-24..24).maxOf { (Color.luminance(dot.getPixel(x.toInt() + it, y.toInt())) + 0.05f).let { a -> val b = Color.luminance(page) + 0.05f; maxOf(a, b) / minOf(a, b) } }
            assertTrue("the resting dot shows: $best", best >= 3f)
            val d = Drag(s)
            shot(s, "hide-2-target-far-$look", dark)
            d.overTarget()
            shot(s, "hide-3-target-near-$look", dark)
            d.drop()
            shot(s, "hide-4-card-$look", dark)
            val screen = ctx.resources.displayMetrics
            for (v in walk(s.overlay.hideCardView!!).filter { it.isClickable && it is TextView }) assertTrue(v.height >= 48 * screen.density)
            lp(s.overlay.hideCardView!!).let { assertTrue("on screen", it.x >= 0 && it.x + it.width <= screen.widthPixels && it.y >= 0 && it.y + it.height <= screen.heightPixels) }
            tap(s, "Never in Example Video")
            shot(s, "hide-5-never-$look", dark)
        } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun drawLight() = draw("light", dark = false)
    @Test fun drawDark() = draw("dark", dark = true)
    @Config(qualifiers = "w360dp-h640dp-xhdpi") @Test fun drawLargest() = draw("dark-largest", dark = true, font = 2f)
}
