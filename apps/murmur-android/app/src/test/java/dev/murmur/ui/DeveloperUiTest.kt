package dev.murmur.ui

import android.app.AlertDialog
import android.content.Intent
import android.view.KeyEvent
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
import android.widget.ImageButton
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.Plugins
import dev.murmur.data.OpenRouter
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.DevPages.Page
import dev.murmur.data.SettingsPages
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

/** Developer settings after routing moved to Settings → Speech to text and the server to Engines: top bar, hub links. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class DeveloperUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()

    private fun launch(p: Page) = Robolectric.buildActivity(
        DeveloperActivity::class.java, Intent(ctx, DeveloperActivity::class.java).putExtra(DeveloperActivity.EXTRA_PAGE, p.name),
    ).setup().visible().get()

    private fun controller(p: Page) = Robolectric.buildActivity(
        DeveloperActivity::class.java, Intent(ctx, DeveloperActivity::class.java).putExtra(DeveloperActivity.EXTRA_PAGE, p.name),
    ).setup().visible()

    /** The input a field label ([TextView.getLabelFor]) points at. */
    private fun field(a: android.app.Activity, label: String): EditText {
        val l = walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.toString() == label && it.labelFor != 0 }
        return a.findViewById(l.labelFor)
    }

    private val app get() = MurmurApp.of(ctx)

    private fun buttons(a: android.app.Activity) = walk(a.window.decorView).filterIsInstance<ImageButton>()

    @Test fun developerHubLinksTheOnePageAndShowsTheNotice() {
        app.dev.cloudNotice = "The model openai/gpt-transcribe has no zero-retention provider on OpenRouter."
        val a = launch(Page.HUB)
        val t = texts(a)
        assertTrue(t.toString(), OpenRouter.NAME in t)
        assertFalse("no provider list any more", "Cloud providers" in t)
        assertTrue(t.any { it.startsWith("The model openai/gpt-transcribe") })
        assertTrue("Speech off · Cleanup off · no key" in t)
    }

    @Test fun theResetDeletesPluginKeysToo() {
        FakeAndroidKeystore.install()
        val native = Plugins.native
        try {
            val hook = FakePluginsNative.SAMPLE[0].copy(url = "https://hooks.example.com/in", keyHeader = "X-Api-Key", json = """{"id":"va_k3m9","steps":[{"key_header":"X-Api-Key"}]}""")
            Plugins.native = FakePluginsNative(listOf(hook))
            val id = Plugins.keyId(hook.id)
            app.cloudKeys.set(id, "example-key", hook.url)
            app.settings.voiceActions = hook.json
            val a = launch(Page.HUB)
            rowTitled(a, "Reset to defaults").performClick()
            ShadowAlertDialog.getLatestAlertDialog().getButton(android.content.DialogInterface.BUTTON_POSITIVE).performClick(); UiTestKit.idle()
            assertFalse(app.cloudKeys.has(id))
        } finally { Plugins.native = native; FakeAndroidKeystore.remove() }
    }

    @Test fun hubLinksSpeechToTextInSettingsAndEngineTest() {
        val a = launch(Page.HUB)
        val t = texts(a)
        for (want in listOf("Speech to text", "Engine test")) assertTrue(want, want in t)
        assertFalse("routing lives in Settings now", "Route order" in t)
        assertEquals("Back", buttons(a).first().contentDescription)
        rowTitled(a, "Speech to text").performClick()
        val next = shadowOf(a).nextStartedActivity
        assertEquals(SettingsActivity::class.java.name, next.component?.className)
        assertEquals(SettingsPages.Page.FUNCTIONS.name, next.getStringExtra(SettingsActivity.EXTRA_PAGE))
        UiTestKit.assertTouchTargets(a, "dev hub")
    }

    @Test fun hubHoldsTheEngineStatusThatLeftPermissions() {
        // A20: formerly Permissions' Status card; INSTALL.md's device checklist reads it here.
        val a = launch(Page.HUB)
        val t = texts(a)
        for (want in listOf("ENGINE", "Native engine", "Speech engine", "Language", "AI cleanup")) assertTrue("$want in $t", want in t)
        // No function runs on this phone: no line for its AI model.
        assertTrue(UiTestKit.rowsTitled(a, DeveloperActivity.LLM).isEmpty())
        val lang = rowTitled(a, "Language")
        assertTrue(lang.contentDescription.toString(), lang.contentDescription.endsWith("Opens Language settings"))
        lang.performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(SettingsActivity::class.java.name, i.component?.className)
        assertEquals(SettingsPages.Page.LANGUAGE.name, i.getStringExtra(SettingsActivity.EXTRA_PAGE))
    }

    @Test fun noPageHasSaveAndTheServerPageLandsOnEngines() {
        for (p in listOf(Page.HUB, Page.ENGINES, Page.DEBUG, Page.STATUS)) {
            val a = launch(p)
            assertFalse("$p", buttons(a).any { it.contentDescription.toString().startsWith("Save ") })
            UiTestKit.assertTouchTargets(a, "dev $p")
        }
        // The Server page moved to Settings → Engines: an old link opens it.
        val c = controller(Page.SERVER)
        assertTrue(c.get().isFinishing)
        assertEquals(EnginesActivity::class.java.name, shadowOf(c.get()).nextStartedActivity.component?.className)
        val hub = launch(Page.HUB)
        rowTitled(hub, EnginesActivity.SERVER).performClick()
        assertEquals(EnginesActivity::class.java.name, shadowOf(hub).nextStartedActivity.component?.className)
    }

    /** v1.2.0 bug: the top bar (back, Save) scrolled away with the form. */
    @Test fun topBarStaysOutsideTheScrollingColumn() {
        for (p in listOf(Page.HUB, Page.STATUS)) {
            val a = launch(p)
            val back = buttons(a).first { it.contentDescription == "Back" }
            var v: android.view.ViewParent? = back.parent
            while (v != null) { assertFalse("$p: back button inside the scroll view", v is android.widget.ScrollView); v = v.parent }
        }
    }
}
