package dev.murmur.service

import android.app.KeyguardManager
import android.content.Intent
import android.os.Looper
import dev.murmur.TestMurmurApp
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSettings
import java.time.Duration

/** D179: what the service does when the lock-screen run's cover goes, and with a start that arrives after it went. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class LockScreenRunTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val keyguard get() = shadowOf(ctx.getSystemService(KeyguardManager::class.java))

    @After fun unlock() = keyguard.setKeyguardLocked(false)

    @Suppress("UNCHECKED_CAST")
    private fun showCopy(s: MurmurService) =
        MurmurService::class.java.getDeclaredField("showCopy").apply { isAccessible = true }.get(s) as MutableStateFlow<Boolean>

    /** The card held over the lock screen (no auto-hide there) times out as usual once the phone is unlocked. */
    @Test fun afterTheUnlockTheHeldCardTimesOut() {
        ShadowSettings.setCanDrawOverlays(true)
        val c = Robolectric.buildService(MurmurService::class.java).create()
        val card = showCopy(c.get())
        card.value = true
        c.get().onStartCommand(Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_LOCK_LEFT), 0, 1)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(MurmurService.COPY_AUTOHIDE_MS - 500))
        assertTrue("shows its usual time", card.value)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1_000))
        assertFalse(card.value)
        c.destroy()
    }

    /** Still locked, the cover's end hides the card at once (the next wake shows only the lock screen). */
    @Test fun stillLockedTheCardGoesAtOnce() {
        ShadowSettings.setCanDrawOverlays(true)
        val c = Robolectric.buildService(MurmurService::class.java).create()
        val card = showCopy(c.get())
        card.value = true
        keyguard.setKeyguardLocked(true)
        c.get().onStartCommand(Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_LOCK_LEFT), 0, 1)
        assertFalse(card.value)
        c.destroy()
    }

    /** A lock-screen run's start that reaches the service after its cover went (screen off) starts nothing. */
    @Test fun aLockScreenStartAfterTheCoverWentStartsNothing() {
        assertTrue(MurmurService.lockRunGone(assistant = true, locked = true, overLockScreen = false))
        assertFalse("the cover is up", MurmurService.lockRunGone(assistant = true, locked = true, overLockScreen = true))
        assertFalse("unlocked meanwhile", MurmurService.lockRunGone(assistant = true, locked = false, overLockScreen = false))
        assertFalse("not a lock-screen run", MurmurService.lockRunGone(assistant = false, locked = true, overLockScreen = false))
        assertEquals(false, MurmurService.recording)
    }
}
