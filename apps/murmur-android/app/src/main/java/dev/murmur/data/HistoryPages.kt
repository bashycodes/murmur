package dev.murmur.data

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale

/**
 * Home's saved dictations (ui/HomeTab: cards grouped by day) and the page of one
 * (ui/HistoryActivity). Search and raw-vs-formatted text stay in [HistoryView]; this only formats.
 */
object HistoryPages {
    data class Group(val label: String, val rows: List<HistoryRow>)

    /** Lists this long get a search field (same as Dictionary & snippets). */
    const val SEARCH_FROM = DictionaryPages.SEARCH_FROM

    private val WEEKDAY = DateTimeFormatter.ofPattern("EEEE", Locale.ENGLISH)
    private val THIS_YEAR = DateTimeFormatter.ofPattern("EEE, MMM d", Locale.ENGLISH)
    private val OTHER_YEAR = DateTimeFormatter.ofPattern("EEE, MMM d, yyyy", Locale.ENGLISH)

    fun dayLabel(day: LocalDate, today: LocalDate): String {
        val ago = ChronoUnit.DAYS.between(day, today)
        return when {
            ago == 0L -> "Today"
            ago == 1L -> "Yesterday"
            ago in 2..6 -> day.format(WEEKDAY)
            day.year == today.year -> day.format(THIS_YEAR)
            else -> day.format(OTHER_YEAR)
        }
    }

    /** [rows] newest first (as [HistoryStore.recent] returns them); keeps that order. */
    fun groupByDay(rows: List<HistoryRow>, now: Long, zone: ZoneId = ZoneId.systemDefault()): List<Group> {
        val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
        val groups = LinkedHashMap<LocalDate, MutableList<HistoryRow>>()
        for (r in rows) groups.getOrPut(Instant.ofEpochMilli(r.createdAt).atZone(zone).toLocalDate()) { ArrayList() } += r
        return groups.map { (day, list) -> Group(dayLabel(day, today), list) }
    }

    /** Row title: the first non-blank line of what the row shows. */
    fun title(r: HistoryRow, raw: Boolean): String =
        HistoryView.text(r, raw).lineSequence().map { it.trim() }.first { it.isNotEmpty() }

    /** A card's text: everything the row shows (formatted, or raw with [raw]), else [FailReason.noText]. */
    fun cardText(r: HistoryRow, raw: Boolean): String = HistoryView.text(r, raw).trim()

    /** A card's TalkBack text: "text. 9:37 AM · app, Murmur server, AI cleaned, Not typed in. Tap to copy.". */
    fun cardDescription(text: String, meta: String, route: String?, outcome: String, flag: String?): String =
        (if (text.trimEnd().lastOrNull() in SENTENCE_END) "$text " else "$text. ") + listOfNotNull(meta, route, outcome.ifEmpty { null }, flag).joinToString(", ")

    private val SENTENCE_END = setOf('.', '!', '?', '…')

    /** What was typed (D90's translation too), else [HistoryView.text]: Home's card, and the page of one dictation. */
    fun shown(r: HistoryRow): String = (r.transformed ?: HistoryView.text(r, raw = false)).trim()

    /** What the speech engine heard (a command's instruction), when it says something [HistoryView.text] doesn't; else null. */
    fun heard(r: HistoryRow): String? = r.asrText.trim().takeIf { it.isNotEmpty() && it != HistoryView.text(r, raw = false).trim() }

    fun app(r: HistoryRow): String = r.appId?.takeIf { it.isNotBlank() } ?: "Unknown app"

    /** [time] = the row's time as the phone formats it (12 / 24 h). */
    fun meta(r: HistoryRow, time: String) = "$time · ${app(r)}"

    /** Where it was transcribed, from [HistoryRow.route] (router engine); null when unknown. */
    fun routeLabel(r: HistoryRow): String? = when (r.route) {
        "local" -> "Phone"
        "remote" -> "Murmur server"
        "cloud" -> "Cloud"
        else -> null
    }

    /** The engine outcome badge, prefixed with the route when the row has it: "Murmur server · AI cleaned". */
    fun badge(r: HistoryRow): String = listOfNotNull(routeLabel(r), HistoryView.label(r)).joinToString(" · ")

    /**
     * What Copy puts on the clipboard: the saved text ([CommitResult.historyText] at save time,
     * line breaks included), or what was typed instead of it (D90's translation). The
     * "Dictation not inserted" notification copies the same text.
     */
    fun copyText(r: HistoryRow): String = r.transformed ?: if (!r.isCommand && !hasText(r)) "" else HistoryView.text(r, raw = false)

