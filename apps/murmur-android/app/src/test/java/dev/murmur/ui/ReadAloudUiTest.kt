package dev.murmur.ui

import android.widget.ImageButton
import android.widget.SeekBar
import dev.murmur.MurmurApp
import dev.murmur.data.Functions.Fn
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Read aloud's page (its engine, the speed, a voice per language) and one language's voices. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class ReadAloudUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun reset() { app.settings.save(Settings()) }

    /** D193: Functions › Read aloud holds its engine, then the speed and a voice per language. */
    @Test fun readAloudsPageHasItsEngineASpeedAndAVoicePerLanguage() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, Fn.READ_ALOUD)).setup().visible().get()
        val bar = walk(a.window.decorView).filterIsInstance<SeekBar>().first { it.contentDescription == "Reading speed" }
        UiTestKit.assertShows(a, "Reading speed", "VOICE PER LANGUAGE", "1×")
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.max, true)
        assertEquals(2f, app.settings.load().readAloudSpeed)
        assertTrue("2×" in texts(a))
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.min, true)
        assertEquals(0.5f, app.settings.load().readAloudSpeed)
        assertEquals("English, Automatic", rowTitled(a, "English").contentDescription)
        assertEquals("Hebrew, Automatic", rowTitled(a, "Hebrew").contentDescription)
        assertTrue(FunctionsPage.RUNS_ON in texts(a))
        rowTitled(a, "Hebrew").performClick()
        val next = shadowOf(a).nextStartedActivity
        assertEquals(Page.VOICE.name, next.getStringExtra(SettingsActivity.EXTRA_PAGE))
        assertEquals("he", next.getStringExtra(SettingsActivity.EXTRA_LANG))
        app.settings.save(app.settings.load().copy(readAloudSpeed = 1f))
    }

    @Test fun theVoicePageListsAutomaticFirstWithASampleAndSavesPerLanguage() {
        app.settings.save(app.settings.load().copy(readAloudVoices = mapOf("he" to "he-il-x-gone-local", "en" to "en-us-x-iol-local")))
        val a = Robolectric.buildActivity(
            SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.VOICE).putExtra(SettingsActivity.EXTRA_LANG, "he"),
        ).setup().get()
        val t = texts(a)
        assertTrue(t.toString(), "Hebrew voice" in t)
        assertTrue("Automatic first", t.indexOf("Automatic") in 0 until t.indexOf("Not installed now: reads as Automatic"))
        val play = walk(a.window.decorView).filterIsInstance<ImageButton>().map { it.contentDescription.toString() }
        assertTrue(play.toString(), "Play a sample of Automatic" in play)
        walk(a.window.decorView).filterIsInstance<ImageButton>().first { it.contentDescription == "Play a sample of Automatic" }.performClick()
        rowTitled(a, "Automatic").performClick()
        assertEquals("only this language's voice changes", mapOf("en" to "en-us-x-iol-local"), app.settings.load().readAloudVoices)
        app.settings.save(app.settings.load().copy(readAloudVoices = emptyMap()))
    }
}
