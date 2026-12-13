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
 * Engines › This phone (D193; formerly Settings → Speech to text and Model on this phone): the speech
 * model card, Whisper / Parakeet and the models. Which function uses it is chosen on Functions.
 * Live transcription has no switch (D114).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class SpeechUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private fun launch(): Activity =
        Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, dev.murmur.data.Functions.Engine.DEVICE)).setup().visible().get()

    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        app.dev.saveCloud(allowCloud = false, cloud = app.dev.load().cloud)
    }

    /** D178/D193: no engine choice or ranked list here; the page is about this phone's models. */
    @Test fun noFunctionEngineChoiceHere() {
        val a = launch()
        assertEquals(EnginesActivity.PHONE, a.title.toString())
        val t = texts(a)
        for (gone in listOf(SettingsSummary.ENGINE_ROW, "Change order", "Use the Murmur server", "Use this phone")) assertFalse(gone, gone in t)
        for (want in listOf("Speech model", "On-device engine", "Whisper", "Parakeet", "AI cleanup model")) assertTrue(want, want in t)
    }

    @Test fun liveTranscriptionHasNoSwitch() {
        // D114: always on; no page shows the old switch, and no empty "Options" card.
        val t = texts(launch())
        assertFalse("Transcribe while I speak" in t)
        assertFalse("Options" in t)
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

    @Test fun parakeetIsPickedHere() {
        val keep = app.settings.load().asrEngine
        try {
            rowTitled(launch(), "Parakeet").performClick(); idle()
            assertEquals(dev.murmur.core.AsrEngine.PARAKEET, app.settings.load().asrEngine)
        } finally { app.settings.save(app.settings.load().copy(asrEngine = keep)) }
    }

    @Test fun modelCardOpensImport() {
        app.settings.modelPath = null; app.settings.parakeetPath = null
        val a = launch()
        assertTrue("No model imported" in texts(a))
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Import a model" }.performClick()
        assertEquals(ModelImportActivity::class.java.name, org.robolectric.Shadows.shadowOf(a).nextStartedActivity.component?.className)
    }

    /** v1.1.2: the AI model row wrapped the file name mid-word ("…q4_k_m.ggu" / "f"); it shows the short name on one line. */
    @Test fun aiModelRowShowsTheShortNameOnOneLine() {
        val keep = app.settings.llmModelPath
        app.settings.llmModelPath = java.io.File(ctx.filesDir, "qwen2.5-0.5b-instruct-q4_k_m.gguf").path
        try {
            val a = launch()
            val sub = walk(a.window.decorView).filterIsInstance<android.widget.TextView>().single { it.text.toString() == "qwen2.5-0.5b" }
            assertEquals(1, sub.maxLines)
            assertFalse("qwen2.5-0.5b-instruct-q4_k_m.gguf" in texts(a))
        } finally { app.settings.llmModelPath = keep }
    }
}
