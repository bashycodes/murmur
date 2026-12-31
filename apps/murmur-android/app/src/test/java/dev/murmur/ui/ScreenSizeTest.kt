package dev.murmur.ui

import android.app.Activity
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File

/** How much each screen asks a person to read: a table in build/reports/screens/sizes.md. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w360dp-h640dp")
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
        assertTrue("$sizes", sizes.getValue("Main SETTINGS").run { rows > 0 && words > 0 })
    }
}
