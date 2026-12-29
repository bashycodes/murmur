package dev.murmur.ui

import android.widget.Button
import com.sun.net.httpserver.HttpServer
import dev.murmur.MurmurApp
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
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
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
        assertTrue(a.key!!.edit.hint.toString(), a.key!!.edit.hint.endsWith("9876 saved"))
        assertFalse(key in texts(a).toString() + a.key!!.edit.hint)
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

    @Test fun theResetDeletesPluginKeysToo() {
        app.cloudKeys.set(id, key, hook.url)
        app.settings.voiceActions = hook.json
        val a = Robolectric.buildActivity(DeveloperActivity::class.java).setup().get()
        DeveloperActivity::class.java.getDeclaredMethod("onResetDefaults").apply { isAccessible = true }.invoke(a)
        assertFalse(app.cloudKeys.has(id))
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

    /** On the real library (tools/host_native): what a local server gets, and the sends that never start. */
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
