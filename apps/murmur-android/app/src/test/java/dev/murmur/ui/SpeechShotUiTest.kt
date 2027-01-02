package dev.murmur.ui

import dev.murmur.MurmurApp
import dev.murmur.ui.UiTestKit.texts
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * Engines › This phone (D193, formerly Settings → Speech to text): the speech model first. Draws the
 * page to app/build/reports/screens/speech/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class SpeechShotUiTest {
    @Test fun thePhonePageShowsItsModelAndDrawsIt() {
        val ctx = RuntimeEnvironment.getApplication()
        val a = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, dev.murmur.data.Functions.Engine.DEVICE)).setup().visible().get()
        assertTrue("Speech model" in texts(a))
        UiTestKit.drawPage(a, "speech", "settings-speech")
    }
}
