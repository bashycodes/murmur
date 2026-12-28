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

/** The main Settings hub + sub-pages: form drafts / save gating, immediate effects, row subtitles. */
class SettingsPagesTest {
    private val s = Settings()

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

    @Test fun languageChoicesKeepAnUnlistedStoredCode() {
        val base = SettingsPages.languageChoices("en", "English")
        assertEquals(Settings.LANGUAGE_AUTO to "Automatic", base[0])
        assertEquals(Settings.LANGUAGE_KEYBOARD, base[1].first)
        assertEquals(Settings.LANGUAGE_UNSET, base[2].first)
        assertTrue("English" in base[2].second)
        assertEquals("Automatic is listed once", 1, base.count { it.first == Settings.LANGUAGE_AUTO })
        assertEquals(base.size, SettingsPages.languageChoices("fr", "English").size)
        val extra = SettingsPages.languageChoices("sw", "English")
        assertEquals(base.size + 1, extra.size)
        assertEquals("sw" to "Swahili", extra.last())
    }

    @Test fun keyboardChoiceSaysWhatTheKeyboardIsNow() {
        assertEquals("Keyboard language · now: Hebrew", SettingsPages.languageChoices("en", "English", "he")[1].second)
        assertEquals("Keyboard language · now: unknown (phone language is used)", SettingsPages.keyboardChoice(null))
        assertEquals("the stored choice is listed once", SettingsPages.languageChoices("en", "English").size, SettingsPages.languageChoices(Settings.LANGUAGE_KEYBOARD, "English").size)
    }

    @Test fun hebrewModelRowSubtitle() {
        assertEquals("None yet · Hebrew uses whisper", SettingsSummary.hebrewModel(null))
        assertEquals("Zipformer · used when the language is Hebrew", SettingsSummary.hebrewModel("Zipformer"))
    }

    // ---- hub subtitles ----

    @Test fun shortModelNames() {
        assertEquals("unified-en-0.6b", SettingsSummary.shortModel("sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8"))
        assertEquals("qwen2.5-1.5b", SettingsSummary.shortModel("qwen2.5-1.5b-instruct-q4_k_m.gguf"))
        assertEquals("base.en", SettingsSummary.shortModel("ggml-base.en.bin"))
        assertEquals("small", SettingsSummary.shortModel("ggml-small-q5_1.bin"))
        assertNull(SettingsSummary.shortModel(null))
    }

    @Test fun languageSubtitle() {
        val phone = s.copy(language = Settings.LANGUAGE_UNSET)
        assertEquals("Phone language (English)", SettingsSummary.language(phone, "en"))
        assertEquals("Phone language (auto-detect)", SettingsSummary.language(phone, "auto"))
        val kb = s.copy(language = Settings.LANGUAGE_KEYBOARD)
        assertEquals("Keyboard language (Hebrew)", SettingsSummary.language(kb, "he"))
        assertEquals("Keyboard language (auto-detect)", SettingsSummary.language(kb, "auto"))
        assertEquals("the default", "Automatic", SettingsSummary.language(s, "auto"))
        assertEquals("Automatic (Hebrew)", SettingsSummary.language(s, "he"))
        assertEquals("German", SettingsSummary.language(s.copy(language = "de"), "de"))
        assertEquals("Automatic", SettingsSummary.language(s.copy(language = "auto"), "auto"))
    }

    @Test fun engineSubtitle() {
        val pk = s.copy(asrEngine = AsrEngine.PARAKEET)
        assertEquals("Parakeet · unified-en-0.6b", SettingsSummary.engine(pk, whisper = "ggml-base.en.bin", parakeet = "parakeet-unified-en-0.6b-int8"))
        assertEquals("Parakeet · no model folder (whisper is used)", SettingsSummary.engine(pk, whisper = "ggml-base.en.bin", parakeet = null))
        assertEquals("Whisper · base.en", SettingsSummary.engine(s, whisper = "ggml-base.en.bin", parakeet = "x"))
        assertEquals("Whisper · no model imported", SettingsSummary.engine(s, whisper = null, parakeet = null))
    }

