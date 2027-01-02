package dev.murmur.ui

import android.app.Activity
import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.data.DevSettings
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

/** Functions › AI cleanup (D193): its engine on top, then its strength and time limit (formerly their own page). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class CleanupUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, dev.murmur.data.Functions.Fn.CLEANUP)).setup().visible().get()

    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        app.settings.save(app.settings.load().copy(llmEnabled = dev.murmur.data.Settings().llmEnabled))
    }

    @Test fun strengthAndTimeLimitSitBelowTheEngine() {
        val a = launch()
        assertEquals("AI cleanup", a.title.toString())
        val t = texts(a)
        for (want in listOf(FunctionsPage.ENGINE, "STRENGTH", "GIVE UP AFTER")) assertTrue(want, want in t)
        assertTrue("engine first", t.indexOf(FunctionsPage.ENGINE) < t.indexOf("STRENGTH"))
        // No old ranked list or switches.
        for (gone in listOf("Change order", "COMMANDS", "Same as cleanup")) assertFalse(gone, gone in t)
        assertTrue(walk(a.window.decorView).filterIsInstance<Switch>().none())
    }

    @Test fun aStrengthPickIsSaved() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(dev.murmur.data.Functions.Fn.CLEANUP to dev.murmur.data.Functions.Engine.SERVER)))
        val a = launch()
        rowTitled(a, "High").performClick(); idle()
        assertEquals(dev.murmur.core.CleanupLevel.HIGH, app.settings.load().cleanup)
    }
}
