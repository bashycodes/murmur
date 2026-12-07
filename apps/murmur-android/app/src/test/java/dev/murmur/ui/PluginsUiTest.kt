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
        assertEquals(6, switches.size)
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

    // ---- the AI step card (design slice 4) ----

    private fun editor(id: String) =
        Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(RuntimeEnvironment.getApplication(), id)).setup().get()

    private fun button(a: PluginEditorActivity, text: String) =
        walk(a.window.decorView).first { it is android.widget.Button && it.text == text && it.isShown }

    /** Preview answers on a worker thread: wait for its line. */
    private fun waitFor(a: PluginEditorActivity, done: () -> Boolean) {
        repeat(200) { if (done()) return; Thread.sleep(10); idle() }
        throw AssertionError("timed out: ${texts(a)}")
    }

    @Test fun anAiPluginOpensEditableWithItsStep() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = editor("va_t5x1")
        val t = texts(a)
        assertFalse("no read-only banner", t.any { "change it on your PC" in it })
        for (w in listOf("AI reads fields", "A task for my to-do list.", "title\ndue: YYYY-MM-DD or null", "Preview", "Save")) assertTrue(w, w in t)
        assertTrue(t.any { it.endsWith("and the AI's fields.") })
        UiTestKit.assertTouchTargets(a, "plugin editor with AI step")
    }

    @Test fun previewShowsTheFieldsInTheStepsOrder() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = editor("va_t5x1")
        button(a, "Preview").performClick()
        waitFor(a) { a.aiOut.text.startsWith("title:") }
        assertEquals("title: Water the plants\ndue: 2026-12-08", a.aiOut.text.toString())
        assertEquals("the editor's unsaved step", 2, org.json.JSONObject(fake.interprets.single()).getJSONArray("fields").length())
    }

    @Test fun previewSaysWhyTheAiCouldNot() {
        fake.rows = FakePluginsNative.SAMPLE
        fake.interpretReply = """{"ok":false,"error":"AI couldn't read fields: turn on AI cleanup or choose an engine for commands"}"""
        val a = editor("va_t5x1")
        button(a, "Preview").performClick()
        waitFor(a) { a.aiOut.text.startsWith("AI couldn't") }
    }

    @Test fun savingSendsTheAiStepAndTurningItOffDropsIt() {
        fake.rows = FakePluginsNative.SAMPLE
        app.settings.acceptPluginHost("hooks.example.com")
        val a = editor("va_t5x1")
        button(a, "Save").performClick(); idle()
        val ai = fake.edits.last().getJSONObject("ai")
        assertEquals("A task for my to-do list.", ai.getString("prompt"))
        assertEquals("due", ai.getJSONArray("fields").getJSONObject(1).getString("name"))
        a.aiOn.isChecked = false; idle()
        assertFalse("the step's box hides", "What it is" in texts(a))
        button(a, "Save").performClick(); idle()
        assertFalse(fake.edits.last().has("ai"))
    }

    @Test fun aNewAiTemplateStartsWithItsFields() {
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(RuntimeEnvironment.getApplication(), "popup_ai")).setup().get()
        assertTrue("title\ndue: YYYY-MM-DD or null" in texts(a))
    }

    @Test fun previewRefusesAnEmptySampleWithoutAsking() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = editor("va_t5x1")
        walk(a.window.decorView).filterIsInstance<android.widget.EditText>().first { it.text.toString() == PluginEditorActivity.SAMPLE }.setText("")
        button(a, "Preview").performClick(); idle()
        assertEquals("Type some sample text.", a.aiOut.text.toString())
        assertTrue(fake.interprets.isEmpty())
    }

    @Test fun aPastePluginSaysTheAiStepIsSkipped() {
        fake.rows = listOf(FakePluginsNative.SAMPLE.last().copy(sink = "paste", url = "", host = ""))
        val a = editor("va_t5x1")
        val t = texts(a)
        assertTrue(PluginEditorActivity.AI_PASTE_NOTE in t)
        assertFalse(PluginEditorActivity.AI_HINT in t)
    }

    @Test fun anAiStepWithNoFieldsSaysItCantRun() {
        fake.rows = listOf(FakePluginsNative.SAMPLE.last().copy(runnable = false, problem = "List the fields its AI step reads",
            ai = """{"prompt":"x","fields":[]}"""))
        val a = editor("va_t5x1")
        assertTrue(texts(a).any { it.startsWith("List the fields its AI step reads: it can't run") })
        assertTrue("still editable", "Save" in texts(a))
    }
}
