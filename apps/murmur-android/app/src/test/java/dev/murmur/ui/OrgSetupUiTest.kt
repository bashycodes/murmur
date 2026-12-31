package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.app.UiModeManager
import android.content.Context
import android.os.Bundle
import android.os.Parcel
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.admin.OrgNative
import dev.murmur.admin.OrgSetup
import dev.murmur.admin.OrgSetup.Step
import dev.murmur.core.AsrEngine
import dev.murmur.core.CustomModels
import dev.murmur.data.AppTheme
import dev.murmur.data.CloudKeyStore
import dev.murmur.data.CloudPage
import dev.murmur.data.DevSettingsForm
import dev.murmur.data.DevStore
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.FakeCustomAddress
import dev.murmur.data.FirstRun
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.HistoryRow
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.data.Retention
import dev.murmur.data.SettingsStore
import dev.murmur.data.SpeechEngines
import dev.murmur.server.LibraryFailure
import dev.murmur.server.LibraryFile
import dev.murmur.server.LibraryModel
import dev.murmur.server.LibraryTransport
import dev.murmur.server.ListResult
import dev.murmur.server.ModelKind
import dev.murmur.server.ServerCatalog
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerSlots
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowAlertDialog
import java.io.File
import java.io.RandomAccessFile
import java.util.concurrent.CopyOnWriteArrayList

