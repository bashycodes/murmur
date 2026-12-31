package dev.murmur.ui

import android.app.Dialog
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.core.Style
import dev.murmur.core.Styles
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsStore
import dev.murmur.policy.AppCategorizer.Category
import dev.murmur.ui.UiTestKit.Look
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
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
import org.robolectric.shadows.ShadowAlertDialog

/** No visible text under [root] is cut off, but a snippet's one line ([oneLine]), and no word is broken over two lines. */
internal fun assertNothingCut(root: View, vararg oneLine: String) {
    for (tv in walk(root).filterIsInstance<TextView>().filter { visible(it) && it.text.isNotEmpty() && it.text.toString() !in oneLine }) {
        val l = checkNotNull(tv.layout) { "${tv.text} is not laid out" }
        val lines = (0 until l.lineCount)
        assertTrue("${tv.text} is cut", lines.none { l.getEllipsisCount(it) > 0 } && tv.height >= l.height)
        for (i in lines.drop(1)) assertFalse("${tv.text} breaks inside a word", l.getLineStart(i).let { tv.text[it - 1].isLetter() && tv.text[it].isLetter() })
    }
}

/** Settings › Style: a row per group with its style, a dialog that saves on tap, and the way back from a style that isn't offered. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w360dp-h640dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class StyleUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun reset() { app.settings.save(app.settings.load().copy(appBuckets = emptyMap(), styles = Styles())) }

    private fun launch(p: Page = Page.STYLE): SettingsActivity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, p)).setup().visible().get().also { idle() }

    private fun styles() = SettingsStore(ctx).load().styles
    private fun dialog(): Dialog = ShadowAlertDialog.getLatestAlertDialog()
    private fun texts(d: Dialog) = walk(d.window!!.decorView).filter { it is TextView && visible(it) && it.text.isNotEmpty() }.map { (it as TextView).text.toString() }
    private fun choices(d: Dialog) = walk(d.window!!.decorView).filter { it is ViewGroup && it.isClickable && it.createAccessibilityNodeInfo().isCheckable }
    private fun read(v: View) = v.createAccessibilityNodeInfo().text.toString()

    private fun open(a: SettingsActivity, group: String): Dialog { rowTitled(a, group).performClick(); idle(); return dialog() }
    private fun pick(d: Dialog, style: String) { choices(d).single { read(it).startsWith("$style. ") }.performClick(); idle() }
    private fun undo(a: SettingsActivity) = walk(a.window.decorView).filter { it is Button && it.text.toString() == "Undo" }

    @Test fun everyGroupIsARowWithItsStyle() {
        val a = launch()
        assertEquals("Style", a.title.toString())
        for ((group, style) in listOf("Personal" to "Casual", "Work" to "Casual", "Email" to "Formal", "Other" to "Formal"))
            assertEquals("$group, $style", rowTitled(a, group).contentDescription)
        assertFalse("one style is no choice", "Code" in texts(a))
        assertTrue("Apps" in texts(a) && "Another app" in texts(a))
        UiTestKit.assertTouchTargets(a, "style page")
    }

    @Test fun aPickSavesForThatGroupOnly() {
        val a = launch()
        val d = open(a, "Work")
        assertEquals(listOf("Formal. Sounds good. See you at 7:30.", "Casual. Sounds good. See you at 7:30", "Very casual. sounds good. see you at 7:30"), choices(d).map(::read))
        assertEquals(listOf(false, true, false), choices(d).map { it.createAccessibilityNodeInfo().isChecked })
        for (c in choices(d)) assertTrue(c.height >= 48 * ctx.resources.displayMetrics.density)
        pick(d, "Very casual")
        assertFalse(d.isShowing)
        assertEquals(Styles().copy(work = Style.VERY_CASUAL), styles())
        assertEquals("Work, Very casual", rowTitled(a, "Work").contentDescription)
        assertTrue("an offered style can be picked again", undo(a).isEmpty())
    }

    @Test fun excitedIsOfferedOnlyWhereStoredAndUndoBringsItBack() {
        app.settings.save(app.settings.load().copy(styles = Styles().copy(work = Style.EXCITED)))
        val a = launch()
        assertFalse(texts(open(a, "Personal")).toString(), "Excited" in texts(dialog())); dialog().dismiss()
        assertEquals("Work, Excited", rowTitled(a, "Work").contentDescription)
        assertTrue("Excited" in texts(open(a, "Work")))
        pick(dialog(), "Formal")
        assertEquals(Style.FORMAL, styles().work)
        assertTrue("Work was Excited." in texts(a))
        UiTestKit.assertTouchTargets(a, "style page with undo")
        // Still there after a second pick, which no longer offers it.
        assertFalse("Excited" in texts(open(a, "Work")))
        pick(dialog(), "Casual")
        undo(a).single().performClick(); idle()
        assertEquals(Style.EXCITED, styles().work)
        assertTrue(undo(a).isEmpty())
        open(a, "Work"); pick(dialog(), "Formal")
        a.finish()
        assertTrue("gone with the page", undo(launch()).isEmpty())
    }

    /** Old links to the list of apps. */
    @Test fun stylePerAppOpensThisPage() {
        val a = launch(Page.STYLE)
        assertEquals("Style", a.title.toString())
        assertTrue("Personal" in texts(a) && "Another app" in texts(a))
    }

    @Test fun nothingIsCutAtTheLargestFont() = Look.DARK_LARGEST.use {
        app.settings.save(app.settings.load().copy(styles = Styles().copy(work = Style.VERY_CASUAL), appBuckets = mapOf("com.example.tasks" to Category.WORK)))
        val a = launch()
        UiTestKit.assertTouchTargets(a, "style page, largest")
        assertNothingCut(a.window.decorView)
        assertNothingCut(open(a, "Personal").window!!.decorView)
        dialog().dismiss()
        AppStyleDialog.show(a, DevUi(a), "com.Slack", "Slack") {}; idle()
        assertNothingCut(dialog().window!!.decorView)
    }

    /** Pictures: build/reports/screens/words/. */
    @Test fun draw() {
        for (look in Look.entries) look.use {
            app.settings.save(app.settings.load().copy(styles = Styles().copy(work = Style.EXCITED), appBuckets = mapOf("com.example.tasks" to Category.WORK)))
            val a = launch()
            open(a, "Work"); pick(dialog(), "Very casual")
            UiTestKit.bars(a)
            UiTestKit.drawPage(a, "words", "style-undo-${look.file}")
            UiTestKit.draw(open(a, "Personal").window!!.decorView, "words", "style-group-${look.file}"); dialog().dismiss()
            AppStyleDialog.show(a, DevUi(a), "com.Slack", "Slack") {}; idle()
            UiTestKit.draw(dialog().window!!.decorView, "words", "style-in-app-${look.file}"); dialog().dismiss()
        }
    }
}
