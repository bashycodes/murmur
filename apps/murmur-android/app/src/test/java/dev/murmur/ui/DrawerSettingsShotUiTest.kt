package dev.murmur.ui

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.assistant.Assistant
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.ShellPages.Tab
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import java.io.File
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * UX A12/A13/A14/A22/A26: draws the drawer, the Settings home (assistant steps open), Bubble &
 * Carousel, the Style tab and Server & diagnostics to app/build/reports/screens/drawer-settings/;
 * D198: also Engines and AI cleanup's Functions page, where the two servers' names sit together.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class DrawerSettingsShotUiTest {
    private val out = File("build/reports/screens/drawer-settings").apply { mkdirs() }

    /** [last]: the last shown scroll view (the drawer over the page). */
    private fun shot(a: Activity, name: String, last: Boolean = false) {
        val shown = walk(a.window.decorView).filterIsInstance<ScrollView>().filter { it.isShown }
        val scroll = (if (last) shown.lastOrNull() else shown.firstOrNull())!!
        val v = scroll.getChildAt(0)
        v.measure(View.MeasureSpec.makeMeasureSpec(scroll.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        v.layout(0, 0, v.measuredWidth, v.measuredHeight)
        val bmp = Bitmap.createBitmap(v.measuredWidth, v.measuredHeight, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        (scroll.background ?: a.window.decorView.background)?.let { it.setBounds(0, 0, bmp.width, bmp.height); it.draw(c) }
        v.draw(c)
        File(out, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test fun drawer() {
        val a = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get().also { idle() }
        walk(a.window.decorView).first { it.contentDescription == "Open menu" }.performClick()
        repeat(100) { idle(); if ("–" !in texts(a)) return@repeat; Thread.sleep(10) }
        assertTrue("Bubble" in texts(a))
        shot(a, "drawer", last = true)
    }

    @Test fun settingsHome() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java).setup().visible().get()
        rowTitled(a, Assistant.HOW).performClick()
        shot(a, "settings")
    }

    @Test fun language() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(a(), Page.LANGUAGE)).setup().visible().get()
        shot(a, "language")
    }

    @Test fun theme() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(a(), Page.THEME)).setup().visible().get()
        shot(a, "theme")
    }

    @Test fun bubbleAndCarousel() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(a(), Page.BUBBLE)).setup().visible().get()
        shot(a, "bubble-carousel")
    }

    @Test fun styleTab() {
        val a = Robolectric.buildActivity(MainActivity::class.java, MainActivity.intent(a(), Tab.STYLE)).setup().visible().get().also { idle() }
        repeat(100) { idle(); if (walk(a.window.decorView).any { it.contentDescription?.startsWith("Apps in ") == true }) return@repeat; Thread.sleep(10) }
        shot(a, "style-tab")
    }

    @Test fun serverAndDiagnostics() {
        val a = Robolectric.buildActivity(DeveloperActivity::class.java).setup().visible().get()
        assertTrue("Mock engine" in texts(a))
        shot(a, "server-diagnostics")
    }

    @Test fun engines() {
        val a = Robolectric.buildActivity(EnginesActivity::class.java).setup().visible().get()
        assertTrue(EnginesActivity.OWN_AI in texts(a))
        shot(a, "engines")
    }

    @Test fun cleanupFunction() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(a(), dev.murmur.data.Functions.Fn.CLEANUP)).setup().visible().get()
        shot(a, "functions-cleanup")
    }

    private fun a() = org.robolectric.RuntimeEnvironment.getApplication()
}
