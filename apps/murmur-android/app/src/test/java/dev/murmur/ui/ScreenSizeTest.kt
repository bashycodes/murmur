package dev.murmur.ui

import android.app.Activity
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.TestMurmurApp
import dev.murmur.data.HistoryRow
import dev.murmur.data.ShellPages
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

/** How much each screen asks a person to read: a table in build/reports/screens/sizes.md. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w360dp-h640dp")
class ScreenSizeTest {
    private val phone = UxPhone()

    @Before fun setUp() = phone.setUp()
    @After fun tearDown() = phone.tearDown()

    /** [rows]: the entries of a page's cards. [headings]: besides the page's title. [words]: all of them, the title included. */
    data class Size(val rows: Int, val headings: Int, val words: Int)

    private fun size(a: Activity): Size {
        val shown = walk(a.window.decorView).filter(::visible)
        val texts = shown.filterIsInstance<TextView>().filter { it.text.isNotBlank() }
        return Size(
            rows = shown.filterIsInstance<LinearLayout>().filter { it.showDividers == LinearLayout.SHOW_DIVIDER_MIDDLE }.sumOf { c -> (0 until c.childCount).count { visible(c.getChildAt(it)) } },
            headings = (texts.count { it.isAccessibilityHeading } - 1).coerceAtLeast(0),
            words = texts.sumOf { t -> t.text.split(Regex("\\s+")).count { w -> w.any(Char::isLetterOrDigit) } },
        )
    }

    @Test fun everyScreensSize() {
        val sizes = LinkedHashMap<String, Size>()
        for ((name, i) in phone.screens()) phone.visit(i) { a -> if (!a.isFinishing) sizes[name] = size(a) }
        File("build/reports/screens").apply { mkdirs() }.resolve("sizes.md").writeText(
            "| Screen | Rows | Headings | Words |\n|---|---|---|---|\n" + sizes.entries.joinToString("") { (n, s) -> "| $n | ${s.rows} | ${s.headings} | ${s.words} |\n" },
        )
        // What a screen may grow to: a new row, heading or sentence takes the place of another one.
        sizes.getValue("Main SETTINGS").run {
            assertEquals("Settings", 11 to 0, rows to headings)
            assertTrue("$words words on Settings", words in 1..40)
        }
        assertTrue("Bubble, with nothing wrong", sizes.getValue("Settings BUBBLE").rows <= 9)
        // Four for everyone; this phone has two languages' models, and only a debug build has the mock engine.
        assertTrue("Advanced", sizes.getValue("Settings ADVANCED").rows <= 4 + 2)
        val screens = sizes.keys.mapNotNull(::screen).toSet() + INSIDE
        assertTrue("${screens.size} screens: $screens", screens.size <= 35)
    }

    /** The screen [page] is: some are one form for several things. Null = not one a person has to know. */
    private fun screen(page: String): String? = when (page) {
        "Bench", "EnglishProbe" -> null // debug builds only
        "Main", "Plugins" -> null // the tabs again
        "Settings function HEBREW_SPEECH", "Settings function COMMANDS", "Settings function TRANSLATE" -> "Runs on"
        else -> page.takeIf { !it.startsWith("ModelImport") }?.let { p -> FORMS.firstOrNull { p.startsWith(it) } ?: p } // getting a model is part of the setup
    }

    private companion object {
        val FORMS = listOf("Dictionary", "NoteEditor", "PluginEditor")
        /** Pages of an activity that its plain link does not open. */
        val INSIDE = listOf("Add a plugin", "Import plugins", "Automation apps", "Transcript")
    }

    @Test fun aDictationCardHasOneIcon() {
        phone.visit(MainActivity.intent(phone.app, ShellPages.Tab.HOME)) { a ->
            val cards = walk(a.window.decorView).filter { it.tag is HistoryRow && visible(it) }
            assertEquals(3, cards.size)
            for (c in cards) assertEquals(1, walk(c).count { it is ImageView && visible(it) })
        }
    }
}
