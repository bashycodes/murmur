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
import android.view.View
import android.widget.Button
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.core.AsrEngine
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.Settings
import dev.murmur.server.Hub
import dev.murmur.server.LibraryFailure
import dev.murmur.server.LibraryFile
import dev.murmur.server.LibraryJson
import dev.murmur.server.ListResult
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerSlots
import dev.murmur.server.mobileData
import dev.murmur.ui.UiTestKit.idle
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
import java.util.concurrent.CountDownLatch

/**
 * "Get a model": a phone gets its models from the Murmur server that is set (D41), else from the app's own list
 * (D238). That list is the shared one, as murmur-ffi gives it (fixture); the client is tested in murmur-remote.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PhoneModelsUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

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

    /** The page's words; a size has a no-break space in it. */
    private fun texts(a: Activity) = UiTestKit.texts(a).map(::plain)
    private fun plain(s: String) = s.replace('\u00a0', ' ')

    private fun page(i: Intent = ModelImportActivity.getIntent(ctx)) = Robolectric.buildActivity(ModelImportActivity::class.java, i).setup().visible()
    private fun open(i: Intent = ModelImportActivity.getIntent(ctx)): Activity = page(i).get()

    /** The row that offers "Get 59 MB, Whisper base English": the button's word, the size its line shows, the model. */
    private fun button(a: Activity, says: String): View? {
        val (does, size, title) = Regex("(\\w+)( [\\d.]+ [MG]B)?, (.*)").matchEntire(says)!!.destructured
        return walk(a.window.decorView).firstOrNull { v ->
            v.isClickable && plain(v.contentDescription?.toString().orEmpty()).let { it.startsWith("$title. ") && it.endsWith(". double-tap to $does") && size in it }
        }
    }
    private fun tap(a: Activity, says: String) {
        val b = requireNotNull(button(a, says)) { "$says not in ${texts(a)}" }
        assertTrue(says, b.isEnabled)
        b.performClick(); idle()
    }
    private fun dialog() = ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing }
    private fun answer(which: Int) { dialog()!!.getButton(which).performClick(); idle() }
    private fun shows(a: Activity, text: String) = assertTrue("$text not in ${texts(a)}", texts(a).any { text in it })

    private val baseEn get() = File(app.engine.modelsDir(), "ggml-base.en-q5_1.bin")
    private val basePart get() = File(app.engine.modelsDir(), "ggml-base.en-q5_1.bin.part")

    // ---- the list ----

    private fun line(a: Activity, title: String) = texts(a).let { t -> t[t.indexOf(title) + 1] }

    @Test fun onePageHasEveryModelWithItsLanguagesAndItsSize() {
        val a = open()
        val t = texts(a)
        assertEquals("Get a model", a.title.toString())
        for ((title, says) in listOf(
            "Parakeet TDT 0.6B" to "Recommended · English · fast and accurate · 661 MB",
            "Whisper small" to "Many languages · more accurate, slower · 190 MB",
            "Whisper tiny English" to "English only · fastest, basic quality · 32 MB",
            "Qwen2.5 1.5B Instruct" to "Recommended · Best quality; about 3× slower · 1.1 GB",
            "Qwen2.5 0.5B Instruct" to "Faster; misses some corrections · 491 MB",
        )) assertEquals(title, says, line(a, title))
        assertEquals("eight speech models and two for AI cleanup", 10, t.count { it == "Get" })
        assertEquals("one is the fastest", 1, t.count { "fastest" in it })
        assertFalse("nobody here speaks Hebrew", t.any { "Hebrew" in it })
        assertEquals("one of each kind", 2, t.count { it.startsWith("Recommended") })
        assertTrue(t.toString(), t.indexOf("Speech") < t.indexOf("Parakeet TDT 0.6B") && t.indexOf("AI cleanup") < t.indexOf("Qwen2.5 1.5B Instruct"))
        assertEquals("Import a file", t.last { it.isNotEmpty() })
        // No file names, addresses or engine names, and nothing to say about where it comes from.
        for (gone in listOf(".bin", ".gguf", "http", "ggml", "sherpa", "llama.cpp", "Hugging", "Murmur server")) assertFalse(gone, t.any { gone in it })
        assertEquals("nothing is fetched before a tap", 0, hub.asked.size)
        UiTestKit.assertTouchTargets(a, "get a model")
        assertTrue("a number keeps its unit", UiTestKit.texts(a).none { Regex("\\d [MG]B").containsMatchIn(it) })
        val ai = texts(open(ModelImportActivity.getIntent(ctx, ai = true)))
        assertTrue("$ai", ai.indexOf("AI cleanup") in 0 until ai.indexOf("Speech"))
    }

    @Test fun onlyWhatThisPhoneRunsIsOffered() {
        ram(3)
        val t = texts(open())
        assertFalse("$t", t.any { "Parakeet" in it || it == "Qwen2.5 1.5B Instruct" })
        assertEquals("the recommended one comes first", "Whisper base English", t[t.indexOf("Speech") + 1])
        assertEquals("no AI model is recommended here", 1, t.count { it.startsWith("Recommended") })
        // No phone runs Llama 3B, whoever has it.
        ram(16); setServer()
        val a = open(); listed(a)
        assertFalse(texts(a).any { "Llama" in it })
    }

    @Test fun anAiModelComesFromTheListToo() {
        val a = open()
        tap(a, "Get 491 MB, Qwen2.5 0.5B Instruct")
        assertNull("it replaces nothing", dialog())
        ended()
        assertNull("from the app's own list", server)
        assertEquals("qwen2.5-0.5b-instruct-q4_k_m.gguf", File(app.settings.llmModelPath!!).name)
        // D178: a model moves no job.
        shows(a, "For cleanup, pick This phone on AI cleanup.")
        assertEquals("On this phone", texts(a).let { it[it.indexOf("Qwen2.5 0.5B Instruct") + 2] })
        app.dev.save(app.dev.load().copy(functions = mapOf(Fn.CLEANUP to Engine.DEVICE)))
        assertEquals("In use", texts(open()).let { it[it.indexOf("Qwen2.5 0.5B Instruct") + 2] })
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

    /** Get a model: what fits the person's languages first. */
    @Test fun theLanguagesInUseComeFirst() {
        app.settings.save(app.settings.load().copy(language = "he"))
        val a = open()
        // With the language-detection file that comes along.
        assertEquals("Recommended · Hebrew · small and fast · 104 MB", line(a, "Zipformer Hebrew"))
        fun order(t: List<String>, vararg titles: String) = titles.map { t.indexOf(it) }.let { at -> assertTrue("$at in $t", at.first() >= 0 && at == at.sorted()) }
        order(texts(a), "Zipformer Hebrew", "Parakeet TDT 0.6B", "Whisper tiny English", "Import a file")
        // A page asked for French has that first.
        order(texts(open(ModelImportActivity.getIntent(ctx, "fr"))), "Whisper base, smaller", "Zipformer Hebrew", "Parakeet TDT 0.6B")
        tap(a, "Get 104 MB, Zipformer Hebrew"); ended()
        assertNull("it replaces nothing", dialog())
        shows(a, "In use")
    }

    // ---- a Murmur server's library ----

    private fun listed(a: Activity) = waitFor("the server's list") { "Loading…" !in texts(a) }

    @Test fun aServersModelsLoadAtOnceAndReadTheSame() {
        val go = CountDownLatch(1)
        val was = hub.library
        hub.library = { go.await(); was() }
        setServer()
        val a = open()
        assertTrue("Loading…" in texts(a) && "Import a file" in texts(a))
        assertFalse("not the internet's meanwhile", "Get" in texts(a))
        go.countDown(); listed(a)
        val here = texts(a)
        assertTrue("the server was asked: $server", "murmur.example.com" in server!!)
        assertEquals("Recommended · English · fast and accurate · 661 MB", line(a, "Parakeet TDT 0.6B"))
        app.dev.save(app.dev.load().copy(host = ""))
        assertEquals("the same page without one", texts(open()), here)
    }

    @Test fun aModelFromTheServerIsInUseOnceItIsHere() {
        setServer()
        val a = open(); listed(a)
        tap(a, "Get 59 MB, Whisper base English")
        assertNull("Wi-Fi: no question", dialog())
        ended()
        assertTrue("from the server: $server", "murmur.example.com" in server!!)
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
        assertEquals("In use", texts(a).let { it[it.indexOf("Whisper base English") + 2] })
        mobileData(app, true)
        tap(a, "Get 32 MB, Whisper tiny English")
        assertEquals("Replace Whisper base English?", shadowOf(dialog()).title.toString())
        answer(AlertDialog.BUTTON_POSITIVE)
        assertEquals("Download 32 MB?", shadowOf(dialog()).title.toString())
        answer(AlertDialog.BUTTON_NEGATIVE)
        assertEquals("no", 1, hub.asked.size)
    }

    /** D41: a server's models never come from elsewhere. */
    @Test fun aServerThatDoesNotAnswerSaysSoAndCanBeAskedAgain() {
        val was = hub.library
        hub.library = { ListResult.Failed(LibraryFailure("network", "connection refused")) }
        setServer()
        val a = open(); listed(a)
        shows(a, "Couldn't read the Murmur server's models: connection refused")
        assertFalse("Get" in texts(a))
        hub.library = was
        walk(a.window.decorView).first { it is Button && it.text == "Try again" }.performClick(); listed(a)
        assertTrue("Parakeet TDT 0.6B" in texts(a))
        assertFalse(texts(a).any { "Couldn't read" in it })
    }

    @Test fun anOrganizationsOwnModelIsListedAndOneThisAppCannotUseIsNot() {
        fun custom(id: String, title: String, engine: String, language: String?) = dev.murmur.server.LibraryModel(
            id, title, dev.murmur.server.ModelKind.STT, "stt", language, engine = engine, files = listOf(LibraryFile("model.bin", 5_000_000, "0".repeat(64))),
        )
        hub.library = { ListResult.Ok(listOf(custom("in-house", "In-house speech", "whisper", "fr"), custom("odd", "Odd model", "nemo_speech", null))) }
        setServer()
        open().let { listed(it); assertFalse("only for who speaks French", "In-house speech" in texts(it)) }
        val a = open(ModelImportActivity.getIntent(ctx, "fr")); listed(a)
        assertEquals("Recommended · French · 5 MB", line(a, "In-house speech"))
        assertFalse("Odd model" in texts(a))
        tap(a, "Get 5 MB, In-house speech"); ended()
        assertEquals("in-house-model.bin", File(app.settings.modelPath!!).name)
        hub.library = { ListResult.Ok(emptyList()) }
        val b = open(); listed(b)
        shows(b, "The Murmur server has no models for this phone.")
    }

    /** The model to begin with knows the language the person came for, whatever the server lacks. */
    @Test fun whatIsRecommendedKnowsTheLanguage() {
        fun offers(language: String, vararg models: dev.murmur.server.LibraryModel) = PhoneModels.offers(app, models.toList(), language).filter { it.plan.slot != dev.murmur.server.Slot.LLM }
        val all = (Hub().list() as ListResult.Ok).models.associateBy { it.id }
        val parakeet = all.getValue("parakeet-tdt-0.6b-v2-int8")
        val base = all.getValue("whisper-base")
        val french = dev.murmur.server.LibraryModel("in-house", "In-house", dev.murmur.server.ModelKind.STT, "stt", "fr-FR", engine = "whisper", files = listOf(LibraryFile("model.bin", 5_000_000, "0".repeat(64))))
        fun said(o: List<PhoneModels.Offer>) = o.map { it.model.id to it.best }
        assertEquals(listOf("whisper-base" to true, "parakeet-tdt-0.6b-v2-int8" to false), said(offers("fr", parakeet, base)))
        assertEquals("none knows French", listOf("parakeet-tdt-0.6b-v2-int8" to false), said(offers("fr", parakeet)))
        assertEquals("in-house" to true, said(offers("fr", parakeet, base, all.getValue("whisper-base-q5_1"), french)).first())
        assertEquals("parakeet-tdt-0.6b-v2-int8" to true, said(offers("en", french, base, parakeet)).first())
    }

    /** The file may have been replaced on the server since its list was read. */
    @Test fun aWrongFileOfAServersModelLoadsTheListAgain() {
        var asked = 0
        val was = hub.library
        hub.library = { asked++; was() }
        setServer()
        val a = open(); listed(a)
        assertEquals(1, asked)
        hub.then = { LibraryFailure("mismatch", "SHA-256 differs") }
        tap(a, "Get 59 MB, Whisper base English"); ended(); listed(a)
        assertEquals(2, asked)
        shows(a, "The downloaded file was wrong, so it was deleted. Try again.")
        hub.then = { LibraryFailure("network", "connection reset") }
        tap(a, "Get 59 MB, Whisper base English"); ended(); listed(a)
        assertEquals("a break is no reason to", 2, asked)
    }

    /** A model the page doesn't list has its line on top, with its name to the end. */
    @Test fun aDownloadOfAnUnlistedModelKeepsItsName() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); null }
        val m = PhoneModels.recommended(app)!!.copy(title = "Elsewhere")
        val plan = ServerSlots.plan(m, app.engine.modelDirs()).getOrThrow()
        PhoneModels.source = { ListResult.Ok(emptyList()) }
        assertTrue(ServerDownloads.start(app, m, plan, plan.slot.screen, serverJson = null))
        val a = open()
        shows(a, "Downloading Elsewhere…")
        ServerDownloads.listeners.forEach { it() }
        shows(a, "Downloading Elsewhere…")
        go.countDown(); ended()
    }

    // ---- the download ----

    @Test fun aTapOnWifiDownloadsAndTheModelIsInUse() {
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.PARAKEET))
        val a = open()
        tap(a, "Get 59 MB, Whisper base English")
        assertNull("Wi-Fi: no question", dialog())
        ended()
        assertNull("from the app's own list", server)
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
        assertEquals(AsrEngine.WHISPER, app.settings.load().asrEngine)
        shows(a, "In use")
        assertNull(button(a, "Use, Whisper base English"))
        // A second model, and back to the first: nothing is fetched for that.
        tap(a, "Get 32 MB, Whisper tiny English")
        assertEquals("Whisper tiny English will also replace Whisper base English for English.", shadowOf(dialog()).message.toString())
        answer(AlertDialog.BUTTON_NEGATIVE)
        assertNull("no", ServerDownloads.job)
        tap(a, "Get 32 MB, Whisper tiny English"); answer(AlertDialog.BUTTON_POSITIVE); ended()
        val fetched = hub.asked.size
        tap(a, "Use, Whisper base English"); ended()
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
        assertEquals(fetched, hub.asked.size)
    }

    @Test fun theHebrewModelBringsItsLanguageDetection() {
        app.settings.save(app.settings.load().copy(language = "he"))
        val a = open()
        tap(a, "Get 104 MB, Zipformer Hebrew"); ended()
        assertEquals(5, hub.asked.size)
        assertTrue("Hebrew is dictated on the phone now", app.engine.phoneSpeechReady())
        assertTrue(HebrewModels.lidPath(app.engine.hebrewDir()) != null)
        // The other one has that file now, which is no try of its own.
        assertTrue(button(a, "Get 672 MB, Parakeet Hebrew") != null)
    }

    @Test fun mobileDataAsksFirst() {
        mobileData(app, true)
        val a = open()
        tap(a, "Get 661 MB, Parakeet TDT 0.6B")
        assertEquals("Download 661 MB?" to "This is mobile data or a limited connection.", shadowOf(dialog()).run { title.toString() to message.toString() })
        answer(AlertDialog.BUTTON_NEGATIVE)
        assertNull(ServerDownloads.job)
        assertEquals("no", 0, hub.asked.size)
        tap(a, "Get 661 MB, Parakeet TDT 0.6B"); answer(AlertDialog.BUTTON_POSITIVE); ended()
        assertEquals("yes", 4, hub.asked.size)
        assertTrue(app.settings.parakeetPath!!.endsWith("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8"))
    }

    /** Wi-Fi was left on the way: the yes to it was not a yes to mobile data. */
    @Test fun itStopsWhenWifiBecomesMobileData() {
        hub.first = { mobileData(app, true) }
        val a = open()
        tap(a, "Get 59 MB, Whisper base English"); ended()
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
        val a = open()
        tap(a, "Get 661 MB, Parakeet TDT 0.6B"); ended()
        tap(a, "Get 663 MB, Parakeet unified 0.6B"); answer(AlertDialog.BUTTON_POSITIVE); ended()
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
        tap(a, "Resume 652 MB, Parakeet TDT 0.6B"); answer(AlertDialog.BUTTON_POSITIVE)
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
        val b = open()
        tap(b, "Resume 7 MB, Parakeet TDT 0.6B")
        // It takes the other model's place, then the mobile data.
        repeat(2) { answer(AlertDialog.BUTTON_POSITIVE) }
        ended()
        assertFalse("${hub.asked}", hub.asked.any { it.first == "encoder.int8.onnx" })
        shows(b, "The downloaded file was wrong, so it was deleted. Try again.")
    }

    private fun setServer() = app.dev.save(app.dev.load().copy(host = "murmur.example.com"))

    /** Set by hand, by an organization's setup or by a backup: nothing more comes from Hugging Face. */
    @Test fun aServerThatIsSetMeanwhileStopsIt() {
        hub.then = { setServer(); null }
        val a = open()
        tap(a, "Get 59 MB, Whisper base English"); ended()
        assertFalse(baseEn.exists())
        assertEquals("what arrived is kept", BASE_EN / 2, basePart.length())
        assertNull(app.settings.modelPath)
        shows(a, "Download stopped: this phone uses your Murmur server now.")
        listed(a)
        assertFalse("the server's list now", "murmur.example.com" !in server.orEmpty())
    }

    @Test fun aServerThatIsSetAsItEndsKeepsTheModelInUse() {
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.PARAKEET))
        hub.done = ::setServer
        tap(open(), "Get 59 MB, Whisper base English"); ended()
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
        val a = open()
        tap(a, "Get 59 MB, Whisper base English")
        waitFor("half of it") { basePart.length() == BASE_EN / 2 }
        Robolectric.buildContentProvider(Documents::class.java).create("documents")
        val uri = Uri.parse("content://documents/${baseEn.name}")
        shadowOf(ctx.contentResolver).registerInputStreamSupplier(uri) { ("lmgg".toByteArray() + ByteArray(2_000_000)).inputStream() }
        UiTestKit.pickImport(a, folder = false)
        shadowOf(a).receiveResult(shadowOf(a).nextStartedActivityForResult.intent, Activity.RESULT_OK, Intent().setData(uri))
        waitFor("the import") { !app.importingModel }
        val (part, imported) = basePart.length() to baseEn.length()
        go.countDown(); ended()
        assertEquals("the download's own", BASE_EN / 2, part)
        assertEquals(2_000_004L, imported)
        assertEquals("the checked file is the last one", BASE_EN, baseEn.length())
    }

    /** Reading every model's folder twice a second would make the page stutter. */
    @Test fun theModelListIsReadAgainOnlyWhenADownloadEnds() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); null }
        val list = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, dev.murmur.data.Functions.Engine.DEVICE)).setup().visible().get()
        tap(open(), "Get 59 MB, Whisper base English")
        waitFor("half of it") { basePart.length() == BASE_EN / 2 }
        File(app.engine.modelsDir(), "ggml-small-q5_1.bin").writeText("x")
        ServerDownloads.listeners.forEach { it() }
        val during = texts(list)
        go.countDown(); ended()
        assertTrue("$during", during.any { "Whisper base English" in it } && "Whisper small" !in during)
        assertTrue("Whisper small" in texts(list) && "Whisper base English" in texts(list))
    }

    @Test fun aCancelAsTheLastFileCompletesLeavesAWholeModel() {
        fun cancel() { ServerDownloads.job!!.cancel.set(true) }
        val m = PhoneModels.recommended(app, "he")!!
        val plan = ServerSlots.plan(m, app.engine.modelDirs()).getOrThrow()
        hub.done = { if (plan.installed) cancel() }
        val a = open(ModelImportActivity.getIntent(ctx, "he"))
        tap(a, "Get 104 MB, Zipformer Hebrew"); ended()
        assertTrue(plan.installed)
        assertEquals(plan.target.absolutePath, app.settings.hebrewModelPath)
        // And while a model that is here is only checked.
        app.settings.hebrewModelPath = null
        val b = open()
        tap(b, "Use, Zipformer Hebrew"); ServerDownloads.job?.cancel?.set(true); ended()
        assertTrue(plan.installed)
    }

    @Test fun itGoesOnAfterABreakAndAfterARestartOfTheApp() {
        hub.then = { LibraryFailure("network", "connection reset") }
        val a = open()
        tap(a, "Get 59 MB, Whisper base English"); ended()
        shows(a, "Download stopped: connection reset; tap Resume to continue.")
        assertNull(app.settings.modelPath)
        // All a restart leaves is on the disk.
        ServerDownloads.last = null
        val b = open()
        assertFalse(texts(b).any { "stopped" in it })
        tap(b, "Resume 29 MB, Whisper base English"); ended()
        assertEquals(listOf(0L, BASE_EN / 2), hub.asked.map { it.second })
        assertEquals(BASE_EN, baseEn.length())
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
    }

    @Test fun aWrongFileIsDeletedAndSaidSo() {
        hub.then = { LibraryFailure("mismatch", "SHA-256 differs") }
        val a = open()
        tap(a, "Get 59 MB, Whisper base English"); ended()
        shows(a, "The downloaded file was wrong, so it was deleted. Try again.")
        assertFalse(baseEn.exists() || basePart.exists())
        assertNull(app.settings.modelPath)
        tap(a, "Get 59 MB, Whisper base English"); ended()
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
    }

    @Test fun withoutRoomNothingStarts() {
        val m = (PhoneModels.source() as ListResult.Ok).models.first { it.id == "whisper-base-q5_1" }
        val huge = m.copy(id = "huge", title = "Huge", catalogueId = null, files = listOf(LibraryFile("huge.bin", 1L shl 60, "0".repeat(64))))
        PhoneModels.source = { ListResult.Ok(listOf(huge)) }
        mobileData(app, true)
        val a = open()
        tap(a, "Get 1152921504.6 GB, Huge")
        shows(a, "Not enough free space: needs 1152921504.6 GB")
        assertNull("not even a question", dialog())
        assertEquals(0, hub.asked.size)
    }

    @Test fun cancelKeepsNothing() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); null }
        val a = open()
        tap(a, "Get 59 MB, Whisper base English")
        waitFor("half of it") { basePart.length() == BASE_EN / 2 }
        assertFalse("one at a time", button(a, "Get 32 MB, Whisper tiny English")!!.isEnabled)
        tap(a, "Cancel, Whisper base English"); go.countDown(); ended()
        shows(a, "Download cancelled; nothing of the unfinished file was kept.")
        assertFalse(baseEn.exists() || basePart.exists())
        assertTrue(button(a, "Get 59 MB, Whisper base English")!!.isEnabled)
        assertNull(app.settings.modelPath)
    }

    @Test fun thePageCanBeLeftAndOpenedAgain() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); null }
        val first = page()
        tap(first.get(), "Get 59 MB, Whisper base English")
        waitFor("half of it") { basePart.length() == BASE_EN / 2 }
        first.pause().stop().destroy()
        val again = page()
        shows(again.get(), "29 / 59 MB (49 %)")
        assertTrue(button(again.get(), "Cancel, Whisper base English") != null)
        again.pause().stop().destroy()
        // No page is open when it ends.
        go.countDown(); ended()
        assertEquals(baseEn.absolutePath, app.settings.modelPath)
        shows(open(), "In use")
    }

    @Test fun aFailureWhileThePageWasAwayIsSaidThere() {
        val go = CountDownLatch(1)
        hub.then = { go.await(); LibraryFailure("network", "connection reset") }
        val first = page()
        tap(first.get(), "Get 59 MB, Whisper base English")
        first.pause().stop().destroy()
        go.countDown(); ended()
        val a = open()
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
        fun shot(a: Activity, state: String) { UiTestKit.shot(a, "get-a-model", "$state-$name.png"); UiTestKit.assertTouchTargets(a, "$state-$name") }
        val a = open()
        shot(a, "1-no-server")
        val go = CountDownLatch(1)
        hub.then = { go.await(); LibraryFailure("network", "connection reset") }
        tap(a, "Get 661 MB, Parakeet TDT 0.6B")
        waitFor("half of it") { (ServerDownloads.job?.done ?: 0) > 300_000_000 }
        shot(open(), "2-downloading")
        go.countDown(); ended()
        shows(a, "Download stopped")
        shot(a, "3-stopped")
        tap(a, "Resume, Parakeet TDT 0.6B"); ended()
        tap(a, "Get 1.1 GB, Qwen2.5 1.5B Instruct"); ended()
        shot(a, "4-done")
        setServer()
        val b = open(); listed(b)
        shot(b, "5-server")
        hub.library = { ListResult.Failed(LibraryFailure("network", "connection refused")) }
        val c = open(); listed(c)
        shot(c, "6-server-failed")
    }

    @Test fun drawLight() = draw("light")
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDark() = draw("dark")
    @Test fun drawLightLargest() { RuntimeEnvironment.setFontScale(2f); draw("light-largest") }
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDarkLargest() { RuntimeEnvironment.setFontScale(2f); draw("dark-largest") }

    private companion object {
        const val BASE_EN = 59_721_011L
    }
}
