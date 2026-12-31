package dev.murmur.ui

import android.content.DialogInterface
import android.content.Intent
import dev.murmur.MurmurApp
import dev.murmur.data.CloudCatalog
import dev.murmur.data.OpenRouter
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog

/**
 * D28 cloud settings (D193: on Engines › OpenRouter) + model picker in the Settings look: cards, both opt-ins off with their
 * own consent dialogs, privacy on, the API key never in the a11y tree, the one-time notice.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class CloudUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)


    private fun launch() = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.modelsAndLimits(ctx)).setup().visible().get()

    private fun switchOf(a: android.app.Activity, title: String) =
        walk(rowTitled(a, title)).filterIsInstance<android.widget.Switch>().single()

    @Test fun oneShortPageWithBothModels() {
        val a = launch()
        rowTitled(a, "More").performClick(); idle()
        val t = texts(a)
        // No job uses OpenRouter here: both models are there all the same.
        for (want in listOf("$0 this month", "Monthly budget", "Speech model", "AI model", "Only providers that keep nothing", "More",
            "Provider choice", "Send dictionary words",
            OpenRouter.DEFAULT_STT_MODEL.substringAfter('/'), OpenRouter.DEFAULT_CLEANUP_MODEL.substringAfter('/'))) assertTrue("$want in $t", want in t)
        for (gone in listOf("Test speech-to-text", "Reset counters", "Time limit", dev.murmur.data.SettingsSummary.ENGINE_ROW, "CLOUD PROVIDER", "Language", "What is sent")) assertFalse(gone, gone in t)
        assertFalse(t.any { "Consent" in it })
        UiTestKit.assertTouchTargets(a, "openrouter")
        for ((row, use) in listOf("Speech model" to CloudCatalog.Use.STT, "AI model" to CloudCatalog.Use.CLEANUP)) {
            rowTitled(a, row).performClick()
            assertEquals(use.wire, org.robolectric.Shadows.shadowOf(a).nextStartedActivity.getStringExtra(ModelPickerActivity.EXTRA_USE))
        }
    }

    /** An older version or a backup may have set one; without it the dictation's language is used. */
    @Test fun aLanguageOfItsOwnShowsUntilItIsEmptied() {
        app.dev.saveCloud(cloud = dev.murmur.data.CloudPage.withStt(app.dev.load()) { copy(language = "de") }.cloud)
        val a = launch()
        rowTitled(a, "More").performClick(); idle()
        assertTrue("de" in texts(a))
        rowTitled(a, "Language").performClick(); idle()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        walk(d.window!!.decorView).filterIsInstance<android.widget.EditText>().single().setText("")
        d.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertEquals("", app.dev.load().cloud.stt.language)
        assertFalse(shown(a, "Language"))
    }

    private val both = "Only providers that keep nothing"
    private fun shown(a: android.app.Activity, title: String) = title in texts(a)
    private fun privacy() = app.dev.load().cloud.privacy.run { zdr to denyDataCollection }
    private fun privacy(zdr: Boolean, deny: Boolean) = app.dev.saveCloud(cloud = dev.murmur.data.CloudPage.withPrivacy(app.dev.load(), zdr, deny).cloud)

    @Test fun oneSwitchWritesBothPrivacySettingsAndTurningItOffAsks() {
        val a = launch()
        rowTitled(a, both).performClick(); idle()
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); idle()
        assertTrue(switchOf(a, both).isChecked)
        assertEquals(true to true, privacy())
        rowTitled(a, both).performClick(); idle()
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(false to false, privacy())
        rowTitled(a, both).performClick(); idle()
        assertEquals("on asks nothing", true to true, privacy())
    }

    @Test fun twoPrivacySettingsThatDifferKeepASwitchEach() {
        privacy(zdr = true, deny = false)
        val a = launch()
        assertEquals("opening changes neither", true to false, privacy())
        assertFalse(shown(a, both))
        assertTrue(switchOf(a, "Zero-retention providers only").isChecked)
        assertFalse(switchOf(a, "Deny data collection").isChecked)
        rowTitled(a, "Deny data collection").performClick(); idle()
        assertEquals(true to true, privacy())
        assertTrue("one again once they agree", shown(a, both) && !shown(a, "Deny data collection"))
    }

    @Test fun noticeShowsOnceUntilDismissed() {
        app.dev.cloudNotice = "Cloud speech-to-text now uses OpenRouter only. Groq was removed and its key deleted."
        val a = launch()
        assertTrue(texts(a).any { it.startsWith("Cloud speech-to-text now uses OpenRouter only") })
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Dismiss" }.performClick(); idle()
        assertNull(app.dev.cloudNotice)
        assertFalse(texts(launch()).any { it.startsWith("Cloud speech-to-text now uses OpenRouter only") })
    }

    @Test fun aRefreshReadsTheLiteLlmAddressOnce() {
        // D52: the cleanup card and the custom-server card share one settings value per refresh.
        val prev = dev.murmur.data.LiteLLM.check
        var calls = 0
        dev.murmur.data.LiteLLM.check = dev.murmur.data.CustomAddressCheck { u, m -> calls++; dev.murmur.data.FakeCustomAddress.check(u, m) }
        try {
            app.dev.saveCloud(cloud = app.dev.load().cloud.copy(
                cleanupProvider = dev.murmur.data.CleanupProvider.CUSTOM,
                customCleanup = dev.murmur.data.CustomCleanupSettings("http://10.0.0.5:4000", "m"),
            ))
            val c = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.modelsAndLimits(ctx)).setup().visible()
            calls = 0
            c.pause().resume()
            assertTrue("at most once (D200: OpenRouter's page needs none), was $calls", calls <= 1)
        } finally { dev.murmur.data.LiteLLM.check = prev }
    }

    /** D193: Settings → Engines → OpenRouter is the way in (the hub's Cloud row is gone). */
    @Test fun theEnginesListOpensThisPage() {
        val a = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx)).setup().visible().get()
        rowTitled(a, OpenRouter.NAME).performClick()
        assertEquals(dev.murmur.data.Functions.Engine.OPENROUTER, EnginesActivity.engineOf(org.robolectric.Shadows.shadowOf(a).nextStartedActivity))
    }

    /** D200: no provider switch; Models & limits is OpenRouter's whatever AI cleanup runs on, and cloud speech stays on. */
    @Test fun noProviderSwitchAndOpenRoutersPageStaysWhole() {
        val cloud = app.dev.load().cloud.copy(stt = app.dev.load().cloud.stt.withConsent(1), cleanupProvider = dev.murmur.data.CleanupProvider.CUSTOM)
        app.dev.saveCloud(allowCloud = true, cloud = cloud)
        val list = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx)).setup().visible().get()
        val lt = texts(list)
        assertFalse(lt.toString(), lt.any { it.equals("CLOUD PROVIDER", ignoreCase = true) })
        val t = texts(launch())
        for (want in listOf("Speech model", both)) assertTrue(want, want in t)
        assertTrue(app.dev.load().allowCloud)
    }

    @Test fun pagesHaveTheDesignTopBarWithALabelledBack() {
        val pages = listOf(
            launch() to OpenRouter.NAME,
            Robolectric.buildActivity(
                ModelPickerActivity::class.java,
                Intent(ctx, ModelPickerActivity::class.java).putExtra(ModelPickerActivity.EXTRA_USE, CloudCatalog.Use.CLEANUP.wire),
            ).setup().visible().get() to "AI model",
        )
        for ((a, title) in pages) {
            val back = walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>().first()
            assertEquals("Back", back.contentDescription)
            assertTrue(title, title in texts(a))
            back.performClick()
            assertTrue(a.isFinishing)
        }
    }

    @Test fun thePickerFiltersBehindAnIconAndTakesAnIdItDoesNotList() {
        val prev = ModelPickerActivity.catalog
        ModelPickerActivity.catalog = { _, q, _ -> if (q.isEmpty()) """[{"id":"example/listed","name":"Listed"}]""" else "[]" }
        try {
            val a = Robolectric.buildActivity(
                ModelPickerActivity::class.java,
                Intent(ctx, ModelPickerActivity::class.java).putExtra(ModelPickerActivity.EXTRA_USE, CloudCatalog.Use.CLEANUP.wire),
            ).setup().visible().get()
            fun filter(label: String) = walk(a.window.decorView).first { it is android.widget.Button && it.text == label }
            assertFalse("closed at first", filter("✓ Zero-retention only").isShown)
            walk(a.window.decorView).first { it.contentDescription == "Filters" }.performClick(); idle()
            val zdr = filter("✓ Zero-retention only")
            assertTrue(zdr.isShown)
            assertEquals("selected", zdr.stateDescription)
            zdr.performClick(); idle()
            assertTrue("Zero-retention only" in texts(a))
            UiTestKit.assertTouchTargets(a, "picker")
            val search = walk(a.window.decorView).filterIsInstance<android.widget.EditText>().single()
            search.setText("no such model"); idle()
            assertTrue("No model matches" in texts(a))
            search.setText("vendor/model-x"); idle()
            rowTitled(a, "Use “vendor/model-x”").performClick(); idle()
            assertEquals("vendor/model-x", app.dev.load().cloud.cleanup.model)
        } finally { ModelPickerActivity.catalog = prev }
    }

    // ---- D121: the own AI server ----

    @Test fun oldOwnServerSettingsGetTheirConsentOnLoad() {
        val prev = dev.murmur.data.LiteLLM.check
        dev.murmur.data.FakeCustomAddress.install()
        try {
            val cloud = app.dev.load().cloud.copy(
                cleanupProvider = dev.murmur.data.CleanupProvider.CUSTOM,
                customCleanup = dev.murmur.data.CustomCleanupSettings("http://10.0.0.5:4000", "m"),
            )
            ctx.getSharedPreferences(dev.murmur.data.DevStore.FILE, android.content.Context.MODE_PRIVATE).edit()
                .putString("cloud", cloud.toJson().toString()).commit()
            assertFalse(app.dev.load().cloud.cleanupConsentOk)
            app.migrateCloud()
            assertTrue(app.dev.load().cloud.cleanupConsentOk)
        } finally { dev.murmur.data.LiteLLM.check = prev }
    }
}
