package dev.murmur.core

import android.widget.Button
import android.widget.EditText
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.admin.OrgSetup.Step
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.Settings
import dev.murmur.ui.OrgSetupActivity
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File

/**
 * D225 against a real murmur-server through the real native library: tools/org_setup_e2e/run.sh
 * starts it (`-Pmurmur.server=host:port/<key for both servers>/<Murmur key only>`). Skipped without them.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
class OrgSetupHostTest {
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())
    private val server = System.getProperty("murmur.server").orEmpty()

    @Before fun setUp() {
        assumeTrue("tools/org_setup_e2e/run.sh", System.getProperty("murmur.jniReal") == "1" && "/sk-" in server)
        FakeAndroidKeystore.install()
    }

    @After fun tearDown() = FakeAndroidKeystore.remove()

    private fun waitFor(what: String, cond: () -> Boolean) {
        val end = System.currentTimeMillis() + 20_000
        while (!cond()) {
            if (System.currentTimeMillis() > end) throw AssertionError("timed out: $what: step=${app.org.step} error=${app.org.error} engine=${app.engine.state.value}")
            Thread.sleep(10); idle()
        }
        idle()
    }

    /** An imported key that is the AI server's too: both servers, from one field. */
    @Test fun fromAFreshInstallToADictation() = setUpAndDictate(server.split('/')[1], forAi = true)

    /** A plain Murmur key: the same, and one line about the AI server's own key. */
    @Test fun withAKeyForTheMurmurServerOnly() = setUpAndDictate(server.split('/')[2], forAi = false)

    private fun setUpAndDictate(key: String, forAi: Boolean) {
        val address = server.substringBefore('/')
        assertTrue("fresh", !app.dev.load().serverConfigured && !app.engine.phoneSpeechReady())
        val a = Robolectric.buildActivity(OrgSetupActivity::class.java).setup().visible().get()
        fun tap(text: String) {
            idle()
            walk(a.window.decorView).filterIsInstance<Button>().first { it.text.toString() == text && visible(it) }.performClick()
            waitFor(text) { !app.org.busy }
        }
        val fields = walk(a.window.decorView).filterIsInstance<EditText>()
        val t0 = System.currentTimeMillis()

        // A wrong key first: nothing is saved.
        fields[0].setText(address); fields[1].setText("sk-wrong-synthetic-key")
        tap("Connect")
        assertEquals("unauthorized", app.org.error?.code)
        assertTrue(app.dev.load().token.isEmpty())

        fields[1].setText(key)
        tap("Connect")
        assertEquals("${app.org.error}", null, app.org.error)
        assertEquals(Step.MODEL, app.org.step)
        val d = app.dev.load()
        assertEquals(key, d.token)
        assertEquals(listOf(Engine.SERVER, Engine.OWN_AI), listOf(d.functions[Fn.SPEECH], d.functions[Fn.TRANSLATE]))
        val s = app.settings.load()
        assertEquals(listOf(Settings.LANGUAGE_AUTO, CleanupLevel.HIGH, 9_000L), listOf(s.language, s.cleanup, s.llmTimeoutMs))
        // The AI server the Murmur server names, with the typed key only if that is for it.
        assertTrue(app.org.aiLine, app.org.aiLine.startsWith("AI server: 127.0.0.1"))
        assertTrue(d.cloud.customCleanup.toString(), d.cloud.customCleanup.consentOk && d.cloud.customCleanup.host == "127.0.0.1")
        assertEquals(if (forAi) key else null, app.cloudKeys.get(dev.murmur.data.LiteLLM.ID))

        // One question for both models (D242).
        assertEquals(5_000_000L, app.org.offer!!.left)
        tap("Download")
        assertEquals("${app.org.error}", null, app.org.error)
        assertEquals(Step.DONE, app.org.step)
        assertEquals(!forAi, "If your AI server needs a key, add it in Settings." in texts(a))
        assertTrue("${texts(a)}", texts(a).none { it.startsWith("AI server test failed") })
        assertEquals(3_000_000L, File(app.settings.modelPath!!).length())
        assertEquals("Synthetic Hebrew", app.engine.hebrewModel()?.second?.label)
        println("ORG-SETUP to ready: ${System.currentTimeMillis() - t0} ms; ${texts(a)}")

        waitFor("the engine") { app.engine.state.value is EngineHolder.State.Ready }
        val core = app.engine.current()
        core.startSession(SessionConfig(languages = listOf("en")))
        assertTrue(core.pushAudio(ShortArray(16_000) { (8_000 * Math.sin(it * 0.17)).toInt().toShort() }, 16_000))
        val r = core.commit()
        assertEquals("remote", r.route!!.engine)
        println("ORG-SETUP dictation: ${r.pastePlan()} via ${r.route!!.engine}")
        assertTrue(r.pastePlan().toString(), "hello btw" in r.pastePlan().toString())

        // Connected again with the saved key: the organization's settings are back.
        app.settings.save(s.copy(language = "he"))
        app.org.open(reset = false)
        app.org.run(dev.murmur.admin.OrgSetup.Form(address, "", "", ""))
        waitFor("again") { !app.org.busy }
        assertEquals(Step.DONE, app.org.step)
        assertEquals(Settings.LANGUAGE_AUTO, app.settings.load().language)
    }
}
