package dev.murmur.ui

import android.content.DialogInterface
import android.widget.EditText
import dev.murmur.data.CustomCleanupSettings
import dev.murmur.data.DevSettings
import dev.murmur.data.FakeCustomAddress
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.LiteLLM
import org.junit.Assert.assertFalse
import org.robolectric.shadows.ShadowAlertDialog
import dev.murmur.ui.UiTestKit.idle
import android.widget.ImageButton
import android.widget.SeekBar
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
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
@Config(sdk = [34], application = TestMurmurApp::class)
class ReadAloudUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun reset() { app.settings.save(Settings()) }

    /** D193: Functions › Read aloud holds its engine, then the speed and a voice per language. */
    @Test fun readAloudsPageHasItsEngineASpeedAndAVoicePerLanguage() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, Fn.READ_ALOUD)).setup().visible().get()
        val bar = walk(a.window.decorView).filterIsInstance<SeekBar>().first { it.contentDescription == "Speed" }
        UiTestKit.assertShows(a, "Speed", "1×")
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.max, true)
        assertEquals(2f, app.settings.load().readAloudSpeed)
        assertTrue("2×" in texts(a))
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.min, true)
        assertEquals(0.5f, app.settings.load().readAloudSpeed)
        assertEquals("English voice, Automatic", rowTitled(a, "English voice").contentDescription)
        assertTrue(FunctionsPage.RUNS_ON in texts(a))
        assertFalse("nobody dictates in it here", "Hebrew voice" in texts(a))
        app.settings.save(app.settings.load().copy(readAloudVoices = mapOf("he" to "he-il-x-gone-local")))
        val b = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, Fn.READ_ALOUD)).setup().visible().get()
        assertEquals("a saved voice keeps its row", "Hebrew voice, he-il-x-gone-local", rowTitled(b, "Hebrew voice").contentDescription)
        rowTitled(b, "Hebrew voice").performClick()
        val next = shadowOf(b).nextStartedActivity
        assertEquals(Page.VOICE.name, next.getStringExtra(SettingsActivity.EXTRA_PAGE))
        assertEquals("he", next.getStringExtra(SettingsActivity.EXTRA_LANG))
        app.settings.save(app.settings.load().copy(readAloudSpeed = 1f))
    }

    private fun place() = Functions.engine(app.dev.load(), Fn.READ_ALOUD)

    @Test fun theAiServerAsksForTheModelThatReads() {
        val prev = LiteLLM.check
        FakeCustomAddress.install()
        try {
            app.dev.save(app.dev.load().copy(functions = mapOf(Fn.READ_ALOUD to Engine.DEVICE)))
            app.dev.saveCloud(cloud = app.dev.load().cloud.copy(customCleanup = CustomCleanupSettings("http://10.0.0.5:4000", "example-chat").withConsent(1)))
            val a = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, Fn.READ_ALOUD)).setup().visible().get()
            fun ask() { rowTitled(a, "AI server").performClick(); idle() }
            fun dialog() = ShadowAlertDialog.getLatestAlertDialog()
            ask()
            assertEquals("The model that reads aloud", shadowOf(dialog()).title.toString())
            dialog().getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); idle()
            assertEquals(Engine.DEVICE to "", place() to app.settings.load().readAloudServerModel)
            ask()
            dialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
            assertEquals("empty is no model", Engine.DEVICE, place())
            walk(dialog().window!!.decorView).filterIsInstance<EditText>().single().setText(" example-tts ")
            dialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
            assertEquals(Engine.OWN_AI to "example-tts", place() to app.settings.load().readAloudServerModel)
            // Both rows save as they are typed.
            val fields = walk(a.window.decorView).filterIsInstance<EditText>()
            assertEquals(2, fields.size)
            fields[0].setText("example-tts-2"); fields[1].setText("alloy"); idle()
            assertEquals("example-tts-2" to "alloy", app.settings.load().run { readAloudServerModel to readAloudServerVoice })
            UiTestKit.assertTouchTargets(a, "read aloud, AI server")
        } finally { LiteLLM.check = prev; app.dev.save(DevSettings.defaults()) }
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

    @Test fun aLanguageWithoutAVoiceOnlySaysSo() {
        app.settings.save(app.settings.load().copy(readAloudVoices = emptyMap()))
        val a = Robolectric.buildActivity(
            SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.VOICE).putExtra(SettingsActivity.EXTRA_LANG, "en"),
        ).setup().visible().get()
        fun shown() = walk(a.window.decorView).filterIsInstance<android.widget.TextView>().filter(UiTestKit::visible).map { it.text.toString() }
        org.robolectric.shadows.ShadowTextToSpeech.getLastTextToSpeechInstance().let { shadowOf(it).onInitListener.onInit(android.speech.tts.TextToSpeech.SUCCESS) }
        idle()
        assertTrue(shown().toString(), shown().any { it.startsWith("No English voice.") } && "Automatic" !in shown())
        for ((name, want) in mapOf("English" to "An", "Italian" to "An", "Urdu" to "An", "Ukrainian" to "A", "Hebrew" to "A")) assertEquals("$want $name voice", dev.murmur.ui.settings.VoicePage.aVoice(name))
    }
}
