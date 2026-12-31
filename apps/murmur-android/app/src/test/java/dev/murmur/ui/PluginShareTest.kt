package dev.murmur.ui

import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.ShortcutManager
import android.net.Uri
import android.widget.Button
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.core.FakeMurmurCore
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.LoadSet
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.data.PluginsNative
import dev.murmur.ui.PluginShareActivity.Sheet
import dev.murmur.ui.UiTestKit.idle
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
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowDialog
import org.robolectric.util.ReflectionHelpers
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * The share target (android-plugins.md slice 9): what a share brings, which plugins take it, the
 * 10,000-character limit, the sheet's result states, direct share by shortcut id, and the screenshots
 * (app/build/reports/screens/share/).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PluginShareTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val ioBefore = PluginShareActivity.io
    private val engineBefore = PluginShareActivity.awaitEngine
    private val waited = mutableListOf<String>()
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    // Synthetic plugins: two webhooks, a card, a paste one, one with an AI step, one off.
    private val notes = PluginRow("va_n1", "Notes", true, "webhook", "https://hooks.example.com/in?k=1", "hooks.example.com", json = "{\"id\":\"va_n1\"}")
    private val lights = PluginRow("va_l2", "Home lights", true, "webhook", "http://192.168.1.20/hook", "192.168.1.20", json = "{\"id\":\"va_l2\"}")
    private val card = PluginRow("va_c3", "Summary card", true, "popup", json = "{\"id\":\"va_c3\"}")
    private val paste = PluginRow("va_p4", "Reply politely", true, "paste", json = "{\"id\":\"va_p4\"}")
    private val ai = PluginRow("va_a5", "Task with fields", true, "webhook", host = "hooks.example.com", hasAi = true,
        ai = """{"prompt":"A task.","fields":[{"name":"title"}]}""", json = "{\"id\":\"va_a5\"}")
    private val off = PluginRow("va_o6", "Old hook", false, "webhook", host = "old.example.com", json = "{}")
    private val all = listOf(notes, lights, card, paste, ai, off)

    @Before fun sync() { PluginShareActivity.io = { it() }; PluginShareActivity.awaitEngine = { _, onWait -> waited += "wait"; onWait() } }
    @After fun restore() { Plugins.native = before; PluginShareActivity.io = ioBefore; PluginShareActivity.awaitEngine = engineBefore }

    private fun share(text: CharSequence?, shortcut: String? = null) = Intent(ctx, PluginShareActivity::class.java)
        .setAction(Intent.ACTION_SEND).setType("text/plain")
        .apply { if (text != null) putExtra(Intent.EXTRA_TEXT, text); if (shortcut != null) putExtra(Intent.EXTRA_SHORTCUT_ID, shortcut) }

    private fun select(text: CharSequence?, readonly: Boolean = true) = Intent(ctx, PluginShareActivity::class.java)
        .setAction(Intent.ACTION_PROCESS_TEXT).setType("text/plain")
        .putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, readonly).apply { if (text != null) putExtra(Intent.EXTRA_PROCESS_TEXT, text) }

    private fun open(i: Intent) = Robolectric.buildActivity(PluginShareActivity::class.java, i).setup().get()
    private fun click(a: android.app.Activity, label: String) { walk(a.window.decorView).first { it is Button && it.text == label }.performClick(); idle() }
    private fun tap(a: android.app.Activity, name: String) { UiTestKit.rowsTitled(a, name).last().performClick(); idle() }

    // ---- the intent ----

    @Test fun onlyTheTextOfASendTextPlainIsRead() {
        assertEquals("trimmed", "hello there", PluginShareActivity.shared(share("  hello there \n")))
        assertEquals("no text", "", PluginShareActivity.shared(share(null)))
        assertEquals("not SEND", "", PluginShareActivity.shared(share("x").setAction(Intent.ACTION_VIEW)))
        assertEquals("SEND_MULTIPLE", "", PluginShareActivity.shared(share("x").setAction(Intent.ACTION_SEND_MULTIPLE)))
        assertEquals("an image", "", PluginShareActivity.shared(share("x").setType("image/png")))
        val stream = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_STREAM, Uri.parse("content://x/y.txt"))
        assertEquals("a file is not read", "", PluginShareActivity.shared(stream))
        assertEquals("the subject is ignored", "body", PluginShareActivity.shared(share("body").putExtra(Intent.EXTRA_SUBJECT, "subject")))
        assertEquals("a charset parameter", "x", PluginShareActivity.shared(share("x").setType("text/plain; charset=utf-8")))
    }

    @Test fun blankTooLongAndTheLimitItself() {
        assertEquals(Sheet.Empty, PluginShareActivity.start("", all, null))
        val max = "a".repeat(PluginShareActivity.MAX)
        assertTrue(PluginShareActivity.start(max, all, null) is Sheet.Pick)
        val long = PluginShareActivity.start(max + "b", all, null)
        assertEquals(Sheet.TooLong(max + "b", PluginShareActivity.MAX + 1), long)
        // Characters, not UTF-16 units: 10,000 emoji fit, and the cut never splits one.
        val emoji = "😀".repeat(PluginShareActivity.MAX)
        assertTrue(PluginShareActivity.start(emoji, all, null) is Sheet.Pick)
        val cut = PluginShareActivity.first(emoji + "😀")
        assertEquals(PluginShareActivity.MAX, cut.codePointCount(0, cut.length))
        assertEquals(emoji, cut)
        val huge = "x".repeat(1_000_000)
        assertEquals(1_000_000, (PluginShareActivity.start(huge, all, null) as Sheet.TooLong).chars)
    }

    @Test fun theChooserOffersEveryPluginThatIsOn() {
        // D190: a paste one too (its answer replaces an editable selection, else shows in the card).
        assertEquals(listOf("Notes", "Home lights", "Summary card", "Reply politely", "Task with fields"), PluginShareActivity.choices(all).map { it.name })
        assertEquals("no plugin: Read aloud alone", Sheet.Pick("hi", emptyList(), null), PluginShareActivity.start("hi", listOf(off), null))
    }

    @Test fun aDirectShareIdNamesItsPluginOrFallsBackToTheChooser() {
        val P = PluginShortcuts.PREFIX
        val choices = PluginShareActivity.choices(all)
        assertEquals(card, PluginShareActivity.direct(choices, P + "va_c3"))
        assertNull("deleted", PluginShareActivity.direct(choices, P + "va_gone"))
        assertEquals("a paste plugin", paste, PluginShareActivity.direct(choices, P + "va_p4"))
        assertNull("switched off", PluginShareActivity.direct(choices, P + "va_o6"))
        assertNull("not ours", PluginShareActivity.direct(choices, "new_note"))
        assertNull(PluginShareActivity.direct(choices, null))
        assertEquals(Sheet.Pick("hi", choices, null), PluginShareActivity.start("hi", all, P + "va_gone"))
    }

    @Test fun shortcutsOfShareablePluginsAreDirectShareTargets() {
        assertEquals(setOf(PluginShareActivity.CATEGORY), PluginShortcuts.info(ctx, notes).categories)
        assertEquals(setOf(PluginShareActivity.CATEGORY), PluginShortcuts.info(ctx, card).categories)
        assertEquals(setOf(PluginShareActivity.CATEGORY), PluginShortcuts.info(ctx, paste).categories)
        // The share-target in shortcuts.xml names this activity and the same category.
        val xml = File("src/main/res/xml/shortcuts.xml").readText()
        assertTrue(xml.contains("android:targetClass=\"dev.murmur.ui.PluginShareActivity\""))
        assertTrue(xml.contains(PluginShareActivity.CATEGORY))
        // A dynamic shortcut carries its plugin id, which is what the share sheet hands back.
        fake.rows = listOf(card)
        shadowOf(ctx.getSystemService(ShortcutManager::class.java)).setMaxShortcutCountPerActivity(15)
        app.settings.voiceActions = "v1"
        assertEquals(card, PluginShareActivity.direct(PluginShareActivity.choices(fake.rows), ctx.getSystemService(ShortcutManager::class.java).dynamicShortcuts.single { it.id.startsWith(PluginShortcuts.PREFIX) }.id))
    }

    // ---- the text selection menu (D163) ----

    @Test fun theSelectionMenuListsMurmur() {
        val found = ctx.packageManager.queryIntentActivities(Intent(Intent.ACTION_PROCESS_TEXT).setType("text/plain"), 0)
        val ours = found.single { it.activityInfo.packageName == ctx.packageName }
        assertEquals(PluginShareActivity::class.java.name, ours.activityInfo.name)
        // The menu shows the filter's label ("Murmur"); Robolectric doesn't resolve filter labels.
        val filter = Regex("""<intent-filter android:label="@string/app_name">\s*<action android:name="android.intent.action.PROCESS_TEXT" />""")
        assertTrue(filter.containsMatchIn(File("src/main/AndroidManifest.xml").readText()))
        assertEquals("Murmur", ctx.getString(dev.murmur.R.string.app_name))
        assertTrue(ours.activityInfo.exported)
    }

    @Test fun theSelectedTextIsRead() {
        assertEquals("picked words", PluginShareActivity.shared(select("  picked words ")))
        assertEquals("", PluginShareActivity.shared(select(null)))
        assertEquals("an image", "", PluginShareActivity.shared(select("x").setType("image/png")))
        assertEquals("a SEND's extra is not a selection", "", PluginShareActivity.shared(share("x").setAction(Intent.ACTION_PROCESS_TEXT)))
    }

    @Test fun aSelectionOffersReadAloudFirstThenEveryPlugin() {
        fake.rows = all
        val a = open(select("Some selected words.", readonly = false))
        val t = texts(a)
        assertTrue(t.toString(), PluginShareActivity.SELECTION in t)
        assertTrue("Read aloud before the plugins", t.indexOf(PluginShareActivity.READ_ALOUD) in 0 until t.indexOf("Notes"))
        assertTrue("paste listed (D190)", "Reply politely" in t)
        // Command Mode is not offered, editable or not (D163: nothing goes back to the app).
        assertFalse(t.any { "Command" in it })
        assertEquals(android.app.Activity.RESULT_CANCELED, shadowOf(a).resultCode)
    }

    @Test fun readAloudStartsTheServiceIfNeededThenReadsAndCloses() {
        val read = PluginShareActivity.reads(ctx, "hello", running = true).single()
        assertEquals(dev.murmur.service.MurmurService.ACTION_READ_ALOUD, read.action)
        assertEquals("hello", read.getStringExtra(dev.murmur.service.MurmurService.EXTRA_TEXT))
        assertEquals(listOf(dev.murmur.service.MurmurService.ACTION_SHOW, dev.murmur.service.MurmurService.ACTION_READ_ALOUD),
            PluginShareActivity.reads(ctx, "hello", running = false).map { it.action })
        fake.rows = all
        val a = open(select("Read me, please."))
        tap(a, PluginShareActivity.READ_ALOUD)
        val started = generateSequence { shadowOf(ctx).nextStartedService }.toList()
        assertEquals("Read me, please.", started.last().getStringExtra(dev.murmur.service.MurmurService.EXTRA_TEXT))
        assertTrue(fake.runs.isEmpty())
        assertTrue(a.isFinishing)
    }

    @Test fun aTooLongSelectionAsksAndKeepsReadAloud() {
        fake.rows = all
        val a = open(select("w".repeat(10_001)))
        assertTrue(PluginShareActivity.TOO_LONG in texts(a))
        click(a, PluginShareActivity.SEND_FIRST)
        tap(a, PluginShareActivity.READ_ALOUD)
        val read = generateSequence { shadowOf(ctx).nextStartedService }.toList().last()
        assertEquals(PluginShareActivity.MAX, read.getStringExtra(dev.murmur.service.MurmurService.EXTRA_TEXT)!!.length)
    }

    // ---- the sheet ----

    // ---- D187 / D190: a paste plugin on selected text ----

    private val shorter = PluginRow("va_s7", "Make it shorter", true, "paste", hasAi = true,
        ai = """{"prompt":"Shorter.","fields":[{"name":"text"}]}""", json = "{\"id\":\"va_s7\"}")

    @Test fun aSelectedTextPasteReplacesAnEditableSelection() {
        fake.rows = all + shorter
        fake.interpretReply = """{"ok":true,"fields":{"text":"Short sample."}}"""
        fake.reply = """{"outcome":"paste","text":"Short sample."}"""
        val a = open(select("A rather long sample sentence.", readonly = false))
        assertTrue("listed with what it does", "Pastes where you are" in texts(a))
        tap(a, "Make it shorter")
        assertEquals("the selection is the AI step's text", "A rather long sample sentence.", fake.runs.single()[1])
        assertEquals(android.app.Activity.RESULT_OK, shadowOf(a).resultCode)
        assertEquals("Short sample.", shadowOf(a).resultIntent.getStringExtra(Intent.EXTRA_PROCESS_TEXT))
        assertTrue(a.isFinishing)
    }

    @Test fun aSelectedTextPasteKeepsTheSpacesAroundTheSelection() {
        fake.rows = all + shorter
        fake.interpretReply = """{"ok":true,"fields":{"text":"Short sample."}}"""
        fake.reply = """{"outcome":"paste","text":"Short sample."}"""
        val a = open(select("  A rather long sample sentence.\n", readonly = false))
        tap(a, "Make it shorter")
        assertEquals("  Short sample.\n", shadowOf(a).resultIntent.getStringExtra(Intent.EXTRA_PROCESS_TEXT))
    }

    @Test fun anAnswerToTheFirst10000NeverReplacesTheWholeSelection() {
        fake.rows = all + shorter
        fake.interpretReply = """{"ok":true,"fields":{"text":"Short sample."}}"""
        fake.reply = """{"outcome":"paste","text":"Short sample."}"""
        val a = open(select("word ".repeat(2_500), readonly = false))
        click(a, PluginShareActivity.SEND_FIRST)
        tap(a, "Make it shorter")
        assertEquals(android.app.Activity.RESULT_CANCELED, shadowOf(a).resultCode)
        assertTrue("shown in the card instead", "Short sample." in texts(a))
    }

    @Test fun aLongSelectionTheAiFailsOnNamesTheEngine() {
        fake.rows = all + shorter
        fake.interpretReply = """{"ok":false,"error":"Too long for the AI engine: select less text","too_long":true}"""
        val a = open(select("A rather long sample sentence.", readonly = false))
        tap(a, "Make it shorter")
        assertEquals(android.app.Activity.RESULT_CANCELED, shadowOf(a).resultCode)
        assertTrue(texts(a).toString(), texts(a).any { it.startsWith("Too long for ") && it.endsWith(": select less text") })
        assertTrue("nothing ran", fake.runs.isEmpty())
    }

    @Test fun aSelectedTextPasteShowsACardForAReadOnlySelectionOrAShare() {
        fake.rows = all + shorter
        fake.interpretReply = """{"ok":true,"fields":{"text":"Short sample."}}"""
        fake.reply = """{"outcome":"paste","text":"Short sample."}"""
        for (i in listOf(select("A rather long sample sentence.", readonly = true), share("A rather long sample sentence."))) {
            val a = open(i)
            tap(a, "Make it shorter")
            assertEquals(android.app.Activity.RESULT_CANCELED, shadowOf(a).resultCode)
            assertTrue("shown with Copy", "Short sample." in texts(a) && "Copy" in texts(a))
        }
    }

    @Test fun pickingACardShowsItsTextWithCopy() {
        fake.rows = all
        fake.reply = """{"outcome":"popup","text":"Three points: a, b, c."}"""
        val a = open(share("  A long article about something.  "))
        val t = texts(a)
        assertTrue(t.toString(), "Notes" in t && "Summary card" in t && "Home lights" in t)
        assertTrue("paste listed (D190)", "Reply politely" in t)
        tap(a, "Summary card")
        assertEquals("text = raw = the trimmed share; no app", listOf("{\"id\":\"va_c3\"}", "A long article about something.", "A long article about something.", ""), fake.runs.single().take(4))
        assertTrue("Three points: a, b, c." in texts(a))
        click(a, "Copy")
        assertEquals("Three points: a, b, c.", ctx.getSystemService(ClipboardManager::class.java).primaryClip!!.getItemAt(0).text.toString())
        assertEquals(1, app.dev.pluginUsage()["va_c3"])
    }

    @Test fun aNewHostAsksFirstThenSendsAndCloses() {
        fake.rows = all
        val a = open(share("buy milk"))
        tap(a, "Notes")
        assertTrue("nothing sent before the privacy sheet's Send", fake.runs.isEmpty())
        val sheet = ShadowDialog.getLatestDialog()
        walk(sheet.window!!.decorView).first { it is Button && it.text == "Send" }.performClick(); idle()
        assertTrue(app.settings.pluginHostAccepted("hooks.example.com"))
        assertEquals("buy milk", fake.runs.single()[1])
        assertTrue(texts(a).any { "Sent to Notes" in it })
        assertFalse(a.isFinishing)
        shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(PluginShareActivity.CLOSE_MS))
        assertTrue("closes after 1.5 s", a.isFinishing)
    }

    @Test fun aContactPluginIsNotSentFromTheShareSheet() {
        val chat = ai.copy(id = "va_k7", name = "Message a friend", ai = """{"prompt":"A chat message.","fields":[{"name":"to","contact":true},{"name":"message"}]}""")
        fake.rows = all + chat
        app.settings.acceptPluginHost("hooks.example.com")
        val a = open(share("tell Sam hi"))
        tap(a, "Message a friend")
        assertTrue(PluginShareActivity.BY_VOICE in texts(a))
        assertTrue("nothing sent", fake.runs.isEmpty())
    }

    @Test fun aFailureOffersSendAgainAndCopy() {
        fake.rows = all
        app.settings.acceptPluginHost("hooks.example.com")
        fake.reply = """{"outcome":"failed","message":"Webhook failed (HTTP 500)"}"""
        val a = open(share("buy milk"))
        tap(a, "Notes")
        assertTrue("Webhook failed (HTTP 500)" in texts(a))
        click(a, "Copy")
        assertEquals("buy milk", ctx.getSystemService(ClipboardManager::class.java).primaryClip!!.getItemAt(0).text.toString())
        fake.reply = """{"outcome":"sent","message":"Sent to Notes"}"""
        click(a, "Send again")
        assertEquals("the same body again", fake.runs[0], fake.runs[1])
        assertTrue(texts(a).any { "Sent to Notes" in it })
    }

    @Test fun anAiStepReadsFieldsFromTheSharedTextFirstAndAFailureSendsNothing() {
        fake.rows = all
        app.settings.acceptPluginHost("hooks.example.com")
        fake.interpretReply = """{"ok":false,"error":"AI couldn't read fields: its answer wasn't JSON"}"""
        val a = open(share("water the plants tomorrow"))
        tap(a, "Task with fields")
        assertEquals(listOf(ai.ai), fake.interprets)
        assertEquals("the AI step waits for the engine first", listOf("wait"), waited)
        assertTrue("nothing sent when the AI fails", fake.runs.isEmpty())
        assertTrue("AI couldn't read fields: its answer wasn't JSON" in texts(a))
        click(a, "Copy")
        assertEquals("water the plants tomorrow", ctx.getSystemService(ClipboardManager::class.java).primaryClip!!.getItemAt(0).text.toString())
        fake.interpretReply = """{"ok":true,"fields":{"title":"Water the plants"}}"""
        click(a, "Send again")
        assertEquals("Send again reads the fields again", 2, fake.interprets.size)
        val run = fake.runs.single()
        assertEquals("water the plants tomorrow", run[1])
        assertEquals("{\"title\":\"Water the plants\"}", run[5])
        assertTrue(texts(a).any { "Sent to Notes" in it })
    }

    @Test fun sendAgainAfterAnOutputFailurePostsTheFieldsAlreadyRead() {
        fake.rows = all
        app.settings.acceptPluginHost("hooks.example.com")
        fake.reply = """{"outcome":"failed","message":"Webhook failed (HTTP 500)"}"""
        val a = open(share("water the plants"))
        tap(a, "Task with fields")
        fake.reply = """{"outcome":"sent","message":"Sent to Task with fields"}"""
        click(a, "Send again")
        assertEquals("fields read once", 1, fake.interprets.size)
        assertEquals("the same body again", fake.runs[0], fake.runs[1])
    }

    /** D265: the bubble is turned off, so nothing but this share needs an engine, which loads until [open]. */
    private class BubbleOff(val built: List<FakeMurmurCore>, val open: CountDownLatch)

    private fun bubbleOff(block: BubbleOff.(ActivityController<PluginShareActivity>) -> Unit) {
        val real = app.engine
        val off = BubbleOff(CopyOnWriteArrayList(), CountDownLatch(1))
        ReflectionHelpers.setField(app, "engine", EngineHolder(app, setProbe = { LoadSet.Default }, decodingProbe = { null }, builder = {
            val c = FakeMurmurCore().also { (off.built as MutableList) += it }
            off.open.await(5, TimeUnit.SECONDS)
            EngineHolder.State.Ready(c, "fake")
        }))
        app.settings.serviceStoppedByUser = true
        PluginShareActivity.io = ioBefore; PluginShareActivity.awaitEngine = engineBefore
        fake.rows = all
        app.settings.acceptPluginHost("hooks.example.com")
        try {
            val c = Robolectric.buildActivity(PluginShareActivity::class.java, share("water the plants")).setup()
            tap(c.get(), "Task with fields")
            until("waiting") { "Getting ready…" in texts(c.get()) }
            off.block(c)
        } finally {
            off.open.countDown(); app.dictationBusy.value = false; app.settings.serviceStoppedByUser = false
            app.engine.unload(); ReflectionHelpers.setField(app, "engine", real)
        }
    }

    private fun until(what: String, done: () -> Boolean) {
        val end = System.currentTimeMillis() + 10_000
        while (!done()) { check(System.currentTimeMillis() < end) { "never: $what" }; Thread.sleep(5); idle() }
    }
    private fun BubbleOff.freed() = built.all { it.unloaded } && app.engine.state.value == EngineHolder.State.NotLoaded

    /** Also when the person leaves the sheet open, or goes Home. */
    @Test fun withTheBubbleOffAShareLoadsTheEngineAndLetsGoOfIt() = bubbleOff { c ->
        app.engine.unload() // the phone is short of memory meanwhile: it loads again
        open.countDown()
        until("said") { texts(c.get()).any { "Sent to Notes" in it } }
        until("freed") { freed() }
    }

    @Test fun sendAgainLoadsTheEngineAgain() = bubbleOff { c ->
        fake.interpretReply = """{"ok":false,"error":"No fields"}"""
        open.countDown()
        until("failed") { "Send again" in texts(c.get()) }
        until("freed") { freed() }
        fake.interpretReply = FakePluginsNative().interpretReply
        val had = built.size
        click(c.get(), "Send again")
        until("said") { texts(c.get()).any { "Sent to Notes" in it } }
        assertEquals(had + 1, built.size)
        assertEquals(1, fake.runs.size)
        until("freed again") { freed() }
    }

    @Test fun aShareCancelledWhileItWaitsIsNotSent() {
        val had = app.history.recent().size
        for (close in listOf<(ActivityController<PluginShareActivity>) -> Unit>({ click(it.get(), "Cancel") }, { it.get().onBackPressed() })) bubbleOff { c ->
            close(c)
            assertTrue(c.get().isFinishing)
            c.pause().stop().destroy()
            open.countDown()
            until("freed") { built.size == 1 && freed() }
            Thread.sleep(100); idle()
            assertTrue(fake.interprets.isEmpty() && fake.runs.isEmpty())
            assertEquals("no History row", had, app.history.recent().size)
        }
    }

    @Test fun aShareClosedWhileItIsSentIsSent() = bubbleOff { c ->
        val had = app.history.recent().size
        val sending = CountDownLatch(1); val go = CountDownLatch(1)
        Plugins.native = object : PluginsNative by fake {
            override fun run(pluginJson: String, text: String, raw: String, app: String, nowMs: Long, fields: String, send: String): String {
                sending.countDown(); go.await(5, TimeUnit.SECONDS)
                return fake.run(pluginJson, text, raw, app, nowMs, fields, send)
            }
        }
        open.countDown()
        until("sending") { sending.count == 0L }
        assertTrue("${texts(c.get())}", "Reading fields…" in texts(c.get()))
        assertFalse("nothing to cancel any more", "Cancel" in texts(c.get()))
        c.get().finish(); c.pause().stop().destroy()
        idle()
        assertFalse("still in use", built.single().unloaded)
        go.countDown()
        until("freed") { freed() }
        assertEquals(1, fake.runs.size)
        assertEquals(had + 1, app.history.recent().size)
    }

    @Test fun aShareDoesNotFreeTheEngineUnderADictation() = bubbleOff { c ->
        app.dictationBusy.value = true // from the side button
        open.countDown()
        until("said") { texts(c.get()).any { "Sent to Notes" in it } }
        c.pause().stop().destroy()
        idle()
        assertFalse(built.single().unloaded)
    }

    /** Dark mode by schedule, the text size, the language: each would build the sheet anew, which offers the share again. */
    @Test fun aSettingOfThePhoneThatChangesWhileAShareWaitsKeepsTheSheet() = bubbleOff { c ->
        val a = c.get()
        c.configurationChange(changed(a))
        assertTrue("the same sheet", a === c.get())
        assertTrue("Getting ready…" in texts(a))
        open.countDown()
        until("said") { texts(a).any { "Sent to Notes" in it } }
        assertEquals(1, fake.runs.size)
    }

    private fun changed(a: android.app.Activity) = android.content.res.Configuration(a.resources.configuration).apply {
        uiMode = (uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK.inv()) or android.content.res.Configuration.UI_MODE_NIGHT_YES
        fontScale = 1.5f
        densityDpi = 560
        setLocale(java.util.Locale.forLanguageTag("he"))
    }

    @Test fun aPlainPluginDoesNotWaitForTheEngine() {
        fake.rows = all
        open(share("hi")).also { tap(it, "Summary card") }
        assertTrue(waited.isEmpty())
    }

    @Test fun aRotationAfterASendKeepsTheResultAndSendsNothingAgain() {
        fake.rows = all
        fake.reply = """{"outcome":"popup","text":"Three points."}"""
        val c = Robolectric.buildActivity(PluginShareActivity::class.java, share("article")).setup()
        tap(c.get(), "Summary card")
        val turned = android.content.res.Configuration(c.get().resources.configuration).apply { orientation = android.content.res.Configuration.ORIENTATION_LANDSCAPE }
        val a = c.configurationChange(turned).get()
        assertTrue("the same sheet", a === c.get())
        assertTrue("Three points." in texts(a))
        assertEquals(1, fake.runs.size)
    }

    @Test fun aFastDoubleTapOpensOnePrivacySheet() {
        fake.rows = all
        val a = open(share("hi"))
        UiTestKit.rowsTitled(a, "Notes").last().performClick()
        val first = ShadowDialog.getLatestDialog()
        UiTestKit.rowsTitled(a, "Notes").last().performClick(); idle()
        assertTrue(first === ShadowDialog.getLatestDialog())
    }

    @Test fun aDirectShareOpensWithItsPluginPickedAndWaitsForATap() {
        fake.rows = all
        val a = open(share("hello", PluginShortcuts.PREFIX + "va_c3"))
        assertTrue("any app can send a shortcut id: nothing runs untapped", fake.runs.isEmpty())
        assertFalse("only the picked one", "Notes" in texts(a))
        click(a, "Send to Summary card")
        assertEquals("hello", fake.runs.single()[1])
    }

    @Test fun aStaleDirectShareFallsBackToTheChooser() {
        fake.rows = all
        val a = open(share("hello", PluginShortcuts.PREFIX + "va_deleted"))
        assertTrue(texts(a).containsAll(listOf("Notes", "Home lights", "Summary card")))
        assertTrue(fake.runs.isEmpty())
    }

    @Test fun tooLongSaysSoAndCanSendTheFirst10000() {
        fake.rows = all
        fake.reply = """{"outcome":"popup","text":"ok"}"""
        val a = open(share("y".repeat(12_345)))
        assertTrue(texts(a).toString(), PluginShareActivity.TOO_LONG in texts(a))
        assertTrue(texts(a).any { "12,345" in it })
        click(a, PluginShareActivity.SEND_FIRST)
        tap(a, "Summary card")
        assertEquals(PluginShareActivity.MAX, (fake.runs.single()[1] as String).length)
    }

    @Test fun nothingSaysSo() {
        fake.rows = all
        assertTrue(PluginShareActivity.NOTHING in texts(open(share("   "))))
    }

    // D183: apps whose selection menu has Share but no "Murmur" (e.g. a Compose app with its own menu).
    @Test fun aShareOffersReadAloudFirstEvenWithNoPlugin() {
        fake.rows = all
        val t = texts(open(share("Some shared words.")))
        assertTrue(t.toString(), PluginShareActivity.SHARED in t)
        assertTrue("Read aloud before the plugins", t.indexOf(PluginShareActivity.READ_ALOUD) in 0 until t.indexOf("Notes"))
        fake.rows = listOf(paste)
        val a = open(share("Read me, please."))
        tap(a, PluginShareActivity.READ_ALOUD)
        val started = generateSequence { shadowOf(ctx).nextStartedService }.toList()
        assertEquals("Read me, please.", started.last().getStringExtra(dev.murmur.service.MurmurService.EXTRA_TEXT))
        assertTrue(a.isFinishing)
        // A direct share is for its plugin alone.
        fake.rows = all
        assertFalse(PluginShareActivity.READ_ALOUD in texts(open(share("hi", PluginShortcuts.PREFIX + "va_n1"))))
        // The share sheet lists it as "Murmur", not as a plugin.
        val found = ctx.packageManager.queryIntentActivities(Intent(Intent.ACTION_SEND).setType("text/plain"), 0)
        assertEquals("Murmur", found.single { it.activityInfo.packageName == ctx.packageName }.loadLabel(ctx.packageManager).toString())
    }

    @Test fun touchTargets() {
        fake.rows = all
        UiTestKit.assertTouchTargets(open(share("hi")), "share chooser")
    }

    // ---- screenshots ----

    private val outDir = File("build/reports/screens/share").apply { mkdirs() }

    private fun shot(a: android.app.Activity, name: String) = UiTestKit.draw(a.window.decorView, "share", name)

    /** A list taller than the screen scrolls: the title and the buttons stay on it. */
    @Test fun aLongListKeepsTheButtonsOnTheScreen() {
        RuntimeEnvironment.setQualifiers("w360dp-h640dp-xxhdpi")
        RuntimeEnvironment.setFontScale(2f)
        try {
            fake.rows = all
            val a = open(share("hi")); idle()
            val root = a.window.decorView
            val cancel = walk(root).first { it is Button && it.text == "Cancel" }
            val at = IntArray(2).also(cancel::getLocationInWindow)
            assertTrue("${at[1]} + ${cancel.height} of ${root.height}", cancel.height >= a.dp(48) && at[1] + cancel.height <= root.height)
            assertTrue("it scrolls", walk(root).filterIsInstance<android.widget.ScrollView>().single().canScrollVertically(1))
        } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun drawTheSheetStates() {
        fake.rows = all
        app.settings.acceptPluginHost("hooks.example.com")
        val text = "Meeting moved to Thursday 10:00. Bring the draft budget and the venue options.\nAlso: book the room for two hours."
        shot(open(share(text)), "01-chooser")
        shot(open(share(text, PluginShortcuts.PREFIX + "va_n1")), "02-direct-share")
        shot(open(share("z".repeat(12_345))), "03-too-long")
        open(share(text)).also { tap(it, "Notes"); shot(it, "04-sent") }
        fake.reply = """{"outcome":"popup","text":"When: Thursday 10:00\nBring: draft budget, venue options\nRoom: two hours"}"""
        open(share(text)).also { tap(it, "Summary card"); shot(it, "05-card") }
        fake.reply = """{"outcome":"failed","message":"Webhook failed: could not connect"}"""
        open(share(text)).also { tap(it, "Notes"); shot(it, "06-failed") }
        fake.rows = listOf(paste)
        shot(open(share(text)), "07-share-no-plugins")
        shot(open(share("  ")), "08-nothing")
        fake.rows = all
        shot(open(select(text)), "09-selection")
        fake.rows = listOf(paste)
        shot(open(select(text)), "10-selection-no-plugins")
        // Dark mode, a larger text and another language while the sheet is open: before, after, and its next state.
        fake.rows = all
        fake.reply = """{"outcome":"popup","text":"When: Thursday 10:00\nBring: draft budget, venue options\nRoom: two hours"}"""
        val c = Robolectric.buildActivity(PluginShareActivity::class.java, share(text)).setup()
        c.configurationChange(changed(c.get()))
        shot(c.get(), "11-chooser-after-a-change")
        tap(c.get(), "Summary card"); shot(c.get(), "12-card-after-a-change")
        assertTrue(File(outDir, "01-chooser.png").length() > 0)
    }
}
