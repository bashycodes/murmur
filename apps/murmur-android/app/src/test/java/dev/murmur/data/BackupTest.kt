package dev.murmur.data

import dev.murmur.core.DictEntry
import dev.murmur.learn.Suggestion
import dev.murmur.learn.Suggestions
import dev.murmur.notes.Note
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The backup file format (docs/backup-format.md): round trip, secrets, version and damage checks. */
class BackupTest {
    private val meta = Backup.Meta("0.7.1", "android", "2026-10-29T10:00:00+02:00")

    private val full = Backup.Data(
        settings = mapOf(
            "language" to Backup.Pref.Str("he"),
            "llm_enabled" to Backup.Pref.Bool(true),
            "cap_minutes" to Backup.Pref.Int32(7),
            "bubble_scale" to Backup.Pref.F32(0.9f),
            "user_denylist" to Backup.Pref.StrSet(setOf("com.bank", "com.vault")),
        ),
        developer = mapOf(
            "server.host" to Backup.Pref.Str("192.168.1.5"),
            "server.port" to Backup.Pref.Int64(8765),
            "allow_cloud" to Backup.Pref.Bool(true),
            // D126: Commands and transforms use (not a secret: backed up and restored).
            DevStore.COMMAND_ROUTE to Backup.Pref.Str("own_server"),
        ),
        dictionary = listOf(DictEntry("Kubernetes"), DictEntry("brb", "be right back", isSnippet = true)),
        suggestions = Suggestions(listOf(Suggestion("Zelda", "zelda", "com.chat", 5L, 2)), listOf("teh")),
        insights = Insights.Aggregates(true, mapOf("2026-10-28" to Insights.DayStats(12, 3000, 2, mapOf("com.chat" to 12L)))),
        notes = listOf(
            Note("scratchpad", "quick\nthought", true, 1L, 2L),
            Note("n1-abcd", "שלום \"quoted\"   text", false, 3L, 4L),
            Note("n2-empty", "", false, 5L, 5L),
        ),
        history = listOf(
            HistoryRow(0, 100, "com.chat", "FORMATTED", "hi there", "Hi there.", true, 1200, asrMs = 300, totalMs = 900, insertOutcome = "inserted", route = "local", transform = "Translate to French", transformed = "Salut."),
            HistoryRow(0, 200, null, HistoryRow.COMMAND, "make it formal", "Good day.", false, 0, commandOriginal = "hey", fallbackReason = "timeout"),
        ),
    )

    private fun ok(text: String) = Backup.decode(text) as Backup.Parsed.Ok

    private fun rejected(text: String) = (Backup.decode(text) as Backup.Parsed.Rejected).reason

    @Test fun roundTripKeepsEverySection() {
        val back = ok(Backup.encode(meta, full))
        assertEquals(meta, back.meta)
        assertEquals(full, back.data)
    }

    @Test fun headerIsTheDocumentedShape() {
        val o = JSONObject(Backup.encode(meta, full))
        assertEquals("murmur-backup", o.getString("format"))
        assertEquals(1, o.getInt("version"))
        assertEquals("0.7.1", o.getString("app_version"))
        assertEquals(meta.created, o.getString("created"))
        val d = o.getJSONObject("data")
        for (k in listOf("settings", "developer", "dictionary", "learn_suggestions", "insights", "notes", "history")) assertTrue(k, d.has(k))
    }

    /** Files from before D123 carry a build `flavor`; it is ignored, and the rest restores. */
    @Test fun anOldBackupWithAFlavorStillRestores() {
        val o = JSONObject(Backup.encode(meta, full))
        assertFalse(o.has("flavor"))
        val back = ok(o.put("flavor", "local").toString())
        assertEquals(meta, back.meta)
        assertEquals(full, back.data)
    }