    @Test fun cleanupSubtitle() {
        assertEquals("Off · formatting rules still run", SettingsSummary.cleanup(s, "qwen2.5-1.5b-instruct-q4_k_m.gguf"))
        // Stored NONE with the switch on runs MEDIUM (Settings.effectiveCleanup): show what runs.
        assertEquals("On · qwen2.5-1.5b · Medium", SettingsSummary.cleanup(s.copy(llmEnabled = true), "qwen2.5-1.5b-instruct-q4_k_m.gguf"))
        assertEquals("On · no model imported · High", SettingsSummary.cleanup(s.copy(llmEnabled = true, cleanup = CleanupLevel.HIGH), null))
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

    @Test fun timingBubbleAppsHistorySubtitles() {
        // AndroidSettings.dc.html: "Stops after a 2 s pause · 5 min max", "Banking apps and 2 more", "1 day. Stored only on this phone."
        assertEquals("D104 default", "Stops when you tap · 5 min max", SettingsSummary.timing(s))
        assertEquals("Stops after a 1.5 s pause · 5 min max", SettingsSummary.timing(s.copy(endpointSilenceMs = 1500)))
        assertEquals("Stops when you tap · 20 min max", SettingsSummary.timing(s.copy(endpointSilenceMs = 0, capMinutes = 20)))
        assertEquals("Stops after a 2 s pause · 1 min max", SettingsSummary.timing(s.copy(endpointSilenceMs = 2000, capMinutes = 1)))
        // UX A13: the Carousel's items first, then the bubble.
        assertEquals("5 items · 100% · shrinks to a dot", SettingsSummary.bubble(s, 5))
        assertEquals("1 item · 100%", SettingsSummary.bubble(s.copy(shrinkBubble = false), 1))
        assertEquals("5 items · 75% · shrinks when idle", SettingsSummary.bubble(s.copy(shrinkToDot = false, bubbleScale = 0.75f), 5))
        assertEquals("Banking apps", SettingsSummary.apps(s))
        assertEquals("Banking apps and 1 more", SettingsSummary.apps(s.copy(userDenylist = setOf("a.b"))))
        assertEquals("Banking apps and 2 more", SettingsSummary.apps(s.copy(userDenylist = setOf("a.b", "c.d"))))
        assertEquals("Until you delete it. Stored only on this phone.", SettingsSummary.keepHistory(Retention.KEEP))
        assertEquals("1 day. Stored only on this phone.", SettingsSummary.keepHistory(Retention.DAY))
        assertEquals("Off. Nothing is saved.", SettingsSummary.keepHistory(Retention.NEVER))
        assertEquals("Keep everything", SettingsSummary.history(Retention.KEEP))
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

    private fun on(vararg m: Pair<Functions.Fn, Functions.Engine>) = dev.copy(functions = m.toMap())

    /** [d] with an AI server set up, its address the consent (D121). */
    private fun withAi(d: DevSettings) = CloudPage.withCustom(d) { CustomCleanupSettings("http://10.0.0.5:4000/v1", "example-chat").withConsent(1) }

    @Test fun enginesRowNamesTheSetUpEngines() {
        FakeCustomAddress.install()
        val key = Functions.Setup(openRouterKey = true)
        assertEquals("This phone", SettingsSummary.engines(DevSettings.defaults(), Functions.Setup()))
        assertEquals("OpenRouter", SettingsSummary.engines(DevSettings.defaults(), key))
        assertEquals("Murmur server", SettingsSummary.engines(dev, Functions.Setup()))
        // Not checked, used or not: only the names.
        assertEquals("Murmur server · OpenRouter", SettingsSummary.engines(dev, key))
        assertEquals("Murmur server · OpenRouter", SettingsSummary.engines(on(READ_ALOUD to SERVER, CLEANUP to OPENROUTER), key))
        assertEquals("Murmur server · AI server · OpenRouter", SettingsSummary.engines(withAi(dev), key))
    }

    @Test fun enginesRowSaysOnlyWhatIsWrongWithAnEngineInUse() {
        FakeCustomAddress.install()
        val key = Functions.Setup(openRouterKey = true)
        val used = on(READ_ALOUD to SERVER, CLEANUP to OPENROUTER)
        fun row(d: DevSettings, setup: Functions.Setup, vararg errors: Pair<Functions.Engine, String>) = SettingsSummary.engines(d, setup, errors.toMap())

        // The Murmur server.
        assertEquals("Murmur server: not reachable", row(used, key, SERVER to "connect_failed"))
        assertEquals("Murmur server: not reachable", row(used, key, SERVER to "timeout"))
        assertEquals("Murmur server: locked out", row(used, key, SERVER to Lockout.CODE))
        assertEquals("Murmur server: key rejected", row(used, key, SERVER to "auth_failed"))
        assertEquals("Murmur server: error", row(used, key, SERVER to "cert_untrusted"))
        assertEquals("Read aloud needs a key", "Murmur server: no key", row(used.copy(token = ""), key))
        val speech = on(SPEECH to SERVER).copy(token = "")
        assertEquals("speech needs one only if the server says so", "Murmur server · OpenRouter", row(speech, key))
        assertEquals("Murmur server: no key", row(speech, key, SERVER to "auth_failed"))
        assertEquals("Murmur server: not set up", row(used.copy(host = "", token = ""), key))

        // OpenRouter.
        assertEquals("OpenRouter: no key", row(used, Functions.Setup()))
        assertEquals("OpenRouter: key rejected", row(used, key, OPENROUTER to "auth_failed"))
        assertEquals("OpenRouter: not reachable", row(used, key, OPENROUTER to "connect_failed"))

        // The AI server: its key is optional, and only for its own address (D228).
        val ai = withAi(on(CLEANUP to OWN_AI))
        assertEquals("Murmur server · AI server", row(ai, Functions.Setup()))
        assertEquals("AI server: not reachable", row(ai, Functions.Setup(), OWN_AI to "connect_failed"))
        assertEquals("AI server: no key", row(ai, Functions.Setup(), OWN_AI to "auth_failed"))
        assertEquals("AI server: no key", row(CloudPage.withCustom(ai) { copy(consentAtMs = 0) }, Functions.Setup(ownAiKey = true)))
        assertEquals("AI server: key rejected", row(ai, Functions.Setup(ownAiKey = true), OWN_AI to "auth_failed"))
        assertEquals("AI server: not set up", row(CloudPage.withCustom(ai) { copy(model = "") }, Functions.Setup()))
        assertEquals("AI server: error", row(ai, Functions.Setup(), OWN_AI to ""))

        // Two problems: the first, in the Engines page's order.
        assertEquals("Murmur server: not reachable", row(used, Functions.Setup(), SERVER to "connect_failed"))
        // No function uses it: its problem isn't one.
        assertEquals("Murmur server · OpenRouter", row(on(SPEECH to DEVICE), key, SERVER to "connect_failed", OPENROUTER to "auth_failed"))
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
        // The drawer's Engines card shows the same text.
        assertEquals("Murmur server · $speech", ShellPages.speechLine(onServer, true, models).text)
        assertEquals("Murmur server · Qwen 2.5 1.5B (cleanup)", ShellPages.cleanupLine(onServer, models).text)
    }

    @Test fun openRouterLineSaysTheKeyAndThisMonthsCost() {
        val u = CloudUsage("2026-10", listOf(CloudUsage.ProviderUsage("openrouter", costUsd = 0.30), CloudUsage.ProviderUsage("openrouter", costUsd = 0.12, purpose = CloudUsage.PURPOSE_CLEANUP)))
        assertEquals("OpenRouter · key saved · \$0.42 this month", SettingsSummary.openRouter(true, u))
        assertEquals("OpenRouter · no key · \$0 this month", SettingsSummary.openRouter(false, CloudUsage()))
        // D52: the AI server's spend is not OpenRouter's.
        val custom = u.copy(providers = u.providers + CloudUsage.ProviderUsage(LiteLLM.ID, requests = 4, costUsd = 3.0, purpose = CloudUsage.PURPOSE_CLEANUP))
        assertEquals("OpenRouter · key saved · \$0.42 this month", SettingsSummary.openRouter(true, custom))
    }

    @Test fun cloudSpeechRowStaysWithTheAiServerForCleanup() {
        val d = DevSettings.defaults()
        assertEquals("Sends audio · asks first", SettingsSummary.cloudEngine(d, hasKey = true))
        val on = CloudPage.enableStt(d, 1)
        val ll = on.copy(cloud = on.cloud.copy(cleanupProvider = CleanupProvider.CUSTOM))
        assertEquals(SettingsSummary.cloudEngine(on, hasKey = true), SettingsSummary.cloudEngine(ll, hasKey = true))
    }

    @Test fun engineLines() {
        assertEquals("Parakeet · works offline", SettingsSummary.phoneEngine(s.copy(asrEngine = AsrEngine.PARAKEET), "w.bin", "pk"))
        assertEquals("Whisper · works offline", SettingsSummary.phoneEngine(s.copy(asrEngine = AsrEngine.PARAKEET), "w.bin", null))
        assertEquals("No model yet", SettingsSummary.phoneEngine(s, null, null))
        assertEquals("Sends audio · asks first", SettingsSummary.cloudEngine(dev, hasKey = false))
        val on = CloudPage.enableStt(dev, 1)
        assertEquals("Sends audio · " + OpenRouter.DEFAULT_STT_MODEL.substringAfter('/'), SettingsSummary.cloudEngine(on, hasKey = true))
        assertEquals("Sends audio · " + OpenRouter.DEFAULT_STT_MODEL.substringAfter('/') + " · no key", SettingsSummary.cloudEngine(on, hasKey = false))
    }

    @Test fun phoneModelCardLine() {
        val oct20 = java.time.LocalDate.of(2026, 10, 20).atStartOfDay(java.time.ZoneOffset.UTC).toInstant().toEpochMilli()
        val date = { ms: Long -> java.time.format.DateTimeFormatter.ofPattern("MMM d", java.util.Locale.US).withZone(java.time.ZoneOffset.UTC).format(java.time.Instant.ofEpochMilli(ms)) }
        assertEquals("English · 640 MB · imported Oct 20", SettingsSummary.modelLine(AsrEngine.PARAKEET, "parakeet-tdt-0.6b-v2-int8", 640_000_000, oct20, date))
        assertEquals("English · 60 MB · imported Oct 20", SettingsSummary.modelLine(AsrEngine.WHISPER, "ggml-base.en-q5_1.bin", 60_000_000, oct20, date))
        assertEquals("Many languages · 60 MB", SettingsSummary.modelLine(AsrEngine.WHISPER, "ggml-base-q5_1.bin", 60_000_000, 0, date))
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

    @Test fun hubWarnings() {
        assertTrue(SettingsSummary.warnings(s, parakeet = null, llm = null).isEmpty())
        assertEquals(
            listOf(SettingsSummary.WARN_MOCK, SettingsSummary.WARN_NO_PARAKEET, SettingsSummary.WARN_NO_LLM),
            SettingsSummary.warnings(s.copy(mockEngine = true, llmEnabled = true, asrEngine = AsrEngine.PARAKEET), parakeet = null, llm = null),
        )
    }

    @Test fun readAloudLanguagesAreEnglishHebrewTheChosenTheKeyboardsAndTheSavedOnes() {
        assertEquals(listOf("en", "he"), SettingsPages.readAloudLanguages(Settings(), emptyList()))
        assertEquals("Automatic / Keyboard add no row", listOf("en", "he"),
            SettingsPages.readAloudLanguages(Settings(language = Settings.LANGUAGE_KEYBOARD), emptyList()))
        assertEquals("Phone language = the device's", listOf("en", "he", "it"),
            SettingsPages.readAloudLanguages(Settings(language = Settings.LANGUAGE_UNSET), emptyList(), phone = "it"))
        assertEquals(
            listOf("en", "he", "fr", "de", "es"),
            SettingsPages.readAloudLanguages(Settings(language = "fr", readAloudVoices = mapOf("es" to "es-es-x-local")), listOf("iw", "de", "fr")),
        )
    }

    @Test fun readAloudRowSaysTheSpeedAndWhoseVoiceReads() {
        assertEquals("1× · automatic voices", SettingsSummary.readAloud(Settings(), 1f))
        assertEquals("1.25× · voice set for English and Hebrew",
            SettingsSummary.readAloud(Settings(readAloudVoices = mapOf("he" to "h", "en" to "e")), 1.25f))
        assertEquals("0.5× · the Murmur server's voice first", SettingsSummary.readAloud(Settings(readAloudServerModel = "tts-1"), 0.5f))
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
