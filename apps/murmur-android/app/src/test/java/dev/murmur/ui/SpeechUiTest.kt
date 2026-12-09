package dev.murmur.ui

import android.app.Activity
import android.widget.ImageButton
import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.data.DevPages
import dev.murmur.data.DevSettings
import dev.murmur.data.DevSettings.Route
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsStore
import dev.murmur.data.SettingsSummary
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog

/**
 * Settings → Speech to text (AndroidSpeech.dc.html): the Engine row to Functions (D178) and the
 * model card. Live transcription has no switch (D114).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class SpeechUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.SPEECH)).setup().visible().get()

    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        app.dev.saveCloud(allowCloud = false, cloud = app.dev.load().cloud)
    }

    /** D178: the ranked list, its switches and Change order are gone; the Engine row opens Settings → Functions. */
    @Test fun theEngineIsChosenOnFunctions() {
        val a = launch()
        val t = texts(a)
        for (gone in listOf("Engines", "Change order", "Use your server", "Use this phone")) assertFalse(gone, gone in t)
        rowTitled(a, SettingsSummary.ENGINE_ROW).performClick(); idle()
        val next = org.robolectric.Shadows.shadowOf(a).nextStartedActivity
        assertEquals(Page.FUNCTIONS.name, next.getStringExtra(SettingsActivity.EXTRA_PAGE))
    }

    @Test fun liveTranscriptionHasNoSwitch() {
        // D114: always on; no page shows the old switch, and no empty "Options" card.
        val t = texts(launch())
        assertFalse("Transcribe while I speak" in t)
        assertFalse("Options" in t)
        assertTrue("On this phone" in t)
    }

    @Test fun keepBothLanguagesLoadedIsOffByDefaultAndPersists() {
        app.settings.save(app.settings.load().copy(keepBothLanguages = false))
        val a = launch()
        val row = rowTitled(a, "Keep both languages loaded")
        assertFalse(row.createAccessibilityNodeInfo().isChecked)
        // No Hebrew model in a fresh install: the summary says the switch does nothing.
        assertTrue(texts(a).any { it.startsWith("No effect") })
        row.performClick()
        assertTrue("persisted", SettingsStore(a).load().keepBothLanguages)
        row.performClick()
        assertFalse(SettingsStore(a).load().keepBothLanguages)
    }

    @Test fun modelCardOpensTheEnginePageAndImport() {
        app.settings.modelPath = null; app.settings.parakeetPath = null
        val a = launch()
        assertTrue("No model imported" in texts(a))
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Import a model" }.performClick()
        assertEquals(ModelImportActivity::class.java.name, org.robolectric.Shadows.shadowOf(a).nextStartedActivity.component?.className)
    }
}
