package dev.murmur.ui

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.Switch
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.AppVersion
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
 * Main Settings layout: the hub's rows, 48 dp targets, switch rows that read as one switch, apply-at-once
 * switches, and the Save / Discard behaviour of a form page.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class SettingsUiTest {
    private fun launch(p: Page = Page.HUB): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(androidx_ctx(), p)).setup().get()

    private fun androidx_ctx() = org.robolectric.RuntimeEnvironment.getApplication()

    private fun walk(v: View, out: MutableList<View> = ArrayList()): List<View> {
        out += v
        if (v is ViewGroup) for (i in 0 until v.childCount) walk(v.getChildAt(i), out)
        return out
    }

    private fun texts(a: Activity) = walk(a.window.decorView).filterIsInstance<TextView>().map { it.text.toString() }

    private fun dp(a: Activity, v: Int) = (v * a.resources.displayMetrics.density).toInt()

    private fun rowTitled(a: Activity, title: String): View =
        walk(a.window.decorView).first { v -> v.isClickable && v is ViewGroup && walk(v).any { it is TextView && it.text.toString() == title } }

    @Test fun hubShowsEverySection() {
        val a = launch()
        val t = texts(a)
        // AndroidSettings.dc.html: General / Engines & functions (D193) / Data & privacy.
        for (want in listOf("General", SettingsActivity.ENGINES_AND_FUNCTIONS, "Data & privacy", "Advanced", "About", "Language", "Writing style", "Chats casual · Email formal",
            "Bubble & Carousel", "Excluded apps", "Timing and limits", "Keep history", "Debug log", "Learn from my edits")) {
            assertTrue(want, want in t)
        }
        // D193: a function's settings are on its Functions page; the cloud's on Engines › OpenRouter.
        for (gone in listOf("Models", "Connections", "Speech to text", "AI cleanup", "Read aloud", "Cloud")) assertFalse(gone, gone in t)
        // Omitted on purpose: no opacity setting, no screen reading; the Bubble row names its read-aloud and command sections.
        for (gone in listOf("Bubble opacity", "Use what's on screen", "Bubble size")) assertFalse(gone, gone in t)
        // UX A26: the test switch lives in Server & diagnostics.
        assertFalse("Mock engine" in t)
        for (want in listOf(EnginesActivity.TITLE, "Functions", "Server & diagnostics")) assertTrue(want, want in t)
        assertTrue(t.any { it.startsWith("Version ") && "(" !in it })
    }

    @Test fun hubHasATopBarWithBackAndNoOptionsMenu() {
        val a = launch()
        val back = walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>().first()
        assertEquals("Back", back.contentDescription)
        assertTrue("Settings" in texts(a))
        back.performClick()
        assertTrue(a.isFinishing)
    }

    @Test fun aboutRowShowsTheAppVersionLabel() {
        val a = launch()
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
        val a = launch()
        val row = rowTitled(a, ShellPages.SOURCE_TITLE)
        assertEquals(ShellPages.SOURCE_DESCRIPTION, row.contentDescription)
        row.performClick()
        val sent = shadowOf(a).nextStartedActivity
        assertEquals(android.content.Intent.ACTION_VIEW, sent.action)
        assertEquals(ShellPages.PROJECT_URL, sent.dataString)
    }

    @Test fun hubRowsShowTheirCurrentValue() {
        val a = launch()
        val t = texts(a)
        assertTrue(t.toString(), t.any { Regex("""\d+ items? · 100% · shrinks to a dot""").matches(it) })
        assertTrue("Banking apps" in t)
        assertTrue("Until you delete it. Stored only on this phone." in t)
        assertTrue("D104: a fresh install never auto-ends", t.any { it.startsWith("Stops when you tap") })
        val row = rowTitled(a, "Bubble & Carousel")
        assertTrue(row.contentDescription.toString(), Regex("""Bubble & Carousel, \d+ items? · 100%.*""").matches(row.contentDescription))
    }

    @Test fun debugLogRowAppliesAtOnce() {
        val a = launch()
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
        val fns = dev.murmur.data.Functions.Fn.entries.map { FunctionsPage.intent(androidx_ctx(), it) }
        for (i in listOf(Page.HUB, Page.LANGUAGE, Page.APP_STYLES, Page.TIMING, Page.BUBBLE, Page.APPS, Page.HISTORY, Page.FUNCTIONS).map { SettingsActivity.intent(androidx_ctx(), it) } + fns) {
            val a = Robolectric.buildActivity(SettingsActivity::class.java, i).setup().visible().get()
            val p = a.title
            for (v in walk(a.window.decorView).filter { it.isClickable && it.visibility == View.VISIBLE && !(it is TextView && it.isTextSelectable && it !is EditText) }) {
                val h = maxOf(v.minimumHeight, v.height)
                assertTrue("$p ${v.javaClass.simpleName} ${(v as? TextView)?.text} h=$h", h >= dp(a, 48))
            }
        }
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

    @Test fun bubbleSizeSliderShowsThePercentAndAppliesAtOnce() {
        val a = launch(Page.BUBBLE)
        val app = MurmurApp.of(a)
        val bar = walk(a.window.decorView).filterIsInstance<android.widget.SeekBar>().first { it.contentDescription == "Bubble size" }
        assertTrue(texts(a).toString(), "100%" in texts(a))
        assertEquals("100%", bar.stateDescription)
        // 75..150 in 5 % steps: 16 positions.
        assertEquals(15, bar.max - bar.min)
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.max, true)
        assertEquals(1.5f, app.settings.load().bubbleScale)
        assertEquals("the running bubble sees it", 1.5f, app.settings.bubbleScale.value)
        assertTrue("150%" in texts(a))
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.min, true)
        assertEquals(0.75f, app.settings.load().bubbleScale)
        // Persisted: a fresh store over the same prefs reads it back.
        assertEquals(0.75f, dev.murmur.data.SettingsStore(a).load().bubbleScale)
        app.settings.save(app.settings.load().copy(bubbleScale = 1f))
    }

    /** D193: Functions › Read aloud holds its engine, then the speed and a voice per language. */
    @Test fun readAloudsPageHasItsEngineASpeedAndAVoicePerLanguage() {
        val a = Robolectric.buildActivity(SettingsActivity::class.java, FunctionsPage.intent(androidx_ctx(), dev.murmur.data.Functions.Fn.READ_ALOUD)).setup().visible().get()
        val app = MurmurApp.of(a)
        val bar = walk(a.window.decorView).filterIsInstance<android.widget.SeekBar>().first { it.contentDescription == "Reading speed" }
        assertTrue(texts(a).toString(), "1×" in texts(a))
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.max, true)
        assertEquals(2f, app.settings.load().readAloudSpeed)
        assertTrue("2×" in texts(a))
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.min, true)
        assertEquals(0.5f, app.settings.load().readAloudSpeed)
        assertEquals("English, Automatic", rowTitled(a, "English").contentDescription)
        assertEquals("Hebrew, Automatic", rowTitled(a, "Hebrew").contentDescription)
        assertTrue(FunctionsPage.ENGINE in texts(a))
        rowTitled(a, "Hebrew").performClick()
        val next = shadowOf(a).nextStartedActivity
        assertEquals(Page.VOICE.name, next.getStringExtra(SettingsActivity.EXTRA_PAGE))
        assertEquals("he", next.getStringExtra(SettingsActivity.EXTRA_LANG))
        app.settings.save(app.settings.load().copy(readAloudSpeed = 1f))
    }

    @Test fun theCarouselPageKeepsOnlyTheCarouselAndTheBubble() {
        val t = texts(launch(Page.BUBBLE))
        assertTrue("Bubble & Carousel" in t)
        // UX A13: the explanation comes first, above the list.
        assertEquals(SettingsActivity.CAROUSEL_INTRO, t.first { it != "Bubble & Carousel" })
        // D168: the scattered wheel settings are gone.
        for (gone in listOf("Reading speed", "READ ALOUD", "Your own AI server's speech model", "Translate button", "COMMAND MODE", "When text is selected", "Always")) assertFalse(gone, gone in t)
    }

    @Test fun theVoicePageListsAutomaticFirstWithASampleAndSavesPerLanguage() {
        val app = MurmurApp.of(launch())
        app.settings.save(app.settings.load().copy(readAloudVoices = mapOf("he" to "he-il-x-gone-local", "en" to "en-us-x-iol-local")))
        val a = Robolectric.buildActivity(
            SettingsActivity::class.java, SettingsActivity.intent(androidx_ctx(), Page.VOICE).putExtra(SettingsActivity.EXTRA_LANG, "he"),
        ).setup().get()
        val t = texts(a)
        assertTrue(t.toString(), "Hebrew voice" in t)
        assertTrue("Automatic first", t.indexOf("Automatic") in 0 until t.indexOf("Not installed now: reads as Automatic"))
        val play = walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>().map { it.contentDescription.toString() }
        assertTrue(play.toString(), "Play a sample of Automatic" in play)
        walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>().first { it.contentDescription == "Play a sample of Automatic" }.performClick()
        rowTitled(a, "Automatic").performClick()
        assertEquals("only this language's voice changes", mapOf("en" to "en-us-x-iol-local"), app.settings.load().readAloudVoices)
        app.settings.save(app.settings.load().copy(readAloudVoices = emptyMap()))
    }

    @Test fun shrinkToADotSitsUnderShrinkBubbleAndNeedsIt() {
        val a = launch(Page.BUBBLE)
        val app = MurmurApp.of(a)
        val t = texts(a)
        assertTrue(t.toString(), t.indexOf("Shrink bubble") in 0 until t.indexOf("Shrink to a dot"))
        val dot = rowTitled(a, "Shrink to a dot")
        val shrink = rowTitled(a, "Shrink bubble")
        assertTrue("default on", dot.createAccessibilityNodeInfo().isChecked)
        assertTrue(dot.isEnabled)
        dot.performClick()
        assertFalse("applies without Save", app.settings.load().shrinkToDot)
        assertFalse("the running bubble sees it", app.settings.shrinkToDot.value)
        assertFalse("persisted", dev.murmur.data.SettingsStore(a).load().shrinkToDot)
        dot.performClick()
        assertTrue(app.settings.load().shrinkToDot)
        // Only active while "Shrink bubble" is on.
        shrink.performClick()
        assertFalse(app.settings.load().shrinkBubble)
        assertFalse(dot.isEnabled)
        dot.performClick()
        assertTrue("a disabled row ignores taps", app.settings.load().shrinkToDot)
        shrink.performClick()
        assertTrue(dot.isEnabled)
        app.settings.save(app.settings.load().copy(shrinkBubble = false))
        assertFalse("a page opened with Shrink bubble off starts it disabled", rowTitled(launch(Page.BUBBLE), "Shrink to a dot").isEnabled)
        app.settings.save(app.settings.load().copy(shrinkBubble = true, shrinkToDot = true))
    }

    @Test fun showTheBubbleDefaultsToEverywhereAndAppliesAtOnce() {
        val a = launch(Page.BUBBLE)
        val app = MurmurApp.of(a)
        assertTrue("default for every install", rowTitled(a, "Everywhere").createAccessibilityNodeInfo().isChecked)
        rowTitled(a, "In text fields").performClick()
        assertFalse("persisted", dev.murmur.data.SettingsStore(a).load().bubbleEverywhere)
        rowTitled(a, "Everywhere").performClick()
        assertTrue(app.settings.load().bubbleEverywhere)
    }

    @Test fun choiceRowsReadAsRadioButtons() {
        val a = launch(Page.HISTORY)
        val keep = rowTitled(a, "Keep").createAccessibilityNodeInfo()
        assertEquals(android.widget.RadioButton::class.java.name, keep.className)
        assertTrue(keep.isChecked)
        assertFalse(rowTitled(a, "24 hours").createAccessibilityNodeInfo().isChecked)
    }

    @Test fun stricterRetentionAsksBeforeDeletingAndCancelKeepsIt() {
        val a = launch(Page.HISTORY)
        rowTitled(a, "Never save").performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertNotNull(d); assertTrue(d.isShowing)
        d.getButton(android.content.DialogInterface.BUTTON_NEGATIVE).performClick()
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(dev.murmur.data.Retention.KEEP, MurmurApp.of(a).settings.load().retention)
        assertTrue(rowTitled(a, "Keep").createAccessibilityNodeInfo().isChecked)
    }

    @Test fun formPageSavesOnlyWhenChangedAndValidAndAsksBeforeDiscarding() {
        val ctl = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(androidx_ctx(), Page.TIMING)).setup().visible()
        val a = ctl.get()
        // Top bar: back first, Save as the trailing action (no options menu).
        val buttons = walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>()
        val back = buttons.first { it.contentDescription == "Back" }
        val save = buttons.first { it.contentDescription.toString().startsWith("Save") }
        assertEquals("Save Timing & limits", save.contentDescription)
        assertFalse("nothing changed yet", save.isEnabled)
        val fields = walk(a.window.decorView).filterIsInstance<EditText>()
        val cap = fields[1]
        cap.setText("30")
        assertFalse("invalid", save.isEnabled)
        assertTrue(texts(a).contains("Enter 1–20 minutes"))
        cap.setText("12")
        assertTrue(save.isEnabled)
        // Back with unsaved edits asks first.
        back.performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertNotNull(d); assertTrue(d.isShowing)
        assertFalse(a.isFinishing)
        d.dismiss()
        save.performClick()
        assertEquals(12, MurmurApp.of(a).settings.load().capMinutes)
        assertFalse("clean after Save", save.isEnabled)
        back.performClick()
        assertTrue("clean page leaves without asking", a.isFinishing)
        MurmurApp.of(a).settings.save(MurmurApp.of(a).settings.load().copy(capMinutes = dev.murmur.data.Settings().capMinutes))
    }

    @Test fun stylePerAppRowOpensItsPage() {
        val a = launch()
        assertTrue("Built-in list only" in texts(a))
        rowTitled(a, "Style per app").performClick()
        assertEquals(Page.APP_STYLES.name, shadowOf(a).nextStartedActivity.getStringExtra(SettingsActivity.EXTRA_PAGE))
    }

    /** UX A22: Writing style opens the Style tab; there is no second page. */
    @Test fun writingStyleRowOpensTheStyleTab() {
        val a = launch()
        rowTitled(a, "Writing style").performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(MainActivity::class.java.name, i.component?.className)
        assertEquals(ShellPages.Tab.STYLE.name, i.getStringExtra(MainActivity.EXTRA_TAB))
        assertTrue("Back comes here again", i.getBooleanExtra(MainActivity.EXTRA_BACK_TO_SETTINGS, false))
    }

    @Test fun hubOffersBackupAndRestoreThroughTheSystemFilePicker() {
        val a = launch()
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
