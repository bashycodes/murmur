package dev.murmur.ui

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.Switch
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.AppVersion
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.ShellPages
import dev.murmur.data.SettingsPages.Page
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
    @Test fun whileOpenTheTabReadsOnlyTheBubbleAgain() {
        val c = Robolectric.buildActivity(MainActivity::class.java, MainActivity.intent(androidx_ctx(), ShellPages.Tab.SETTINGS)).setup().visible()
        val app = MurmurApp.of(c.get())
        UiTestKit.idle()
        fun row(title: String) = rowTitled(c.get(), title).contentDescription
        app.settings.save(app.settings.load().copy(theme = dev.murmur.data.AppTheme.LIGHT))
        app.bubbleStatus.value = dev.murmur.bubble.BubbleStatus(running = true)
        shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(5))
        assertEquals("Bubble, On" to "Theme, Dark", row("Bubble") to row("Theme"))
        c.pause().resume(); UiTestKit.idle()
        assertEquals("Theme, Light", row("Theme"))
    }

    @Test fun aHiddenBubbleSaysUntilWhenInThePhonesOwnClock() {
        val app = MurmurApp.of(androidx_ctx())
        val until = System.currentTimeMillis() + 600_000
        for (h24 in listOf(true, false)) {
            org.robolectric.shadows.ShadowSettings.set24HourTimeFormat(h24)
            app.bubbleStatus.value = dev.murmur.bubble.BubbleStatus(running = true, snoozedUntilMs = until)
            val time = java.text.SimpleDateFormat(if (h24) "HH:mm" else "h:mm a", java.util.Locale.US).format(java.util.Date(until))
            assertEquals("Bubble, Hidden until $time", rowTitled(UiTestKit.settingsTab(), "Bubble").contentDescription.toString().replace('\u202f', ' '))
        }
        app.bubbleStatus.value = dev.murmur.bubble.BubbleStatus(running = true, snoozedUntilMs = 1)
        assertEquals("that time is over", "Bubble, On", rowTitled(UiTestKit.settingsTab(), "Bubble").contentDescription)
    }

    @Test fun aServerThatFailsReplacesTheValueInRedAndTalkBackStillNamesIt() {
        val app = MurmurApp.of(androidx_ctx())
        app.dev.save(app.dev.load().copy(host = "murmur.example.com", functions = mapOf(Fn.SPEECH to Engine.SERVER, Fn.CLEANUP to Engine.OPENROUTER)))
        fun answered(ok: Boolean) = System.currentTimeMillis().let { app.serverHealth.record(app.dev.load().effective(), dev.murmur.core.HealthReport(ok = ok, error = if (ok) null else "connect_failed", checkedAtMs = it), it) }
        answered(false)
        val c = Robolectric.buildActivity(MainActivity::class.java, MainActivity.intent(androidx_ctx(), ShellPages.Tab.SETTINGS)).setup().visible()
        UiTestKit.idle()
        fun speech() = rowTitled(c.get(), "Speech to text")
        fun value() = walk(speech()).filterIsInstance<TextView>().first { it.text.toString() in listOf("Can't reach it", "Murmur server") }
        assertEquals("Can't reach it", value().text.toString())
        assertEquals(DevPalette.of(c.get()).danger, value().currentTextColor)
        assertEquals("Speech to text, Murmur server, can't reach it", speech().contentDescription)
        assertEquals("AI cleanup, OpenRouter, not set up", rowTitled(c.get(), "AI cleanup").contentDescription)
        answered(true); c.pause().resume(); UiTestKit.idle()
        assertEquals("Speech to text, Murmur server", speech().contentDescription)
        assertEquals(DevPalette.of(c.get()).muted, value().currentTextColor)
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w411dp-h891dp-420dpi")
    @Test fun allElevenRowsFitWithoutScrolling() {
        val a = UiTestKit.settingsTab()
        UiTestKit.bars(a)
        val v = a.window.decorView
        v.measure(View.MeasureSpec.makeMeasureSpec(v.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(v.height, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, v.measuredWidth, v.measuredHeight)
        val seen = android.graphics.Rect()
        val last = rowTitled(a, "About Murmur")
        assertTrue(last.getGlobalVisibleRect(seen))
        assertEquals("the whole row", last.height, seen.height())
    }

    @Test fun themeRowOpensItsPickerAndShowsTheChoice() {
        val a = UiTestKit.settingsTab()
        rowTitled(a, "Theme").performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        val rows = walk(d.window!!.decorView).filter { it.isClickable && it is ViewGroup }.map { v -> v.createAccessibilityNodeInfo().text?.toString() }
        assertEquals(listOf("Dark", "Light", "System. " + SettingsActivity.THEMES.last().description), rows.filterNotNull())
        pick("Light")
        assertEquals(dev.murmur.data.AppTheme.LIGHT, MurmurApp.of(a).settings.load().theme)
        assertEquals(SettingsActivity.SAVED, org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
        assertEquals("Theme, Light", rowTitled(UiTestKit.settingsTab(), "Theme").contentDescription)
    }

    /** Taps [title] in the open dialog. */
    private fun pick(title: String) {
        walk(ShadowAlertDialog.getLatestAlertDialog().window!!.decorView)
            .first { v -> v.isClickable && v is ViewGroup && walk(v).any { it is TextView && it.text.toString() == title } }.performClick()
        UiTestKit.idle()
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

    @Test fun aboutHoldsTheVersionTheStatusAndTheRest() {
        val a = launch(Page.ABOUT)
        UiTestKit.assertShows(a, "Murmur ${AppVersion.current.version}", "Speech to text", "AI cleanup", "Bubble", "Copy report", "Insights", "Help", "Debug log", "Reset places and keys")
        for (gone in listOf("Server & diagnostics", ShellPages.SOURCE_TITLE, "Test session", "Reset circuit")) assertFalse(gone, gone in texts(a))
        rowTitled(a, "Murmur ${AppVersion.current.version}").performClick()
        val clip = a.getSystemService(android.content.ClipboardManager::class.java).primaryClip!!
        assertEquals(AppVersion.current.label(), clip.getItemAt(0).text.toString())
    }

    @Test fun helpOpensTheProjectPage() {
        val a = launch(Page.ABOUT)
        rowTitled(a, "Help").performClick()
        val sent = shadowOf(a).nextStartedActivity
        assertEquals(android.content.Intent.ACTION_VIEW, sent.action)
        assertEquals(ShellPages.PROJECT_URL, sent.dataString)
    }

    @Test fun rowsShowTheirCurrentValue() {
        val a = UiTestKit.settingsTab()
        fun row(title: String) = rowTitled(a, title).contentDescription.toString()
        assertEquals("Speech to text, This phone, no speech model", row("Speech to text"))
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

    @Test fun everyTouchTargetIsAtLeast48dpAlsoAtTheLargestFont() {
        org.robolectric.RuntimeEnvironment.setQualifiers("w360dp-h640dp-xxhdpi")
        try {
            for (font in listOf(1f, 2f)) {
                org.robolectric.RuntimeEnvironment.setFontScale(font)
                UiTestKit.assertTouchTargets(UiTestKit.settingsTab(), "settings tab")
                for (p in listOf(Page.LANGUAGE, Page.PRIVACY, Page.ADVANCED, Page.ABOUT)) UiTestKit.assertTouchTargets(launch(p), p.name)
            }
        } finally { org.robolectric.RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun switchRowsReadAsOneSwitchAndApplyAtOnce() {
        val a = launch(Page.ADVANCED)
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
        val c = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(androidx_ctx(), Page.ADVANCED)).setup().visible()
        val app = MurmurApp.of(c.get())
        app.settings.save(app.settings.load().copy(mockEngine = true))
        c.pause().resume()
        assertTrue(rowTitled(c.get(), "Mock engine").createAccessibilityNodeInfo().isChecked)
        app.settings.save(app.settings.load().copy(mockEngine = false))
    }

    @Test fun choiceRowsReadAsRadioButtons() {
        val a = launch(Page.LANGUAGE)
        val auto = rowTitled(a, "Automatic").createAccessibilityNodeInfo()
        assertEquals(android.widget.RadioButton::class.java.name, auto.className)
        assertTrue(auto.isChecked)
        assertFalse(rowTitled(a, "French").createAccessibilityNodeInfo().isChecked)
    }

    @Test fun privacyOffersBackupAndRestoreThroughTheSystemFilePicker() {
        val a = launch(Page.PRIVACY)
        val t = texts(a)
        for (want in listOf("Back up", "Restore", dev.murmur.data.Backup.SECRETS_NOTE)) assertTrue(want, want in t)
        rowTitled(a, "Back up").performClick()
        val export = shadowOf(a).nextStartedActivityForResult.intent
        assertEquals(android.content.Intent.ACTION_CREATE_DOCUMENT, export.action)
        assertTrue(export.getStringExtra(android.content.Intent.EXTRA_TITLE)!!.matches(Regex("""murmur-backup-\d{4}-\d{2}-\d{2}\.json""")))
        rowTitled(a, "Restore").performClick()
        assertEquals(android.content.Intent.ACTION_OPEN_DOCUMENT, shadowOf(a).nextStartedActivityForResult.intent.action)
    }
}
