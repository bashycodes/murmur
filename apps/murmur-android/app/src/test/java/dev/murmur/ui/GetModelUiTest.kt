package dev.murmur.ui

import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.view.inputmethod.InputMethodManager
import android.view.inputmethod.InputMethodSubtype
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.core.AsrEngine
import dev.murmur.core.CommitStatus
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.HistoryRow
import dev.murmur.data.PhoneFallback
import dev.murmur.data.PhoneLanguages
import dev.murmur.server.Hub
import dev.murmur.server.LibraryJson
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerSlots
import dev.murmur.server.mobileData
import dev.murmur.ui.UiTestKit.idle
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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
import org.robolectric.shadows.ShadowToast
import java.io.File

/** Which languages this phone's speech models run, the "Get" buttons, and "Use this phone" after a failure elsewhere. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class GetModelUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val hub = Hub()
    private val transport = ServerDownloads.transport
    private val source = PhoneModels.source
    private var started = 0

    @Before fun setUp() {
        val list = LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText())
        PhoneModels.source = { list }
        ServerDownloads.transport = { hub }
        ServerDownloads.listeners.clear()
        shadowOf(ctx.getSystemService(ActivityManager::class.java)).setMemoryInfo(ActivityManager.MemoryInfo().apply { totalMem = 8L shl 30 })
        mobileData(app, false)
        app.dev.save(DevSettings.defaults().copy(functions = mapOf(Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.OFF)))
        parakeet()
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

    private fun parakeet() {
        app.settings.parakeetPath = model(File(app.engine.parakeetDir(), "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8")).path
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.PARAKEET))
    }

    private fun hebrew(use: Boolean = true): File = model(File(app.engine.hebrewDir(), "server-he")).also {
        File(it, HebrewModels.ENGINE_FILE).writeText("""{"engine":"sherpa_online","title":"Example Hebrew"}""")
        if (use) app.settings.hebrewModelPath = it.path
    }

    private fun whisper(name: String) = File(app.engine.modelsDir(), name).apply { writeText("x") }
    private fun language(l: String) = app.settings.save(app.settings.load().copy(language = l))

    // ---- languages ----

    @Test fun parakeetRunsEnglishAloneAndAHebrewModelAddsHebrew() {
        fun runs() = listOf("en", "fr", "he", "iw").map { PhoneLanguages.runs(app, it) }
        assertEquals(listOf(true, false, false, false), runs())
        hebrew()
        assertEquals(listOf(true, false, true, true), runs())
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.WHISPER))
        app.settings.modelPath = whisper("ggml-base.en-q5_1.bin").path
        assertEquals(listOf(true, false, true, true), runs())
        app.settings.modelPath = whisper("ggml-base-q5_1.bin").path
        assertEquals(listOf(true, true, true, true), runs())
    }

    @Test fun onlyAChosenLanguageOnThisPhoneCanBeMissing() {
        fun missing() = PhoneLanguages.missing(app)
        for (l in listOf("auto", "keyboard", "")) { language(l); assertNull("\"$l\"", missing()) }
        language("en"); assertNull(missing())
        language("he"); assertEquals("he", missing())
        language("fr"); assertEquals("fr", missing())
        app.dev.save(app.dev.load().copy(functions = app.dev.load().functions + (Fn.SPEECH to Engine.SERVER)))
        assertNull("speech runs on the server", missing())
    }

    @Test fun aModelThatIsHereAndUnusedIsNamed() {
        assertNull("Parakeet is in use", PhoneLanguages.installedFor(app, "en"))
        assertNull(PhoneLanguages.installedFor(app, "fr"))
        whisper("ggml-small-q5_1.bin"); whisper("ggml-tiny.en-q5_1.bin"); whisper("ggml-base-q5_1.bin.part")
        assertEquals("Whisper small", PhoneLanguages.installedFor(app, "fr"))
        assertNull("a Hebrew model replaces nothing, Whisper would", PhoneLanguages.installedFor(app, "he"))
        hebrew(use = false)
        assertEquals("Example Hebrew", PhoneLanguages.installedFor(app, "he"))
    }

    // ---- Get ----

    private fun start(code: String?): Activity {
        val a = Robolectric.buildActivity(NotesActivity::class.java).setup().visible().get()
        GetModel.start(DevUi(a), code) { started++ }
        idle()
        return a
    }

    private fun dialog() = ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing }

    @Test fun frenchAsksBeforeParakeetIsReplaced() {
        start("fr")
        val d = requireNotNull(dialog())
        assertEquals("Whisper will also replace Parakeet for English.", shadowOf(d).message.toString())
        assertEquals("Get", d.getButton(AlertDialog.BUTTON_POSITIVE).text.toString())
        d.getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        assertEquals("no", 0 to 0, started to hub.asked.size)
        assertEquals(AsrEngine.PARAKEET, app.settings.load().asrEngine)
        start("fr")
        dialog()!!.getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(1, started)
        ended()
        assertEquals(AsrEngine.WHISPER, app.settings.load().asrEngine)
        assertTrue(PhoneLanguages.runs(app, "fr"))
    }

    @Test fun hebrewReplacesNothingSoNothingIsAsked() {
        start("he")
        assertNull(dialog())
        assertEquals(1, started)
        ended()
        assertTrue(PhoneLanguages.runs(app, "he") && PhoneLanguages.runs(app, "en"))
    }

    @Test fun aModelThatIsHereIsUsedWithoutADownload() {
        val f = whisper("ggml-small-q5_1.bin")
        start("fr")
        val d = requireNotNull(dialog())
        assertEquals("Use", d.getButton(AlertDialog.BUTTON_POSITIVE).text.toString())
        d.getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(1 to 0, started to hub.asked.size)
        assertEquals(f.path, app.settings.modelPath)
        assertEquals(AsrEngine.WHISPER, app.settings.load().asrEngine)
    }

    @Test fun mobileDataStillAsksAndStartsOnlyOnYes() {
        app.settings.parakeetPath = null
        mobileData(app, true)
        start(null)
        assertEquals("Download 661 MB?", shadowOf(dialog()).title.toString())
        assertEquals(661L, GetModel.size(app, null) / 1_000_000)
        assertEquals(0, started)
        dialog()!!.getButton(AlertDialog.BUTTON_NEGATIVE).performClick(); idle()
        assertEquals(0, started)
    }

    @Test fun anotherDownloadStartedWhileItAskedIsSaid() {
        app.settings.parakeetPath = null
        mobileData(app, true)
        start(null)
        val ask = dialog()!!
        // Another page starts one, and it is still running at the answer.
        val go = java.util.concurrent.CountDownLatch(1)
        hub.first = { go.await() }
        val m = PhoneModels.recommended(app, "he")!!
        assertTrue(ServerDownloads.start(app, m, ServerSlots.plan(m, app.engine.modelDirs()).getOrThrow(), dev.murmur.data.ModelPages.Screen.HEBREW, serverJson = null))
        try {
            ask.getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
            assertEquals("Another model is downloading." to 0, ShadowToast.getTextOfLatestToast() to started)
        } finally { go.countDown() }
    }

    /** A download from elsewhere would stop by itself. */
    @Test fun withAServerItsLibraryIsOpened() {
        app.dev.save(app.dev.load().copy(host = "murmur.example.com"))
        val a = start("fr")
        assertEquals(ModelImportActivity::class.java.name, shadowOf(a).nextStartedActivity.component!!.className)
        assertEquals(0 to 0, started to hub.asked.size)
    }

    // ---- Use this phone ----

    private fun fail(hebrew: Boolean) = app.failures.after(
        app.dev.load(), HistoryRow(0, 1, null, CommitStatus.ERROR.name, "", "", false, 1, fallbackReason = "It failed."), hebrew, 1,
    )

    private fun away() = app.dev.save(app.dev.load().copy(
        host = "murmur.example.com",
        functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.OPENROUTER, Fn.CLEANUP to Engine.OPENROUTER),
        openRouterConsent = setOf(Fn.HEBREW_SPEECH, Fn.CLEANUP),
    ))

    @Test fun thisPhoneIsOfferedOnlyForALanguageItRuns() {
        away()
        assertFalse("nothing failed", PhoneFallback.offered(app))
        fail(hebrew = true)
        assertFalse("only Parakeet", PhoneFallback.offered(app))
        assertNull(PhoneFallback.use(app))
        hebrew()
        assertTrue(PhoneFallback.offered(app))
        fail(hebrew = false)
        for ((l, want) in listOf("auto" to true, "en" to true, "fr" to false)) { language(l); assertEquals(l, want, PhoneFallback.offered(app)) }
    }

    /** Speech alone would move, and the next Hebrew dictation would still go to the server that failed. */
    @Test fun notOfferedForHebrewWhileHebrewSpeechStaysElsewhere() {
        hebrew()
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.SERVER)))
        fail(hebrew = false)
        fun keyboard(tag: String) = shadowOf(ctx.getSystemService(InputMethodManager::class.java)).setCurrentInputMethodSubtype(
            InputMethodSubtype.InputMethodSubtypeBuilder().setLanguageTag(tag).build(),
        )
        keyboard("he")
        assertEquals("he", app.keyboardLanguage())
        assertFalse(PhoneFallback.offered(app))
        assertNull(PhoneFallback.use(app))
        assertEquals(Engine.SERVER, app.dev.load().functions[Fn.SPEECH])
        keyboard("en-US")
        assertTrue(PhoneFallback.offered(app))
        keyboard("he")
        app.dev.save(app.dev.load().copy(functions = app.dev.load().functions + (Fn.HEBREW_SPEECH to Engine.DEVICE)))
        assertTrue("Hebrew is on this phone already", PhoneFallback.offered(app))
    }

    @Test fun itMovesTheFailedJobAloneAndUndoBringsPlaceAndConsentBack() {
        away(); hebrew(); fail(hebrew = true)
        val before = app.dev.load()
        val undo = PhoneFallback.use(app)
        assertNotNull(undo)
        val d = app.dev.load()
        assertEquals(before.functions + (Fn.HEBREW_SPEECH to Engine.DEVICE), d.functions)
        assertEquals(setOf(Fn.CLEANUP), d.openRouterConsent)
        assertNull(app.failures.speech.value)
        undo!!()
        val back = app.dev.load()
        assertEquals(before.functions to before.openRouterConsent, back.functions to back.openRouterConsent)
        assertEquals(before.routeOrder to before.allowClient, back.routeOrder to back.allowClient)
    }

    @Test fun aJobMovedSinceIsNotOffered() {
        away(); fail(hebrew = false)
        assertTrue(PhoneFallback.offered(app))
        app.dev.save(app.dev.load().copy(functions = app.dev.load().functions + (Fn.SPEECH to Engine.OPENROUTER)))
        assertFalse(PhoneFallback.offered(app))
    }
}
