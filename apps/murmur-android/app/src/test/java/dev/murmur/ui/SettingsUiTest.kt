package dev.murmur.ui

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.Switch
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.AppVersion
import dev.murmur.data.Functions.Fn
import dev.murmur.data.ShellPages
import dev.murmur.data.SettingsPages.Page
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog

/**
 * The Settings tab and its pages: the rows, 48 dp targets, switch rows that read as one switch, apply-at-once
 * switches (excluded apps: SettingsAutoSaveUiTest).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class SettingsUiTest {
    private fun launch(p: Page): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(androidx_ctx(), p)).setup().visible().get()

    private fun androidx_ctx() = org.robolectric.RuntimeEnvironment.getApplication()

    private fun walk(v: View, out: MutableList<View> = ArrayList()): List<View> {
        out += v
        if (v is ViewGroup) for (i in 0 until v.childCount) walk(v.getChildAt(i), out)
        return out
    }

    private fun texts(a: Activity) = walk(a.window.decorView).filterIsInstance<TextView>().map { it.text.toString() }

    private fun rowTitled(a: Activity, title: String): View =
        walk(a.window.decorView).first { v -> v.isClickable && v is ViewGroup && walk(v).any { it is TextView && it.text.toString() == title } }

    private val rows = listOf(
        "Speech to text", "AI cleanup", "Read aloud", "Language", "Style", "Bubble", "Call recordings", "Theme", "Privacy & backup", "Advanced", "About Murmur",
    )

    @Test fun theTabHasElevenRowsInThreeCardsAndTheTwoOldLists() {
        val t = texts(UiTestKit.settingsTab())
        val at = (rows + "Functions" + EnginesActivity.TITLE).map { t.indexOf(it) }
        assertTrue(t.toString(), at.none { it < 0 } && at == at.sorted())
        // Omitted on purpose: no opacity setting, no screen reading; the rest is one tap away, on its page.
        for (gone in listOf("Bubble opacity", "Use what's on screen", "Bubble size", "Mock engine", "Style per app", "Light", "Learn from my edits")) assertFalse(gone, gone in t)
        assertTrue(t.none { "auto-format" in it.lowercase() })
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w360dp-h740dp-xxhdpi")
    @Test fun noRowNameBreaksInsideAWordAtTheLargestFont() {
        org.robolectric.RuntimeEnvironment.setFontScale(2f)
        try {
            val a = UiTestKit.settingsTab()
            for (name in rows) {
                val v = walk(a.window.decorView).filterIsInstance<TextView>().first { it.text.toString() == name }
                for (l in 0 until v.lineCount - 1) assertEquals(name, ' ', name[v.layout.getLineEnd(l) - 1])
            }
            assertEquals("the value is still read", "Theme, Dark", rowTitled(a, "Theme").contentDescription)
        } finally { org.robolectric.RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun everyRowOpensItsPage() {
        val a = UiTestKit.settingsTab()
        fun opens(row: String): android.content.Intent { rowTitled(a, row).performClick(); return shadowOf(a).nextStartedActivity }
        for ((row, fn) in listOf("Speech to text" to Fn.SPEECH, "AI cleanup" to Fn.CLEANUP, "Read aloud" to Fn.READ_ALOUD))
            assertEquals(row, fn, FunctionsPage.fnOf(opens(row)))
        for ((row, page) in listOf(
            "Language" to Page.LANGUAGE, "Style" to Page.STYLE, "Bubble" to Page.BUBBLE, "Privacy & backup" to Page.PRIVACY,
            "Advanced" to Page.ADVANCED, "About Murmur" to Page.ABOUT, "Functions" to Page.FUNCTIONS,
        )) assertEquals(row, page.name, opens(row).getStringExtra(SettingsActivity.EXTRA_PAGE))
        assertEquals(CallsActivity::class.java.name, opens("Call recordings").component?.className)
        assertEquals(EnginesActivity::class.java.name, opens(EnginesActivity.TITLE).component?.className)
    }

    /** The setup's rows are read when the tab shows, not every two seconds: that opens the Keystore and the model files. */
    @Test fun whileOpenTheTabReadsOnlyTheWarningsAndTheBubbleAgain() {
        val c = Robolectric.buildActivity(MainActivity::class.java, MainActivity.intent(androidx_ctx(), ShellPages.Tab.SETTINGS)).setup().visible()
        val app = MurmurApp.of(c.get())
        UiTestKit.idle()
        app.settings.save(app.settings.load().copy(theme = dev.murmur.data.AppTheme.LIGHT, llmEnabled = true))
        fun warned() = texts(c.get()).any { dev.murmur.data.SettingsSummary.WARN_NO_LLM in it }
        assertFalse(warned())
        shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(5))
        assertTrue(texts(c.get()).toString(), warned())
        assertEquals("Theme, Dark", rowTitled(c.get(), "Theme").contentDescription)
        c.pause().resume(); UiTestKit.idle()
        assertEquals("Theme, Light", rowTitled(c.get(), "Theme").contentDescription)
    }

    @Test fun themeRowOpensItsPickerAndShowsTheChoice() {
        val a = UiTestKit.settingsTab()
        rowTitled(a, "Theme").performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertEquals(listOf("Dark", "Light", "System · Follows the phone's dark theme setting"), (0 until d.listView.count).map { d.listView.getItemAtPosition(it) })
        shadowOf(d).clickOnItem(1); UiTestKit.idle()
        assertEquals(dev.murmur.data.AppTheme.LIGHT, MurmurApp.of(a).settings.load().theme)
        assertEquals(SettingsActivity.SAVED, org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
        assertEquals("Theme, Light", rowTitled(UiTestKit.settingsTab(), "Theme").contentDescription)
    }

    @Test fun formattingRulesHaveNoSwitch() {
        // D199: the rules always run; Language is about the language only.
        assertTrue(texts(launch(Page.LANGUAGE)).none { "auto-format" in it.lowercase() || it == "FORMATTING" })
    }

    @Test fun aPageHasATopBarWithBack() {
        val a = launch(Page.PRIVACY)
        val back = walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>().first()
        assertEquals("Back", back.contentDescription)
        assertTrue("Privacy & backup" in texts(a))
        back.performClick()
        assertTrue(a.isFinishing)
    }

    /** A link to a page that is gone opens where its settings are now. */
    @Test fun anOldLinkToTheSettingsHomeOpensTheTab() {
        for (old in listOf("HUB", "THEME", null)) {
            val a = Robolectric.buildActivity(SettingsActivity::class.java, android.content.Intent(androidx_ctx(), SettingsActivity::class.java).putExtra(SettingsActivity.EXTRA_PAGE, old)).create().get()
            val i = shadowOf(a).nextStartedActivity
            assertEquals(MainActivity::class.java.name, i.component?.className)
            assertEquals(ShellPages.Tab.SETTINGS.name, i.getStringExtra(MainActivity.EXTRA_TAB))
            assertTrue(a.isFinishing)
        }
    }

    @Test fun aboutAndPrivacyHoldEveryOldRow() {
        UiTestKit.assertShows(launch(Page.ABOUT), AppVersion.current.versionLabel(), "Insights", "Help", ShellPages.SOURCE_TITLE, "Debug log", "Server & diagnostics")
        UiTestKit.assertShows(launch(Page.PRIVACY), "KEEP DICTATIONS", "KEEP RECORDINGS FOR RETRY", "Export all data", "Restore from a backup")
    }

    @Test fun aboutRowShowsTheAppVersionLabel() {
        val a = launch(Page.ABOUT)
        val label = AppVersion.current.label()
        // UX A26: "Version x.y.z"; a tap shows the commit (D26).
        val short = AppVersion.current.versionLabel()
        assertTrue(short in texts(a))
        assertFalse(label in texts(a))
        val row = rowTitled(a, short)
        row.performClick()
        assertTrue(label, label in texts(a))
        assertTrue(label, label.endsWith(" · ${AppVersion.current.build}"))
        row.performClick()
        assertFalse("a second tap hides it", label in texts(a))
        // A long press copies the full line for bug reports.
        row.performLongClick()
        val clip = a.getSystemService(android.content.ClipboardManager::class.java).primaryClip!!
        assertEquals(label, clip.getItemAt(0).text.toString())
    }

    @Test fun aboutSourceRowOpensTheProjectPage() {
        val a = launch(Page.ABOUT)
        val row = rowTitled(a, ShellPages.SOURCE_TITLE)
        assertEquals(ShellPages.SOURCE_DESCRIPTION, row.contentDescription)
        row.performClick()
        val sent = shadowOf(a).nextStartedActivity
        assertEquals(android.content.Intent.ACTION_VIEW, sent.action)
        assertEquals(ShellPages.PROJECT_URL, sent.dataString)
    }

    @Test fun rowsShowTheirCurrentValue() {
        val a = UiTestKit.settingsTab()
        fun row(title: String) = rowTitled(a, title).contentDescription.toString()
        assertEquals("Speech to text, This phone", row("Speech to text"))
        assertEquals("AI cleanup, Off", row("AI cleanup"))
        assertEquals("Language, Automatic", row("Language"))
        assertEquals("Bubble, Off", row("Bubble"))
        assertEquals("Theme, Dark", row("Theme"))
        assertEquals("About Murmur, ${AppVersion.current.version}", row("About Murmur"))
    }

    @Test fun debugLogRowAppliesAtOnce() {
        val a = launch(Page.ABOUT)
        val app = MurmurApp.of(a)
        val was = app.dev.debugLog
        val row = rowTitled(a, "Debug log")
        assertEquals(Switch::class.java.name, row.createAccessibilityNodeInfo().className)
        row.performClick()
        assertEquals(!was, app.dev.debugLog)
        row.performClick()
        assertEquals(was, app.dev.debugLog)
    }

    @Test fun everyTouchTargetIsAtLeast48dp() {
        UiTestKit.assertTouchTargets(UiTestKit.settingsTab(), "settings tab")
        for (p in listOf(Page.LANGUAGE, Page.PRIVACY, Page.ABOUT)) UiTestKit.assertTouchTargets(launch(p), p.name)
    }

    @Test fun switchRowsReadAsOneSwitchAndApplyAtOnce() {
        // UX A26: Mock engine is in Server & diagnostics.
        val a = Robolectric.buildActivity(DeveloperActivity::class.java).setup().visible().get()
        val row = rowTitled(a, "Mock engine")
        val info = row.createAccessibilityNodeInfo()
        assertEquals(Switch::class.java.name, info.className)
        assertTrue(info.isCheckable); assertFalse(info.isChecked)
        assertTrue(info.text.toString().startsWith("Mock engine. "))
        // The inner Switch is not a separate TalkBack stop.
        assertTrue(walk(row).filterIsInstance<Switch>().all { it.importantForAccessibility == View.IMPORTANT_FOR_ACCESSIBILITY_NO && !it.isFocusable })
        val app = MurmurApp.of(a)
        row.performClick()
        assertTrue("applies without Save", app.settings.load().mockEngine)
        assertTrue(row.createAccessibilityNodeInfo().isChecked)
        row.performClick()
        assertFalse(app.settings.load().mockEngine)
    }

    @Test fun mockEngineSwitchFollowsTheStoreOnResume() {
        val c = Robolectric.buildActivity(DeveloperActivity::class.java).setup().visible()
        val app = MurmurApp.of(c.get())
        app.settings.save(app.settings.load().copy(mockEngine = true))
        c.pause().resume()
        assertTrue(rowTitled(c.get(), "Mock engine").createAccessibilityNodeInfo().isChecked)
        app.settings.save(app.settings.load().copy(mockEngine = false))
    }

    @Test fun choiceRowsReadAsRadioButtons() {
        val a = launch(Page.PRIVACY)
        val keep = rowTitled(a, "Keep").createAccessibilityNodeInfo()
        assertEquals(android.widget.RadioButton::class.java.name, keep.className)
        assertTrue(keep.isChecked)
        assertFalse(rowTitled(a, "24 hours").createAccessibilityNodeInfo().isChecked)
    }

    @Test fun stricterRetentionAsksBeforeDeletingAndCancelKeepsIt() {
        val a = launch(Page.PRIVACY)
        rowTitled(a, "Never save").performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertNotNull(d); assertTrue(d.isShowing)
        d.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).performClick()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(dev.murmur.data.Retention.KEEP, MurmurApp.of(a).settings.load().retention)
        assertTrue(rowTitled(a, "Keep").createAccessibilityNodeInfo().isChecked)
    }

    @Test fun privacyOffersBackupAndRestoreThroughTheSystemFilePicker() {
        val a = launch(Page.PRIVACY)
        val t = texts(a)
        for (want in listOf("Back up & restore", "Export all data", "Restore from a backup", dev.murmur.data.Backup.SECRETS_NOTE)) assertTrue(want, want in t)
        rowTitled(a, "Export all data").performClick()
        val export = shadowOf(a).nextStartedActivityForResult.intent
        assertEquals(android.content.Intent.ACTION_CREATE_DOCUMENT, export.action)
        assertTrue(export.getStringExtra(android.content.Intent.EXTRA_TITLE)!!.matches(Regex("""murmur-backup-\d{4}-\d{2}-\d{2}\.json""")))
        rowTitled(a, "Restore from a backup").performClick()
        assertEquals(android.content.Intent.ACTION_OPEN_DOCUMENT, shadowOf(a).nextStartedActivityForResult.intent.action)
    }
}
