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
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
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

/** UX A6/A18: Excluded apps saves each change at once, with no Save button. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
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
        repeat(1000) { idle(); if (ready()) return; Thread.sleep(10) }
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
        assertTrue("the built-in list is named", dev.murmur.ui.settings.HiddenAppsPage.INTRO in texts(a))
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
