package dev.murmur.service

import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.hardware.Sensor
import android.hardware.SensorManager
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.bubble.BubbleOverlay
import dev.murmur.bubble.BubblePresence
import dev.murmur.bubble.HideTargetView
import dev.murmur.session.DictationController
import dev.murmur.session.DictationState
import dev.murmur.ui.UiTestKit.walk
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.SensorEventBuilder
import org.robolectric.shadows.ShadowSensor
import org.robolectric.shadows.ShadowSettings
import org.robolectric.util.ReflectionHelpers
import java.io.File
import java.time.Duration

/**
 * Hiding the bubble for 15 minutes, on the real service: the drag to the target, the card, the notification and
 * every way back. Draws each step to app/build/reports/screens/ux-bubble/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w390dp-h844dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class HideBubbleTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val looper get() = shadowOf(Looper.getMainLooper())
    private val keyguard get() = shadowOf(ctx.getSystemService(KeyguardManager::class.java))
    private val notes get() = shadowOf(ctx.getSystemService(NotificationManager::class.java))
    private var service: ServiceController<MurmurService>? = null

    private companion object {
        const val VIDEO = "com.example.video"
        const val SNOOZE_ID = 789
    }

    @Before fun phone() {
        ShadowSettings.setCanDrawOverlays(true)
        Settings.Secure.putString(
            ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
            ComponentName(ctx, MurmurAccessibilityService::class.java).flattenToString(),
        )
        shadowOf(ctx.getSystemService(SensorManager::class.java)).addSensor(ShadowSensor.newInstance(Sensor.TYPE_ACCELEROMETER))
        shadowOf(ctx.packageManager).installPackage(PackageInfo().apply {
            packageName = VIDEO
            applicationInfo = ApplicationInfo().apply { packageName = VIDEO; name = "Example Video"; nonLocalizedLabel = "Example Video" }
        })
    }

    @After fun tidy() {
        service?.destroy()
        FrontApp.now.value = FrontApp.Now(); FrontApp.recheck = {}
        app.bubbleAnywhere.value = false
        keyguard.setKeyguardLocked(false)
        app.settings.save(app.settings.load().copy(userDenylist = emptySet(), shakeToReveal = true))
    }

    /** What the accessibility service says of [pkg] in front, now and after the hidden apps changed. */
    private fun inFront(pkg: String?, home: Boolean = false) {
        val see = {
            val ok = pkg != null && pkg !in app.settings.load().userDenylist
            FrontApp.now.value = FrontApp.Now(pkg, home, bubbleAllowed = ok)
            app.bubbleAnywhere.value = ok
        }
        FrontApp.recheck = see
        see()
    }

    private fun start(front: String? = VIDEO): MurmurService {
        inFront(front)
        val c = Robolectric.buildService(MurmurService::class.java).create().also { service = it }
        c.get().onStartCommand(Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW), 0, 1)
        looper.idle()
        return c.get()
    }

    private fun <T> field(o: Any, name: String): T {
        @Suppress("UNCHECKED_CAST")
        return o.javaClass.getDeclaredField(name).apply { isAccessible = true }.get(o) as T
    }

    private val MurmurService.overlay get() = field<BubbleOverlay>(this, "overlay")
    private val MurmurService.shown get() = overlay.view.ui.visible
    private fun MurmurService.state(s: DictationState) {
        ReflectionHelpers.getField<MutableStateFlow<DictationState>>(field<DictationController>(this, "controller"), "_state").value = s
        looper.idle()
    }

    private fun send(action: String) = service!!.get().onStartCommand(Intent(ctx, MurmurService::class.java).setAction(action), 0, 2).also { looper.idle() }

    private fun lp(v: View) = v.rootView.layoutParams as WindowManager.LayoutParams

    /** The middle of the bubble or the target, in screen px. */
    private fun centre(v: View): Pair<Float, Float> = lp(v).let { p -> val r = v.rootView; r.measure(0, 0); p.x + r.measuredWidth / 2f to p.y + r.measuredHeight / 2f }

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
        // No accessibility service runs here, which the service takes for a broken one after a while.
        field<BubblePresence>(s, "presence").repair = false
        field<MutableStateFlow<Boolean>>(s, "repair").value = false
        looper.idle()
        Drag(s).overTarget().drop()
        assertFalse("hidden at once", s.shown)
    }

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
        val s = start()
        hide(s)
        ctx.sendBroadcast(Intent(Intent.ACTION_SCREEN_ON)); looper.idle()
        assertFalse("too early", s.shown)
        app.bubbleStatus.value = app.bubbleStatus.value.copy(snoozedUntilMs = System.currentTimeMillis() - 1)
        ctx.sendBroadcast(Intent(Intent.ACTION_SCREEN_ON)); looper.idle()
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

    /** Everything the service has on screen over a made-up video app, where Android would put it. */
    private fun shot(s: MurmurService, name: String, dark: Boolean) {
        val m = ctx.resources.displayMetrics; val d = m.density
        val bmp = Bitmap.createBitmap(m.widthPixels, m.heightPixels, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(if (dark) Color.parseColor("#1a1a1a") else Color.WHITE)
        val p = Paint().apply { color = Color.parseColor("#464544") }
        c.drawRect(0f, 0f, m.widthPixels.toFloat(), 220 * d, p)
        p.color = Color.parseColor(if (dark) "#30302f" else "#deddd7")
        for (i in 0..6) {
            val y = (240 + i * 94) * d
            c.drawRoundRect(16 * d, y, 156 * d, y + 78 * d, 8 * d, 8 * d, p)
            c.drawRoundRect(168 * d, y + 6 * d, m.widthPixels - 16 * d, y + 18 * d, 6 * d, 6 * d, p)
        }
        for (v in listOfNotNull(s.overlay.view.rootView, s.overlay.targetView, s.overlay.hideCardView)) {
            val lp = v.layoutParams as WindowManager.LayoutParams
            if (lp.alpha == 0f) continue
            fun spec(n: Int) = if (n > 0) View.MeasureSpec.makeMeasureSpec(n, View.MeasureSpec.EXACTLY) else View.MeasureSpec.UNSPECIFIED
            v.measure(spec(lp.width), spec(lp.height)); v.layout(0, 0, v.measuredWidth, v.measuredHeight)
            val layer = c.saveLayerAlpha(lp.x.toFloat(), lp.y.toFloat(), (lp.x + v.width).toFloat(), (lp.y + v.height).toFloat(), (lp.alpha * 255).toInt())
            c.translate(lp.x.toFloat(), lp.y.toFloat()); v.draw(c)
            c.restoreToCount(layer)
        }
        File("build/reports/screens/ux-bubble").apply { mkdirs() }.resolve("$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun draw(look: String, dark: Boolean, font: Float = 1f) {
        RuntimeEnvironment.setFontScale(font)
        try {
            val s = start()
            shot(s, "hide-1-resting-dot-$look", dark)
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
