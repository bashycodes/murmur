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
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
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
