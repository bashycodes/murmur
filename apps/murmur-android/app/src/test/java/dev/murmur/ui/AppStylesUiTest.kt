package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.ResolveInfo
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsStore
import dev.murmur.policy.AppCategorizer.Category
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog

/** Settings › Style, its apps: a row per moved app, the "Another app" picker, the dialog of both, and what is stored. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class AppStylesUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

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

    @Before fun apps() {
        install("com.google.android.gm", "Gmail")
        install("com.Slack", "Slack")
    }

    @After fun reset() { app.settings.save(app.settings.load().copy(appBuckets = emptyMap())) }

    private fun launch(): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.STYLE)).setup().visible().get().also { idle() }

    /** The page loads the launchable apps on a thread and posts back (an open picker refills): wait for [ready]. */
    private fun settle(ready: () -> Boolean) {
        repeat(1000) { idle(); if (ready()) return; Thread.sleep(10) }
        idle()
    }

    private fun dialogTexts(d: android.app.Dialog) = walk(d.window!!.decorView).filterIsInstance<android.widget.TextView>().map { it.text.toString() }

    private fun openPicker(a: Activity): android.app.AlertDialog {
        UiTestKit.rowTitled(a, AppStylesPage.ANOTHER).performClick()
        idle()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        settle { "Gmail" in dialogTexts(d) }
        return d
    }

    private fun pick(group: String) {
        val d = ShadowAlertDialog.getLatestAlertDialog()
        walk(d.window!!.decorView).single { it.isClickable && it.createAccessibilityNodeInfo().text?.startsWith("$group. ") == true }.performClick()
        idle()
        assertTrue(!d.isShowing)
    }

    private fun stored() = ctx.getSharedPreferences("murmur_settings", Context.MODE_PRIVATE).getString("app_buckets", null)

    @Test fun movedAppsAreRowsAndTheBuiltInGroupRemovesTheOverride() {
        // As the old text page stored them: one `package = bucket` line each.
        ctx.getSharedPreferences("murmur_settings", Context.MODE_PRIVATE).edit()
            .putString("app_buckets", "com.gone.app = work\ncom.google.android.gm = personal").commit()
        val a = launch()
        assertEquals("not installed: its package", "com.gone.app, Work", UiTestKit.rowTitled(a, "com.gone.app").contentDescription)
        assertEquals("Gmail, Personal", UiTestKit.rowTitled(a, "Gmail").contentDescription)
        UiTestKit.assertTouchTargets(a, "moved apps")

        UiTestKit.rowTitled(a, "Gmail").performClick(); idle()
        // The group first, the style it has now under it.
        val t = dialogTexts(ShadowAlertDialog.getLatestAlertDialog())
        assertEquals(
            listOf("Style in Gmail", "Personal", "Casual", "Work", "Casual", "Email", "Formal", "Code", "Commands and code names", "Other", "Formal"),
            t.filter { it.isNotEmpty() && it != "Cancel" },
        )
        pick("Work")
        assertEquals("Gmail, Work", UiTestKit.rowTitled(a, "Gmail").contentDescription)
        assertEquals("com.gone.app = work\ncom.google.android.gm = work", stored())

        // Email is Gmail's own group: no entry, no row.
        UiTestKit.rowTitled(a, "Gmail").performClick(); idle()
        pick("Email")
        assertTrue("Gmail" !in texts(a))
        assertEquals("com.gone.app = work", stored())
        UiTestKit.rowTitled(a, "com.gone.app").performClick(); idle()
        pick("Other")
        assertEquals(emptyMap<String, Category>(), app.settings.load().appBuckets)
    }

    @Test fun anotherAppIsPickedFromTheInstalledListWithoutTypingAPackage() {
        val a = launch()
        val picker = openPicker(a)
        val rows = walk(picker.window!!.decorView)
        val gmailRow = rows.first { v -> v.isClickable && v is android.view.ViewGroup && walk(v).any { it is android.widget.TextView && it.text.toString() == "Gmail" } }
        assertTrue(walk(gmailRow).any { it is android.widget.TextView && it.text.toString() == "Built-in: Email" })
        gmailRow.performClick()
        idle()
        assertTrue("Style in Gmail" in dialogTexts(ShadowAlertDialog.getLatestAlertDialog()))
        pick("Work")
        assertEquals(mapOf("com.google.android.gm" to Category.WORK), SettingsStore(a).load().appBuckets)
        assertTrue("Gmail" in texts(a))
    }

    /** Older versions stored a group even when it was the built-in one. */
    @Test fun anAppStoredInItsOwnGroupIsNotMovedAndCanBePicked() {
        app.settings.save(app.settings.load().copy(appBuckets = mapOf("com.google.android.gm" to Category.EMAIL)))
        val a = launch()
        assertTrue("Gmail" !in texts(a))
        assertTrue("Gmail" in dialogTexts(openPicker(a)))
        assertEquals("looking changes nothing", mapOf("com.google.android.gm" to Category.EMAIL), app.settings.load().appBuckets)
    }

    @Test fun pickerPutsRecentlyDictatedAppsFirstAndSearches() {
        app.history.add(
            dev.murmur.data.HistoryRow(0, System.currentTimeMillis(), "com.Slack", "RAW_TRANSCRIPT", "hi", "hi", true, 1_000),
            dev.murmur.data.Retention.KEEP,
        )
        try {
            val a = launch()
            val d = openPicker(a)
            val labels = dialogTexts(d)
                .filter { it in setOf("RECENTLY DICTATED INTO", "ALL APPS", "Slack", "Gmail") }
            assertEquals(listOf("RECENTLY DICTATED INTO", "Slack", "ALL APPS", "Gmail"), labels)
            walk(d.window!!.decorView).filterIsInstance<android.widget.EditText>().single().setText("gma")
            idle()
            val shown = dialogTexts(d)
            assertTrue("Gmail" in shown)
            assertTrue("Slack" !in shown)
        } finally {
            app.history.clear()
        }
    }
}
