package dev.murmur.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDateTime
import java.time.ZoneId

/** History list (grouped by day, one line per dictation) and its detail page. */
class HistoryPagesTest {
    private val zone = ZoneId.of("Europe/Berlin")
    private fun at(y: Int, mo: Int, d: Int, h: Int, mi: Int = 0) = LocalDateTime.of(y, mo, d, h, mi).atZone(zone).toInstant().toEpochMilli()
    private val now = at(2026, 10, 24, 15)

    private fun row(id: Long, t: Long, text: String = "hello there", inserted: Boolean = true, status: String = "RAW_TRANSCRIPT", app: String? = "com.whatsapp") =
        HistoryRow(id, t, app, status, text, text, inserted, 2_100, asrMs = 830, llmMs = 0, totalMs = 1_400)

    @Test fun groupsByCalendarDayNewestFirst() {
        val rows = listOf(
            row(1, at(2026, 10, 24, 14)), row(2, at(2026, 10, 24, 0, 5)),
            row(3, at(2026, 10, 23, 23, 59)),
            row(4, at(2026, 10, 20, 9)),
            row(5, at(2026, 9, 1, 9)),
            row(6, at(2025, 12, 31, 9)),
        )
        val g = HistoryPages.groupByDay(rows, now, zone)
        assertEquals(listOf("Today", "Yesterday", "Tuesday", "Tue, Sep 1", "Wed, Dec 31, 2025"), g.map { it.label })
        assertEquals(listOf(1L, 2L), g[0].rows.map { it.id })
        assertEquals(listOf(3L), g[1].rows.map { it.id })
        assertEquals(6, g.sumOf { it.rows.size })
    }

    @Test fun emptyListHasNoGroups() {
        assertEquals(emptyList<HistoryPages.Group>(), HistoryPages.groupByDay(emptyList(), now, zone))
    }

    @Test fun rowTitleIsTheFirstLine() {
        assertEquals("Dear Sam,", HistoryPages.title(row(1, now, "Dear Sam,\n\nThe slides are attached."), raw = false))
        assertEquals("(no speech)", HistoryPages.title(row(1, now, "", status = "EMPTY"), raw = false))
        assertEquals("first", HistoryPages.title(row(1, now, "\n  first\nsecond"), raw = false))
    }

    @Test fun cardTextIsTheWholeTextAndItsDescriptionOneSentence() {
        assertEquals("line one\nline two", HistoryPages.cardText(row(1, now, "  line one\nline two \n"), raw = false))
        assertEquals("Running late. 9:37 AM · com.whatsapp, Murmur server, Transcript",
            HistoryPages.cardDescription("Running late.", "9:37 AM · com.whatsapp", "Murmur server", "Transcript", null))
        assertEquals("Call me back. 9:37 AM · app, AI cleaned, Not inserted — tap to copy",
            HistoryPages.cardDescription("Call me back", "9:37 AM · app", null, "AI cleaned", "Not inserted — tap to copy"))
    }

    @Test fun metaLineHasTimeAndTargetApp() {
        assertEquals("14:00 · com.whatsapp", HistoryPages.meta(row(1, now), "14:00"))
        assertEquals("14:00 · Unknown app", HistoryPages.meta(row(1, now, app = null), "14:00"))
    }

    @Test fun badgeIsTheEngineOutcome() {
        assertEquals("Transcript", HistoryPages.badge(row(1, now)))
        assertEquals("AI cleaned", HistoryPages.badge(row(1, now, status = "FORMATTED")))
        assertEquals("Error", HistoryPages.badge(row(1, now, status = "nonsense")))
    }