    /** The row has words of its own, not a placeholder or the reason it failed. */
    fun hasText(r: HistoryRow) = r.finalText.isNotBlank() || r.asrText.isNotBlank()

    /**
     * Dictated but never reached the field (switched fields, protected target, paste failed):
     * worth recovering. [HistoryRow.inserted] decides (rows saved before v3 have no outcome);
     * [reason] says why from [HistoryRow.insertOutcome].
     */
    fun notInserted(r: HistoryRow) = !wasInserted(r) && hasText(r) && !pluginDone(r) &&
        runCatching { dev.murmur.core.CommitStatus.valueOf(r.status) }.getOrNull().let {
            it == dev.murmur.core.CommitStatus.FORMATTED || it == dev.murmur.core.CommitStatus.RAW_TRANSCRIPT
        }

    /** Typed in when it was dictated, or later with the bubble's ✓, which only sets the outcome. */
    fun wasInserted(r: HistoryRow) = r.inserted || r.insertOutcome == dev.murmur.debug.InsertOutcome.INSERTED

    /** A plugin sent it or showed it: it was never meant for a field. */
    private fun pluginDone(r: HistoryRow) =
        r.insertOutcome == dev.murmur.debug.InsertOutcome.PLUGIN_SENT || r.insertOutcome == dev.murmur.debug.InsertOutcome.PLUGIN_SHOWN

    const val NOT_TYPED = "Not typed in. Tap to copy."

    fun flag(r: HistoryRow): String? = if (notInserted(r)) NOT_TYPED else null

    /** Why it was not inserted ([HistoryRow.insertOutcome]); null when inserted or unknown. */
    fun reason(r: HistoryRow): String? = if (wasInserted(r)) null else reasonOf(r.insertOutcome)

    /** Why a dictation with [outcome] was not inserted; null when unknown. */
    fun reasonOf(outcome: String?): String? = when (outcome) {
        dev.murmur.debug.InsertOutcome.TARGET_CHANGED -> "You switched apps"
        dev.murmur.debug.InsertOutcome.TARGET_PROTECTED -> "Protected field"
        dev.murmur.debug.InsertOutcome.PASTE_FAILED -> "Couldn't paste"
        dev.murmur.debug.InsertOutcome.PLUGIN_FAILED -> "The plugin didn't send it"
        dev.murmur.debug.InsertOutcome.NO_FIELD -> "No text field"
        else -> null
    }

    /** Per-stage timings (INSTALL.md device latency checklist reads them on the detail page). */
    fun timings(r: HistoryRow): String = buildList {
        if (r.audioMs > 0) add("${r.audioMs / 100 / 10.0} s audio")
        if (r.asrMs > 0) add("speech ${r.asrMs} ms")
        if (r.llmMs > 0) add("AI ${r.llmMs} ms")
        if (r.totalMs > 0) add("total ${r.totalMs} ms")
        LlmOutcome.label(r.cleanupReason)?.let { add(it) }
    }.joinToString(" · ")

    const val NOT_RECORDED = "Not recorded"

    private val LEVELS = mapOf("none" to "None", "light" to "Light", "medium" to "Medium", "high" to "High")
    private val STYLES = mapOf("formal" to "Formal", "casual" to "Casual", "very_casual" to "Very casual", "excited" to "Excited")

    /**
     * D131: the detail page's "how it was made" rows. Rows saved before v7 (or values the result
     * did not report) read [NOT_RECORDED].
     */
    fun details(r: HistoryRow): List<Pair<String, String>> {
        return listOf<Pair<String, String>>(
            "Type" to when {
                r.isCommand -> "Command Mode"
                r.transform != null -> "Dictation, then ${r.transform}"
                r.insertOutcome == dev.murmur.debug.InsertOutcome.PLUGIN_SENT -> "Plugin: sent"
                r.insertOutcome == dev.murmur.debug.InsertOutcome.PLUGIN_SHOWN -> "Plugin: shown"
                r.insertOutcome == dev.murmur.debug.InsertOutcome.PLUGIN_FAILED -> "Plugin: failed"
                else -> "Dictation"
            },
            "Speech ran on" to (routeLabel(r) ?: NOT_RECORDED),
            "Speech model" to (r.sttModel ?: NOT_RECORDED),
            "AI cleanup model" to cleanupModel(r),
            "Cleanup level" to (r.cleanupLevel?.let { LEVELS[it] ?: it } ?: NOT_RECORDED),
            "Style" to (r.style?.let { STYLES[it] ?: it } ?: NOT_RECORDED),
            "Language" to (r.language?.let(::languageName) ?: NOT_RECORDED),
            "Words" to (if (hasText(r)) Insights.words(HistoryView.text(r, raw = false)) else 0).toString(),
        ).filter { it.second != NOT_RECORDED } // A15: rows with nothing to say stay hidden
    }

