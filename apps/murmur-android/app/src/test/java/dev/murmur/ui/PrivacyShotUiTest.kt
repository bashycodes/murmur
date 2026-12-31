package dev.murmur.ui

import android.app.Activity
import android.content.DialogInterface
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HistoryRow
import dev.murmur.data.Retention
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import dev.murmur.ui.settings.PrivacyPage
import java.io.File
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowAlertDialog

/**
 * A1/A2/A20: with speech and Read aloud on the Murmur server and cleanup and plugins on OpenRouter, every
 * screen says so. Draws Server & diagnostics and the Settings tab to
 * app/build/reports/screens/privacy/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PrivacyShotUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val dev get() = MurmurApp.of(ctx).dev
    private val out = File("build/reports/screens/privacy").apply { mkdirs() }

    @After fun reset() = dev.save(DevSettings.defaults())

    private fun mixed() = dev.save(dev.load().copy(host = "203.0.113.5", functions = mapOf(
        Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OPENROUTER, Fn.COMMANDS to Engine.OPENROUTER,
        Fn.TRANSLATE to Engine.OFF, Fn.READ_ALOUD to Engine.SERVER,
    )))

    private fun shot(a: Activity, name: String) {
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().firstOrNull { it.isShown }
        val v = scroll?.getChildAt(0) ?: a.window.decorView
        val w = scroll?.width ?: a.window.decorView.width
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), if (scroll != null) View.MeasureSpec.UNSPECIFIED else View.MeasureSpec.makeMeasureSpec(v.height, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, v.measuredWidth, v.measuredHeight)
        val bmp = Bitmap.createBitmap(v.measuredWidth, v.measuredHeight, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        (scroll?.background ?: a.window.decorView.background)?.let { it.setBounds(0, 0, bmp.width, bmp.height); it.draw(c) }
        v.draw(c)
        File(out, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test fun thePrivacyPageSaysWhatLeavesAndAsksBeforeItDeletesEveryDictation() {
        mixed()
        val history = MurmurApp.of(ctx).history
        history.add(HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "FORMATTED", "water the plants", "Water the plants.", true, 2_000), Retention.KEEP)
        val a = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.PRIVACY)).setup().visible().get()
        val t = texts(a)
        assertTrue(t.toString(), "Sent to the Murmur server: Speech to text and Read aloud\nSent to OpenRouter: AI cleanup and Commands & plugins" in t)
        fun answer(button: Int) {
            rowTitled(a, PrivacyPage.DELETE_ALL).performClick()
            ShadowAlertDialog.getLatestAlertDialog().getButton(button).performClick(); idle()
        }
        answer(DialogInterface.BUTTON_NEGATIVE)
        Thread.getAllStackTraces().keys.filter { it.name == "history-clear" }.forEach { it.join() }
        assertEquals("cancelled", 1, history.recent().size)
        answer(DialogInterface.BUTTON_POSITIVE)
        repeat(500) { if (history.recent().isNotEmpty()) Thread.sleep(10) }
        assertEquals(0, history.recent().size)
    }

    @Test fun diagnosticsHoldsTheEngineStatus() {
        mixed()
        val a = Robolectric.buildActivity(DeveloperActivity::class.java, Intent(ctx, DeveloperActivity::class.java)).setup().visible().get()
        assertTrue(texts(a).any { it.startsWith("OpenRouter · ") })
        shot(a, "server-diagnostics")
    }

    @Test fun settingsRowsSayWhatRunsWhere() {
        mixed()
        val a = UiTestKit.settingsTab()
        assertTrue(texts(a).toString(), texts(a).any { it.startsWith("Speech to text: Murmur server") })
        for ((row, place) in listOf("Speech to text" to "Murmur server", "AI cleanup" to "OpenRouter", "Read aloud" to "Murmur server"))
            assertEquals("$row, $place", UiTestKit.rowTitled(a, row).contentDescription)
        shot(a, "settings")
    }
}
