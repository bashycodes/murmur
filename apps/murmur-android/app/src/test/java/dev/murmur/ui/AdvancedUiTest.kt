package dev.murmur.ui

import android.app.Activity
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.DevSettings
import dev.murmur.data.LlmOutcome
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsStore
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import dev.murmur.ui.settings.AdvancedPage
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
import org.robolectric.shadows.ShadowAlertDialog

/** Settings › Advanced: every control applies at once. Draws the page to app/build/reports/screens/advanced/. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class AdvancedUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun reset() { app.settings.save(Settings()); app.dev.save(DevSettings.defaults()) }

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.ADVANCED)).setup().visible().get().also { idle() }

    private fun button(a: Activity, text: String) = walk(a.window.decorView).filterIsInstance<Button>().single { it.text.toString() == text }

    private fun row(a: Activity, title: String) = rowTitled(a, title).contentDescription
    private fun shown(a: Activity, title: String) = UiTestKit.rowsTitled(a, title).isNotEmpty()

    /** Taps [title] in the open dialog. */
    private fun pick(title: String) {
        walk(ShadowAlertDialog.getLatestAlertDialog().window!!.decorView)
            .first { v -> v.isClickable && v is ViewGroup && walk(v).any { it is TextView && it.text.toString() == title } }.performClick()
        idle()
    }

    @Test fun thePageHoldsTheRowsForEveryoneAndHidesTheRareOnes() {
        val a = launch()
        UiTestKit.assertShows(a, "Longest dictation", "Give up on AI cleanup after", "Resting bubble", "Shake to bring it back")
        for (rare in listOf("Keep both languages loaded", AdvancedPage.KEEP_WARM)) assertFalse(rare, shown(a, rare))
        assertTrue("no labels for a default", texts(a).none { "default" in it.lowercase() })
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
        app.settings.save(Settings().copy(llmTimeoutMs = 4_000)) // an organization's own number
        val a = launch()
        assertEquals("Give up on AI cleanup after, 4 s", row(a, AdvancedPage.GIVE_UP))
        rowTitled(a, AdvancedPage.GIVE_UP).performClick()
        val offered = texts(ShadowAlertDialog.getLatestAlertDialog())
        assertTrue(offered.toString(), offered.containsAll((Settings.GIVE_UP_AFTER_MS + 4_000L).map { "${LlmOutcome.seconds(it)} s" }))
        pick("8 s")
        assertEquals("Give up on AI cleanup after, 8 s", row(a, AdvancedPage.GIVE_UP))
        assertEquals(8_000L, app.settings.load().llmTimeoutMs)
        val cloud = app.dev.load().cloud
        assertEquals(8_000L, cloud.cleanup.timeoutMs)
        assertEquals(8_000L, cloud.customCleanup.timeoutMs)
    }

    private fun texts(d: android.app.AlertDialog) = walk(d.window!!.decorView).filterIsInstance<TextView>().map { it.text.toString() }

    /** Opening writes nothing: everything in both stores is as it was. */
    @Test fun theRestingBubbleShowsEveryStoredPairAndOpeningWritesNothing() {
        fun stored() = listOf("murmur_settings", dev.murmur.data.DevStore.FILE, dev.murmur.data.Backup.SETTINGS_PREFS).map { ctx.getSharedPreferences(it, 0).all.toMap() }
        for ((pair, name) in mapOf((true to true) to "Small dot", (true to false) to "Small bubble", (false to true) to "Full size", (false to false) to "Full size")) {
            app.settings.save(Settings().copy(shrinkBubble = pair.first, shrinkToDot = pair.second))
            val before = stored()
            val a = launch()
            assertEquals("$pair", "Resting bubble, $name", row(a, AdvancedPage.RESTING))
            assertEquals("$pair", before, stored())
        }
    }

    @Test fun eachRestingChoiceSavesItsPairAndFullSizeLeavesTheDot() {
        fun pair() = app.settings.load().let { it.shrinkBubble to it.shrinkToDot }
        val a = launch()
        fun choose(name: String) { rowTitled(a, AdvancedPage.RESTING).performClick(); pick(name) }
        choose("Full size"); assertEquals(false to true, pair())
        choose("Small bubble"); assertEquals(true to false, pair())
        assertFalse("the running bubble sees it", app.settings.shrinkToDot.value)
        choose("Full size"); assertEquals(false to false, pair())
        choose("Small dot"); assertEquals(true to true, pair())
        assertEquals("Resting bubble, Small dot", row(a, AdvancedPage.RESTING))
    }

    @Test fun keepBothLanguagesShowsWhileItIsOnAndCanBeTurnedOff() {
        app.settings.save(Settings().copy(keepBothLanguages = true))
        val a = launch()
        // No Hebrew model in a fresh install: the summary says the switch does nothing.
        assertTrue(texts(a).any { it.startsWith("No effect") })
        rowTitled(a, "Keep both languages loaded").performClick()
        assertFalse("persisted", SettingsStore(a).load().keepBothLanguages)
        assertTrue("until the page is left", shown(a, "Keep both languages loaded"))
        assertFalse(shown(launch(), "Keep both languages loaded"))
    }

    @Test fun keepThePhonesModelLoadedShowsOnlyForWhoTurnedItOffAndUndoTakesItBack() {
        app.dev.save(app.dev.load().copy(keepLocalWarm = false))
        val a = launch()
        assertTrue(shown(a, AdvancedPage.KEEP_WARM))
        rowTitled(a, AdvancedPage.KEEP_WARM).performClick(); idle()
        assertTrue(app.dev.load().keepLocalWarm)
        assertFalse(shown(a, AdvancedPage.KEEP_WARM))
        button(a, "Undo").performClick(); idle()
        assertFalse(app.dev.load().keepLocalWarm)
        assertTrue(shown(a, AdvancedPage.KEEP_WARM))
        assertFalse("Undo" in texts(a))
    }

    @Test fun turningThePhoneKeepsUndoAndARowThatWasThere() {
        app.dev.save(app.dev.load().copy(keepLocalWarm = false))
        app.settings.save(Settings().copy(keepBothLanguages = true))
        val c = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.ADVANCED)).setup().visible(); idle()
        rowTitled(c.get(), AdvancedPage.KEEP_WARM).performClick(); rowTitled(c.get(), "Keep both languages loaded").performClick(); idle()
        c.recreate(); idle()
        assertTrue(shown(c.get(), "Keep both languages loaded"))
        button(c.get(), "Undo").performClick(); idle()
        assertFalse(app.dev.load().keepLocalWarm)
        assertTrue(shown(c.get(), AdvancedPage.KEEP_WARM))
    }

    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test fun drawsThePage() = UiTestKit.shot(launch(), "advanced", "advanced.png")
}
