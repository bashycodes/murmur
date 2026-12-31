package dev.murmur.calls

import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.EnginePlan
import dev.murmur.data.HebrewModels
import dev.murmur.data.Settings
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File
import java.io.RandomAccessFile

/** D245: Automatic for calls, planned from dictation's own language pieces. Empty files of the right size stand in for the models. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class CallEngineTest {
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())
    private val lid get() = HebrewModels.lidFile(app.engine.hebrewDir())

    @After fun cleanup() { app.engine.hebrewDir().deleteRecursively(); app.engine.modelsDir().deleteRecursively() }

    private fun sparse(f: File, size: Long) { f.parentFile!!.mkdirs(); RandomAccessFile(f, "rw").use { it.setLength(size) } }

    private fun install(withLid: Boolean) {
        val base = File(app.engine.modelsDir(), "base.bin").also { sparse(it, 10) }
        app.settings.modelPath = base.path
        val kind = HebrewModels.Kind.ZIPFORMER
        val he = File(app.engine.hebrewDir(), kind.dirName)
        for (p in kind.pins) sparse(File(he, p.name), p.size)
        app.settings.hebrewModelPath = he.path
        if (withLid) sparse(lid, HebrewModels.LID.size)
    }

    private fun plan(language: String) = (CallEngine.plan(app, CallEngine.settings(app, language)) as EnginePlan.Plan.Native).config
    private fun spoken(language: String) = app.resolveLanguage(CallEngine.settings(app, language)).language

    @Test fun automaticLoadsBothModelsAndTheLanguageId() {
        install(withLid = true)
        app.settings.save(app.settings.load().copy(language = "en")) // the call's choice decides, not dictation's
        val c = plan("auto")
        assertTrue(EnginePlan.loadsBoth(c))
        assertEquals(lid.path, c.lidPath)
        assertEquals("auto", spoken("auto"))
        assertTrue(CallEngine.session(CallEngine.settings(app, "auto"), emptyList(), spoken("auto")).languages.isEmpty())
    }

    @Test fun withoutTheLanguageIdTheDefaultModelDetects() {
        install(withLid = false)
        val c = plan("auto") // no Hebrew keyboard here
        assertTrue(c.languages.isEmpty())
        assertNull(c.lidPath)
    }

    /** D239: with a Hebrew model alone, Automatic is Hebrew. */
    @Test fun aHebrewModelAloneTakesTheWholeCall() {
        install(withLid = false)
        app.settings.modelPath = null
        assertEquals("he", plan("auto").loadLanguage)
        assertEquals("he", spoken("auto"))
    }

    @Test fun aChosenLanguageLoadsOneModelAsBefore() {
        install(withLid = true)
        assertEquals("he", plan("he").loadLanguage)
        assertTrue(plan("en").languages.isEmpty())
        for (l in listOf("he", "en")) {
            assertNull(l, plan(l).lidPath)
            assertEquals(listOf(l), CallEngine.session(CallEngine.settings(app, l), emptyList(), spoken(l)).languages)
        }
    }

    @Test fun theDefaultFollowsDictation() {
        fun of(l: String) = app.settings.save(app.settings.load().copy(language = l)).let { CallEngine.defaultLanguage(app) }
        assertEquals("auto", of(Settings.LANGUAGE_AUTO))
        assertEquals("he", of("he"))
        assertEquals("en", of("en"))
        assertEquals("fr", of("fr"))
    }
}
