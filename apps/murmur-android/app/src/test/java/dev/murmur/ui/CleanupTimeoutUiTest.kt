package dev.murmur.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.widget.ScrollView
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.bubble.BubbleOverlay
import dev.murmur.bubble.BubblePositioner
import dev.murmur.bubble.BubbleUi
import dev.murmur.bubble.BubbleView
import dev.murmur.bubble.PreviewContent
import dev.murmur.data.DevSettings
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.session.DictationHint
import dev.murmur.session.DictationState
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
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
import org.robolectric.shadows.ShadowLooper
import java.io.File

/**
 * Functions › AI cleanup › Give up after (Windows' choices) and the one-time timeout hint by the bubble.
 * Draws both to app/build/reports/screens/cleanup-timeout/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class CleanupTimeoutUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val outDir = File("build/reports/screens/cleanup-timeout").apply { mkdirs() }

    @After fun reset() {
        app.dev.save(DevSettings.defaults())
        app.settings.save(app.settings.load().copy(llmTimeoutMs = Settings.ANDROID_LLM_TIMEOUT_MS))
    }

    @Test fun pickingATimeSavesItForEveryEngine() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(ctx, dev.murmur.data.Functions.Fn.CLEANUP)).setup().visible().get()
        val t = texts(a)
        assertTrue("GIVE UP AFTER" in t)
        assertTrue(Settings.GIVE_UP_AFTER_MS.all { "${dev.murmur.data.LlmOutcome.seconds(it)} seconds" in t })
        // The section on screen, as the owner sees it (before the pick: the radio's check animation doesn't run here).
        val row = rowTitled(a, "8 seconds")
        val scroll = generateSequence(row.parent as View?) { it.parent as? View }.filterIsInstance<ScrollView>().first()
        val loc = IntArray(2).also { row.getLocationInWindow(it) }
        scroll.scrollTo(0, (scroll.scrollY + loc[1] - a.resources.displayMetrics.heightPixels / 2).coerceAtLeast(0)); idle()
        val root = a.window.decorView
        val bmp = Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888)
        root.draw(Canvas(bmp))
        File(outDir, "android-give-up-after.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        rowTitled(a, "8 seconds").performClick(); idle()
        assertEquals(8_000L, app.settings.load().llmTimeoutMs)
        val cloud = app.dev.load().cloud
        assertEquals(8_000L, cloud.cleanup.timeoutMs)
        assertEquals(8_000L, cloud.customCleanup.timeoutMs)
    }

    @Test fun theHintIsShownOnceAcrossARestart() {
        assertTrue(dev.murmur.data.DevStore(ctx).takeCleanupTimeoutHint())
        // A new store over the same saved prefs, as after the app restarts.
        assertFalse(dev.murmur.data.DevStore(ctx).takeCleanupTimeoutHint())
    }

    @Test fun theCloudPagesTimeLimitOpensGiveUpAfter() {
        val a = Robolectric.buildActivity(EnginesActivity::class.java, EnginesActivity.intent(ctx, dev.murmur.data.Functions.Engine.OPENROUTER)).setup().visible().get()
        assertTrue(texts(a).any { it.endsWith("set in AI cleanup › Give up after") })
        rowTitled(a, "Time limit").performClick(); idle()
        val next = org.robolectric.Shadows.shadowOf(a).nextStartedActivity
        assertEquals(SettingsActivity::class.java.name, next.component!!.className)
        assertEquals(dev.murmur.data.Functions.Fn.CLEANUP, FunctionsPage.fnOf(next))
    }

    @Test fun theHintLineByTheBubble() {
        val line = PreviewContent.line(DictationState.Ready, null, DictationHint.CleanupTimedOut, enabled = false)!!
        assertEquals(PreviewContent.CLEANUP_TIMED_OUT, line.text)
        val listener = object : BubbleView.Listener {
            override fun onTap(button: dev.murmur.bubble.BubbleButton) = Unit
            override fun onDragStart() = Unit
            override fun onDragBy(dx: Float, dy: Float) = Unit
            override fun onDragEnd() = Unit
        }
        val store = object : BubblePositioner.Store {
            override fun load(): BubblePositioner.Saved? = null
            override fun save(s: BubblePositioner.Saved) = Unit
        }
        val host = object : BubbleOverlay.WheelHost {
            override fun wheelContent(): dev.murmur.bubble.WheelContent? = null
            override fun onWheelOpen() = false
            override fun onWheelEmpty(notice: Boolean) = Unit
            override fun onWheelTick() = Unit
            override fun onWheelPick(item: dev.murmur.bubble.WheelItem, selection: dev.murmur.command.SelectionRead.Selection?) = Unit
        }
        val overlay = BubbleOverlay(ctx, store, listener, { false }, { _, _ -> }, host)
        overlay.attach()
        overlay.render(BubbleUi(DictationState.Ready))
        overlay.renderPreview(line)
        ShadowLooper.idleMainLooper()
        // The overlay's own preview line (its window is private).
        val preview = BubbleOverlay::class.java.getDeclaredField("preview").apply { isAccessible = true }.get(overlay)
        val hint = preview.javaClass.getDeclaredField("text").apply { isAccessible = true }.get(preview) as TextView
        assertEquals(PreviewContent.CLEANUP_TIMED_OUT, hint.text.toString())
        // Drawn on a plain light app, the bubble on the right with the hint beside it.
        val m = ctx.resources.displayMetrics
        val d = m.density
        val w = m.widthPixels; val h = (360 * d).toInt()
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(Color.parseColor("#e8e6e1"))
        val bubble = BubbleView(ctx, listener)
        bubble.update(BubbleUi(DictationState.Ready))
        bubble.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED)
        bubble.layout(0, 0, bubble.measuredWidth, bubble.measuredHeight)
        val bx = w - 20 * d - bubble.measuredWidth; val by = 200 * d
        c.save(); c.translate(bx, by); bubble.draw(c); c.restore()
        hint.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.AT_MOST), View.MeasureSpec.UNSPECIFIED)
        hint.layout(0, 0, hint.measuredWidth, hint.measuredHeight)
        c.save(); c.translate(bx - 12 * d - hint.measuredWidth, by + bubble.measuredHeight / 2f - hint.measuredHeight / 2f); hint.draw(c); c.restore()
        File(outDir, "android-timeout-hint.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
