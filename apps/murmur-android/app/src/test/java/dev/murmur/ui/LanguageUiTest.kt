package dev.murmur.ui

import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.view.View
import android.view.inputmethod.InputMethodManager
import android.view.inputmethod.InputMethodSubtype
import android.widget.Button
import android.widget.EditText
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.core.AsrEngine
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.SettingsPages.Page
import dev.murmur.server.Hub
import dev.murmur.server.LibraryFailure
import dev.murmur.server.LibraryJson
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.mobileData
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.rowsTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog
import java.io.File
import java.util.concurrent.CountDownLatch

/** Settings › Language: the two lists, the search, and the speech model a language still needs. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class LanguageUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val hub = Hub()
    private val transport = ServerDownloads.transport
    private val source = PhoneModels.source

    @Before fun setUp() {
        val list = LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText())
        PhoneModels.source = { list }
        ServerDownloads.transport = { hub }
        ServerDownloads.listeners.clear()
        shadowOf(ctx.getSystemService(ActivityManager::class.java)).setMemoryInfo(ActivityManager.MemoryInfo().apply { totalMem = 8L shl 30 })
        mobileData(app, false)
        app.dev.save(DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.OFF)))
        app.settings.parakeetPath = model(File(app.engine.parakeetDir(), "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8")).path
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.PARAKEET))
        keyboard("en-US")
    }

    @After fun tearDown() {
        try { ended() } finally {
            PhoneModels.source = source
            ServerDownloads.transport = transport
            ServerDownloads.last = null
        }
    }

    private fun ended() {
        val end = System.currentTimeMillis() + 5_000
        while (ServerDownloads.job != null || Thread.getAllStackTraces().keys.any { it.name == "server-model-download" && it.isAlive }) {
            check(System.currentTimeMillis() < end) { "the download did not end" }
            Thread.sleep(5); idle()
        }
        idle()
    }

    private fun model(dir: File): File = dir.apply {
        mkdirs()
        for (n in HebrewModels.FILES) File(this, n).writeText("x")
    }

    private fun keyboard(tag: String) = shadowOf(ctx.getSystemService(InputMethodManager::class.java))
        .setCurrentInputMethodSubtype(InputMethodSubtype.InputMethodSubtypeBuilder().setLanguageTag(tag).build())

    private fun store(l: String) = app.settings.save(app.settings.load().copy(language = l))
    private fun stored() = app.settings.load().language
    private fun launch(): Activity = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.LANGUAGE)).setup().visible().get().also { idle() }
    private fun button(a: Activity, prefix: String) = walk(a.window.decorView).filterIsInstance<Button>().firstOrNull { it.text.startsWith(prefix) && UiTestKit.visible(it) }
    private fun search(a: Activity, q: String) { walk(a.window.decorView).filterIsInstance<EditText>().single().setText(q); idle() }
    /** The languages above the search field. */
    private fun first(a: Activity): List<String> = walk(a.window.decorView).takeWhile { it !is EditText }
        .filter { it.isClickable && it.createAccessibilityNodeInfo().isCheckable }.map { it.createAccessibilityNodeInfo().text.toString().substringBefore(". ") }
    private fun checked(a: Activity) = walk(a.window.decorView).filter { it.isClickable && it.createAccessibilityNodeInfo().isChecked }.map { it.createAccessibilityNodeInfo().text.toString().substringBefore(". ") }
    private fun automatic(a: Activity) = rowTitled(a, "Automatic").createAccessibilityNodeInfo().text.toString().substringAfter("Automatic. ", "")

    @Test fun theLikelyLanguagesStandFirstAndTheStoredOneIsAmongThem() {
        keyboard("fr-FR")
        store("sw")
        val a = launch()
        assertEquals(listOf("Automatic", "French", "English", "Swahili"), first(a))
        assertEquals(listOf("Swahili"), checked(a))
        assertEquals("not twice", 1, rowsTitled(a, "Swahili").size)
        assertTrue("every other one is below", rowsTitled(a, "Icelandic").isNotEmpty())
        for (gone in listOf("Keyboard language", "Phone language", "DICTATION LANGUAGE")) assertFalse(gone, gone in texts(a))
    }

    @Test fun theSearchFindsALanguageAndSaysWhenThereIsNone() {
        val a = launch()
        search(a, "swah")
        assertTrue(rowsTitled(a, "Icelandic").isEmpty())
        rowTitled(a, "Swahili").performClick(); idle()
        assertEquals("sw", stored())
        assertEquals(listOf("Swahili"), checked(a))
        search(a, "abc")
        assertTrue(texts(a).toString(), "No language called “abc”" in texts(a))
        search(a, "")
        assertTrue(rowsTitled(a, "Icelandic").isNotEmpty())
    }

    @Test fun aStoredKeyboardLanguageShowsItsRowAndUndoBringsItBackUntilThePageIsLeft() {
        store("keyboard")
        val a = launch()
        assertEquals(listOf("Keyboard language"), checked(a))
        rowTitled(a, "English").performClick(); idle()
        assertEquals("en", stored())
        assertFalse("Keyboard language" in first(a))
        button(a, "Undo")!!.performClick(); idle()
        assertEquals("keyboard", stored())
        assertEquals(listOf("Keyboard language"), checked(a))
        assertNull(button(a, "Undo"))
        rowTitled(a, "English").performClick(); idle()
        val b = launch()
        assertNull("the page was left", button(b, "Undo"))
        assertFalse("Keyboard language" in first(b))
    }

    /** The activity is made again: with a new page, from the same intent. */
    @Test fun turningThePhoneKeepsUndo() {
        store("keyboard")
        val c = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.LANGUAGE)).setup().visible(); idle()
        rowTitled(c.get(), "English").performClick(); idle()
        c.recreate(); idle()
        assertEquals(listOf("English"), checked(c.get()))
        button(c.get(), "Undo")!!.performClick(); idle()
        assertEquals("keyboard", stored())
        assertEquals(listOf("Keyboard language"), checked(c.get()))
    }

    @Test fun frenchWithParakeetNeedsAModelAndGetAsksBeforeItReplacesOne() {
        val a = launch()
        rowTitled(a, "French").performClick(); idle()
        assertTrue(texts(a).toString(), "French needs a speech model." in texts(a))
        val get = button(a, "Get")!!
        assertTrue(get.text.toString(), get.text.matches(Regex("""Get \d+ MB""")))
        // In French's own box, under its row.
        assertTrue(walk(rowTitled(a, "French").parent as View).any { it === get })
        val gate = CountDownLatch(1)
        hub.first = { gate.await() }
        get.performClick(); idle()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertTrue(shadowOf(d).title.toString(), shadowOf(d).title.startsWith("Replace "))
        d.getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        assertEquals(0, hub.asked.size)
        get.performClick(); idle()
        ShadowAlertDialog.getLatestAlertDialog().getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
        try {
            assertTrue(texts(a).toString(), texts(a).any { it.startsWith("Downloading the French model, ") })
            assertTrue(button(a, "Stop") != null && button(a, "Get") == null)
        } finally { gate.countDown() }
        ended()
        assertTrue(texts(a).toString(), texts(a).none { "speech model" in it && it.startsWith("French") || it.startsWith("Downloading") })
        assertEquals("the new model hears every language", "Murmur hears which one", automatic(a))
    }

    @Test fun aFailedDownloadSaysWhyAndOffersItAgain() {
        app.settings.parakeetPath = null
        store("fr")
        val a = launch()
        hub.then = { LibraryFailure("network", "no connection") }
        button(a, "Get")!!.performClick(); idle(); ended()
        assertTrue(texts(a).toString(), requireNotNull(ServerDownloads.last).text in texts(a))
        assertTrue(button(a, "Get") != null)
    }

    @Test fun automaticOffersTheKeyboardsLanguageOnThisPageOnly() {
        keyboard("fr-FR")
        val a = launch()
        assertEquals("auto", stored())
        assertTrue(walk(rowTitled(a, "Automatic").parent as View).any { it === button(a, "Get") })
        assertTrue("French needs a speech model." in texts(a))
        assertEquals("Parakeet hears no language", "English only with this speech model", automatic(a))
        assertTrue(texts(UiTestKit.settingsTab()).none { "needs a speech model" in it })
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", functions = mapOf(Fn.SPEECH to Engine.SERVER)))
        val b = launch()
        assertNull("speech runs on the server", button(b, "Get"))
        assertEquals("Murmur hears which one", automatic(b))
    }

    @Test fun automaticSaysWhatTheModelsHereDo() {
        val hebrew = model(File(app.engine.hebrewDir(), "server-he"))
        File(hebrew, HebrewModels.ENGINE_FILE).writeText("""{"engine":"sherpa_online","title":"Example Hebrew"}""")
        app.settings.hebrewModelPath = hebrew.path
        assertEquals("two models and nothing that tells them apart", "Follows your keyboard", automatic(launch()))
        app.settings.parakeetPath = null
        assertEquals("Hebrew only with this speech model", automatic(launch()))
        app.settings.hebrewModelPath = null
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.WHISPER))
        for ((file, line) in listOf("ggml-base.en-q5_1.bin" to "English only with this speech model", "ggml-base-q5_1.bin" to "Murmur hears which one")) {
            app.settings.modelPath = File(app.engine.modelsDir(), file).apply { writeText("x") }.path
            assertEquals(file, line, automatic(launch()))
        }
    }

    /** Opening it and searching change no setting. */
    @Test fun lookingWritesNothing() {
        for (l in listOf("auto", "keyboard", "", "sw", "he")) {
            store(l)
            val before = app.settings.load()
            search(launch(), "a")
            assertEquals(before, app.settings.load())
        }
    }
}
