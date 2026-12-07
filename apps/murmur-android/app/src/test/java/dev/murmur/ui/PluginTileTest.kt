package dev.murmur.ui

import android.app.PendingIntent
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.service.quicksettings.Tile
import android.widget.RadioButton
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Plugins
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
import java.io.File

/**
 * The "Run plugin" Quick Settings tile (slice 6): its look for no / an off / a deleted / the chosen
 * plugin, the unlock-first tap, the API 13 vs 14+ start, and the picker in Settings › Plugins (also
 * drawn to app/build/reports/screens/plugins-tile.png).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h1400dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PluginTileTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val rows = FakePluginsNative.SAMPLE

    @After fun restore() { Plugins.native = before }

    @Test fun noPluginAsksToChooseOneAndOpensPlugins() {
        val l = PluginTileService.look(emptyList(), null, emptyMap(), busy = false, recording = false)
        assertEquals(PluginTileService.CHOOSE, l.subtitle)
        assertEquals(Tile.STATE_INACTIVE, l.state)
        assertNull(l.plugin)
    }

    @Test fun anOffOrDeletedChoiceSaysWhyAndOpensPlugins() {
        val off = PluginTileService.look(rows, "va_0002", emptyMap(), busy = false, recording = false)
        assertEquals("Reply politely" to Tile.STATE_INACTIVE, off.label to off.state)
        assertNull(off.plugin)
        assertEquals(PluginTileService.OFF, off.subtitle)
        val gone = PluginTileService.look(rows, "va_gone", emptyMap(), busy = false, recording = false)
        assertEquals(PluginTileService.GONE to Tile.STATE_INACTIVE, gone.subtitle to gone.state)
        assertNull(gone.plugin)
        val pc = PluginTileService.look(rows, "va_a7q2", emptyMap(), busy = false, recording = false)
        assertEquals("Windows only" to null, pc.subtitle to pc.plugin)
    }

    @Test fun theChosenPluginNamesTheTileAndShowsActiveWhileDictating() {
        val l = PluginTileService.look(rows, "va_abcd", emptyMap(), busy = false, recording = false)
        assertEquals("Ask my notes" to Tile.STATE_INACTIVE, l.label to l.state)
        assertEquals(PluginsActivity.iconFor("popup"), l.icon)
        val rec = PluginTileService.look(rows, "va_abcd", emptyMap(), busy = true, recording = true)
        assertEquals(Tile.STATE_ACTIVE to PluginTileService.STOP, rec.state to rec.subtitle)
    }

    @Test fun processingShowsWorkingWithoutPromisingAStop() {
        val l = PluginTileService.look(rows, "va_abcd", emptyMap(), busy = true, recording = false)
        assertEquals(Tile.STATE_ACTIVE to PluginTileService.WORKING, l.state to l.subtitle)
    }

    @Test fun withoutAChoiceTheMostUsedPluginThatIsOnRuns() {
        assertEquals("va_k3m9", PluginTileService.chosen(rows, null, emptyMap())?.id)
        assertEquals("va_q1w2", PluginTileService.chosen(rows, null, mapOf("va_q1w2" to 3, "va_0002" to 9))?.id)
    }

    @Test fun android14TakesAPendingIntentAnd13TheIntent() {
        val i = PluginTrampolineActivity.intent(ctx, "va_abcd")
        assertTrue(PluginTileService.target(ctx, i, 34) is PendingIntent)
        val old = PluginTileService.target(ctx, Intent(i), 33) as Intent
        assertTrue(old.flags and Intent.FLAG_ACTIVITY_NEW_TASK != 0)
    }

    /**
     * Android 13's path (the Intent overload) on the SDK 34 runtime with SDK_INT set to 33: CI only
     * caches the runtimes of the SDKs the tests name (tools/robolectric-jars.sh).
     */
    @Test fun aTapStartsTheTrampolineAndALockedPhoneUnlocksFirst() {
        val sdk = android.os.Build.VERSION.SDK_INT
        org.robolectric.util.ReflectionHelpers.setStaticField(android.os.Build.VERSION::class.java, "SDK_INT", 33)
        try { tapOnAndroid13() } finally {
            org.robolectric.util.ReflectionHelpers.setStaticField(android.os.Build.VERSION::class.java, "SDK_INT", sdk)
        }
    }

    private fun tapOnAndroid13() {
        fake.rows = rows
        app.dev.tilePlugin = "va_abcd"
        val s = Robolectric.buildService(PluginTileService::class.java).create().get()
        s.onStartListening()
        assertEquals("Ask my notes", s.qsTile.label)

        s.onClick()
        val started = shadowOf(ctx).nextStartedActivity
        assertEquals(PluginTrampolineActivity::class.java.name, started.component?.className)
        assertEquals("va_abcd", started.getStringExtra(PluginTrampolineActivity.EXTRA_ID))

        val tile = shadowOf(s)
        tile.setLocked(true)
        s.onClick()
        assertFalse("the tap asked to unlock first", s.isLocked)
        assertEquals("va_abcd", shadowOf(ctx).nextStartedActivity.getStringExtra(PluginTrampolineActivity.EXTRA_ID))
    }

    @Test fun noPluginOrADeletedChoiceOpensThePluginsPage() {
        val s = Robolectric.buildService(PluginTileService::class.java).create().get()
        val sent = systemUi(s)
        s.onClick()
        assertEquals(PluginsActivity::class.java.name, shadowOf(sent()!!).savedIntent.component?.className)
        fake.rows = rows
        app.dev.tilePlugin = "va_gone"
        s.onClick()
        assertEquals(PluginsActivity::class.java.name, shadowOf(sent()!!).savedIntent.component?.className)
    }

    /** Fakes System UI's IQSService on [s]; returns what the last tap handed it. */
    private fun systemUi(s: PluginTileService): () -> PendingIntent? {
        val qs = Class.forName("android.service.quicksettings.IQSService")
        var sent: PendingIntent? = null
        val fakeQs = java.lang.reflect.Proxy.newProxyInstance(qs.classLoader, arrayOf(qs)) { _, m, args ->
            if (m.name == "startActivity") sent = args?.filterIsInstance<PendingIntent>()?.firstOrNull()
            null
        }
        org.robolectric.util.ReflectionHelpers.setField(s, "mService", fakeQs)
        return { sent }
    }

    /** Android 14+: the PendingIntent overload goes to System UI (IQSService, faked here) with the trampoline in it. */
    @Test fun onAndroid14TheTapHandsSystemUiAPendingIntent() {
        fake.rows = rows
        app.dev.tilePlugin = "va_abcd"
        val s = Robolectric.buildService(PluginTileService::class.java).create().get()
        val sent = systemUi(s)
        s.onClick()
        val i = shadowOf(sent()!!).savedIntent
        assertEquals(PluginTrampolineActivity::class.java.name, i.component?.className)
        assertEquals("va_abcd", i.getStringExtra(PluginTrampolineActivity.EXTRA_ID))
    }

    @Test fun theTileChoiceIsDeviceStateInTheDevPrefs() {
        app.dev.tilePlugin = "va_abcd"
        val prefs = ctx.getSharedPreferences(dev.murmur.data.Backup.DEV_PREFS, android.content.Context.MODE_PRIVATE)
        assertEquals("va_abcd", prefs.getString("plugin_tile", null))
        assertFalse("not plugin data", "va_abcd" in app.settings.voiceActions)
    }

    @Test fun thePickerDefaultsToTheMostUsedAndSavesTheChoice() {
        fake.rows = rows
        app.dev.countPluginRun("va_q1w2")
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        val texts = walk(a.window.decorView).filterIsInstance<TextView>().map { it.text.toString() }
        assertTrue(PluginsActivity.TILE.uppercase() in texts.map { it.uppercase() })
        val radios = walk(a.window.decorView).filterIsInstance<RadioButton>()
        assertEquals("Most used, then one per plugin that is on", 4, radios.size)
        assertEquals("Most used by default", 0, radios.indexOfFirst { it.isChecked })
        assertTrue("Now: Home lights" in texts)
        // Drawn before the tap: the default picked, no radio mid-animation.
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val out = File("build/reports/screens/plugins-tile.png").apply { parentFile!!.mkdirs() }
        out.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        (radios[2].parent as android.view.View).performClick(); idle()
        assertEquals("va_abcd", app.dev.tilePlugin)
        (radios[0].parent as android.view.View).performClick(); idle()
        assertNull("back to most used", app.dev.tilePlugin)
    }
}