    /** "en" → "English"; a code Java doesn't know stays as it is. */
    fun languageName(code: String): String =
        java.util.Locale.forLanguageTag(code).getDisplayLanguage(java.util.Locale.ENGLISH).ifEmpty { code }

    /** A plugin sent, showed or failed to send it: "Inserted" says nothing there (A15). */
    fun pluginRan(r: HistoryRow) = pluginDone(r) || r.insertOutcome == dev.murmur.debug.InsertOutcome.PLUGIN_FAILED

    /**
     * A15: the detail page's one-line summary: what happened and how long it took
     * ("Auto sent it to Shopping list · 0.9 s", "Inserted · AI cleaned · 1.4 s"). A dictation that was not
     * typed in gets no word for it here: the row "Inserted" says so.
     */
    fun summary(r: HistoryRow, t: PluginTrace?): String {
        val noPick = if (t?.auto != null && t.auto.picked == null) "Auto found no plugin" else null
        val plugin = t?.takeIf { noPick == null && pluginRan(r) }?.let {
            val picked = it.auto?.picked
            val verb = when (r.insertOutcome) {
                dev.murmur.debug.InsertOutcome.PLUGIN_SENT -> "sent it to"
                dev.murmur.debug.InsertOutcome.PLUGIN_SHOWN -> "showed it with"
                else -> "couldn't send it to"
            }
            "${if (picked != null) "Auto " else ""}$verb ${picked ?: it.plugin}".replaceFirstChar(Char::uppercase)
        }
        val what = plugin ?: if (wasInserted(r) && !r.isCommand) "Inserted" else null
        return listOfNotNull(noPick, what, if (plugin == null) HistoryView.label(r) else null, seconds(r.totalMs)).joinToString(" · ")
    }

    /**
     * D131, same rule as Windows: the model whose text was used; "Not used" when the row was
     * recorded with a level and the text is not AI cleaned; else [NOT_RECORDED].
     */
    fun cleanupModel(r: HistoryRow): String = r.llmModel
        ?: if (r.cleanupLevel != null && !r.isCommand && r.status != dev.murmur.core.CommitStatus.FORMATTED.name) NOT_USED else NOT_RECORDED

    const val NOT_USED = "Not used"

    /**
     * D180: the detail page's "Plugin run" rows for [t]: the plugin, Auto's pick, the AI engine, then each
     * step with its outcome and time, the AI step's fields under it ("· name" → value).
     */
    fun pluginRun(t: PluginTrace): List<Pair<String, String>> = buildList {
        add("Plugin" to if (t.auto != null && t.auto.picked != null) "Auto → ${t.plugin}" else t.plugin)
        t.auto?.let { a ->
            add("Auto picked" to listOfNotNull(
                when {
                    a.error != null -> "Failed: ${ShellPages.uiPath(a.error)}"
                    a.picked != null -> a.picked
                    else -> "No plugin fitted: typed as a dictation"
                },
                seconds(a.ms),
            ).joinToString(" · "))
        }
        t.engine?.let { add("AI engine" to it) }
        for (s in t.steps) {
            add(s.label to listOfNotNull(if (s.ok) "OK" else "Failed" + (s.error?.let { ": ${ShellPages.uiPath(it)}" } ?: ""), seconds(s.ms)).joinToString(" · "))
            for ((k, v) in s.fields) add("· $k" to v)
        }
    }

    /** "0.8 s"; null for 0 (not timed). */
    private fun seconds(ms: Long): String? = if (ms <= 0) null else "${ms / 100 / 10.0} s"

    /** [kept]: [FunctionStatus.recordingsKept]. */
    fun summary(count: Int, kept: String): String = when (count) {
        0 -> "No dictations saved"
        1 -> "1 dictation"
        else -> "$count dictations"
    } + ". $kept"

    data class Empty(val title: String, val hint: String)

    fun empty(retention: Retention, query: String, total: Int): Empty {
        val q = query.trim()
        if (total > 0 && q.isNotEmpty()) return Empty("Nothing matches “$q”", "")
        return if (retention == Retention.NEVER) Empty("Dictations are not saved", "Change this in Settings › Privacy & backup.")
        else Empty("Nothing here yet", "Tap a text box in any app, then the bubble, and speak.")
    }
}
