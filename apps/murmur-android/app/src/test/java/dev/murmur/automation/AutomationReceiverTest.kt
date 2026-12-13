package dev.murmur.automation

import android.app.NotificationManager
import android.content.ComponentName
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.widget.FrameLayout
import dev.murmur.MurmurApp
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.FakeVaultKeys
import dev.murmur.data.Plugins
import dev.murmur.service.MurmurService
import dev.murmur.ui.PluginsActivity
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * D157: the exported receiver (manifest, switch, key, the "Tap to run" fallback) and Settings › Plugins'
 * Automation card. Also draws the card and the notification to app/build/reports/screens/automation/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h1400dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class AutomationReceiverTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val fake = FakePluginsNative(FakePluginsNative.SAMPLE)
    private val beforeNative = Plugins.native
    private val beforeKeys = Automation.keys
    private val nm get() = ctx.getSystemService(NotificationManager::class.java)

    @Before fun setUp() {
        Plugins.native = fake
        Automation.keys = FakeVaultKeys()
        PluginIntentReceiver.lastRunAt = 0; PluginIntentReceiver.lastWrongKeyNotice = 0
    }

    @After fun restore() { Plugins.native = beforeNative; Automation.keys = beforeKeys }

    private fun send(key: String?, plugin: String = "Add a task", text: String? = null) = PluginIntentReceiver().onReceive(
        ctx, Intent(Automation.ACTION).setClassName(ctx, PluginIntentReceiver::class.java.name)
            .putExtra("key", key).putExtra("plugin", plugin).putExtra("text", text),
    )

    private fun notices() = shadowOf(nm).allNotifications.map { it.extras.getString("android.title") }

    @Test fun theReceiverIsExportedWithNoPermissionForTasker() {
        val info = ctx.packageManager.getReceiverInfo(ComponentName(ctx, PluginIntentReceiver::class.java), 0)
        assertTrue(info.exported)
        assertNull("the guard is the switch and the key (D157)", info.permission)
    }

    @Test fun switchOffDropsEverything() {
        send("anything"); send(null)
        assertEquals(listOf<String?>(), notices())
        assertNull(shadowOf(ctx).nextStartedService)
    }

    @Test fun aWrongKeyRunsNothingAndSaysSoAtMostHourly() {
        AutomationStore(ctx).enabled = true
        send("wrong"); send(null, text = "hi")
        assertEquals(listOf<String?>("An app tried to run a plugin with a wrong key"), notices())
        assertNull(shadowOf(ctx).nextStartedService)
    }

    @Test fun withTheServiceDownACallWaitsForATapThatStartsIt() {
        val s = AutomationStore(ctx).apply { enabled = true }
        send(s.key(), text = "buy milk")
        assertEquals(listOf<String?>("Tap to run Add a task"), notices())
        val n = shadowOf(nm).allNotifications.single()
        assertEquals("the lock screen hides the plugin's name", android.app.Notification.VISIBILITY_PRIVATE, n.visibility)
        val run = shadowOf(n.contentIntent).savedIntent
        assertTrue("an activity, so a lock-screen tap asks for the unlock first", shadowOf(n.contentIntent).isActivityIntent)
        assertEquals(AutomationRunActivity::class.java.name, run.component!!.className)
        assertTrue(run.getBooleanExtra(MurmurService.EXTRA_AUTOMATION, false))
        assertEquals(MurmurService.ACTION_RUN_PLUGIN, run.action)
        assertEquals("va_k3m9", run.getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
        assertEquals("buy milk", run.getStringExtra(MurmurService.EXTRA_TEXT))
        shot(n)
    }

    private fun tap(locked: Boolean): android.content.Intent? {
        val km = ctx.getSystemService(android.app.KeyguardManager::class.java)
        shadowOf(km).setKeyguardLocked(locked); shadowOf(km).setIsKeyguardSecure(locked)
        val run = android.content.Intent(MurmurService.ACTION_RUN_PLUGIN).setClass(ctx, AutomationRunActivity::class.java)
            .putExtra(MurmurService.EXTRA_PLUGIN_ID, "va_k3m9").putExtra(MurmurService.EXTRA_AUTOMATION, true)
        val a = Robolectric.buildActivity(AutomationRunActivity::class.java, run).setup().get()
        return shadowOf(a).nextStartedService
    }

    @Test fun tapToRunOnTheLockScreenStartsNothingUntilUnlocked() {
        assertNull(tap(locked = true))
        val started = tap(locked = false)!!
        assertEquals(MurmurService::class.java.name, started.component!!.className)
        assertEquals(MurmurService.ACTION_RUN_PLUGIN, started.action)
        assertEquals("va_k3m9", started.getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun theSettingsCardIsOffByDefaultAndShowsTheKeyAndTaskerBlockWhenOn() {
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        assertTrue(PluginsActivity.AUTOMATION in texts(a))
        assertFalse("off: no key", "Automation key" in texts(a))
        draw(a, "01-automation-off")
        walk(a.window.decorView).first { it.isClickable && walk(it).any { v -> v is android.widget.TextView && v.text == PluginsActivity.AUTOMATION } }.performClick()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        val key = AutomationStore(ctx).key()!!
        val t = texts(a)
        assertTrue("Automation key" in t)
        assertFalse("the key is masked on screen", t.any { key in it })
        assertFalse("A16: the intent text waits behind Show details", t.any { "Class: dev.murmur.automation.PluginIntentReceiver" in it })
        walk(a.window.decorView).first { it is android.widget.Button && it.text == PluginsActivity.SHOW_DETAILS }.performClick()
        assertTrue(texts(a).any { "Class: dev.murmur.automation.PluginIntentReceiver" in it })
        assertFalse("the shown block masks the key too", texts(a).any { key in it })
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Copy Tasker setup" }.performClick()
        val clip = ctx.getSystemService(android.content.ClipboardManager::class.java).primaryClip!!
        assertTrue("the copy has the whole key", key in clip.getItemAt(0).text)
        dev.murmur.ui.UiTestKit.assertTouchTargets(a, "automation card")
        draw(a, "02-automation-on")
    }

    private val out = File("build/reports/screens/automation").apply { mkdirs() }

    private fun draw(a: android.app.Activity, name: String) {
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        File(out, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    /** The notification's collapsed system view, as near as Robolectric draws it. */
    private fun shot(n: android.app.Notification) {
        val v = android.app.Notification.Builder.recoverBuilder(ctx, n).createContentView().apply(ctx, FrameLayout(ctx))
        val w = ctx.resources.displayMetrics.widthPixels
        v.measure(android.view.View.MeasureSpec.makeMeasureSpec(w, android.view.View.MeasureSpec.EXACTLY), android.view.View.MeasureSpec.UNSPECIFIED)
        v.layout(0, 0, v.measuredWidth, v.measuredHeight)
        val bmp = Bitmap.createBitmap(v.measuredWidth, maxOf(1, v.measuredHeight), Bitmap.Config.ARGB_8888)
        Canvas(bmp).apply { drawColor(android.graphics.Color.WHITE) }.also(v::draw)
        File(out, "03-tap-to-run-notification.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
