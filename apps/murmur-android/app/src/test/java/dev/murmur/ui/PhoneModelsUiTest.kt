package dev.murmur.ui

import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.database.MatrixCursor
import android.net.Uri
import android.provider.OpenableColumns
import android.widget.Button
import dev.murmur.MurmurApp
import dev.murmur.core.AsrEngine
import dev.murmur.data.Functions
import dev.murmur.data.HebrewModels
import dev.murmur.data.ModelPages.Screen
import dev.murmur.data.Settings
import dev.murmur.server.LibraryFailure
import dev.murmur.server.LibraryFile
import dev.murmur.server.LibraryJson
import dev.murmur.server.LibraryTransport
import dev.murmur.server.ListResult
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerSlots
import dev.murmur.server.mobileData
import dev.murmur.ui.UiTestKit.idle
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
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowAlertDialog
import java.io.File
import java.io.RandomAccessFile
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch

/**
 * D238: a phone without a Murmur server downloads its speech model from the app's own list. The list
 * is the shared one, as murmur-ffi gives it (fixture); the client is tested in murmur-remote.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PhoneModelsUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    /**
     * Hugging Face through `murmur_remote::library`: what arrives goes to `part`, which outlives a
     * break and a stop but not a wrong end. The files are empty space of the right size.
     */
    private class Hub : LibraryTransport {
        /** Each file asked for, and what was here of it. */
        val asked = CopyOnWriteArrayList<Pair<String, Long>>()
        /** Runs once, before anything arrives. */
        @Volatile var first: () -> Unit = {}
        /** Runs once, when [upTo] of the file is here; what it returns ends the download. */
        @Volatile var then: (() -> LibraryFailure?)? = null
        @Volatile var upTo = 0.5
        /** Runs when a file has its name. */
        @Volatile var done: () -> Unit = {}
        /** A file here that has the right size and isn't the model's. */
        @Volatile var wrong: File? = null

        override fun list(): ListResult = error("the list needs no network")

        override fun download(modelId: String, file: LibraryFile, dest: File, part: File, onProgress: (Long) -> Unit, cancelled: () -> Boolean): LibraryFailure? {
            if (dest.length() == file.size && dest != wrong) { onProgress(file.size); return null }
            onProgress(part.length())
            if (cancelled()) return LibraryFailure("cancelled", "cancelled")
            asked += file.name to part.length()
            first(); first = {}
            fun reach(n: Long) { RandomAccessFile(part, "rw").use { it.setLength(n) }; onProgress(n) }
            reach(maxOf(part.length(), (file.size * upTo).toLong()))
            val end = then.also { then = null }?.invoke()
            if (end?.kind == "mismatch") part.delete()
            if (end != null) return end
            if (cancelled()) return LibraryFailure("cancelled", "cancelled")
            reach(file.size)
            check(part.renameTo(dest))
            if (dest == wrong) wrong = null
            done()
            return null
        }
    }

    private val hub = Hub()
    private val transport = ServerDownloads.transport
    private val source = PhoneModels.source
    private var server: String? = "?"

    @Before fun setUp() {
        val list = LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText())
        PhoneModels.source = { list }
        ServerDownloads.transport = { server = it; hub }
        // An earlier test's page would take the message of a download that ended.
        ServerDownloads.listeners.clear()
        ram(8)
        mobileData(app, false)
    }

    @After fun tearDown() {
        try { ended() } finally {
            PhoneModels.source = source
            ServerDownloads.transport = transport
            ServerDownloads.last = null
        }
    }

    private fun ram(gb: Int) = shadowOf(ctx.getSystemService(ActivityManager::class.java)).setMemoryInfo(ActivityManager.MemoryInfo().apply { totalMem = gb.toLong() shl 30 })

    private fun waitFor(what: String, cond: () -> Boolean) {
        val end = System.currentTimeMillis() + 5_000
        while (!cond()) {
            if (System.currentTimeMillis() > end) throw AssertionError("timed out: $what")
            Thread.sleep(5); idle()
        }
        idle()
    }

    /** Its thread too: that tells the pages after the job is gone. */
    private fun ended() = waitFor("the download") {
        ServerDownloads.job == null && Thread.getAllStackTraces().keys.none { it.name == "server-model-download" && it.isAlive }
    }

    private fun intent(s: Screen) = when (s) {
        Screen.WHISPER -> Intent(ctx, ModelImportActivity::class.java)
        Screen.PARAKEET -> ModelImportActivity.parakeetIntent(ctx)
        Screen.HEBREW -> ModelImportActivity.hebrewIntent(ctx)
        Screen.LLM -> ModelImportActivity.llmIntent(ctx)
    }

    private fun page(s: Screen) = Robolectric.buildActivity(ModelImportActivity::class.java, intent(s)).setup().visible()
    private fun open(s: Screen): Activity = page(s).get()

    private fun button(a: Activity, says: String) = walk(a.window.decorView).filterIsInstance<Button>().firstOrNull { it.contentDescription == says }
    private fun tap(a: Activity, says: String) { requireNotNull(button(a, says)) { "$says not in ${texts(a)}" }.performClick(); idle() }
    private fun dialog() = ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing }
    private fun answer(which: Int) { dialog()!!.getButton(which).performClick(); idle() }
    private fun shows(a: Activity, text: String) = assertTrue("$text not in ${texts(a)}", texts(a).any { text in it })

    private val baseEn get() = File(app.engine.modelsDir(), "ggml-base.en-q5_1.bin")
    private val basePart get() = File(app.engine.modelsDir(), "ggml-base.en-q5_1.bin.part")

    // ---- the list ----

    @Test fun theListHasSizesAndLanguagesAndOneModelToBeginWith() {
        val a = open(Screen.PARAKEET)
        val t = texts(a)
        for (want in listOf("DOWNLOAD", "Parakeet TDT 0.6B", "English · fastest", "Download 661 MB", "Recommended", "Parakeet unified 0.6B", "Download 663 MB", "Import model folder…")) assertTrue("$want in $t", want in t)
        assertEquals(1, t.count { it == "Recommended" })
        assertFalse("no links to copy beside the downloads", "RECOMMENDED" in t || "FROM THE MURMUR SERVER" in t)
        UiTestKit.assertTouchTargets(a, "parakeet")
        // Hebrew, with the language-detection file that comes along.
        val he = texts(open(Screen.HEBREW))
        for (want in listOf("Zipformer Hebrew", "Hebrew · small and fast", "Download 104 MB", "Parakeet Hebrew", "Recommended")) assertTrue("$want in $he", want in he)
        assertEquals("said once: $he", 1, he.count { it.contains("recommended", ignoreCase = true) })
        assertFalse("a download is no import: $he", he.any { "None imported" in it })
        val whisper = texts(open(Screen.WHISPER))
        assertEquals(6, whisper.count { it.startsWith("Download ") })
        assertFalse("it is on the Parakeet page", "Recommended" in whisper)
        assertEquals("nothing is fetched before a tap", 0, hub.asked.size)
        // AI cleanup models are not on the list.
        assertFalse("DOWNLOAD" in texts(open(Screen.LLM)))
    }

    @Test fun onlyWhatThisPhoneRunsIsOffered() {
        ram(3)
        assertFalse("DOWNLOAD" in texts(open(Screen.PARAKEET)))
        assertFalse(texts(open(Screen.HEBREW)).any { "Parakeet Hebrew" == it })
        val t = texts(open(Screen.WHISPER))
        assertEquals("the recommended one comes first", "Whisper base English", t[t.indexOf("DOWNLOAD") + 1])
        assertTrue("Recommended" in t)
    }

    @Test fun theModelToBeginWithFollowsTheLanguageAndThePhone() {
        fun best(language: String?) = PhoneModels.recommended(app, language)?.id
        assertEquals("the phone's language is English", "parakeet-tdt-0.6b-v2-int8", PhoneModels.recommended(app)?.id)
        assertEquals("zipformer-he-int8", best("he"))
        assertEquals("whisper-base-q5_1", best("fr"))
        app.settings.save(Settings(language = "he"))
        assertEquals("zipformer-he-int8", PhoneModels.recommended(app)?.id)
        ram(3)
        assertEquals("whisper-base-en-q5_1", best("en"))
        ram(1)
        assertEquals("whisper-tiny-en-q5_1", best("en"))
        assertEquals("whisper-base-q5_1", best("fr"))
    }

    @Test fun withAServerItsLibraryStaysTheOffer() {
        app.dev.save(app.dev.load().copy(host = "murmur.example.com"))
        for (s in listOf(Screen.WHISPER, Screen.PARAKEET, Screen.HEBREW)) {
            val t = texts(open(s))
            assertTrue("$t", "FROM THE MURMUR SERVER" in t && "Show models on the Murmur server" in t && "RECOMMENDED" in t)
            assertFalse("$t", "DOWNLOAD" in t)
            assertTrue(PhoneModels.on(app, s).isEmpty())
        }
    }

    @Test fun thisPhonesPageLeadsToTheModelToBeginWith() {
        fun phone() = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, Functions.Engine.DEVICE)).setup().visible().get()
        fun opens(a: Activity): String? {
            walk(a.window.decorView).filterIsInstance<Button>().first { it.text == "Choose a model" }.performClick()
            return shadowOf(a).nextStartedActivity.getStringExtra(ModelImportActivity.EXTRA_KIND)
        }
        val a = phone()
        shows(a, "No model yet")
        assertEquals(ModelImportActivity.KIND_PARAKEET, opens(a))
        app.settings.save(app.settings.load().copy(language = "he"))
        assertEquals(ModelImportActivity.KIND_HEBREW, opens(phone()))
        app.settings.save(app.settings.load().copy(language = "fr"))
        assertNull(opens(phone()))
    }

    // ---- the download ----

    @Test fun aTapOnWifiDownloadsAndTheModelIsInUse() {
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.PARAKEET))
        val a = open(Screen.WHISPER)
        tap(a, "Download 59 MB, Whisper base English")
        assertNull("Wi-Fi: no question", dialog())
        ended()
        assertNull("from the app's own list", server)
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
        assertEquals(AsrEngine.WHISPER, app.settings.load().asrEngine)
        shows(a, "In use")
        assertNull(button(a, "Use, Whisper base English"))
        // A second model, and back to the first: nothing is fetched for that.
        tap(a, "Download 32 MB, Whisper tiny English"); ended()
        val fetched = hub.asked.size
        tap(a, "Use, Whisper base English"); ended()
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
        assertEquals(fetched, hub.asked.size)
    }

    @Test fun theHebrewModelBringsItsLanguageDetection() {
        app.settings.save(app.settings.load().copy(language = "he"))
        val a = open(Screen.HEBREW)
        tap(a, "Download 104 MB, Zipformer Hebrew"); ended()
        assertEquals(5, hub.asked.size)
        assertTrue("Hebrew is dictated on the phone now", app.engine.phoneSpeechReady())
        assertTrue(HebrewModels.lidPath(app.engine.hebrewDir()) != null)
        // The other one has that file now, which is no try of its own.
        assertTrue(button(a, "Download 672 MB, Parakeet Hebrew") != null)
    }

    @Test fun mobileDataAsksFirst() {
        mobileData(app, true)
        val a = open(Screen.PARAKEET)
        tap(a, "Download 661 MB, Parakeet TDT 0.6B")
        assertEquals("Download 661 MB?" to "This is mobile data or a limited connection.", shadowOf(dialog()).run { title.toString() to message.toString() })
        answer(AlertDialog.BUTTON_NEGATIVE)
        assertNull(ServerDownloads.job)
        assertEquals("no", 0, hub.asked.size)
        tap(a, "Download 661 MB, Parakeet TDT 0.6B"); answer(AlertDialog.BUTTON_POSITIVE); ended()
        assertEquals("yes", 4, hub.asked.size)
        assertTrue(app.settings.parakeetPath!!.endsWith("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8"))
    }

    /** Wi-Fi was left on the way: the yes to it was not a yes to mobile data. */
    @Test fun itStopsWhenWifiBecomesMobileData() {
        hub.first = { mobileData(app, true) }
        val a = open(Screen.WHISPER)
        tap(a, "Download 59 MB, Whisper base English"); ended()
        shows(a, "Download stopped: this is mobile data now; tap Resume to continue.")
        assertEquals(BASE_EN / 2, basePart.length())
        tap(a, "Resume 29 MB, Whisper base English")
        assertEquals("Download 29 MB?", shadowOf(dialog()).title.toString())
        answer(AlertDialog.BUTTON_POSITIVE); ended()
        assertEquals("ggml-base.en-q5_1.bin" to BASE_EN / 2, hub.asked.last())
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
    }

    private val parakeet get() = File(app.engine.parakeetDir(), "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8")

    /** Two models of several files; the second is in use. */
    private fun twoParakeets(): Activity {
        val a = open(Screen.PARAKEET)
        tap(a, "Download 661 MB, Parakeet TDT 0.6B"); ended()
        tap(a, "Download 663 MB, Parakeet unified 0.6B"); ended()
        mobileData(app, true)
        hub.asked.clear()
        return a
    }

    @Test fun useNeedsNoNetwork() {
        val a = twoParakeets()
        tap(a, "Use, Parakeet TDT 0.6B"); ended()
        assertNull(dialog())
        assertEquals(parakeet.absolutePath, app.settings.parakeetPath)
        assertEquals(0, hub.asked.size)
    }

    /** Its size counted as here when the button was tapped, so nobody agreed to fetch it. */
    @Test fun aWrongFileThatIsHereIsNotFetchedWithoutAsking() {
        val a = twoParakeets()
        hub.wrong = File(parakeet, "encoder.int8.onnx")
        tap(a, "Use, Parakeet TDT 0.6B"); ended()
        assertEquals(0, hub.asked.size)
        shows(a, "The downloaded file was wrong, so it was deleted. Try again.")
        tap(a, "Resume 652 MB, Parakeet TDT 0.6B")
        assertEquals("Download 652 MB?", shadowOf(dialog()).title.toString())
        answer(AlertDialog.BUTTON_POSITIVE); ended()
        assertEquals(listOf("encoder.int8.onnx"), hub.asked.map { it.first })
        assertEquals(parakeet.absolutePath, app.settings.parakeetPath)
    }

    /** A yes to 7 MB is not a yes to a wrong file beside them. */
    @Test fun aYesIsForTheSizeThatWasShown() {
        twoParakeets()
        hub.wrong = File(parakeet, "encoder.int8.onnx")
        File(parakeet, "decoder.int8.onnx").delete()
        // The first page is closed.
        ServerDownloads.listeners.clear()
        val b = open(Screen.PARAKEET)
        tap(b, "Resume 7 MB, Parakeet TDT 0.6B"); answer(AlertDialog.BUTTON_POSITIVE); ended()
        assertFalse("${hub.asked}", hub.asked.any { it.first == "encoder.int8.onnx" })
        shows(b, "The downloaded file was wrong, so it was deleted. Try again.")
    }

    private fun setServer() = app.dev.save(app.dev.load().copy(host = "murmur.example.com"))

    /** Set by hand, by an organization's setup or by a backup: nothing more comes from Hugging Face. */
    @Test fun aServerThatIsSetMeanwhileStopsIt() {
        hub.then = { setServer(); null }
        val a = open(Screen.WHISPER)
        tap(a, "Download 59 MB, Whisper base English"); ended()
        assertFalse(baseEn.exists())
        assertEquals("what arrived is kept", BASE_EN / 2, basePart.length())
        assertNull(app.settings.modelPath)
        shows(a, "Download stopped: this phone uses your Murmur server now.")
        shows(a, "FROM THE MURMUR SERVER")
    }

    @Test fun aServerThatIsSetAsItEndsKeepsTheModelInUse() {
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.PARAKEET))
        hub.done = ::setServer
        tap(open(Screen.WHISPER), "Download 59 MB, Whisper base English"); ended()
        assertTrue(baseEn.exists())
        assertNull(app.settings.modelPath)
        assertEquals(AsrEngine.PARAKEET, app.settings.load().asrEngine)
    }

    /** A document's name and size, as a file manager gives them. */
    class Documents : ContentProvider() {
        override fun onCreate() = true
        override fun query(uri: Uri, projection: Array<String>?, selection: String?, args: Array<String>?, order: String?) =
            MatrixCursor(arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)).apply { addRow(arrayOf(uri.lastPathSegment, 2_000_000L)) }
        override fun getType(uri: Uri): String? = null
        override fun insert(uri: Uri, values: ContentValues?): Uri? = null
        override fun delete(uri: Uri, selection: String?, args: Array<String>?) = 0
        override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?) = 0
    }

    @Test fun anImportOfTheSameFileLeavesTheDownloadAlone() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); null }
        val a = open(Screen.WHISPER)
        tap(a, "Download 59 MB, Whisper base English")
        waitFor("half of it") { basePart.length() == BASE_EN / 2 }
        Robolectric.buildContentProvider(Documents::class.java).create("documents")
        val uri = Uri.parse("content://documents/${baseEn.name}")
        shadowOf(ctx.contentResolver).registerInputStreamSupplier(uri) { ("lmgg".toByteArray() + ByteArray(2_000_000)).inputStream() }
        walk(a.window.decorView).filterIsInstance<Button>().first { it.text == "Import model file…" }.performClick()
        shadowOf(a).receiveResult(shadowOf(a).nextStartedActivityForResult.intent, Activity.RESULT_OK, Intent().setData(uri))
        waitFor("the import") { !app.importingModel }
        val (part, imported) = basePart.length() to baseEn.length()
        go.countDown(); ended()
        assertEquals("the download's own", BASE_EN / 2, part)
        assertEquals(2_000_004L, imported)
        assertEquals("the checked file is the last one", BASE_EN, baseEn.length())
    }

    @Test fun aCancelAsTheLastFileCompletesLeavesAWholeModel() {
        fun cancel() { ServerDownloads.job!!.cancel.set(true) }
        val m = PhoneModels.recommended(app, "he")!!
        val plan = ServerSlots.plan(m, app.engine.modelDirs()).getOrThrow()
        hub.done = { if (plan.installed) cancel() }
        val a = open(Screen.HEBREW)
        tap(a, "Download 104 MB, Zipformer Hebrew"); ended()
        assertTrue(plan.installed)
        assertEquals(plan.target.absolutePath, app.settings.hebrewModelPath)
        // And while a model that is here is only checked.
        app.settings.hebrewModelPath = null
        val b = open(Screen.HEBREW)
        tap(b, "Use, Zipformer Hebrew"); ServerDownloads.job?.cancel?.set(true); ended()
        assertTrue(plan.installed)
    }

    @Test fun itGoesOnAfterABreakAndAfterARestartOfTheApp() {
        hub.then = { LibraryFailure("network", "connection reset") }
        val a = open(Screen.WHISPER)
        tap(a, "Download 59 MB, Whisper base English"); ended()
        shows(a, "Download stopped: connection reset; tap Resume to continue.")
        assertNull(app.settings.modelPath)
        // All a restart leaves is on the disk.
        ServerDownloads.last = null
        val b = open(Screen.WHISPER)
        assertFalse(texts(b).any { "stopped" in it })
        tap(b, "Resume 29 MB, Whisper base English"); ended()
        assertEquals(listOf(0L, BASE_EN / 2), hub.asked.map { it.second })
        assertEquals(BASE_EN, baseEn.length())
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
    }

    @Test fun aWrongFileIsDeletedAndSaidSo() {
        hub.then = { LibraryFailure("mismatch", "SHA-256 differs") }
        val a = open(Screen.WHISPER)
        tap(a, "Download 59 MB, Whisper base English"); ended()
        shows(a, "The downloaded file was wrong, so it was deleted. Try again.")
        assertFalse(baseEn.exists() || basePart.exists())
        assertNull(app.settings.modelPath)
        tap(a, "Download 59 MB, Whisper base English"); ended()
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
    }

    @Test fun withoutRoomNothingStarts() {
        val m = (PhoneModels.source() as ListResult.Ok).models.first { it.id == "whisper-base-q5_1" }
        val huge = m.copy(id = "huge", title = "Huge", catalogueId = null, files = listOf(LibraryFile("huge.bin", 1L shl 60, "0".repeat(64))))
        PhoneModels.source = { ListResult.Ok(listOf(huge)) }
        mobileData(app, true)
        val a = open(Screen.WHISPER)
        walk(a.window.decorView).filterIsInstance<Button>().first { it.text.startsWith("Download ") }.performClick(); idle()
        shows(a, "Not enough free space: needs 1152921504.6 GB")
        assertNull("not even a question", dialog())
        assertEquals(0, hub.asked.size)
    }

    @Test fun cancelKeepsNothing() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); null }
        val a = open(Screen.WHISPER)
        tap(a, "Download 59 MB, Whisper base English")
        waitFor("half of it") { basePart.length() == BASE_EN / 2 }
        assertFalse("one at a time", button(a, "Download 32 MB, Whisper tiny English")!!.isEnabled)
        tap(a, "Cancel downloading Whisper base English"); go.countDown(); ended()
        shows(a, "Download cancelled; nothing of the unfinished file was kept.")
        assertFalse(baseEn.exists() || basePart.exists())
        assertTrue(button(a, "Download 59 MB, Whisper base English")!!.isEnabled)
        assertNull(app.settings.modelPath)
    }

    @Test fun thePageCanBeLeftAndOpenedAgain() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); null }
        val first = page(Screen.WHISPER)
        tap(first.get(), "Download 59 MB, Whisper base English")
        waitFor("half of it") { basePart.length() == BASE_EN / 2 }
        first.pause().stop().destroy()
        val again = page(Screen.WHISPER)
        shows(again.get(), "Downloading Whisper base English… 29 / 59 MB (49 %)")
        assertTrue(button(again.get(), "Cancel downloading Whisper base English") != null)
        again.pause().stop().destroy()
        // No page is open when it ends.
        go.countDown(); ended()
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
        shows(open(Screen.WHISPER), "In use")
    }

    @Test fun aFailureWhileThePageWasAwayIsSaidThere() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); LibraryFailure("network", "connection reset") }
        val first = page(Screen.WHISPER)
        tap(first.get(), "Download 59 MB, Whisper base English")
        first.pause().stop().destroy()
        go.countDown(); ended()
        val a = open(Screen.WHISPER)
        shows(a, "Download stopped: connection reset; tap Resume to continue.")
        assertTrue("one row says it", texts(a).count { "stopped" in it } == 1)
    }

    /** What a page of its own needs (first-run setup): the model, one call, [ServerDownloads]. */
    @Test fun anotherPageStartsItWithOneCall() {
        val a = Robolectric.buildActivity(OrgSetupActivity::class.java).setup().visible().get()
        val m = PhoneModels.recommended(app)!!
        assertNull(PhoneModels.download(DevUi(a), m))
        ended()
        assertEquals(ServerSlots.plan(m, app.engine.modelDirs()).getOrThrow().target.absolutePath, app.settings.parakeetPath)
        assertEquals("Parakeet TDT 0.6B is ready.", ServerDownloads.last?.text)
    }

    // ---- how it looks ----

    private fun draw(name: String) {
        ram(3)
        fun shot(a: Activity, state: String) { UiTestKit.shot(a, "phone-model-download", "$state-$name.png"); UiTestKit.assertTouchTargets(a, "$state-$name") }
        val a = open(Screen.WHISPER)
        shot(a, "1-list")
        val go = CountDownLatch(1)
        hub.then = { go.await(); LibraryFailure("network", "connection reset") }
        tap(a, "Download 59 MB, Whisper base English")
        waitFor("half of it") { basePart.length() == BASE_EN / 2 }
        shot(open(Screen.WHISPER), "2-downloading")
        go.countDown(); ended()
        shows(a, "Download stopped")
        shot(a, "3-stopped")
        hub.then = { LibraryFailure("mismatch", "SHA-256 differs") }
        tap(a, "Resume 29 MB, Whisper base English"); ended()
        shows(a, "was wrong")
        shot(a, "4-wrong-file")
        tap(a, "Download 59 MB, Whisper base English"); ended()
        shows(a, "In use")
        shot(a, "5-done")
        ram(8)
        shot(open(Screen.PARAKEET), "6-parakeet")
        shot(open(Screen.HEBREW), "7-hebrew")
    }

    @Test fun drawLight() = draw("light")
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDark() = draw("dark")
    @Test fun drawLightLargest() { RuntimeEnvironment.setFontScale(2f); draw("light-largest") }
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDarkLargest() { RuntimeEnvironment.setFontScale(2f); draw("dark-largest") }

    private companion object {
        const val BASE_EN = 59_721_011L
    }
}
