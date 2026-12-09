package dev.murmur.ui

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.bubble.ModeWheel
import dev.murmur.bubble.ModeWheelView
import dev.murmur.bubble.BubblePositioner
import dev.murmur.bubble.WheelContent
import dev.murmur.bubble.WheelItem
import dev.murmur.bubble.WheelSession
import dev.murmur.data.Carousel
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Plugins
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsStore
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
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
import org.robolectric.shadows.ShadowAlertDialog
import java.io.File

/**
 * D168: Settings → Carousel lists every item the wheel can show (the plugins that are on included) with a
 * switch each, ↑ / ↓ under "Change order" (the wheel always uses that order), Translate into on the Translate row,
 * and the bubble's look in one card. Draws the page (light, dark) and a wheel in a custom order to
 * app/build/reports/screens/carousel/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class CarouselUiTest {
    private val fake = FakePluginsNative(FakePluginsNative.SAMPLE)
    private val before = Plugins.native.also { Plugins.native = fake }
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val outDir = File("build/reports/screens/carousel").apply { mkdirs() }

    @After fun restore() {
        Plugins.native = before
        app.settings.save(app.settings.load().copy(carousel = Carousel(), translateTo = ""))
    }

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.BUBBLE)).setup().visible().get()

    private fun shot(a: Activity, name: String) {
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        val col = scroll.getChildAt(0)
        col.measure(View.MeasureSpec.makeMeasureSpec(scroll.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        col.layout(0, 0, col.measuredWidth, col.measuredHeight)
        val bmp = Bitmap.createBitmap(col.measuredWidth, col.measuredHeight, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        (scroll.background ?: a.window.decorView.background)?.let { it.setBounds(0, 0, bmp.width, bmp.height); it.draw(c) }
        col.draw(c)
        File(outDir, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test fun listsEveryItemThePluginsThatAreOnAndNoOldToggles() {
        val t = texts(launch())
        for (want in listOf("ON THE CAROUSEL", "Read aloud", "Command Mode", "Translate", "Translate into", "Copy last", "Auto", "Add a task", "Ask my notes", "Home lights",
            "BUBBLE", "Everywhere", "Bubble size", "Shrink to a dot", "Shake to restore", "Live preview")) assertTrue(want, want in t)
        // Off ("Reply politely", "Meeting digest") or not runnable here ("Start coding agent"): not listed.
        for (gone in listOf("Reply politely", "Meeting digest", "Start coding agent", "Translate button", "When text is selected", "Most used first", "In this order")) assertFalse(gone, gone in t)
        assertTrue("Copy last starts hidden", !rowTitled(launch(), "Copy last").createAccessibilityNodeInfo().isChecked)
    }

    @Test fun aSwitchHidesAnItemAndThePluginStaysOn() {
        val a = launch()
        rowTitled(a, "Ask my notes").performClick(); idle()
        assertFalse(app.settings.load().carousel.shows(Carousel.plugin("va_abcd")))
        assertTrue("persisted", Carousel.plugin("va_abcd") in SettingsStore(ctx).load().carousel.hidden)
        assertTrue("the plugin itself is untouched (still on)", fake.edits.isEmpty())
        rowTitled(a, "Ask my notes").performClick(); idle()
        assertTrue(app.settings.load().carousel.shows(Carousel.plugin("va_abcd")))
    }

    @Test fun changeOrderMovesItemsAndTheOrderIsSaved() {
        val a = launch()
        rowTitled(a, "Change order").performClick(); idle()
        val down = walk(a.window.decorView).first { it.contentDescription == "Move Read aloud down" }
        down.performClick(); idle()
        assertEquals(Carousel.COMMAND, app.settings.load().carousel.keys(listOf("va_k3m9", "va_abcd", "va_q1w2")).first())
        walk(a.window.decorView).first { it.contentDescription == "Move Home lights up" }.performClick(); idle()
        rowTitled(a, "Done").performClick(); idle()
        val c = SettingsStore(ctx).load().carousel
        assertEquals(
            listOf(Carousel.COMMAND, Carousel.READ_ALOUD, Carousel.TRANSLATE, Carousel.COPY_LAST, Carousel.plugin("va_k3m9"), Carousel.plugin("va_q1w2"), Carousel.plugin("va_abcd"), Carousel.AUTO),
            c.keys(listOf("va_k3m9", "va_abcd", "va_q1w2")),
        )
    }

    @Test fun translateIntoIsOnTheTranslateRow() {
        val a = launch()
        rowTitled(a, "Translate into").performClick(); idle()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        d.listView.performItemClick(d.listView, 2, 2); idle()
        assertEquals("he", app.settings.load().translateTo)
        assertTrue("Hebrew" in texts(a))
    }

    @Test fun anOlderInstallKeepsItsWheel() {
        val sp = ctx.getSharedPreferences("murmur_settings", android.content.Context.MODE_PRIVATE)
        sp.edit().remove("carousel_hidden").putString("command_button", "off").putBoolean("translate_button", false).commit()
        app.dev.countPluginRun("va_q1w2"); app.dev.countPluginRun("va_q1w2"); app.dev.countPluginRun("va_abcd")
        val c = SettingsStore(ctx).load().carousel
        assertEquals(setOf(Carousel.COPY_LAST, Carousel.COMMAND, Carousel.TRANSLATE), c.hidden)
        assertEquals(
            "today's most-used order, frozen",
            listOf(Carousel.READ_ALOUD, Carousel.COMMAND, Carousel.TRANSLATE, Carousel.COPY_LAST, Carousel.plugin("va_q1w2"), Carousel.plugin("va_abcd"), Carousel.plugin("va_k3m9"), Carousel.AUTO),
            c.keys(listOf("va_k3m9", "va_abcd", "va_q1w2")),
        )
        assertFalse("stored on that first load: the old keys are gone", sp.contains("command_button") || sp.contains("translate_button"))
        // Later starts never reorder it, even if Settings is never opened.
        repeat(5) { app.dev.countPluginRun("va_k3m9") }
        assertEquals(c, SettingsStore(ctx).load().carousel)
    }

    @Test fun drawThePageLight() = shot(launch(), "settings-carousel-light")

    @Config(qualifiers = "night") @Test fun drawThePageDarkAndReordering() {
        val a = launch()
        shot(a, "settings-carousel-dark")
        rowTitled(a, "Change order").performClick(); idle()
        shot(a, "settings-carousel-dark-reordering")
    }

    @Test fun drawTheWheelInACustomOrder() {
        val ps = FakePluginsNative.SAMPLE.filter { it.offered }.map { WheelItem.Plugin(it.id, it.name, it.sink, Plugins.does(it)) }
        val items = Carousel(order = listOf(Carousel.plugin("va_q1w2"), Carousel.TRANSLATE, Carousel.plugin("va_k3m9"), Carousel.COMMAND))
            .wheel(ps.map { it.id })
            .mapNotNull { k -> ps.firstOrNull { Carousel.plugin(it.id) == k } ?: mapOf(Carousel.COMMAND to WheelItem.Command, Carousel.TRANSLATE to WheelItem.Translate)[k] }
        val content = WheelContent(items)
        assertEquals(listOf("Home lights", "Translate", "Add a task", "Command Mode", "Ask my notes"), ModeWheel.page(content, 0).map { it.label })
        val m = ctx.resources.displayMetrics
        val d = m.density
        val bmp = Bitmap.createBitmap(m.widthPixels, m.heightPixels, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(android.graphics.Color.parseColor("#1a1a1a"))
        val cx = m.widthPixels - 44 * d; val cy = 520 * d
        val area = ModeWheel.Area(0f, 24 * d, m.widthPixels.toFloat(), m.heightPixels.toFloat())
        val s = WheelSession(content, d) { n -> ModeWheel.layout(n, cx, cy, BubblePositioner.Side.RIGHT, area, d) }
        s.layout.slices[1].let { s.move(it.x, it.y, 0) }
        val v = ModeWheelView(ctx)
        v.area = area; v.session = s
        v.measure(View.MeasureSpec.makeMeasureSpec(m.widthPixels, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(m.heightPixels, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, m.widthPixels, m.heightPixels)
        v.draw(c)
        c.drawCircle(cx, cy, 22 * d, android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply { color = android.graphics.Color.parseColor("#f4f1ea") })
        File(outDir, "wheel-custom-order.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
