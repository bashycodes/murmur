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

    @Test fun cardsAndDefaults() {
        val a = launch()
        val t = texts(a)
        for (want in listOf(
            "PRIVACY", "SPEECH-TO-TEXT", "TEXT CLEANUP", "WHAT CLEANUP SENDS", "USAGE",
            "Zero-retention providers only", "Deny data collection", dev.murmur.data.SettingsSummary.ENGINE_ROW,
            "Model", "Monthly budget", "Reset counters",
            "Test speech-to-text", "this month", "speech", "cleanup",
        )) assertTrue(want, want in t)
        assertTrue(switchOf(a, "Zero-retention providers only").isChecked)
        assertTrue(switchOf(a, "Deny data collection").isChecked)
        // The cleanup scope is fixed: no switches, a note says what is sent.
        for (gone in listOf("Send text around the cursor", "Send on-screen words", "Send app name")) assertFalse(gone, gone in t)
        assertTrue(t.any { it.startsWith("Sent with each cleanup: ") && it.contains("words on your screen") })
        // D178: whether speech and cleanup use the cloud is chosen on Functions, not by switches here.
        for (gone in listOf("Use the cloud for speech", "Use the cloud for cleanup")) assertFalse(gone, gone in t)
        assertTrue(t.any { it.startsWith(OpenRouter.DEFAULT_STT_MODEL) })
        assertTrue(t.any { it.startsWith(OpenRouter.DEFAULT_CLEANUP_MODEL) })
        // D193: the key is on Engines › OpenRouter; D200: no provider switch anywhere.
        for (gone in listOf("API KEY", "Check key", "Save key", "CLOUD PROVIDER", EnginesActivity.SET_UP_IN_ENGINES)) assertFalse(gone, gone in t)
        assertEquals(EnginesActivity.MODELS_AND_LIMITS, a.title.toString())
        UiTestKit.assertTouchTargets(a, "openrouter")
    }

    /** D178: the Engine rows open Settings → Functions. */
    @Test fun theEngineRowsOpenFunctions() {
        val a = launch()
        rowTitled(a, dev.murmur.data.SettingsSummary.ENGINE_ROW).performClick(); idle()
        val next = org.robolectric.Shadows.shadowOf(a).nextStartedActivity
        assertEquals(dev.murmur.data.SettingsPages.Page.FUNCTIONS.name, next.getStringExtra(SettingsActivity.EXTRA_PAGE))
    }

    @Test fun turningZeroRetentionOffAsksFirst() {
        val a = launch()
        rowTitled(a, "Zero-retention providers only").performClick(); idle()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        d.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); idle()
        assertTrue(switchOf(a, "Zero-retention providers only").isChecked)
        assertTrue(app.dev.load().cloud.privacy.zdr)
    }

    @Test fun noticeShowsOnceUntilDismissed() {
        app.dev.cloudNotice = "Cloud speech-to-text now uses OpenRouter only. Groq was removed and its key deleted."
        val a = launch()
        assertTrue(texts(a).any { it.startsWith("Cloud speech-to-text now uses OpenRouter only") })
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Dismiss" }.performClick(); idle()
        assertNull(app.dev.cloudNotice)
        assertFalse(texts(launch()).any { it.startsWith("Cloud speech-to-text now uses OpenRouter only") })
    }

    @Test fun developerHubLinksTheOnePageAndShowsTheNotice() {
        app.dev.cloudNotice = "The model openai/gpt-transcribe has no zero-retention provider on OpenRouter."
        val a = Robolectric.buildActivity(DeveloperActivity::class.java, Intent(ctx, DeveloperActivity::class.java)).setup().visible().get()
        val t = texts(a)
        assertTrue(t.toString(), OpenRouter.NAME in t)
        assertFalse("no provider list any more", "Cloud providers" in t)
        assertTrue(t.any { it.startsWith("The model openai/gpt-transcribe") })
        assertTrue("Speech off · Cleanup off · no key" in t)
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
            assertTrue(dev.murmur.data.SettingsSummary.ENGINE_ROW in texts(c.get()))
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
        for (want in listOf("PRIVACY", "Test speech-to-text")) assertTrue(want, want in t)
        assertTrue(app.dev.load().allowCloud)
    }

    @Test fun pagesHaveTheDesignTopBarWithALabelledBack() {
        val pages = listOf(
            launch() to EnginesActivity.MODELS_AND_LIMITS,
            Robolectric.buildActivity(
                ModelPickerActivity::class.java,
                Intent(ctx, ModelPickerActivity::class.java).putExtra(ModelPickerActivity.EXTRA_USE, CloudCatalog.Use.CLEANUP.wire),
            ).setup().visible().get() to "Cleanup model",
        )
        for ((a, title) in pages) {
            val back = walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>().first()
            assertEquals("Back", back.contentDescription)
            assertTrue(title, title in texts(a))
            back.performClick()
            assertTrue(a.isFinishing)
        }
    }

    @Test fun pickerHasFiltersAndTheFreeTextRow() {
        val a = Robolectric.buildActivity(
            ModelPickerActivity::class.java,
            Intent(ctx, ModelPickerActivity::class.java).putExtra(ModelPickerActivity.EXTRA_USE, CloudCatalog.Use.STT.wire),
        ).setup().visible().get()
        val t = texts(a)
        for (want in listOf("Transcription", "Chat audio", "✓ Zero-retention only", "Fast providers", "Free", "Use custom model id…", "Refresh", "In use")) {
            assertTrue("$want in $t", want in t)
        }
        val zdr = walk(a.window.decorView).first { it is android.widget.Button && it.text == "✓ Zero-retention only" }
        assertEquals("selected", zdr.stateDescription)
        zdr.performClick(); idle()
        assertTrue("Zero-retention only" in texts(a))
        UiTestKit.assertTouchTargets(a, "picker")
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
