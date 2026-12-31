package dev.murmur.ui

import android.app.AlertDialog
import android.content.Intent
import android.view.KeyEvent
import android.view.View
import org.junit.Assert.assertNull
import android.content.DialogInterface
import dev.murmur.core.CustomModels
import dev.murmur.core.CloudKeyInfo
import android.view.accessibility.AccessibilityEvent
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
import android.widget.ImageButton
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.core.HealthReport
import dev.murmur.data.DevPages
import dev.murmur.data.EngineStatus
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn

/**
 * Settings → Engines (D193): a list of the four engines with their status, each opening its page
 * with its badge: the server form (formerly Server & diagnostics → Server), the own AI server and
 * OpenRouter credentials (formerly on the separate cloud page), and every old way in landing on them.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class EnginesUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    /** The Murmur server's page unless [e] says otherwise; null = the list. */
    private fun controller(e: Engine? = Engine.SERVER) = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, e)).setup().visible()

    private fun launch(e: Engine? = Engine.SERVER) = controller(e).get()

    /** The input a field label ([TextView.getLabelFor]) points at. */
    private fun field(a: android.app.Activity, label: String): EditText {
        val l = walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.toString() == label && it.labelFor != 0 }
        return a.findViewById(l.labelFor)
    }

    private fun buttons(a: android.app.Activity) = walk(a.window.decorView).filterIsInstance<ImageButton>()

    @Test fun aCompactListOfFourEnginesEachWithAStatus() {
        val a = launch(null)
        assertEquals(EnginesActivity.TITLE, a.title.toString())
        val t = texts(a)
        for (gone in listOf("Address", "API key", "Speech model")) assertFalse("no forms on the list: $gone", gone in t)
        // Nothing saved yet: every connection engine says so.
        for (engine in listOf(EnginesActivity.OWN_AI, OpenRouter.NAME)) assertEquals("$engine, Not set up", rowTitled(a, engine).contentDescription)
        assertFalse("no cloud provider switch (D200)", "CLOUD PROVIDER" in t)
        rowTitled(a, EnginesActivity.SERVER).performClick()
        assertEquals(Engine.SERVER, EnginesActivity.engineOf(shadowOf(a).nextStartedActivity))
        assertEquals("Back", buttons(a).first().contentDescription)
        UiTestKit.assertTouchTargets(a, "engines")
    }

    @Test fun eachEnginesPageHoldsWhatItNeedsWithItsStatus() {
        val wants = mapOf(
            Engine.DEVICE to listOf("Speech", "AI cleanup", "Get a model"),
            Engine.SERVER to listOf("Address", "Key", "Connect", "More"),
            Engine.OWN_AI to listOf("Address", "Key", "Connect", "Model"),
            Engine.OPENROUTER to listOf("API key", "Connect", "Monthly budget", "Speech model", "AI model", "Only providers that keep nothing", "More"),
        )
        for ((e, want) in wants) {
            val a = launch(e)
            val name = EnginesActivity.nameOf(e)
            assertEquals(if (e == Engine.DEVICE) EnginesActivity.MODELS else name, a.title.toString())
            val t = texts(a)
            for (w in want) assertTrue("$name: $w in $t", w in t)
            for (gone in listOf("Test speech-to-text", "Reset counters", "Consent", "Time limit", "Test connection", "Save key")) assertFalse("$name: $gone", gone in t)
            UiTestKit.assertTouchTargets(a, name)
        }
        for (e in listOf(Engine.OWN_AI, Engine.OPENROUTER)) assertNull("nothing before the first Connect", status(launch(e)))
    }

    /** The Murmur server page's first line: what its last test said; null = none. */
    private fun status(a: android.app.Activity): String? = walk(a.window.decorView).filterIsInstance<TextView>()
        .first { it.accessibilityLiveRegion == View.ACCESSIBILITY_LIVE_REGION_POLITE }.takeIf { it.visibility == View.VISIBLE }?.text?.toString()

    /** The line under a field: what is wrong with it. */
    private fun error(a: android.app.Activity, label: String): String? =
        ((field(a, label).parent as android.view.ViewGroup).getChildAt(3) as TextView).takeIf { it.visibility == View.VISIBLE }?.text?.toString()

    @Test fun theStatusLineFollowsTheLastTestOfTheServerInTheField() {
        // No key: Robolectric has no AndroidKeyStore to seal one.
        app.dev.save(app.dev.load().copy(host = "192.0.2.10"))
        val c = controller()
        assertEquals("nothing before the first test", null, status(c.get()))
        val e = app.dev.load().effective()
        var at = System.currentTimeMillis()
        fun known(h: HealthReport, d: dev.murmur.data.DevSettings = e) { app.serverHealth.record(d, h, at++); c.pause().resume() }
        known(HealthReport(ok = false, error = "cert_untrusted", message = "192.0.2.10's certificate has expired"))
        assertTrue("the cause is named (D162)", status(c.get())!!.contains("certificate has expired"))
        known(HealthReport(ok = false, error = "connect_failed", message = "refused"))
        assertEquals("Can't reach the Murmur server.", status(c.get()))
        known(HealthReport(ok = false, error = "auth_failed"))
        assertEquals("said under the key", null, status(c.get()))
        assertEquals("This server asks for a key.", error(c.get(), "Key"))
        known(HealthReport(ok = true))
        assertEquals("Connected", status(c.get()))
        assertEquals(null, error(c.get(), "Key"))
        // Another server's test says nothing about this one.
        known(HealthReport(ok = false, error = "connect_failed"), e.copy(host = "192.0.2.11"))
        assertEquals(null, status(c.get()))
    }

    /** The value under [label], null while its row is hidden. */
    private fun info(a: android.app.Activity, label: String): String? {
        val row = walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.toString() == label }.parent as android.view.ViewGroup
        return (row.getChildAt(1) as TextView).text.toString().takeIf { row.visibility == View.VISIBLE }
    }

    private val answer = HealthReport(ok = true, llm = false, asrModel = "parakeet-en", models = dev.murmur.core.ServerModelNames(
        speech = dev.murmur.core.ServerModelName("parakeet-en", "Parakeet 0.6B (English)"),
        languages = mapOf("he" to dev.murmur.core.ServerModelName("zipformer-he", "Zipformer Hebrew")),
    ))

    @Test fun theServerPageNamesTheModelsOfTheServerInItsFields() {
        val model = "Speech model in use"
        app.dev.save(app.dev.load().copy(host = "100.64.0.10"))
        val e = app.dev.load().effective()
        assertEquals("not asked yet", null, info(launch(), model))
        app.serverHealth.record(e, answer, System.currentTimeMillis())
        val c = controller()
        val a = c.get()
        assertEquals("Parakeet 0.6B (English) · Hebrew: Zipformer Hebrew", info(a, model))
        assertEquals("it runs no AI", null, info(a, "AI model in use"))
        // Another address typed: not that server's model; typed back, it is again.
        field(a, "Address").setText("100.64.0.11")
        assertEquals(null, info(a, model))
        field(a, "Address").setText("100.64.0.10")
        assertEquals("Parakeet 0.6B (English) · Hebrew: Zipformer Hebrew", info(a, model))
        // A Test of the typed address names that one's.
        field(a, "Address").setText("100.64.0.11")
        app.serverHealth.record(e.copy(host = "100.64.0.11"), HealthReport(ok = true, asrModel = "whisper-small"), System.currentTimeMillis())
        field(a, "Address").setText(field(a, "Address").text)
        assertEquals("whisper-small", info(a, model))
        // Unreachable now.
        field(a, "Address").setText("100.64.0.10")
        app.serverHealth.record(e, HealthReport(ok = false, error = "connect_failed"), System.currentTimeMillis())
        c.pause().resume()
        assertEquals(null, info(a, model))
    }

    /** D254: contacts of the router in, what each page says out. The app's own older probe never wins. */
    @Test fun everyPageFollowsTheRoutersNewestContact() {
        app.dev.save(app.dev.load().copy(host = "100.64.0.10"))
        val real = app.routerHealth
        var contact: HealthReport? = null
        app.routerHealth = { contact }
        try {
            app.serverHealth.record(app.dev.load().effective(), answer, System.currentTimeMillis())
            val c = controller()
            val shown = {
                c.pause().resume()
                Triple(status(c.get()) ?: error(c.get(), "Key"), info(c.get(), "Speech model in use"), app.serverModels().speech?.name)
            }
            val name = "Parakeet 0.6B (English)"
            assertEquals(Triple("Connected", "$name · Hebrew: Zipformer Hebrew", name), shown())
            val down = HealthReport(ok = false, error = "connect_failed", checkedAtMs = 1)
            val table = listOf(
                down to Triple("Can't reach the Murmur server.", null, null),
                answer to Triple("Connected", "$name · Hebrew: Zipformer Hebrew", name),
                down.copy(error = "auth_failed") to Triple("This server asks for a key.", null, null),
            )
            for ((h, want) in table) { contact = h; assertEquals(want, shown()) }
            assertEquals("Hebrew isn't known of a server that is down", null, app.functionsSetup().serverHebrew)
        } finally { app.routerHealth = real }
    }

    private fun press(a: android.app.Activity, text: String) { walk(a.window.decorView).first { it is Button && it.text.toString() == text }.performClick(); idle() }

    /** The form as Connect would test it. */
    private fun typed(address: String, a: android.app.Activity = launch()): Pair<EnginesActivity, dev.murmur.data.DevSettings> {
        field(a, "Address").setText(address)
        val stored = app.dev.load()
        val parts = dev.murmur.data.ServerAddress.parse(address, dev.murmur.data.ServerAddress.Parts(stored.host, stored.port.toString()))
        return a as EnginesActivity to stored.copy(host = parts.host, port = parts.port.toInt())
    }

    /** The real button; its probe is native, so here it only fails, and nothing is saved. */
    @Test fun connectAsksTheServerAndSavesNothingWithoutAnAnswer() {
        val (a, _) = typed("murmur.example")
        walk(a.window.decorView).first { it is Button && it.text.toString() == "Connect" }.performClick()
        assertEquals("Connecting…", status(a))
        val until = System.currentTimeMillis() + 10_000
        while (status(a) == "Connecting…" && System.currentTimeMillis() < until) { Thread.sleep(10); org.robolectric.shadows.ShadowLooper.idleMainLooper() }
        assertFalse(status(a) == "Connecting…")
        assertEquals("", app.dev.load().host)
        field(a, "Address").setText("")
        press(a, "Connect")
        assertEquals("Type the server's address.", error(a, "Address"))
    }

    @Test fun aServerThatAnswersIsSaved() {
        val (a, s) = typed("https://murmur.example:8443")
        a.connected(s, HealthReport(ok = true))
        assertEquals("https://murmur.example" to 8443, app.dev.load().run { host to port })
        assertFalse("opened by itself: it stays", a.isFinishing)
        // Opened for a job: closes, and the job's page picks it.
        val place = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.forPlace(ctx, Engine.SERVER, Fn.CLEANUP)).setup().visible().get()
        val (b, t) = typed("other.example", place)
        b.connected(t, HealthReport(ok = true))
        assertTrue(b.isFinishing)
        assertEquals(android.app.Activity.RESULT_OK, shadowOf(b).resultCode)
        assertEquals("other.example" to 7313, app.dev.load().run { host to port })
    }

    @Test fun noAnswerAsksBeforeSaving() {
        val (a, s) = typed("murmur.example")
        fun dialog() = ShadowAlertDialog.getLatestAlertDialog() as AlertDialog
        a.connected(s, HealthReport(ok = false, error = "connect_failed"))
        assertEquals("No answer. Save anyway?", shadowOf(dialog()).title.toString())
        dialog().getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        assertEquals("", app.dev.load().host)
        a.connected(s, HealthReport(ok = false, error = "timeout"))
        dialog().getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
        assertEquals("murmur.example", app.dev.load().host)
        assertFalse("it didn't connect: nothing to pick", a.isFinishing)
        // An answer for what was typed before counts for nothing.
        field(a, "Address").setText("other.example")
        a.connected(s, HealthReport(ok = true))
        assertEquals("murmur.example", app.dev.load().host)
    }

    /** An address Connect got no answer from is saved only by "Save anyway". */
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w411dp-h891dp-notnight-xxhdpi") @Test fun anAddressWithoutAnAnswerIsNeverSavedByLeaving() {
        app.dev.save(app.dev.load().copy(host = "old.example"))
        val c = controller()
        fun dialog() = ShadowAlertDialog.getLatestAlertDialog() as AlertDialog
        val (_, s) = typed("murmur.example", c.get())
        c.get().connected(s, HealthReport(ok = false, error = "connect_failed"))
        dialog().getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        c.pause().resume()
        assertEquals("another app", "old.example", app.dev.load().host)
        c.recreate()
        val a = c.get()
        assertEquals("a rotation", "old.example" to "murmur.example", app.dev.load().host to field(a, "Address").text.toString())
        fun back() { buttons(a).first { it.contentDescription == "Back" }.performClick(); idle() }
        back()
        assertEquals("Not connected. Save anyway?", shadowOf(dialog()).title.toString())
        UiTestKit.draw(dialog().window!!.decorView, "engines-review", "not-connected")
        dialog().cancel(); idle()
        assertFalse("still editing", a.isFinishing)
        back(); dialog().getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        assertTrue(a.isFinishing)
        c.pause()
        assertEquals("discarded", "old.example", app.dev.load().host)
        // The same, saved; and an address never asked about, which leaving saves.
        val b = controller()
        val (_, t) = typed("murmur.example", b.get())
        b.get().connected(t, HealthReport(ok = false, error = "timeout"))
        dialog().getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        buttons(b.get()).first { it.contentDescription == "Back" }.performClick(); idle()
        dialog().getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
        assertEquals("murmur.example" to true, app.dev.load().host to b.get().isFinishing)
        val d = controller()
        val (_, u) = typed("murmur2.example", d.get())
        d.get().connected(u, HealthReport(ok = false, error = "timeout"))
        dialog().getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        field(d.get(), "Address").setText("third.example")
        d.pause()
        assertEquals("third.example", app.dev.load().host)
    }

    /** The key typed for another address is in memory only: without it the saved server's doesn't take its place. */
    @Test fun aRotationKeepsATypedKeyAndARestartNeverSwapsItForTheSavedOne() = withKeys {
        app.dev.save(app.dev.load().copy(host = "old.example", token = "mk-OLD-LEAKCHECK"))
        val c = controller()
        field(c.get(), "Key").setText("mk-NEW-LEAKCHECK")
        val (_, s) = typed("murmur.example", c.get())
        c.get().connected(s.copy(token = "mk-NEW-LEAKCHECK"), HealthReport(ok = false, error = "auth_failed"))
        c.recreate()
        assertEquals("mk-NEW-LEAKCHECK", field(c.get(), "Key").text.toString())
        val state = android.os.Bundle()
        c.pause().stop().saveInstanceState(state)
        assertFalse(state.toString(), "LEAKCHECK" in state.toString())
        val a = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.SERVER)).setup(state).get()
        assertEquals("murmur.example" to "", field(a, "Address").text.toString() to field(a, "Key").text.toString())
        assertEquals("old.example" to "mk-OLD-LEAKCHECK", app.dev.load().run { host to token })
    }

    /** After a rotation too, and what leaving saves is the address alone. */
    @Test fun aKeyFilledInForOneAddressIsNeverSavedForAnother() = withKeys {
        val prefs = ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE)
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", port = 8765, token = "mk-KEPT-LEAKCHECK"))
        prefs.edit().putString("server.host", "old.example.com").commit()
        val c = controller()
        val (_, s) = typed("murmur.example.com:8765", c.get())
        c.get().connected(s, HealthReport(ok = false, error = "auth_failed"))
        c.recreate()
        assertEquals("mk-KEPT-LEAKCHECK", field(c.get(), "Key").text.toString())
        field(c.get(), "Address").setText("other.example.com")
        c.pause()
        assertEquals("other.example.com" to "", app.dev.load().run { host to token })
        assertEquals("kept for its own", "mk-KEPT-LEAKCHECK", app.dev.hiddenToken("murmur.example.com", 8765))
        // A key the person typed stays when the address is corrected.
        val d = controller()
        field(d.get(), "Key").setText("mk-TYPED-LEAKCHECK"); field(d.get(), "Address").setText("third.example.com")
        assertEquals("mk-TYPED-LEAKCHECK", field(d.get(), "Key").text.toString())
    }

    /** Once saved anyway, the address is a saved one: a later edit saves on leaving like any other. */
    @Test fun aKeyTypedAfterSaveAnywayIsSavedOnLeaving() = withKeys {
        val c = controller()
        val (a, s) = typed("murmur.example", c.get())
        a.connected(s, HealthReport(ok = false, error = "timeout"))
        (ShadowAlertDialog.getLatestAlertDialog() as AlertDialog).getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
        field(a, "Key").setText("mk-TYPED-LEAKCHECK")
        c.pause()
        assertEquals("murmur.example" to "mk-TYPED-LEAKCHECK", app.dev.load().run { host to token })
    }

    @Test fun aRefusalNeverReplacesTheSavedServer() {
        app.dev.save(app.dev.load().copy(host = "old.example"))
        val (a, s) = typed("murmur.example")
        a.connected(s, HealthReport(ok = false, error = "auth_failed")); idle()
        assertEquals("old.example", app.dev.load().host)
        assertEquals(null, ShadowAlertDialog.getLatestAlertDialog())
    }

    /** D228: the phone still has the typed server's key, from before the saved one: it is tried, and saved once it works. */
    @Test fun aRefusalWithoutAKeyTriesTheOneKeptForThatServer() = withKeys {
        val prefs = ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE)
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", port = 8765, token = "mk-KEPT-LEAKCHECK"))
        prefs.edit().putString("server.host", "old.example.com").commit()
        assertEquals("another server's is never handed out", "", app.dev.hiddenToken("other.example.com", 8765))
        val (a, s) = typed("murmur.example.com:8765")
        a.connected(s, HealthReport(ok = false, error = "auth_failed"))
        assertEquals("mk-KEPT-LEAKCHECK", field(a, "Key").text.toString())
        assertEquals("old.example.com" to "", app.dev.load().run { host to token })
        // Refused too, and another address typed: that key is not for it, there or on leaving.
        a.connected(s.copy(token = "mk-KEPT-LEAKCHECK"), HealthReport(ok = false, error = "auth_failed"))
        field(a, "Address").setText("other.example.com")
        assertEquals("", field(a, "Key").text.toString())
        field(a, "Address").setText("murmur.example.com:8765")
        a.connected(s, HealthReport(ok = false, error = "auth_failed"))
        a.connected(s.copy(token = "mk-KEPT-LEAKCHECK"), HealthReport(ok = true))
        assertEquals("murmur.example.com" to "mk-KEPT-LEAKCHECK", app.dev.load().run { host to token })
    }

    @Test fun aRefusedKeySaysSoUnderTheKeyAndIsNotSaved() {
        val (a, s) = typed("murmur.example")
        val key = "k".repeat(dev.murmur.data.DevSettings.MIN_TOKEN_LEN)
        field(a, "Key").setText(key)
        val h = HealthReport(ok = false, error = "auth_failed")
        app.serverHealth.record(s.copy(token = key).effective(), h, System.currentTimeMillis())
        a.connected(s.copy(token = key), h)
        assertEquals("This key isn't accepted.", error(a, "Key"))
        assertEquals("", app.dev.load().host)
    }

    @Test fun anAddressWithoutHttpsSaysItIsUnencrypted() {
        val a = launch()
        fun shown() = walk(a.window.decorView).first { (it as? TextView)?.text?.toString() == dev.murmur.data.DevSettingsForm.PLAINTEXT }.visibility == View.VISIBLE
        for ((text, want) in listOf("" to false, "murmur.example" to true, "http://murmur.example" to true, "https://murmur.example" to false)) {
            field(a, "Address").setText(text)
            assertEquals(text, want, shown())
        }
    }

    @Test fun openingAndLeavingWritesNothingWhateverTheAddress() {
        for ((host, port, shown) in listOf(
            Triple("murmur.example", 8443, "murmur.example:8443"), Triple("wss://murmur.example", 7313, "wss://murmur.example"),
            Triple("2001:db8::5", 8443, "[2001:db8::5]:8443"), Triple("", 9000, ""),
        )) {
            app.dev.save(app.dev.load().copy(host = host, port = port))
            val before = ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE).all.toMap()
            val c = controller()
            assertEquals(shown, field(c.get(), "Address").text.toString())
            c.pause().resume()
            buttons(c.get()).first { it.contentDescription == "Back" }.performClick()
            assertTrue(c.get().isFinishing)
            assertEquals(before, ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE).all.toMap())
        }
    }

    private fun drawServer(name: String) {
        app.dev.save(app.dev.load().copy(host = "100.64.0.10"))
        app.serverHealth.record(app.dev.load().effective(), answer, System.currentTimeMillis())
        UiTestKit.shot(launch(), "engines-server-models", "$name.png")
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w411dp-h891dp-notnight-xxhdpi") @Test fun drawServerLight() = drawServer("android-light")

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawServerDark() = drawServer("android-dark")

    @Test fun ownServerAndOpenRouterBadgesCountOnlyTheirSavedSetup() {
        val prev = LiteLLM.check
        dev.murmur.data.FakeCustomAddress.install()
        try { ownServerBadges() } finally { LiteLLM.check = prev; app.engineTests.forget(EnginesActivity.OWN_AI) }
    }

    private fun ownServerBadges() {
        app.dev.saveCloud(cloud = app.dev.load().cloud.copy(customCleanup = dev.murmur.data.CustomCleanupSettings("http://10.0.0.5:4000", "m")))
        val c = controller(Engine.OWN_AI)
        assertNull("not tested", status(c.get()))
        app.engineTests.record(EnginesActivity.OWN_AI, "http://other:4000|no key", true)
        c.pause().resume()
        assertNull("a test of other settings", status(c.get()))
        fun said(error: String): String? {
            app.engineTests.record(EnginesActivity.OWN_AI, "http://10.0.0.5:4000|" + app.cloudKeys.masked(LiteLLM.ID), false, "Failed: $error", error)
            c.pause().resume()
            return status(c.get())
        }
        assertEquals("Can't reach the AI server.", said("connect_failed"))
        assertEquals("Failed: cert_untrusted", said("cert_untrusted"))
        assertNull("said under the key", said("auth_failed"))
        assertEquals("This key isn't accepted.", error(c.get(), "Key"))
    }

    /** D228: after a restore the saved key is another server's: the check says so and asks that server nothing. */
    @Test fun aServerTheSavedKeyIsNotForIsSaidNotAsked() {
        val prev = LiteLLM.check
        dev.murmur.data.FakeCustomAddress.install(); dev.murmur.data.FakeAndroidKeystore.install()
        try {
            app.cloudKeys.set(LiteLLM.ID, "sk-LEAKCHECK", "https://ai.example.com/v1")
            val m = launch(Engine.OWN_AI).ownModels("https://old.example.com/v1", null)
            assertEquals("Failed: " + dev.murmur.data.CloudPage.KEY_FOR_ANOTHER_ADDRESS, dev.murmur.data.CloudText.customModelsLine(m))
        } finally { LiteLLM.check = prev; dev.murmur.data.FakeAndroidKeystore.remove() }
    }

    /** Leaves the Murmur server's page after [edit] with Back, or with Home, back and Home again: each saves twice. */
    private fun leaves(edit: (android.app.Activity) -> Unit) = listOf<() -> android.app.Activity>(
        { controller().also { c -> edit(c.get()); buttons(c.get()).first { it.contentDescription == "Back" }.performClick(); c.pause() }.get() },
        { controller().also { c -> edit(c.get()); c.pause().resume().pause() }.get() },
    )

    /** D228: a restored backup named another Murmur server; with the old address typed back its key is back too. */
    @Test fun theOldMurmurAddressTypedBackKeepsItsKey() {
        dev.murmur.data.FakeAndroidKeystore.install()
        try {
            for (leave in leaves { field(it, "Address").setText("murmur.example.com:8765") }) {
                app.dev.save(app.dev.load().copy(host = "murmur.example.com", port = 8765, token = "mk-LEAKCHECK"))
                // What a restore does: the address only.
                ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE).edit().putString("server.host", "old.example.com").commit()
                assertEquals("", field(launch(), "Key").text.toString())
                val a = leave()
                assertEquals("mk-LEAKCHECK", app.dev.load().token)
                assertEquals("the form shows it", "mk-LEAKCHECK", field(a, "Key").text.toString())
            }
        } finally { dev.murmur.data.FakeAndroidKeystore.remove() }
    }

    @Test fun anEmptiedTokenFieldRemovesTheKey() {
        dev.murmur.data.FakeAndroidKeystore.install()
        try {
            for (leave in leaves { field(it, "Key").setText("") }) {
                app.dev.save(app.dev.load().copy(host = "murmur.example.com", port = 8765, token = "mk-LEAKCHECK"))
                leave()
                assertFalse(ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE).contains("server.token_sealed"))
            }
        } finally { dev.murmur.data.FakeAndroidKeystore.remove() }
    }

    /** D207: the list shows the quiet checks' results; "Checking…" only while nothing is known yet. */
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun theListShowsQuietCheckResults() {
        val prev = LiteLLM.check
        dev.murmur.data.FakeCustomAddress.install()
        try { quietCheckResults() } finally { LiteLLM.check = prev; app.engineTests.forget(OpenRouter.NAME); app.engineTests.forget(EnginesActivity.OWN_AI) }
    }

    private fun quietCheckResults() {
        app.dev.save(app.dev.load().copy(host = "100.64.0.10"))
        app.dev.saveCloud(cloud = app.dev.load().cloud.copy(customCleanup = dev.murmur.data.CustomCleanupSettings("http://10.0.0.5:4000", "m")))
        // A stored OpenRouter key without the Keystore Robolectric lacks: only has() needs to see it.
        ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE).edit()
            .putString(dev.murmur.data.CloudKeyStore.PREFIX + OpenRouter.ID, "sealed").commit()
        val running = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val check = Thread { app.engineTests.quietly(OpenRouter.NAME) { running.countDown(); release.await() } }.apply { start() }
        running.await()
        val c = controller(null)
        assertEquals("${OpenRouter.NAME}, Checking…", rowTitled(c.get(), OpenRouter.NAME).contentDescription)
        UiTestKit.shot(c.get(), "engines-check", "checking.png")
        app.engineTests.record(OpenRouter.NAME, app.cloudKeys.masked(OpenRouter.ID), true)
        release.countDown(); check.join()
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = true), System.currentTimeMillis())
        app.engineTests.record(EnginesActivity.OWN_AI, "http://10.0.0.5:4000|" + app.cloudKeys.masked(LiteLLM.ID), true)
        c.pause().resume()
        for (e in listOf(EnginesActivity.SERVER, EnginesActivity.OWN_AI, OpenRouter.NAME)) assertEquals("$e, Connected", rowTitled(c.get(), e).contentDescription)
        UiTestKit.shot(c.get(), "engines-check", "connected.png")
    }

    @Test fun typedKeysNeverReachTheA11yTree() {
        assertFalse("The key not in saved state", field(launch(), "Key").isSaveEnabled)
        val own = launch(Engine.OWN_AI)
        assertFalse(field(own, "Key").isSaveEnabled)
        field(own, "Key").setText("sk-SUPERSECRET-own")
        val a = launch(Engine.OPENROUTER)
        val key = field(a, "API key")
        key.setText("sk-or-SUPERSECRET-0123")
        assertFalse("OpenRouter key not in saved state", key.isSaveEnabled)
        for (page in listOf(own, a)) for (b in walk(page.window.decorView).filter { it is Button && it.text == "Show" }) b.performClick()
        for (v in walk(own.window.decorView) + walk(a.window.decorView)) {
            val n = v.createAccessibilityNodeInfo()
            val strings = listOf(n.text, n.contentDescription, n.hintText, n.stateDescription, n.error).map { it?.toString() }
            assertFalse(v.javaClass.simpleName, strings.any { it?.contains("SUPERSECRET") == true })
            val ev = AccessibilityEvent.obtain(AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED)
            v.onInitializeAccessibilityEvent(ev); v.dispatchPopulateAccessibilityEvent(ev)
            assertFalse(ev.text.any { it?.contains("SUPERSECRET") == true })
        }
        // Robolectric has no AndroidKeyStore, so the page reports it (never with the key) instead of crashing.
        a.openRouterAnswered("sk-or-SUPERSECRET-0123", CloudKeyInfo()); idle()
        assertFalse(UiTestKit.a11yStrings(a).any { it.contains("SUPERSECRET") })
        assertTrue(error(a, "API key"), error(a, "API key")!!.startsWith("Could not store the key"))
    }

    @Test fun everyOldWayInLandsHere() {
        fun opens(a: android.app.Activity) = assertEquals(EnginesActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
        // Settings → Engines.
        val s = UiTestKit.settingsTab()
        rowTitled(s, EnginesActivity.TITLE).performClick(); opens(s)
        // The list's own AI server row (the provider switch above it no longer hides it, D193).
        val c = launch(null)
        rowTitled(c, EnginesActivity.OWN_AI).performClick()
        assertEquals(Engine.OWN_AI, EnginesActivity.engineOf(shadowOf(c).nextStartedActivity))
        // The cloud settings are on OpenRouter's one page.
        val o = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.modelsAndLimits(ctx)).setup().get()
        assertEquals(OpenRouter.NAME, o.title.toString())
        // A job's page with a place that isn't set up.
        val f = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, dev.murmur.data.Functions.Fn.CLEANUP)).setup().visible().get()
        rowTitled(f, EnginesActivity.SERVER).performClick(); opens(f)
        // Server & diagnostics → Server (an old link).
        DeveloperActivity.open(s, DevPages.Page.SERVER)
        assertEquals(Engine.SERVER, EnginesActivity.engineOf(shadowOf(s).nextStartedActivity))
    }

    private fun withKeys(test: () -> Unit) {
        val prev = LiteLLM.check
        dev.murmur.data.FakeCustomAddress.install(); dev.murmur.data.FakeAndroidKeystore.install()
        try { test() } finally {
            LiteLLM.check = prev; dev.murmur.data.FakeAndroidKeystore.remove()
            app.engineTests.forget(OpenRouter.NAME); app.engineTests.forget(EnginesActivity.OWN_AI)
        }
    }

    private fun dialog() = org.robolectric.shadows.ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing }
    private fun answer(which: Int) { dialog()!!.getButton(which).performClick(); idle() }

    /** The saved key stays until OpenRouter took the new one, or the person said so. */
    @Test fun anOpenRouterKeyIsSavedOnlyByConnect() = withKeys {
        app.cloudKeys.set(OpenRouter.ID, "sk-or-old-1111")
        val a = launch(Engine.OPENROUTER)
        assertTrue("Saved: ••••1111" in texts(a))
        fun typed(k: String, error: String?) { field(a, "API key").setText(k); a.openRouterAnswered(k, CloudKeyInfo(error = error)); idle() }
        typed("sk-or-bad-2222", "auth_failed")
        assertEquals("This key isn't accepted.", error(a, "API key"))
        assertEquals("sk-or-old-1111", app.cloudKeys.get(OpenRouter.ID))
        typed("sk-or-new-3333", "timeout")
        assertEquals("No answer. Save anyway?", shadowOf(dialog()).title.toString())
        answer(DialogInterface.BUTTON_NEGATIVE)
        assertEquals("sk-or-old-1111", app.cloudKeys.get(OpenRouter.ID))
        typed("sk-or-new-3333", "timeout"); answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals("sk-or-new-3333", app.cloudKeys.get(OpenRouter.ID))
        typed("sk-or-new-4444", null)
        assertEquals("sk-or-new-4444" to "", app.cloudKeys.get(OpenRouter.ID) to field(a, "API key").text.toString())
        assertEquals("Connected", status(a))
        assertFalse(a.isFinishing)
    }

    @Test fun connectClosesAPageOpenedForAJob() = withKeys {
        fun page(e: Engine, f: Fn = Fn.CLEANUP) = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.forPlace(ctx, e, f)).setup().visible().get()
        val a = page(Engine.OPENROUTER)
        field(a, "API key").setText("sk-or-new-1111")
        a.openRouterAnswered("sk-or-new-1111", CloudKeyInfo()); idle()
        assertTrue(a.isFinishing)
        assertEquals(android.app.Activity.RESULT_OK, shadowOf(a).resultCode)
        val b = page(Engine.OWN_AI)
        field(b, "Address").setText("http://10.0.0.5:4000")
        b.ownServerTested("http://10.0.0.5:4000/v1", null, CustomModels(models = listOf("example-chat"))); idle()
        assertTrue(b.isFinishing)
        assertEquals("example-chat", app.dev.load().cloud.customCleanup.model)
        // Read aloud asks for its own model: an address is all it needs here.
        val c = page(Engine.OWN_AI, Fn.READ_ALOUD)
        c.ownServerTested("http://10.0.0.5:4000/v1", null, CustomModels()); idle()
        assertTrue(c.isFinishing)
    }

    /** The server answered, but it reads aloud only for a key. */
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w411dp-h891dp-notnight-xxhdpi") @Test fun aJobThatStillNeedsAKeyKeepsThePageOpenAndSaysSo() {
        val place = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.forPlace(ctx, Engine.SERVER, Fn.READ_ALOUD)).setup().visible().get()
        val (a, s) = typed("murmur.example", place)
        app.serverHealth.record(s.effective(), HealthReport(ok = true), System.currentTimeMillis())
        a.connected(s, HealthReport(ok = true)); idle()
        assertFalse(a.isFinishing)
        assertEquals("murmur.example", app.dev.load().host)
        assertEquals("Read aloud needs a key on the Murmur server.", error(a, "Key"))
        UiTestKit.shot(a, "engines-review", "needs-key.png")
    }

    /** Each check has a router of its own: Connect works while the engine still loads, and never lends it a key that isn't saved. */
    @Test fun connectAsksOpenRouterWithTheTypedKeyElseTheSavedOne() = withKeys {
        val asked = java.util.concurrent.CopyOnWriteArrayList<String>()
        val ask = EnginesActivity.askOpenRouter
        EnginesActivity.askOpenRouter = { asked += it; CloudKeyInfo(error = "auth_failed".takeIf { _ -> it != "sk-or-old-1111" }) }
        try {
            app.cloudKeys.set(OpenRouter.ID, "sk-or-old-1111")
            val a = launch(Engine.OPENROUTER)
            fun connect() {
                press(a, "Connect")
                val until = System.currentTimeMillis() + 10_000
                while (status(a) == "Connecting…" && System.currentTimeMillis() < until) { Thread.sleep(10); org.robolectric.shadows.ShadowLooper.idleMainLooper() }
            }
            connect()
            assertEquals("Connected", status(a))
            field(a, "API key").setText("sk-or-bad-2222")
            connect()
            assertEquals(listOf("sk-or-old-1111", "sk-or-bad-2222"), asked.toList())
            assertEquals("This key isn't accepted.", error(a, "API key"))
            assertEquals("sk-or-old-1111", app.cloudKeys.get(OpenRouter.ID))
        } finally { EnginesActivity.askOpenRouter = ask }
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w411dp-h891dp-notnight-xxhdpi") @Test fun openRouterSaysWhenItsBudgetOrCreditIsUsedUp() = withKeys {
        app.cloudKeys.set(OpenRouter.ID, "sk-or-old-1111")
        val a = launch(Engine.OPENROUTER)
        fun left(usd: Double?): String? { a.openRouterAnswered(null, CloudKeyInfo(limitRemaining = usd)); idle(); return status(a) }
        assertEquals("Connected", left(null)); assertEquals("Connected", left(20.0))
        assertEquals("Connected · $0.40 credit left", left(0.4))
        assertEquals("This key has no credit left.", left(0.0))
        val usage = app.dev.cloudUsageJson
        try {
            app.dev.cloudUsageJson = dev.murmur.data.CloudUsage(java.time.YearMonth.now(java.time.ZoneOffset.UTC).toString(),
                listOf(dev.murmur.data.CloudUsage.ProviderUsage(OpenRouter.ID, costUsd = 5.0))).toJson().toString()
            app.dev.saveCloud(cloud = app.dev.load().cloud.copy(monthlyBudgetUsd = 4.99))
            assertEquals("Budget reached. OpenRouter is paused until next month.", left(20.0))
            UiTestKit.shot(a, "engines-review", "budget-reached.png")
            app.dev.saveCloud(cloud = app.dev.load().cloud.copy(monthlyBudgetUsd = 6.0))
            assertEquals("Connected", left(20.0))
        } finally { app.dev.cloudUsageJson = usage }
    }

    /** The answer to Connect belongs to the page before the rotation: the new page asks again. */
    @Test fun aRotationDuringConnectAsksAgain() = withKeys {
        val asked = java.util.concurrent.CopyOnWriteArrayList<String>()
        val go = java.util.concurrent.CountDownLatch(1)
        fun answered(a: android.app.Activity) {
            val until = System.currentTimeMillis() + 10_000
            while (status(a) == "Connecting…" && System.currentTimeMillis() < until) { Thread.sleep(10); org.robolectric.shadows.ShadowLooper.idleMainLooper() }
            assertEquals("Connected", status(a))
        }
        val ask = EnginesActivity.askOpenRouter
        EnginesActivity.askOpenRouter = { asked += it; go.await(); CloudKeyInfo() }
        try {
            val c = controller(Engine.OPENROUTER)
            field(c.get(), "API key").setText("sk-or-new-1111")
            press(c.get(), "Connect")
            c.recreate()
            assertEquals("Connecting…", status(c.get()))
            go.countDown()
            answered(c.get())
            assertEquals(listOf("sk-or-new-1111", "sk-or-new-1111"), asked.toList())
            assertEquals("sk-or-new-1111", app.cloudKeys.get(OpenRouter.ID))
        } finally { go.countDown(); EnginesActivity.askOpenRouter = ask }
        // The Murmur server's page too: what it answers is saved, and Back has nothing to ask.
        val goOn = java.util.concurrent.CountDownLatch(1)
        val probe = EnginesActivity.askServer
        EnginesActivity.askServer = { _, _ -> goOn.await(); HealthReport(ok = true) }
        try {
            val d = controller()
            typed("murmur.example", d.get())
            press(d.get(), "Connect")
            d.recreate()
            goOn.countDown()
            answered(d.get())
            assertEquals("murmur.example", app.dev.load().host)
            buttons(d.get()).first { it.contentDescription == "Back" }.performClick(); idle()
            assertTrue(d.get().isFinishing && dialog() == null)
        } finally { goOn.countDown(); EnginesActivity.askServer = probe }
    }

    /** What was typed for the AI server or OpenRouter is saved by Connect only, so leaving asks and a rotation keeps it. */
    @Test fun leavingTheAiServerOrOpenRouterNeverDropsWhatWasTyped() = withKeys {
        fun back(a: android.app.Activity) { buttons(a).first { it.contentDescription == "Back" }.performClick(); idle() }
        fun asked() = dialog()?.let { shadowOf(it).title.toString() }
        app.dev.saveCloud(cloud = app.dev.load().cloud.copy(customCleanup = dev.murmur.data.CustomCleanupSettings("http://10.0.0.5:4000", "m").withConsent(1)))
        launch(Engine.OWN_AI).let { back(it); assertTrue("nothing typed", it.isFinishing) }
        val c = controller(Engine.OWN_AI)
        field(c.get(), "Address").setText("https://ai.example.com/v1"); field(c.get(), "Key").setText("sk-own-LEAKCHECK")
        c.get().ownServerTested("https://ai.example.com/v1", "sk-own-LEAKCHECK", CustomModels(error = "connect_failed")); idle()
        answer(DialogInterface.BUTTON_NEGATIVE)
        c.recreate()
        val a = c.get()
        assertEquals("https://ai.example.com/v1" to "sk-own-LEAKCHECK", field(a, "Address").text.toString() to field(a, "Key").text.toString())
        val state = android.os.Bundle()
        c.saveInstanceState(state)
        assertFalse(state.toString(), "LEAKCHECK" in state.toString())
        val dead = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, Engine.OWN_AI)).setup(state).get()
        assertEquals("https://ai.example.com/v1" to "", field(dead, "Address").text.toString() to field(dead, "Key").text.toString())
        back(a)
        assertEquals("Not connected. Save anyway?", asked())
        dialog()!!.cancel(); idle()
        assertFalse(a.isFinishing)
        back(a); answer(DialogInterface.BUTTON_POSITIVE)
        assertTrue(a.isFinishing)
        assertEquals("https://ai.example.com/v1" to "sk-own-LEAKCHECK", app.dev.load().cloud.customCleanup.baseUrl to app.cloudKeys.get(LiteLLM.ID))
        val b = launch(Engine.OWN_AI)
        field(b, "Address").setText("not an address")
        back(b)
        assertEquals("Discard changes?", asked())
        answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals(true to "https://ai.example.com/v1", b.isFinishing to app.dev.load().cloud.customCleanup.baseUrl)

        val o = controller(Engine.OPENROUTER)
        field(o.get(), "API key").setText("sk-or-LEAKCHECK")
        o.recreate()
        assertEquals("sk-or-LEAKCHECK", field(o.get(), "API key").text.toString())
        back(o.get())
        assertEquals("Not connected. Save anyway?", asked())
        answer(DialogInterface.BUTTON_NEGATIVE)
        assertEquals(true to false, o.get().isFinishing to app.cloudKeys.has(OpenRouter.ID))
        val p = launch(Engine.OPENROUTER)
        field(p, "API key").setText("sk-or-LEAKCHECK")
        back(p); answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals(true to "sk-or-LEAKCHECK", p.isFinishing to app.cloudKeys.get(OpenRouter.ID))
    }

    @Test fun aKeyCorrectedDuringTheCheckIsNotReplacedByTheEarlierOne() = withKeys {
        val a = launch(Engine.OWN_AI)
        field(a, "Address").setText("http://10.0.0.5:4000"); field(a, "Key").setText("sk-own-right")
        a.ownServerTested("http://10.0.0.5:4000/v1", "sk-own-wrong", CustomModels(models = listOf("m"))); idle()
        assertEquals("", app.dev.load().cloud.customCleanup.baseUrl)
        assertFalse(app.cloudKeys.has(LiteLLM.ID))
        assertEquals("sk-own-right", field(a, "Key").text.toString())
    }

    @Test fun theAiServerPageKeepsWhatWorked() = withKeys {
        app.cloudKeys.set(LiteLLM.ID, "sk-own-1111", "http://10.0.0.5:4000")
        app.dev.saveCloud(cloud = app.dev.load().cloud.copy(customCleanup = dev.murmur.data.CustomCleanupSettings("http://10.0.0.5:4000", "m").withConsent(1)))
        val a = launch(Engine.OWN_AI)
        assertTrue(dev.murmur.data.CloudText.HTTP_WARNING in texts(a).toString())
        assertEquals("http://10.0.0.5:4000", field(a, "Address").text.toString())
        // Another address without an answer: asked, and only then saved, with the key typed for it.
        field(a, "Address").setText("https://ai.example.com/v1"); field(a, "Key").setText("sk-own-2222")
        fun saved() = app.dev.load().cloud.customCleanup.baseUrl to app.cloudKeys.get(LiteLLM.ID)
        a.ownServerTested("https://ai.example.com/v1", "sk-own-2222", CustomModels(error = "connect_failed")); idle()
        answer(DialogInterface.BUTTON_NEGATIVE)
        assertEquals("http://10.0.0.5:4000" to "sk-own-1111", saved())
        assertEquals("Can't reach the AI server.", status(a))
        a.ownServerTested("https://ai.example.com/v1", "sk-own-2222", CustomModels(error = "connect_failed")); idle()
        answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals("https://ai.example.com/v1" to "sk-own-2222", saved())
        assertEquals("the model stays", "m", app.dev.load().cloud.customCleanup.model)
        field(a, "Key").setText("sk-own-3333")
        a.ownServerTested("https://ai.example.com/v1", "sk-own-3333", CustomModels(error = "auth_failed")); idle()
        assertEquals("This key isn't accepted.", error(a, "Key"))
        assertEquals("sk-own-2222", saved().second)
    }

    @Test fun thePlacesFitTheLargestFont() {
        RuntimeEnvironment.setQualifiers("w360dp-h640dp"); RuntimeEnvironment.setFontScale(2f)
        try { for (e in Engine.entries - Engine.OFF) UiTestKit.assertTouchTargets(launch(e), "${e.name}, largest font") } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    /** UX A6: no Save button; the page saves on leaving like every settings page. */
    @Test fun serverPageHasNoSaveButton() {
        val a = launch()
        assertFalse(walk(a.window.decorView).filterIsInstance<Button>().any { it.text.toString() == "Save" })
    }

    @Test fun backgroundingKeepsValidEdits() {
        val c = controller()
        field(c.get(), "Address").setText("murmur.example:7402")
        c.pause()
        assertEquals("typed but not confirmed with Save, still kept", 7402, app.dev.load().port)
    }

    @Test fun backWithValidEditsSavesAndCloses() {
        val a = launch()
        field(a, "Address").setText("murmur.example:7403")
        buttons(a).first { it.contentDescription == "Back" }.performClick()
        assertEquals(7403, app.dev.load().port)
        assertTrue(a.isFinishing)
    }

    @Test fun backWithInvalidEditsAsksInsteadOfDropping() {
        val before = app.dev.load().port
        val c = controller()
        val a = c.get()
        field(a, "Address").setText("murmur.example:0")
        buttons(a).first { it.contentDescription == "Back" }.performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog() as AlertDialog
        assertTrue(d.isShowing)
        assertFalse("not closed behind the user's back", a.isFinishing)
        c.pause()
        assertEquals("an invalid value is never written", before, app.dev.load().port)
    }

    @Test fun keyboardNextGoesFromAddressToKeyThenDone() {
        val a = launch()
        val address = field(a, "Address"); val key = field(a, "Key")
        assertEquals(EditorInfo.IME_ACTION_NEXT, address.imeOptions and EditorInfo.IME_MASK_ACTION)
        assertEquals(EditorInfo.IME_ACTION_DONE, key.imeOptions and EditorInfo.IME_MASK_ACTION)
        address.requestFocus()
        // A hardware / IME Enter takes the same path.
        address.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
        address.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER))
        assertTrue(key.hasFocus())
        key.onEditorAction(EditorInfo.IME_ACTION_DONE)
        assertFalse("Done leaves the form", key.hasFocus())
    }

    /** v1.2.0 bug: a line above the fields came and went while typing, moving them. */
    @Test fun theStatusLineKeepsItsPlaceWhileYouType() {
        app.dev.save(app.dev.load().copy(host = "192.0.2.10"))
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = true), System.currentTimeMillis())
        val a = launch()
        val line = walk(a.window.decorView).first { (it as? TextView)?.text?.toString() == "Connected" }
        field(a, "Address").setText("192.0.2.1")
        assertEquals(View.INVISIBLE, line.visibility)
    }

    /** The pin is seen without opening More once there is one, and an error in More opens it. */
    @Test fun aStoredPinShowsAndAnErrorInMoreOpensIt() {
        fun shown(a: android.app.Activity, label: String) = generateSequence(field(a, label) as View) { it.parent as? View }.all { it.visibility == View.VISIBLE }
        val a = launch()
        assertFalse(shown(a, "Certificate pin"))
        app.dev.save(app.dev.load().copy(host = "https://murmur.example", tlsPinSha256 = "ab".repeat(32)))
        val b = launch()
        assertTrue(shown(b, "Certificate pin"))
        field(b, "Time limit to connect (seconds)").setText("0.05")
        assertFalse(shown(b, "Time limit to connect (seconds)"))
        press(b, "Connect")
        assertTrue(shown(b, "Time limit to connect (seconds)"))
    }

    /** Who only got an address and a key has no server to type a command on. */
    @Test fun theKeysHelpSaysWhereItComesFrom() {
        val t = texts(launch())
        assertTrue(t.toString(), "You get this with the address." in t)
        assertFalse(t.any { "keys add" in it })
    }

    @Test fun timeLimitsAreInSeconds() {
        app.dev.save(app.dev.load().copy(host = "192.0.2.10", connectTimeoutMs = 2_500, commitTimeoutBaseMs = 10_000))
        val c = controller()
        val (connect, text) = listOf("Time limit to connect (seconds)", "Time limit for the text (seconds)").map { field(c.get(), it) }
        assertEquals("2.5" to "10", connect.text.toString() to text.text.toString())
        connect.setText("3."); text.setText("0,75")
        c.pause()
        assertEquals(3_000L to 750L, app.dev.load().run { connectTimeoutMs to commitTimeoutBaseMs })
        for (wrong in listOf("11", "NaN", "", "a")) {
            connect.setText(wrong)
            assertEquals(wrong, "0.1 to 10 seconds.", error(c.get(), "Time limit to connect (seconds)"))
            c.resume()
            assertEquals("what was typed stays", wrong, connect.text.toString())
            c.pause()
        }
        assertEquals(3_000L, app.dev.load().connectTimeoutMs)
    }

    /** What the page's button says, and whether it is the filled one. */
    private fun main(a: android.app.Activity) = walk(a.window.decorView).filterIsInstance<Button>()
        .single { UiTestKit.visible(it) && it.text.toString() in listOf(EnginesActivity.CONNECT, EnginesActivity.CHECK) }.text.toString()

    @Test fun connectedAndUnchangedItOnlyChecks() = withKeys {
        app.dev.save(app.dev.load().copy(host = "192.0.2.10"))
        val c = controller()
        assertEquals("not asked yet", "Connect", main(c.get()))
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = true), System.currentTimeMillis())
        c.pause().resume()
        assertEquals("Check connection", main(c.get()))
        field(c.get(), "Address").setText("192.0.2.11")
        assertEquals("Connect", main(c.get()))
        field(c.get(), "Address").setText("192.0.2.10")
        assertEquals("Check connection", main(c.get()))
        field(c.get(), "Key").setText("a-new-key-0123456789")
        assertEquals("Connect", main(c.get()))

        val own = launch(Engine.OWN_AI) as EnginesActivity
        field(own, "Address").setText("https://ai.example.com/v1")
        assertEquals("Connect", main(own))
        own.ownServerTested("https://ai.example.com/v1", null, CustomModels(models = listOf("example-chat"))); idle()
        assertEquals("Check connection", main(own))
        // A model that was typed stays, whatever the server lists, and nothing is written.
        app.dev.saveCloud(cloud = dev.murmur.data.CloudPage.withCustom(app.dev.load()) { copy(model = "in-house") }.cloud)
        val before = app.dev.load()
        own.ownServerTested("https://ai.example.com/v1", null, CustomModels(models = listOf("example-chat"))); idle()
        assertEquals(before, app.dev.load())
        field(own, "Key").setText("sk-own-1")
        assertEquals("Connect", main(own))
        field(own, "Key").setText("")
        field(own, "Address").setText("https://other.example.com/v1")
        assertEquals("Connect", main(own))
        app.engineTests.forget(EnginesActivity.OWN_AI)

        val or = launch(Engine.OPENROUTER) as EnginesActivity
        assertEquals("Connect", main(or))
        field(or, "API key").setText("sk-or-1")
        or.openRouterAnswered("sk-or-1", CloudKeyInfo()); idle()
        assertEquals("Check connection", main(or))
        field(or, "API key").setText("sk-or-2")
        assertEquals("Connect", main(or))
        app.engineTests.forget(OpenRouter.NAME)
    }

    @Test fun aServerThatIsSavedAnywayHasNotTheModelsOfTheOneBefore() = withKeys {
        val a = launch(Engine.OWN_AI) as EnginesActivity
        field(a, "Address").setText("https://ai.example.com/v1")
        a.ownServerTested("https://ai.example.com/v1", null, CustomModels(models = listOf("example-chat", "example-large"))); idle()
        fun listed() = dialog()?.listView?.adapter?.let { l -> (0 until l.count).map { l.getItem(it).toString() } }.orEmpty()
        UiTestKit.rowTitled(a, "Model").performClick(); idle()
        assertTrue("example-large" in listed())
        dialog()!!.dismiss()
        field(a, "Address").setText("https://other.example.com/v1")
        a.ownServerTested("https://other.example.com/v1", null, CustomModels(error = "connect_failed")); idle()
        answer(DialogInterface.BUTTON_POSITIVE)
        assertEquals("https://other.example.com/v1", app.dev.load().cloud.customCleanup.baseUrl)
        UiTestKit.rowTitled(a, "Model").performClick(); idle()
        assertFalse("${listed()}", "example-large" in listed())
    }

    @Test fun theOrganizationRowGoesOnceAServerOfOnesOwnIsConnected() {
        fun offered(a: android.app.Activity) = OrgSetupActivity.TITLE in texts(a) || "ORGANIZATION" in texts(a)
        assertTrue(offered(launch()))
        app.dev.save(app.dev.load().copy(host = "192.0.2.10"))
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = true), System.currentTimeMillis())
        assertFalse(offered(launch()))
        // It may be a mistyped address.
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = false, error = "connect_failed"), System.currentTimeMillis() + 1)
        assertTrue(offered(launch()))
    }

    @Suppress("DEPRECATION")
    @Test fun systemBackAsksBeforeTypedTextIsLost() {
        val a = launch()
        field(a, "Address").setText("murmur.example:99999")
        a.onBackPressed(); idle()
        assertFalse(a.isFinishing)
        assertTrue(org.robolectric.shadows.ShadowAlertDialog.getLatestAlertDialog().isShowing)
    }
}