    /** D131: the five History details keys export and import back. */
    @Test fun historyDetailsRoundTrip() {
        val row = HistoryRow(
            0, 300, "com.chat", "FORMATTED", "see you soon", "See you soon.", true, 900,
            sttModel = "example/speech-1", llmModel = "example/cleanup-2", cleanupLevel = "medium", style = "casual", language = "en",
        )
        val text = Backup.encode(meta, Backup.Data(history = listOf(row)))
        val o = JSONObject(text).getJSONObject("data").getJSONArray("history").getJSONObject(0)
        for (k in listOf("stt_model", "llm_model", "cleanup_level", "style", "language")) assertTrue(k, o.has(k))
        assertEquals(listOf(row), ok(text).data.history)
    }

    /** D131: a backup made before the details keys imports with them all null ("Not recorded"). */
    @Test fun anOldBackupWithoutHistoryDetailsImportsNulls() {
        val o = JSONObject(Backup.encode(meta, full))
        val rows = o.getJSONObject("data").getJSONArray("history")
        for (i in 0 until rows.length()) {
            for (k in listOf("stt_model", "llm_model", "cleanup_level", "style", "language")) rows.getJSONObject(i).remove(k)
        }
        val back = ok(o.toString()).data.history!!
        assertEquals(full.history, back)
        for (r in back) assertNull(r.sttModel ?: r.llmModel ?: r.cleanupLevel ?: r.style ?: r.language)
    }

    /** D180: a plugin run's trace exports and imports back; a backup from before it imports none. */
    @Test fun pluginTraceRoundTripsAndAnOlderBackupHasNone() {
        val trace = PluginTrace("Notes", PluginTrace.Auto("Notes", 800), "This phone", listOf(PluginTrace.Step("Shows in a card", true, 12, fields = listOf("title" to "Buy oat milk"))))
        val row = HistoryRow(0, 300, "com.chat", "FORMATTED", "buy oat milk", "Buy oat milk.", false, 900, insertOutcome = "plugin_shown", pluginTrace = trace.toJson())
        val text = Backup.encode(meta, Backup.Data(history = listOf(row)))
        assertEquals(listOf(row), ok(text).data.history)
        assertEquals(trace, PluginTrace.parse(ok(text).data.history!!.single().pluginTrace))
        val old = JSONObject(text)
        old.getJSONObject("data").getJSONArray("history").getJSONObject(0).remove("plugin_trace")
        assertEquals(listOf(row.copy(pluginTrace = null)), ok(old.toString()).data.history)
    }

    @Test fun missingSectionsStayNullSoRestoreLeavesThemAlone() {
        val back = ok(Backup.encode(meta, Backup.Data(notes = emptyList())))
        assertEquals(emptyList<Note>(), back.data.notes)
        assertNull(back.data.history)
        assertNull(back.data.settings)
        assertNull(back.data.dictionary)
    }

    /** Fails if a sealed token, a cloud API key or anything secret-shaped ever reaches the file. */
    @Test fun secretsNeverLeaveTheDevice() {
        val sealed = "c2VjcmV0aXY=:c2VjcmV0Y2lwaGVydGV4dA=="
        val leaky = full.copy(
            developer = full.developer!! + mapOf(
                "server.token_sealed" to Backup.Pref.Str(sealed),
                CloudKeyStore.PREFIX + "openrouter" to Backup.Pref.Str(sealed),
                "some_api_key" to Backup.Pref.Str("sk-or-v1-abc"),
                "new_password" to Backup.Pref.Str("hunter2"),
            ),
            settings = full.settings!! + mapOf("server_token" to Backup.Pref.Str("tok")),
        )
        val text = Backup.encode(meta, leaky)
        for (bad in listOf(sealed, "sk-or-v1-abc", "hunter2", "token_sealed", "key_sealed", "\"tok\"")) assertFalse(bad, bad in text)
        assertEquals(full, ok(text).data)
    }

    @Test fun deviceLocalModelPathsAreLeftOut() {
        val d = full.copy(settings = full.settings!! + mapOf("model_path" to Backup.Pref.Str("/data/m.bin"), "parakeet_path" to Backup.Pref.Str("/p"), "llm_model_path" to Backup.Pref.Str("/l")))
        val text = Backup.encode(meta, d)
        assertFalse("/data/m.bin" in text)
        assertEquals(full.settings, ok(text).data.settings)
    }

