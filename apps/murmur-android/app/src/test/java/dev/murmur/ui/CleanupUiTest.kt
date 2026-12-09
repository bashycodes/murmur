package dev.murmur.ui

import android.app.Activity
import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.data.DevSettings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** Settings → AI cleanup: its engine is chosen on Functions (D178); the model, strength and time limit stay. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class CleanupUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.CLEANUP)).setup().visible().get()


    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        app.settings.save(app.settings.load().copy(llmEnabled = dev.murmur.data.Settings().llmEnabled))
    }

    /** D178: no engine list, Commands picker or switches here; the Engine row opens Settings → Functions. */
    @Test fun theEngineIsChosenOnFunctions() {
        val a = launch()
        val t = texts(a)
        for (gone in listOf("Engines", "Change order", "COMMANDS", "Same as cleanup")) assertFalse(gone, gone in t)
        assertTrue(walk(a.window.decorView).filterIsInstance<Switch>().none())
        rowTitled(a, dev.murmur.data.SettingsSummary.ENGINE_ROW).performClick(); idle()
        val next = org.robolectric.Shadows.shadowOf(a).nextStartedActivity
        assertEquals(Page.FUNCTIONS.name, next.getStringExtra(SettingsActivity.EXTRA_PAGE))
    }

    /** v1.1.2: the Model row wrapped the file name mid-word ("…q4_k_m.ggu" / "f"); it shows the short name on one line. */
    @Test fun modelRowShowsTheShortNameOnOneLine() {
        val keep = app.settings.llmModelPath
        app.settings.llmModelPath = java.io.File(ctx.filesDir, "qwen2.5-0.5b-instruct-q4_k_m.gguf").path
        try {
            val a = launch()
            val sub = UiTestKit.walk(a.window.decorView).filterIsInstance<android.widget.TextView>().single { it.text.toString() == "qwen2.5-0.5b" }
            assertEquals(1, sub.maxLines)
            assertFalse("qwen2.5-0.5b-instruct-q4_k_m.gguf" in texts(a))
        } finally { app.settings.llmModelPath = keep }
    }
}
