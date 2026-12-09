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

/**
 * Settings → Engines: the four cards with their badges, the server form (formerly Server &
 * diagnostics → Server), the own AI server and OpenRouter credentials (formerly on the Cloud
 * page), and every old way in landing here.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class EnginesUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private fun controller() = Robolectric.buildActivity(EnginesActivity::class.java, Intent(ctx, EnginesActivity::class.java)).setup().visible()

    private fun launch() = controller().get()

    /** The input a field label ([TextView.getLabelFor]) points at. */
    private fun field(a: android.app.Activity, label: String): EditText {
        val l = walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.toString() == label && it.labelFor != 0 }
        return a.findViewById(l.labelFor)
    }

    private fun buttons(a: android.app.Activity) = walk(a.window.decorView).filterIsInstance<ImageButton>()

    /** A card's header row: its one TalkBack stop ("Your server, Not set up. …"). */
    private fun header(a: android.app.Activity, engine: String): View =
        walk(a.window.decorView).first { it.isAccessibilityHeading && it.contentDescription?.startsWith("$engine, ") == true }

    @Test fun fourCardsEachWithAStatus() {
        val a = launch()
        val t = texts(a)
        for (want in listOf(
            "THIS PHONE", "YOUR SERVER", "YOUR OWN AI SERVER", "OPENROUTER",
            "Speech model", "Hebrew model", "AI model", "Host or IP", "Port", "Token", "Address", "API key (optional)",
            "OpenRouter API key", "Save key", "Test", "Test connection", "Model", "Consent",
        )) assertTrue("$want in $t", want in t)
        for (engine in listOf(EnginesActivity.PHONE, EnginesActivity.SERVER, EnginesActivity.OWN_AI, OpenRouter.NAME)) {
            val h = header(a, engine)
            assertEquals("$engine announces its status", View.ACCESSIBILITY_LIVE_REGION_POLITE, h.accessibilityLiveRegion)
        }
        // Nothing saved yet: every connection engine says so.
        for (engine in listOf(EnginesActivity.OWN_AI, OpenRouter.NAME)) {
            assertTrue(header(a, engine).contentDescription.toString(), header(a, engine).contentDescription.startsWith("$engine, Not set up"))
        }
        assertEquals("Back", buttons(a).first().contentDescription)
        UiTestKit.assertTouchTargets(a, "engines")
    }

    @Test fun serverBadgeFollowsTheLastProbeOfTheSavedServer() {
        // No token: Robolectric has no AndroidKeyStore to seal one.
        app.dev.save(app.dev.load().copy(host = "100.64.0.10"))
        val c = controller()
        assertTrue(header(c.get(), EnginesActivity.SERVER).contentDescription.startsWith("Your server, Not tested"))
        val e = app.dev.load().effective()
        app.serverHealth.record(e, HealthReport(ok = false, error = "cert_untrusted", message = "100.64.0.10's certificate has expired"), System.currentTimeMillis())
        c.pause().resume()
        val d = header(c.get(), EnginesActivity.SERVER).contentDescription.toString()
        assertTrue(d, d.startsWith("Your server, Error: cert_untrusted"))
        assertTrue("the cause is named (D162)", d.contains("certificate has expired"))
        app.serverHealth.record(e, HealthReport(ok = true), System.currentTimeMillis() + 1)
        c.pause().resume()
        assertTrue(header(c.get(), EnginesActivity.SERVER).contentDescription.startsWith("Your server, Connected"))
        // A Test of other (unsaved) values never colours this one: it is not known any more.
        app.serverHealth.record(e.copy(host = "100.64.0.11"), HealthReport(ok = false, error = "connect_failed"), System.currentTimeMillis() + 2)
        c.pause().resume()
        assertTrue(header(c.get(), EnginesActivity.SERVER).contentDescription.startsWith("Your server, Not tested"))
    }

    @Test fun ownServerAndOpenRouterBadgesCountOnlyTheirSavedSetup() {
        val prev = LiteLLM.check
        dev.murmur.data.FakeCustomAddress.install()
        try { ownServerBadges() } finally { LiteLLM.check = prev; app.engineTests.forget(EnginesActivity.OWN_AI) }
    }

    private fun ownServerBadges() {
        app.dev.saveCloud(cloud = app.dev.load().cloud.copy(customCleanup = dev.murmur.data.CustomCleanupSettings("http://10.0.0.5:4000", "m")))
        val c = controller()
        val d0 = header(c.get(), EnginesActivity.OWN_AI).contentDescription.toString()
        assertTrue(d0, d0.startsWith("${EnginesActivity.OWN_AI}, Not tested"))
        app.engineTests.record(EnginesActivity.OWN_AI, "http://other:4000|no key", true)
        c.pause().resume()
        assertTrue("a test of other settings", header(c.get(), EnginesActivity.OWN_AI).contentDescription.startsWith("${EnginesActivity.OWN_AI}, Not tested"))
        app.engineTests.record(EnginesActivity.OWN_AI, "http://10.0.0.5:4000|" + app.cloudKeys.masked(LiteLLM.ID), false, "Failed: server not reachable")
        c.pause().resume()
        assertEquals("${EnginesActivity.OWN_AI}, Error: Failed: server not reachable", header(c.get(), EnginesActivity.OWN_AI).contentDescription.toString())
    }

    @Test fun typedKeysNeverReachTheA11yTree() {
        val a = launch()
        val key = field(a, "OpenRouter API key")
        key.setText("sk-or-SUPERSECRET-0123")
        for (secret in listOf("OpenRouter API key", "API key (optional)", "Token")) assertFalse("$secret not in saved state", field(a, secret).isSaveEnabled)
        field(a, "API key (optional)").setText("sk-SUPERSECRET-own")
        for (b in walk(a.window.decorView).filter { it is Button && it.text == "Show" }) b.performClick()
        for (v in walk(a.window.decorView)) {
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
        // Settings → Connections → Engines.
        val s = Robolectric.buildActivity(SettingsActivity::class.java).setup().visible().get()
        rowTitled(s, EnginesActivity.TITLE).performClick(); opens(s)
        // Permissions → Your own AI server (D121).
        val p = Robolectric.buildActivity(PermissionsActivity::class.java).setup().get()
        rowTitled(p, PermissionsActivity.OWN_AI_SERVER).performClick(); opens(p)
        // The Cloud page's credentials row.
        val c = Robolectric.buildActivity(CloudActivity::class.java).setup().visible().get()
        rowTitled(c, EnginesActivity.SET_UP_IN_ENGINES).performClick(); opens(c)
        // A Functions tile with an engine not set up (D178).
        val f = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, dev.murmur.data.SettingsPages.Page.FUNCTIONS)).setup().visible().get()
        UiTestKit.rowsTitled(f, EnginesActivity.SET_UP_IN_ENGINES).first().performClick(); opens(f)
        // Server & diagnostics → Server (an old link).
        DeveloperActivity.open(s, DevPages.Page.SERVER); opens(s)
    }

    @Test fun serverPageHasAVisibleSaveButtonThatSaves() {
        val a = launch()
        val save = walk(a.window.decorView).filterIsInstance<Button>().first { it.text.toString() == "Save" }
        assertFalse("nothing to save yet", save.isEnabled)
        field(a, "Port").setText("7401")
        assertTrue(save.isEnabled)
        save.performClick()
        assertEquals(7401, app.dev.load().port)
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
        val port = field(a, "Port"); val token = field(a, "Token")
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
        val port = field(a, "Port"); val pin = field(a, "Certificate pin (optional)"); val token = field(a, "Token")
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
        field(a, "Token").setText("a".repeat(dev.murmur.data.DevSettings.MIN_TOKEN_LEN))
        assertEquals(android.view.View.VISIBLE, banner.visibility)
        assertEquals(EnginesActivity.NO_WARNINGS, banner.text.toString())
    }

    @Test fun tokenHelpNamesTheServersKeysAddCommand() {
        val t = texts(launch())
        assertTrue(t.toString(), t.any { it.contains("murmur-server keys add <name>") })
        assertFalse(t.any { it.contains("gen-token") })
    }

}
