package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import java.io.File
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * A1/A2/A20: with speech and Read aloud on the Murmur server and cleanup and plugins on OpenRouter, every
 * screen says so. Draws Permissions, Server & diagnostics, the Settings home and the drawer to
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

    /** [drawer]: the drawer's column, the last scroll view, not the page under it. */
    private fun shot(a: Activity, name: String, drawer: Boolean = false) {
        val shown = walk(a.window.decorView).filterIsInstance<ScrollView>().filter { it.isShown }
        val scroll = if (drawer) shown.lastOrNull() else shown.firstOrNull()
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

    @Test fun permissionsSaysWhereAudioGoesAndWhatLeaves() {
        mixed()
        val a = Robolectric.buildActivity(PermissionsActivity::class.java).setup().visible().get()
        val t = texts(a)
        assertTrue(t.toString(), t.any { it.startsWith("Audio is turned into text on the Murmur server") })
        assertTrue(t.toString(), "Sent to the Murmur server: Speech to text and Read aloud\nSent to OpenRouter: AI cleanup and Commands & plugins" in t)
        shot(a, "permissions")
    }

    @Test fun diagnosticsHoldsTheEngineStatus() {
        mixed()
        val a = Robolectric.buildActivity(DeveloperActivity::class.java, Intent(ctx, DeveloperActivity::class.java)).setup().visible().get()
        assertTrue(texts(a).any { it.startsWith("OpenRouter · ") })
        shot(a, "server-diagnostics")
    }

    @Test fun settingsRowsSayWhatUsesTheServer() {
        mixed()
        val a = Robolectric.buildActivity(SettingsActivity::class.java).setup().visible().get()
        assertTrue(texts(a).toString(), texts(a).any { it.startsWith("Murmur server: Used by Speech to text and Read aloud") })
        shot(a, "settings")
    }

    @Test fun drawerEngineCardFollowsFunctions() {
        mixed()
        val a = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get().also { idle() }
        walk(a.window.decorView).first { it.contentDescription == "Open menu" }.performClick()
        repeat(100) { idle(); if ("–" !in texts(a)) return@repeat; Thread.sleep(10) }
        assertTrue(texts(a).toString(), texts(a).any { it.startsWith("OpenRouter · ") })
        shot(a, "drawer", drawer = true)
    }
}
