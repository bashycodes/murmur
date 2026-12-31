package dev.murmur.ui

import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Plugins
import dev.murmur.data.ShellPages.Tab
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
@Config(sdk = [34], application = TestMurmurApp::class)
class PluginsUiTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())

    @After fun restore() { Plugins.native = before }

    @Test fun emptyListSaysWhatAPluginIs() {
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        assertTrue(PluginsActivity.EMPTY in texts(a))
        assertTrue(PluginsActivity.EMPTY_HINT in texts(a))
    }

    @Test fun rowsShowWhatEachDoesAndPcOnlyOnesAreLocked() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        assertFalse("folded", "Start coding agent" in texts(a))
        UiTestKit.rowTitled(a, PluginsActivity.PC_ONLY).performClick(); idle()
        val t = texts(a)
        for (w in listOf("Add a task", "Windows only", "Start coding agent", PluginsActivity.PC_ONLY)) assertTrue(w, w in t)
        for (w in listOf("Sends to a web address", "Shows in a card", "A task for my to-do list.")) assertFalse("no preview line: $w", w in t)
        val title = walk(a.window.decorView).first { it is android.widget.TextView && it.text == "Add a task" } as android.widget.TextView
        assertEquals("the title may wrap once", 2, title.maxLines)
        assertEquals("TalkBack reads the title", "Add a task", (title.parent.parent as android.view.View).contentDescription)
        assertFalse("no host or URL query on the list", t.any { "token" in it || "example.com" in it || "192.168" in it })
        assertFalse("A23: no AI badge", "AI" in t || "No AI" in t)
        val switches = walk(a.window.decorView).filterIsInstance<Switch>()
        assertEquals("six plugins", 6, switches.size)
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
        assertEquals("Delete in the ⋮, not on the page", listOf("Delete"), UiTestKit.moreMenu(a, PluginEditorActivity.MORE))
        assertFalse("Delete" in texts(a))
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
        assertTrue("its step is not the template's", a.more.expanded)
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
        assertFalse(a.more.expanded)
        a.more.expanded = true
        assertTrue("title\ndue: YYYY-MM-DD or null" in texts(a))
    }

    @Test fun previewRefusesAnEmptySampleWithoutAsking() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = editor("va_t5x1")
        walk(a.window.decorView).filterIsInstance<android.widget.EditText>().first { it.text.toString() == Plugins.FALLBACK_SAMPLE }.setText("")
        button(a, "Preview").performClick(); idle()
        assertEquals("Type some sample text.", a.aiOut.text.toString())
        assertTrue(fake.interprets.isEmpty())
    }

    @Test fun aPastePluginSaysWhichFieldItTypes() {
        fake.rows = listOf(FakePluginsNative.SAMPLE.last().copy(sink = "paste", url = "", host = ""))
        val a = editor("va_t5x1")
        val t = texts(a)
        assertTrue(PluginEditorActivity.AI_PASTE_NOTE in t)
        assertFalse(PluginEditorActivity.AI_HINT in t)
    }

    @Test fun aNewPastePluginOffersTheAiStep() {
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(RuntimeEnvironment.getApplication(), "blank")).setup().get()
        a.more.expanded = true
        assertTrue("AI reads fields" in texts(a))
        a.aiOn.isChecked = true; idle()
        assertTrue(PluginEditorActivity.AI_PASTE_NOTE in texts(a))
    }

    @Test fun anAiStepWithNoFieldsSaysItCantRun() {
        fake.rows = listOf(FakePluginsNative.SAMPLE.last().copy(runnable = false, problem = "List the fields its AI step reads",
            ai = """{"prompt":"x","fields":[]}"""))
        val a = editor("va_t5x1")
        assertTrue(texts(a).any { it.startsWith("List the fields its AI step reads: it can't run") })
        assertTrue("still editable", "Save" in texts(a))
    }

    private val importRows = """{"ok":true,"rows":[
        {"id":"va_new1","name":"Morning notes","enabled":true,"sink_kind":"popup","match":"new","existing_id":"","existing_name":"","choice":"add","choices":["add","skip"],"problem":""},
        {"id":"va_k3m9","name":"Add a task","enabled":true,"sink_kind":"webhook","match":"same_id","existing_id":"va_k3m9","existing_name":"Add a task","choice":"replace","choices":["replace","skip"],"problem":""},
        {"id":"va_a7q2","name":"Start coding agent","enabled":true,"sink_kind":"script","match":"new","existing_id":"","existing_name":"","choice":"add","choices":["add","skip"],"problem":"Windows only"},
        {"id":"va_twin","name":"Home lights","enabled":true,"sink_kind":"webhook","match":"same_name","existing_id":"va_q1w2","existing_name":"Home lights","choice":"keep_both","choices":["keep_both","replace","skip"],"problem":""}]}"""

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

    // ---- D224: plugins from the server ----

    /** A preview row of `importPreview(server = true)`: [r] as the server has it. */
    private fun serverRow(r: dev.murmur.data.PluginRow, match: String, vararg choices: String, off: Boolean = false, edits: Boolean = false) =
        fake.item(r).put("match", match).put("existing_id", "").put("existing_name", r.name).put("choice", choices[0])
            .put("choices", org.json.JSONArray(choices.toList())).put("switches_off", off).put("undoes_edits", edits)

    private fun serverPreview(vararg rows: org.json.JSONObject) {
        fake.preview = org.json.JSONObject().put("ok", true).put("rows", org.json.JSONArray(rows.toList())).toString()
    }

    private val sample = FakePluginsNative.SAMPLE
    private val offered get() = arrayOf(
        serverRow(sample[0], "same_id", "replace", "skip", off = true, edits = true), serverRow(sample[1], "new", "add", "skip"),
        serverRow(sample[2], "same_id", "skip"), serverRow(sample[4], "new", "add", "skip"),
    )

    /** "Add a plugin" once both reads of the server's file are in. */
    private fun serverPage(file: String): PluginsActivity {
        val load = dev.murmur.admin.ServerPlugins.load
        val asked = java.util.concurrent.CountDownLatch(2)
        dev.murmur.admin.ServerPlugins.load = { _, fetch -> asked.countDown(); if (fetch) file else "" }
        try {
            val a = addPage().get()
            assertTrue(asked.await(10, java.util.concurrent.TimeUnit.SECONDS))
            var n = 0
            while (file.isNotEmpty() && PluginsActivity.FROM_SERVER !in texts(a) && n++ < 200) { Thread.sleep(10); idle() }
            return a
        } finally { dev.murmur.admin.ServerPlugins.load = load }
    }

    private fun pluginsTab(): MainActivity {
        UiTestKit.pastFirstRun()
        return Robolectric.buildActivity(MainActivity::class.java, MainActivity.intent(RuntimeEnvironment.getApplication(), Tab.PLUGINS)).setup().visible().get().also { idle() }
    }

    private fun addPage() = Robolectric.buildActivity(PluginsActivity::class.java, PluginsActivity.page(RuntimeEnvironment.getApplication(), PluginsActivity.NEW)).setup().visible()

    private val menu = listOf(PluginsActivity.IMPORT, PluginsActivity.EXPORT, PluginsActivity.TILE, PluginsActivity.AUTOMATION_PAGE)

    @Test fun theTabHoldsTheListAndTheRestInItsMenu() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = pluginsTab()
        UiTestKit.assertShows(a, "Add a task", PluginsActivity.NEW)
        assertEquals(menu, UiTestKit.moreMenu(a, PluginEditorActivity.MORE, pick = PluginsActivity.AUTOMATION_PAGE))
        val page = Robolectric.buildActivity(PluginsActivity::class.java, org.robolectric.Shadows.shadowOf(a).nextStartedActivity).setup().get()
        UiTestKit.assertShows(page, PluginsActivity.AUTOMATION_PAGE, PluginsActivity.AUTOMATION)
        fake.rows = emptyList()
        assertEquals("no tile without a plugin to run", menu - PluginsActivity.TILE, UiTestKit.moreMenu(pluginsTab(), PluginEditorActivity.MORE))
    }

    // ---- "Add a plugin" ----

    /** The titles of the rows with a template, in order. */
    private fun offeredTemplates(a: PluginsActivity) = texts(a).filter { t -> Plugins.TEMPLATES.any { it.title == t } }

    private fun install(pkg: String) = org.robolectric.Shadows.shadowOf(RuntimeEnvironment.getApplication().packageManager).installPackage(android.content.pm.PackageInfo().apply { packageName = pkg })

    @Test fun thePageOffersTenTemplatesAndTwoMoreWithTasker() {
        val ten = listOf("Calendar event", "Timer", "Wake-up alarm", "Contact", "Email", "Text message", "Fix grammar", "Make it shorter", "Web address", "Start from scratch")
        assertEquals(ten, offeredTemplates(addPage().get()))
        assertEquals(17, Plugins.TEMPLATES.size)
        install(dev.murmur.data.TaskerOutput.PACKAGES[0])
        val a = addPage().get()
        assertEquals(ten.dropLast(1) + listOf("Do not disturb", "Play a song", "Start from scratch"), offeredTemplates(a))
        UiTestKit.assertTouchTargets(a, "add a plugin")
        for (t in listOf("Web address", "Do not disturb", "Start from scratch")) {
            UiTestKit.rowTitled(a, t).performClick(); idle()
            val form = org.robolectric.Shadows.shadowOf(a).nextStartedActivity
            assertEquals(t, Plugins.TEMPLATES.first { it.id == form.getStringExtra(PluginEditorActivity.EXTRA_TEMPLATE) }.title)
        }
        assertTrue("a form adds nothing by itself", fake.edits.isEmpty())
    }

    @Test fun oneTapAddsATemplateSwitchedOnAndUndoRemovesIt() {
        val c = addPage()
        UiTestKit.rowTitled(c.get(), "Calendar event").performClick(); idle()
        val e = fake.edits.single()
        assertEquals(listOf("put", "", "Calendar event", true, "calendar"), listOf(e.getString("op"), e.getString("id"), e.getString("name"), e.getBoolean("enabled"), e.getString("system")))
        org.junit.Assert.assertNull("no form", org.robolectric.Shadows.shadowOf(c.get()).nextStartedActivity)
        val said = "Calendar event added. Hold the bubble to use it."
        assertTrue(said in texts(c.get()))
        UiTestKit.rowTitled(c.get(), "Calendar event").performClick(); idle()
        assertEquals("no second one while its line is there", 1, fake.edits.size)
        UiTestKit.assertTouchTargets(c.get(), "added line")
        c.recreate()
        assertTrue("still there after a rotation", said in texts(c.get()))
        fun tap(b: String) { later(400); walk(c.get().window.decorView).first { it is android.widget.Button && it.text == b }.performClick(); idle() }
        tap("Undo")
        assertEquals("delete" to "va_new", fake.edits.last().let { it.getString("op") to it.getString("id") })
        assertFalse(said in texts(c.get()))
        later(400); UiTestKit.rowTitled(c.get(), "Timer").performClick(); idle()
        tap("Edit")
        assertEquals("va_new", org.robolectric.Shadows.shadowOf(c.get()).nextStartedActivity.getStringExtra(PluginEditorActivity.EXTRA_ID))
        c.pause().stop(); c.start().resume(); idle()
        assertFalse("the line went with the page", "Timer added. Hold the bubble to use it." in texts(c.get()))
        fake.edits.clear(); later(400)
        UiTestKit.rowTitled(c.get(), "Timer").performClick(); idle()
        assertEquals("so it can be added again", 1, fake.edits.size)
    }

    private fun later(ms: Long) = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(ms))

    /** Two taps on the same spot of the glass, 100 ms apart. */
    private fun doubleTap(a: android.app.Activity, v: android.view.View) {
        val at = android.graphics.Rect().also { assertTrue(v.getGlobalVisibleRect(it)) }
        repeat(2) {
            val t = android.os.SystemClock.uptimeMillis()
            for (what in listOf(android.view.MotionEvent.ACTION_DOWN, android.view.MotionEvent.ACTION_UP))
                android.view.MotionEvent.obtain(t, t, what, at.exactCenterX(), at.exactCenterY(), 0).let { e -> a.window.decorView.dispatchTouchEvent(e); e.recycle() }
            later(100)
        }
        later(400)
    }

    @Config(qualifiers = "w411dp-h891dp-xxhdpi")
    @Test fun aDoubleTapDoesWhatOneTapDoes() {
        val a = addPage().get()
        fun top(v: android.view.View) = IntArray(2).also(v::getLocationOnScreen)[1]
        fun button(b: String) = walk(a.window.decorView).first { it is android.widget.Button && it.text == b }
        fun did() = fake.edits.map { it.getString("op") }.also { fake.edits.clear(); org.junit.Assert.assertNull(org.robolectric.Shadows.shadowOf(a).nextStartedActivity) }
        val timer = UiTestKit.rowTitled(a, "Timer")
        val was = top(timer)
        doubleTap(a, timer)
        assertEquals(listOf("put"), did())
        assertEquals("the row stays under the finger", was, top(timer))
        assertTrue(top(button("Undo")) >= was + timer.height)
        // The line above goes, so what is under the finger moves up.
        doubleTap(a, UiTestKit.rowTitled(a, "Contact"))
        assertEquals(listOf("put"), did())
        doubleTap(a, button("Undo"))
        assertEquals("and no row under it is added", listOf("delete"), did())
    }

    @Test fun withoutAPlaceForAiThePageAndTheListSaySo() {
        val fn = dev.murmur.data.Functions.Fn.COMMANDS
        fun place(e: dev.murmur.data.Functions.Engine) = app.dev.save(app.dev.load().let { it.copy(functions = it.functions + (fn to e)) })
        fake.rows = FakePluginsNative.SAMPLE
        fun list() = texts(Robolectric.buildActivity(PluginsActivity::class.java).setup().get()).count { it == PluginsActivity.NEEDS_AI }
        place(dev.murmur.data.Functions.Engine.OFF)
        assertEquals("the one with an AI step", 1, list())
        val a = addPage().get()
        UiTestKit.rowTitled(a, AddPluginPage.NEEDS_PLACE).performClick(); idle()
        val page = Robolectric.buildActivity(SettingsActivity::class.java, org.robolectric.Shadows.shadowOf(a).nextStartedActivity).setup().get()
        assertTrue(texts(page).toString(), fn.title in texts(page))
        place(dev.murmur.data.Functions.Engine.DEVICE)
        assertEquals("no model on the phone", 1, list())
        app.settings.llmModelPath = "/models/some.gguf"
        assertEquals(0, list())
        assertFalse(AddPluginPage.NEEDS_PLACE in texts(addPage().get()))
    }

    // ---- the form: what shows, what it keeps ----

    @Test fun moreIsOpenOnlyWhenSomethingInItDiffersFromTheTemplate() {
        val event = Plugins.TEMPLATES.first { it.id == "system_calendar" }
        val row = dev.murmur.data.PluginRow("va_e1", "My event", true, "system", system = "calendar", hasAi = true, ai = Plugins.ai(event.ai!!.first, event.ai!!.second).toString(), template = event.id, icon = "send")
        val web = FakePluginsNative.SAMPLE[0].copy(template = "webhook", keyHeader = "X-Api-Key", confirm = true)
        fun open(r: dev.murmur.data.PluginRow): Boolean { fake.rows = listOf(r); return editor(r.id).more.expanded }
        for (r in listOf(row, web, web.copy(template = ""), dev.murmur.data.PluginRow("va_p", "Plain", true, "paste", confirm = true))) assertFalse(r.toString(), open(r))
        val changed = listOf(row.copy(useWhen = "I ask"), row.copy(system = "timer"), row.copy(sink = "popup", system = ""), row.copy(confirm = true), row.copy(skipUi = true), row.copy(hasAi = false, ai = ""),
            row.copy(ai = """{"prompt":"Another.","fields":[{"name":"title"}]}"""), web.copy(body = "{}"), web.copy(useWhen = "I ask"), dev.murmur.data.PluginRow("va_c", "Card", true, "popup"))
        for (r in changed) assertTrue(r.toString(), open(r))
    }

    @Test fun aRotationAfterTheFirstSaveMakesNoSecondPluginAndKeepsWhatWasTyped() {
        app.settings.acceptPluginHost("hooks.example.com")
        val c = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(RuntimeEnvironment.getApplication(), "webhook")).setup().visible()
        c.get().name.text = "Notes of the day"
        c.get().url!!.text = "https://hooks.example.com/notes"
        c.get().ask!!.isChecked = true
        c.recreate()
        assertEquals("Notes of the day" to "https://hooks.example.com/notes", c.get().name.text to c.get().url!!.text)
        assertTrue(c.get().ask!!.isChecked)
        assertFalse("nothing to delete yet", walk(c.get().window.decorView).first { it.contentDescription == PluginEditorActivity.MORE }.isShown)
        fake.rows = listOf(dev.murmur.data.PluginRow("va_n9", "Notes of the day", true, "webhook", "https://hooks.example.com/notes", "hooks.example.com", template = "webhook"))
        button(c.get(), "Save").performClick(); idle()
        assertTrue("Delete" in UiTestKit.moreMenu(c.get(), PluginEditorActivity.MORE))
        c.get().more.expanded = true
        c.get().useWhen.text = "I ask to keep a note"
        c.recreate()
        assertEquals("I ask to keep a note", c.get().useWhen.text)
        assertTrue(c.get().more.expanded)
        button(c.get(), "Save").performClick(); idle()
        assertEquals(listOf("", "va_n9"), fake.edits.map { it.getString("id") })
    }

    @Test fun whatTheFormDoesNotShowIsSavedAsItWas() {
        fake.rows = listOf(
            dev.murmur.data.PluginRow("va_p", "Plain", false, "paste", confirm = true, useWhen = "I ask"),
            dev.murmur.data.PluginRow("va_t", "Tea", true, "system", system = "timer", skipUi = true, confirm = true),
        )
        button(editor("va_p"), "Save").performClick(); idle()
        fake.edits.last().let { assertEquals(listOf(true, false, "I ask"), listOf(it.getBoolean("confirm"), it.getBoolean("enabled"), it.getString("use_when"))) }
        button(editor("va_t"), "Save").performClick(); idle()
        fake.edits.last().let { assertEquals(listOf(true, true, "timer"), listOf(it.getBoolean("confirm"), it.getBoolean("skip_ui"), it.getString("system"))) }
    }

    @Test fun theAddressSaysWhereItSendsAndWhat() {
        fake.rows = FakePluginsNative.SAMPLE
        val t = texts(editor("va_q1w2"))
        val at = listOf("Web address", "Sends to: 192.168.1.20 · Sent unencrypted.", "What is sent: the cleaned text, the raw transcript, the app's name and the time.", PluginEditorActivity.ADD_KEY).map(t::indexOf)
        assertTrue("$at in $t", at.first() >= 0 && at == at.sorted())
        assertFalse("not for a card", editor("va_abcd").url!!.edit.isShown)
    }

    @Test fun everyPageFitsTheLargestFont() {
        RuntimeEnvironment.setQualifiers("w360dp-h640dp")
        RuntimeEnvironment.setFontScale(2f)
        try {
            fake.rows = FakePluginsNative.SAMPLE
            val pages = listOf(pluginsTab(), addPage().get(), editor("va_k3m9"), editor("va_t5x1"),
                Robolectric.buildActivity(PluginsActivity::class.java, PluginsActivity.page(RuntimeEnvironment.getApplication(), PluginsActivity.AUTOMATION_PAGE)).setup().visible().get())
            for (a in pages) {
                val what = a.javaClass.simpleName
                UiTestKit.assertTouchTargets(a, what)
                val shown = walk(a.window.decorView).filter(UiTestKit::visible)
                for (b in shown.filterIsInstance<android.widget.ImageButton>()) assertFalse("$what: an icon without a name", b.contentDescription.isNullOrBlank())
                for (v in shown.filterIsInstance<android.widget.TextView>().filter { it.layout != null && it.maxLines > 2 && it !is android.widget.EditText })
                    assertTrue("$what cuts \"${v.text}\"", v.height >= v.layout.height)
            }
        } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun pluginsTabImportsAndExportsThroughThePluginsScreen() {
        val a = pluginsTab()
        UiTestKit.moreMenu(a, PluginEditorActivity.MORE, pick = PluginsActivity.IMPORT)
        val c = Robolectric.buildActivity(PluginsActivity::class.java, org.robolectric.Shadows.shadowOf(a).nextStartedActivity).setup()
        assertEquals(android.content.Intent.ACTION_OPEN_DOCUMENT, org.robolectric.Shadows.shadowOf(c.get()).nextStartedActivityForResult.intent.action)
        // Recreated behind the file picker: no second picker, and a cancelled one closes the screen.
        c.recreate()
        assertTrue(generateSequence { org.robolectric.Shadows.shadowOf(c.get()).nextStartedActivityForResult }.none { it.intent.action == android.content.Intent.ACTION_OPEN_DOCUMENT })
        org.robolectric.Shadows.shadowOf(c.get()).callOnActivityResult(40, android.app.Activity.RESULT_CANCELED, null)
        assertTrue(c.get().isFinishing)
    }

    /** A server changed or removed while the page was away must show there. */
    @Test fun thePageReadsTheServersPluginsAgainWheneverItShows() {
        serverPreview(*offered)
        val load = dev.murmur.admin.ServerPlugins.load
        val reads = java.util.concurrent.atomic.AtomicInteger()
        val gate = java.util.concurrent.Semaphore(0)
        var file = "file"
        dev.murmur.admin.ServerPlugins.load = { _, _ -> gate.acquire(); reads.incrementAndGet(); file }
        fun until(what: String, done: () -> Boolean) {
            var n = 0
            while (!done() && n++ < 500) { Thread.sleep(10); idle() }
            assertTrue(what, done())
        }
        try {
            val c = addPage()
            val a = c.get()
            fun again() { c.pause().resume(); idle() }
            gate.release(2)
            until("the server's plugins") { PluginsActivity.FROM_SERVER in texts(a) }
            // Shown three times while one read runs: that one ends, then one more, not three.
            until("the first read ended") { again(); gate.queueLength == 1 }
            repeat(3) { again() }
            val before = reads.get()
            file = ""
            gate.release(100)
            until("the list without them") { PluginsActivity.FROM_SERVER !in texts(a) }
            until("both reads") { reads.get() >= before + 4 }
            repeat(20) { Thread.sleep(10); idle() }
            assertEquals(before + 4, reads.get())
        } finally { gate.release(1_000); dev.murmur.admin.ServerPlugins.load = load }
    }

    private fun serverScreen(id: String): PluginImportActivity {
        val load = dev.murmur.admin.ServerPlugins.load
        dev.murmur.admin.ServerPlugins.load = { _, _ -> "file" }
        try {
            val a = Robolectric.buildActivity(PluginImportActivity::class.java, PluginImportActivity.openServer(RuntimeEnvironment.getApplication(), id)).setup().visible().get()
            settle(a)
            return a
        } finally { dev.murmur.admin.ServerPlugins.load = load }
    }

    @Test fun withoutAServerOrItsPluginsTheRowIsNotShown() {
        serverPreview(*offered)
        assertFalse(PluginsActivity.FROM_SERVER in texts(serverPage("")))
        serverPreview()
        val a = addPage().get()
        idle()
        assertFalse("no server saved", PluginsActivity.FROM_SERVER in texts(a))
        assertTrue("a catalogue without plugins", dev.murmur.admin.ServerPlugins.rows("", "file").isEmpty())
    }

    @Test fun thePickerSaysWhatEachDoesAndWhatCantRunHere() {
        fake.rows = sample.take(3)
        serverPreview(*offered)
        val a = serverPage("file")
        assertTrue(texts(a).toString(), "1 update" in texts(a))
        walk(a.window.decorView).first { it.contentDescription == "${PluginsActivity.FROM_SERVER}, 1 update" }.performClick(); idle()
        val dialog = org.robolectric.shadows.ShadowDialog.getLatestDialog().window!!.decorView
        val rows = walk(dialog).filter { it.isClickable && it.contentDescription != null }.associateBy { it.contentDescription.toString() }
        assertEquals(
            setOf("Add a task, Sends to hooks.example.com · Update", "Ask my notes, Shows in a card", "Reply politely, Pastes where you are · Added", "Start coding agent, Runs a script · Windows only"),
            rows.keys,
        )
        assertFalse("nothing to do for an added one", rows.getValue("Reply politely, Pastes where you are · Added").isEnabled)
        rows.getValue("Start coding agent, Runs a script · Windows only").performClick()
        assertEquals("va_a7q2", org.robolectric.Shadows.shadowOf(a).nextStartedActivity.extras!!.getString("server_plugin"))
    }

    @Test fun addingOneFromTheServerSendsOnlyItsChoice() {
        app.settings.voiceActions = "before"
        serverPreview(*offered)
        val a = serverScreen("va_abcd")
        val t = texts(a)
        for (w in listOf(PluginImportActivity.ADD, "Ask my notes", "New", "Shows in a card", PluginImportActivity.ARRIVES_OFF)) assertTrue("$w in $t", w in t)
        assertFalse("only the picked one", "Add a task" in t || "Skip" in t)
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Add" }.performClick(); idle()
        assertEquals(listOf("before", "file", """{"va_abcd":"add"}""", "true"), fake.applied.single())
        assertEquals("imported", app.settings.voiceActions)
        UiTestKit.assertTouchTargets(a, "server plugin")
    }

    @Test fun anUpdateSaysItReplacesEditsAndSwitchesOff() {
        serverPreview(*offered)
        val t = texts(serverScreen("va_k3m9"))
        for (w in listOf(PluginImportActivity.UPDATE, "Sends to hooks.example.com", "${PluginImportActivity.UNDOES_EDITS}. ${PluginImportActivity.CHECK_IT}", "Update")) assertTrue("$w in $t", w in t)
        assertTrue("an added one without an update has no preview", serverScreen("va_0002").isFinishing)
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w411dp-h891dp-xxhdpi")
    @Test fun serverPluginShots() = serverShots("light")

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi")
    @Test fun serverPluginShotsDark() = serverShots("dark")

    private fun serverShots(mode: String) {
        fake.rows = sample.take(3)
        serverPreview(*offered)
        val a = serverPage("file")
        UiTestKit.shot(a, "server-plugins", "android-page-$mode.png")
        walk(a.window.decorView).first { it.contentDescription == "${PluginsActivity.FROM_SERVER}, 1 update" }.performClick(); idle()
        UiTestKit.shot(org.robolectric.shadows.ShadowDialog.getLatestDialog().window!!.decorView, "server-plugins", "android-pick-$mode.png")
        UiTestKit.shot(serverScreen("va_abcd"), "server-plugins", "android-add-$mode.png")
        UiTestKit.shot(serverScreen("va_k3m9"), "server-plugins", "android-update-$mode.png")
    }

    @Test fun theListOffersImportAndExport() {
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        assertEquals(listOf(PluginsActivity.IMPORT, PluginsActivity.EXPORT), UiTestKit.moreMenu(a, PluginEditorActivity.MORE).take(2))
    }

    // ---- D170: "Use when…" for Auto ----

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun theUseWhenLineIsShownAndSaved() {
        fake.rows = FakePluginsNative.SAMPLE.map { if (it.id == "va_abcd") it.copy(useWhen = "I ask about my notes") else it }
        val a = editor("va_abcd")
        assertTrue("Use when…" in texts(a))
        val field = walk(a.window.decorView).filterIsInstance<android.widget.EditText>().first { it.text.toString() == "I ask about my notes" }
        // Drawn for the owner (app/build/reports/screens/plugins/).
        UiTestKit.drawPage(a, "plugins", "plugin-editor-use-when")
        field.setText(" when I ask a question about my notes ")
        button(a, "Save").performClick(); idle()
        assertEquals("when I ask a question about my notes", fake.edits.last().getString("use_when"))
    }

    // ---- A10: each template's own example and sample; a warning while Use when… is empty ----

    @Suppress("DEPRECATION")
    @Test fun leavingTheEditorAsksOnlyWhenSomethingWouldBeLost() {
        fun asked() = org.robolectric.shadows.ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing }
        fun answer(b: Int) { asked()!!.getButton(b).performClick(); idle() }
        fake.rows = listOf(dev.murmur.data.PluginRow("va_p", "Plain", true, "paste"))
        for (back in listOf<(PluginEditorActivity) -> Unit>({ it.onBackPressed() }, { a -> walk(a.window.decorView).first { it.contentDescription == "Back" }.performClick() })) {
            val same = editor("va_p")
            back(same); idle()
            assertTrue("nothing typed, nothing asked", asked() == null && same.isFinishing)

            val a = editor("va_p")
            a.name.text = "Plainer"
            back(a); idle()
            assertEquals("Discard your change?", org.robolectric.Shadows.shadowOf(asked()).title)
            answer(android.content.DialogInterface.BUTTON_NEGATIVE)
            assertEquals("kept" to false, (if (a.name.text == "Plainer") "kept" else a.name.text) to a.isFinishing)
            a.name.text = "Plain"; a.aiOn.isChecked = true
            back(a); idle()
            answer(android.content.DialogInterface.BUTTON_POSITIVE)
            assertTrue(a.isFinishing)
        }
    }

    @Suppress("DEPRECATION")
    @Test fun afterSaveTheEditorClosesWithoutAsking() {
        fake.rows = listOf(dev.murmur.data.PluginRow("va_p", "Plain", true, "paste"))
        val a = editor("va_p")
        a.name.text = "Plainer"
        button(a, "Save").performClick(); idle()
        a.onBackPressed(); idle()
        assertTrue(a.isFinishing)
    }

    /** What was typed before a rotation still isn't saved after it. */
    @Suppress("DEPRECATION")
    @Test fun aRotationDoesNotMakeATypedChangeTheSavedOne() {
        fake.rows = listOf(dev.murmur.data.PluginRow("va_p", "Plain", true, "paste"))
        val c = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(RuntimeEnvironment.getApplication(), "va_p")).setup().visible()
        c.get().name.text = "Plainer"
        c.recreate()
        c.get().onBackPressed(); idle()
        assertFalse(c.get().isFinishing)
        org.robolectric.shadows.ShadowAlertDialog.getLatestAlertDialog().dismiss()
    }

    private fun useWhenEdit(a: PluginEditorActivity) =
        walk(a.window.decorView).filterIsInstance<android.widget.EditText>().first { it.hint?.toString().orEmpty().startsWith("e.g. I ask") }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun aTemplateBringsItsOwnExampleAndSample() {
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(RuntimeEnvironment.getApplication(), "selection_grammar")).setup().get()
        a.more.expanded = true
        assertEquals("e.g. I ask to fix the grammar", useWhenEdit(a).hint.toString())
        assertTrue(Plugins.EXAMPLES.getValue("selection_grammar").second in texts(a))
        assertTrue(PluginEditorActivity.NO_USE_WHEN in texts(a))
        // Drawn for the owner (app/build/reports/screens/plugins/).
        UiTestKit.drawPage(a, "plugins", "plugin-editor-examples")
        useWhenEdit(a).setText("I ask to fix my spelling")
        assertFalse(PluginEditorActivity.NO_USE_WHEN in texts(a))
        assertTrue(PluginEditorActivity.USE_WHEN_HELP in texts(a))
    }

    @Test fun aCustomPluginsExampleComesFromItsName() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = editor("va_t5x1")
        assertEquals("e.g. I ask for “Meeting digest”", useWhenEdit(a).hint.toString())
        assertTrue(Plugins.FALLBACK_SAMPLE in texts(a))
    }

    // ---- D187 / D190: the selected-text templates; no "Runs on" ----

    @Test fun theSelectedTextTemplatesAreInTheNewPluginListOnly() {
        val sel = Plugins.TEMPLATES.filter { it.id.startsWith("selection_") }
        assertEquals(listOf("Arabic letters", "Fix grammar", "Make it shorter"), sel.map { it.title })
        assertTrue("each pastes the AI's text field", sel.all { it.sink == "paste" && it.ai!!.second.single().name == "text" })
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun theEditorHasNoRunsOnAndTestRunRecords() {
        // What the save reads back (the fake answers with its first row's id).
        fake.rows = listOf(dev.murmur.data.PluginRow("va_ar", "Arabic letters", true, "paste"))
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(RuntimeEnvironment.getApplication(), "selection_arabic")).setup().get()
        a.more.expanded = true
        val t = texts(a)
        assertFalse(t.toString(), "Runs on" in t || "What I say" in t || "Selected text" in t)
        assertTrue(PluginEditorActivity.AI_PASTE_NOTE in t)
        assertTrue("Auto may pick it: Use when… shows", "Use when…" in t)
        // Drawn for the owner (app/build/reports/screens/plugins/).
        UiTestKit.drawPage(a, "plugins", "plugin-editor-no-runs-on")
        button(a, "Save").performClick(); idle()
        assertFalse(fake.edits.last().has("runs_on"))
        button(a, "Test run").performClick(); idle()
        assertTrue(texts(a).any { it.startsWith("Speak now.") })
    }
}
