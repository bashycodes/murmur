package dev.murmur.ui

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.AppTheme
import dev.murmur.data.Settings
import dev.murmur.data.ShellPages.Tab
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** App shell: bottom navigation, Back, which tab opens, and what a recreation keeps. What is on a tab is its own test's. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class ShellUiTest {
    @Before fun setUpDone() = UiTestKit.pastFirstRun()

    @After fun reset() { app.settings.save(Settings()) }

    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())

    private fun launch() = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get().also { idle() }

    @Test fun bottomNavShowsFourTabsWithHomeSelected() {
        val a = launch()
        assertEquals(Tab.HOME, a.current)
        val nav = a.frame.nav
        assertEquals(listOf("Home", "Dictionary", "Plugins", "Settings"), (0 until nav.childCount).map { nav.getChildAt(it).contentDescription })
        for (t in Tab.entries) {
            val v = a.frame.navView(t)
            assertEquals(t.label, v.contentDescription)
            assertEquals(t == Tab.HOME, v.isSelected)
            assertEquals(t == Tab.HOME, v.createAccessibilityNodeInfo().isSelected)
        }
        UiTestKit.assertTouchTargets(a, "shell")
    }

    /** The shell at [qualifiers] and font [scale]; its bar is drawn for the owner to build/reports/screens/shell/[name].png. */
    private fun launchAt(qualifiers: String, scale: Float, name: String): MainActivity {
        RuntimeEnvironment.setQualifiers(qualifiers)
        RuntimeEnvironment.setFontScale(scale)
        val a = launch()
        val root = a.frame.nav
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        val out = File("build/reports/screens/shell").apply { mkdirs() }
        File(out, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return a
    }

    private fun label(a: MainActivity, t: Tab) = walk(a.frame.navView(t)).filterIsInstance<TextView>().single()

    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test fun tabNamesFitAtTheLargestFont() {
        for (width in listOf(360, 320, 411)) for (dir in listOf("en-ldltr", "iw-ldrtl")) for (night in listOf("notnight", "night")) {
            val what = "w$width-$dir-$night"
            val a = launchAt("$dir-w${width}dp-h740dp-$night-xxhdpi", 2f, "$what-largest")
            assertEquals(what, if (dir == "iw-ldrtl") View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR, a.frame.nav.layoutDirection)
            // Every name is picked once: the selected one is bolder, so wider.
            for (picked in Tab.entries) {
                a.frame.navView(picked).performClick(); idle()
                for (t in Tab.entries) {
                    val (l, item) = label(a, t) to a.frame.navView(t)
                    val at = "$what, $picked picked: \"${l.text}\""
                    assertEquals("$at on one line", 1, l.layout.lineCount)
                    assertTrue("$at not cut sideways", l.layout.getLineWidth(0) <= l.width && l.left >= 0 && l.right <= item.width)
                    assertTrue("$at not cut below: ${l.bottom} of ${item.height}", l.layout.height <= l.height && l.bottom <= item.height && item.bottom <= a.frame.nav.height)
                    assertTrue("$at no smaller than at the normal font", l.textSize >= ui(a).dp(14))
                }
                assertEquals("$what: one size", 1, Tab.entries.map { label(a, it).textSize }.distinct().size)
            }
            UiTestKit.assertTouchTargets(a, what)
        }
    }

    /** The design's bar: 76 dp high, 14 sp names. */
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test fun theBarKeepsItsSizeAtTheNormalFont() {
        for (night in listOf("notnight", "night")) {
            val a = launchAt("w360dp-h740dp-$night-xxhdpi", 1f, "w360-en-ldltr-$night-normal")
            assertEquals(ui(a).dp(76), a.frame.nav.height)
            for (t in Tab.entries) assertEquals(t.label, ui(a).dp(14).toFloat(), label(a, t).textSize)
        }
    }

    private fun ui(a: MainActivity) = DevUi(a)

    private fun back(a: MainActivity) { @Suppress("DEPRECATION") a.onBackPressed(); idle() }

    @Test fun backGoesHomeThenLeaves() {
        for (t in Tab.entries - Tab.HOME) {
            val a = launch()
            a.frame.navView(t).performClick(); idle()
            assertEquals(t, a.current)
            back(a)
            assertEquals(Tab.HOME, a.current)
            assertFalse(a.isFinishing)
            back(a)
            assertTrue("$t", a.isFinishing)
        }
    }

    @Test fun aTabIntentBringsTheShellBackOnThatTab() {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        idle()
        c.newIntent(MainActivity.intent(c.get(), Tab.PLUGINS)); idle()
        assertEquals(Tab.PLUGINS, c.get().current)
        // A shortcut or link from before the four tabs.
        for ((old, tab) in listOf("STYLE" to Tab.SETTINGS, "SNIPPETS" to Tab.DICTIONARY)) {
            val i = Intent(c.get(), MainActivity::class.java).putExtra(MainActivity.EXTRA_TAB, old)
            c.newIntent(i); idle()
            assertEquals(old, tab, c.get().current)
            assertEquals("$old, a fresh start", tab, Robolectric.buildActivity(MainActivity::class.java, i).setup().get().current)
        }
    }

    @Test fun recreationKeepsTheTab() {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        idle()
        c.get().frame.navView(Tab.SETTINGS).performClick(); idle()
        c.recreate(); idle()
        assertEquals(Tab.SETTINGS, c.get().current)
        assertTrue(c.get().frame.navView(Tab.SETTINGS).isSelected)
    }

    /** Picking a theme recreates the open screens (the system does, through the night mode): the Settings tab stays. */
    @Test fun aThemeChangeKeepsTheSettingsTab() {
        // Started on Home: only the saved state can bring the Settings tab back.
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        idle()
        c.get().frame.navView(Tab.SETTINGS).performClick(); idle()
        SettingsActivity.applyAndSay(c.get()) { copy(theme = AppTheme.LIGHT) }
        c.configurationChange(Configuration(c.get().resources.configuration).apply { uiMode = Configuration.UI_MODE_NIGHT_YES or Configuration.UI_MODE_TYPE_NORMAL }); idle()
        assertEquals(Tab.SETTINGS, c.get().current)
    }

    /** The scroll views of the tabs share an id: only the tab that was open gets its place back. */
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w320dp-h400dp-xhdpi")
    @Test fun recreationKeepsTheScrollPositionOfTheOpenTabOnly() {
        fun scroll(a: MainActivity) = a.findViewById<ScrollView>(R.id.screen_scroll)
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        idle()
        c.get().frame.navView(Tab.SETTINGS).performClick(); idle()
        val end = scroll(c.get()).run { getChildAt(0).height - height }
        assertTrue("$end", end > 100)
        scroll(c.get()).scrollTo(0, 100); idle()
        c.recreate(); idle()
        assertEquals(100, scroll(c.get()).scrollY)
        for (t in Tab.entries - Tab.SETTINGS) {
            c.get().frame.navView(t).performClick(); idle()
            assertEquals("$t", 0, scroll(c.get()).scrollY)
        }
        c.recreate(); idle()
        c.get().frame.navView(Tab.SETTINGS).performClick(); idle()
        assertEquals("the other way round", 0, scroll(c.get()).scrollY)
    }
}