    @Test fun aHandMadeFileCannotPlantASecret() {
        val text = """{"format":"murmur-backup","version":1,"data":{"developer":{
            "server.token_sealed":{"type":"string","value":"x:y"},
            "cloud.key_sealed.openrouter":{"type":"string","value":"x:y"},
            "server.host":{"type":"string","value":"h"}},
            "settings":{"model_path":{"type":"string","value":"/evil"}}}}"""
        val d = ok(text).data
        assertEquals(mapOf("server.host" to Backup.Pref.Str("h")), d.developer)
        assertEquals(emptyMap<String, Backup.Pref>(), d.settings)
    }

    @Test fun isSecretCoversTheStoredKeyNames() {
        for (k in listOf("server.token_sealed", "cloud.key_sealed.openrouter", "cloud.key_sealed.groq", "apiKey", "api_key")) assertTrue(k, Backup.isSecret(k))
        for (k in listOf("server.host", "cloud", "allow_cloud", "language", "keep_local_warm", "cloud_usage")) assertFalse(k, Backup.isSecret(k))
    }

    @Test fun newerVersionIsRefusedWithAClearMessage() {
        val r = rejected("""{"format":"murmur-backup","version":2,"data":{}}""")
        assertTrue(r, "newer version" in r && "Update the app" in r)
    }

    @Test fun notABackupIsRefused() {
        assertTrue(rejected("this is not json").contains("not a Murmur backup"))
        assertTrue(rejected("""[{"word":"x"}]""").contains("not a Murmur backup")) // a dictionary export
        assertTrue(rejected("""{"format":"something-else","version":1,"data":{}}""").contains("not a Murmur backup"))
        assertTrue(rejected("""{"format":"murmur-backup","data":{}}""").contains("damaged"))
        assertTrue(rejected("""{"format":"murmur-backup","version":0,"data":{}}""").contains("damaged"))
        assertTrue(rejected("""{"format":"murmur-backup","version":"1","data":{}}""").contains("damaged"))
    }

    @Test fun malformedSectionsAreRefusedWholeNotHalfRead() {
        val bad = listOf(
            """{"format":"murmur-backup","version":1}""",
            """{"format":"murmur-backup","version":1,"data":{"notes":{"id":"x"}}}""",
            """{"format":"murmur-backup","version":1,"data":{"notes":[{"id":"../../etc","text":"x"}]}}""",
            """{"format":"murmur-backup","version":1,"data":{"notes":[{"id":"a","text":"x"},{"id":"a","text":"y"}]}}""",
            """{"format":"murmur-backup","version":1,"data":{"notes":[{"id":"a"}]}}""",
            """{"format":"murmur-backup","version":1,"data":{"history":[{"status":"FORMATTED"}]}}""",
            """{"format":"murmur-backup","version":1,"data":{"history":["x"]}}""",
            """{"format":"murmur-backup","version":1,"data":{"settings":{"language":{"type":"blob","value":1}}}}""",
            """{"format":"murmur-backup","version":1,"data":{"settings":{"cap_minutes":{"type":"int","value":"many"}}}}""",
            """{"format":"murmur-backup","version":1,"data":{"dictionary":{"word":"x"}}}""",
            """{"format":"murmur-backup","version":1,"data":{"insights":{"days":{"2026-10-28":"lots"}}}}""",
        )
        for (t in bad) assertTrue(t, rejected(t).contains("damaged"))
        // Truncated mid-write.
        val cut = Backup.encode(meta, full).let { it.substring(0, it.length / 2) }
        assertTrue(rejected(cut).isNotEmpty())
    }

    @Test fun summaryCountsWhatWillBeReplaced() {
        val s = Backup.summary(meta, full).joinToString("\n")
        for (want in listOf("0.7.1", "3 notes", "2 dictations in History", "1 dictionary word · 1 snippet", "1 learned-word suggestion", "Insights for 1 day", "Settings (9 values)")) {
            assertTrue("$want in $s", want in s)
        }
    }

    @Test fun fileNameCarriesTheDate() {
        assertEquals("murmur-backup-2026-10-29.json", Backup.fileName(java.time.LocalDate.of(2026, 10, 29)))
    }
}