    /** The recovery state: text that was dictated but never reached the field. */
    @Test fun notInsertedRowsOfferCopy() {
        val r = row(1, now, inserted = false)
        assertTrue(HistoryPages.notInserted(r))
        assertEquals("Not typed in. Tap to copy.", HistoryPages.flag(r))
        assertNull("typed in later, with the bubble's ✓", HistoryPages.flag(r.copy(insertOutcome = "inserted")))
        assertFalse(HistoryPages.notInserted(row(2, now)))
        assertNull(HistoryPages.flag(row(2, now)))
        // Nothing to recover from an empty or failed dictation.
        assertFalse(HistoryPages.notInserted(row(3, now, "", inserted = false, status = "EMPTY")))
        assertFalse(HistoryPages.notInserted(row(4, now, "", inserted = false, status = "ERROR")))
    }

    /** fix/route-order stores the insert outcome; the detail page says why it did not go in. */
    @Test fun reasonNamesTheInsertOutcome() {
        val r = row(1, now, inserted = false)
        assertEquals("You switched apps", HistoryPages.reason(r.copy(insertOutcome = "target_changed")))
        assertEquals("Protected field", HistoryPages.reason(r.copy(insertOutcome = "target_protected")))
        assertEquals("Couldn't paste", HistoryPages.reason(r.copy(insertOutcome = "paste_failed")))
        assertNull("rows saved before the outcome was stored", HistoryPages.reason(r))
        assertNull(HistoryPages.reason(r.copy(insertOutcome = "something_new")))
        assertNull("inserted rows need no reason", HistoryPages.reason(row(2, now).copy(insertOutcome = "inserted")))
    }

    @Test fun badgeIsPrefixedWithTheRouteWhenKnown() {
        assertEquals("Phone · Transcript", HistoryPages.badge(row(1, now).copy(route = "local")))
        assertEquals("Murmur server · AI cleaned", HistoryPages.badge(row(1, now, status = "FORMATTED").copy(route = "remote")))
        assertEquals("Cloud · Transcript", HistoryPages.badge(row(1, now).copy(route = "cloud")))
        assertEquals("unknown route: no prefix", "Transcript", HistoryPages.badge(row(1, now).copy(route = "warp")))
        assertEquals("Transcript", HistoryPages.badge(row(1, now)))
    }

    /** History copy == what the "Dictation not inserted" notification copies ([CommitResult.historyText]). */
    @Test fun copyTextIsTheSavedText() {
        val r = row(1, now, "1. eggs\n2. milk", inserted = false).copy(asrText = "first eggs second milk")
        assertEquals("1. eggs\n2. milk", HistoryPages.copyText(r))
        assertEquals("first eggs second milk", HistoryPages.copyText(r.copy(finalText = "")))
        assertEquals("never the (no speech) placeholder", "", HistoryPages.copyText(r.copy(finalText = "", asrText = "")))
    }

    @Test fun aCardShowsWhatItsCopyGives() {
        val r = row(1, now, "See you soon.").copy(asrText = "see you soon", transformed = "À bientôt.")
        assertEquals("À bientôt.", HistoryPages.shown(r))
        assertEquals("À bientôt.", HistoryPages.copyText(r))
        assertEquals("See you soon.", HistoryPages.shown(r.copy(transformed = null)))
        assertEquals("see you soon", HistoryPages.heard(r))
        assertNull("the same words", HistoryPages.heard(row(1, now)))
        assertNull("they are shown already", HistoryPages.heard(row(1, now, "").copy(asrText = "see you")))
    }

    @Test fun timingsLineForTheLatencyChecklist() {
        assertEquals("2.1 s audio · speech 830 ms · total 1400 ms", HistoryPages.timings(row(1, now)))
        val r = row(1, now).copy(llmMs = 410, fallbackReason = "llm_timeout")
        assertEquals("2.1 s audio · speech 830 ms · AI 410 ms · total 1400 ms · AI too slow, formatted text used", HistoryPages.timings(r))
        assertEquals("", HistoryPages.timings(row(1, now).copy(audioMs = 0, asrMs = 0, totalMs = 0)))
    }

