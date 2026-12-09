package dev.murmur.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.SettingsPages.Page
import org.junit.Assert.assertEquals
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
 * Settings › Read aloud's murmur-server voice picker (D151): the curated voices from the native library, the default
 * first, plus "Don't use it"; hidden when the library is missing. It also draws the page to
 * app/build/reports/screens/read-aloud.png (the server voices only with the host library, `-Pmurmur.jniLibDir`).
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
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(app, Page.READ_ALOUD)).setup().get()
        val t = walk(a.window.decorView).filterIsInstance<TextView>().map { it.text.toString() }
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val out = File("build/reports/screens/read-aloud.png").apply { parentFile!!.mkdirs() }
        out.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        if (System.getProperty("murmur.jniReal") != "1") {
            assertFalse("no library: no picker", "MURMUR SERVER'S VOICE" in t)
            return
        }
        val voices = listOf("American female", "British female", "American male", "British male", "Don't use it")
        assertEquals(voices, t.filter { it in voices })
        assertTrue("MURMUR SERVER'S VOICE" in t)
    }
}
