package dev.murmur.data

import dev.murmur.core.AsrEngine
import dev.murmur.core.CleanupLevel
import dev.murmur.core.Lockout
import dev.murmur.core.RouterJson
import dev.murmur.core.ServerModelName
import dev.murmur.core.ServerModelNames
import dev.murmur.data.Functions.Engine.DEVICE
import dev.murmur.data.Functions.Engine.OPENROUTER
import dev.murmur.data.Functions.Engine.OWN_AI
import dev.murmur.data.Functions.Engine.SERVER
import dev.murmur.data.Functions.Fn.CLEANUP
import dev.murmur.data.Functions.Fn.READ_ALOUD
import dev.murmur.data.Functions.Fn.SPEECH
import dev.murmur.data.SettingsPages.Page
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The settings pages: old page names, what a change triggers, the rows' values. */
class SettingsPagesTest {
    private val s = Settings()

    /** An intent from before the four tabs (a shortcut, another app version's link) still lands. */
    @Test fun oldPageNamesOpenThePageThatHasTheirSettings() {
        val old = mapOf("HUB" to null, "THEME" to null, "TIMING" to Page.ADVANCED, "HISTORY" to Page.PRIVACY, "WHATS_NEW" to Page.ABOUT, "APP_STYLES" to Page.STYLE, "gone" to null, null to null)
        for ((name, page) in old) assertEquals("$name", page, SettingsPages.pageOf(name))
        for (p in Page.entries) assertEquals(p, SettingsPages.pageOf(p.name))
        assertEquals("every page has a title, a job's page its job's", Page.entries.toSet() - Page.FUNCTIONS, SettingsPages.TITLES.keys)
    }

    // ---- Excluded apps ----

    @Test fun excludedRowsPutSavedFirstKeepMissingOnesAndSkipTheBuiltInList() {
        val installed = listOf(
            AppStyles.App("com.example.zeta", "Zeta"), AppStyles.App("com.example.alpha", "alpha"),
            AppStyles.App("com.example.bank", "Bank"), AppStyles.App("com.example.notes", "Notes"),
        )
        val saved = setOf("com.example.notes", "com.example.gone")
        val rows = SettingsPages.excludedRows(installed, saved, builtIn = { it == "com.example.bank" })
        // Saved first (a missing one by its package name, so it can be unchecked), then the rest by label.
        assertEquals(listOf("com.example.gone", "com.example.notes", "com.example.alpha", "com.example.zeta"), rows.map { it.pkg })
        assertEquals("com.example.gone", rows[0].label)
        assertEquals(listOf("com.example.notes"), SettingsPages.excludedRows(installed, saved, { false }, " NOT ").map { it.pkg })
        assertEquals("matches the package too", listOf("com.example.gone"), SettingsPages.excludedRows(installed, saved, { false }, "gone").map { it.pkg })
    }

    // ---- immediate changes ----

    @Test fun effectsOfAChange() {
        assertTrue(SettingsPages.effects(s, s.copy(mockEngine = true)).reloadEngine)
        assertTrue(SettingsPages.effects(s, s.copy(llmEnabled = true)).reloadEngine)
        assertTrue(SettingsPages.effects(s, s.copy(asrEngine = AsrEngine.PARAKEET)).reloadEngine)
        assertFalse(SettingsPages.effects(s, s.copy(livePreview = true)).reloadEngine)
        assertFalse("strength is read per session", SettingsPages.effects(s, s.copy(cleanup = CleanupLevel.HIGH)).reloadEngine)
        assertTrue(SettingsPages.effects(s, s.copy(retention = Retention.DAY)).purgeHistory)
        assertFalse(SettingsPages.effects(s, s).purgeHistory)
    }

    @Test fun stricterRetentionAsksFirst() {
        assertTrue(SettingsPages.deletesHistory(Retention.KEEP, Retention.DAY))
        assertTrue(SettingsPages.deletesHistory(Retention.KEEP, Retention.NEVER))
        assertTrue(SettingsPages.deletesHistory(Retention.DAY, Retention.NEVER))
        assertFalse(SettingsPages.deletesHistory(Retention.NEVER, Retention.KEEP))
        assertFalse(SettingsPages.deletesHistory(Retention.DAY, Retention.DAY))
    }

