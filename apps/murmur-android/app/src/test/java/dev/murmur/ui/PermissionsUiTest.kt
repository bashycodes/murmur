package dev.murmur.ui

import android.Manifest
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.widget.Button
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.FirstRun.Step
import dev.murmur.data.SetupChecklist
import dev.murmur.service.MurmurAccessibilityService
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSettings
import java.time.Duration

/** "Finish setup": the setup's pages of what dictation still misses, on a phone whose setup is over. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w360dp-h640dp-xxhdpi")
class PermissionsUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val open = ArrayList<ActivityController<*>>()

    @Before fun setUp() { UiTestKit.pastFirstRun(); FirstRunActivity.blocked = false; FirstRunActivity.away = null }

    @After fun reset() {
        ShadowSettings.setCanDrawOverlays(false)
        for (c in open) runCatching { c.pause() }
    }

    private fun launch(state: Bundle? = null) = Robolectric.buildActivity(FirstRunActivity::class.java, SetupEntry.finishIntent(ctx)).also { open += it }
        .run { if (state == null) setup() else setup(state) }.visible().also { idle() }

    private fun mic() = shadowOf(ctx).grantPermissions(Manifest.permission.RECORD_AUDIO)
    private fun overlay() = ShadowSettings.setCanDrawOverlays(true)
    private fun accessibility() {
        Settings.Secure.putString(ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, "${ctx.packageName}/${MurmurAccessibilityService::class.java.name}")
    }
    private fun heading(a: FirstRunActivity) = walk(a.window.decorView).filterIsInstance<TextView>().first { it.isAccessibilityHeading && it.text.isNotEmpty() }.text.toString()
    private fun tap(a: FirstRunActivity, text: String) { walk(a.window.decorView).first { it is Button && visible(it) && it.text.toString() == text }.performClick(); idle() }
    private fun aSecond() = shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))

    /** Home's notice, the bubble's and those of an older version open this one. */
    @Test fun theOldPageLeadsHere() {
        val a = Robolectric.buildActivity(PermissionsActivity::class.java, PermissionsActivity.intent(ctx)).create().get()
        assertTrue(a.isFinishing)
        val i = shadowOf(a).nextStartedActivity
        assertTrue(i.toString(), i.filterEquals(SetupEntry.finishIntent(ctx)))
        assertTrue("not the whole setup", i.extras!!.keySet().isNotEmpty())
        assertFalse(i.filterEquals(Intent(ctx, PermissionsActivity::class.java)))
    }

    @Test fun onlyAccessibilityMissingIsItsPageAndThenHome() {
        mic(); overlay()
        val c = launch()
        val a = c.get()
        assertEquals("Let Murmur type for you", heading(a))
        assertTrue(texts(a).toString(), SetupChecklist.A11Y_USE in texts(a))
        tap(a, "Open settings")
        assertEquals(Settings.ACTION_ACCESSIBILITY_SETTINGS, shadowOf(a).nextStartedActivity.action)
        c.pause().stop(); accessibility(); c.restart().start().resume(); idle()
        assertTrue("back to Home", a.isFinishing)
        assertNull("no try, no questions", shadowOf(a).nextStartedActivity)
        assertEquals(emptyList<Step>(), app.settings.firstRun)
    }

    @Test fun onButNotAnsweringItSaysOffAndOn() {
        mic(); overlay(); accessibility()
        repeat(2) { org.robolectric.shadows.ShadowSystemClock.advanceBy(Duration.ofMinutes(1)); app.accessibilityHealth() }
        val a = launch().get()
        assertEquals("Murmur stopped responding", heading(a))
        assertTrue(texts(a).toString(), "Turn it off and on again in Accessibility." in texts(a))
        tap(a, "Open settings")
        assertEquals(Settings.ACTION_ACCESSIBILITY_SETTINGS, shadowOf(a).nextStartedActivity.action)
    }

    /** Whatever happens on the way, the phone's setup stays over: Home opens it by what is stored. */
    @Test fun itNeverBringsTheSetupBack() {
        val c = launch()
        val a = c.get()
        assertEquals("Let Murmur hear you", heading(a))
        mic(); aSecond()
        assertEquals("Show the bubble over other apps", heading(a))
        assertEquals(emptyList<Step>(), app.settings.firstRun)
        val state = Bundle(); c.pause().stop().saveInstanceState(state).destroy()
        FirstRunActivity.blocked = false; FirstRunActivity.away = null
        val b = launch(state).get()
        assertEquals("the process ended meanwhile", "Show the bubble over other apps", heading(b))
        tap(b, "Skip")
        assertEquals("Let Murmur type for you", heading(b))
        @Suppress("DEPRECATION") b.onBackPressed(); idle()
        assertEquals("Show the bubble over other apps", heading(b))
        tap(b, "Skip"); tap(b, "Skip")
        assertTrue(b.isFinishing)
        assertEquals(emptyList<Step>(), app.settings.firstRun)
        while (shadowOf(b).nextStartedActivity != null) Unit // Android's own questions
        val home = Robolectric.buildActivity(MainActivity::class.java).also { open += it }.setup().get()
        assertNull(shadowOf(home).nextStartedActivity)
    }

    @Test fun backLeavesOnlyThisPage() {
        val a = launch().get()
        walk(a.window.decorView).first { it.contentDescription == "Back" }.performClick(); idle()
        assertTrue(a.isFinishing)
    }

    /** Battery and notifications don't keep a dictation from working: the Bubble page has them. */
    @Test fun withNothingMissingItCloses() {
        mic(); overlay(); accessibility()
        val c = Robolectric.buildActivity(FirstRunActivity::class.java, SetupEntry.finishIntent(ctx)).create()
        assertTrue(c.get().isFinishing)
        assertNull(shadowOf(c.get()).nextStartedActivity)
    }

    @Test fun itFitsTheLargestFont() {
        UiTestKit.Look.DARK_LARGEST.use {
            val a = launch().get()
            repeat(3) {
                UiTestKit.assertTouchTargets(a, heading(a))
                for (v in walk(a.window.decorView).filterIsInstance<TextView>().filter { visible(it) && it.text.isNotEmpty() }) {
                    assertEquals("${v.text}", 0, (0 until v.layout.lineCount).sumOf { v.layout.getEllipsisCount(it) })
                }
                tap(a, "Skip")
            }
        }
    }
}
