package dev.murmur.ui

import android.app.AlertDialog
import android.content.Intent
import android.view.KeyEvent
import android.view.View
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

    /** A card's header row: its one TalkBack stop ("Murmur server, Not set up. …"). */
    private fun header(a: android.app.Activity, engine: String): View =
        walk(a.window.decorView).first { it.isAccessibilityHeading && it.contentDescription?.startsWith("$engine, ") == true }

    @Test fun aCompactListOfFourEnginesEachWithAStatus() {
        val a = launch(null)
        assertEquals(EnginesActivity.TITLE, a.title.toString())
        val t = texts(a)
        for (gone in listOf("Host or IP", "OpenRouter API key", "Speech model")) assertFalse("no forms on the list: $gone", gone in t)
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
            Engine.DEVICE to listOf("Speech model", "Hebrew model", "AI cleanup model", "Whisper", "Parakeet"),
            Engine.SERVER to listOf("Host or IP", "Port", "Murmur key", "Test connection"),
            Engine.OWN_AI to listOf("Address", "API key (optional)", "Test connection", "Model"),
            Engine.OPENROUTER to listOf("OpenRouter API key", "Save key", "Test", "Consent", EnginesActivity.MODELS_AND_LIMITS),
        )
        for ((e, want) in wants) {
            val a = launch(e)
            val name = EnginesActivity.nameOf(e)
            assertEquals(name, a.title.toString())
            val t = texts(a)
            for (w in want) assertTrue("$name: $w in $t", w in t)
            assertEquals("$name announces its status", View.ACCESSIBILITY_LIVE_REGION_POLITE, header(a, name).accessibilityLiveRegion)
            UiTestKit.assertTouchTargets(a, name)
        }
        for (e in listOf(Engine.OWN_AI, Engine.OPENROUTER)) {
            val name = EnginesActivity.nameOf(e)
            assertTrue(header(launch(e), name).contentDescription.startsWith("$name, Not set up"))
        }
    }

    @Test fun serverBadgeFollowsTheLastProbeOfTheSavedServer() {
        // No token: Robolectric has no AndroidKeyStore to seal one.
        app.dev.save(app.dev.load().copy(host = "100.64.0.10"))
        val c = controller()
        assertTrue(header(c.get(), EnginesActivity.SERVER).contentDescription.startsWith("Murmur server, Not tested"))
        val e = app.dev.load().effective()
        app.serverHealth.record(e, HealthReport(ok = false, error = "cert_untrusted", message = "100.64.0.10's certificate has expired"), System.currentTimeMillis())
        c.pause().resume()
        val d = header(c.get(), EnginesActivity.SERVER).contentDescription.toString()
        assertTrue(d, d.startsWith("Murmur server, Error: cert_untrusted"))
        assertTrue("the cause is named (D162)", d.contains("certificate has expired"))
        app.serverHealth.record(e, HealthReport(ok = true), System.currentTimeMillis() + 1)
        c.pause().resume()
        assertTrue(header(c.get(), EnginesActivity.SERVER).contentDescription.startsWith("Murmur server, Connected"))
        // A Test of other (unsaved) values never colours this one: it is not known any more.
        app.serverHealth.record(e.copy(host = "100.64.0.11"), HealthReport(ok = false, error = "connect_failed"), System.currentTimeMillis() + 2)
        c.pause().resume()
        assertTrue(header(c.get(), EnginesActivity.SERVER).contentDescription.startsWith("Murmur server, Not tested"))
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
        assertEquals("it runs no AI", null, info(a, "AI cleanup model in use"))
        // Another address typed: not that server's model; typed back, it is again.
        field(a, "Host or IP").setText("100.64.0.11")
        assertEquals(null, info(a, model))
        field(a, "Host or IP").setText("100.64.0.10")
        assertEquals("Parakeet 0.6B (English) · Hebrew: Zipformer Hebrew", info(a, model))
        // A Test of the typed address names that one's.
        field(a, "Host or IP").setText("100.64.0.11")
        app.serverHealth.record(e.copy(host = "100.64.0.11"), HealthReport(ok = true, asrModel = "whisper-small"), System.currentTimeMillis())
        field(a, "Port").setText(field(a, "Port").text)
        assertEquals("whisper-small", info(a, model))
        // Unreachable now.
        field(a, "Host or IP").setText("100.64.0.10")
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
                val badge = header(c.get(), EnginesActivity.SERVER).contentDescription.toString().removePrefix("Murmur server, ").takeWhile { it.isLetter() || it == ' ' }
                Triple(badge, info(c.get(), "Speech model in use"), app.serverModels().speech?.name)
            }
            val name = "Parakeet 0.6B (English)"
            assertEquals(Triple("Connected", "$name · Hebrew: Zipformer Hebrew", name), shown())
            val down = HealthReport(ok = false, error = "connect_failed", checkedAtMs = 1)
            val table = listOf(
                down to Triple("Error", null, null),
                answer to Triple("Connected", "$name · Hebrew: Zipformer Hebrew", name),
                down.copy(error = "auth_failed") to Triple("Error", null, null),
            )
            for ((h, want) in table) { contact = h; assertEquals(want, shown()) }
            assertEquals("Hebrew isn't known of a server that is down", null, app.functionsSetup().serverHebrew)
        } finally { app.routerHealth = real }
    }

    @Test fun theTestLineFollowsTheBadge() {
        app.dev.save(app.dev.load().copy(host = "100.64.0.10"))
        val real = app.routerHealth
        var contact: HealthReport? = null
        app.routerHealth = { contact }
        try {
            val c = controller()
            val line = { walk(c.get().window.decorView).filterIsInstance<TextView>().filter { it.visibility == View.VISIBLE }.map { it.text.toString() } }
            contact = answer
            // The real button; its probe is native, so here it only fails and the router's word stays.
            walk(c.get().window.decorView).first { (it as? TextView)?.text?.toString() == "Test connection" }.performClick()
            assertTrue("Testing 100.64.0.10:${app.dev.load().port}…" in line())
            val until = System.currentTimeMillis() + 10_000
            while (line().any { it.startsWith("Testing ") } && System.currentTimeMillis() < until) { Thread.sleep(10); org.robolectric.shadows.ShadowLooper.idleMainLooper() }
            val good = dev.murmur.core.DevText.probe(answer)
            assertTrue(good, good in line())
            // A dictation fails: the line no longer says it works.
            contact = HealthReport(ok = false, error = "connect_failed")
            c.pause().resume()
            assertFalse(good in line())
            val bad = dev.murmur.core.DevText.probe(contact!!)
            assertEquals("the saved server's row and the test line", 2, line().count { it == bad })
            // Another address typed: nothing is known about it; the row stays the saved server's.
            field(c.get(), "Host or IP").setText("100.64.0.11")
            assertEquals(1, line().count { it == bad })
            // Its own Test names it.
            val other = app.dev.load().copy(host = "100.64.0.11")
            app.serverHealth.record(other.effective(), answer, System.currentTimeMillis())
            field(c.get(), "Host or IP").setText("100.64.0.10")
            field(c.get(), "Host or IP").setText("100.64.0.11")
            assertTrue("100.64.0.11:${other.port}: $good" in line())
        } finally { app.routerHealth = real }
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
        val d0 = header(c.get(), EnginesActivity.OWN_AI).contentDescription.toString()
        assertTrue(d0, d0.startsWith("${EnginesActivity.OWN_AI}, Not tested"))
        app.engineTests.record(EnginesActivity.OWN_AI, "http://other:4000|no key", true)
        c.pause().resume()
        assertTrue("a test of other settings", header(c.get(), EnginesActivity.OWN_AI).contentDescription.startsWith("${EnginesActivity.OWN_AI}, Not tested"))
        app.engineTests.record(EnginesActivity.OWN_AI, "http://10.0.0.5:4000|" + app.cloudKeys.masked(LiteLLM.ID), false, "Failed: server not reachable")
        c.pause().resume()
        assertEquals("${EnginesActivity.OWN_AI}, Error: Failed: server not reachable", header(c.get(), EnginesActivity.OWN_AI).contentDescription.toString())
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
            for (leave in leaves { field(it, "Host or IP").setText("murmur.example.com") }) {
                app.dev.save(app.dev.load().copy(host = "murmur.example.com", port = 8765, token = "mk-LEAKCHECK"))
                // What a restore does: the address only.
                ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE).edit().putString("server.host", "old.example.com").commit()
                assertEquals("", field(launch(), "Murmur key").text.toString())
                val a = leave()
                assertEquals("mk-LEAKCHECK", app.dev.load().token)
                assertEquals("the form shows it", "mk-LEAKCHECK", field(a, "Murmur key").text.toString())
            }
        } finally { dev.murmur.data.FakeAndroidKeystore.remove() }
    }

    @Test fun anEmptiedTokenFieldRemovesTheKey() {
        dev.murmur.data.FakeAndroidKeystore.install()
        try {
            for (leave in leaves { field(it, "Murmur key").setText("") }) {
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
        assertFalse("The key not in saved state", field(launch(), "Murmur key").isSaveEnabled)
        val own = launch(Engine.OWN_AI)
        assertFalse(field(own, "API key (optional)").isSaveEnabled)
        field(own, "API key (optional)").setText("sk-SUPERSECRET-own")
        val a = launch(Engine.OPENROUTER)
        val key = field(a, "OpenRouter API key")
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
        // Save: Robolectric has no AndroidKeyStore, so the page reports it (never with the key) instead of crashing.
        walk(a.window.decorView).first { it is Button && it.text == "Save key" }.performClick(); idle()
        assertFalse(UiTestKit.a11yStrings(a).any { it.contains("SUPERSECRET") })
        assertTrue(texts(a).any { it.startsWith("Could not store the key") || it == "Key saved on this phone." })
    }

    @Test fun everyOldWayInLandsHere() {
        fun opens(a: android.app.Activity) = assertEquals(EnginesActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
        // Settings → Engines & functions → Engines.
        val s = Robolectric.buildActivity(SettingsActivity::class.java).setup().visible().get()
        rowTitled(s, EnginesActivity.TITLE).performClick(); opens(s)
        // The list's own AI server row (the provider switch above it no longer hides it, D193).
        val c = launch(null)
        rowTitled(c, EnginesActivity.OWN_AI).performClick()
        assertEquals(Engine.OWN_AI, EnginesActivity.engineOf(shadowOf(c).nextStartedActivity))
        // OpenRouter's page → Models & limits.
        val o = launch(Engine.OPENROUTER)
        rowTitled(o, EnginesActivity.MODELS_AND_LIMITS).performClick()
        assertEquals(EnginesActivity.MODELS_AND_LIMITS, Robolectric.buildActivity(EnginesActivity::class.java, shadowOf(o).nextStartedActivity).setup().get().title.toString())
        // A function's page with an engine not set up (D178).
        val f = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, dev.murmur.data.Functions.Fn.CLEANUP)).setup().visible().get()
        rowTitled(f, EnginesActivity.SET_UP_IN_ENGINES).performClick(); opens(f)
        // Server & diagnostics → Server (an old link).
        DeveloperActivity.open(s, DevPages.Page.SERVER)
        assertEquals(Engine.SERVER, EnginesActivity.engineOf(shadowOf(s).nextStartedActivity))
    }

    /** UX A6: no Save button; the page saves on leaving like every settings page. */
    @Test fun serverPageHasNoSaveButton() {
        val a = launch()
        assertFalse(walk(a.window.decorView).filterIsInstance<Button>().any { it.text.toString() == "Save" })
    }

    @Test fun backgroundingKeepsValidEdits() {
        val c = controller()
        field(c.get(), "Port").setText("7402")
        c.pause()
        assertEquals("typed but not confirmed with Save, still kept", 7402, app.dev.load().port)
    }

    @Test fun backWithValidEditsSavesAndCloses() {
        val a = launch()
        field(a, "Port").setText("7403")
        buttons(a).first { it.contentDescription == "Back" }.performClick()
        assertEquals(7403, app.dev.load().port)
        assertTrue(a.isFinishing)
    }

    @Test fun backWithInvalidEditsAsksInsteadOfDropping() {
        val before = app.dev.load().port
        val c = controller()
        val a = c.get()
        field(a, "Port").setText("0")
        buttons(a).first { it.contentDescription == "Back" }.performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog() as AlertDialog
        assertTrue(d.isShowing)
        assertFalse("not closed behind the user's back", a.isFinishing)
        c.pause()
        assertEquals("an invalid value is never written", before, app.dev.load().port)
    }

    /** v1.2.0 bug: Next from Port landed on the TLS switch row (now gone: the host's scheme sets TLS). */
    @Test fun keyboardNextGoesHostPortTokenThenDone() {
        val a = launch()
        val host = field(a, "Host or IP")
        host.setText("100.64.0.10")
        assertFalse("no TLS switch any more", "Use TLS (wss)" in texts(a))
        val port = field(a, "Port"); val token = field(a, "Murmur key")
        assertEquals(EditorInfo.IME_ACTION_NEXT, host.imeOptions and EditorInfo.IME_MASK_ACTION)
        assertEquals(EditorInfo.IME_ACTION_NEXT, port.imeOptions and EditorInfo.IME_MASK_ACTION)
        assertEquals(EditorInfo.IME_ACTION_DONE, token.imeOptions and EditorInfo.IME_MASK_ACTION)
        host.requestFocus()
        host.onEditorAction(EditorInfo.IME_ACTION_NEXT)
        assertTrue("host → port", port.hasFocus())
        port.onEditorAction(EditorInfo.IME_ACTION_NEXT)
        assertTrue("port → token, not the TLS switch", token.hasFocus())
        // A hardware / IME Enter on the port field takes the same path.
        port.requestFocus()
        port.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
        port.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER))
        assertTrue("Enter on port → token", token.hasFocus())
        token.onEditorAction(EditorInfo.IME_ACTION_DONE)
        assertFalse("Done leaves the form", token.hasFocus())
    }

    /** With https:// (TLS), the certificate pin is part of the chain: port → pin → token. */
    @Test fun keyboardNextVisitsThePinWithAnHttpsHost() {
        val a = launch()
        field(a, "Host or IP").setText("https://100.64.0.10")
        val port = field(a, "Port"); val pin = field(a, "Certificate pin (optional)"); val token = field(a, "Murmur key")
        port.requestFocus()
        port.onEditorAction(EditorInfo.IME_ACTION_NEXT)
        assertTrue("port → pin", pin.hasFocus())
        pin.onEditorAction(EditorInfo.IME_ACTION_NEXT)
        assertTrue("pin → token", token.hasFocus())
    }

    /** v1.2.0 bug: the warning banner grew and shrank above the fields while typing, moving them. */
    @Test fun serverBannerKeepsItsHeightAboveTheFields() {
        org.junit.Assume.assumeTrue(app.dev.load().allowServer)
        val a = launch()
        val host = field(a, "Host or IP")
        host.setText("")
        val all = walk(a.window.decorView).toList()
        val banner = all.filterIsInstance<TextView>().first { it.text.toString().contains(dev.murmur.data.DevSettingsForm.NO_HOST) }
        assertTrue("above the fields", all.indexOf(banner) < all.indexOf(host))
        assertEquals("fixed number of lines", banner.minLines, banner.maxLines)
        assertFalse("plain words, no 'client'", dev.murmur.data.DevSettingsForm.NO_HOST.contains("client"))
        // Nothing to warn about: still shown, same lines, a neutral line instead of going away.
        host.setText("https://100.64.0.10")
        field(a, "Murmur key").setText("a".repeat(dev.murmur.data.DevSettings.MIN_TOKEN_LEN))
        assertEquals(android.view.View.VISIBLE, banner.visibility)
        assertEquals(EnginesActivity.NO_WARNINGS, banner.text.toString())
    }

    @Test fun tokenHelpNamesTheServersKeysAddCommand() {
        val t = texts(launch())
        assertTrue(t.toString(), t.any { it.contains("murmur-server keys add <name>") })
        assertFalse(t.any { it.contains("gen-token") })
    }


    @Suppress("DEPRECATION")
    @Test fun systemBackAsksBeforeTypedTextIsLost() {
        val a = launch()
        field(a, "Port").setText("99999")
        a.onBackPressed(); idle()
        assertFalse(a.isFinishing)
        assertTrue(org.robolectric.shadows.ShadowAlertDialog.getLatestAlertDialog().isShowing)
    }
}