    /** A15: the detail page's top line says what happened and how long it took. */
    @Test fun detailSummaryLine() {
        val sent = row(1, now).copy(insertOutcome = dev.murmur.debug.InsertOutcome.PLUGIN_SENT, inserted = false, totalMs = 900)
        assertEquals("Auto sent it to Shopping list · 0.9 s", HistoryPages.summary(sent, PluginTrace("Shopping list", PluginTrace.Auto("Shopping list", 400))))
        assertEquals("Sent it to Notes · 0.9 s", HistoryPages.summary(sent, PluginTrace("Notes")))
        val failed = sent.copy(insertOutcome = dev.murmur.debug.InsertOutcome.PLUGIN_FAILED)
        assertEquals("Couldn't send it to Notes · 0.9 s", HistoryPages.summary(failed, PluginTrace("Notes")))
        assertEquals("Inserted · Transcript · 1.4 s", HistoryPages.summary(row(1, now), null))
        // The banner below says "Not inserted"; empty and failed rows get no verb.
        assertEquals("AI cleaned · 1.4 s", HistoryPages.summary(row(1, now, inserted = false, status = "FORMATTED"), null))
        assertEquals("No speech · 1.4 s", HistoryPages.summary(row(1, now, "", inserted = false, status = "EMPTY"), null))
        assertEquals("Error · 1.4 s", HistoryPages.summary(row(1, now, inserted = false, status = "ERROR"), null))
        // Auto picked nothing: typed as a dictation, or failed.
        assertEquals("Auto found no plugin · Inserted · Transcript · 1.4 s", HistoryPages.summary(row(1, now), PluginTrace("Auto", PluginTrace.Auto(null, 300))))
        assertEquals("Auto found no plugin · Transcript · 0.9 s", HistoryPages.summary(failed, PluginTrace("Auto", PluginTrace.Auto(null, 300, "timeout"))))
    }

    /** A15: language names spelled out, rows not recorded left out. */
    @Test fun detailRowsSkipNotRecordedAndNameTheLanguage() {
        val d = HistoryPages.details(row(1, now).copy(language = "en")).toMap()
        assertEquals("English", d["Language"])
        assertFalse(d.toString(), HistoryPages.NOT_RECORDED in d.values)
        assertFalse("Speech model" in d)
        assertEquals("Hebrew", HistoryPages.languageName("he"))
    }

    @Test fun summaryAndRetention() {
        assertEquals("No dictations saved. KEPT", HistoryPages.summary(0, "KEPT"))
        assertEquals("1 dictation. KEPT", HistoryPages.summary(1, "KEPT"))
        assertEquals("12 dictations. KEPT", HistoryPages.summary(12, "KEPT"))
    }

    @Test fun emptyStates() {
        assertEquals(HistoryPages.Empty("Nothing here yet", "Tap a text box in any app, then the bubble, and speak."), HistoryPages.empty(Retention.KEEP, "", 0))
        assertEquals(HistoryPages.Empty("Dictations are not saved", "Change this in Settings › Privacy & backup."), HistoryPages.empty(Retention.NEVER, "", 0))
        assertEquals("Nothing matches “bus”", HistoryPages.empty(Retention.KEEP, "bus", 3).title)
    }

    /** D180: Auto that fell back to a dictation, and one that failed, say so. */
    @Test fun pluginRunRowsForAutosFallbackAndFailure() {
        assertEquals(
            listOf("Plugin" to "Auto", "Auto picked" to "No plugin fitted: typed as a dictation · 0.6 s", "AI engine" to "This phone"),
            HistoryPages.pluginRun(PluginTrace("Auto", PluginTrace.Auto(null, 640), "This phone")),
        )
        assertEquals(
            listOf("Plugin" to "Auto", "Auto picked" to "Failed: AI couldn't read fields"),
            HistoryPages.pluginRun(PluginTrace("Auto", PluginTrace.Auto(null, 0, "AI couldn't read fields"))),
        )
        assertEquals(
            listOf("Plugin" to "Notes", "Shows in a card" to "OK · 0.1 s"),
            HistoryPages.pluginRun(PluginTrace("Notes", steps = listOf(PluginTrace.Step("Shows in a card", true, 120)))),
        )
    }
}
