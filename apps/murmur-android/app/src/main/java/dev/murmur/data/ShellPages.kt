package dev.murmur.data

import dev.murmur.core.ServerModelNames
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.roundToLong

/**
 * The app shell (ui/MainActivity, docs/design/app-design/AndroidHome / AndroidNav / AndroidDrawer):
 * bottom-navigation model, the Home tab's card lines and the drawer's lines. Formatting only; the
 * activity reads the stores and hands the values in.
 */
object ShellPages {
    /** Bottom navigation, in AndroidNav.dc.html order. */
    enum class Tab(val label: String) { HOME("Home"), DICTIONARY("Dictionary"), STYLE("Style"), SNIPPETS("Snippets") }

    /** The app's name: Home top bar, drawer title. */
    const val APP_NAME = "Murmur"

    /** The project page: Help in the drawer and Settings → About's source row open it. */
    const val PROJECT_URL = "https://github.com/bashycodes/murmur"

    /**
     * Settings → About: under the build line ([AppBuild.label], "Version 1.3.0 (hybrid) · abc1234", D26),
     * a row that opens [PROJECT_URL]. TalkBack gets [SOURCE_DESCRIPTION]: the arrow alone does not say it leaves the app.
     */
    const val SOURCE_TITLE = "Source on GitHub"
    const val SOURCE_DESCRIPTION = "$SOURCE_TITLE, opens in your browser"

    /** Home shows this many recent dictations; History (drawer) has them all. */
    const val HOME_LIMIT = 100

    fun tabOf(name: String?): Tab = Tab.entries.firstOrNull { it.name == name } ?: Tab.HOME

    /** The router's sentences (Windows shows them too) and this app's before its Functions and Engines pages went: old text to new. */
    private val OLD_PATHS = listOf(
        Regex(""" has no engine chosen\. Pick one in Settings [›→] Functions""") to " is off. Choose where it runs in Settings",
        Regex(""" — pick OpenRouter again in Settings [›→] Functions""") to ". Pick it again in Settings",
        Regex("""set up an engine in Settings [›→] Engines and choose it in Settings [›→] Functions""") to "choose where it runs in Settings",
        Regex("""Settings [›→] (?:Functions|Engines)(?: [›→] (?:This phone|Murmur server|AI server|OpenRouter))?""") to "Settings",
    )

    /** [text] with today's pages in it: a sentence from the router, or a reason an older version saved. */
    fun uiPath(text: String): String = OLD_PATHS.fold(text) { t, (old, new) -> t.replace(old, new) }

    // ---- numbers ----

    /** Drawer stat numbers: 950, 1K, 9.4K, 12K, 1.3M (one decimal below 10, none above). */
    fun compact(n: Long): String {
        if (n < 1_000) return n.coerceAtLeast(0).toString()
        val units = listOf(1_000L to "K", 1_000_000L to "M", 1_000_000_000L to "B")
        for ((i, u) in units.withIndex()) {
            val (div, suffix) = u
            val v = n.toDouble() / div
            val text = if (v < 9.95) {
                val tenth = (v * 10).roundToLong()
                if (tenth % 10 == 0L) "${tenth / 10}" else "${tenth / 10}.${tenth % 10}"
            } else v.roundToLong().toString()
            // 999 950 rounds to "1000K": that is the next unit.
            val rolled = text.toDoubleOrNull()?.let { it >= 1_000 } == true && i < units.size - 1
            if (!rolled) return text + suffix
        }
        return n.toString()
    }

    /** The drawer's three stats (words / wpm / day streak), as the design's stat card shows them. */
    fun stats(s: Insights.Summary): List<Pair<String, String>> = listOf(
        compact(s.totalWords) to "words",
        (s.avgWpm?.roundToLong() ?: 0L).toString() to "wpm",
        s.currentStreak.toString() to "day streak",
    )

    // ---- drawer ----

    /** Permissions row badge: "2 to fix" (missing steps that have an action), null when all is done. */
    fun toFix(rows: List<SetupChecklist.Row>): String? {
        val n = fixable(rows).size
        return if (n == 0) null else "$n to fix"
    }

    /** Permissions row subtitle: which steps are missing ("Microphone"; "Microphone, Accessibility service"), "" when none. */
    fun missing(rows: List<SetupChecklist.Row>): String = fixable(rows).joinToString(", ") { it.title }

    private fun fixable(rows: List<SetupChecklist.Row>) = rows.filter { !it.ok && it.action != null }

    /** Permissions progress bar: share of rows done (0..1). */
    fun doneFraction(rows: List<SetupChecklist.Row>): Float = if (rows.isEmpty()) 1f else rows.count { it.ok }.toFloat() / rows.size

    /** The step the Permissions page puts first, in its own card with a filled button: the first missing required one. */
    fun featured(rows: List<SetupChecklist.Row>): SetupChecklist.Row? =
        rows.firstOrNull { !it.ok && it.action != null && it.need == SetupChecklist.Need.REQUIRED }

    fun versionLine(version: String) = "$APP_NAME $version"

    /** Status dot of an engine line: green = on the phone / the Murmur server, glow = cloud, grey = off, red = disabled or not set up. */
    enum class Dot { OK, CLOUD, OFF, BAD }

    /** A drawer engine line; tapping it opens Settings at [page], on function [fn]'s page when set (D193). */
    data class EngineLine(val label: String, val text: String, val dot: Dot, val page: SettingsPages.Page, val fn: Functions.Fn? = null) {
        /** One TalkBack phrase. */
        val description: String get() = "$label: $text"
    }

