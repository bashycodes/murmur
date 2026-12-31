package dev.murmur.ui

import android.app.Activity
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.database.MatrixCursor
import android.net.Uri
import android.provider.DocumentsContract
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.HebrewModels
import dev.murmur.server.ServerCatalog
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** "Import a file" on Get a model: what a file or folder is, says its content; nothing is copied that isn't a model. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class ModelImportUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun clean() {
        for (d in listOf(app.engine.modelsDir(), app.engine.llmDir(), app.engine.hebrewDir(), app.engine.parakeetDir())) d.listFiles()?.forEach { it.deleteRecursively() }
        app.settings.modelPath = null; app.settings.llmModelPath = null; app.settings.parakeetPath = null; app.settings.hebrewModelPath = null
    }

    private fun launch(i: Intent = ModelImportActivity.getIntent(ctx)) = Robolectric.buildActivity(ModelImportActivity::class.java, i).setup().visible().get()

    /** Picks a file with [content] and waits for what the page says. */
    private fun import(a: ModelImportActivity, name: String, content: ByteArray): List<String> {
        UiTestKit.pickImport(a, folder = false)
        val pick = shadowOf(a).nextStartedActivityForResult.intent
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, pick.action)
        val uri = Uri.parse("content://test/$name")
        shadowOf(ctx.contentResolver).registerInputStreamSupplier(uri) { content.inputStream() }
        shadowOf(a).receiveResult(pick, Activity.RESULT_OK, Intent().setData(uri))
        imported()
        return texts(a)
    }

    private fun imported() {
        val end = System.currentTimeMillis() + 5_000
        while (app.importingModel && System.currentTimeMillis() < end) { Thread.sleep(5); idle() }
        idle()
        assertFalse("it ended", app.importingModel)
    }

    /** A file manager with one folder: each file's content, and the size it says (null: none). */
    class Folder : ContentProvider() {
        override fun onCreate() = true
        override fun query(uri: Uri, projection: Array<String>?, selection: String?, args: Array<String>?, order: String?) =
            MatrixCursor(projection!!).apply { for ((name, f) in files) addRow(arrayOf<Any?>("primary:$name", name, f.second)) }
        override fun getType(uri: Uri): String? = null
        override fun insert(uri: Uri, values: ContentValues?): Uri? = null
        override fun delete(uri: Uri, selection: String?, args: Array<String>?) = 0
        override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<String>?) = 0
        companion object { var files: Map<String, Pair<ByteArray, Long?>> = emptyMap() }
    }

    /** Picks a folder of [files] and waits for what the page says. */
    private fun importFolder(a: ModelImportActivity, files: Map<String, Pair<ByteArray, Long?>>): List<String> {
        Folder.files = files
        Robolectric.buildContentProvider(Folder::class.java).create("folders")
        val tree = DocumentsContract.buildTreeDocumentUri("folders", "primary:My model")
        for ((name, f) in files) shadowOf(ctx.contentResolver).registerInputStreamSupplier(DocumentsContract.buildDocumentUriUsingTree(tree, "primary:$name")) { f.first.inputStream() }
        UiTestKit.pickImport(a, folder = true)
        shadowOf(a).receiveResult(shadowOf(a).nextStartedActivityForResult.intent, Activity.RESULT_OK, Intent().setData(tree))
        imported()
        return texts(a)
    }

    /** The real pins need the real files: [run] with a Zipformer of small ones. */
    private fun withSmallHebrewModel(run: (Map<String, ByteArray>) -> Unit) {
        val kind = HebrewModels.Kind.ZIPFORMER
        val files = HebrewModels.FILES.associateWith { it.repeat(3).toByteArray() }
        // Its pins are copied from the real ones.
        ServerCatalog.ALL
        val field = HebrewModels.Kind::class.java.getDeclaredField("pins").apply { isAccessible = true }
        val real = kind.pins
        field.set(kind, files.map { (n, b) -> HebrewModels.Pin(n, b.size.toLong(), dev.murmur.server.sha(b)) })
        try { run(files) } finally { field.set(kind, real) }
    }

    private val english = mapOf("encoder.int8.onnx" to 652_184_296L, "decoder.int8.onnx" to 7_257_753L, "joiner.int8.onnx" to 1_739_080L, "tokens.txt" to 9_384L)

    private fun model(magic: String) = magic.toByteArray(Charsets.ISO_8859_1) + ByteArray(1_100_000)

    @Test fun aFileIsImportedAsTheModelItIs() {
        val a = launch()
        val ai = import(a, "example-ai.gguf", model("GGUF"))
        assertTrue(app.settings.llmModelPath!!.startsWith(app.engine.llmDir().path))
        assertTrue("$ai", ai.any { it.startsWith("Using ") && it.endsWith(". For cleanup, pick This phone on AI cleanup.") })
        val speech = import(a, "example-speech.bin", model("lmgg"))
        assertTrue(app.settings.modelPath!!.startsWith(app.engine.modelsDir().path))
        assertTrue("$speech", speech.any { it.startsWith("Using ") && it.endsWith(".") && "AI cleanup" !in it })
        assertFalse(a.isFinishing)
    }

    @Test fun whatIsNoModelIsRefusedAndNothingIsCopied() {
        val a = launch()
        assertTrue("This file is not a model." in import(a, "notes.txt", "Hello".toByteArray()))
        assertTrue("Import failed: File is too small to be a model." in import(a, "cut.bin", "lmgg".toByteArray()))
        assertTrue("a .zip is a Hebrew model", import(a, "photos.zip", "PK\u0003\u0004".toByteArray()).any { it.startsWith("Import failed: ") && "Hebrew" in it })
        assertNull(app.settings.modelPath); assertNull(app.settings.llmModelPath)
        for (d in listOf(app.engine.modelsDir(), app.engine.llmDir(), app.engine.hebrewDir())) assertTrue(d.listFiles().orEmpty().isEmpty())
    }

    @Test fun aFolderAsksForOneAndNoAnswerChangesNothing() {
        val a = launch()
        UiTestKit.pickImport(a, folder = true)
        val pick = shadowOf(a).nextStartedActivityForResult.intent
        assertEquals(Intent.ACTION_OPEN_DOCUMENT_TREE, pick.action)
        val before = texts(a)
        shadowOf(a).receiveResult(pick, Activity.RESULT_CANCELED, null); idle()
        assertEquals(before, texts(a))
        assertFalse(a.isFinishing)
    }

    @Test fun aParakeetFolderIsUsedAlsoWhenNoSizeIsKnown() {
        for (sized in listOf(true, false)) {
            val a = launch()
            val said = importFolder(a, english.mapValues { (n, size) -> n.toByteArray() to size.takeIf { sized } })
            assertTrue("$said", "Using Parakeet (My_model)." in said)
            assertTrue(app.settings.parakeetPath!!.startsWith(app.engine.parakeetDir().path))
            assertEquals("encoder.int8.onnx", java.io.File(app.settings.parakeetPath!!, "encoder.int8.onnx").readText())
            assertNull(app.settings.hebrewModelPath)
        }
    }

    @Test fun aHebrewFolderIsUsedAndADamagedOneIsRefused() = withSmallHebrewModel { files ->
        val a = launch()
        val damaged = files + ("encoder.int8.onnx" to "cut".toByteArray())
        for (f in listOf(damaged.mapValues { it.value to it.value.size.toLong() }, damaged.mapValues { it.value to null })) {
            val no = importFolder(a, f)
            assertTrue("$no", no.any { "Not a supported Hebrew model: encoder.int8.onnx is 3 bytes" in it })
            assertNull("never as Parakeet", app.settings.parakeetPath)
            assertNull(app.settings.hebrewModelPath)
        }
        val said = importFolder(a, files.mapValues { it.value to it.value.size.toLong() })
        assertTrue("$said", "Hebrew dictation uses Zipformer Hebrew (ivrit.ai)." in said)
        assertEquals("zipformer-he", java.io.File(app.settings.hebrewModelPath!!).name)
    }

    @Test fun aHebrewZipIsUsed() = withSmallHebrewModel { files ->
        val zip = java.io.ByteArrayOutputStream().also { o ->
            java.util.zip.ZipOutputStream(o).use { z -> for ((n, b) in files) { z.putNextEntry(java.util.zip.ZipEntry("model/$n")); z.write(b); z.closeEntry() } }
        }.toByteArray()
        val said = import(launch(), "hebrew.zip", zip)
        assertTrue("$said", "Hebrew dictation uses Zipformer Hebrew (ivrit.ai)." in said)
        assertEquals("zipformer-he", java.io.File(app.settings.hebrewModelPath!!).name)
    }

    /** The copy goes on without its page; the model in use changes, so that is said. */
    @Test fun anImportOutlivesItsPage() {
        val go = java.util.concurrent.CountDownLatch(1)
        val uri = Uri.parse("content://test/model.bin")
        var reads = 0
        // The first read only looks at the header.
        shadowOf(ctx.contentResolver).registerInputStreamSupplier(uri) { if (reads++ > 0) go.await(); model("lmgg").inputStream() }
        val c = Robolectric.buildActivity(ModelImportActivity::class.java, ModelImportActivity.getIntent(ctx)).setup().visible()
        UiTestKit.pickImport(c.get(), folder = false)
        shadowOf(c.get()).receiveResult(shadowOf(c.get()).nextStartedActivityForResult.intent, Activity.RESULT_OK, Intent().setData(uri)); idle()
        assertTrue("Copying model.bin…" in texts(c.get()))
        c.recreate(); idle()
        val a = c.get()
        assertTrue("the turned page goes on with it: ${texts(a)}", "Copying model.bin…" in texts(a))
        val before = org.robolectric.shadows.ShadowAlertDialog.getShownDialogs().size
        UiTestKit.rowTitled(a, "Import a file").performClick(); idle()
        assertEquals("one at a time", before, org.robolectric.shadows.ShadowAlertDialog.getShownDialogs().size)
        go.countDown(); imported()
        assertTrue("${texts(a)}", "Using model.bin." in texts(a))
        assertEquals("Using model.bin.", org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
        assertFalse("said once", "Using model.bin." in texts(launch()))
    }

    /** A page an earlier version left open comes back as this one. */
    @Test fun anOldPagesLinkOpensTheOnePage() {
        for (kind in listOf(null, "parakeet", "hebrew", "all", "whisper", "llm")) {
            val a = launch(Intent(ctx, ModelImportActivity::class.java).putExtra("kind", kind).putExtra("folder", true))
            assertEquals("Get a model", a.title.toString())
            assertTrue("$kind", "Import a file" in texts(a))
            assertNull("no picker by itself", shadowOf(a).nextStartedActivityForResult)
        }
    }

    @Test fun backLeaves() {
        val a = launch()
        val back = walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>().first()
        assertEquals("Back", back.contentDescription)
        back.performClick()
        assertTrue(a.isFinishing)
    }
}