/**
 * "Set up with my organization" (D225) on the page, with a scripted native library and server: what
 * the app does with the answers. The decisions behind them are tested where they are made
 * (murmur-remote, `crates/murmur-ffi/tests/admin.rs`); OrgSetupHostTest runs both against a real server.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class OrgSetupUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private val address = "https://murmur.example.com"
    private val aiKey = "sk-typed-0123456789abcdef"

    /** The native library's answers. */
    private inner class Native {
        val asked = CopyOnWriteArrayList<JSONObject>()
        var setup = JSONObject("""{"name":"Example Org","languages":["he"],"cleanup_level":"high","engines":{"cleanup":"own_ai"},"ai":{"chat_model":"example-chat"},"speech_model_source":{"library":"synthetic"}}""")
        var aiUrl: String? = "https://ai.example.com/v1"
        /** The host whose setup was applied. */
        var applied: String? = null
        var pending = false
        /** `do` → the failure of its next call. */
        val failOnce = HashMap<String, Pair<String, String>>()
        /** An AI server at a public address without encryption: asked about until the yes to it, or while it isn't the app's own. */
        var publicAi: String? = null
        /** The library's Hebrew models, listed for this phone when the setup puts Hebrew on it (D242). */
        var hebrew = emptyList<JSONObject>()
        /** The library's language-ID model. */
        var lid = emptyList<JSONObject>()
        /** What the AI server's test says. */
        var aiNote = ""

        fun did(what: String) = asked.filter { it.getString("do") == what }

        fun call(request: String): String {
            val r = JSONObject(request)
            asked += r
            failOnce.remove(r.getString("do"))?.let { (code, message) -> return JSONObject().put("ok", false).put("code", code).put("message", message).toString() }
            val ai = publicAi
            if (r.getString("do") == "connect" && ai != null && r.getJSONObject("form").getString("ai_plain_ok") != ai && r.getString("saved_ai") != ai)
                return JSONObject().put("ok", false).put("code", "ai_plaintext").put("message", ai).toString()
            val server = r.optJSONObject("server")
            val v = when (r.getString("do")) {
                "split" -> r.getString("address").let { a ->
                    val port = a.substringAfterLast(':').toIntOrNull()
                    JSONObject().put("host", if (port == null) a else a.substringBeforeLast(':')).put("port", port ?: if (a.startsWith("https")) 443 else 7313)
                }
                "view" -> (applied == server!!.getString("host") && server.getString("token").isNotEmpty()).let { here ->
                    JSONObject().put("address", r.getString("host")).put("applied", here)
                        .put("name", if (applied != null) setup.optString("name") else "").put("model_pending", here && pending)
                }
                "forget" -> { applied = null; pending = false; JSONObject() }
                "connect" -> JSONObject().put("token", TOKEN).put("tls_pin_sha256", JSONObject.NULL)
                    .put("ai_key", r.getJSONObject("form").getString("key").ifEmpty { if (r.getBoolean("ai_key_saved")) "" else r.getJSONObject("saved").getString("token") }
                        .takeIf { it.startsWith("sk-") } ?: JSONObject.NULL)
                    .put("ai_line", "AI server: ai.example.com").put("ai_url", aiUrl ?: JSONObject.NULL)
                "test_ai" -> JSONObject().put("note", aiNote)
                "move_ai" -> r.getJSONObject("custom").put("base_url", r.getString("url"))
                "next" -> JSONObject().put("applies", r.getBoolean("again") || applied != server!!.getString("host")).put("setup", setup)
                    .put("engines", setup.optJSONObject("engines") ?: JSONObject())
                "applied" -> { applied = server!!.getString("host"); pending = setup.has("speech_model_source"); JSONObject() }
                "model" -> if (!pending) JSONObject() else JSONObject()
                    .put("id", setup.getJSONObject("speech_model_source").opt("library") ?: JSONObject.NULL)
                    .put("hebrew", JSONArray(hebrew.map { it.getString("id") })).put("models", JSONArray(listOf(MODEL) + hebrew + lid))
                "installed" -> { pending = false; JSONObject() }
                else -> error("unexpected $request")
            }
            return JSONObject().put("ok", true).put("value", v).toString()
        }
    }

    /** The server's library: [WEIGHTS], after [fail] is used up, which keeps [kept] bytes. */
    private class Library : LibraryTransport {
        @Volatile var fail: LibraryFailure? = null
        @Volatile var kept = 3L
        @Volatile var downloads = 0
        /** The model [fail] is for; null = the next one. */
        @Volatile var failing: String? = null
        /** The page while a file arrives. */
        @Volatile var during: () -> Unit = {}
        val got = CopyOnWriteArrayList<String>()
        override fun list(): ListResult = error("the native library lists it")
        override fun download(modelId: String, file: LibraryFile, dest: File, part: File, onProgress: (Long) -> Unit, cancelled: () -> Boolean): LibraryFailure? {
            downloads++
            got += modelId
            onProgress(file.size / 2)
            during()
            fail?.takeIf { failing in listOf(null, modelId) }?.let { f -> RandomAccessFile(part, "rw").use { it.setLength(kept) }; fail = null; return f }
            // Only its size says that the language-ID model is there.
            if (file.sha256 == HebrewModels.LID.sha256) RandomAccessFile(dest, "rw").use { it.setLength(file.size) } else dest.writeText(WEIGHTS)
            return null
        }
    }

    private val native = Native()
    private val library = Library()
    private val check = LiteLLM.check
    private val linked = OrgNative.linked
    private val call = OrgNative.call
    private val transport = ServerDownloads.transport

    @Before fun setUp() {
        FakeAndroidKeystore.install()
        FakeCustomAddress.install()
        OrgNative.linked = { true }
        OrgNative.call = native::call
        ServerDownloads.transport = { library }
    }

    @After fun tearDown() {
        // Other tests in this JVM use these too, also after a run that hangs here.
        try { waitFor("the run") { !app.org.busy } } finally {
            FakeAndroidKeystore.remove()
            LiteLLM.check = check
            OrgNative.linked = linked
            OrgNative.call = call
            ServerDownloads.transport = transport
        }
    }

    private fun waitFor(what: String, cond: () -> Boolean) {
        val end = System.currentTimeMillis() + 5_000
        while (!cond()) {
            if (System.currentTimeMillis() > end) throw AssertionError("timed out: $what: step=${app.org.step} error=${app.org.error} busy=${app.org.busy}")
            Thread.sleep(5); idle()
        }
        idle()
    }

    private fun open(reset: Boolean = false) = Robolectric.buildActivity(OrgSetupActivity::class.java, OrgSetupActivity.intent(ctx, reset)).setup().visible()

    private fun field(a: Activity, label: String): EditText =
        a.findViewById(walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.toString() == label && it.labelFor != 0 }.labelFor)

    private fun button(a: Activity, text: String) = walk(a.window.decorView).filterIsInstance<Button>().firstOrNull { it.text.toString() == text && visible(it) }
    private fun tap(a: Activity, text: String) { assertNotNull("$text in ${texts(a)}", button(a, text)); button(a, text)!!.performClick(); idle() }

    private fun type(a: Activity, address: String = this.address, key: String = aiKey) {
        field(a, "Server address").setText(address)
        field(a, "Murmur key").setText(key)
        idle()
    }

    /** The thread too: it tells the page only after [dev.murmur.admin.OrgSetup.busy] is false. */
    private fun rested() = waitFor("the step") { !app.org.busy && Thread.getAllStackTraces().keys.none { it.name == "org-setup" } }

    /** Connect, and yes to the question when there is one. */
    private fun connect(a: Activity) { tap(a, "Connect"); if (dialog() != null) answer(AlertDialog.BUTTON_POSITIVE); rested() }

    /** Two fields and the taps up to the end. */
    private fun setUpFully(): Activity = open().get().also { type(it); tap(it, "Connect"); rested(); tap(it, "Download"); rested() }

    private fun dialog() = ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing }
    private fun answer(which: Int) { dialog()!!.getButton(which).performClick(); idle() }

    /** Everything this app has written in its preferences and its log. */
    private fun atRest(): String = File(ctx.dataDir, "shared_prefs").listFiles().orEmpty().joinToString("\n") { it.readText() } +
        ctx.getSharedPreferences(DevStore.FILE, Context.MODE_PRIVATE).all + ctx.filesDir.walk().filter { it.isFile }.joinToString("\n") { it.readText() }

    @Test fun twoFieldsAndTheModelAndItIsReady() {
        app.dev.debugLog = true
        val a = open().get()
        assertEquals("", field(a, "Server address").text.toString())
        UiTestKit.assertTouchTargets(a, "org-setup")
        type(a)
        tap(a, "Connect"); rested()
        // Steps 1 and 2 are done; the model asks first, with its size and that it can use mobile data (D41).
        assertEquals(Step.MODEL, app.org.step)
        assertTrue(texts(a).toString(), texts(a).any { it.endsWith("from your Murmur server.\n$MOBILE") })
        assertEquals("nothing is fetched before the tap", 0, library.downloads)
        assertEquals("the key field is empty again", "", field(a, "Murmur key").text.toString())
        val d = app.dev.load()
        assertEquals(listOf(address, 443, TOKEN), listOf(d.host, d.port, d.token))
        assertEquals("https://ai.example.com/v1" to "example-chat", d.cloud.customCleanup.run { baseUrl to model })
        assertTrue("the typed key is for this address", d.cloud.customCleanup.consentOk)
        assertEquals(aiKey, app.cloudKeys.get(LiteLLM.ID))
        assertEquals(Engine.OWN_AI, d.functions[Fn.CLEANUP])
        assertEquals("he", app.settings.load().language)
        tap(a, "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertEquals("ggml-x.bin", File(app.settings.modelPath!!).name.removePrefix("synthetic-"))
        assertEquals(AsrEngine.WHISPER, app.settings.load().asrEngine)
        assertTrue(app.engine.phoneSpeechReady())
        assertEquals(3, texts(a).count { it == "Done" })
        assertFalse(native.pending)
        // Neither key is anywhere in the clear.
        for (secret in listOf(aiKey, TOKEN)) assertFalse(secret in atRest())
        tap(a, "Finish")
        assertTrue(a.isFinishing)
    }

    /** D251: saved, and in effect at once as after a change in Settings. */
    @Test fun thePhonesOwnSettingsApplyAtOnce() {
        native.setup.remove("speech_model_source")
        native.setup.put("android", JSONObject("""{"bubble_size":125,"shrink_to_dot":false,"theme":"light","keep_both_languages":true,"max_dictation_minutes":9,"keep_recordings":5}"""))
            .put("openrouter", JSONObject("""{"cleanup_model":"example/chat"}"""))
        val ids = (1L..6L).map { at -> app.history.add(HistoryRow(0, at, "com.example.notes", "FORMATTED", "note", "Note.", true, 1_000), Retention.KEEP)!! }
        for (id in ids) app.history.recordAudio(id, ShortArray(1_600), keep = 20)
        assertEquals(ids.toSet(), app.history.withAudio(ids))
        val a = open().get()
        type(a); tap(a, "Connect")
        // Nothing else is set up here, but recordings may go: a question first, and No deletes none.
        assertTrue("recordings" in shadowOf(dialog()).message.toString())
        answer(AlertDialog.BUTTON_NEGATIVE)
        assertTrue(native.did("connect").isEmpty())
        assertEquals(ids.toSet(), app.history.withAudio(ids))
        connect(a)
        assertEquals(Step.DONE, app.org.step)
        val s = SettingsStore(ctx).load()
        assertEquals(listOf(1.25f, false, AppTheme.LIGHT, true, 9, 5), listOf(s.bubbleScale, s.shrinkToDot, s.theme, s.keepBothLanguages, s.capMinutes, s.retryAudioKeep))
        assertEquals("the running bubble sees it", 1.25f to false, app.settings.bubbleScale.value to app.settings.shrinkToDot.value)
        assertEquals("open screens follow", UiModeManager.MODE_NIGHT_NO, shadowOf(ctx.getSystemService(UiModeManager::class.java)).applicationNightMode)
        waitFor("the recordings over the number") { app.history.withAudio(ids) == ids.takeLast(5).toSet() }
        val c = app.dev.load().cloud.cleanup
        assertEquals("example/chat" to false, c.model to c.consentOk)
    }

    /** Reset to defaults took the setup's settings away: the same server gives them again, though nothing here is left to replace. */
    @Test fun afterResetToDefaultsTheSameServerIsSetUpAgain() {
        native.setup.remove("speech_model_source")
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals(Step.DONE, app.org.step)
        val d = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, dev.murmur.data.SettingsPages.Page.ABOUT)).setup().visible().get()
        rowTitled(d, "Reset servers and keys").performClick(); idle()
        answer(AlertDialog.BUTTON_POSITIVE)
        assertEquals("the file agrees", 1, native.did("forget").size)
        app.settings.save(app.settings.load().copy(language = "en"))
        val b = open().get()
        type(b); tap(b, "Connect")
        assertEquals("nothing here to ask about", null, dialog())
        rested()
        assertEquals(address to Engine.OWN_AI, app.dev.load().run { host to functions[Fn.CLEANUP] })
        assertEquals("he", app.settings.load().language)
        // Also when that file still named the server.
        app.dev.reset(); app.settings.save(app.settings.load().copy(language = "en"))
        app.cloudKeys.remove(LiteLLM.ID)
        native.applied = HERE
        val c = open().get()
        type(c); tap(c, "Connect"); rested()
        assertEquals("he", app.settings.load().language)
    }

    @Test fun resetAsksAndThenAppliesAgain() {
        setUpFully()
        app.settings.save(app.settings.load().copy(language = "en"))
        val asked = native.asked.size
        val no = open(reset = true).get()
        assertEquals("Use your organization's settings?", shadowOf(dialog()).title)
        answer(AlertDialog.BUTTON_NEGATIVE)
        assertTrue(no.isFinishing)
        assertTrue("nothing was sent", native.asked.drop(asked).none { it.getString("do") == "connect" })
        assertEquals("en", app.settings.load().language)
        native.setup.remove("speech_model_source")
        val a = open(reset = true).get()
        answer(AlertDialog.BUTTON_POSITIVE); rested()
        assertEquals("he", app.settings.load().language)
        assertTrue(native.did("next").last().getBoolean("again"))
        assertEquals("the saved key connects", "", native.did("connect").last().getJSONObject("form").getString("key"))
        assertEquals(TOKEN, native.did("connect").last().getJSONObject("saved").getString("token"))
        assertEquals(Step.DONE, app.org.step)
        a.finish()
    }

    @Test fun aWorkingPhoneIsAskedBeforeItsSettingsAreReplaced() {
        app.dev.save(app.dev.load().copy(host = "192.0.2.7", token = "own-token-0123456789"))
        val a = open().get()
        type(a); tap(a, "Connect")
        val body = shadowOf(dialog()).message.toString()
        assertTrue(body, "language" in body && "Also your Murmur key, and the AI server key if the new key is for it" in body)
        assertTrue(native.did("connect").isEmpty())
        answer(AlertDialog.BUTTON_POSITIVE); rested()
        assertTrue(native.did("next").single().getBoolean("again"))
        // Asked once for the whole run.
        assertEquals(address, app.dev.load().host)
    }

    /** The yes was to what stood in the fields then: a key or an address typed after it asks again, before anything is sent. */
    @Test fun aKeyOrAddressTypedAfterTheYesAsksAgain() {
        setUpServerOnly()
        app.cloudKeys.set(LiteLLM.ID, "sk-own-key")
        native.setup.remove("speech_model_source")
        fun refuse() { native.failOnce["connect"] = "unauthorized" to "The server doesn't know this key." }
        fun question() = shadowOf(dialog() ?: throw AssertionError("nothing asked")).message.toString()
        refuse()
        val a = open(reset = true).get()
        assertFalse("without a typed key the saved one stays", "your Murmur key" in question())
        answer(AlertDialog.BUTTON_POSITIVE); rested()
        refuse()
        tap(a, "Try again")
        assertEquals("the same again is no new question", null, dialog())
        rested()
        field(a, "Murmur key").setText(aiKey); idle()
        tap(a, "Connect")
        assertTrue(question(), "your Murmur key" in question())
        answer(AlertDialog.BUTTON_NEGATIVE)
        assertFalse("Cancel keeps what was typed", a.isFinishing)
        assertEquals(aiKey, field(a, "Murmur key").text.toString())
        refuse()
        tap(a, "Connect"); answer(AlertDialog.BUTTON_POSITIVE); rested()
        field(a, "Server address").setText("https://other.example.com"); idle()
        tap(a, "Connect")
        assertTrue(question(), "your Murmur key" in question())
        assertEquals("only what was agreed to was sent", 3, native.did("connect").size)
        assertEquals("sk-own-key", app.cloudKeys.get(LiteLLM.ID))
        // The page empties the key field itself once the key is used: no new question.
        native.failOnce["next"] = "server_error" to "The server has a problem. Try again."
        answer(AlertDialog.BUTTON_POSITIVE); rested()
        assertEquals("" to Step.SETTINGS, field(a, "Murmur key").text.toString() to app.org.step)
        tap(a, "Try again")
        assertEquals(null, dialog())
        rested()
        assertEquals(aiKey to Step.DONE, app.cloudKeys.get(LiteLLM.ID) to app.org.step)
    }

    /** Any engine that is set up here is something the setup would replace. */
    @Test fun aPhoneWithOnlyAnAiServerOrAKeyIsAskedToo() {
        val fresh = app.dev.load()
        for (setUp in listOf<Pair<String, () -> Unit>>(
            "an AI server" to { app.dev.save(CloudPage.withCustom(app.dev.load()) { copy(baseUrl = "https://own.example.com/v1") }) },
            "an AI server key" to { app.cloudKeys.set(LiteLLM.ID, "sk-own-key") },
            "OpenRouter" to { app.cloudKeys.set(OpenRouter.ID, "sk-or-0123456789") },
        )) {
            setUp.second()
            val a = open().get()
            type(a); tap(a, "Connect")
            assertNotNull(setUp.first, dialog())
            answer(AlertDialog.BUTTON_NEGATIVE)
            assertTrue(setUp.first, native.did("connect").isEmpty())
            a.finish()
            app.dev.save(fresh); app.cloudKeys.remove(LiteLLM.ID); app.cloudKeys.remove(OpenRouter.ID)
        }
    }

    /** Back while it connects: it ends behind the Murmur server page, which must not save its old settings over the new. */
    @Test fun aPageOpenBehindTheSetupSavesNoOldSettingsBack() {
        app.cloudKeys.set(LiteLLM.ID, "sk-own-key", "https://own.example.com/v1")
        app.dev.save(CloudPage.withCustom(app.dev.load().copy(host = "192.0.2.7", token = "own-token-0123456789")) { copy(baseUrl = "https://own.example.com/v1").withConsent(5) })
        val c = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.SERVER)).setup().visible()
        app.org.run(OrgSetup.Form(address, aiKey, "", "")); rested()
        assertEquals(aiKey, app.cloudKeys.get(LiteLLM.ID))
        field(c.get(), "Time limit for the text (seconds)").setText("7"); idle()
        c.pause()
        val d = app.dev.load()
        assertEquals("the new key's server", "https://ai.example.com/v1" to "ai.example.com", d.cloud.customCleanup.run { baseUrl to consentHost })
        assertEquals(listOf(address, 443, TOKEN), listOf(d.host, d.port, d.token))
        assertEquals("this page's own edit", 7_000L, d.commitTimeoutBaseMs)
        assertEquals("$address:443", field(c.get(), "Server address").text.toString())
    }

    /** Android ended that page with an unfinished edit: it comes back over the server it was typed for only. */
    @Test fun anUnfinishedEditOfTheOldServerNeverMeetsTheNewKey() {
        app.dev.save(app.dev.load().copy(host = "192.0.2.7", token = "own-token-0123456789"))
        val c = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.SERVER)).setup().visible()
        field(c.get(), "Server address").setText("192.0.2.7:0"); idle()
        val out = Bundle(); c.pause().saveInstanceState(out).stop().destroy()
        fun back() = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.SERVER)).setup(out).visible().get()
        assertEquals("192.0.2.7:0", field(back(), "Server address").text.toString())
        app.org.run(OrgSetup.Form(address, aiKey, "", "")); rested()
        assertEquals("$address:443", field(back(), "Server address").text.toString())
    }

    /** The AI server page's test of the old address answers after the setup saved the new key. */
    @Test fun aTestThatEndsAfterTheSetupLendsNoKey() {
        app.cloudKeys.set(LiteLLM.ID, "sk-own-key", "https://own.example.com/v1")
        app.dev.save(CloudPage.withCustom(app.dev.load()) { copy(baseUrl = "https://own.example.com/v1").withConsent(5) })
        val a = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.OWN_AI)).setup().visible().get()
        app.org.run(OrgSetup.Form(address, aiKey, "", "")); rested()
        a.ownServerTested("https://own.example.com/v1", null, CustomModels(models = listOf("example-chat"))); idle()
        assertEquals("https://ai.example.com/v1" to "ai.example.com", app.dev.load().cloud.customCleanup.run { baseUrl to consentHost })
        assertTrue(CloudPage.KEY_FOR_ANOTHER_ADDRESS in texts(a))
    }

    /** A step left open belongs to the server it connected to: with another one saved by hand, nothing goes on unasked. */
    @Test fun anotherServerTypedByHandStartsOver() {
        native.failOnce["next"] = "server_error" to "The server has a problem. Try again."
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals(Step.SETTINGS, app.org.step)
        app.dev.save(app.dev.load().copy(host = "192.0.2.9"))
        tap(a, "Try again"); rested()
        assertEquals(Step.CONNECT, app.org.step)
        assertEquals("nothing was asked of the other server", 1, native.did("next").size)
        val b = open().get()
        tap(b, "Connect")
        assertNotNull("replacing it asks", dialog())
        assertTrue(native.applied == null)
    }

    /** What the setup moved to this phone and can't run yet is said right after the settings, not only at the end. */
    @Test fun functionsWithoutTheirModelAreNamedBeforeTheDownload() {
        native.setup.put("engines", JSONObject("""{"hebrew_speech":"device","translate":"device"}"""))
        val lacks = "Add a model in Settings for: Hebrew speech, Translate."
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals(Step.MODEL, app.org.step)
        assertTrue(texts(a).toString(), lacks in texts(a))
        tap(a, "Download"); rested()
        assertEquals("said once", 1, texts(a).count { it.startsWith("Add a model") })
    }

    /** D111: an address without encryption just works, and the page says what it is. */
    @Test fun aPlainAddressIsMarked() {
        val a = open().get()
        fun note(address: String): Boolean { field(a, "Server address").setText(address); idle(); return DevSettingsForm.PLAINTEXT in texts(a) }
        for (plain in listOf("http://192.0.2.7:7313", "192.0.2.7", "murmur.example.com")) assertTrue(plain, note(plain))
        for (quiet in listOf("", "https://murmur.example.com", "https:/", "ht")) assertFalse(quiet, note(quiet))
        type(a, address = "http://192.0.2.7:7313")
        native.failOnce["connect"] = "plaintext" to "This address has no encryption."
        tap(a, "Connect"); rested()
        assertFalse("said by the question already", DevSettingsForm.PLAINTEXT in texts(a))
    }

    @Test fun aStepThatFailsIsTriedAgainAlone() {
        native.failOnce["next"] = "server_error" to "The server has a problem. Try again."
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals(Step.SETTINGS, app.org.step)
        assertTrue("The server has a problem. Try again." in texts(a))
        assertEquals("not applied", null, native.applied)
        tap(a, "Try again"); rested()
        assertEquals(Step.MODEL, app.org.step)
        assertEquals("connected once", 1, native.did("connect").size)
        // The download breaks off: neither connecting nor the settings run again.
        app.settings.save(app.settings.load().copy(language = "en"))
        library.fail = LibraryFailure("network", "connection reset")
        tap(a, "Download"); rested()
        assertTrue(texts(a).any { it.startsWith("Download stopped: connection reset") })
        assertTrue("the rest is downloaded by the next tap", texts(a).any { MOBILE in it })
        assertTrue(native.pending)
        tap(a, "Resume"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertEquals(listOf(1, 2, 1), listOf("connect", "next", "applied").map { native.did(it).size })
        assertEquals("en", app.settings.load().language)
        assertEquals(2, library.downloads)
    }

    /** D238: the phone's own download gives way to the organization's model. */
    @Test fun aDownloadFromTheAppsOwnListGivesWay() {
        // Hugging Face says nothing more.
        val own = object : LibraryTransport by library {
            override fun download(modelId: String, file: LibraryFile, dest: File, part: File, onProgress: (Long) -> Unit, cancelled: () -> Boolean): LibraryFailure {
                while (!cancelled()) Thread.sleep(5)
                return LibraryFailure("cancelled", "cancelled")
            }
        }
        ServerDownloads.transport = { if (it == null) own else library }
        val m = ServerCatalog.entry("whisper-base-en-q5_1")!!.run { LibraryModel(id, title, ModelKind.STT, "stt", null, id, "whisper", pins) }
        val plan = ServerSlots.plan(m, app.engine.modelDirs()).getOrThrow()
        assertTrue(ServerDownloads.start(app, m, plan, plan.slot.screen, serverJson = null))
        try {
            val a = setUpFully()
            assertEquals(texts(a).toString(), Step.DONE, app.org.step)
            assertEquals(1, library.downloads)
            assertTrue(app.settings.modelPath!!.endsWith("synthetic-ggml-x.bin"))
        } finally {
            ServerDownloads.job?.cancel?.set(true)
            waitFor("its end") { ServerDownloads.job == null }
        }
    }

    private fun here(content: String, name: String = "synthetic-ggml-x.bin") = app.engine.modelDirs().models.run { mkdirs(); File(this, name).apply { writeText(content) } }

    /** A file of the same name and size that isn't the server's: it is downloaded, so it is asked first. */
    @Test fun aFileThatIsNotTheServersIsAskedAbout() {
        here("another")
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals("nothing is fetched before the tap", 0, library.downloads)
        assertTrue(texts(a).toString(), texts(a).any { MOBILE in it })
        tap(a, "Download"); rested()
        assertEquals(1 to Step.DONE, library.downloads to app.org.step)
    }

    /** What is left of a longer file the server had under this name: nothing of the one it has now. */
    @Test fun aPartOfALongerFileIsNoDownloadWithoutATap() {
        here("the start of a longer file", "synthetic-ggml-x.bin.part")
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals("nothing is fetched before the tap", 0, library.downloads)
        assertNotNull(texts(a).toString(), button(a, "Download"))
        assertFalse("all of it is still to come", texts(a).any { "left of" in it })
    }

    @Test fun aModelThatIsAlreadyHereNeedsNoTap() {
        here(WEIGHTS)
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertTrue(app.engine.phoneSpeechReady())
    }

    private fun hebrewToo() {
        native.hebrew = listOf(HEBREW)
        native.setup.put("languages", JSONArray(listOf("en", "he"))).put("engines", JSONObject("""{"speech":"device","hebrew_speech":"device"}"""))
    }

    /** D242: one question with the size of both, one progress over both. */
    @Test fun theHebrewModelComesInTheSameStep() {
        hebrewToo()
        val file = MODEL.getJSONArray("files").getJSONObject(0)
        val a = open().get()
        val seen = CopyOnWriteArrayList<Triple<Long, Long, Long>>()
        library.during = { app.org.offer!!.run { seen += Triple(before, bytes, left) } }
        type(a); tap(a, "Connect"); rested()
        assertEquals("nothing is fetched before the tap", 0, library.downloads)
        assertEquals(listOf(35L, 35L), app.org.offer!!.run { listOf(left, bytes) })
        assertEquals("one question", 1, texts(a).count { MOBILE in it })
        assertTrue(texts(a).toString(), "Synthetic and Example Hebrew" in texts(a))
        assertTrue("both models are coming", texts(a).none { it.startsWith("Add a model") })
        tap(a, "Download"); rested()
        assertEquals(texts(a).toString(), Step.DONE, app.org.step)
        assertEquals(listOf("synthetic") + List(4) { "example-he" }, library.got)
        assertEquals("one progress", listOf(Triple(0L, 35L, 35L)) + List(4) { Triple(file.getLong("size"), 35L, 35L) }, seen)
        assertEquals("Example Hebrew", app.engine.hebrewModel()?.second?.label)
        assertTrue(app.engine.defaultModelInstalled() && !native.pending)
        assertTrue(texts(a).toString(), texts(a).none { it.startsWith("Add a model") })
    }

    /** Only what isn't here is counted and downloaded, and a Hebrew model the phone has stays the one. */
    @Test fun onlyTheMissingOneIsDownloaded() {
        hebrewToo()
        here(WEIGHTS)
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals("the one here is in use without a tap", "synthetic-ggml-x.bin", File(app.settings.modelPath!!).name)
        assertEquals(listOf(28L, 28L), app.org.offer!!.run { listOf(left, bytes) })
        tap(a, "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        val was = app.settings.hebrewModelPath
        native.hebrew = listOf(JSONObject(HEBREW.toString()).put("id", "another-he"), HEBREW)
        library.got.clear()
        app.org.startOver(); type(a); connect(a)
        assertEquals("nothing to ask", Step.DONE, app.org.step)
        assertEquals(was, app.settings.hebrewModelPath)
        // Checked again by their fingerprints, never the other one.
        assertEquals(setOf("synthetic", "example-he"), library.got.toSet())
        native.hebrew = native.hebrew.take(1)
        library.got.clear()
        app.org.startOver(); type(a); connect(a)
        assertEquals(Step.DONE to setOf("synthetic"), app.org.step to library.got.toSet())
    }

    /** The first is in use by then; trying again brings only the second. */
    @Test fun aSecondModelThatFailsIsTriedAgainAlone() {
        hebrewToo()
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        library.failing = "example-he"
        library.fail = LibraryFailure("network", "connection reset")
        tap(a, "Download"); rested()
        assertEquals(Step.MODEL, app.org.step)
        assertTrue(app.engine.defaultModelInstalled() && app.engine.hebrewModel() == null && native.pending)
        assertTrue(texts(a).toString(), texts(a).any { it.startsWith("Download stopped: connection reset") } && "Example Hebrew" in texts(a))
        assertEquals("3 bytes of it arrived", listOf(25L, 28L), app.org.offer!!.run { listOf(left, bytes) })
        library.got.clear()
        library.during = { ServerDownloads.job!!.cancel.set(true); library.during = {} }
        library.fail = LibraryFailure("cancelled", "cancelled")
        tap(a, "Resume"); rested()
        assertEquals("stopped: asked again", Step.MODEL, app.org.step)
        tap(a, "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertEquals(setOf("example-he"), library.got.toSet())
        assertNotNull(app.engine.hebrewModel())
    }

    /** Not what the server listed: it is looked up and asked about again, alone. */
    @Test fun aSecondModelWithAWrongChecksumIsNotUsed() {
        hebrewToo()
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        library.failing = "example-he"
        library.fail = LibraryFailure("mismatch", "the file differs")
        tap(a, "Download"); rested()
        assertEquals(Step.MODEL, app.org.step)
        assertTrue(app.engine.defaultModelInstalled() && app.engine.hebrewModel() == null && native.pending)
        library.got.clear()
        tap(a, "Try again"); rested()
        assertEquals("the first is only checked", setOf("synthetic"), library.got.toSet())
        assertEquals(listOf("Example Hebrew"), app.org.offer!!.parts.map { it.model.title })
        tap(a, button(a, "Resume")?.text?.toString() ?: "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertNotNull(app.engine.hebrewModel())
    }

    /** Android ended the app between the two: the first is in use, the second is asked about. */
    @Test fun aSetupThatEndedBetweenTwoModelsGoesOnWithTheSecond() {
        hebrewToo()
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        library.during = { if (library.got.last() == "example-he") ServerDownloads.job!!.cancel.set(true) }
        library.failing = "example-he"
        library.fail = LibraryFailure("cancelled", "cancelled")
        tap(a, "Download"); rested()
        library.during = {}
        assertTrue(app.engine.defaultModelInstalled() && native.pending)
        val org = OrgSetup(app)
        org.restore(Step.MODEL, false, "$address:443")
        org.run()
        waitFor("the question") { !org.busy }
        assertEquals(listOf("Example Hebrew") to 28L, org.offer!!.run { parts.map { it.model.title } to left })
        org.run()
        waitFor("the second") { !org.busy }
        assertEquals(Step.DONE, org.step)
        assertNotNull(app.engine.hebrewModel())
    }

    /** Stopped while the model that is here is checked: the tap on Download is the yes to all of it. */
    @Test fun aStopWhileTheFirstIsCheckedAsksOnce() {
        hebrewToo()
        here(WEIGHTS)
        library.during = { ServerDownloads.job!!.cancel.set(true); library.during = {} }
        library.fail = LibraryFailure("cancelled", "cancelled")
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals(Step.MODEL to 28L, app.org.step to app.org.offer!!.left)
        assertTrue(texts(a).toString(), texts(a).any { MOBILE in it })
        tap(a, "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertNotNull(app.engine.hebrewModel())
    }

    /** A folder is on a PC, and Automatic dictates with the Hebrew model alone: the main model is still missing. */
    @Test fun aFolderAndOnlyAHebrewModelStillGetsTheMainOne() {
        hebrewToo()
        setUpFully()
        File(app.settings.modelPath!!).delete()
        assertTrue("Automatic resolves to Hebrew", app.engine.phoneSpeechReady() && !app.engine.defaultModelInstalled())
        native.setup.put("speech_model_source", JSONObject().put("folder", "C:\\Models"))
        library.got.clear()
        val a = open().get()
        app.org.startOver(); type(a); connect(a)
        tap(a, "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertTrue(app.engine.defaultModelInstalled())
        assertTrue("synthetic" in library.got)
    }

    /** The same, but the server has no main model this phone can run: setup ends and says so. */
    @Test fun aHebrewModelAloneIsNotDoneInSilence() {
        hebrewToo()
        setUpFully()
        File(app.settings.modelPath!!).delete()
        native.setup.put("speech_model_source", JSONObject().put("folder", "C:\\Models"))
        MODEL.put("kind", "llm").put("engine", "gguf")
        try {
            val a = open().get()
            app.org.startOver(); type(a); connect(a)
            assertEquals(Step.DONE, app.org.step)
            assertTrue(texts(a).toString(), "Add a model in Settings for: Speech to text." in texts(a))
        } finally { MODEL.put("kind", "stt").put("engine", "whisper") }
    }

    /** Automatic needs the language-ID model: it is in the one question when the server has it, else a line says what happens. */
    @Test fun languagesThatCantBeToldApartAreSaid() {
        hebrewToo()
        val a = setUpFully()
        assertTrue(texts(a).toString(), OrgSetup.NOT_APART in texts(a))
        a.finish()
        // The server has it now, but not this phone's Hebrew model any more.
        native.lid = listOf(LID)
        native.hebrew = listOf(JSONObject(HEBREW.toString()).put("id", "another-he"))
        val was = app.engine.hebrewModel()
        val b = open().get()
        type(b); connect(b)
        assertEquals(HebrewModels.LID.size, app.org.offer!!.left)
        tap(b, "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertNotNull(app.engine.lidPath())
        assertEquals("the same Hebrew model", was, app.engine.hebrewModel())
        assertFalse(OrgSetup.NOT_APART in texts(b))
    }

    /** The language-ID model is part of the first question and its total. */
    @Test fun theLanguageIdModelIsInTheQuestion() {
        hebrewToo()
        native.lid = listOf(LID)
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals(List(2) { 35L + HebrewModels.LID.size }, app.org.offer!!.run { listOf(left, bytes) })
        tap(a, "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertNotNull(app.engine.lidPath())
        assertFalse(OrgSetup.NOT_APART in texts(a))
    }

    /** This phone can't run the server's Hebrew model: the named one still comes, and a line says what is missing. */
    @Test fun aHebrewModelThisPhoneCantRunIsLeftOut() {
        hebrewToo()
        native.hebrew = listOf(JSONObject(HEBREW.toString()).put("engine", "whisper"))
        val a = setUpFully()
        assertEquals(Step.DONE to setOf("synthetic"), app.org.step to library.got.toSet())
        assertTrue(texts(a).toString(), "Add a model in Settings for: Hebrew speech." in texts(a))
    }

    @Test fun aModelThatChangedOnTheServerIsLookedUpAgain() {
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        library.fail = LibraryFailure("mismatch", "the file differs")
        tap(a, "Download"); rested()
        tap(a, "Try again"); rested()
        assertEquals(2, native.did("model").size)
        assertNotNull(button(a, "Resume"))
    }

    @Test fun unencryptedAddressesAskForThatAddressOnly() {
        val public = "http://murmur.example.com:7313"
        native.failOnce["connect"] = "plaintext" to "This address has no encryption."
        val a = open().get()
        type(a, address = public); tap(a, "Connect"); rested()
        assertEquals("", native.did("connect").last().getJSONObject("form").getString("plain_ok"))
        assertNotNull("Connect stays the main button", button(a, "Connect"))
        assertEquals("the typed key is still there", aiKey, field(a, "Murmur key").text.toString())
        tap(a, "Show")
        assertNotNull("looking at the key is no edit", button(a, "Connect anyway"))
        // Another address: the offer to connect anyway is gone with the one it was for.
        native.failOnce["connect"] = "plaintext" to "This address has no encryption."
        field(a, "Server address").setText("http://other.example.com:7313"); idle()
        assertEquals(null, button(a, "Connect anyway"))
        tap(a, "Connect"); rested()
        assertEquals("", native.did("connect").last().getJSONObject("form").getString("plain_ok"))
        tap(a, "Connect anyway"); rested()
        assertEquals("http://other.example.com:7313", native.did("connect").last().getJSONObject("form").getString("plain_ok"))
        assertEquals(Step.MODEL, app.org.step)
    }

    private val ai = "http://ai.example.com:4000/v1"
    private val aiQuestion = "AI server $ai isn't encrypted: others could read your key and text."
    private fun publicAi() { native.publicAi = ai; native.aiUrl = ai; native.setup.remove("speech_model_source") }
    /** Both yeses of each try so far. */
    private fun yeses() = native.did("connect").map { it.getJSONObject("form").run { getString("plain_ok") to getString("ai_plain_ok") } }

    /** D234: an AI server at a public address without encryption waits for its own yes. */
    @Test fun anUnencryptedAiServerIsAskedAbout() {
        publicAi()
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertTrue(texts(a).toString(), aiQuestion in texts(a))
        assertNotNull(button(a, "Cancel"))
        assertEquals("nothing is saved yet", "" to "", app.dev.load().run { token to cloud.customCleanup.baseUrl })
        assertEquals("the typed key is still there", aiKey, field(a, "Murmur key").text.toString())
        tap(a, "Connect"); rested()
        assertTrue("the main button is no yes", aiQuestion in texts(a))
        tap(a, "Connect anyway"); rested()
        assertEquals(listOf("" to "", "" to "", "" to ai), yeses())
        assertEquals(Step.DONE to ai, app.org.step to app.dev.load().cloud.customCleanup.baseUrl)
        assertEquals(null, button(a, "Cancel"))
        // The app's own AI server now: Reset asks nothing about it.
        val again = open(reset = true).get()
        answer(AlertDialog.BUTTON_POSITIVE); rested()
        assertEquals(ai, native.did("connect").last().getString("saved_ai"))
        assertEquals("" to "", yeses().last())
        assertEquals(Step.DONE, app.org.step)
        again.finish()
    }

    /** What this phone stores. That the saved key still works on the server is murmur-contract-tests' `org_connect.rs`. */
    @Test fun cancelChangesNothingSavedHere() {
        app.cloudKeys.set(LiteLLM.ID, "sk-own-key", "https://own.example.com/v1")
        app.dev.save(CloudPage.withCustom(app.dev.load().copy(host = "192.0.2.7", token = "own-token-0123456789")) { copy(baseUrl = "https://own.example.com/v1").withConsent(5) })
        val was = app.dev.load() to app.settings.load()
        publicAi()
        val a = open().get()
        type(a); connect(a)
        assertTrue(texts(a).toString(), aiQuestion in texts(a))
        tap(a, "Cancel")
        assertTrue(a.isFinishing)
        assertEquals(was, app.dev.load() to app.settings.load())
        assertEquals("sk-own-key", app.cloudKeys.get(LiteLLM.ID))
        assertTrue(native.did("next").isEmpty() && native.applied == null)
        // The page opened again: no yes is left from before, and another key is another question.
        val b = open().get()
        type(b); connect(b); tap(b, "Connect anyway"); rested()
        assertEquals(listOf("" to "", "" to "", "" to ai), yeses())
        app.dev.save(was.first); app.org.startOver()
        type(b, key = "sk-other-0123456789"); connect(b)
        assertEquals("" to "", yeses().last())
    }

    /** The AI server's address comes with the server's answer, so the server's own question is before it; the phone may be turned in between. */
    @Test fun bothServersUnencryptedAreTwoQuestions() {
        publicAi()
        val public = "http://murmur.example.com:7313"
        native.failOnce["connect"] = "plaintext" to "This address has no encryption."
        val c = open()
        type(c.get(), address = public); tap(c.get(), "Connect"); rested()
        assertNotNull(button(c.get(), "Cancel"))
        tap(c.get(), "Connect anyway"); rested()
        assertTrue(aiQuestion in texts(c.get()))
        c.recreate(); idle()
        assertTrue(aiQuestion in texts(c.get()))
        tap(c.get(), "Connect anyway"); rested()
        assertEquals(listOf("" to "", public to "", public to ai), yeses())
        assertEquals(Step.DONE, app.org.step)
    }

    @Test fun aMissingAddressOrAnUnknownCertificateSaysWhatToType() {
        val a = open().get()
        type(a, address = " "); tap(a, "Connect"); rested()
        assertTrue("Type your organization's server address." in texts(a))
        assertFalse("Certificate fingerprint" in texts(a))
        native.failOnce["connect"] = "cert_untrusted" to "This server's certificate isn't trusted."
        type(a); tap(a, "Connect"); rested()
        assertTrue("Certificate fingerprint" in texts(a))
        field(a, "Certificate fingerprint").setText("not hex"); idle(); tap(a, "Connect"); rested()
        assertTrue(texts(a).any { it.startsWith("Certificate pin must be 64 hex") })
        assertEquals(1, native.did("connect").size)
    }

    @Test fun aServerWithoutASetupIsNotAnAppliedOne() {
        native.failOnce["next"] = OrgSetup.NO_SETUP to "The server has no setup yet."
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertEquals(null, native.applied)
        assertEquals("the server is saved", TOKEN, app.dev.load().token)
        tap(a, "Close")
        assertTrue(a.isFinishing)
    }

    /** The turned page is a new one: the run and the typed key go on, the key in memory only. */
    @Test fun turningThePhone() {
        val c = open()
        type(c.get())
        val out = Bundle(); c.saveInstanceState(out)
        assertFalse(aiKey in dump(out))
        c.recreate()
        assertEquals(listOf(address, aiKey), listOf(field(c.get(), "Server address"), field(c.get(), "Murmur key")).map { it.text.toString() })
        tap(c.get(), "Connect"); rested()
        c.recreate(); idle()
        assertNotNull(button(c.get(), "Download"))
        tap(c.get(), "Download"); rested()
        assertEquals(1, native.did("connect").size)
        assertEquals(3, texts(c.get()).count { it == "Done" })
    }

    private fun dump(b: Bundle): String {
        val p = Parcel.obtain()
        try { b.writeToParcel(p, 0); return String(p.marshall(), Charsets.UTF_16LE) + String(p.marshall(), Charsets.ISO_8859_1).replace("\u0000", "") } finally { p.recycle() }
    }

    /** Android ended the app: what is known is the saved state and the disk. */
    @Test fun afterTheAppWasEndedItGoesOnAtTheOpenStep() {
        setUpServerOnly()
        for ((saved, again) in listOf(Step.SETTINGS to true, Step.MODEL to false)) {
            native.asked.clear()
            native.pending = saved == Step.MODEL
            native.applied = HERE.takeIf { saved == Step.MODEL }
            val org = OrgSetup(app)
            org.restore(saved, again, "$address:443")
            assertEquals(saved, org.step)
            org.run()
            waitFor("$saved") { !org.busy }
            assertTrue("connected once", native.did("connect").isEmpty())
            assertEquals(again, native.did("next").single().getBoolean("again"))
            assertEquals(if (again) 1 else 0, native.did("applied").size)
            assertNotNull("$saved", org.offer)
        }
    }

    /** Setup stopped before its model was here: the page goes on there (Home's card: MainUiTest). */
    @Test fun aMissingModelIsFinishedLater() {
        setUpServerOnly()
        native.applied = HERE; native.pending = true
        val a = open().get()
        assertEquals(Step.MODEL, app.org.step)
        tap(a, "Continue"); rested(); tap(a, "Download"); rested()
        assertEquals(Step.DONE, app.org.step)
        assertTrue(native.did("connect").isEmpty() && native.did("applied").isEmpty())
    }

    /** D239: the first-run setup offers it, not Home. */
    @Test fun homeDoesNotOfferIt() {
        val home = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()
        idle()
        assertFalse(texts(home).toString(), texts(home).any { it.startsWith(OrgSetupActivity.TITLE) })
    }

    /** Its page as the first-run setup opened it, and that setup at its next step once it got the page's answer. */
    private fun firstRun(use: (Activity) -> Unit): FirstRunActivity {
        app.settings.firstRun = listOf(FirstRun.Step.WELCOME)
        val a = Robolectric.buildActivity(FirstRunActivity::class.java).setup().visible().get()
        tap(a, OrgSetupActivity.TITLE)
        val asked = shadowOf(a).nextStartedActivityForResult
        val page = Robolectric.buildActivity(OrgSetupActivity::class.java, asked.intent).setup().visible().get()
        use(page)
        assertTrue(page.isFinishing)
        shadowOf(a).receiveResult(asked.intent, shadowOf(page).resultCode, null); idle()
        return a
    }

    @Test fun theFirstRunSetupGoesOnWhenItIsDone() {
        val a = firstRun { p ->
            assertNotNull("may be skipped", button(p, "Skip"))
            type(p); tap(p, "Connect"); rested(); tap(p, "Download"); rested()
            assertEquals("Finish is the one way on now", null, button(p, "Skip"))
            tap(p, "Finish")
        }
        assertEquals(listOf(FirstRun.Step.WELCOME, FirstRun.Step.MIC), app.settings.firstRun)
        assertTrue("a dictation has its engine", SpeechEngines.planned(app.dev.load(), app.engine.phoneSpeechReady()).isNotEmpty())
        // Try it: nothing about a model or a key is left to say.
        app.settings.firstRun = listOf(FirstRun.Step.WELCOME, FirstRun.Step.TRY)
        fun tryIt() = texts(Robolectric.buildActivity(FirstRunActivity::class.java).setup().visible().get())
        val last = tryIt()
        assertTrue(last.toString(), last.none { it.startsWith("Download") || it.startsWith(MainActivity.FINISH_ORG) || it.startsWith("Keys are missing") })
        // Because the typed key was saved for the AI server too (D237).
        app.cloudKeys.remove(LiteLLM.ID)
        assertTrue(tryIt().toString(), "Keys are missing. Enter in Settings: AI server key, if it needs one." in tryIt())
        a.finish()
    }

    @Test fun theFirstRunSetupGoesOnWithoutItToo() {
        firstRun { tap(it, "Skip") }
        assertEquals(FirstRun.Step.MIC, app.settings.firstRun.last())
        // An organization without a setup closes the page with the same answer.
        native.failOnce["next"] = OrgSetup.NO_SETUP to "Your organization has no setup."
        firstRun { p -> type(p); tap(p, "Connect"); if (dialog() != null) answer(AlertDialog.BUTTON_POSITIVE); rested(); tap(p, "Close") }
        assertEquals(FirstRun.Step.MIC, app.settings.firstRun.last())
        // Back is back.
        firstRun { it.finish() }
        assertEquals(listOf(FirstRun.Step.WELCOME), app.settings.firstRun)
    }

    /** Skipped before its model was here: the last step leads back to it. */
    @Test fun theFirstRunSetupEndsWithTheMissingModel() {
        firstRun { p -> type(p); tap(p, "Connect"); rested(); tap(p, "Skip") }
        app.dev.save(app.dev.load().run { copy(functions = functions + (Fn.SPEECH to Engine.DEVICE)) })
        app.settings.firstRun = listOf(FirstRun.Step.WELCOME, FirstRun.Step.TRY)
        shadowOf(ctx).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        org.robolectric.shadows.ShadowSettings.setCanDrawOverlays(true)
        android.provider.Settings.Secure.putString(ctx.contentResolver, android.provider.Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
            "${ctx.packageName}/${dev.murmur.service.MurmurAccessibilityService::class.java.name}")
        val a = Robolectric.buildActivity(FirstRunActivity::class.java).setup().visible().get()
        assertTrue(texts(a).toString(), MainActivity.FINISH_ORG in texts(a))
        tap(a, "Finish setup")
        assertEquals(OrgSetupActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
    }

    /** One line at the end; nothing is undone. With a key for the Murmur server only, nobody asks the AI server. */
    @Test fun anAiServerThatDoesntAnswerIsSaid() {
        native.setup.remove("speech_model_source")
        native.aiNote = "AI server test failed: cannot reach the server. Tell your admin."
        val a = open().get()
        type(a, key = "murmur-key-0123456789"); connect(a)
        assertTrue(native.did("test_ai").isEmpty())
        assertFalse(native.aiNote in texts(a))
        a.finish()
        val b = open().get()
        type(b); connect(b)
        assertEquals("https://ai.example.com/v1" to aiKey, native.did("test_ai").single().run { getString("url") to getString("key") })
        assertEquals(Step.DONE, app.org.step)
        assertEquals(1, texts(b).count { it == native.aiNote })
        UiTestKit.shot(b, "org-setup", "7-ai-server-note.png")
        assertEquals(aiKey, app.cloudKeys.get(LiteLLM.ID))
    }

    private fun setUpServerOnly() = app.dev.save(app.dev.load().copy(host = address, port = 443, token = TOKEN))

    /** A key for the Murmur server only: the person's own AI server key stays with the server it was typed for. */
    @Test fun aSavedAiKeyIsNotAllowedAtTheOrganizationsServer() {
        app.cloudKeys.set(LiteLLM.ID, "sk-own-key", "https://own.example.com/v1")
        app.dev.save(CloudPage.withCustom(app.dev.load()) { copy(baseUrl = "https://own.example.com/v1").withConsent(5) })
        val a = open().get()
        type(a, key = "murmur-key-0123456789"); connect(a)
        val c = app.dev.load().cloud.customCleanup
        assertEquals("https://ai.example.com/v1", c.baseUrl)
        assertFalse(c.consentOk)
        assertEquals("sk-own-key", app.cloudKeys.get(LiteLLM.ID))
        assertTrue("If your AI server needs a key, add it in Settings." in texts(a))
    }

    /** The server's admin made that key the AI server's too since: no typing again, but a key of the person's own stays. */
    @Test fun theSavedMurmurKeyIsUsedForTheAiServerToo() {
        native.setup.remove("speech_model_source")
        fun reset() {
            app.dev.save(app.dev.load().copy(host = address, port = 443, token = aiKey))
            val a = open(reset = true).get()
            answer(AlertDialog.BUTTON_POSITIVE); rested()
            a.finish()
        }
        reset()
        assertEquals(aiKey, app.cloudKeys.get(LiteLLM.ID))
        assertTrue(app.dev.load().cloud.customCleanup.consentOk)
        app.cloudKeys.set(LiteLLM.ID, "sk-own-key", "https://ai.example.com/v1")
        reset()
        assertEquals("sk-own-key", app.cloudKeys.get(LiteLLM.ID))
        assertEquals("only what was saved is tested", 1, native.did("test_ai").size)
    }

    @Test fun aSaveThatFailsLosesNoKeyAndAllowsNone() = saveFails { FakeAndroidKeystore.broken = true }

    /** D228: the AI server key could be stored, the Murmur key can't: neither is. */
    @Test fun aMurmurKeyThatCantBeStoredLosesNoAiServerKey() = saveFails { FakeAndroidKeystore.brokenAlias = "murmur_dev_token" }

    private fun saveFails(breakIt: () -> Unit) {
        app.cloudKeys.set(LiteLLM.ID, "sk-own-key", "https://own.example.com/v1")
        app.dev.save(CloudPage.withCustom(app.dev.load()) { copy(baseUrl = "https://own.example.com/v1").withConsent(5) })
        val sealed = ctx.getSharedPreferences(DevStore.FILE, Context.MODE_PRIVATE).getString(CloudKeyStore.PREFIX + LiteLLM.ID, null)
        breakIt()
        val a = open().get()
        type(a); connect(a)
        assertTrue(texts(a).toString(), texts(a).any { it.startsWith("Could not store the key on this phone") })
        assertEquals(Step.CONNECT, app.org.step)
        assertEquals(sealed, ctx.getSharedPreferences(DevStore.FILE, Context.MODE_PRIVATE).getString(CloudKeyStore.PREFIX + LiteLLM.ID, null))
        FakeAndroidKeystore.broken = false; FakeAndroidKeystore.brokenAlias = null
        val c = app.dev.load().cloud.customCleanup
        assertTrue("the old server still works with its key", c.baseUrl == "https://own.example.com/v1" && c.consentOk)
        assertEquals("sk-own-key", app.cloudKeys.get(LiteLLM.ID))
        tap(a, "Try again"); rested()
        assertEquals(aiKey, app.cloudKeys.get(LiteLLM.ID))
        assertTrue(app.dev.load().cloud.customCleanup.consentOk)
    }

    @Test fun openRouterStillAsks() {
        app.cloudKeys.set(OpenRouter.ID, "sk-or-0123456789")
        native.setup.put("engines", JSONObject("""{"translate":"openrouter"}"""))
        val a = open().get()
        type(a); connect(a)
        assertFalse(Engine.OPENROUTER in app.dev.load().functions.values)
        rowTitled(a, "Translate").performClick(); idle()
        assertTrue(shadowOf(dialog()).message.toString(), OpenRouter.HOST in shadowOf(dialog()).message.toString() || OpenRouter.NAME in shadowOf(dialog()).message.toString())
        answer(AlertDialog.BUTTON_POSITIVE)
        assertEquals(Engine.OPENROUTER, app.dev.load().functions[Fn.TRANSLATE])
        assertEquals(setOf(Fn.TRANSLATE), app.dev.load().openRouterConsent)
        assertFalse("Translate" in texts(a))
    }

    /** A folder is on a PC: this phone takes a model of the server's library, or says there is none. */
    @Test fun aFolderFallsBackToTheServersLibrary() {
        native.setup.put("speech_model_source", JSONObject("""{"folder":"C:\\Models"}"""))
        native.setup.put("languages", JSONArray(listOf("en")))
        val a = open().get()
        type(a); tap(a, "Connect"); rested()
        assertNotNull(button(a, "Download"))
        MODEL.put("kind", "llm").put("engine", "gguf")
        try {
            app.org.startOver(); type(a); connect(a)
            assertTrue(OrgSetup.NO_MODEL in texts(a))
            assertTrue("still to do", native.pending)
        } finally { MODEL.put("kind", "stt").put("engine", "whisper") }
    }

    @Test fun engineServerPageOffersItAndTakesItsServer() {
        val c = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.SERVER)).setup().visible()
        assertTrue(OrgSetupActivity.TITLE in texts(c.get()))
        c.pause()
        setUpFully()
        c.resume(); idle()
        assertTrue(OrgSetupActivity.RESET in texts(c.get()) && "Example Org" in texts(c.get()))
        assertFalse(OrgSetupActivity.TITLE in texts(c.get()))
        assertEquals("$address:443", field(c.get(), "Server address").text.toString())
        // Leaving the page keeps the organization's server.
        c.pause()
        assertEquals(listOf(address, TOKEN), app.dev.load().run { listOf(host, token) })
        UiTestKit.assertTouchTargets(c.get(), "engines-server")
    }

    /** D242: the question, the progress and a break with both models. */
    private fun drawTwo(name: String) {
        hebrewToo()
        val sizes = listOf(MODEL to listOf(661_000_000L), HEBREW to listOf(69_000_000L, 1_000_000L, 1_000_000L, 7L))
        fun size(all: List<Pair<JSONObject, List<Long>>>) = all.forEach { (m, s) -> s.forEachIndexed { i, n -> m.getJSONArray("files").getJSONObject(i).put("size", n) } }
        size(sizes)
        try {
            val a = open().get()
            type(a); tap(a, "Connect"); rested()
            UiTestKit.shot(a, "org-two-models", "1-question-$name.png")
            val at = java.util.concurrent.CountDownLatch(1); val on = java.util.concurrent.CountDownLatch(1)
            library.failing = "example-he"; library.kept = 20_000_000; library.fail = LibraryFailure("network", "connection reset")
            library.during = { if (library.got.last() == "example-he") { at.countDown(); on.await() } }
            tap(a, "Download")
            waitFor("the second") { at.count == 0L }
            Thread.sleep(600); ServerDownloads.listeners.forEach { it() }; idle()
            UiTestKit.shot(a, "org-two-models", "2-progress-$name.png")
            on.countDown(); rested()
            UiTestKit.shot(a, "org-two-models", "3-stopped-$name.png")
        } finally { size(listOf(MODEL to listOf(7L), HEBREW to List(4) { 7L })) }
    }

    @Test fun drawTwoLight() = drawTwo("light")
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawTwoDark() = drawTwo("dark")

    private fun draw(name: String) {
        val file = MODEL.getJSONArray("files").getJSONObject(0)
        file.put("size", 188_000_000)
        try { drawSteps(name) } finally { file.put("size", 7) }
    }

    private fun drawSteps(name: String) {
        val a = open().get()
        UiTestKit.shot(a, "org-setup", "1-empty-$name.png")
        type(a, address = "http://192.0.2.7:7313")
        UiTestKit.shot(a, "org-setup", "2-lan-$name.png")
        native.failOnce["connect"] = "plaintext" to "This address isn't encrypted: others could read your key. Ask for an https:// address."
        type(a, address = "http://murmur.example.com"); tap(a, "Connect"); rested()
        UiTestKit.shot(a, "org-setup", "3-unencrypted-$name.png")
        native.failOnce["connect"] = "ai_plaintext" to ai
        tap(a, "Connect anyway"); rested()
        UiTestKit.shot(a, "org-setup", "3-unencrypted-ai-$name.png")
        UiTestKit.assertTouchTargets(a, name)
        native.setup.put("engines", JSONObject("""{"translate":"openrouter","hebrew_speech":"device"}"""))
        app.cloudKeys.set(OpenRouter.ID, "sk-or-0123456789")
        tap(a, "Connect anyway"); rested()
        UiTestKit.shot(a, "org-setup", "4-model-$name.png")
        library.fail = LibraryFailure("network", "connection reset"); library.kept = 61_000_000
        tap(a, "Download"); rested()
        UiTestKit.shot(a, "org-setup", "5-stopped-$name.png")
        UiTestKit.assertTouchTargets(a, name)
        tap(a, "Resume"); rested()
        UiTestKit.shot(a, "org-setup", "6-done-$name.png")
        UiTestKit.assertTouchTargets(a, name)
    }

    @Test fun drawLight() = draw("light")
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDark() = draw("dark")
    @Test fun drawLightLargest() { RuntimeEnvironment.setFontScale(2f); draw("light-largest") }
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDarkLargest() { RuntimeEnvironment.setFontScale(2f); draw("dark-largest") }

    private companion object {
        const val TOKEN = "murmur-token-0123456789abcdef"
        const val HERE = "murmur.example.com"
        const val MOBILE = "Uses mobile data when off Wi-Fi."
        const val WEIGHTS = "weights"
        /** SHA-256 of [WEIGHTS]. */
        const val SHA = "9a129038d9a00aed0cf6a7ea059ca50a813449061ab87848cf1a13eafdf33b2c"
        val HEBREW: JSONObject = JSONObject("""{"id":"example-he","title":"Example Hebrew","kind":"hebrew","engine":"parakeet"}""")
            .put("files", JSONArray(listOf("encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt").map { JSONObject("""{"name":"$it","size":7,"sha256":"$SHA"}""") }))
        val LID: JSONObject = JSONObject("""{"id":"example-lid","title":"Example detection","kind":"lid","engine":"whisper"}""")
            .put("files", JSONArray(listOf(HebrewModels.LID.run { JSONObject().put("name", name).put("size", size).put("sha256", sha256) })))
        val MODEL: JSONObject = JSONObject("""{"id":"synthetic","title":"Synthetic","kind":"stt","engine":"whisper","files":[{"name":"ggml-x.bin","size":7,"sha256":"$SHA"}]}""")
    }
}
