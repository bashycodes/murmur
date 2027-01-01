package dev.murmur.service

import android.app.Notification
import android.content.Intent
import android.graphics.Color
import android.hardware.Sensor
import android.hardware.SensorManager
import android.os.SystemClock
import android.view.MotionEvent
import dev.murmur.TestMurmurApp
import dev.murmur.R
import dev.murmur.bubble.HideTargetView
import dev.murmur.session.DictationState
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.SensorEventBuilder
import org.robolectric.shadows.ShadowSystemClock
import java.time.Duration

/**
 * Hiding the bubble for 15 minutes, on the real service: the drag to the small circle, the notification and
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
        assertFalse("near is where the circle is", s.shown)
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
        val s = start()
        hide(s)
        looper.idleFor(Duration.ofMinutes(2)); sleep(8)
        assertFalse("too early", s.shown)
        looper.idleFor(Duration.ofMinutes(5))
        assertBack(s, "the time, asleep for some of it")
        hide(s); sleep(20)
        assertBack(s, "waking up late")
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
    }

    @Test fun hidingSaysSoOnlyInASilentNotification() {
        val s = start()
        hide(s)
        val n = notes.getNotification(SNOOZE_ID)
        assertEquals(android.app.NotificationManager.IMPORTANCE_LOW, ctx.getSystemService(android.app.NotificationManager::class.java).getNotificationChannel(n.channelId).importance)
        val time = android.text.format.DateFormat.getTimeFormat(ctx).format(java.util.Date(app.bubbleStatus.value.snoozedUntilMs!!))
        assertEquals("The bubble is hidden until $time", n.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Show now", n.actions.single().title.toString())
        send(shadowOf(n.actions.single().actionIntent).savedIntent.action!!)
        assertBack(s, "the notification")
    }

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

    // ---- 5: shaking off ----

    @Test fun withShakingOffNothingSpeaksOfIt() {
        app.settings.save(app.settings.load().copy(shakeToReveal = false))
        val s = start()
        hide(s)
        val n = notes.getNotification(SNOOZE_ID)
        val said = listOf(n.extras.getString(Notification.EXTRA_TITLE)!!, n.extras.getString(Notification.EXTRA_TEXT)!!)
        assertTrue(said.toString(), said.none { "shak" in it.lowercase() })
        shake()
        assertFalse(s.shown)
        send(MurmurService.ACTION_UNSNOOZE)
        assertBack(s, "the notification")
    }

    // ---- 6: a dictation while hidden ----

    @Test fun aDictationWhileHiddenShowsTheBubbleUntilItEnds() {
        val s = start()
        hide(s)
        val until = app.bubbleStatus.value.snoozedUntilMs
        s.state(DictationState.Recording(false, 0))
        assertTrue(s.shown)
        s.state(DictationState.Processing(false, 0))
        assertTrue(s.shown)
        s.state(DictationState.Idle)
        assertFalse(s.shown)
        assertEquals(until, app.bubbleStatus.value.snoozedUntilMs)
    }

    // ---- 8: shake reveal ----

    @Test fun aShakeRevealsNothingInAHiddenApp() {
        val s = start()
        FrontApp.bubbleAllowed.value = true; app.bubbleAnywhere.value = false; looper.idle()
        assertFalse(s.shown)
        shake()
        assertTrue("text fields only: a shake shows it", s.shown)
        FrontApp.bubbleAllowed.value = false; looper.idle()
        assertFalse("a hidden app, a banking app or a refused field came up", s.shown)
        looper.idleFor(Duration.ofSeconds(11))
        shake()
        assertFalse(s.shown)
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
            shot(s, "hide-4-hidden-$look", dark)
        } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun drawLight() = draw("light", dark = false)
    @Test fun drawDark() = draw("dark", dark = true)
    @Config(qualifiers = "w360dp-h640dp-xhdpi") @Test fun drawLargest() = draw("dark-largest", dark = true, font = 2f)
}
