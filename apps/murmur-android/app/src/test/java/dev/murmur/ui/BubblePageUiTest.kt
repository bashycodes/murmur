package dev.murmur.ui

import android.app.Activity
import android.app.role.RoleManager
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.ResolveInfo
import android.widget.EditText
import android.widget.SeekBar
import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.assistant.Assistant
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Plugins
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.service.MurmurService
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
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowSettings
import org.robolectric.shadows.ShadowToast
import java.time.Duration

/** Settings › Bubble and the pages it opens: every control applies at once. Draws them to app/build/reports/screens/bubble-page/. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class BubblePageUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun reset() { app.settings.save(Settings()); ShadowSettings.setCanDrawOverlays(false) }

    private fun launch(p: Page = Page.BUBBLE): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, p)).setup().visible().get().also { idle() }

    private fun settledToast(): String? {
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(1_000))
        return ShadowToast.getTextOfLatestToast()
    }

    @Test fun bubbleSwitchStartsTheBubbleOrSaysWhatIsMissing() {
        val a = launch()
        val row = rowTitled(a, "Bubble")
        assertEquals(Switch::class.java.name, row.createAccessibilityNodeInfo().className)
        row.performClick()
        assertTrue(ShadowToast.getTextOfLatestToast().startsWith("Allow Display over other apps first"))
        assertFalse("no overlay permission: stays off", row.createAccessibilityNodeInfo().isChecked)
        ShadowSettings.setCanDrawOverlays(true)
        row.performClick()
        assertEquals(MurmurService.ACTION_SHOW, shadowOf(a).nextStartedService?.action)
        assertTrue(row.createAccessibilityNodeInfo().isChecked)
        // The service never came up (not run here): the switch shows that.
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(2))
        assertFalse(row.createAccessibilityNodeInfo().isChecked)
        assertEquals("following the service starts nothing", null, shadowOf(a).nextStartedService)
    }

    /** Every row the old settings pages had for the bubble. */
    @Test fun thePagesHoldEveryOldRow() {
        app.settings.save(Settings().copy(endpointSilenceMs = 1_500))
        val a = launch()
        UiTestKit.assertShows(a, "Bubble", "Everywhere", "In text fields", "Bubble size", "Live preview", "Stop by itself after silence", "After", Assistant.ROW, "Excluded apps", "Permissions")
        assertEquals("Excluded apps, Banking apps", rowTitled(a, "Excluded apps").contentDescription)
        val native = Plugins.native
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        try {
            UiTestKit.assertShows(launch(Page.HOLD), "Read aloud", "Command Mode", "Translate", "Copy last", "Auto", "Change order", "Translate into")
        } finally { Plugins.native = native }
    }

    @Test fun theSideButtonRowSaysItsStateAndOpensTheSystemsChoice() {
        val a = launch()
        assertEquals("${Assistant.ROW}, ${Assistant.OFF}", rowTitled(a, Assistant.ROW).contentDescription)
        rowTitled(a, Assistant.ROW).performClick()
        assertEquals(android.provider.Settings.ACTION_VOICE_INPUT_SETTINGS, shadowOf(a).nextStartedActivity.action)
        shadowOf(ctx.getSystemService(RoleManager::class.java)).addHeldRole(RoleManager.ROLE_ASSISTANT)
        assertEquals("${Assistant.ROW}, ${Assistant.ON}", rowTitled(launch(), Assistant.ROW).contentDescription)
    }

    @Test fun itsRowsOpenTheirPages() {
        val a = launch()
        for ((row, page) in listOf("When you hold the bubble" to Page.HOLD, "Excluded apps" to Page.APPS)) {
            rowTitled(a, row).performClick()
            assertEquals(page.name, shadowOf(a).nextStartedActivity.getStringExtra(SettingsActivity.EXTRA_PAGE))
        }
        rowTitled(a, "Permissions").performClick()
        assertEquals(PermissionsActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
    }

    /** What is missing is named, and read again after a grant in the system's settings. */
    @Test fun thePermissionsRowNamesWhatIsMissing() {
        val c = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.BUBBLE)).setup().visible()
        fun row() = rowTitled(c.get(), "Permissions").contentDescription.toString()
        assertEquals("Permissions, Microphone, Display over other apps, Accessibility service, Battery optimisation, Notifications", row())
        shadowOf(ctx).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        c.pause().resume(); idle()
        assertFalse(row(), "Microphone" in row())
    }

    @Test fun bubbleSizeSliderShowsThePercentAndAppliesAtOnce() {
        val a = launch()
        val bar = walk(a.window.decorView).filterIsInstance<SeekBar>().first { it.contentDescription == "Bubble size" }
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

    @Test fun silenceIsASwitchAndASecondsSlider() {
        val a = launch()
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
    }

    @Test fun aStoredSilenceOffTheSliderIsShownRoundedAndKept() {
        app.settings.save(Settings().copy(endpointSilenceMs = 1_234))
        val a = launch()
        assertTrue(texts(a).toString(), "1.2 s" in texts(a))
        assertEquals("opening the page rewrites nothing", 1_234, app.settings.load().endpointSilenceMs)
        app.settings.save(Settings().copy(endpointSilenceMs = 300))
        assertTrue("the slider reaches the range's low end", "0.3 s" in texts(launch()))
        assertEquals(300, app.settings.load().endpointSilenceMs)
    }

    @Test fun showTheBubbleDefaultsToEverywhereAndAppliesAtOnce() {
        val a = launch()
        assertTrue("default for every install", rowTitled(a, "Everywhere").createAccessibilityNodeInfo().isChecked)
        rowTitled(a, "In text fields").performClick()
        assertFalse("persisted", dev.murmur.data.SettingsStore(a).load().bubbleEverywhere)
        rowTitled(a, "Everywhere").performClick()
        assertTrue(app.settings.load().bubbleEverywhere)
    }

    @Test fun theHoldPageKeepsOnlyTheCarousel() {
        val t = texts(launch(Page.HOLD))
        assertTrue("When you hold the bubble" in t)
        // UX A13: the explanation comes first, above the list.
        assertEquals(dev.murmur.ui.settings.HoldPage.INTRO, t.first { it != "When you hold the bubble" })
        // D168: the scattered wheel settings are gone.
        for (gone in listOf("Bubble size", "Reading speed", "READ ALOUD", "AI server's speech model", "Translate button", "COMMAND MODE", "When text is selected", "Always")) assertFalse(gone, gone in t)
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

    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test fun drawsThePages() {
        for ((p, l) in listOf("calc" to "Calculator", "gallery" to "Gallery", "notes" to "Notes", "music" to "Music", "maps" to "Maps")) install("com.example.$p", l)
        app.settings.save(Settings().copy(userDenylist = setOf("com.example.music"), endpointSilenceMs = 1_500))
        for (p in listOf(Page.BUBBLE, Page.HOLD, Page.APPS)) {
            val a = launch(p)
            if (p == Page.APPS) for (i in 0 until 500) { idle(); if ("Notes" in texts(a)) break; Thread.sleep(10) }
            if (p == Page.APPS) assertTrue("Notes" in texts(a))
            UiTestKit.assertTouchTargets(a, p.name)
            UiTestKit.shot(a, "bubble-page", "${p.name.lowercase()}.png")
        }
    }
}
