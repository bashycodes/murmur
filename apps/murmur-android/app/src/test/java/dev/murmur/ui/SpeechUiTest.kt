package dev.murmur.ui

import android.app.Activity
import android.content.DialogInterface
import dev.murmur.MurmurApp
import dev.murmur.core.AsrEngine
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.PhoneLanguages
import dev.murmur.data.SettingsSummary
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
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
import org.robolectric.shadows.ShadowAlertDialog
import java.io.File
import java.io.RandomAccessFile

/**
 * Models on this phone: one list, a tap uses a model, the bin deletes it. Where a job runs is chosen on its page.
 * Live transcription has no switch (D114).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
@org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
class SpeechUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    private fun launch(): Activity =
        Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, dev.murmur.data.Functions.Engine.DEVICE)).setup().visible().get()

    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        app.dev.saveCloud(allowCloud = false, cloud = app.dev.load().cloud)
        app.settings.modelPath = null; app.settings.parakeetPath = null; app.settings.hebrewModelPath = null; app.settings.llmModelPath = null
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.WHISPER))
        for (d in listOf(app.engine.modelsDir(), app.engine.parakeetDir(), app.engine.hebrewDir(), app.engine.llmDir())) d.deleteRecursively()
    }

    private val stt get() = app.dev.load().functions

    private fun parakeet() = File(app.engine.parakeetDir(), "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8").apply {
        mkdirs()
        for (n in HebrewModels.FILES) sized(File(this, n), if (n.startsWith("encoder")) 661_000_000 else 1000)
    }

    private fun hebrew() = File(app.engine.hebrewDir(), HebrewModels.Kind.ZIPFORMER.dirName).apply {
        mkdirs()
        for (p in HebrewModels.Kind.ZIPFORMER.pins) sized(File(this, p.name), p.size)
        sized(HebrewModels.lidFile(app.engine.hebrewDir()), HebrewModels.LID.size)
    }

    private fun whisper(name: String) = File(app.engine.modelsDir(), name).also { sized(it, 190_085_487) }
    private fun ai(name: String) = File(app.engine.llmDir(), name).also { sized(it, 491_400_032) }

    /** A file of that size that takes no space. */
    private fun sized(f: File, bytes: Long) = RandomAccessFile(f, "rw").use { it.setLength(bytes) }

    private fun use(f: File) {
        app.settings.parakeetPath = f.path
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.PARAKEET))
    }

    private fun onThisPhone() = app.dev.save(app.dev.load().copy(functions = mapOf(Fn.SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.DEVICE)))
    private fun checked(row: android.view.View) = row.createAccessibilityNodeInfo().isChecked
    private fun bin(a: Activity, name: String) = walk(a.window.decorView).first { it.contentDescription == "Delete $name" }
    private fun dialog() = ShadowAlertDialog.getLatestAlertDialog()
    private fun said() = shadowOf(dialog()).run { title.toString() to message.toString() }

    @Test fun everyModelIsInOneListWithItsLanguageAndSize() {
        use(parakeet()); whisper("ggml-small-q5_1.bin"); hebrew(); ai("qwen2.5-0.5b-instruct-q4_k_m.gguf")
        val a = launch()
        assertEquals("Models on this phone", a.title.toString())
        val t = texts(a)
        for (want in listOf("Speech", "Parakeet TDT 0.6B", "English · 661 MB", "Whisper small", "99 languages · 190 MB", "Zipformer Hebrew (ivrit.ai)", "Hebrew · 72 MB · Not in use", "AI cleanup", "Qwen2.5 0.5B Instruct", "491 MB", "Get another model", "Import a file"))
            assertTrue("$want in $t", want in t)
        for (gone in listOf(SettingsSummary.ENGINE_ROW, "On-device engine", "Keep both languages loaded", "Get a model")) assertFalse(gone, gone in t)
        assertTrue(checked(rowTitled(a, "Parakeet TDT 0.6B")))
        assertFalse(checked(rowTitled(a, "Whisper small")))
        UiTestKit.assertTouchTargets(a, "models")
        UiTestKit.drawPage(a, "speech", "models-on-this-phone")
    }

    @Test fun withoutAModelEachKindOffersOne() {
        val a = launch()
        assertEquals(2, texts(a).count { it == "Get a model" })
        rowTitled(a, "Get a model").performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(ModelImportActivity::class.java.name, i.component?.className)
        assertTrue("Get a model" in texts(Robolectric.buildActivity(ModelImportActivity::class.java, i).setup().visible().get()))
        assertNull(app.settings.modelPath)
    }

    /** The engine choice went: the model says which engine. */
    @Test fun aWhisperModelIsUsedAtATapWhileParakeetWas() {
        use(parakeet()); onThisPhone()
        val w = whisper("ggml-small-q5_1.bin")
        val before = stt
        val a = launch()
        rowTitled(a, "Whisper small").performClick(); idle()
        assertEquals(w.path to AsrEngine.WHISPER, app.settings.modelPath to app.settings.load().asrEngine)
        assertEquals(w.path, PhoneLanguages.current(app)?.file?.path)
        assertTrue(checked(rowTitled(a, "Whisper small")))
        assertFalse(checked(rowTitled(a, "Parakeet TDT 0.6B")))
        assertEquals("a model never moves a job", before, stt)
        assertNull("nothing is replaced: both stay", dialog())
    }

    @Test fun deletingAsksAndSaysWhatStops() {
        val p = parakeet(); use(p); onThisPhone()
        val he = hebrew()
        val a = launch()
        bin(a, "Parakeet TDT 0.6B").performClick()
        assertEquals("Delete Parakeet TDT 0.6B?" to "It frees 661 MB. Speech to text stops until you pick another.", said())
        dialog().getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); idle()
        assertTrue(p.exists())
        assertEquals(p.path, app.settings.parakeetPath)
        // With a Whisper model set, that one takes over.
        app.settings.modelPath = whisper("ggml-small-q5_1.bin").path
        bin(a, "Parakeet TDT 0.6B").performClick()
        assertEquals("It frees 661 MB.", said().second)
        dialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertFalse(p.exists())
        assertNull(app.settings.parakeetPath)
        assertFalse("Parakeet TDT 0.6B" in texts(a))
        assertTrue(checked(rowTitled(a, "Whisper small")))
        // The language detector goes with the last Hebrew model.
        bin(a, "Zipformer Hebrew (ivrit.ai)").performClick()
        dialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertFalse(he.exists() || HebrewModels.lidFile(app.engine.hebrewDir()).exists())
    }

    @Test fun deletingNamesEveryJobThatStops() {
        val he = hebrew(); val q = ai("qwen2.5-0.5b-instruct-q4_k_m.gguf")
        use(parakeet()); app.settings.hebrewModelPath = he.path; app.settings.llmModelPath = q.path
        fun asked(name: String, vararg on: Pair<Fn, Engine>): String {
            app.dev.save(app.dev.load().copy(functions = mapOf(*on)))
            bin(launch(), name).performClick()
            return said().second.substringAfter("MB.").also { dialog().getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); idle() }
        }
        val hebrew = "Zipformer Hebrew (ivrit.ai)"; val qwen = "Qwen2.5 0.5B Instruct"
        assertEquals(" Hebrew speech stops until you pick another.", asked(hebrew, Fn.SPEECH to Engine.SERVER, Fn.HEBREW_SPEECH to Engine.DEVICE))
        assertEquals("it goes along with speech", " Hebrew speech stops until you pick another.", asked(hebrew, Fn.SPEECH to Engine.DEVICE))
        assertEquals("", asked(hebrew, Fn.SPEECH to Engine.DEVICE, Fn.HEBREW_SPEECH to Engine.SERVER))
        assertEquals(" Translate stops until you pick another.", asked(qwen, Fn.CLEANUP to Engine.SERVER, Fn.TRANSLATE to Engine.DEVICE))
        assertEquals(" AI cleanup and Commands & plugins stop until you pick another.", asked(qwen, Fn.CLEANUP to Engine.DEVICE, Fn.COMMANDS to Engine.DEVICE))
        assertEquals("", asked(qwen, Fn.CLEANUP to Engine.SERVER))
        // A Whisper model for many languages takes Hebrew over.
        app.settings.modelPath = whisper("ggml-small-q5_1.bin").path
        app.settings.save(app.settings.load().copy(asrEngine = AsrEngine.WHISPER))
        assertEquals("", asked(hebrew, Fn.SPEECH to Engine.DEVICE))
    }

    @Test fun aFileIsImportedAsTheModelItIs() {
        val a = launch()
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Import a file" }.performClick(); idle()
        walk(dialog().window!!.decorView).filterIsInstance<android.widget.LinearLayout>().first { it.isClickable }.performClick(); idle()
        fun page() = Robolectric.buildActivity(ModelImportActivity::class.java, ModelImportActivity.importIntent(ctx, folder = false)).setup().visible().get()
        assertEquals(ModelImportActivity.importIntent(ctx, folder = false).extras.toString(), shadowOf(a).nextStartedActivity.extras.toString())
        val b = page()
        val pick = shadowOf(b).nextStartedActivityForResult.intent
        assertEquals(android.content.Intent.ACTION_OPEN_DOCUMENT, pick.action)
        val uri = android.net.Uri.parse("content://test/example-ai.gguf")
        shadowOf(ctx.contentResolver).registerInputStreamSupplier(uri) { java.io.ByteArrayInputStream("GGUF".toByteArray() + ByteArray(1_100_000)) }
        shadowOf(b).receiveResult(pick, Activity.RESULT_OK, android.content.Intent().setData(uri))
        val end = System.currentTimeMillis() + 5_000
        while (!b.isFinishing && System.currentTimeMillis() < end) { Thread.sleep(5); idle() }
        assertTrue("back to the list", b.isFinishing)
        assertTrue(app.settings.llmModelPath!!.startsWith(app.engine.llmDir().path))
        // No file: no page.
        val c = page()
        shadowOf(c).receiveResult(shadowOf(c).nextStartedActivityForResult.intent, Activity.RESULT_CANCELED, null)
        assertTrue(c.isFinishing)
    }

    @Test fun itFitsTheLargestFont() {
        use(parakeet()); hebrew(); ai("qwen2.5-0.5b-instruct-q4_k_m.gguf")
        RuntimeEnvironment.setQualifiers("w360dp-h640dp")
        RuntimeEnvironment.setFontScale(2f)
        try {
            val a = launch()
            UiTestKit.assertTouchTargets(a, "models, largest font")
            UiTestKit.drawPage(a, "speech", "models-on-this-phone-font2")
        } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun liveTranscriptionHasNoSwitch() {
        // D114: always on; no page shows the old switch, and no empty "Options" card.
        val t = texts(launch())
        assertFalse("Transcribe while I speak" in t)
        assertFalse("Options" in t)
    }
}
