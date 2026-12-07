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
@Config(sdk = [33], application = MurmurApp::class, qualifiers = "w411dp-h1400dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PluginTileTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val rows = FakePluginsNative.SAMPLE

    @After fun restore() { Plugins.native = before }

    @Test fun noPluginAsksToChooseOneAndOpensPlugins() {
        val l = PluginTileService.look(emptyList(), null, emptyMap(), busy = false)
        assertEquals(PluginTileService.CHOOSE, l.subtitle)
        assertEquals(Tile.STATE_INACTIVE, l.state)
        assertNull(l.plugin)
    }

    @Test fun anOffOrDeletedChoiceIsUnavailable() {
        val off = PluginTileService.look(rows, "va_0002", emptyMap(), busy = false)
        assertEquals("Reply politely" to Tile.STATE_UNAVAILABLE, off.label to off.state)
        assertEquals(PluginTileService.OFF, off.subtitle)
        val gone = PluginTileService.look(rows, "va_gone", emptyMap(), busy = false)
        assertEquals(PluginTileService.GONE to Tile.STATE_UNAVAILABLE, gone.subtitle to gone.state)
        val pc = PluginTileService.look(rows, "va_a7q2", emptyMap(), busy = false)
        assertEquals("Windows only" to Tile.STATE_UNAVAILABLE, pc.subtitle to pc.state)
    }

    @Test fun theChosenPluginNamesTheTileAndShowsActiveWhileDictating() {
        val l = PluginTileService.look(rows, "va_abcd", emptyMap(), busy = false)
        assertEquals("Ask my notes" to Tile.STATE_INACTIVE, l.label to l.state)
        assertEquals(PluginsActivity.iconFor("popup"), l.icon)
        assertEquals(Tile.STATE_ACTIVE, PluginTileService.look(rows, "va_abcd", emptyMap(), busy = true).state)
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

    @Test fun aTapStartsTheTrampolineAndALockedPhoneUnlocksFirst() {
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

    @Test fun thePickerDefaultsToTheMostUsedAndSavesTheChoice() {
        fake.rows = rows
        app.dev.countPluginRun("va_q1w2")
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        val texts = walk(a.window.decorView).filterIsInstance<TextView>().map { it.text.toString() }
        assertTrue(PluginsActivity.TILE.uppercase() in texts.map { it.uppercase() })
        val radios = walk(a.window.decorView).filterIsInstance<RadioButton>()
        assertEquals("one per plugin that is on", 3, radios.size)
        assertEquals("Home lights is the most used", 2, radios.indexOfFirst { it.isChecked })
        // Drawn before the tap: the default picked, no radio mid-animation.
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val out = File("build/reports/screens/plugins-tile.png").apply { parentFile!!.mkdirs() }
        out.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        (radios[1].parent as android.view.View).performClick(); idle()
        assertEquals("va_abcd", app.dev.tilePlugin)
    }
}
