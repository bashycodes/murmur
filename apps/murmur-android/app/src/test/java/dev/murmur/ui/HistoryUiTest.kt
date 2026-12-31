package dev.murmur.ui

import android.app.Activity
import android.view.View
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.HistoryPages
import dev.murmur.data.HistoryRow
import dev.murmur.data.PluginTrace
import dev.murmur.data.Retention
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog
import org.robolectric.shadows.ShadowToast

/** The page of one dictation: its text and buttons, correcting it, earlier versions, how it was made. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class HistoryUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun clear() { app.history.clear() }

    private fun add(text: String, inserted: Boolean = true, status: String = "RAW_TRANSCRIPT", asr: String = text, at: Long = System.currentTimeMillis()) =
        app.history.add(HistoryRow(0, at, "com.example.chat", status, asr, text, inserted, 2_100, asrMs = 830, totalMs = 1_400), Retention.KEEP)

    /** The page loads on a thread and posts back: wait for [ready]. */
    private fun <T : Activity> settle(a: T, ready: (T) -> Boolean): T {
        repeat(1000) { idle(); if (ready(a)) return a; Thread.sleep(10) }
        idle(); return a
    }

    /** A15: Details start folded; open them to read their rows. */
    private fun <T : Activity> expanded(a: T): T { rowTitled(a, HistoryActivity.TECHNICAL).performClick(); idle(); return a }

    /** Home lists the dictations; an intent from before that names none of them ends up there. */
    @Test fun withoutADictationItOpensHome() {
        val a = Robolectric.buildActivity(HistoryActivity::class.java).setup().visible().get()
        assertEquals(MainActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
        assertTrue(a.isFinishing)
    }

    private fun page(id: Long, more: (HistoryActivity) -> Boolean = { true }) =
        settle(Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, id)).setup().visible().get()) { HistoryActivity.TECHNICAL in texts(it) && more(it) }
    private fun buttons(a: Activity) = walk(a.window.decorView).filter { it is android.widget.Button && UiTestKit.visible(it) }.map { (it as android.widget.Button).text.toString() }
    private fun tap(a: Activity, button: String) { walk(a.window.decorView).first { it is android.widget.Button && it.text == button && UiTestKit.visible(it) }.performClick(); idle() }
    private fun tapText(a: Activity, text: String) { walk(a.window.decorView).first { it is android.widget.TextView && it.text.toString() == text && it.hasOnClickListeners() }.performClick(); idle() }
    private fun icon(a: Activity, name: String) = walk(a.window.decorView).first { it.contentDescription == name && UiTestKit.visible(it) }
    private fun field(a: Activity) = walk(a.window.decorView).filterIsInstance<android.widget.EditText>().singleOrNull()
    private fun clip() = ctx.getSystemService(android.content.ClipboardManager::class.java).primaryClip?.getItemAt(0)?.text?.toString()
    private fun dialog() = ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing }
    private fun toast() = ShadowToast.getTextOfLatestToast()

    @Test fun detailShowsTextTimingsAndDeletes() {
        val id = add("Full text\nsecond line", inserted = false, asr = "full text second line")!!
        val a = page(id)
        assertEquals(listOf("Copy", "Edit"), buttons(a))
        assertFalse("folded", "full text second line" in texts(a))
        rowTitled(a, HistoryActivity.HEARD).performClick(); idle()
        icon(a, "Copy what was heard").performClick()
        assertEquals("full text second line", clip())
        val t = texts(expanded(a))
        for (want in listOf("Full text\nsecond line", "full text second line", "App", "com.example.chat", "Not typed in.", "Timings", "2.1 s audio · speech 830 ms · total 1400 ms")) {
            assertTrue(want, want in t)
        }
        assertFalse("nothing earlier", HistoryActivity.VERSIONS in t)
        assertTrue("an app this phone doesn't know has no style: $t", t.none { it.startsWith("Style in") })
        UiTestKit.assertTouchTargets(a, "history detail")
        icon(a, "Delete").performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertNotNull(d)
        d.getButton(android.content.DialogInterface.BUTTON_POSITIVE).performClick()
        settle(a) { it.isFinishing }
        assertTrue(a.isFinishing)
        assertTrue(app.history.recent().isEmpty())
    }

    @Test fun aFailedDeleteIsSaid() {
        val a = page(add("Full text")!!)
        val db = app.history.writableDatabase
        db.execSQL("CREATE TRIGGER stuck BEFORE DELETE ON history BEGIN SELECT RAISE(ABORT, 'stuck'); END")
        try {
            ShadowToast.reset()
            icon(a, "Delete").performClick()
            ShadowAlertDialog.getLatestAlertDialog().getButton(android.content.DialogInterface.BUTTON_POSITIVE).performClick()
            settle(a) { toast() != null }
            assertEquals("Couldn't delete it.", toast())
            assertFalse(a.isFinishing)
        } finally { db.execSQL("DROP TRIGGER stuck") }
    }

    @Test fun aDictationOlderThanTheNewest500Opens() {
        val now = System.currentTimeMillis()
        app.history.replaceAll((1..501).map { HistoryRow(0, now - (501 - it) * 60_000L, "com.example.chat", "FORMATTED", "note $it", "Note $it.", true, 900) }, Retention.KEEP)
        assertTrue("Note 1." in texts(page(app.history.all().first().id)))
    }

    @Test fun theStyleOfAnAppThePhoneKnowsCanBeChanged() {
        val ai = android.content.pm.ApplicationInfo().apply { packageName = "com.example.chat"; nonLocalizedLabel = "Chat" }
        shadowOf(ctx.packageManager).installPackage(android.content.pm.PackageInfo().apply { packageName = "com.example.chat"; applicationInfo = ai })
        val a = page(add("Hello.")!!)
        assertTrue(texts(a).first { it.startsWith("Today ") }.endsWith(", Chat"))
        rowTitled(a, "Style in Chat").performClick()
        assertEquals("Style in Chat", shadowOf(dialog()).title)
    }

    // ---- correcting the text ----

    /** D68: a tap on the text edits it, and leaving asks before a change is lost. */
    @Test fun editingSavesAndBackAsksFirst() {
        val id = add("ask gina about it")!!
        val a = page(id)
        tapText(a, "ask gina about it")
        assertEquals(listOf("Save", "Cancel"), buttons(a))
        UiTestKit.assertTouchTargets(a, "editing")
        tap(a, "Save")
        assertEquals("unchanged: nothing is written", emptyList<Any>(), app.history.versions(id))
        assertEquals(null, field(a))

        tapText(a, "ask gina about it")
        field(a)!!.setText("ask Jenna about it")
        @Suppress("DEPRECATION") a.onBackPressed()
        assertEquals(HistoryActivity.DISCARD, shadowOf(dialog()).title)
        dialog()!!.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).performClick(); idle()
        assertFalse(a.isFinishing)
        assertEquals("ask Jenna about it", field(a)!!.text.toString())

        tap(a, "Save")
        settle(a) { field(it) == null && "ask Jenna about it" in texts(it) }
        assertEquals("ask Jenna about it", app.history.row(id)!!.finalText)
        assertTrue(HistoryActivity.VERSIONS in texts(a))

        tapText(a, "ask Jenna about it")
        field(a)!!.setText("nobody")
        icon(a, "Back").performClick()
        dialog()!!.getButton(android.content.DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertTrue(a.isFinishing)
        assertEquals("ask Jenna about it", app.history.row(id)!!.finalText)
    }

    @Test fun aChangeBeingTypedSurvivesARetryElsewhereAndANewWindow() {
        val id = add("ask gina about it")!!
        val c = Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, id)).setup().visible()
        settle(c.get()) { HistoryActivity.TECHNICAL in texts(it) }
        tapText(c.get(), "ask gina about it")
        field(c.get())!!.setText("ask Jenna")
        app.historyRevision.value += 1
        repeat(20) { idle(); Thread.sleep(5) }
        assertEquals("ask Jenna", field(c.get())!!.text.toString())
        c.recreate()
        settle(c.get()) { field(it) != null }
        assertEquals("ask Jenna", field(c.get())!!.text.toString())
        assertEquals(listOf("Save", "Cancel"), buttons(c.get()))
    }

    /** A retry or "Use this" can finish while the text is edited: without a change of one's own, the newest text shows. */
    @Test fun leavingTheEditorShowsTheNewestText() {
        val id = add("First words.")!!
        val a = page(id)
        for ((n, leave) in listOf("Cancel", "Save").withIndex()) {
            tapText(a, if (n == 0) "First words." else "Words 0.")
            app.history.applyCorrection(id, "Words $n.")
            app.historyRevision.value += 1
            repeat(20) { idle(); Thread.sleep(5) }
            assertNotNull("still editing", field(a))
            tap(a, leave)
            assertTrue("$leave: ${texts(a)}", "Words $n." in texts(a))
            tap(a, "Copy")
            assertEquals("Words $n.", clip())
            assertEquals("$leave writes nothing", n + 2, app.history.versions(id).size)
        }
        // The same with an earlier version taken while editing.
        rowTitled(a, HistoryActivity.VERSIONS).performClick(); idle()
        tapText(a, "Words 1.")
        tap(a, HistoryActivity.USE_THIS)
        val used = settle(a) { app.history.versions(id).size == 4 }.let { app.history.row(id)!!.finalText }
        assertTrue(used, used != "Words 1.")
        repeat(20) { idle(); Thread.sleep(5) }
        tap(a, "Cancel")
        tap(a, "Copy")
        assertEquals(used, clip())
    }

    /** D68: saving a text with a new name asks once, and Add puts it in the Dictionary. */
    @Test fun aNewNameIsOfferedForTheDictionaryOnce() {
        val core = object : dev.murmur.core.MurmurCore by dev.murmur.core.FakeMurmurCore() {
            override fun learnEdit(pasted: String, edited: String) = listOf(dev.murmur.core.LearnCandidate("tail scale", "Tailscale", looksLikeName = true))
        }
        @Suppress("UNCHECKED_CAST")
        val state = dev.murmur.EngineHolder::class.java.getDeclaredField("_state").run { isAccessible = true; get(app.engine) as kotlinx.coroutines.flow.MutableStateFlow<dev.murmur.EngineHolder.State> }
        val before = state.value
        state.value = dev.murmur.EngineHolder.State.Ready(core, "test")
        try {
            val a = page(add("open tail scale")!!)
            tapText(a, "open tail scale")
            field(a)!!.setText("open Tailscale")
            tap(a, "Save")
            settle(a) { dialog() != null }
            assertEquals("Add “Tailscale” to Dictionary?", shadowOf(dialog()).title)
            assertEquals("Not now", dialog()!!.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).text)
            assertEquals("one way to add", View.GONE, dialog()!!.getButton(android.content.DialogInterface.BUTTON_NEUTRAL).visibility)
            dialog()!!.getButton(android.content.DialogInterface.BUTTON_POSITIVE).performClick(); idle()
            assertTrue(app.dictionary.all().any { it.word == "Tailscale" })
            assertEquals("asked once", null, dialog())
        } finally { state.value = before }
    }

    @Test fun anEarlierVersionCanBeUsedAgain() {
        val id = add("First words.")!!
        app.history.applyCorrection(id, "Second words.")
        val a = page(id)
        rowTitled(a, HistoryActivity.VERSIONS).performClick(); idle()
        assertTrue("First words." in texts(a))
        tap(a, HistoryActivity.USE_THIS)
        settle(a) { app.history.row(id)!!.finalText == "First words." && "Second words." in texts(it) }
        assertEquals(listOf("First words.", "Second words.", "First words."), app.history.versions(id).map { it.text })
        assertEquals("only the one that differs", 1, buttons(a).count { it == HistoryActivity.USE_THIS })
        UiTestKit.assertTouchTargets(a, "versions")
    }

    /** D90: the translation is what was typed; what was said is below it, and that is what can be corrected. */
    @Test fun aTranslatedDictationShowsBothAndCorrectsWhatWasSaid() {
        val id = app.history.add(HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "FORMATTED", "see you soon", "See you soon.", true, 900, transform = "Translate to French", transformed = "À bientôt."), Retention.KEEP)!!
        val a = page(id)
        assertTrue(texts(a).toString(), "À bientôt." in texts(a) && "See you soon." in texts(a))
        assertFalse(walk(a.window.decorView).first { (it as? android.widget.TextView)?.text?.toString() == "À bientôt." }.hasOnClickListeners())
        tap(a, "Copy")
        assertEquals("À bientôt.", clip())
        rowTitled(a, HistoryActivity.SAID).performClick(); idle()
        tap(a, "Edit")
        assertTrue("its section is open again", UiTestKit.visible(field(a)!!))
        field(a)!!.setText("See you very soon.")
        tap(a, "Save")
        settle(a) { field(it) == null && HistoryActivity.VERSIONS in texts(it) }
        assertEquals("See you very soon." to null, app.history.row(id)!!.let { it.finalText to it.transformed })
        assertFalse(HistoryActivity.SAID in texts(a))
        rowTitled(a, HistoryActivity.VERSIONS).performClick(); idle()
        assertTrue(texts(a).toString(), "À bientôt." in texts(a))
    }

    @Test fun aCommandCannotBeEditedOrRetried() {
        val rec = dev.murmur.command.CommandRecord("make it shorter", "A long and winding sentence.", "A sentence.", "com.example.chat", "replaced")
        val id = app.history.add(HistoryRow.ofCommand(rec, System.currentTimeMillis()), Retention.KEEP)!!
        val a = page(id)
        assertEquals(listOf("Copy"), buttons(a))
        assertFalse(walk(a.window.decorView).first { (it as? android.widget.TextView)?.text?.toString() == "A sentence." }.hasOnClickListeners())
        rowTitled(a, HistoryActivity.HEARD).performClick(); rowTitled(a, HistoryActivity.SELECTED).performClick(); idle()
        assertTrue(texts(a).toString(), "make it shorter" in texts(a) && "A long and winding sentence." in texts(a))
    }

    @Test fun aFailedDictationOffersRetryWhileItsRecordingIsKept() {
        fun failed() = app.history.add(HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "ERROR", "", "", false, 900, fallbackReason = "It took too long."), Retention.KEEP)!!
        val id = failed()
        app.history.recordAudio(id, ShortArray(1_600) { 100 }, 20)
        val a = page(id)
        assertTrue("Not transcribed. It took too long." in texts(a))
        assertEquals(listOf("Retry"), buttons(a))
        tap(a, "Retry")
        assertEquals(RetryUi.NEEDS_SERVICE, toast())
        val gone = page(failed())
        assertEquals(emptyList<String>(), buttons(gone))
        assertTrue(dev.murmur.data.RetryLogic.GONE in texts(gone))
    }

    /** D131, A15: an old row (saved before the details were recorded) leaves those rows out, never fails. */
    @Test fun detailOfAnOldRowLeavesOutWhatWasNotRecorded() {
        add("Saved long ago")
        val id = app.history.recent().first().id
        val a = expanded(settle(Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, id)).setup().visible().get()) { HistoryActivity.TECHNICAL in texts(it) })
        val t = texts(a)
        for (want in listOf("Inserted · Transcript · 1.4 s", "Type", "Dictation", "Words", "3")) assertTrue(want, want in t)
        for (gone in listOf("Speech model", "Cleanup level", "Style", "Language", HistoryPages.NOT_RECORDED)) assertFalse(gone, gone in t)
    }

    /** D131: a recorded row names its models, level and style. */
    @Test fun detailNamesModelsLevelAndStyle() {
        app.history.add(
            HistoryRow(
                0, System.currentTimeMillis(), "com.example.chat", "FORMATTED", "hi there", "Hi there.", true, 900, route = "cloud",
                sttModel = "example/speech-1", llmModel = "example/cleanup-2", cleanupLevel = "high", style = "very_casual", language = "en",
            ),
            Retention.KEEP,
        )
        val id = app.history.recent().first().id
        val a = expanded(settle(Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, id)).setup().visible().get()) { HistoryActivity.TECHNICAL in texts(it) })
        val t = texts(a)
        for (want in listOf("Cloud", "example/speech-1", "example/cleanup-2", "High", "Very casual", "English")) assertTrue(want, want in t)
    }

    /** The insert outcome and route that fix/route-order records show on the detail page. */
    @Test fun detailSaysWhyItWasNotInserted() {
        app.history.add(
            HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "RAW_TRANSCRIPT", "moved on", "moved on", false, 2_100, insertOutcome = "target_changed", route = "remote"),
            Retention.KEEP,
        )
        val id = app.history.recent().first().id
        val a = expanded(settle(Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, id)).setup().visible().get()) { HistoryActivity.TECHNICAL in texts(it) })
        val t = texts(a)
        assertTrue(t.toString(), "Not typed in. You switched apps." in t && "Murmur server" in t)
        assertFalse("said once", "Inserted" in t)
    }

    /** D68: a correction is saved as the next version; with no engine loaded the user is told its words were not learned. */
    @Test fun aCorrectionWithoutALoadedEngineSaysItsWordsWereNotLearned() {
        add("ask gina about it")
        val id = app.history.recent().first().id
        org.junit.Assume.assumeFalse(app.engine.state.value is dev.murmur.EngineHolder.State.Ready)
        val a = settle(Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, id)).setup().visible().get()) { HistoryActivity.TECHNICAL in texts(it) }
        tapText(a, "ask gina about it")
        field(a)!!.setText("ask Jenna about it")
        tap(a, "Save")
        settle(a) { ShadowToast.getTextOfLatestToast() == HistoryActivity.CORRECT_NOT_LEARNED }
        assertEquals(HistoryActivity.CORRECT_NOT_LEARNED, ShadowToast.getTextOfLatestToast())
        assertEquals("ask Jenna about it", app.history.row(id)!!.finalText)
    }

    @Test fun aFailedCorrectionSaysSoInsteadOfNothingChanged() {
        val (msg, warn) = HistoryActivity.correctionMessage(IllegalStateException("disk full"), saved = false, learned = false)
        assertEquals("${HistoryActivity.CORRECT_FAILED}: disk full", msg)
        assertTrue(warn)
        assertEquals(HistoryActivity.CORRECT_UNCHANGED to false, HistoryActivity.correctionMessage(null, saved = false, learned = false))
        assertEquals(HistoryActivity.CORRECT_SAVED to false, HistoryActivity.correctionMessage(null, saved = true, learned = true))
    }

    /** D180: an Auto run's detail shows the plugin it picked, the engine, each step with its fields, outcome and time. */
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun detailShowsWhatAnAutoPluginRunDid() {
        val trace = PluginTrace(
            "Shopping list", PluginTrace.Auto("Shopping list", 820), "Your AI server",
            listOf(
                PluginTrace.Step(PluginTrace.AI_FIELDS_BY_AUTO, true, fields = listOf("item" to "milk", "list" to "Shopping")),
                PluginTrace.Step("Sends to hooks.example.com", false, 1_240, "Webhook failed (HTTP 500)"),
            ),
        )
        app.history.add(
            HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "FORMATTED", "add milk to the shopping list", "Add milk to the shopping list.", false, 1_900,
                insertOutcome = "plugin_failed", pluginTrace = trace.toJson()),
            Retention.KEEP,
        )
        val id = app.history.recent().first().id
        val a = settle(Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, id)).setup().visible().get()) { HistoryActivity.TECHNICAL in texts(it) }
        val t = texts(a)
        for (want in listOf(
            HistoryActivity.PLUGIN_RUN, "Plugin", "Auto → Shopping list", "Auto picked", "Shopping list · 0.8 s", "AI engine", "Your AI server",
            PluginTrace.AI_FIELDS_BY_AUTO, "OK", "· item", "milk", "· list", "Shopping",
            "Sends to hooks.example.com", "Failed: Webhook failed (HTTP 500) · 1.2 s",
        )) assertTrue("$want in $t", want in t)
        assertTrue(t.toString(), "Auto couldn't send it to Shopping list" in t)
        UiTestKit.assertTouchTargets(a, "history detail, plugin run")
        UiTestKit.shot(a, "history", "history-auto-run.png")
        // A15: a plugin run never meant to type, so no "Inserted" row.
        assertFalse(texts(expanded(a)).toString(), "Inserted" in texts(a))
    }

    /** Old rows and dictations that ran no plugin have no plugin section. */
    @Test fun detailWithoutATraceHasNoPluginSection() {
        add("plain words")
        val id = app.history.recent().first().id
        val a = settle(Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, id)).setup().visible().get()) { HistoryActivity.TECHNICAL in texts(it) }
        assertFalse(HistoryActivity.PLUGIN_RUN in texts(a))
    }

    // ---- pictures ----

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun draw() {
        val ai = android.content.pm.ApplicationInfo().apply { packageName = "com.example.chat"; nonLocalizedLabel = "Chat" }
        shadowOf(ctx.packageManager).installPackage(android.content.pm.PackageInfo().apply { packageName = "com.example.chat"; applicationInfo = ai })
        val id = add("Can we move the call to Thursday? I'm on the train until ten.", status = "FORMATTED", asr = "um can we move the call to thursday i'm on the train until like ten")!!
        app.history.recordAudio(id, ShortArray(1_600) { 100 }, 20)
        app.history.applyCorrection(id, "Can we move the call to Thursday? I'm on the train until eleven.")
        val translated = app.history.add(HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "FORMATTED", "see you soon", "See you soon.", true, 900, transform = "Translate to French", transformed = "À bientôt."), Retention.KEEP)!!
        val failed = app.history.add(HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "ERROR", "", "", false, 900, fallbackReason = "It took too long."), Retention.KEEP)!!
        for (look in UiTestKit.Look.entries) look.use {
            fun picture(name: String, id: Long, act: (HistoryActivity) -> Unit = {}) {
                val a = page(id)
                act(a); repeat(3) { idle() }
                UiTestKit.bars(a)
                UiTestKit.assertTouchTargets(a, "$name, ${look.file}")
                val right = a.resources.displayMetrics.widthPixels
                for (v in walk(a.window.decorView).filter { it.isShown && it.width > 0 }) assertTrue("$name $v", IntArray(2).also(v::getLocationOnScreen)[0] + v.width <= right)
                UiTestKit.drawPage(a, "ux-home", "$name-${look.file}")
            }
            picture("dictation", id) { rowTitled(it, HistoryActivity.HEARD).performClick(); rowTitled(it, HistoryActivity.VERSIONS).performClick() }
            picture("dictation-edit", id) { tapText(it, "Can we move the call to Thursday? I'm on the train until eleven.") }
            picture("dictation-translated", translated)
            picture("dictation-failed", failed)
        }
    }
}
