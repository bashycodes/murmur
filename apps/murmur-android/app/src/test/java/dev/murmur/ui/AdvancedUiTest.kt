package dev.murmur.ui

import android.app.Activity
import android.widget.Button
import dev.murmur.MurmurApp
import dev.murmur.data.DevSettings
import dev.murmur.data.LlmOutcome
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsStore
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
import org.robolectric.annotation.GraphicsMode

/** Settings › Advanced: every control applies at once. Draws the page to app/build/reports/screens/advanced/. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class AdvancedUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun reset() { app.settings.save(Settings()); app.dev.save(DevSettings.defaults()) }

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.ADVANCED)).setup().visible().get().also { idle() }

    private fun button(a: Activity, text: String) = walk(a.window.decorView).filterIsInstance<Button>().single { it.text.toString() == text }

    @Test fun thePageHoldsEveryOldRow() {
        val a = launch()
        UiTestKit.assertShows(a, "Longest dictation", "GIVE UP AFTER", "Shrink bubble", "Shrink to a dot", "Shake to restore", "Keep both languages loaded", "Keep loaded while the server is used")
        UiTestKit.assertTouchTargets(a, "advanced")
    }

    @Test fun longestDictationIsAStepper() {
        val a = launch()
        button(a, "+").performClick()
        assertEquals(6, app.settings.load().capMinutes)
        assertTrue("6 min" in texts(a))
        button(a, "−").performClick()
        assertEquals(5, app.settings.load().capMinutes)
        app.settings.save(Settings().copy(capMinutes = 20))
        assertFalse("at the top: + is off", button(launch(), "+").isEnabled)
    }

    @Test fun pickingATimeSavesItForEveryEngine() {
        val a = launch()
        val t = texts(a)
        assertTrue("GIVE UP AFTER" in t)
        assertTrue(Settings.GIVE_UP_AFTER_MS.all { "${LlmOutcome.seconds(it)} seconds" in t })
        rowTitled(a, "8 seconds").performClick(); idle()
        assertEquals(8_000L, app.settings.load().llmTimeoutMs)
        val cloud = app.dev.load().cloud
        assertEquals(8_000L, cloud.cleanup.timeoutMs)
        assertEquals(8_000L, cloud.customCleanup.timeoutMs)
    }

    @Test fun shrinkToADotSitsUnderShrinkBubbleAndNeedsIt() {
        val a = launch()
        val t = texts(a)
        assertTrue(t.toString(), t.indexOf("Shrink bubble") in 0 until t.indexOf("Shrink to a dot"))
        val dot = rowTitled(a, "Shrink to a dot")
        val shrink = rowTitled(a, "Shrink bubble")
        assertTrue("default on", dot.createAccessibilityNodeInfo().isChecked)
        assertTrue(dot.isEnabled)
        dot.performClick()
        assertFalse("applies without Save", app.settings.load().shrinkToDot)
        assertFalse("the running bubble sees it", app.settings.shrinkToDot.value)
        assertFalse("persisted", dev.murmur.data.SettingsStore(a).load().shrinkToDot)
        dot.performClick()
        assertTrue(app.settings.load().shrinkToDot)
        // Only active while "Shrink bubble" is on.
        shrink.performClick()
        assertFalse(app.settings.load().shrinkBubble)
        assertFalse(dot.isEnabled)
        dot.performClick()
        assertTrue("a disabled row ignores taps", app.settings.load().shrinkToDot)
        shrink.performClick()
        assertTrue(dot.isEnabled)
        app.settings.save(app.settings.load().copy(shrinkBubble = false))
        assertFalse("a page opened with Shrink bubble off starts it disabled", rowTitled(launch(), "Shrink to a dot").isEnabled)
        app.settings.save(app.settings.load().copy(shrinkBubble = true, shrinkToDot = true))
    }

    @Test fun keepBothLanguagesLoadedIsOffByDefaultAndPersists() {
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

    @Test fun keepLoadedWhileTheServerIsUsedAppliesAtOnce() {
        val a = launch()
        val was = app.dev.load().keepLocalWarm
        rowTitled(a, "Keep loaded while the server is used").performClick()
        assertEquals(!was, app.dev.load().keepLocalWarm)
    }

    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test fun drawsThePage() = UiTestKit.shot(launch(), "advanced", "advanced.png")
}
