package dev.murmur.data

import dev.murmur.data.ShellPages.Dot
import dev.murmur.data.ShellPages.Extra
import dev.murmur.data.ShellPages.RouteKind
import dev.murmur.data.ShellPages.Tab
import dev.murmur.health.AccessibilityHealth.Status
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset

/** App shell: bottom-nav model, drawer lines (stats, engines, "N to fix", extras) and Home card lines. */
class ShellPagesTest {

    @Test fun bottomNavHasFourTabsInOrder() {
        assertEquals(listOf("Home", "Dictionary", "Plugins", "Settings"), Tab.entries.map { it.label })
        for (t in Tab.entries) assertEquals(t, ShellPages.tabOf(t.name))
        assertEquals("Style is in Settings now", Tab.SETTINGS, ShellPages.tabOf("STYLE"))
        assertEquals("snippets are listed on Dictionary", Tab.DICTIONARY, ShellPages.tabOf("SNIPPETS"))
        assertEquals(Tab.HOME, ShellPages.tabOf(null))
        assertEquals(Tab.HOME, ShellPages.tabOf("gone"))
    }

    @Test fun compactNumbersLikeTheDrawerStats() {
        val cases = mapOf(
            0L to "0", 7L to "7", 999L to "999", 1_000L to "1K", 1_049L to "1K", 1_050L to "1.1K", 9_400L to "9.4K", 9_449L to "9.4K",
            9_960L to "10K", 12_345L to "12K", 999_499L to "999K", 999_950L to "1M", 1_250_000L to "1.3M", 42_000_000L to "42M",
            3_000_000_000L to "3B", -5L to "0",
        )
        for ((n, want) in cases) assertEquals("$n", want, ShellPages.compact(n))
    }

    private fun summary(words: Long, wpm: Double?, streak: Int) = Insights.Summary(
        totalWords = words, weekWords = 0, dictations = 0, totalMs = 0, avgWpm = wpm, currentStreak = streak, longestStreak = streak,
        typingWpm = 40.0, savedMinutes = 0.0, topApps = emptyList(), last7 = emptyList(), since = null,
    )

    @Test fun drawerStatsAreWordsWpmAndStreak() {
        assertEquals(listOf("9.4K" to "words", "121" to "wpm", "6" to "day streak"), ShellPages.stats(summary(9_400, 120.6, 6)))
        assertEquals(listOf("0" to "words", "0" to "wpm", "0" to "day streak"), ShellPages.stats(summary(0, null, 0)))
    }

    private val allOk = SetupChecklist.State(mic = true, overlay = true, a11y = Status.OK, batteryExempt = true, notifications = true)

    @Test fun permissionsBadgeCountsStepsThatCanBeFixed() {
        assertNull(ShellPages.toFix(SetupChecklist.rows(allOk)))
        assertEquals("1 to fix", ShellPages.toFix(SetupChecklist.rows(allOk.copy(a11y = Status.DISABLED))))
        assertEquals("3 to fix", ShellPages.toFix(SetupChecklist.rows(allOk.copy(mic = false, batteryExempt = false, notifications = false))))
        // Connecting has no action: nothing to fix (yet).
        assertNull(ShellPages.toFix(SetupChecklist.rows(allOk.copy(a11y = Status.STARTING))))
    }

    @Test fun permissionsProgressAndFeaturedStep() {
        val rows = SetupChecklist.rows(allOk.copy(a11y = Status.DISABLED, batteryExempt = false))
        assertEquals(0.6f, ShellPages.doneFraction(rows), 0.001f)
        assertEquals(SetupChecklist.Item.ACCESSIBILITY, ShellPages.featured(rows)?.item)
        // Only a recommended step missing: no featured card.
        assertNull(ShellPages.featured(SetupChecklist.rows(allOk.copy(batteryExempt = false))))
        assertEquals(1f, ShellPages.doneFraction(SetupChecklist.rows(allOk)), 0f)
    }

    @Test fun calloutSplitsTheBannerIntoLeadAndText() {
        assertEquals(
            "Dictation can't start yet." to "Allow Accessibility service below.",
            ShellPages.callout("Dictation can't start yet: allow Accessibility service below."),
        )
        assertEquals("" to "Plain text", ShellPages.callout("Plain text"))
    }

    @Test fun permissionsRowNamesWhatIsMissing() {
        assertEquals("", ShellPages.missing(SetupChecklist.rows(allOk)))
        assertEquals("Accessibility service", ShellPages.missing(SetupChecklist.rows(allOk.copy(a11y = Status.DISABLED))))
        assertEquals("Microphone, Display over other apps", ShellPages.missing(SetupChecklist.rows(allOk.copy(mic = false, overlay = false))))
        // Re-read after a grant (drawer refill on return): the count and the name go away.
        val before = allOk.copy(mic = false)
        assertEquals("1 to fix" to "Microphone", ShellPages.toFix(SetupChecklist.rows(before)) to ShellPages.missing(SetupChecklist.rows(before)))
        val after = before.copy(mic = true)
        assertNull(ShellPages.toFix(SetupChecklist.rows(after)))
        assertEquals("", ShellPages.missing(SetupChecklist.rows(after)))
    }

    private val speechPage = SettingsPages.Page.FUNCTIONS
    private val cleanupPage = SettingsPages.Page.FUNCTIONS

    private fun fns(vararg m: Pair<Functions.Fn, Functions.Engine>) = DevSettings.defaults().copy(host = "100.64.0.10", functions = m.toMap())

