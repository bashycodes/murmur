package dev.murmur.ui

import android.content.Intent
import android.view.View
import dev.murmur.MurmurApp
import dev.murmur.data.AppVersion
import dev.murmur.data.SettingsPages
import dev.murmur.data.ShellPages
import dev.murmur.data.ShellPages.Tab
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
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSettings
import org.robolectric.shadows.ShadowToast

/** App shell: bottom navigation, the drawer (stats, engines, links, extras, version) and Back. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class ShellUiTest {
    @After fun reset() { ShadowSettings.setCanDrawOverlays(false) }

    private fun launch() = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get().also { idle() }

    private fun openDrawer(a: MainActivity) {
        walk(a.window.decorView).first { it.contentDescription == "Open menu" }.performClick()
        repeat(100) { idle(); if ("–" !in texts(a)) return; Thread.sleep(10) }
    }

    @Test fun bottomNavShowsFourTabsWithHomeSelected() {
        val a = launch()
        assertEquals(Tab.HOME, a.current)
        for (t in Tab.entries) {
            val v = a.frame.navView(t)
            assertEquals(t.label, v.contentDescription)
            assertEquals(t == Tab.HOME, v.isSelected)
            assertEquals(t == Tab.HOME, v.createAccessibilityNodeInfo().isSelected)
        }
        UiTestKit.assertTouchTargets(a, "shell")
    }


    @Test fun drawerShowsStatsEnginesLinksExtrasAndVersion() {
        val a = launch()
        openDrawer(a)
        assertTrue(a.frame.drawerOpen)
        val t = texts(a)
        for (want in listOf(
            "words", "wpm", "day streak", "Engines", "Speech to text", "AI cleanup", "Settings", "Permissions", "Help",
            "Notes", "Insights", "History", "Calls", "Plugins", "Bubble",
        )) assertTrue("$want in $t", want in t)
        assertTrue(ShellPages.versionLine(AppVersion.current.version) in t)
        // UX A14: Settings has these; the quick note is pinned on top of Notes; one Bubble switch.
        for (gone in listOf("Quick note", "Speech model", "Server & diagnostics", "Start / show bubble", "Stop bubble")) assertFalse(gone, gone in t)
        // Nothing granted under Robolectric: mic, overlay, a11y, battery, notifications.
        assertTrue(t.toString(), "5 to fix" in t)
        assertEquals(
            "Permissions, 5 to fix: Microphone, Display over other apps, Accessibility service, Battery optimisation, Notifications",
            rowTitled(a, "Permissions").contentDescription,
        )
        // Main content is hidden from TalkBack while the drawer is open.
        val host = a.frame.host.parent as View
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, host.importantForAccessibility)
        assertTrue(walk(a.window.decorView).any { it.isClickable && it.contentDescription?.startsWith("Speech to text: ") == true })
        assertTrue(walk(a.window.decorView).any { it.isClickable && it.contentDescription?.startsWith("AI cleanup: ") == true })
        UiTestKit.assertTouchTargets(a, "drawer")
    }

    @Test fun drawerLinksGoWhereTheySayAndCloseTheDrawer() {
        val a = launch()
        openDrawer(a)
        rowTitled(a, "Permissions").performClick()
        assertEquals(PermissionsActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
        assertFalse(a.frame.drawerOpen)
        openDrawer(a)
        rowTitled(a, "Help").performClick()
        val help = shadowOf(a).nextStartedActivity
        assertEquals(Intent.ACTION_VIEW, help.action)
        assertEquals(ShellPages.PROJECT_URL, help.dataString)
        for ((title, cls) in listOf("Settings" to SettingsActivity::class.java, "Notes" to NotesActivity::class.java, "Insights" to InsightsActivity::class.java, "History" to HistoryActivity::class.java, "Plugins" to PluginsActivity::class.java)) {
            openDrawer(a)
            rowTitled(a, title).performClick()
            assertEquals(title, cls.name, shadowOf(a).nextStartedActivity.component?.className)
        }
    }

    @Test fun bubbleSwitchStartsTheBubbleOrSaysWhatIsMissing() {
        val a = launch()
        openDrawer(a)
        val row = rowTitled(a, "Bubble")
        assertEquals(android.widget.Switch::class.java.name, row.createAccessibilityNodeInfo().className)
        row.performClick()
        assertTrue(ShadowToast.getTextOfLatestToast().startsWith("Allow Display over other apps first"))
        assertFalse("no overlay permission: stays off", row.createAccessibilityNodeInfo().isChecked)
        assertTrue("a switch keeps the drawer open", a.frame.drawerOpen)
        ShadowSettings.setCanDrawOverlays(true)
        row.performClick()
        assertEquals(dev.murmur.service.MurmurService.ACTION_SHOW, shadowOf(a).nextStartedService?.action)
        assertTrue(row.createAccessibilityNodeInfo().isChecked)
        // The service never came up (not run here): the switch shows that.
        shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(2))
        assertFalse(row.createAccessibilityNodeInfo().isChecked)
    }

    @Test fun backFromATabOpenedBySettingsReturnsToSettings() {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        val a = c.get().also { idle() }
        c.newIntent(MainActivity.intent(a, Tab.STYLE, backToSettings = true)); idle()
        @Suppress("DEPRECATION") a.onBackPressed()
        assertEquals(SettingsActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
        assertFalse(a.isFinishing)
        // Once only: the next Back leaves as usual.
        @Suppress("DEPRECATION") a.onBackPressed()
        assertEquals(null, shadowOf(a).nextStartedActivity)
    }

    /** Leaving the shell (Home key, a drawer page) ends the way back to Settings. */
    @Test fun leavingTheShellForgetsSettings() {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        val a = c.get().also { idle() }
        c.newIntent(MainActivity.intent(a, Tab.STYLE, backToSettings = true)); idle()
        c.pause().stop(); c.restart().start().resume(); idle()
        @Suppress("DEPRECATION") a.onBackPressed()
        assertEquals(null, shadowOf(a).nextStartedActivity)
    }

    /** Picking another tab ends it too. */
    @Test fun changingTabForgetsSettings() {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        val a = c.get().also { idle() }
        c.newIntent(MainActivity.intent(a, Tab.STYLE, backToSettings = true)); idle()
        a.frame.navView(Tab.HOME).performClick(); idle()
        @Suppress("DEPRECATION") a.onBackPressed()
        assertEquals(null, shadowOf(a).nextStartedActivity)
    }

    @Test fun aTabIntentBringsTheShellBackOnThatTab() {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        idle()
        c.newIntent(MainActivity.intent(c.get(), Tab.STYLE)); idle()
        assertEquals(Tab.STYLE, c.get().current)
    }

    private fun engineLine(a: MainActivity, label: String) =
        walk(a.window.decorView).first { it.isClickable && it.contentDescription?.startsWith("$label: ") == true }

    @Test fun drawerEngineLinesOpenTheirSettingsPage() {
        // Owner report: both lines opened Developer settings.
        val a = launch()
        // D178: both open Settings → Functions, where each one's engine is chosen.
        for (label in listOf("Speech to text", "AI cleanup")) {
            val dest = SettingsPages.Page.FUNCTIONS
            openDrawer(a)
            engineLine(a, label).performClick()
            val i = shadowOf(a).nextStartedActivity
            assertEquals(label, SettingsActivity::class.java.name, i.component?.className)
            assertEquals(label, dest.name, i.getStringExtra(SettingsActivity.EXTRA_PAGE))
            assertFalse(a.frame.drawerOpen)
        }
    }

    @Test fun permissionsCountRefreshesOnReturn() {
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        val a = c.get().also { idle() }
        openDrawer(a)
        assertTrue("5 to fix" in texts(a))
        // Granted in system settings meanwhile; back in the app the open drawer re-reads.
        shadowOf(a.application).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        c.pause().resume(); idle()
        val t = texts(a)
        assertTrue(t.toString(), "4 to fix" in t)
        assertFalse(rowTitled(a, "Permissions").contentDescription.toString().contains("Microphone"))
    }

    @Test fun backClosesTheDrawerFirst() {
        val a = launch()
        openDrawer(a)
        assertTrue(a.frame.drawerOpen)
        @Suppress("DEPRECATION") a.onBackPressed()
        assertFalse(a.frame.drawerOpen)
        assertFalse(a.isFinishing)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO, (a.frame.host.parent as View).importantForAccessibility)
    }

    @Test fun scrimClosesTheDrawerAndReadsAsClose() {
        val a = launch()
        openDrawer(a)
        a.frame.scrim.performClick()
        assertFalse(a.frame.drawerOpen)
        assertEquals("Close menu", a.frame.scrim.contentDescription)
    }
}