    // ---- hub subtitles ----

    @Test fun shortModelNames() {
        assertEquals("unified-en-0.6b", SettingsSummary.shortModel("sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8"))
        assertEquals("qwen2.5-1.5b", SettingsSummary.shortModel("qwen2.5-1.5b-instruct-q4_k_m.gguf"))
        assertEquals("base.en", SettingsSummary.shortModel("ggml-base.en.bin"))
        assertEquals("small", SettingsSummary.shortModel("ggml-small-q5_1.bin"))
        assertNull(SettingsSummary.shortModel(null))
    }

    @Test fun strengthPickerShowsMediumForAStoredNone() {
        assertEquals(CleanupLevel.MEDIUM, SettingsPages.shownStrength(CleanupLevel.NONE))
        // A picked strength is kept on upgrade, Light included.
        assertEquals(CleanupLevel.LIGHT, SettingsPages.shownStrength(CleanupLevel.LIGHT))
        assertEquals(CleanupLevel.HIGH, SettingsPages.shownStrength(CleanupLevel.HIGH))
    }

    @Test fun freshInstallKeepsAiCleanupOffWithMediumShown() {
        val fresh = Settings()
        assertFalse("AI cleanup stays off by default", fresh.llmEnabled)
        assertEquals(CleanupLevel.NONE, fresh.toSessionConfig(emptyList()).cleanupLevel)
        assertEquals(CleanupLevel.MEDIUM, SettingsPages.shownStrength(fresh.cleanup))
        assertEquals(CleanupLevel.MEDIUM, fresh.copy(llmEnabled = true).toSessionConfig(emptyList()).cleanupLevel)
    }

    // ---- Models / Connections rows ----

    private val dev = DevSettings.defaults().copy(host = "100.64.0.10", token = "tok_0123456789abcdef")

    @Test fun phoneIsReadyWhenWhatItLoadsIsInstalled() {
        val none = { false }
        val some = { true }
        assertEquals(false, SpeechEngines.phoneReady(Settings(), LoadSet.Default, none))
        assertEquals(true, SpeechEngines.phoneReady(Settings(), LoadSet.Default, some))
        assertEquals(true, SpeechEngines.phoneReady(Settings(mockEngine = true), LoadSet.Default, none))
        // Review: only a Hebrew model, language Hebrew -> the phone loads it, so it is ready.
        val hebrewOnly = LoadSet.of("he", hebrewInstalled = true, keepBoth = false, defaultInstalled = none)
        assertEquals(LoadSet.Language("he"), hebrewOnly)
        assertEquals(true, SpeechEngines.phoneReady(Settings(), hebrewOnly, none))
        // The same model with English: the default model is what loads, and there is none.
        assertEquals(false, SpeechEngines.phoneReady(Settings(), LoadSet.of("en", hebrewInstalled = true, keepBoth = false, defaultInstalled = none), none))
        assertEquals(true, SpeechEngines.phoneReady(Settings(), LoadSet.Both, none))
    }

