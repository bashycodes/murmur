package dev.murmur.service

import android.content.ComponentName
import android.provider.Settings
import dev.murmur.MurmurApp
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
import org.robolectric.shadows.ShadowSettings

/** No "Ready to dictate" notification while idle: the service leaves the foreground unless accessibility needs repair. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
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
        c.destroy()
    }
}
