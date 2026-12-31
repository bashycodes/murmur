package dev.murmur.ui

import android.widget.Button
import com.sun.net.httpserver.HttpServer
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.BackupIo
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.PluginOutcome
import dev.murmur.data.PluginSend
import dev.murmur.data.Plugins
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.net.InetSocketAddress
import java.util.concurrent.CopyOnWriteArrayList

/** D256: a webhook's key header: typed in the editor, kept apart from the plugin, sent to its own address only. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PluginKeyUiTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val key = "sk-LEAKCHECK-hook-9876"
    private val five = """{"captureId":"{{id}}","text":"{{text}}","capturedAt":"{{time}}","timezone":"{{timezone}}","source":"{{source}}"}"""
    private val hook = FakePluginsNative.SAMPLE[0].copy(url = "https://hooks.example.com/in", keyHeader = "X-Api-Key", body = five,
        json = """{"id":"va_k3m9","steps":[{"key_header":"X-Api-Key"}]}""")
    private val id = Plugins.keyId(hook.id)

    @Before fun setUp() {
        FakeAndroidKeystore.install()
        Plugins.native = fake
        fake.rows = listOf(hook)
        app.settings.acceptPluginHost("hooks.example.com")
    }

    @After fun tearDown() { Plugins.native = before; FakeAndroidKeystore.remove() }

    private fun editor() =
        Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, hook.id)).setup().get()

    private fun save(a: PluginEditorActivity) {
        walk(a.window.decorView).first { it is Button && it.text == "Save" && it.isShown }.performClick(); idle()
    }

    @Test fun theKeyIsSavedForItsAddressAndShownMaskedOnly() {
        val a = editor()
        assertEquals("X-Api-Key", a.keyHeader!!.text)
        assertEquals("Paste key", a.key!!.edit.hint.toString())
        a.key!!.text = " $key "
        save(a)
        assertEquals("X-Api-Key", fake.edits.last().getString("key_header"))
        assertEquals(five, fake.edits.last().getString("body"))
        assertEquals("checked by Rust, which doesn't save it", key, fake.edits.last().getString("key"))
        assertEquals("saved", app.settings.voiceActions)
        assertEquals(key to hook.url, app.cloudKeys.saved(id)!!.let { it.key to it.address })
        assertEquals("", a.key!!.text)
        assertEquals(PluginEditorActivity.KEY_SAVED, a.key!!.edit.hint.toString())
        assertFalse("not even its end", "9876" in (texts(a) + UiTestKit.a11yStrings(a)).toString() + a.key!!.edit.hint)
        assertFalse("its fields are open", PluginEditorActivity.ADD_KEY in texts(a))
        UiTestKit.shot(a, "webhook-key", "editor-key-saved.png")

        a.url!!.text = "https://hooks.example.com/other"
        assertEquals("another address has no key", "Paste key", a.key!!.edit.hint.toString())

        val clear = walk(a.window.decorView).first { it.contentDescription == "Clear key" }
        a.key!!.text = "typed"
        clear.performClick()
        assertEquals("only what was typed", "" to true, a.key!!.text to app.cloudKeys.has(id))
        clear.performClick()
        assertFalse(app.cloudKeys.has(id))
    }

    @Test fun aKeyNeedsAHeaderNameAndGoesWithIt() {
        app.cloudKeys.set(id, key, hook.url)
        val a = editor()
        a.keyHeader!!.text = ""
        a.key!!.text = "another"
        save(a)
        assertEquals("nothing saved", 0, fake.edits.size)
        assertEquals("Name the header the key goes in", a.keyHeader!!.error.text.toString())
        a.key!!.text = ""
        fake.rows = listOf(hook.copy(keyHeader = ""))
        save(a)
        assertEquals("", fake.edits.last().getString("key_header"))
        assertFalse("the key goes with its header", app.cloudKeys.has(id))
    }

    @Test fun whatIsSentFollowsTheBody() {
        fake.rows = listOf(hook.copy(body = ""))
        val a = editor()
        assertTrue("What is sent: the cleaned text, the raw transcript, the app's name and the time." in texts(a))
        a.body!!.text = five
        assertTrue("What is sent: the Body, filled in." in texts(a))
    }

    @Test fun aBadKeyIsSaidAtTheKey() {
        fake.saveError = "the key must be one line of plain letters, digits and signs"
        val a = editor()
        a.key!!.text = key
        save(a)
        assertTrue(a.key!!.error.text.toString(), a.key!!.error.text.startsWith("The key must be"))
        assertFalse(app.cloudKeys.has(id))
    }

    private fun newHook() = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(ctx, "webhook")).setup().visible().get()

    @Test fun aNewWebAddressTakesAKeyWithoutOpeningMore() {
        fake.rows = listOf(hook.copy(body = "", template = "webhook"))
        val a = newHook()
        assertFalse(a.more.expanded)
        assertFalse("Header name" in texts(a))
        a.url!!.text = hook.url
        walk(a.window.decorView).first { it is Button && it.text == PluginEditorActivity.ADD_KEY }.performClick(); idle()
        a.key!!.text = key
        save(a)
        assertEquals("nothing saved without a header name", 0, fake.edits.size)
        assertEquals("Name the header the key goes in", a.keyHeader!!.error.text.toString())
        assertTrue(a.keyHeader!!.edit.isFocused && a.keyHeader!!.edit.isShown)
        a.keyHeader!!.text = "X-Api-Key"
        save(a)
        assertEquals("X-Api-Key", fake.edits.single().getString("key_header"))
        assertEquals(key to hook.url, app.cloudKeys.saved(id)!!.let { it.key to it.address })
        assertFalse(a.more.expanded)
    }

    @Test fun aRefusedFieldUnderMoreOpensMore() {
        fake.saveError = "body template isn't valid JSON (placeholders go inside quotes)"
        val a = newHook()
        a.url!!.text = hook.url
        assertFalse(a.body!!.edit.isShown)
        save(a)
        assertTrue(a.more.expanded)
        assertTrue(a.body!!.edit.isShown && a.body!!.edit.isFocused)
    }

    @Test fun anAiTextThatIsTooLongIsSaidAtItsField() {
        fake.saveError = "the AI step's text is longer than 2000 characters"
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(ctx, "system_calendar")).setup().visible().get()
        assertFalse(a.aiPrompt.edit.isShown)
        save(a)
        assertTrue(a.more.expanded)
        assertTrue(a.aiPrompt.edit.isShown && a.aiPrompt.edit.isFocused)
        assertEquals("The AI step's text is longer than 2000 characters", a.aiPrompt.error.text.toString())
        a.aiPrompt.text = "A calendar event."
        assertFalse(a.aiPrompt.error.isShown)
    }

    @Test fun theListSaysWhichPluginNeedsItsKey() {
        // A thread of its own opens the keys: each is a decryption.
        fun list() = Robolectric.buildActivity(PluginsActivity::class.java).setup().get().also {
            Thread.getAllStackTraces().keys.filter { t -> t.name == "plugin-keys" }.forEach { t -> t.join(10_000) }
            idle()
        }
        val readers = CopyOnWriteArrayList<String>()
        val prefs = dev.murmur.data.PrefsKeyValue(ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE))
        val spied = object : dev.murmur.data.KeyValue by prefs {
            override fun getString(k: String): String? { readers += Thread.currentThread().name; return prefs.getString(k) }
        }
        org.robolectric.util.ReflectionHelpers.setField(app, "cloudKeys",
            dev.murmur.data.CloudKeyStore(spied) { dev.murmur.data.SecretVault(dev.murmur.data.SecretVault.cloudAlias(it)) })
        assertTrue(PluginsActivity.NEEDS_KEY in texts(list()))
        assertEquals(listOf("plugin-keys"), readers.toList())
        app.cloudKeys.set(id, key, hook.url)
        assertFalse(PluginsActivity.NEEDS_KEY in texts(list()))
        app.cloudKeys.set(id, key, "https://hooks.example.com/other")
        assertTrue("another address's key is none", PluginsActivity.NEEDS_KEY in texts(list()))
    }

    @Test fun aTypedKeyOutlivesARotationAndIsNotInTheSavedState() {
        val c = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, hook.id)).setup().visible()
        c.get().key!!.text = key
        val state = android.os.Bundle().also { c.saveInstanceState(it) }
        val parcel = android.os.Parcel.obtain()
        state.writeToParcel(parcel, 0)
        val bytes = parcel.marshall(); parcel.recycle()
        for (cs in listOf(Charsets.UTF_8, Charsets.UTF_16LE)) assertFalse(key in String(bytes, cs))
        c.recreate()
        assertEquals(key, c.get().key!!.text)
    }

    /** A new process counts view ids from the start again, so a saved state can name another field. */
    @Test fun noOtherFieldsTextComesBackAsTheKey() {
        val next = org.robolectric.util.ReflectionHelpers.getStaticField<java.util.concurrent.atomic.AtomicInteger>(android.view.View::class.java, "sNextGeneratedId")
        next.set(5_000)
        fun page() = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, hook.id))
        val old = page().setup().visible()
        val state = android.os.Bundle().also { old.saveInstanceState(it) }
        val (nameId, keyId) = old.get().name.edit.id to old.get().key!!.edit.id
        old.pause().stop().destroy()
        next.set(5_000 + nameId - keyId)
        val a = page().setup(state).visible().get()
        assertEquals("the ids clash", nameId, a.key!!.edit.id)
        assertEquals("", a.key!!.text)
        assertEquals(hook.name, a.name.text)
    }

    /** The bubble's wheel, the tile and the share sheet start it by its id; each send gets the key next to the plugin. */
    @Test fun theSavedPluginStillRunsFromTheWheelTheTileAndTheShareSheet() {
        app.cloudKeys.set(id, key, hook.url)
        save(editor())
        val wheel = app.settings.load().carousel.wheel(Plugins.rows(app.settings.voiceActions).getOrThrow().filter { it.offered }.map { it.id })
        assertTrue(wheel.toString(), dev.murmur.data.Carousel.plugin(hook.id) in wheel)
        assertEquals(hook.id, PluginTileService.look(Plugins.rows("").getOrThrow(), null, emptyMap(), busy = false, recording = false).plugin)
        val io = PluginShareActivity.io
        PluginShareActivity.io = { it() }
        try {
            val share = android.content.Intent(ctx, PluginShareActivity::class.java).setAction(android.content.Intent.ACTION_SEND).setType("text/plain").putExtra(android.content.Intent.EXTRA_TEXT, "Two maps, one tent.")
            val s = Robolectric.buildActivity(PluginShareActivity::class.java, share).setup().get()
            UiTestKit.rowsTitled(s, hook.name).last().performClick(); idle()
            val run = fake.runs.single()
            assertEquals(hook.json to "Two maps, one tent.", run[0] to run[1])
            assertEquals(key to hook.url, JSONObject(run.last() as String).let { it.getString("key") to it.getString("key_address") })
        } finally { PluginShareActivity.io = io }
    }

    /** The plugins as [json] says: "imported" has [now], anything else [hook]. */
    private fun importing(vararg now: dev.murmur.data.PluginRow) {
        val after = FakePluginsNative(now.toList())
        Plugins.native = object : dev.murmur.data.PluginsNative by fake {
            override fun summary(actionsJson: String) = (if (actionsJson == "imported") after else fake).summary(actionsJson)
        }
        app.settings.voiceActions = "before"
        app.cloudKeys.set(id, key, hook.url)
        fake.preview = JSONObject().put("ok", true).put("rows", JSONArray().put(
            fake.item(hook).put("match", "new").put("existing_id", "").put("existing_name", "").put("choice", "add").put("choices", JSONArray().put("add").put("skip")),
        )).toString()
        val uri = android.net.Uri.parse("content://files.example/murmur-plugins.json")
        org.robolectric.Shadows.shadowOf(ctx.contentResolver).registerInputStream(uri, "{}".byteInputStream())
        val a = Robolectric.buildActivity(PluginImportActivity::class.java, PluginImportActivity.open(ctx, uri)).setup().get()
        repeat(300) { idle(); if ("Import" in texts(a)) return@repeat; Thread.sleep(10) }
        walk(a.window.decorView).first { it is Button && it.text == "Import" }.performClick(); idle()
    }

    @Test fun anImportNamesThePluginsThatNeedAKey() {
        importing(hook.copy(url = "https://hooks.example.com/moved", enabled = false))
        assertEquals("Imported 2 plugins. Add the key for Add a task.", org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
        assertTrue("its plugin still sends one", app.cloudKeys.has(id))
    }

    @Test fun anImportThatDropsAPluginOrItsHeaderDeletesItsKey() {
        importing(hook.copy(keyHeader = ""))
        assertFalse(app.cloudKeys.has(id))
        importing()
        assertFalse(app.cloudKeys.has(id))
        assertEquals("Imported 2 plugins", org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
    }

    @Test fun anHttpAddressIsRefusedAtTheUrl() {
        fake.saveError = "a key needs an https:// address"
        val a = editor()
        a.key!!.text = key
        save(a)
        assertEquals("A key needs an https:// address", a.url!!.error.text.toString())
        assertFalse(app.cloudKeys.has(id))
    }

    @Test fun theKeyIsAskedForAfterARestoreAndIsInNoFileOrLog() {
        app.settings.voiceActions = hook.json
        fake.rows = listOf(hook.copy(enabled = false))
        assertTrue("an off one too", "Add a task key" in BackupIo(app).allMissingKeys())
        app.cloudKeys.set(id, key, hook.url)
        assertFalse("Add a task key" in BackupIo(app).allMissingKeys())
        assertFalse(key in BackupIo(app).export())
        app.dev.debugLog = true
        app.debugLog.event("webhook", "said $key back")
        // Written on its own thread.
        fun read() = ctx.filesDir.walk().filter { it.isFile }.joinToString("\n") { it.readText() }
        val end = System.currentTimeMillis() + 10_000
        while ("said " !in read() && System.currentTimeMillis() < end) Thread.sleep(20)
        val log = read()
        assertTrue("the line is there", "said " in log)
        assertFalse(key in log)
    }

    @Test fun aSendCarriesTheKeyWithItsAddressAndTheSameIdAgain() {
        app.cloudKeys.set(id, key, hook.url)
        val s = PluginSend(hook.json, "Notes", "a", "a", "", 1L)
        Plugins.run(s); Plugins.run(s)
        val (one, two) = fake.runs.map { JSONObject(it.last() as String) }
        assertEquals(one.toString(), two.toString())
        assertEquals(4, java.util.UUID.fromString(one.getString("id")).version())
        assertEquals(java.util.TimeZone.getDefault().id, one.getString("timezone"))
        assertEquals(key to hook.url, one.getString("key") to one.getString("key_address"))
        assertFalse("nor in what is kept for Send again", key in s.toString())
        Plugins.run(s.copy(json = "{\"id\":\"va_k3m9\"}"))
        assertFalse("no header, no key", JSONObject(fake.runs.last().last() as String).has("key"))
    }

    /** On the real library: every template and every saved output, opened and saved as it is, turned or not, is stored byte for byte as before. */
    @Test fun theRealLibraryStoresTheSameAfterOpenAndSave() {
        assumeTrue("host murmur-ffi not built", System.getProperty("murmur.jniReal") == "1")
        Plugins.native = before
        val s = app.settings
        s.voiceActions = ""
        for (t in Plugins.TEMPLATES) s.voiceActions = Plugins.save(s.voiceActions, Plugins.fromTemplate(t).put("url", hook.url)).getOrThrow().first
        assertEquals("a template opens with More closed", emptyList<String>(), Plugins.rows(s.voiceActions).getOrThrow().filter(Plugins::expert).map { it.name })

        // A webhook with a body and a key, and what the form doesn't show or know: a stored "ask" of a paste, a newer build's entries (what to do on a failure), hints of two lines.
        fun plugin(id: String, step: JSONObject, ai: JSONObject? = null) = JSONObject().put("id", id).put("name", "Saved $id").put("enabled", id != "va_off").put("use_when", "I ask for $id")
            .put("runs_on", "selection").put("icon", "send").put("confirm", true).put("trigger", JSONObject().put("kind", "hold").put("chord", "Ctrl+Alt+N")).put("entry", JSONArray().put(if (ai == null) "s" else "ai"))
            .put("layout", JSONObject().put("s", JSONObject().put("x", 12))).put("steps", JSONArray().apply { ai?.let(::put); put(step) }).put("on_failure", JSONObject().put("kind", "keep"))
        fun step(kind: String) = JSONObject().put("id", "s").put("kind", kind).put("next", JSONArray()).put("on_failure", "ask_again")
        val ai = JSONObject().put("id", "ai").put("kind", "interpret").put("prompt", "A note: one line,\nthen the rest.").put("next", JSONArray().put("s"))
            .put("fields", JSONArray().put(JSONObject().put("name", "title, short").put("hint", "one line\nno full stop").put("later", 3)).put(JSONObject().put("name", "to").put("contact", true)))
        val web = step("webhook").put("url", hook.url).put("body", "$five \n").put("key_header", "X-Api-Key")
        val file = JSONObject(s.voiceActions)
        file.getJSONArray("items").apply {
            put(plugin("va_notes", web)); put(plugin("va_off", JSONObject(web.toString()), ai)); put(plugin("va_paste", step("paste"))); put(plugin("va_card", step("popup"), JSONObject(ai.toString())))
            put(plugin("va_task", step("tasker"))); put(plugin("va_timer", step("system").put("action", "timer").put("skip_ui", true)))
        }
        // As the library writes it.
        s.voiceActions = Plugins.save(file.toString(), Plugins.enable("va_notes", true)).getOrThrow().first
        app.cloudKeys.set(Plugins.keyId("va_notes"), key, hook.url)
        val stored = s.voiceActions
        for (kept in listOf("on_failure", "ask_again", "keep", "later", "{{timezone}}", "{{source}}", "{{id}}", "key_header", "Ctrl+Alt+N")) assertTrue(kept, kept in stored)
        val rows = Plugins.rows(stored).getOrThrow()
        assertEquals(Plugins.TEMPLATES.size + 6, rows.size)
        for (r in rows) for (turned in listOf(false, true)) {
            val c = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, r.id)).setup().visible()
            if (turned) c.recreate()
            save(c.get())
            assertEquals("${r.name}: ${c.get().name.error.text}", stored, s.voiceActions)
            c.pause().stop().destroy()
        }
        assertEquals("its key stays usable", key to hook.url, app.cloudKeys.saved(Plugins.keyId("va_notes"))!!.let { it.key to it.address })
        assertFalse("and in no file", key in Plugins.exportFile(stored).getOrThrow() + stored)
        assertTrue("saved for real", (Plugins.save(stored, Plugins.enable("va_notes", false)).getOrThrow().first) != stored)
    }

    /** On the real library (tools/host_cloud): what a local server gets, and the sends that never start. */
    @Test fun theRealLibrarySendsTheFiveFieldsAndNothingWithoutTheKey() {
        assumeTrue("host murmur-ffi not built", System.getProperty("murmur.jniReal") == "1")
        Plugins.native = before
        val got = CopyOnWriteArrayList<Pair<String, String?>>()
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/in") { x ->
            got += x.requestBody.readBytes().toString(Charsets.UTF_8) to x.requestHeaders.getFirst("X-Api-Key")
            x.sendResponseHeaders(200, -1); x.close()
        }
        server.start()
        try {
            val local = "http://127.0.0.1:${server.address.port}/in"
            fun plugin(url: String, header: String?) = JSONObject().put("id", hook.id).put("name", "Notes").put("enabled", true)
                .put("trigger", JSONObject().put("kind", "hold")).put("entry", JSONArray().put("s"))
                .put("steps", JSONArray().put(JSONObject().put("id", "s").put("kind", "webhook").put("url", url).put("body", five).apply { header?.let { put("key_header", it) } })).toString()
            val text = "לקנות \"חלב\"\nand bread"
            val s = PluginSend(plugin(local, null), "Notes", text, text, "", 1_793_096_130_123L)
            assertEquals(PluginOutcome.Sent("Sent to Notes"), Plugins.run(s))
            val v = JSONObject(got.single().first)
            assertEquals(setOf("captureId", "text", "capturedAt", "timezone", "source"), v.keys().asSequence().toSet())
            assertEquals(listOf(s.id, text, "2026-10-27T10:15:30.123Z", s.timezone, "android"), listOf("captureId", "text", "capturedAt", "timezone", "source").map(v::getString))
            assertEquals(null, got.single().second)

            app.cloudKeys.set(id, key, local)
            val http = Plugins.run(s.copy(json = plugin(local, "X-Api-Key"))) as PluginOutcome.Failed
            assertTrue(http.message, "https://" in http.message)
            val other = Plugins.run(s.copy(json = plugin(hook.url, "X-Api-Key")))
            assertEquals("the key is another address's", PluginOutcome.Failed("Add the key for Notes"), other)
            assertEquals(1, got.size)
        } finally { server.stop(0) }
    }
}
