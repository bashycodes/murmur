package dev.murmur.ui

import android.app.Activity
import android.view.View
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.core.HealthReport
import dev.murmur.data.CustomCleanupSettings
import dev.murmur.data.DevSettings
import dev.murmur.data.FakeAndroidKeystore
import dev.murmur.data.FakeCustomAddress
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** D235: Settings' Engines row, drawn (dark, normal and largest font) to app/build/reports/screens/engines-row/. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w360dp-h740dp-night-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class EnginesRowUiTest {
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())

    @Before fun setUp() {
        FakeAndroidKeystore.install()
        app.cloudKeys.set(OpenRouter.ID, "sk-or-0123456789")
        app.dev.save(app.dev.load().copy(
            host = "100.64.0.10", token = "tok_0123456789abcdef",
            functions = mapOf(Fn.SPEECH to Engine.DEVICE, Fn.CLEANUP to Engine.OPENROUTER, Fn.READ_ALOUD to Engine.SERVER),
        ))
    }

    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        FakeAndroidKeystore.remove()
        RuntimeEnvironment.setFontScale(1f)
    }

    private fun hub(): Activity = Robolectric.buildActivity(SettingsActivity::class.java).setup().visible().get().also { a ->
        // The test machine's engine notice stays out of the owner's screenshot.
        walk(a.window.decorView).first { it is TextView && it.accessibilityLiveRegion == View.ACCESSIBILITY_LIVE_REGION_POLITE }.visibility = View.GONE
    }

    private fun subtitle(a: Activity) = walk(rowTitled(a, EnginesActivity.TITLE)).filterIsInstance<TextView>()[1]

    /** The hub's row reads [want], also to TalkBack, on one line at the normal font size; drawn at that and the largest. */
    private fun check(want: String, name: String) {
        for ((font, scale) in listOf("normal" to 1f, "largest" to 2f)) {
            RuntimeEnvironment.setFontScale(scale)
            val a = hub()
            assertEquals(want, subtitle(a).text.toString())
            assertEquals("Engines, $want", rowTitled(a, EnginesActivity.TITLE).contentDescription)
            UiTestKit.shot(a, "engines-row", "dark-$font-$name.png")
            if (scale == 1f) assertEquals(want, 1, subtitle(a).lineCount)
        }
    }

    @Test fun namesTheEngines() = check("Murmur server · OpenRouter", "fine")

    @Test fun allThreeEnginesStillFitOnOneLine() {
        val prev = LiteLLM.check
        FakeCustomAddress.install()
        try {
            app.dev.saveCloud(cloud = app.dev.load().cloud.copy(customCleanup = CustomCleanupSettings("http://10.0.0.5:4000", "example-chat")))
            check("Murmur server · AI server · OpenRouter", "three")
        } finally { LiteLLM.check = prev }
    }

    /** Read aloud is the only function on the server here: its state counts too. */
    @Test fun saysOnlyWhatIsWrong() {
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = false, error = "connect_failed"), System.currentTimeMillis())
        check("Murmur server: not reachable", "server-down")
        app.serverHealth.record(app.dev.load().effective(), HealthReport(ok = true), System.currentTimeMillis())
        app.engineTests.record(OpenRouter.NAME, app.cloudKeys.masked(OpenRouter.ID), false, "auth_failed: key rejected", "auth_failed")
        try { check("OpenRouter: key rejected", "key-rejected") } finally { app.engineTests.forget(OpenRouter.NAME) }
    }
}
