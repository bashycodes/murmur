package dev.murmur.ui

import android.app.Activity
import dev.murmur.MurmurApp
import dev.murmur.data.HistoryRow
import dev.murmur.data.Retention
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** D241: Home, History and the detail page say that a dictation failed and why. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class FailedRowUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val why = "Speech to text is set to OpenRouter, which has no zero-retention provider for this model."
    private var failed = 0L

    @Before fun rows() {
        UiTestKit.pastFirstRun()
        val now = System.currentTimeMillis()
        fun add(ago: Long, status: String, text: String = "", reason: String? = null, route: String? = "cloud") =
            app.history.add(HistoryRow(0, now - ago, "com.example.chat", status, text, text, text.isNotEmpty(), 1_500, fallbackReason = reason, route = route), Retention.KEEP)!!
        add(4_000, "FORMATTED", "Water the plants tonight.")
        add(3_000, "EMPTY")
        add(2_000, "ERROR") // saved before D241
        failed = add(1_000, "ERROR", reason = why)
    }

    @After fun clear() { app.history.clear(); RuntimeEnvironment.setFontScale(1f) }

    private fun <T : Activity> settle(a: T, ready: (T) -> Boolean): T {
        repeat(200) { idle(); if (ready(a)) return a; Thread.sleep(10) }
        idle(); return a
    }

    private fun home() = settle(Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()) { (it.tab(dev.murmur.data.ShellPages.Tab.HOME) as HomeTab).loaded }
    private fun list() = settle(Robolectric.buildActivity(HistoryActivity::class.java).setup().visible().get()) { "Water the plants tonight." in texts(it) }
    private fun detail() = settle(Robolectric.buildActivity(HistoryActivity::class.java, HistoryActivity.detailIntent(ctx, failed)).setup().visible().get()) { HistoryActivity.TECHNICAL in texts(it) }

    @Test fun homeAndTheListSayWhyAndOnlyTheEmptyRowSaysNoSpeech() {
        for (a in listOf(home(), list())) {
            val t = texts(a)
            assertEquals("$t", 1, t.count { it == "Not transcribed. $why" })
            assertEquals("$t", 1, t.count { it == "Not transcribed" })
            assertEquals("$t", 1, t.count { it == "(no speech)" })
        }
    }

    @Test fun theDetailPageSaysWhyAndOffersNoTextToCorrect() {
        val t = texts(detail().also { UiTestKit.rowTitled(it, HistoryActivity.TECHNICAL).performClick(); idle() })
        assertTrue("$t", "Not transcribed. $why" in t)
        assertFalse("$t", "(no speech)" in t || HistoryActivity.CORRECT in t)
        assertFalse("no AI cleanup note: $t", t.any { "AI result" in it })
    }

    private fun draw(theme: String) {
        UiTestKit.shot(home(), "failed-row-reason", "home-$theme.png")
        UiTestKit.shot(list(), "failed-row-reason", "history-$theme.png")
        UiTestKit.shot(detail(), "failed-row-reason", "detail-$theme.png")
    }

    @Test fun drawLight() = draw("light")
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDark() = draw("dark")
    @Test fun drawLightLargest() { RuntimeEnvironment.setFontScale(2f); draw("light-largest") }
    @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDarkLargest() { RuntimeEnvironment.setFontScale(2f); draw("dark-largest") }
}
