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

    private val importRows = """{"ok":true,"rows":[
        {"id":"va_new1","name":"Morning notes","match":"new","existing_id":"","existing_name":"","choice":"add","choices":["add","skip"],"problem":""},
        {"id":"va_k3m9","name":"Add a task","match":"same_id","existing_id":"va_k3m9","existing_name":"Add a task","choice":"replace","choices":["replace","skip"],"problem":""},
        {"id":"va_a7q2","name":"Start coding agent","match":"new","existing_id":"","existing_name":"","choice":"add","choices":["add","skip"],"problem":"Windows only"},
        {"id":"va_twin","name":"Home lights","match":"same_name","existing_id":"va_q1w2","existing_name":"Home lights","choice":"keep_both","choices":["keep_both","replace","skip"],"problem":""}]}"""

    /** The screen reads the file on a thread, then draws. */
    private fun settle(a: android.app.Activity) {
        var n = 0
        while (a.findViewById<android.view.View>(dev.murmur.R.id.screen_scroll) == null && n++ < 200) { Thread.sleep(10); idle() }
    }

    private fun importScreen(): PluginImportActivity {
        val uri = android.net.Uri.parse("content://files.example/murmur-plugins.json")
        org.robolectric.Shadows.shadowOf(RuntimeEnvironment.getApplication().contentResolver).registerInputStream(uri, "{}".byteInputStream())
        fake.preview = importRows
        val a = Robolectric.buildActivity(PluginImportActivity::class.java, PluginImportActivity.open(RuntimeEnvironment.getApplication(), uri)).setup().get()
        settle(a)
        return a
    }

    @Test fun theImportPreviewCountsAndImportsByEachChoice() {
        app.settings.voiceActions = "before"
        val a = importScreen()
        val t = texts(a)
        for (w in listOf("3 new, 1 replaced, 1 Windows only", "An update of your “Add a task”", "You have another plugin named “Home lights”", "Windows only", "Keep both")) assertTrue(w, w in t)
        walk(a.window.decorView).first { it is android.widget.TextView && it.text == "Skip" && (it.parent as android.view.View).contentDescription == "Add a task" }.performClick(); idle()
        assertTrue(texts(a).toString(), "3 new, 1 Windows only, 1 skipped" in texts(a))
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Import" }.performClick(); idle()
        val choices = org.json.JSONObject(fake.applied.single()[2])
        assertEquals("skip", choices.getString("va_k3m9"))
        assertEquals("keep_both", choices.getString("va_twin"))
        assertEquals("imported", app.settings.voiceActions)
        assertTrue(a.isFinishing)
        UiTestKit.assertTouchTargets(a, "import preview")
    }

    @Test fun aNewerFileIsRefusedAndNothingIsSaved() {
        app.settings.voiceActions = "before"
        val uri = android.net.Uri.parse("content://files.example/newer.json")
        org.robolectric.Shadows.shadowOf(RuntimeEnvironment.getApplication().contentResolver).registerInputStream(uri, "{}".byteInputStream())
        fake.preview = """{"ok":false,"error":"This plugins file was made by a newer version of Murmur. Update Murmur to import it."}"""
        val a = Robolectric.buildActivity(PluginImportActivity::class.java, PluginImportActivity.open(RuntimeEnvironment.getApplication(), uri)).setup().get()
        settle(a)
        assertTrue(texts(a).any { "Update Murmur to import it" in it })
        assertFalse("Import" in texts(a))
        assertEquals("before", app.settings.voiceActions)
    }

    @Test fun aFileThatCantBeReadSaysWhy() {
        val uri = android.net.Uri.parse("content://files.example/gone.json")
        fake.preview = """{"ok":false,"error":"This is not a Murmur plugins file."}"""
        val a = Robolectric.buildActivity(PluginImportActivity::class.java, PluginImportActivity.open(RuntimeEnvironment.getApplication(), uri)).setup().get()
        settle(a)
        assertTrue(texts(a).toString(), texts(a).any { it.startsWith("Couldn't read the file") })
    }

    @Test fun theListOffersImportAndExport() {
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        val descs = walk(a.window.decorView).mapNotNull { it.contentDescription?.toString() }
        assertTrue(PluginsActivity.IMPORT in descs && PluginsActivity.EXPORT in descs)
    }
}