    /**
     * The drawer's Speech to text line: Functions' engine and model ([FunctionStatus.text]). Red when
     * it can't run (Off, no phone model, server not set up); glow on OpenRouter. Opens Functions › Speech to text (D178, D193).
     */
    fun speechLine(d: DevSettings, phoneReady: Boolean, server: ServerModelNames = ServerModelNames()): EngineLine {
        val dot = when (Functions.engine(d, Functions.Fn.SPEECH) ?: Functions.Engine.OFF) {
            Functions.Engine.OFF, Functions.Engine.OWN_AI -> Dot.BAD
            Functions.Engine.DEVICE -> if (phoneReady) Dot.OK else Dot.BAD
            Functions.Engine.SERVER -> if (d.serverConfigured) Dot.OK else Dot.BAD
            Functions.Engine.OPENROUTER -> Dot.CLOUD
        }
        return EngineLine("Speech to text", FunctionStatus.text(Functions.Fn.SPEECH, d, server), dot, SettingsPages.Page.FUNCTIONS, Functions.Fn.SPEECH)
    }

    /**
     * The drawer's AI cleanup line ([FunctionStatus.text]): grey when Off, glow on a cloud engine,
     * red on a server not set up or this phone without an AI model ([phoneAi]). Opens Functions › AI cleanup (D193).
     */
    fun cleanupLine(d: DevSettings, server: ServerModelNames = ServerModelNames(), phoneAi: Boolean = true): EngineLine {
        val dot = when (Functions.engine(d, Functions.Fn.CLEANUP) ?: Functions.Engine.OFF) {
            Functions.Engine.OFF -> Dot.OFF
            Functions.Engine.OWN_AI, Functions.Engine.OPENROUTER -> Dot.CLOUD
            Functions.Engine.SERVER -> if (d.serverConfigured) Dot.OK else Dot.BAD
            Functions.Engine.DEVICE -> if (phoneAi) Dot.OK else Dot.BAD
        }
        return EngineLine("AI cleanup", FunctionStatus.text(Functions.Fn.CLEANUP, d, server), dot, SettingsPages.Page.FUNCTIONS, Functions.Fn.CLEANUP)
    }

    /**
     * Drawer features the design has no slot for, in the second card (UX A14: Speech model and Server &
     * diagnostics live in Settings only; the quick note is pinned on top of Notes). [BUBBLE] is a switch.
     */
    enum class Extra(val title: String, val subtitle: String) {
        NOTES("Notes", "Saved notes"),
        INSIGHTS("Insights", "Words, speed, streaks and top apps"),
        HISTORY("History", "Every saved dictation"),
        CALLS("Calls", "Transcribe a call recording"),
        PLUGINS("Plugins", ""),
        BUBBLE("Bubble", "Shown over other apps"),
    }

    // ---- Home ----

    /** Where a dictation ran, for its route tag ([HistoryRow.route]); null = unknown (no tag). */
    enum class RouteKind { PHONE, SERVER, CLOUD }

    fun route(r: HistoryRow): RouteKind? = when (r.route) {
        "local" -> RouteKind.PHONE
        "remote" -> RouteKind.SERVER
        "cloud" -> RouteKind.CLOUD
        else -> null
    }

    /** A4: the route most of [rows] ran on (ties: the newest's); Home tags only the cards that differ. */
    fun usualRoute(rows: List<HistoryRow>): RouteKind? =
        rows.mapNotNull(::route).groupingBy { it }.eachCount().maxByOrNull { it.value }?.key

    /** The card's text: what was inserted (formatted), else [FailReason.noText]. */
    fun cardText(r: HistoryRow): String = HistoryView.text(r, raw = false).trim()

    private val MONTH_DAY = DateTimeFormatter.ofPattern("MMM d", Locale.ENGLISH)
    private val MONTH_DAY_YEAR = DateTimeFormatter.ofPattern("MMM d, yyyy", Locale.ENGLISH)

    /** Card time: "9:37am" today, "Oct 28, 6:55pm" before; [time] is the clock time as the phone formats it. */
    fun cardTime(createdAt: Long, now: Long, time: String, zone: ZoneId = ZoneId.systemDefault()): String {
        val day = Instant.ofEpochMilli(createdAt).atZone(zone).toLocalDate()
        val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
        return when {
            day == today -> time
            day.year == today.year -> "${day.format(MONTH_DAY)}, $time"
            else -> "${day.format(MONTH_DAY_YEAR)}, $time"
        }
    }

    /** Peach callout from a [SetupChecklist.Banner] text: bold lead sentence + the rest ("Dictation can't start yet." / "Allow …"). */
    fun callout(text: String): Pair<String, String> {
        val i = text.indexOf(": ")
        if (i < 0) return "" to text
        return text.substring(0, i) + "." to text.substring(i + 2).replaceFirstChar { it.uppercase() }
    }

    /** What still blocks dictation, for a page that opens Permissions (Home, the first-run setup's last step); null = nothing. */
    fun permissionsCallout(s: SetupChecklist.State): Pair<String, String>? =
        SetupChecklist.banner(s)?.takeIf { it.blocking }?.let { callout(it.text) }?.let { (lead, text) -> lead to text.replace(" below.", " in Permissions.") }
}
