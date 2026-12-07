package dev.murmur.ui

import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Plugins
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** Settings › Plugins: rows like the PC's, switches, empty state, the editor's read-only state and the privacy sheet. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class PluginsUiTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())

    @After fun restore() { Plugins.native = before }

    @Test fun emptyListSaysWhatAPluginIs() {
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        assertTrue("No plugins yet" in texts(a))
        assertTrue(PluginsActivity.INTRO in texts(a))
    }

    @Test fun rowsShowWhatEachDoesAndPcOnlyOnesAreLocked() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        val t = texts(a)
        for (w in listOf("Add a task", "Sends to hooks.example.com", "Shows in a card", "Windows only", "AI", "On this phone", "Only on your PC")) assertTrue(w, w in t)
        assertFalse("no URL query on the list", t.any { "token" in it })
        val switches = walk(a.window.decorView).filterIsInstance<Switch>()
        assertEquals("six plugins and Allow automation apps", 7, switches.size)
        assertFalse("a Windows-only plugin can't be switched on here", switches.first { it.contentDescription == "Start coding agent" }.isEnabled)
        switches.first { it.contentDescription == "Reply politely" }.performClick(); idle()
        assertEquals("enable", fake.edits.last().getString("op"))
        UiTestKit.assertTouchTargets(a, "plugins list")
    }

    @Test fun aPcPluginOpensReadOnly() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(RuntimeEnvironment.getApplication(), "va_a7q2")).setup().get()
        assertTrue(texts(a).any { it.startsWith("Windows only: change it on your PC") })
        assertFalse("no Save on a read-only plugin", "Save" in texts(a))
        assertTrue("Delete" in texts(a))
    }

    @Test fun aTriggerForANewHostOpensTheSheetAndSendRunsIt() {
        fake.rows = FakePluginsNative.SAMPLE.take(1)
        val ctx = RuntimeEnvironment.getApplication()
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.consent(ctx, "va_k3m9")).setup().get()
        val sheet = org.robolectric.shadows.ShadowDialog.getLatestDialog()
        walk(sheet.window!!.decorView).first { it is android.widget.Button && it.text == "Send" }.performClick(); idle()
        assertTrue(app.settings.pluginHostAccepted("hooks.example.com"))
        val started = org.robolectric.Shadows.shadowOf(a).nextStartedService
        assertEquals(dev.murmur.service.MurmurService.ACTION_RUN_PLUGIN, started.action)
        assertEquals("va_k3m9", started.getStringExtra(dev.murmur.service.MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun theFirstSaveForANewHostAsksFirst() {
        fake.rows = FakePluginsNative.SAMPLE.take(1)
        app.settings.voiceActions = "before"
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(RuntimeEnvironment.getApplication(), "va_k3m9")).setup().get()
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Save" }.performClick(); idle()
        assertEquals("nothing saved before Send", "before", app.settings.voiceActions)
        val sheet = org.robolectric.shadows.ShadowDialog.getLatestDialog()
        val sheetTexts = walk(sheet.window!!.decorView).filterIsInstance<android.widget.TextView>().map { it.text.toString() }
        assertTrue(sheetTexts.toString(), sheetTexts.any { "hooks.example.com" in it })
        walk(sheet.window!!.decorView).first { it is android.widget.Button && it.text == "Send" }.performClick(); idle()
        assertEquals("saved", app.settings.voiceActions)
        assertTrue(app.settings.pluginHostAccepted("hooks.example.com"))
    }
}
