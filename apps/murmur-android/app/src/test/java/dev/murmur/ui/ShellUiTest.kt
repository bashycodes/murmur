package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.assistant.Assistant
import dev.murmur.data.AppTheme
import dev.murmur.data.AppVersion
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Functions.Fn
import dev.murmur.data.Plugins
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.ShellPages
import dev.murmur.data.ShellPages.Tab
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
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
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowAlertDialog
import java.io.File

/** App shell: bottom navigation, Back, which tab opens, and that everything the drawer and the old settings home had is on a tab or a page. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class ShellUiTest {
    @Before fun setUpDone() = UiTestKit.pastFirstRun()

    @After fun reset() { app.settings.whatsNewPending = false; app.settings.save(Settings()) }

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

    /** The shell at [qualifiers] and font [scale], drawn for the owner to build/reports/screens/shell/[name].png. */
    private fun launchAt(qualifiers: String, scale: Float, name: String): MainActivity {
        RuntimeEnvironment.setQualifiers(qualifiers)
        RuntimeEnvironment.setFontScale(scale)
        val a = launch()
        // The test machine's notices (engine library path) stay out of the owner's screenshot.
        (a.tab(Tab.HOME) as HomeTab).setNotices(emptyList()); idle()
        val root = a.window.decorView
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
        val c = Robolectric.buildActivity(MainActivity::class.java, MainActivity.intent(RuntimeEnvironment.getApplication(), Tab.SETTINGS)).setup().visible()
        idle()
        rowTitled(c.get(), "Theme").performClick()
        shadowOf(ShadowAlertDialog.getLatestAlertDialog()).clickOnItem(1); idle()
        assertEquals(AppTheme.LIGHT, app.settings.load().theme)
        c.configurationChange(Configuration(c.get().resources.configuration).apply { uiMode = Configuration.UI_MODE_NIGHT_YES or Configuration.UI_MODE_TYPE_NORMAL }); idle()
        assertEquals(Tab.SETTINGS, c.get().current)
        assertEquals("Theme, Light", rowTitled(c.get(), "Theme").contentDescription)
    }

    /** D181's page is gone: an upgrade from 1.x opens nothing, and the mark is cleared. */
    @Test fun anUpgradeOpensNothing() {
        app.settings.whatsNewPending = true
        val a = launch()
        assertEquals(null, shadowOf(a).nextStartedActivity)
        assertFalse(app.settings.whatsNewPending)
    }

    private fun page(p: Page) = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(RuntimeEnvironment.getApplication(), p)).setup().visible().get().also { idle() }

    private fun shows(a: Activity): Set<String> = (texts(a) + walk(a.window.decorView).mapNotNull { it.contentDescription?.toString() }).toSet()

    /** Every row of the old settings home, its pages and the drawer, and where it is now. */
    @Test fun everyOldRowIsOnSomePage() {
        fun tab(t: Tab) = launch().also { it.frame.navView(t).performClick(); idle() }
        fun fn(f: Fn) = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(RuntimeEnvironment.getApplication(), f)).setup().visible().get()
        val now: List<Pair<() -> Activity, List<String>>> = listOf(
            { tab(Tab.HOME) } to listOf("Notes"),
            { tab(Tab.DICTIONARY) } to listOf("Learn from my edits", "Import or export"),
            { tab(Tab.PLUGINS) } to listOf(PluginsActivity.IMPORT, PluginsActivity.EXPORT, PluginsActivity.NEW, PluginsActivity.AUTOMATION),
            { tab(Tab.SETTINGS) } to listOf("Engines", "Functions", "Language", "Theme", "Style", "Bubble", "Call recordings"),
            { page(Page.BUBBLE) } to listOf("Bubble", "Everywhere", "In text fields", "Bubble size", "Live preview", "Stop by itself after silence", "After", Assistant.ROW, "Excluded apps", "Permissions"),
            { page(Page.HOLD) } to listOf("Read aloud", "Command Mode", "Translate", "Copy last", "Auto", "Change order", "Translate into"),
            { page(Page.ADVANCED) } to listOf("Longest dictation", "GIVE UP AFTER", "Shrink bubble", "Shrink to a dot", "Shake to restore", "Keep both languages loaded", "Keep loaded while the server is used"),
            { page(Page.PRIVACY) } to listOf("KEEP DICTATIONS", "KEEP RECORDINGS FOR RETRY", "Export all data", "Restore from a backup"),
            { page(Page.ABOUT) } to listOf(AppVersion.current.versionLabel(), "Insights", "Help", ShellPages.SOURCE_TITLE, "Debug log", "Server & diagnostics"),
            { fn(Fn.CLEANUP) } to listOf("STRENGTH", "GIVE UP AFTER", "Translate into"),
            { fn(Fn.READ_ALOUD) } to listOf("Reading speed", "VOICE PER LANGUAGE"),
        )
        val native = Plugins.native
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        try {
            for ((open, rows) in now) {
                val s = shows(open())
                for (r in rows) assertTrue("$r in $s", r in s)
            }
        } finally { Plugins.native = native }
    }

    @Test fun pluginsTabImportsAndExportsThroughThePluginsScreen() {
        val a = launch()
        a.frame.navView(Tab.PLUGINS).performClick(); idle()
        walk(a.window.decorView).single { it.contentDescription == PluginsActivity.IMPORT }.performClick()
        val c = Robolectric.buildActivity(PluginsActivity::class.java, shadowOf(a).nextStartedActivity).setup()
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, shadowOf(c.get()).nextStartedActivityForResult.intent.action)
        // Recreated behind the file picker: no second picker, and a cancelled one closes the screen.
        c.recreate()
        assertTrue(generateSequence { shadowOf(c.get()).nextStartedActivityForResult }.none { it.intent.action == Intent.ACTION_OPEN_DOCUMENT })
        shadowOf(c.get()).callOnActivityResult(40, Activity.RESULT_CANCELED, null)
        assertTrue(c.get().isFinishing)
    }
}
