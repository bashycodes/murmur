package dev.murmur.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.SettingsPages.Page
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/**
 * Settings › Read aloud: the reading speed, the Engine row (D178: the engine and murmur-server's voice are chosen
 * on Functions) and the phone's voice per language. It also draws the page to app/build/reports/screens/read-aloud.png.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h1400dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ReadAloudVoicePickerTest {
    private fun walk(v: View, out: MutableList<View> = ArrayList()): List<View> {
        out += v
        if (v is ViewGroup) for (i in 0 until v.childCount) walk(v.getChildAt(i), out)
        return out
    }

    @Test fun theServerVoicesAreListedWithTheDefaultFirst() {
        val app = RuntimeEnvironment.getApplication()
        val a = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(app, dev.murmur.data.Functions.Fn.READ_ALOUD)).setup().get()
        val t = walk(a.window.decorView).filterIsInstance<TextView>().map { it.text.toString() }
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val out = File("build/reports/screens/read-aloud.png").apply { parentFile!!.mkdirs() }
        out.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        // D178: the engine and its voice moved to Settings → Functions; the phone's voices per language stay.
        for (gone in listOf("MURMUR SERVER'S VOICE", "YOUR OWN AI SERVER", "AI SERVER", "AI server's speech model")) assertFalse(gone, gone in t)
        assertTrue(dev.murmur.data.SettingsSummary.ENGINE_ROW in t)
        assertTrue("VOICE PER LANGUAGE" in t)
    }
}
