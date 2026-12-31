package dev.murmur.ui

import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.automation.Automation
import dev.murmur.automation.AutomationStore
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.FakeVaultKeys
import dev.murmur.data.Plugins
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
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

/**
 * A9 / A16 / A23: the editor's pinned Save and ⋮, the Plugins page's FAB room. Drawn for the owner
 * to app/build/reports/screens/plugins-layout/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w411dp-h891dp")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PluginsLayoutTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val beforeKeys = Automation.keys.also { Automation.keys = FakeVaultKeys() }
    private val ctx get() = RuntimeEnvironment.getApplication()

    @After fun restore() { Plugins.native = before; Automation.keys = beforeKeys }

    private fun draw(root: View, name: String) = UiTestKit.draw(root, "plugins-layout", name)

    private fun rows() = FakePluginsNative.SAMPLE.map { if (it.id == "va_abcd") it.copy(useWhen = "I ask a question about my notes") else it }

    @Test fun theFabCoversNothingAtTheEndOfTheList() {
        fake.rows = rows() + rows().map { it.copy(id = it.id + "b") }
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        UiTestKit.rowTitled(a, PluginsActivity.PC_ONLY).performClick(); idle()
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        scroll.fullScroll(View.FOCUS_DOWN); idle()
        val fab = walk(a.window.decorView).first { it.contentDescription == PluginsActivity.NEW }
        val col = scroll.getChildAt(0) as android.view.ViewGroup
        val last = col.getChildAt(col.childCount - 1)
        val (lastLoc, fabLoc) = IntArray(2).also(last::getLocationInWindow) to IntArray(2).also(fab::getLocationInWindow)
        assertTrue("last card ends ${lastLoc[1] + last.height}, FAB starts ${fabLoc[1]}", lastLoc[1] + last.height <= fabLoc[1])
        draw(a.window.decorView, "plugins-list-end")
    }

    @Config(qualifiers = "w411dp-h1600dp")
    @Test fun thePluginsPageHasNoPreviewLineAndTheTileInItsMenu() {
        fake.rows = rows()
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        assertFalse("no preview line", "When I ask a question about my notes" in texts(a))
        draw(a.window.decorView, "plugins-list")
        UiTestKit.moreMenu(a, PluginEditorActivity.MORE, pick = PluginsActivity.TILE)
        draw(org.robolectric.shadows.ShadowDialog.getLatestDialog().window!!.decorView, "tile-picker")
    }

    /** Every chip row: one line per label (no split words), one height side by side, nothing clipped. */
    private fun assertChipsFit(a: android.app.Activity, what: String) {
        val rows = walk(a.window.decorView).filterIsInstance<DevUi.ChipRow>().filter { UiTestKit.visible(it) }
        assertTrue("$what has chip rows", rows.isNotEmpty())
        for (r in rows) {
            val kids = (0 until r.childCount).map { r.getChildAt(it) as android.widget.Button }
            kids.forEach {
                assertEquals("$what: \"${it.text}\" on one line", 1, it.layout.lineCount)
                assertTrue("$what: \"${it.text}\" inside its row", it.top >= 0 && it.bottom <= r.height)
            }
            if (r.orientation == android.widget.LinearLayout.HORIZONTAL) assertEquals("$what: one height", 1, kids.map { it.height }.distinct().size)
        }
    }

    private fun atFontScale(scale: Float, block: () -> Unit) {
        RuntimeEnvironment.setFontScale(scale)
        try { block() } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @Config(qualifiers = "w411dp-h1600dp")
    @Test fun automationChipsNeverWrapAtAnyFontScale() {
        fake.rows = rows()
        AutomationStore(ctx).enabled = true
        for (scale in listOf(1f, 1.3f, 2f)) atFontScale(scale) {
            val a = Robolectric.buildActivity(PluginsActivity::class.java, PluginsActivity.page(ctx, PluginsActivity.AUTOMATION_PAGE)).setup().get()
            assertChipsFit(a, "automation at $scale")
            draw(a.window.decorView, "automation-font-$scale")
        }
    }

    @Config(qualifiers = "w411dp-h2000dp")
    @Test fun secretRowsAndPickerFiltersNeverWrapAtLargeFont() = atFontScale(2f) {
        for (e in listOf(dev.murmur.data.Functions.Engine.SERVER, dev.murmur.data.Functions.Engine.OPENROUTER)) {
            val a = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, e)).setup().visible().get()
            assertChipsFit(a, "$e page")
            draw(a.window.decorView, "engines-${e.name.lowercase()}-font-2.0")
        }
        val picker = android.content.Intent(ctx, ModelPickerActivity::class.java)
            .putExtra(ModelPickerActivity.EXTRA_USE, dev.murmur.data.CloudCatalog.Use.STT.wire)
        val a = Robolectric.buildActivity(ModelPickerActivity::class.java, picker).setup().visible().get()
        walk(a.window.decorView).first { it.contentDescription == "Filters" }.performClick(); idle()
        assertChipsFit(a, "model picker")
        draw(a.window.decorView, "model-picker-font-2.0")
    }

    @Test fun theEditorPinsSaveAndMovesDeleteToTheMenu() {
        fake.rows = rows()
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "va_k3m9")).setup().get()
        val save = walk(a.window.decorView).first { it is android.widget.Button && it.text == "Save" }
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        assertFalse("Save sits outside the scrolling form", walk(scroll).contains(save))
        val back = walk(a.window.decorView).first { it.contentDescription == "Back" }
        assertEquals("in the title bar", back.parent, save.parent)
        assertTrue("Test run stays in the form", walk(scroll).any { it is android.widget.Button && it.text == "Test run" })
        assertFalse("Delete" in texts(a) || PluginEditorActivity.ADD_TO_HOME in texts(a))
        draw(a.window.decorView, "plugin-editor")
        assertEquals(listOf(PluginEditorActivity.ADD_TO_HOME, "Delete"), UiTestKit.moreMenu(a, PluginEditorActivity.MORE))
        UiTestKit.assertTouchTargets(a, "plugin editor")
        UiTestKit.moreMenu(a, PluginEditorActivity.MORE, pick = "Delete")
        val d = org.robolectric.shadows.ShadowDialog.getLatestDialog() as android.app.AlertDialog
        assertTrue("Delete asks first", d.isShowing)
        assertTrue("nothing deleted yet", fake.edits.none { it.optString("op") == "delete" })
    }

    @Test fun testRunSaysSoUnderItsButton() {
        fake.rows = rows()
        ctx.let { MurmurApp.of(it).settings.acceptPluginHost("hooks.example.com") }
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "va_k3m9")).setup().get()
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Test run" }.performClick(); idle()
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        assertTrue("in the form, not the Save bar", walk(scroll).any { it is android.widget.TextView && it.text.startsWith("Speak now.") })
    }

    @Test fun aTilePluginSwitchedOffIsNotCalledMostUsed() {
        fake.rows = rows()
        MurmurApp.of(ctx).dev.tilePlugin = "va_0002" // Reply politely: off
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        UiTestKit.moreMenu(a, PluginEditorActivity.MORE, pick = PluginsActivity.TILE)
        assertEquals("nothing checked", -1, (org.robolectric.shadows.ShadowDialog.getLatestDialog() as android.app.AlertDialog).listView.checkedItemPosition)
    }

    // "Add a plugin" scrolls to its last template, whole and tappable, at any font scale.
    private fun lastTemplateIsReachable(name: String) {
        val list = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        walk(list.window.decorView).first { it.contentDescription == PluginsActivity.NEW }.performClick(); idle()
        val a = Robolectric.buildActivity(PluginsActivity::class.java, org.robolectric.Shadows.shadowOf(list).nextStartedActivity).setup().get()
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        scroll.fullScroll(View.FOCUS_DOWN); idle()
        val tpl = Plugins.picker(false).last()
        val row = walk(a.window.decorView).first { it is android.widget.TextView && it.text == tpl.title }
        val inView = android.graphics.Rect()
        assertTrue("${tpl.title} is on screen", row.getGlobalVisibleRect(inView) && inView.height() == row.height)
        draw(a.window.decorView, name)
        generateSequence(row) { it.parent as? View }.first { it.isClickable }.performClick(); idle()
        val started = org.robolectric.Shadows.shadowOf(a).nextStartedActivity
        assertEquals(tpl.id, started.getStringExtra(PluginEditorActivity.EXTRA_TEMPLATE))
    }

    @Test fun theLastTemplateIsReachable() = lastTemplateIsReachable("template-sheet-end")

    @Test fun theLastTemplateIsReachableAtLargeFont() = atFontScale(2f) { lastTemplateIsReachable("template-sheet-end-2x") }
}