    @Test fun engineLinesFollowFunctions() {
        // A1: the drawer reads the Functions map, so it says what Functions says.
        val or = fns(Functions.Fn.SPEECH to Functions.Engine.SERVER, Functions.Fn.CLEANUP to Functions.Engine.OPENROUTER)
        assertEquals(
            ShellPages.EngineLine("Speech to text", "Murmur server", Dot.OK, speechPage, Functions.Fn.SPEECH),
            ShellPages.speechLine(or, phoneReady = true),
        )
        val cleanup = ShellPages.cleanupLine(or)
        assertEquals("OpenRouter · " + or.cloud.cleanup.model.substringAfter('/') to Dot.CLOUD, cleanup.text to cleanup.dot)
        assertEquals(cleanupPage, cleanup.page); assertEquals(Functions.Fn.CLEANUP, cleanup.fn)
        // Never the old "(rules if it fails)" chain.
        assertFalse("rules" in cleanup.text)
        assertEquals("Off" to Dot.OFF, ShellPages.cleanupLine(fns(Functions.Fn.CLEANUP to Functions.Engine.OFF)).let { it.text to it.dot })
        assertEquals("This phone" to Dot.OK, ShellPages.cleanupLine(fns(Functions.Fn.CLEANUP to Functions.Engine.DEVICE)).let { it.text to it.dot })
        // This phone without an imported AI model can't clean: red, like speech without a model.
        assertEquals(Dot.BAD, ShellPages.cleanupLine(fns(Functions.Fn.CLEANUP to Functions.Engine.DEVICE), phoneAi = false).dot)
    }

    @Test fun speechLineIsRedWhenItCantRun() {
        assertEquals(Dot.BAD, ShellPages.speechLine(DevSettings.defaults(), true).dot) // no choice = Off
        assertEquals(Dot.BAD, ShellPages.speechLine(fns(Functions.Fn.SPEECH to Functions.Engine.DEVICE), phoneReady = false).dot)
        assertEquals(Dot.OK, ShellPages.speechLine(fns(Functions.Fn.SPEECH to Functions.Engine.DEVICE), phoneReady = true).dot)
        assertEquals(Dot.BAD, ShellPages.speechLine(fns(Functions.Fn.SPEECH to Functions.Engine.SERVER).copy(host = ""), true).dot)
        assertEquals(Dot.CLOUD, ShellPages.speechLine(fns(Functions.Fn.SPEECH to Functions.Engine.OPENROUTER), true).dot)
    }

    @Test fun versionLine() {
        assertEquals("Murmur 0.6.0", ShellPages.versionLine("0.6.0"))
    }

    /** Settings → About: version + commit, then the source row (no byline). */
    @Test fun aboutNamesTheBuildAndLinksTheSource() {
        val build = AppBuild(version = "1.3.0", code = 10300, build = "abc1234", full = "1.3.0+abc1234")
        assertEquals("Version 1.3.0 · abc1234", build.label())
        assertEquals("Version 1.3.0 · abc1234-dirty", build.copy(build = "abc1234-dirty").label())
        assertEquals("Source on GitHub", ShellPages.SOURCE_TITLE)
        assertEquals("Source on GitHub, opens in your browser", ShellPages.SOURCE_DESCRIPTION)
        assertEquals("https://github.com/bashycodes/murmur", ShellPages.PROJECT_URL)
        assertEquals(false, listOf(build.label(), ShellPages.SOURCE_TITLE, ShellPages.SOURCE_DESCRIPTION).any { " by " in it })
    }

    private fun row(route: String?, final: String = "Hi", asr: String = "hi") =
        HistoryRow(1, 0, "app", "FORMATTED", asr, final, true, 0, route = route)

    @Test fun homeCardRouteAndText() {
        assertEquals(RouteKind.PHONE, ShellPages.route(row("local")))
        assertEquals(RouteKind.SERVER, ShellPages.route(row("remote")))
        assertEquals(RouteKind.CLOUD, ShellPages.route(row("cloud")))
        assertNull(ShellPages.route(row(null)))
        assertEquals("Hi", ShellPages.cardText(row(null)))
        assertEquals("hi", ShellPages.cardText(row(null, final = "")))
        assertEquals("(no speech)", ShellPages.cardText(row(null, final = "  ", asr = "")))
    }

    @Test fun homeCardTimeIsTheClockTodayAndTheDateBefore() {
        val zone: ZoneId = ZoneOffset.UTC
        fun at(y: Int, mo: Int, d: Int, h: Int) = LocalDateTime.of(y, mo, d, h, 0).atZone(zone).toInstant().toEpochMilli()
        val now = at(2026, 10, 30, 12)
        assertEquals("9:37am", ShellPages.cardTime(at(2026, 10, 30, 9), now, "9:37am", zone))
        assertEquals("Oct 28, 6:55pm", ShellPages.cardTime(at(2026, 10, 28, 18), now, "6:55pm", zone))
        assertEquals("Dec 31, 2025, 18:55", ShellPages.cardTime(at(2025, 12, 31, 18), now, "18:55", zone))
    }

    /** A4: the route most rows ran on; ties go to the newest row's. */
    @Test fun usualRouteIsTheMostCommon() {
        fun r(route: String?) = HistoryRow(0, 0, null, "FORMATTED", "a", "a", true, 1_000, route = route)
        assertEquals(ShellPages.RouteKind.SERVER, ShellPages.usualRoute(listOf(r("local"), r("remote"), r("remote"), r(null))))
        assertEquals(ShellPages.RouteKind.PHONE, ShellPages.usualRoute(listOf(r("local"), r("remote"))))
        assertEquals(null, ShellPages.usualRoute(listOf(r(null))))
    }
}
