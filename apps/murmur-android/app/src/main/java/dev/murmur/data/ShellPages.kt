package dev.murmur.data

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.roundToLong

/**
 * The app shell (ui/MainActivity, docs/design/app-design/AndroidHome / AndroidNav): bottom-navigation
 * model and the Home tab's card lines. Formatting only; the
 * activity reads the stores and hands the values in.
 */
object ShellPages {
    /** Bottom navigation, in order. */
    enum class Tab(val label: String) { HOME("Home"), DICTIONARY("Dictionary"), PLUGINS("Plugins"), SETTINGS("Settings") }

    /** The app's name: Home's top bar. */
    const val APP_NAME = "Murmur"

    /** The project page: About Murmur's Help row opens it. */
    const val PROJECT_URL = "https://github.com/bashycodes/murmur"

    /** The tab an intent names; Style is a page of Settings now, and the snippets are on Dictionary. */
    fun tabOf(name: String?): Tab = when (name) {
        "STYLE" -> Tab.SETTINGS
        "SNIPPETS" -> Tab.DICTIONARY
        else -> Tab.entries.firstOrNull { it.name == name } ?: Tab.HOME
    }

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

    /** Insights' numbers: 950, 1K, 9.4K, 12K, 1.3M (one decimal below 10, none above). */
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

    /** Insights' three stats (words / wpm / day streak), as the design's stat card shows them. */
    fun stats(s: Insights.Summary): List<Pair<String, String>> = listOf(
        compact(s.totalWords) to "words",
        (s.avgWpm?.roundToLong() ?: 0L).toString() to "wpm",
        s.currentStreak.toString() to "day streak",
    )

    /** The missing required steps, which "Dictation isn't ready" on Home follows; one that is still connecting has nothing to tap. */
    fun missing(rows: List<SetupChecklist.Row>): List<SetupChecklist.Row> =
        rows.filter { !it.ok && it.action != null && it.need == SetupChecklist.Need.REQUIRED }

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

    private val MONTH_DAY = DateTimeFormatter.ofPattern("MMM d", Locale.ENGLISH)
    private val MONTH_DAY_YEAR = DateTimeFormatter.ofPattern("MMM d, yyyy", Locale.ENGLISH)

    /** The time of a dictation's version: "9:37am" today, "Oct 28, 6:55pm" before; [time] is the clock time as the phone formats it. */
    fun cardTime(createdAt: Long, now: Long, time: String, zone: ZoneId = ZoneId.systemDefault()): String {
        val day = Instant.ofEpochMilli(createdAt).atZone(zone).toLocalDate()
        val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
        return when {
            day == today -> time
            day.year == today.year -> "${day.format(MONTH_DAY)}, $time"
            else -> "${day.format(MONTH_DAY_YEAR)}, $time"
        }
    }
}
