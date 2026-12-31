package dev.murmur.ui

import android.app.Activity
import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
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

/** AI cleanup: where it runs on top, then its strength and the jobs that use the same AI. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class CleanupUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, dev.murmur.data.Functions.Fn.CLEANUP)).setup().visible().get()

    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        app.settings.save(app.settings.load().copy(llmEnabled = dev.murmur.data.Settings().llmEnabled))
    }

    @Test fun strengthSitsBelowThePlaceAndTheTimeLimitIsOnAdvanced() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(dev.murmur.data.Functions.Fn.CLEANUP to dev.murmur.data.Functions.Engine.SERVER)))
        val a = launch()
        assertEquals("AI cleanup", a.title.toString())
        val t = texts(a)
        for (want in listOf(FunctionsPage.RUNS_ON, "STRENGTH")) assertTrue(want, want in t)
        assertTrue("its place first", t.indexOf(FunctionsPage.RUNS_ON) < t.indexOf("STRENGTH"))
        // No old ranked list or switches.
        for (gone in listOf("GIVE UP AFTER", "Change order", "COMMANDS", "Same as cleanup")) assertFalse(gone, gone in t)
        assertTrue(walk(a.window.decorView).filterIsInstance<Switch>().none())
    }

    @Test fun aStrengthPickIsSaved() {
        app.dev.save(app.dev.load().copy(host = "203.0.113.5", functions = mapOf(dev.murmur.data.Functions.Fn.CLEANUP to dev.murmur.data.Functions.Engine.SERVER)))
        val a = launch()
        rowTitled(a, "High").performClick(); idle()
        assertEquals(dev.murmur.core.CleanupLevel.HIGH, app.settings.load().cleanup)
    }

    @Test fun whileOffOnlyTheOtherJobsShow() {
        app.dev.save(app.dev.load().copy(functions = mapOf(dev.murmur.data.Functions.Fn.CLEANUP to dev.murmur.data.Functions.Engine.OFF)))
        val a = launch()
        val seen = walk(a.window.decorView).filterIsInstance<android.widget.TextView>().filter { it.isShown }.map { it.text.toString() }.toList()
        for (gone in listOf("STRENGTH", "Model")) assertFalse(gone, gone in seen)
        for (want in listOf("Translate into", "Translate runs on", "Commands & plugins")) assertTrue(want, want in seen)
        rowTitled(a, "Translate runs on").performClick()
        assertEquals(dev.murmur.data.Functions.Fn.TRANSLATE, FunctionsPage.fnOf(org.robolectric.Shadows.shadowOf(a).nextStartedActivity))
    }

    @Test fun translateIntoOffersAutomaticFirstAndSaves() {
        val a = launch()
        assertEquals("Translate into, Automatic", rowTitled(a, "Translate into").contentDescription)
        rowTitled(a, "Translate into").performClick(); idle()
        val d = org.robolectric.shadows.ShadowAlertDialog.getLatestAlertDialog()
        val rows = walk(d.window!!.decorView).filterIsInstance<android.widget.TextView>().map { it.text.toString() }.toList()
        assertTrue(rows.indexOf("Automatic") in 0 until rows.indexOf("French"))
        walk(d.window!!.decorView).first { (it as? android.widget.TextView)?.text?.toString() == "French" }.let { t ->
            generateSequence(t as android.view.View) { it.parent as? android.view.View }.first { it.isClickable }.performClick()
        }
        idle()
        assertEquals("fr", app.settings.load().translateTo)
        assertEquals("Translate into, French", rowTitled(a, "Translate into").contentDescription)
        app.settings.save(app.settings.load().copy(translateTo = ""))
    }
}
