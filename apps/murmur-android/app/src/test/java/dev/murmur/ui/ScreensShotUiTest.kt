package dev.murmur.ui

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.core.DictEntry
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Functions.Fn
import dev.murmur.data.Plugins
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.ShellPages.Tab
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import java.io.File
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Draws the four tabs, every settings page, Server & diagnostics and Engines, whole columns, to app/build/reports/screens/screens/. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ScreensShotUiTest {
    private val ctx get() = org.robolectric.RuntimeEnvironment.getApplication()
    private val out = File("build/reports/screens/screens").apply { mkdirs() }

    private val native = Plugins.native

    @Before fun setUp() {
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        UiTestKit.pastFirstRun()
        MurmurApp.of(ctx).dictionary.replaceAll(listOf(DictEntry("Kubernetes", null, false), DictEntry("tail scale", "Tailscale", false), DictEntry("my address", "12 Elm Road, 4th floor", true)))
    }

    @After fun reset() { Plugins.native = native; MurmurApp.of(ctx).dictionary.replaceAll(emptyList()) }

    /** The whole screen: what stays put, then the scrolling column at its full height. */
    private fun shot(a: Activity, name: String) {
        UiTestKit.bars(a)
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first { it.isShown }
        val decor = a.window.decorView
        val h = decor.height + (scroll.getChildAt(0).height - scroll.height).coerceAtLeast(0)
        decor.measure(View.MeasureSpec.makeMeasureSpec(decor.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        decor.layout(0, 0, decor.measuredWidth, decor.measuredHeight)
        val bmp = Bitmap.createBitmap(decor.width, decor.height, Bitmap.Config.ARGB_8888)
        decor.draw(Canvas(bmp))
        File(out, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun tabs(theme: String) {
        for (t in Tab.entries) {
            val a = Robolectric.buildActivity(MainActivity::class.java, MainActivity.intent(ctx, t)).setup().visible().get().also { idle() }
            // The test machine's engine notice stays out of the owner's screenshot.
            if (t == Tab.HOME) { repeat(100) { idle(); if ((a.tab(t) as HomeTab).loaded) return@repeat; Thread.sleep(10) }; (a.tab(t) as HomeTab).setNotices(emptyList()) }
            if (t == Tab.SETTINGS) walk(a.window.decorView).first { it.accessibilityLiveRegion == View.ACCESSIBILITY_LIVE_REGION_POLITE }.visibility = View.GONE
            shot(a, "tab-${t.name.lowercase()}-$theme")
        }
    }

    @Test fun tabsLight() = tabs("light")

    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun tabsDark() = tabs("dark")

    @Config(qualifiers = "w360dp-h740dp-xxhdpi") @Test fun tabsAtTheLargestFont() {
        org.robolectric.RuntimeEnvironment.setFontScale(2f)
        try { tabs("largest-font") } finally { org.robolectric.RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun pages() {
        for (p in Page.entries - Page.VOICE) {
            val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, p)).setup().visible().get()
            if (p == Page.STYLE) repeat(100) { idle(); if (walk(a.window.decorView).any { it.contentDescription?.startsWith("Apps in ") == true }) return@repeat; Thread.sleep(10) }
            shot(a, "page-${p.name.lowercase()}")
        }
    }

    @Test fun functions() {
        for (f in listOf(Fn.SPEECH, Fn.CLEANUP, Fn.READ_ALOUD)) shot(Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, f)).setup().visible().get(), "function-${f.wire}")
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
}
