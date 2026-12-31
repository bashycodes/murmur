package dev.murmur.data

import android.database.sqlite.SQLiteDatabase
import dev.murmur.TestMurmurApp
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** history.db v3 (insert outcome + route) and the upgrade from a v2 file saved by 0.3.0. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class HistoryStoreTest {
    private val ctx get() = RuntimeEnvironment.getApplication()

    @After fun cleanup() { ctx.deleteDatabase(NAME) }

    @Test fun outcomeAndRouteRoundTrip() {
        val s = HistoryStore(ctx)
        s.add(HistoryRow(0, 1L, "a", "RAW_TRANSCRIPT", "x", "x", false, 100, insertOutcome = "target_changed", route = "local"), Retention.KEEP)
        val r = s.recent().single()
        assertEquals("target_changed", r.insertOutcome)
        assertEquals("local", r.route)
        s.close()
    }

    @Test fun searchFindsATranslationBeyondTheNewest500() {
        val s = HistoryStore(ctx)
        fun add(at: Long, text: String, translated: String? = null) =
            s.add(HistoryRow(0, at, "a", "RAW_TRANSCRIPT", text, text, true, 10, transform = translated?.let { "Translate to Spanish" }, transformed = translated), Retention.KEEP)!!
        val old = add(1, "the ladder", "la ESCALERA École")
        for (i in 2..602) add(i.toLong(), "note $i")
        assertEquals(listOf(old), s.search("escalera", null).map { it.id })
        assertEquals("not only English letters", listOf(old), s.search(" école ", null).map { it.id })
        // Page by page, newest first, each row once.
        val seen = ArrayList<HistoryRow>()
        while (true) seen += s.search("note", seen.lastOrNull(), 250).ifEmpty { break }
        assertEquals((602L downTo 2L).toList(), seen.map { it.createdAt })
        s.close()
    }

    /** A restored backup's ids are not in the order of its times. */
    @Test fun pagesFollowTheTimeAndMissNoneOfTheSameTime() {
        val s = HistoryStore(ctx)
        for (at in listOf(5L, 9L, 5L, 5L, 2L)) s.add(HistoryRow(0, at, "a", "RAW_TRANSCRIPT", "x", "x", true, 10), Retention.KEEP)
        val seen = ArrayList<HistoryRow>()
        while (true) seen += s.page(seen.lastOrNull(), 2).ifEmpty { break }
        assertEquals(listOf(2L, 4L, 3L, 1L, 5L), seen.map { it.id })
        s.close()
    }

    /** The last row shown can go (Delete, or its time is up) before the next page is asked for. */
    @Test fun theNextPageComesAfterADeletedRow() {
        val s = HistoryStore(ctx)
        for (at in listOf(5L, 9L, 5L, 5L, 2L)) s.add(HistoryRow(0, at, "a", "RAW_TRANSCRIPT", "x", "x", true, 10), Retention.KEEP)
        val last = s.page(null, 2).last()
        s.delete(last.id)
        assertEquals(listOf(3L, 1L, 5L), s.page(last).map { it.id })
        assertEquals(listOf(3L, 1L, 5L), s.search("x", last).map { it.id })
        s.close()
    }

    /** Insights backfill: every saved dictation (not just the 500 the list shows), errors left out. */
    @Test fun statsRowsCoverAllRowsOldestFirstWithoutErrors() {
        val s = HistoryStore(ctx)
        for (i in 1..502) s.add(HistoryRow(0, i.toLong(), "a", "RAW_TRANSCRIPT", "x", "w$i", true, 10), Retention.KEEP)
        s.add(HistoryRow(0, 600, "a", "ERROR", "", "", false, 10), Retention.KEEP)
        val rows = s.statsRows()
        assertEquals(502, rows.size)
        assertEquals(InsightsStore.Row(1, "a", "w1", 10), rows.first())
        s.close()
    }

    @Test fun v2FileUpgradesWithUnknownOutcome() {
        ctx.deleteDatabase(NAME)
        val f = ctx.getDatabasePath(NAME).also { it.parentFile?.mkdirs() }
        SQLiteDatabase.openOrCreateDatabase(f, null).use { db ->
            db.execSQL(
                """CREATE TABLE history(id INTEGER PRIMARY KEY AUTOINCREMENT, created_at INTEGER NOT NULL,
                   app_id TEXT, status TEXT NOT NULL, asr_text TEXT NOT NULL, final_text TEXT NOT NULL,
                   inserted INTEGER NOT NULL, audio_ms INTEGER NOT NULL)""",
            )
            db.execSQL("CREATE INDEX history_created ON history(created_at)")
            db.execSQL("ALTER TABLE history ADD COLUMN fallback_reason TEXT")
            for (c in listOf("asr_ms", "llm_ms", "total_ms")) db.execSQL("ALTER TABLE history ADD COLUMN $c INTEGER NOT NULL DEFAULT 0")
            db.execSQL("INSERT INTO history(created_at, app_id, status, asr_text, final_text, inserted, audio_ms, asr_ms) VALUES (5, 'b', 'FORMATTED', 'old', 'Old.', 0, 900, 300)")
            db.version = 2
        }
        val s = HistoryStore(ctx)
        val old = s.recent().single()
        assertEquals("Old.", old.finalText)
        assertEquals(300L, old.asrMs)
        assertNull(old.insertOutcome)
        assertNull(old.route)
        s.add(HistoryRow(0, 6L, "b", "RAW_TRANSCRIPT", "new", "new", true, 100, insertOutcome = "inserted", route = "remote"), Retention.KEEP)
        assertEquals("remote", s.recent().first().route)
        s.close()
    }

    /** Command Mode rows: instruction, original selection and result round-trip; Insights never counts them. */
    @Test fun commandRowsRoundTripAndStayOutOfInsights() {
        val s = HistoryStore(ctx)
        val rec = dev.murmur.command.CommandRecord("make it shorter", "A very long sentence.", "Short.", "com.example.notes", "inserted")
        s.add(HistoryRow.ofCommand(rec, 7L), Retention.KEEP)
        s.add(HistoryRow.ofCommand(rec.copy(original = null, result = null, outcome = "command_failed"), 8L), Retention.KEEP)
        val (failed, ok) = s.recent()
        assertEquals(true, ok.isCommand)
        assertEquals("make it shorter", ok.asrText)
        assertEquals("A very long sentence.", ok.commandOriginal)
        assertEquals("Short.", ok.finalText)
        assertEquals(true, ok.inserted)
        assertEquals("Command", HistoryView.label(ok))
        assertNull(failed.commandOriginal)
        assertEquals(false, failed.inserted)
        assertEquals("Command failed", HistoryView.label(failed))
        assertEquals("(no result)", HistoryView.text(failed, raw = false))
        assertEquals("make it shorter", HistoryView.text(failed, raw = true))
        assertEquals(emptyList<InsightsStore.Row>(), s.statsRows())
        s.close()
    }

    /** Read aloud: a spoken command is a success that names what was read, not "Command failed". */
    @Test fun aSpokenCommandReadsAsReadAloud() {
        val s = HistoryStore(ctx)
        val rec = dev.murmur.command.CommandRecord("read this to me", "The meeting moved to Friday.", null, "com.example.notes", "spoken")
        s.add(HistoryRow.ofCommand(rec, 9L), Retention.KEEP)
        val r = s.recent().single()
        assertEquals("Read aloud", HistoryView.label(r))
        assertEquals("Read aloud: The meeting moved to Friday.", HistoryView.text(r, raw = false))
        assertEquals("read this to me", HistoryView.text(r, raw = true))
        s.close()
    }

    /** D90: a translated dictation keeps its own text; the translation rides along until a retry. */
    @Test fun aTranslationIsKeptBesideTheDictation() {
        val s = HistoryStore(ctx)
        val id = s.add(
            HistoryRow(0, 9L, "a", "FORMATTED", "see you soon", "See you soon.", true, 900, transform = "Translate to French", transformed = "À bientôt."),
            Retention.KEEP,
        )!!
        val r = s.recent().single()
        assertEquals("See you soon.", r.finalText)
        assertEquals("Translate to French", r.transform)
        assertEquals("what was typed is what Copy gives", "À bientôt.", HistoryPages.copyText(r))
        s.applyCorrection(id, "See you very soon.", 10L)
        assertNull("a changed dictation drops the stale translation", s.recent().single().transformed)
        s.close()
    }

    /** D131: the detail page's fields round-trip; a retry saves its own models, level and style. */
    @Test fun detailsRoundTripAndARetryRefreshesThem() {
        val s = HistoryStore(ctx)
        val row = HistoryRow(
            0, 11L, "com.example.chat", "FORMATTED", "see you at the station", "See you at the station.", true, 1_200,
            sttModel = "example/speech-1", llmModel = "example/cleanup-2", cleanupLevel = "medium", style = "casual", language = "en",
        )
        val id = s.add(row, Retention.KEEP)!!
        assertEquals(row.copy(id = id), s.row(id))
        val r = dev.murmur.core.CommitResult(
            dev.murmur.core.CommitStatus.RAW_TRANSCRIPT, asrText = "see you", finalText = "see you", language = "en",
            route = dev.murmur.core.RouteInfo("cloud", model = "example/speech-3"),
        )
        s.applyRetry(id, r, 12L, level = "high", style = "formal")
        val after = s.row(id)!!
        assertEquals("example/speech-3", after.sttModel)
        assertNull("no AI text was used", after.llmModel)
        assertEquals("the retry's own settings", "high" to "formal", after.cleanupLevel to after.style)
        assertEquals("same rule as Windows", HistoryPages.NOT_USED, HistoryPages.cleanupModel(after))
        s.close()
    }

    @Test fun v3FileUpgradesToV4() {
        ctx.deleteDatabase(NAME)
        val f = ctx.getDatabasePath(NAME).also { it.parentFile?.mkdirs() }
        SQLiteDatabase.openOrCreateDatabase(f, null).use { db ->
            db.execSQL(
                """CREATE TABLE history(id INTEGER PRIMARY KEY AUTOINCREMENT, created_at INTEGER NOT NULL,
                   app_id TEXT, status TEXT NOT NULL, asr_text TEXT NOT NULL, final_text TEXT NOT NULL,
                   inserted INTEGER NOT NULL, audio_ms INTEGER NOT NULL)""",
            )
            db.execSQL("ALTER TABLE history ADD COLUMN fallback_reason TEXT")
            for (c in listOf("asr_ms", "llm_ms", "total_ms")) db.execSQL("ALTER TABLE history ADD COLUMN $c INTEGER NOT NULL DEFAULT 0")
            for (c in listOf("insert_outcome", "route")) db.execSQL("ALTER TABLE history ADD COLUMN $c TEXT")
            db.execSQL("INSERT INTO history(created_at, app_id, status, asr_text, final_text, inserted, audio_ms, route) VALUES (5, 'b', 'FORMATTED', 'old', 'Old.', 1, 900, 'local')")
            db.version = 3
        }
        val s = HistoryStore(ctx)
        val old = s.recent().single()
        assertEquals("local", old.route)
        assertNull(old.commandOriginal)
        assertEquals(false, old.isCommand)
        assertNull("D131 fields: not recorded", old.sttModel ?: old.llmModel ?: old.cleanupLevel ?: old.style ?: old.language)
        assertNull("D180: no plugin run recorded", old.pluginTrace)
        s.close()
    }

    /** D180: a plugin run's trace survives the restart with its row. */
    @Test fun pluginTraceRoundTrips() {
        val t = PluginTrace("Notes", PluginTrace.Auto("Notes", 800), "This phone", listOf(PluginTrace.Step("Shows in a card", true, 12)))
        HistoryStore(ctx).use { it.add(HistoryRow(0, 1L, "a", "RAW_TRANSCRIPT", "x", "x", false, 100, pluginTrace = t.toJson()), Retention.KEEP) }
        HistoryStore(ctx).use { assertEquals(t, PluginTrace.parse(it.recent().single().pluginTrace)) }
    }

    private companion object { const val NAME = "history.db" }
}
