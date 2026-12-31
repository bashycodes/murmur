package dev.murmur.ui

import android.view.View
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.ScrollView
import dev.murmur.TestMurmurApp
import dev.murmur.R
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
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
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowDialog

/** D191: a plugin's own icon in the list, tile and shortcuts, the editor's picker, and its screenshots (build/reports/screens/plugin-icons/). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PluginIconsUiTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val ctx get() = RuntimeEnvironment.getApplication()
    @After fun restore() { Plugins.native = before }

    private fun row(icon: String, sink: String = "webhook") = PluginRow("va_i1", "Timer", true, sink, icon = icon)

    @Test fun anOwnIconWinsAndAnUnknownOrNoneShowsTheOutputs() {
        assertEquals(R.drawable.ic_pi_timer, PluginsActivity.iconFor(row("timer")))
        assertEquals(PluginsActivity.iconFor("webhook"), PluginsActivity.iconFor(row("")))
        assertEquals("a newer build's id", PluginsActivity.iconFor("popup"), PluginsActivity.iconFor(row("from_a_newer_list", "popup")))
        assertEquals("timer", PluginIconPicker.label("timer"))
        assertEquals("do not disturb on", PluginIconPicker.label("do_not_disturb_on"))
        assertEquals(PluginIconPicker.NONE, PluginIconPicker.label("from_a_newer_list"))
        // The tile and the shortcuts use it too; a new icon republishes a shortcut.
        assertEquals(R.drawable.ic_pi_timer, PluginTileService.look(listOf(row("timer")), null, emptyMap(), busy = false, recording = false).icon)
        assertFalse(PluginShortcuts.key(row("timer")) == PluginShortcuts.key(row("alarm")))
        assertEquals(PluginShortcuts.key(row("")), PluginShortcuts.key(PluginShortcuts.info(ctx, row(""))))
        assertEquals(PluginShortcuts.key(row("alarm")), PluginShortcuts.key(PluginShortcuts.info(ctx, row("alarm"))))
    }

    @Test fun theListIsSixtyToOneHundredTwentyAndSearchMatchesWordStarts() {
        assertTrue(PluginIcons.ALL.size in 60..120)
        assertEquals(PluginIcons.ALL.keys.toList(), PluginIconPicker.matches(""))
        assertTrue("calendar_month" in PluginIconPicker.matches("cal"))
        assertTrue("do_not_disturb_on" in PluginIconPicker.matches("do not"))
        assertFalse("calendar_month" in PluginIconPicker.matches("endar"))
        assertEquals(emptyList<String>(), PluginIconPicker.matches("zzz"))
        // Every template's icon is in the list.
        for (t in Plugins.TEMPLATES) assertTrue(t.id, t.icon.isEmpty() || PluginIcons.res(t.icon) != null)
    }

    @Test fun theListRowShowsTheIcon() {
        fake.rows = FakePluginsNative.SAMPLE.mapIndexed { i, r -> r.copy(icon = listOf("task_alt", "forum", "", "lightbulb", "code", "from_a_newer_list")[i]) }
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().visible().get()
        val icons = walk(rowTitled(a, "Add a task")).filterIsInstance<ImageView>().map { shadowOf(it.drawable).createdFromResId }
        assertTrue(icons.toString(), R.drawable.ic_pi_task_alt in icons)
        shoot(a, "plugins-list")
    }

    @Test fun theEditorPicksAnIconAndSavesIt() {
        fake.rows = FakePluginsNative.SAMPLE.take(1)
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "va_k3m9")).setup().visible().get()
        assertEquals("Icon, ${PluginIconPicker.NONE}", a.iconButton.contentDescription)
        a.iconButton.performClick(); idle()
        val dialog = ShadowDialog.getLatestDialog() as android.app.AlertDialog
        val cells = walk(dialog.window!!.decorView).filterIsInstance<ImageButton>()
        assertEquals(PluginIcons.ALL.size, cells.size)
        shootDialog(dialog, "editor-icon-picker")
        cells.first { it.contentDescription == "alarm" }.performClick(); idle()
        assertEquals("Icon, alarm", a.iconButton.contentDescription)
        saveEditor(a)
        assertEquals("alarm", fake.edits.last().getString("icon"))
    }

    private fun saveEditor(a: PluginEditorActivity) {
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Save" }.performClick(); idle()
        ShadowDialog.getLatestDialog()?.takeIf { it.isShowing }?.let { s ->
            walk(s.window!!.decorView).firstOrNull { it is android.widget.Button && it.text == "Send" }?.performClick(); idle()
        }
    }

    @Test fun anIconTheRuleRefusesIsNotSentBackUnchanged() {
        assertTrue(PluginIconPicker.valid("") && PluginIconPicker.valid("do_not_disturb_on") && PluginIconPicker.valid("x".repeat(40)))
        assertFalse(PluginIconPicker.valid("Alarm") || PluginIconPicker.valid("a-b") || PluginIconPicker.valid("x".repeat(41)))
        // Another build wrote "Alarm": an edit without touching Icon saves (no icon sent, so Rust keeps what it has).
        fake.rows = listOf(FakePluginsNative.SAMPLE[0].copy(icon = "Alarm"))
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "va_k3m9")).setup().get()
        saveEditor(a)
        assertFalse(fake.edits.last().has("icon"))
        // A valid one is sent as is.
        fake.rows = listOf(FakePluginsNative.SAMPLE[0].copy(icon = "alarm"))
        saveEditor(Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "va_k3m9")).setup().get())
        assertEquals("alarm", fake.edits.last().getString("icon"))
    }

    @Test fun thePickerScrollsToTheCurrentIcon() {
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(ctx, "blank")).setup().visible().get()
        val last = PluginIcons.ALL.keys.last()
        val d = PluginIconPicker.show(a, DevUi(a), last) {}
        val v = laidOut(d)
        idle()
        // The grid's own ScrollView (the dialog has another, for its message).
        val scroll = walk(v).filterIsInstance<ScrollView>().first { it.getChildAt(0) is android.widget.GridLayout }
        assertTrue("scrolled: ${scroll.scrollY}", scroll.scrollY > 0)
    }

    @Test fun aTemplateStartsWithItsIcon() {
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.create(ctx, "system_wake_alarm")).setup().get()
        assertEquals("Icon, alarm", a.iconButton.contentDescription)
        assertEquals(R.drawable.ic_pi_alarm, shadowOf(a.iconButton.drawable).createdFromResId)
    }

    private fun shoot(a: android.app.Activity, name: String) = UiTestKit.drawPage(a, "plugin-icons", name)

    private fun shootDialog(d: android.app.Dialog, name: String) = UiTestKit.draw(laidOut(d), "plugin-icons", name)

    /** Robolectric gives a dialog's window no size. */
    private fun laidOut(d: android.app.Dialog): View = d.window!!.decorView.apply {
        measure(View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(1500, View.MeasureSpec.AT_MOST))
        layout(0, 0, measuredWidth, measuredHeight)
    }
}
