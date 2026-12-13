package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.ResolveInfo
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.ImageButton
import android.widget.SeekBar
import dev.murmur.MurmurApp
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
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
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowToast
import java.time.Duration

/** UX A6/A7/A18: Timing & limits and Excluded apps save each change at once, with no Save button. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class SettingsAutoSaveUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun reset() { app.settings.save(Settings()) }

    private fun launch(p: Page): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, p)).setup().visible().get().also { idle() }

    private fun settledToast(): String? {
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(1_000))
        return ShadowToast.getTextOfLatestToast()
    }

    private fun noSaveButton(a: Activity) {
        assertFalse(walk(a.window.decorView).filterIsInstance<ImageButton>().any { it.contentDescription?.startsWith("Save") == true })
        assertFalse(walk(a.window.decorView).filterIsInstance<Button>().any { it.text.toString() == "Save" })
        assertFalse("Save is at the top right." in texts(a))
    }

    @Test fun timingIsASwitchASecondsSliderAndAStepper() {
        val a = launch(Page.TIMING)
        noSaveButton(a)
        assertEquals("Timing & limits", a.title.toString())
        assertTrue(walk(a.window.decorView).none { it is EditText })
        val bar = walk(a.window.decorView).filterIsInstance<SeekBar>().single { it.contentDescription == "After" }
        assertFalse("D104 fresh install: off, slider hidden", UiTestKit.visible(bar))

        rowTitled(a, "Stop by itself after silence").performClick()
        assertEquals(Settings.RECOMMENDED_ENDPOINT_SILENCE_MS, app.settings.load().endpointSilenceMs)
        assertTrue(UiTestKit.visible(bar))
        assertTrue(texts(a).toString(), "1.5 s" in texts(a))
        assertEquals(SettingsActivity.SAVED, settledToast())

        // 0.3–10 s in 0.1 s steps.
        assertEquals(97, bar.max - bar.min)
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.max, true)
        assertEquals(10_000, app.settings.load().endpointSilenceMs)
        assertTrue("10 s" in texts(a))

        rowTitled(a, "Stop by itself after silence").performClick()
        assertEquals("off = stop only on a tap", 0, app.settings.load().endpointSilenceMs)
        rowTitled(a, "Stop by itself after silence").performClick()
        assertEquals("back on at the last value", 10_000, app.settings.load().endpointSilenceMs)

        walk(a.window.decorView).filterIsInstance<Button>().single { it.text.toString() == "+" }.performClick()
        assertEquals(6, app.settings.load().capMinutes)
        assertTrue("6 min" in texts(a))
        walk(a.window.decorView).filterIsInstance<Button>().single { it.text.toString() == "−" }.performClick()
        assertEquals(5, app.settings.load().capMinutes)
    }

    @Test fun aStoredSilenceOffTheSliderIsShownRoundedAndKept() {
        app.settings.save(Settings().copy(endpointSilenceMs = 1_234, capMinutes = 20))
        val a = launch(Page.TIMING)
        assertTrue(texts(a).toString(), "1.2 s" in texts(a))
        assertTrue("20 min" in texts(a))
        assertFalse("at the top: + is off", walk(a.window.decorView).filterIsInstance<Button>().single { it.text.toString() == "+" }.isEnabled)
        assertEquals("opening the page rewrites nothing", 1_234, app.settings.load().endpointSilenceMs)
        app.settings.save(Settings().copy(endpointSilenceMs = 300))
        assertTrue("the slider reaches the range's low end", "0.3 s" in texts(launch(Page.TIMING)))
        assertEquals(300, app.settings.load().endpointSilenceMs)
    }

    private fun install(pkg: String, label: String) {
        val ai = ApplicationInfo().apply { packageName = pkg; nonLocalizedLabel = label }
        val pm = shadowOf(ctx.packageManager)
        pm.installPackage(PackageInfo().apply { packageName = pkg; applicationInfo = ai })
        val ri = ResolveInfo().apply {
            activityInfo = ActivityInfo().apply { packageName = pkg; name = "$pkg.Main"; applicationInfo = ai; nonLocalizedLabel = label }
            nonLocalizedLabel = label
        }
        pm.addResolveInfoForIntent(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), ri)
    }

    private fun settle(ready: () -> Boolean) {
        repeat(500) { idle(); if (ready()) return; Thread.sleep(10) }
        idle()
    }

    private fun checkbox(row: View) = walk(row).filterIsInstance<CheckBox>().single()

    @Test fun excludedAppsIsAListOfInstalledAppsWithCheckboxes() {
        install("com.example.notes", "Notes")
        install("com.example.camera", "Camera")
        // Saved as package names by the old text page; one is not on this phone.
        app.settings.save(Settings().copy(userDenylist = setOf("com.example.camera", "com.example.gone")))
        val a = launch(Page.APPS)
        settle { "Notes" in texts(a) }
        noSaveButton(a)
        assertTrue("built-in list shown read-only", "Banking and payment apps" in texts(a))
        assertTrue(walk(a.window.decorView).none { it is EditText && it.contentDescription != "Search apps" })

        val gone = rowTitled(a, "com.example.gone")
        assertTrue("a saved app not installed can still be unchecked", checkbox(gone).isChecked)
        assertTrue(checkbox(rowTitled(a, "Camera")).isChecked)
        assertFalse(checkbox(rowTitled(a, "Notes")).isChecked)
        assertEquals(CheckBox::class.java.name, rowTitled(a, "Notes").createAccessibilityNodeInfo().className)

        rowTitled(a, "Notes").performClick()
        gone.performClick()
        assertEquals(setOf("com.example.camera", "com.example.notes"), app.settings.load().userDenylist)
        assertEquals(SettingsActivity.SAVED, settledToast())

        walk(a.window.decorView).filterIsInstance<EditText>().single { it.contentDescription == "Search apps" }.setText("cam")
        idle()
        assertTrue("Camera" in texts(a))
        assertFalse("Notes" in texts(a))
        UiTestKit.assertTouchTargets(a, "excluded apps")
    }
}
