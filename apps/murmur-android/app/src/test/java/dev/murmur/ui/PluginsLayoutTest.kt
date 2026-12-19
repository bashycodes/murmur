package dev.murmur.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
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
import java.io.File

/**
 * A9 / A16 / A23: the editor's pinned Save and ⋮, the Plugins page's FAB room. Drawn for the owner
 * to app/build/reports/screens/plugins-layout/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PluginsLayoutTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val beforeKeys = Automation.keys.also { Automation.keys = FakeVaultKeys() }
    private val ctx get() = RuntimeEnvironment.getApplication()

    @After fun restore() { Plugins.native = before; Automation.keys = beforeKeys }

    private val out = File("build/reports/screens/plugins-layout").apply { mkdirs() }

    private fun draw(root: View, name: String) {
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        File(out, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun rows() = FakePluginsNative.SAMPLE.map { if (it.id == "va_abcd") it.copy(useWhen = "I ask a question about my notes") else it }

    @Test fun theFabCoversNothingAtTheEndOfTheList() {
        fake.rows = rows()
        AutomationStore(ctx).enabled = true
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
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
    @Test fun thePluginsPageHasNoBadgeAndOneTileRow() {
        fake.rows = rows()
        AutomationStore(ctx).enabled = true
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        assertFalse("no preview line", "When I ask a question about my notes" in texts(a))
        draw(a.window.decorView, "plugins-list")
        UiTestKit.rowTitled(a, PluginsActivity.TILE).performClick(); idle()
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
            val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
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
        assertChipsFit(a, "model picker")
        draw(a.window.decorView, "model-picker-font-2.0")
    }

    @Test fun theEditorPinsSaveAndMovesDeleteToTheMenu() {
        fake.rows = rows()
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "va_k3m9")).setup().get()
        val save = walk(a.window.decorView).first { it is android.widget.Button && it.text == "Save" }
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        assertFalse("Save sits outside the scrolling form", walk(scroll).contains(save))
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
        val row = UiTestKit.rowTitled(a, PluginsActivity.TILE)
        assertTrue(walk(row).any { it is android.widget.TextView && it.text == PluginsActivity.TILE_GONE })
        row.performClick(); idle()
        assertEquals("nothing checked", -1, (org.robolectric.shadows.ShadowDialog.getLatestDialog() as android.app.AlertDialog).listView.checkedItemPosition)
    }

    // The New plugin sheet scrolls to its last template, whole and tappable, at any font scale.
    private fun lastTemplateIsReachable(name: String) {
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        walk(a.window.decorView).first { it.contentDescription == PluginsActivity.NEW }.performClick(); idle()
        val sheet = org.robolectric.shadows.ShadowDialog.getLatestDialog().window!!.decorView
        val scroll = walk(sheet).filterIsInstance<ScrollView>().first()
        scroll.fullScroll(View.FOCUS_DOWN); idle()
        val tpl = Plugins.TEMPLATES.last()
        val row = walk(sheet).first { it is android.widget.TextView && it.text == tpl.title }
        val inView = android.graphics.Rect()
        assertTrue("${tpl.title} is on screen", row.getGlobalVisibleRect(inView) && inView.height() == row.height)
        assertTrue("sheet fits the screen", sheet.height <= a.resources.displayMetrics.heightPixels)
        draw(sheet, name)
        generateSequence(row) { it.parent as? View }.first { it.isClickable }.performClick(); idle()
        val started = org.robolectric.Shadows.shadowOf(a).nextStartedActivity
        assertEquals(tpl.id, started.getStringExtra(PluginEditorActivity.EXTRA_TEMPLATE))
    }

    @Test fun theLastTemplateIsReachable() = lastTemplateIsReachable("template-sheet-end")

    @Test fun theLastTemplateIsReachableAtLargeFont() = atFontScale(2f) { lastTemplateIsReachable("template-sheet-end-2x") }
}
