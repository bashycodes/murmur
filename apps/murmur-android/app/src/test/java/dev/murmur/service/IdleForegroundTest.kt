package dev.murmur.service

import android.content.ComponentName
import android.content.Intent
import android.provider.Settings
import android.app.Notification
import dev.murmur.TestMurmurApp
import dev.murmur.session.DictationController
import dev.murmur.session.DictationState
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertFalse
import org.junit.Assert.assertEquals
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
import org.robolectric.shadows.ShadowSettings

/** No notification while idle: the service leaves the foreground unless accessibility needs repair. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class IdleForegroundTest {
    private val ctx get() = RuntimeEnvironment.getApplication()

    private fun accessibility(on: Boolean) = Settings.Secure.putString(
        ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
        if (on) ComponentName(ctx, MurmurAccessibilityService::class.java).flattenToString() else "",
    )

    @Test fun idleWithAccessibilityOnLeavesTheForeground() {
        ShadowSettings.setCanDrawOverlays(true)
        accessibility(on = true)
        val c = Robolectric.buildService(MurmurService::class.java).create()
        val s = shadowOf(c.get())
        assertTrue("left the foreground while idle", s.isForegroundStopped)
        assertTrue("its notification went with it", s.notificationShouldRemoved)
        assertNull(s.lastForegroundNotification)
        assertNull("the next run asks for the microphone again", MurmurService.micPromotion)
        c.destroy()
    }

    @Test fun accessibilityOffKeepsTheRepairNotification() {
        ShadowSettings.setCanDrawOverlays(true)
        accessibility(on = false)
        val c = Robolectric.buildService(MurmurService::class.java).create()
        val s = shadowOf(c.get())
        assertNotNull(s.lastForegroundNotification)
        assertFalse(s.isForegroundStopped)
        assertEquals("keeps its fix-it text", ctx.getString(dev.murmur.R.string.notif_text_a11y_off), text(c.get()))
        c.destroy()
    }

    /** Up for a run, the notification says what the run is doing, never "Ready to dictate". */
    @Test fun aRunsNotificationSaysWhatIsHappening() {
        ShadowSettings.setCanDrawOverlays(true)
        accessibility(on = true)
        val c = Robolectric.buildService(MurmurService::class.java).create()
        assertEquals("Listening…", text(c.get()))
        state(c.get()).value = DictationState.Processing(hold = false, since = 0)
        assertEquals("Processing…", text(c.get()))
        c.destroy()
    }

    /** Boot and every accessibility connect startForegroundService the running, idle service: it must startForeground again. */
    @Test fun aStartOnTheIdleServicePromotesIt() {
        ShadowSettings.setCanDrawOverlays(true)
        accessibility(on = true)
        val c = Robolectric.buildService(MurmurService::class.java).create()
        val s = shadowOf(c.get())
        assertNull("idle: out of the foreground", s.lastForegroundNotification)
        // Busy, so the start's promotion stays visible to the shadow (idle, it drops again at once).
        state(c.get()).value = DictationState.Processing(hold = false, since = 0)
        c.get().onStartCommand(Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW), 0, 2)
        assertNotNull("startForeground called", s.lastForegroundNotification)
        assertFalse(s.isForegroundStopped)
        state(c.get()).value = DictationState.Idle
        assertTrue("dropped again once idle", s.isForegroundStopped)
        assertNull(s.lastForegroundNotification)
        c.destroy()
    }

    private fun text(svc: MurmurService): String? {
        val n = MurmurService::class.java.getDeclaredMethod("serviceNotification").apply { isAccessible = true }.invoke(svc) as Notification
        return n.extras.getCharSequence(Notification.EXTRA_TEXT)?.toString()
    }

    @Suppress("UNCHECKED_CAST")
    private fun state(svc: MurmurService): MutableStateFlow<DictationState> {
        val controller = MurmurService::class.java.getDeclaredField("controller").apply { isAccessible = true }.get(svc)
        return DictationController::class.java.getDeclaredField("_state").apply { isAccessible = true }.get(controller) as MutableStateFlow<DictationState>
    }
}
