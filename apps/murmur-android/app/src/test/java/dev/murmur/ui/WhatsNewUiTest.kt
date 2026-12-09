package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.WhatsNew
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import java.io.File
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

/**
 * D181: "What's new in Murmur 2.0" opens once by itself after an upgrade (never on a fresh install),
 * marks itself seen, and About opens it again. Draws the page (light, dark) to
 * app/build/reports/screens/whats-new/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class WhatsNewUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val outDir = File("build/reports/screens/whats-new").apply { mkdirs() }

    @After fun seen() { app.settings.whatsNewPending = false }

    private fun started(a: Activity): List<Intent> = generateSequence { shadowOf(a).nextStartedActivity }.toList()

    private fun opensWhatsNew(i: Intent) =
        i.component?.className == SettingsActivity::class.java.name && i.getStringExtra("page") == Page.WHATS_NEW.name

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.WHATS_NEW)).setup().visible().get()

    @Test fun aFreshInstallNeverOpensIt() {
        assertFalse(app.settings.whatsNewPending)
        val a = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()
        assertFalse(started(a).any(::opensWhatsNew))
    }

    @Test fun afterAnUpgradeItOpensOnceAndMarksItselfSeen() {
        app.settings.whatsNewPending = true
        val main = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()
        assertTrue(started(main).any(::opensWhatsNew))
        val t = texts(launch())
        for (item in WhatsNew.Item.entries) assertTrue(item.title, item.title in t && item.body in t)
        assertTrue(WhatsNew.KEPT in t)
        assertFalse("shown: never again by itself", app.settings.whatsNewPending)
        val again = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()
        assertFalse(started(again).any(::opensWhatsNew))
    }

    @Test fun aboutOpensItAgain() {
        val hub = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx)).setup().visible().get()
        assertTrue(WhatsNew.TITLE in texts(hub))
        UiTestKit.rowTitled(hub, WhatsNew.TITLE).performClick()
        assertTrue(started(hub).any(::opensWhatsNew))
    }

    @Test fun gotItCloses() {
        val a = launch()
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Got it" }.performClick()
        assertTrue(a.isFinishing)
    }

    @Test fun drawLight() = shot(launch(), "whats-new-light")

    @Config(qualifiers = "night") @Test fun drawDark() = shot(launch(), "whats-new-dark")

    private fun shot(a: Activity, name: String) {
        val scroll = walk(a.window.decorView).filterIsInstance<ScrollView>().first()
        val col = scroll.getChildAt(0)
        col.measure(View.MeasureSpec.makeMeasureSpec(scroll.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        col.layout(0, 0, col.measuredWidth, col.measuredHeight)
        val bmp = Bitmap.createBitmap(col.measuredWidth, col.measuredHeight, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        (scroll.background ?: a.window.decorView.background)?.let { it.setBounds(0, 0, bmp.width, bmp.height); it.draw(c) }
        col.draw(c)
        assertEquals(true, bmp.width > 0)
        File(outDir, "$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