    /**
     * D98: the server's engine rows name its models by their titles (the router fixture's real ones,
     * "(cleanup)" included, never nested in brackets) and languages by name; an older server's probe
     * names none and reads as before.
     */
    @Test fun serverRowsNameTheServersModels() {
        val newer = RouterJson.decodeHealth(requireNotNull(javaClass.classLoader!!.getResource("health_ok_models.json")).readText())
        val older = newer.copy(models = ServerModelNames())
        val models = newer.serverModelNames()
        val speech = "parakeet-unified-en-0.6b-int8 · Hebrew: Hebrew (zipformer)"
        val onServer = dev.copy(functions = mapOf(Functions.Fn.SPEECH to Functions.Engine.SERVER, Functions.Fn.CLEANUP to Functions.Engine.SERVER))
        assertEquals("Murmur server · $speech", FunctionStatus.text(Functions.Fn.SPEECH, onServer, models))
        assertEquals("Murmur server", FunctionStatus.text(Functions.Fn.SPEECH, onServer, older.serverModelNames()))
        // A language with no known name keeps its code.
        assertEquals("French: whisper-fr · qqq: x", ServerModelNames(languages = sortedMapOf("fr" to ServerModelName("whisper-fr"), "qqq" to ServerModelName("x"))).speechLabel())
        // Engines' Murmur server page: only what an answer names; an older server's `asr_model`.
        assertEquals(speech, newer.speechInUse())
        assertEquals("whisper-small", older.copy(asrModel = "whisper-small").speechInUse())
        for (none in listOf(older.copy(asrModel = null), older.copy(asrModel = ""), newer.copy(ok = false), null)) assertNull(none.speechInUse())
        assertEquals("Qwen 2.5 1.5B (cleanup)", newer.copy(llm = true).cleanupInUse())
        for (none in listOf(newer.copy(llm = false), older.copy(llm = true), newer.copy(ok = false, llm = true))) assertNull(none.cleanupInUse())
        assertEquals(301, ServerModelNames(languages = (1..500).associate { "x$it" to ServerModelName("m") }).speechLabel()!!.length)
        assertEquals(81, ServerModelName("id", "x".repeat(5000)).name.length)
        // Cleanup: the router's hello (cleanup_status) ahead of the probe's; none from an older server or a failed probe.
        assertEquals("Qwen 2.5 1.5B (cleanup)", models.cleanupLabel())
        assertEquals("Gemma 3 12B", newer.serverModelNames("Gemma 3 12B").cleanupLabel())
        assertNull(older.serverModelNames().cleanupLabel())
        assertNull(newer.copy(ok = false).serverModelNames().cleanupLabel())
        assertEquals("Murmur server · Qwen 2.5 1.5B (cleanup)", FunctionStatus.text(Functions.Fn.CLEANUP, onServer, models))
    }

    @Test fun bubbleSizeDefaultsTo100PercentAndStaysOnTheSliderGrid() {
        assertEquals(1f, Settings().bubbleScale)
        assertEquals(100, SettingsSummary.bubbleSizePercent(Settings().bubbleScale))
        assertEquals(0.75f, Settings.bubbleScaleOf(0.1f))
        assertEquals(1.5f, Settings.bubbleScaleOf(9f))
        assertEquals(1f, Settings.bubbleScaleOf(Float.NaN))
        assertEquals(1.05f, Settings.bubbleScaleOf(1.04f))
        assertEquals(0.95f, Settings.bubbleScaleOf(95 / 100f))
        assertEquals(150, SettingsSummary.bubbleSizePercent(1.5f))
        assertEquals(75, SettingsSummary.bubbleSizePercent(0.75f))
        assertEquals(85, SettingsSummary.bubbleSizePercent(0.85f))
    }

    @Test fun readAloudVoicesStoreAndTheOldOneVoiceMigrates() {
        val m = mapOf("he" to "he-il-x-heb-local", "en" to "en-us-x-iol-local")
        assertEquals("en=en-us-x-iol-local\nhe=he-il-x-heb-local", Settings.formatVoices(m))
        assertEquals(m, Settings.parseVoices(Settings.formatVoices(m)))
        assertEquals(emptyMap<String, String>(), Settings.parseVoices("\n=x\nfr=\nbroken"))
        assertEquals(mapOf("en" to "en-us-x-iol-local"), Settings.migrateVoice("en-us-x-iol-local"))
        assertEquals("Java's old Hebrew code", mapOf("he" to "iw-il-x-local"), Settings.migrateVoice("iw-il-x-local"))
        assertEquals(emptyMap<String, String>(), Settings.migrateVoice(""))
        assertEquals("no tag: Automatic", emptyMap<String, String>(), Settings.migrateVoice("Voice 7!"))
        for (n in listOf("Carmit", "Ava", "hebrew")) assertEquals("$n is no language", emptyMap<String, String>(), Settings.migrateVoice(n))
    }
}
