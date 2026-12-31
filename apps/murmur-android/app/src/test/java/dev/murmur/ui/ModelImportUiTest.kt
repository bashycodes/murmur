package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.net.Uri
import dev.murmur.MurmurApp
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
@Config(sdk = [34], application = MurmurApp::class)
class ModelImportUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun clean() {
        for (d in listOf(app.engine.modelsDir(), app.engine.llmDir(), app.engine.hebrewDir())) d.listFiles()?.forEach { it.deleteRecursively() }
        app.settings.modelPath = null; app.settings.llmModelPath = null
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
        val end = System.currentTimeMillis() + 5_000
        while (app.importingModel && System.currentTimeMillis() < end) { Thread.sleep(5); idle() }
        idle()
        return texts(a)
    }

    private fun model(magic: String) = magic.toByteArray(Charsets.ISO_8859_1) + ByteArray(1_100_000)

    @Test fun aFileIsImportedAsTheModelItIs() {
        val a = launch()
        val ai = import(a, "example-ai.gguf", model("GGUF"))
        assertTrue(app.settings.llmModelPath!!.startsWith(app.engine.llmDir().path))
        assertTrue("$ai", ai.any { it.startsWith("Using ") && it.endsWith(". Pick This phone on AI cleanup to use it.") })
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
