package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.app.role.RoleManager
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.ResolveInfo
import android.os.PowerManager
import android.text.format.DateFormat
import android.widget.Button
import android.widget.EditText
import android.widget.SeekBar
import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.assistant.Assistant
import dev.murmur.bubble.BubbleStatus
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
import org.robolectric.shadows.ShadowAlertDialog
import org.robolectric.shadows.ShadowSettings
import org.robolectric.shadows.ShadowToast
import java.time.Duration
import java.util.Date

/** Settings › Bubble and the pages it opens: every control applies at once. Draws them to app/build/reports/screens/bubble-page/. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class BubblePageUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @After fun reset() { app.settings.save(Settings()); ShadowSettings.setCanDrawOverlays(false); app.bubbleStatus.value = BubbleStatus() }

    private fun launch(p: Page = Page.BUBBLE): Activity =
        Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, p)).setup().visible().get().also { idle() }

    private fun settledToast(): String? {
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(1_000))
        return ShadowToast.getTextOfLatestToast()
    }

    @Test fun theSwitchStartsTheBubbleOrOpensWhatIsMissing() {
        val a = launch()
        val row = rowTitled(a, "Show the bubble")
        assertEquals(Switch::class.java.name, row.createAccessibilityNodeInfo().className)
        row.performClick()
        assertEquals(FirstRunActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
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
        UiTestKit.assertShows(a, "Show the bubble", "Show without a text field", "Size", "Show words as I speak", "Stop when I go quiet", "After", "Hold the bubble", Assistant.ROW, "Hidden in apps")
        assertEquals("Hidden in apps, None", rowTitled(a, "Hidden in apps").contentDescription)
        app.settings.save(app.settings.load().copy(userDenylist = setOf("com.example.notes", "com.example.maps")))
        assertEquals("Hidden in apps, 2", rowTitled(launch(), "Hidden in apps").contentDescription)
        val native = Plugins.native
        Plugins.native = FakePluginsNative(FakePluginsNative.SAMPLE)
        try {
            UiTestKit.assertShows(launch(Page.HOLD), "Read aloud", "Command Mode", "Translate", "Copy last", "Auto", "Change order")
        } finally { Plugins.native = native }
    }

    @Test fun theSideButtonRowSaysItsStateAndOpensTheSystemsChoice() {
        val a = launch()
        assertEquals("${Assistant.ROW}, ${Assistant.OFF}", rowTitled(a, Assistant.ROW).contentDescription)
        rowTitled(a, Assistant.ROW).performClick()
        assertEquals(android.provider.Settings.ACTION_VOICE_INPUT_SETTINGS, shadowOf(a).nextStartedActivity.action)
        shadowOf(ctx.getSystemService(RoleManager::class.java)).addHeldRole(RoleManager.ROLE_ASSISTANT)
        assertEquals("${Assistant.ROW}, On", rowTitled(launch(), Assistant.ROW).contentDescription)
    }

    @Test fun itsRowsOpenTheirPages() {
        val a = launch()
        for ((row, page) in listOf("Hold the bubble" to Page.HOLD, "Hidden in apps" to Page.APPS)) {
            rowTitled(a, row).performClick()
            assertEquals(page.name, shadowOf(a).nextStartedActivity.getStringExtra(SettingsActivity.EXTRA_PAGE))
        }
    }

    private fun exempt(on: Boolean) = shadowOf(ctx.getSystemService(PowerManager::class.java)).setIgnoringBatteryOptimizations(ctx.packageName, on)
    private fun buttons(a: Activity) = texts(a).filter { it == "Fix" || it == "Allow" }
    private fun press(a: Activity, label: String) { walk(a.window.decorView).first { it is Button && it.text.toString() == label && UiTestKit.visible(it) }.performClick(); idle() }

    /** For someone who skipped the setup: each line only while it is true, read again after a visit to Android's settings. */
    @Test fun whatStopsOrSilencesTheBubbleIsFixedHere() {
        val c = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.BUBBLE)).setup().visible()
        val a = c.get(); idle()
        assertEquals(listOf("Fix", "Allow"), buttons(a))
        assertTrue("Android may stop Murmur in the background." in texts(a) && "Notifications are off." in texts(a))
        press(a, "Fix")
        val d = ShadowAlertDialog.getLatestDialog() as AlertDialog
        walk(d.window!!.decorView).filterIsInstance<Button>().first { it.text.toString() == "Allow in the background" }.performClick(); idle()
        assertEquals(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, shadowOf(a).nextStartedActivity.action)
        exempt(true); c.pause().resume(); idle()
        assertEquals(listOf("Allow"), buttons(a))
        press(a, "Allow")
        assertEquals(listOf(Manifest.permission.POST_NOTIFICATIONS), shadowOf(a).lastRequestedPermission.requestedPermissions.toList())
        shadowOf(a).nextStartedActivity // the question
        shadowOf(ctx).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        c.pause().resume(); idle()
        assertEquals(emptyList<String>(), buttons(a))
        assertFalse("Notifications are off." in texts(a))
        assertEquals(null, shadowOf(a).nextStartedActivity)
    }

    @Test fun allowOpensAndroidsPageWhenItNoLongerAsks() {
        /** What opens when the question was gone after [seconds]. */
        fun opened(seconds: Long): String? {
            val c = Robolectric.buildActivity(SettingsActivity::class.java, SettingsActivity.intent(ctx, Page.BUBBLE)).setup().visible()
            val a = c.get(); idle()
            press(a, "Allow")
            shadowOf(a).nextStartedActivity // the question
            shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(seconds))
            c.pause().resume(); idle()
            return shadowOf(a).nextStartedActivity?.action.also { c.pause().resume(); idle(); assertEquals("once", null, shadowOf(a).nextStartedActivity) }
        }
        assertEquals("someone read it and said no", null, opened(3))
        assertEquals(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS, opened(0))
    }

    @Test fun hideAndShowNowFollowTheBubble() {
        val status = app.bubbleStatus.value
        try {
            app.bubbleStatus.value = BubbleStatus()
            val a = launch()
            assertFalse("nothing to hide", "Hide for 15 minutes" in texts(a))
            app.bubbleStatus.value = BubbleStatus(running = true); idle()
            press(a, "Hide for 15 minutes")
            assertEquals(MurmurService.ACTION_SNOOZE, shadowOf(a).nextStartedService.action)
            val until = System.currentTimeMillis() + 900_000
            app.bubbleStatus.value = BubbleStatus(running = true, snoozedUntilMs = until); idle()
            assertTrue(texts(a).toString(), "Hidden until ${DateFormat.getTimeFormat(ctx).format(Date(until))}" in texts(a))
            assertTrue("still on", rowTitled(a, "Show the bubble").createAccessibilityNodeInfo().isChecked)
            press(a, "Show now")
            assertEquals(MurmurService.ACTION_UNSNOOZE, shadowOf(a).nextStartedService.action)
            // A shake, or the time.
            app.bubbleStatus.value = BubbleStatus(running = true); idle()
            assertTrue("Hide for 15 minutes" in texts(a))
            assertTrue(texts(a).none { it.startsWith("Hidden until") })
            app.bubbleStatus.value = BubbleStatus(running = true, repair = true); idle()
            assertFalse("it asks for a repair", "Hide for 15 minutes" in texts(a))
        } finally { app.bubbleStatus.value = status }
    }

    @Test fun bubbleSizeSliderShowsThePercentAndAppliesAtOnce() {
        val a = launch()
        val bar = walk(a.window.decorView).filterIsInstance<SeekBar>().first { it.contentDescription == "Size" }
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

        rowTitled(a, "Stop when I go quiet").performClick()
        assertEquals(Settings.RECOMMENDED_ENDPOINT_SILENCE_MS, app.settings.load().endpointSilenceMs)
        assertTrue(UiTestKit.visible(bar))
        assertTrue(texts(a).toString(), "1.5 s" in texts(a))
        assertEquals(SettingsActivity.SAVED, settledToast())

        // 0.3–10 s in 0.1 s steps.
        assertEquals(97, bar.max - bar.min)
        shadowOf(bar).onSeekBarChangeListener.onProgressChanged(bar, bar.max, true)
        assertEquals(10_000, app.settings.load().endpointSilenceMs)
        assertTrue("10 s" in texts(a))

        rowTitled(a, "Stop when I go quiet").performClick()
        assertEquals("off = stop only on a tap", 0, app.settings.load().endpointSilenceMs)
        rowTitled(a, "Stop when I go quiet").performClick()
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

    @Test fun showWithoutATextFieldIsOnForEveryInstallAndAppliesAtOnce() {
        val a = launch()
        val row = rowTitled(a, "Show without a text field")
        assertTrue(row.createAccessibilityNodeInfo().isChecked)
        row.performClick()
        assertFalse("persisted", dev.murmur.data.SettingsStore(a).load().bubbleEverywhere)
        row.performClick()
        assertTrue(app.settings.load().bubbleEverywhere)
        assertTrue("A small dot" in texts(a))
        app.settings.save(app.settings.load().copy(shrinkToDot = false))
        assertTrue("A small bubble" in texts(launch()))
    }

    @Test fun theHoldPageIsOnlyTheList() {
        val t = texts(launch(Page.HOLD))
        assertEquals(listOf("Hold the bubble", "Read aloud"), t.take(2))
        // D168: the scattered wheel settings are gone.
        for (gone in listOf("Size", "Reading speed", "READ ALOUD", "AI server's speech model", "Translate button", "Translate into", "COMMAND MODE", "When text is selected", "Always")) assertFalse(gone, gone in t)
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
        app.bubbleStatus.value = BubbleStatus(running = true, snoozedUntilMs = 1_800_000_000_000)
        for (look in UiTestKit.Look.entries) for (p in listOf(Page.BUBBLE, Page.HOLD, Page.APPS)) look.use {
            val a = launch(p)
            if (p == Page.APPS) for (i in 0 until 500) { idle(); if ("Notes" in texts(a)) break; Thread.sleep(10) }
            if (p == Page.APPS) assertTrue("Notes" in texts(a))
            UiTestKit.assertTouchTargets(a, p.name)
            UiTestKit.bars(a)
            UiTestKit.drawPage(a, "bubble-page", "${p.name.lowercase()}-${look.file}")
        }
    }
}
