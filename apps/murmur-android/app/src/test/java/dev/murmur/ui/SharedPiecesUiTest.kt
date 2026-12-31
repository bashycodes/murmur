package dev.murmur.ui

import android.app.Activity
import android.app.Dialog
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.policy.AppCategorizer.Category
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowAlertDialog
import org.robolectric.shadows.ShadowBuild
import org.robolectric.util.ReflectionHelpers
import java.io.File

/** The dialogs and rows several pages share. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class SharedPiecesUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private var scale = 2f
    private val a: Activity by lazy {
        RuntimeEnvironment.setFontScale(scale)
        Robolectric.buildActivity(NotesActivity::class.java).setup().visible().get()
    }
    private val ui by lazy { DevUi(a) }

    @After fun reset() { RuntimeEnvironment.setFontScale(1f); ShadowBuild.setManufacturer("robolectric") }

    private fun dialog(): Dialog? { idle(); return ShadowAlertDialog.getLatestAlertDialog()?.takeIf { it.isShowing } }
    private fun texts(d: Dialog) = walk(d.window!!.decorView).filterIsInstance<TextView>().filter { UiTestKit.visible(it) && it.text.isNotEmpty() }.map { it.text.toString() }
    private fun row(d: Dialog, title: String): View =
        walk(d.window!!.decorView).last { v -> v.isClickable && v is LinearLayout && walk(v).any { it is TextView && it.text.toString() == title } }
    private fun tap(d: Dialog, title: String) { row(d, title).performClick(); idle() }
    private fun read(v: View) = v.createAccessibilityNodeInfo().text.toString()

    private fun tallEnough(d: Dialog) = walk(d.window!!.decorView).filter { it.isClickable && UiTestKit.visible(it) }.forEach {
        assertTrue("${(it as? TextView)?.text ?: it}", maxOf(it.height, it.minimumHeight) >= a.dp(48))
    }

    @Test fun aChoiceIsPickedOnceAndCloses() {
        val picked = ArrayList<String>()
        fun open() = ui.choose("Size", listOf(DevUi.Choice("s", "Small", "Fits a pocket"), DevUi.Choice("l", "Large")), "s") { picked += it }
        open()
        assertEquals("Small. Fits a pocket", read(row(dialog()!!, "Small")))
        tallEnough(dialog()!!)
        tap(dialog()!!, "Small")
        assertNull("the same one only closes", dialog())
        open(); tap(dialog()!!, "Large")
        assertNull(dialog())
        assertEquals(listOf("l"), picked)
    }

    /** Android's own actions have small numbers, as generated view ids do: a double tap must never run "Delete". */
    @Test fun aRowsTalkBackActionsAreNoneOfAndroids() {
        ReflectionHelpers.getStaticField<java.util.concurrent.atomic.AtomicInteger>(View::class.java, "sNextGeneratedId").set(View.generateViewId().coerceAtMost(14))
        val ran = ArrayList<String>()
        val actions = listOf("Copy", "Share", "Pin", "Delete").map { n -> n to { ran += n; Unit } }
        val row = LinearLayout(a).run { with(ui) { listRow("Title", "meta", actions = actions) { ran += "tap" } } }.view
        val node = row.createAccessibilityNodeInfo()
        row.performAccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK, null)
        assertEquals(listOf("tap"), ran)
        for ((name, _) in actions) row.performAccessibilityAction(node.actionList.first { it.label == name }.id, null)
        assertEquals(listOf("tap", "Copy", "Share", "Pin", "Delete"), ran)
    }

    @Test fun anActionLineHasItsButtons() {
        var undone = 0
        val v = LinearLayout(a).run { with(ui) { actionLine("Speech now runs on this phone.", "Undo" to { undone++ }) } }
        val b = walk(v).filterIsInstance<Button>().single()
        b.performClick()
        assertEquals("Undo" to 1, b.text.toString() to undone)
        assertTrue(b.minimumHeight >= a.dp(48))
    }

    @Test fun messagesStaySixSecondsOrAsLongAsThePhoneSays() {
        assertEquals(6_000, messageMs(ctx))
        val am = ctx.getSystemService(android.view.accessibility.AccessibilityManager::class.java)
        fun phone(ms: Int) = ReflectionHelpers.setField(am, "mInteractiveUiTimeout", ms)
        try { phone(30_000); assertEquals(30_000, messageMs(ctx)) } finally { phone(0) }
    }

    /** Turning the switch off leaves the files for up to 72 h. */
    @Test fun debugAudioIsKeptWhileAFileIsLeft() {
        app.debugAudio.clear()
        app.dev.keepDebugAudio = false
        assertFalse(app.debugAudioKept())
        app.debugAudio.save(System.currentTimeMillis(), ShortArray(160))
        assertTrue(app.debugAudioKept())
        assertTrue(SetupEntry.state(ctx).audio.contains("debug audio"))
        app.debugAudio.clear()
        app.dev.keepDebugAudio = true
        assertTrue("the next dictation will be", app.debugAudioKept())
        app.dev.keepDebugAudio = false
    }

    // ---- a narrow phone, at the normal and the largest font ----

    /** [build]s a page on a 360 dp phone at [font], laid out. */
    private fun page(font: Float, build: LinearLayout.(DevUi) -> Unit): LinearLayout {
        RuntimeEnvironment.setQualifiers("w360dp-h640dp-xxhdpi")
        RuntimeEnvironment.setFontScale(font)
        val a = Robolectric.buildActivity(Activity::class.java).setup().visible().get()
        val ui = DevUi(a)
        // The bars give the page its side margins.
        return ui.screen { build(ui) }.also { UiTestKit.bars(a) }
    }

    /** Nothing cut, and no line that ends inside a word. */
    private fun whole(v: TextView) {
        val l = v.layout
        assertEquals("${v.text} is cut", 0, (0 until l.lineCount).sumOf { l.getEllipsisCount(it) })
        for (i in 0 until l.lineCount - 1) assertTrue("${v.text} breaks inside a word", v.text[l.getLineEnd(i) - 1] == ' ')
    }

    @Test fun aLongPageTitleTakesTwoLinesAndTheButtonsStay() {
        for (font in listOf(1f, 2f)) for (title in listOf("Bubble", "Hold the bubble", "Privacy & backup", "Set up with my organization", "Call recordings", "Today 12:36 PM · Calendar")) {
            lateinit var bar: DevUi.TopBar
            page(font) { ui -> with(ui) { bar = topBar(title, DevUi.TopNav.BACK, {}, listOf(DevUi.TopAction(dev.murmur.R.drawable.ic_lw_delete, "Delete") {})) } }
            whole(bar.title)
            assertTrue(title, bar.title.lineCount <= 2 && bar.title.height <= bar.view.height)
            assertTrue("$title is smaller than at the normal font", bar.title.textSize >= TypeScale.PAGE_TITLE * 3)
            assertEquals("$title: back", 8 * 3, bar.nav!!.top)
            assertEquals("$title: delete", 8 * 3, bar.actions.single().run { top + (parent as View).top })
        }
    }

    /** Where a row's value, badge or buttons are: beside its name, or under it. */
    private fun under(name: View, end: View): Boolean {
        fun top(v: View) = IntArray(2).also(v::getLocationInWindow)[1]
        return top(end) >= top(name) + name.height
    }

    @Test fun aValueStandsUnderItsNameWhereItDoesNotFitBesideIt() {
        for (font in listOf(1f, 2f)) {
            lateinit var value: DevUi.ValueRow
            lateinit var short: DevUi.ValueRow
            lateinit var state: DevUi.StateRow
            lateinit var model: DevUi.ListRow
            lateinit var steps: View
            lateinit var plain: DevUi.StateRow
            page(font) { ui -> with(ui) { card {
                value = valueRow(dev.murmur.R.drawable.ic_set_style, "Speech to text", "Murmur server") {}
                short = valueRow(null, "Theme", "Dark") {}
                state = stateRow(null, "Hebrew speech model", "", "Not done", Tone.NEUTRAL)
                plain = stateRow(null, "A model for English and Hebrew", "", "", Tone.NEUTRAL)
                model = listRow("Small model", "661 MB · English and Hebrew", badge = "Recommended") {}
                steps = stepperRow("Longest dictation", 1, 20, 12, { "$it min" }) {}
            } } }
            fun text(v: View, t: String) = walk(v).filterIsInstance<TextView>().single { it.text.toString() == t }
            for ((name, end) in listOf(
                text(value.view, "Speech to text") to value.value, state.title to state.state, model.meta to model.badge, text(steps, "Longest dictation") to text(steps, "−"),
            )) { whole(name); assertEquals("${name.text}, font $font", font > 1f, under(name, end)) }
            whole(value.value)
            assertFalse("no state, no empty line", under(plain.title, plain.state))
            assertFalse("both fit", under(text(short.view, "Theme"), short.value))
            val number = text(steps, "12 min")
            assertTrue("room around the number", number.width - number.layout.getLineWidth(0) >= 8 * 3)
        }
    }

    @Test fun insightsDayLabelsDoNotTouch() {
        val days = (17..23).map { dev.murmur.data.Insights.DayWords("2026-12-$it", 1_000L * it) }
        for (font in listOf(1f, 2f)) {
            lateinit var chart: InsightsChartView
            page(font) { ui -> chart = InsightsChartView(context, ui.p, days); addView(chart, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 480)) }
            val slot = (chart.width - 2 * 16 * 3f) / days.size
            for (t in dev.murmur.data.InsightsPage.chartLabels(days) + "23,000") assertTrue("$t, font $font", chart.text.measureText(t) < slot)
            assertTrue(chart.text.textSize >= 12 * 3)
        }
        assertEquals("Dec 23, 2026", dev.murmur.data.InsightsPage.date("2026-12-23"))
    }

    // ---- Style in an app ----

    @Test fun anAppsStyleIsSavedByOnePick() {
        app.settings.save(app.settings.load().copy(appBuckets = emptyMap()))
        var saved = 0
        fun open(): Dialog { AppStyleDialog.show(a, ui, "com.Slack", "Slack") { saved++ }; return dialog()!! }
        fun buckets() = app.settings.load().appBuckets
        val t = texts(open())
        for (want in listOf("Style in Slack", "Personal", "Work", "Email", "Other", "Code", "Commands and code names", "Cancel")) assertTrue("$want in $t", want in t)
        tallEnough(dialog()!!)
        assertTrue(read(row(dialog()!!, "Email")), read(row(dialog()!!, "Email")).startsWith("Email. "))
        tap(dialog()!!, "Email")
        assertNull(dialog())
        assertEquals(mapOf("com.Slack" to Category.EMAIL) to 1, buckets() to saved)
        open(); tap(dialog()!!, "Email")
        assertEquals("the same one", 1, saved)
        // Slack is a work app: back to the built-in list.
        open(); tap(dialog()!!, "Work")
        assertEquals(emptyMap<String, Category>() to 2, buckets() to saved)
    }

    // ---- Keep Murmur running ----

    @Test fun keepRunningAsksAndroidAndHasTheMakersSteps() {
        ShadowBuild.setManufacturer("samsung")
        assertTrue(SetupEntry.hasMakerSteps() && SetupEntry.keepRunningNeeded(ctx))
        SetupEntry.keepRunning(a, ui)
        val d = dialog()!!
        val t = texts(d)
        assertTrue("$t", "Keep Murmur running" in t && t.any { "Never sleeping apps" in it })
        tallEnough(d)
        assertEquals(listOf("Allow in the background", "Open phone settings", "Close"), walk(d.window!!.decorView).filterIsInstance<Button>().filter { UiTestKit.visible(it) && it.text.isNotEmpty() }.map { it.text.toString() })
        walk(d.window!!.decorView).filterIsInstance<Button>().first { it.text == "Allow in the background" }.performClick(); idle()
        assertEquals(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, shadowOf(a).nextStartedActivity.action)
        assertNull(dialog())
    }

    @Test fun withoutARestrictionOrMakerStepsOnlyThePhonesSettingsAreLeft() {
        shadowOf(ctx.getSystemService(android.os.PowerManager::class.java)).setIgnoringBatteryOptimizations(ctx.packageName, true)
        assertFalse(SetupEntry.hasMakerSteps() || SetupEntry.keepRunningNeeded(ctx))
        assertTrue(SetupEntry.state(ctx).batteryExempt)
        SetupEntry.keepRunning(a, ui)
        walk(dialog()!!.window!!.decorView).filterIsInstance<Button>().first { it.text == "Open phone settings" }.performClick(); idle()
        assertEquals(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, shadowOf(a).nextStartedActivity.action)
    }

    // ---- pictures (build/reports/shared-pieces) ----

    private fun draw(name: String) {
        val v = dialog()!!.window!!.decorView
        val bmp = Bitmap.createBitmap(v.width, v.height, Bitmap.Config.ARGB_8888)
        v.draw(Canvas(bmp))
        val f = File("build/reports/shared-pieces/$name.png").also { it.parentFile!!.mkdirs() }
        f.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 90, it) }
        ShadowAlertDialog.getLatestAlertDialog().dismiss(); idle()
    }

    private fun drawAll(theme: String) {
        ShadowBuild.setManufacturer("xiaomi")
        AppStyleDialog.show(a, ui, "com.Slack", "Slack") {}; draw("app-style-$theme")
        SetupEntry.keepRunning(a, ui); draw("keep-running-$theme")
    }

    @Test fun drawLight() { scale = 1f; drawAll("light") }
    @Test fun drawLightLargest() = drawAll("light-largest")
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDark() { scale = 1f; drawAll("dark") }
}
