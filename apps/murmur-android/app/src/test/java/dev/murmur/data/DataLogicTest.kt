package dev.murmur.data

import dev.murmur.core.CleanupLevel
import dev.murmur.core.DictEntry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RetentionTest {
    private val day = 86_400_000L

    @Test fun keepForeverHasNoCutoff() = assertNull(Retention.KEEP.cutoff(now = 10 * day))

    @Test fun oneDayCutoff() = assertEquals(9 * day, Retention.DAY.cutoff(now = 10 * day))

    @Test fun neverStoresNothing() {
        assertTrue(!Retention.NEVER.stores)
        assertTrue(Retention.KEEP.stores)
    }

    @Test fun parsesStoredNameWithFallback() {
        assertEquals(Retention.DAY, Retention.fromKey("day"))
        assertEquals(Retention.KEEP, Retention.fromKey("garbage"))
    }
}

class DictionaryMergeTest {
    @Test fun importReplacesSameWordCaseInsensitivelyAndKeepsOthers() {
        val existing = listOf(DictEntry("Tailscale"), DictEntry("sig", "old", true))
        val incoming = listOf(DictEntry("tailscale", "Tailscale VPN"), DictEntry("new"))
        val merged = DictionaryMerge.merge(existing, incoming)
        assertEquals(listOf(DictEntry("sig", "old", true), DictEntry("tailscale", "Tailscale VPN"), DictEntry("new")), merged)
    }

    @Test fun duplicateWordsInImportKeepLast() {
        val merged = DictionaryMerge.merge(emptyList(), listOf(DictEntry("a", "1"), DictEntry("A", "2")))
        assertEquals(listOf(DictEntry("A", "2")), merged)
    }
}

class SettingsTest {
    @Test fun sessionConfigFromSettings() {
        val s = Settings(language = "de", cleanup = CleanupLevel.NONE)
        val dict = listOf(DictEntry("x"))
        val c = s.toSessionConfig(dict)
        assertEquals(listOf("de"), c.languages)
        assertEquals(dict, c.dictionary)
        assertEquals(CleanupLevel.NONE, c.cleanupLevel)
    }

    @Test fun autoLanguageSendsEmptyList() = assertTrue(Settings(language = "auto").toSessionConfig(emptyList()).languages.isEmpty())

    @Test fun capMinutesBecomeSessionCap() = assertEquals(120_000L, Settings(capMinutes = 2).sessionCap().capMs)
}

class FieldContextBuilderTest {
    private val text = "a".repeat(600) + "SEL" + "b".repeat(700)

    @Test fun splitsAroundSelectionAndTruncatesTo500() {
        val c = FieldContextBuilder.build("com.Slack", inputType = 0x1, surrounding = text, selStart = 600, selEnd = 603)
        assertEquals(500, c.before.length)
        assertEquals("SEL", c.selected)
        assertEquals(500, c.after.length)
        assertEquals("work_chat", c.appCategory)
        assertEquals("com.Slack", c.appId)
    }

    @Test fun excludedFieldGetsBlankText() {
        val c = FieldContextBuilder.build("com.foo", inputType = 0x11 /* URI */, surrounding = "secret", selStart = 6, selEnd = 6)
        assertEquals("", c.before)
        assertEquals("com.foo", c.appId)
    }

    @Test fun bankingAppGetsBlankText() {
        val c = FieldContextBuilder.build("com.chase.sig.android", inputType = 0x1, surrounding = "x", selStart = 1, selEnd = 1)
        assertEquals("", c.before)
    }

    @Test fun unknownContextIsEmpty() {
        val c = FieldContextBuilder.build("com.foo", inputType = 0x1, surrounding = null, selStart = -1, selEnd = -1)
        assertEquals("", c.before)
        assertEquals("", c.after)
    }

    @Test fun reversedOutOfRangeSelectionIsNormalized() {
        val c = FieldContextBuilder.build("com.foo", inputType = 0x1, surrounding = "hello", selStart = 9, selEnd = 2)
        assertEquals("he", c.before)
        assertEquals("llo", c.selected)
        assertEquals("", c.after)
    }

    @Test fun handsFreeEndpointPref() {
        assertEquals("D104: off by default", null, Settings().handsFreeEndpointMs())
        assertEquals(1500, Settings(endpointSilenceMs = 1500).handsFreeEndpointMs())
        assertEquals(null, Settings(endpointSilenceMs = 0).handsFreeEndpointMs())
        assertEquals(300, Settings(endpointSilenceMs = 10).handsFreeEndpointMs())
        assertEquals(0, Settings.parseEndpointMs(""))
        assertEquals(0, Settings.parseEndpointMs("0"))
        assertEquals(10_000, Settings.parseEndpointMs("99999"))
        assertEquals(1500, Settings.parseEndpointMs(" 1500 "))
        assertEquals("toSessionConfig leaves it for the controller (hands-free only)", null, Settings().toSessionConfig(emptyList()).endpointSilenceMs)
    }

    /** The SQL the history store runs so deleted rows do not linger on disk. */
    @Test fun historyHygieneStatements() {
        assertEquals("PRAGMA secure_delete=ON", HistoryHygiene.ON_OPEN)
        assertEquals("PRAGMA wal_checkpoint(TRUNCATE)", HistoryHygiene.AFTER_DELETE)
        assertEquals("VACUUM", HistoryHygiene.AFTER_CLEAR)
        val src = java.io.File("src/main/java/dev/murmur/data/Stores.kt").readText()
        for (f in listOf("fun delete(", "fun clear(")) {
            val body = src.substringAfter(f).substringBefore("\n    fun ")
            assertTrue("$f scrubs", body.contains("scrub("))
        }
        assertTrue(src.contains("override fun onConfigure"))
    }

    // ---- D22 (docs/proposals/streaming-asr-shell-api.md §1-2, §5) ----

    @Test fun everyDictationSendsLiveTranscription() {
        // D114: no setting. The core runs it where the engine can (this phone, a D22 server).
        assertEquals(800, Settings().toSessionConfig(emptyList()).segmentPauseMs)
    }

    @Test fun callRecordingsStillNeverSegment() {
        // Routes that can't stream behave as before: a call or meeting chunk is one whole decode.
        assertNull(dev.murmur.calls.CallEngine.session(Settings(), emptyList(), "auto").segmentPauseMs)
    }

    @Test fun endpointDefaultMigratesOnlyTheOldDefault() {
        assertEquals("never saved: a fresh install (D104 writes 1500 for one from before)", 0, Settings.migrateEndpointMs(stored = null, migrated = false))
        assertEquals("still at the old default", 1500, Settings.migrateEndpointMs(stored = 2000, migrated = false))
        assertEquals("user value kept", 3000, Settings.migrateEndpointMs(stored = 3000, migrated = false))
        assertEquals("user turned it off", 0, Settings.migrateEndpointMs(stored = 0, migrated = false))
        assertEquals("2000 chosen after the migration is kept", 2000, Settings.migrateEndpointMs(stored = 2000, migrated = true))
    }

}

/** English dictations came out as Bulgarian with `auto` on 2 s clips (findings). */
class LanguageDefaultTest {
    private val multi = LoadedAsr(dev.murmur.core.AsrEngine.WHISPER, "ggml-base-q5_1.bin")
    private val english = LoadedAsr(dev.murmur.core.AsrEngine.WHISPER, "ggml-base.en-q5_1.bin")
    private val parakeet = LoadedAsr(dev.murmur.core.AsrEngine.PARAKEET, "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8")

    @Test fun unsetFollowsThePhoneLanguageOnAMultilingualWhisper() {
        assertEquals("en", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "en", multi))
        assertEquals("de", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "de", multi))
    }

    @Test fun unsetIsAutoWithoutAMultilingualWhisper() {
        assertEquals("English-only whisper", "auto", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "en", english))
        assertEquals("Parakeet", "auto", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "en", parakeet))
        assertEquals("no local engine (server / cloud only)", "auto", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "en", null))
    }

    @Test fun unsetIsAutoWhenWhisperDoesNotKnowThePhoneLanguage() {
        assertEquals("auto", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "fil", multi))
        assertEquals("auto", LanguageDefault.effective(Settings.LANGUAGE_UNSET, null, multi))
        assertEquals("auto", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "", multi))
    }

    @Test fun legacyJavaCodesAreNormalised() {
        assertEquals("he", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "iw", multi))
        assertEquals("id", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "in", multi))
        assertEquals("yi", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "ji", multi))
        assertEquals("whisper's Javanese code", "jw", LanguageDefault.effective(Settings.LANGUAGE_UNSET, "jv", multi))
    }

    @Test fun explicitChoicesAreKept() {
        assertEquals("auto", LanguageDefault.effective("auto", "en", multi))
        assertEquals("fr", LanguageDefault.effective("fr", "en", multi))
        assertEquals("fr", LanguageDefault.effective("fr", "en", english))
    }

    @Test fun multilingualDetectionFromTheFileName() {
        assertTrue(LanguageDefault.isMultilingual(multi))
        assertTrue(LanguageDefault.isMultilingual(LoadedAsr(dev.murmur.core.AsrEngine.WHISPER, "ggml-large-v3-turbo-q5_0.bin")))
        assertTrue(LanguageDefault.isMultilingual(LoadedAsr(dev.murmur.core.AsrEngine.WHISPER, "ggml-small.bin")))
        assertTrue(!LanguageDefault.isMultilingual(english))
        assertTrue(!LanguageDefault.isMultilingual(LoadedAsr(dev.murmur.core.AsrEngine.WHISPER, "ggml-small.en.bin")))
        assertTrue(!LanguageDefault.isMultilingual(LoadedAsr(dev.murmur.core.AsrEngine.WHISPER, "ggml-tiny.en-q8_0.bin")))
        assertTrue("distil-whisper is English-only", !LanguageDefault.isMultilingual(LoadedAsr(dev.murmur.core.AsrEngine.WHISPER, "ggml-distil-large-v3.bin")))
        assertTrue(!LanguageDefault.isMultilingual(parakeet))
    }

    @Test fun storedAutoFromBeforeTheChangeBecomesUnsetOnce() {
        // Settings are saved as a whole and "auto" was the first, default entry: a stored "auto"
        // from before is almost always the untouched default (as the D22 endpoint migration).
        assertEquals(Settings.LANGUAGE_UNSET, Settings.migrateLanguage(stored = "auto", migrated = false))
        assertEquals(Settings.LANGUAGE_UNSET, Settings.migrateLanguage(stored = null, migrated = false))
        assertEquals(Settings.LANGUAGE_UNSET, Settings.migrateLanguage(stored = null, migrated = true))
        assertEquals("auto chosen after the change is kept", "auto", Settings.migrateLanguage(stored = "auto", migrated = true))
        assertEquals("en", Settings.migrateLanguage(stored = "en", migrated = false))
    }

    @Test fun automaticIsTheDefaultForNewInstallsAndUntouchedOldDefaultsOnce() {
        fun m(stored: String?, migrated: Boolean, keyboardMigrated: Boolean, autoMigrated: Boolean = false) =
            Settings.migrateDefaultLanguage(stored, migrated, keyboardMigrated, autoMigrated)
        assertEquals(Settings.LANGUAGE_AUTO, Settings().language)
        assertEquals("new install", Settings.LANGUAGE_AUTO, m(null, migrated = false, keyboardMigrated = false))
        assertEquals("never saved", Settings.LANGUAGE_AUTO, m(null, migrated = true, keyboardMigrated = true, autoMigrated = true))
        assertEquals("phone language the D37 move never reached", Settings.LANGUAGE_AUTO, m(Settings.LANGUAGE_UNSET, migrated = true, keyboardMigrated = false))
        assertEquals("untouched auto from before 2026-10-23", Settings.LANGUAGE_AUTO, m("auto", migrated = false, keyboardMigrated = false))
        assertEquals("auto picked after 2026-10-23", "auto", m("auto", migrated = true, keyboardMigrated = false))
    }

    @Test fun savedKeyboardLanguageMovesToAutomaticOnce() {
        val kb = Settings.LANGUAGE_KEYBOARD
        assertEquals("D113 move", Settings.LANGUAGE_AUTO, Settings.migrateDefaultLanguage(kb, migrated = true, keyboardMigrated = true, autoMigrated = false))
        assertEquals(
            "Keyboard language picked again after the move is kept",
            kb, Settings.migrateDefaultLanguage(kb, migrated = true, keyboardMigrated = true, autoMigrated = true),
        )
    }

    @Test fun otherPicksSurviveTheAutomaticMove() {
        for (auto in listOf(false, true)) {
            assertEquals("explicit language", "en", Settings.migrateDefaultLanguage("en", migrated = true, keyboardMigrated = true, autoMigrated = auto))
            assertEquals("explicit Hebrew", "he", Settings.migrateDefaultLanguage("he", migrated = true, keyboardMigrated = true, autoMigrated = auto))
            assertEquals(
                "phone language picked after D37",
                Settings.LANGUAGE_UNSET, Settings.migrateDefaultLanguage(Settings.LANGUAGE_UNSET, migrated = true, keyboardMigrated = true, autoMigrated = auto),
            )
            assertEquals("Automatic", "auto", Settings.migrateDefaultLanguage("auto", migrated = true, keyboardMigrated = true, autoMigrated = auto))
        }
    }

    @Test fun automaticSendsNoLanguageOffThePhone() {
        // D113: the server (or cloud) identifies the language itself, even with a Hebrew keyboard.
        val he = setOf("he")
        val auto = Settings.LANGUAGE_AUTO
        val server = LanguageDefault.resolve(auto, "en", multi, he, keyboard = "he", offPhone = true)
        assertEquals(LanguageDefault.Resolved("auto", LanguageDefault.Source.FIXED), server)
        assertTrue(server.sessionLanguages.isEmpty())
        val phone = LanguageDefault.resolve(auto, "en", multi, he, keyboard = "he", offPhone = false)
        assertEquals(listOf("he"), phone.sessionLanguages)
        assertEquals("other settings ignore it", "he", LanguageDefault.effective("he", "en", multi, he))
        assertEquals(
            "Keyboard language still forces it",
            "he", LanguageDefault.resolve(Settings.LANGUAGE_KEYBOARD, "en", multi, he, keyboard = "he", offPhone = true).language,
        )
    }

    @Test fun automaticOnThePhoneRereadsTheKeyboardAtTheStop() {
        val he = setOf("he")
        val auto = Settings.LANGUAGE_AUTO
        assertTrue(LanguageDefault.rereadsAtStop(auto, he, offPhone = false))
        assertTrue("server: its language ID decides", !LanguageDefault.rereadsAtStop(auto, he, offPhone = true))
        assertTrue("no language model: nothing for the keyboard to pick", !LanguageDefault.rereadsAtStop(auto, emptySet(), offPhone = false))
        assertTrue(LanguageDefault.rereadsAtStop(Settings.LANGUAGE_KEYBOARD, emptySet(), offPhone = true))
        assertTrue(!LanguageDefault.rereadsAtStop("en", he, offPhone = false))
        assertTrue(!LanguageDefault.rereadsAtStop(Settings.LANGUAGE_UNSET, he, offPhone = false))
        // English keyboard at the start, Hebrew at the stop: the stop language differs, so the
        // recording runs again on the Hebrew model (D58).
        val start = LanguageDefault.resolve(auto, "en", multi, he, keyboard = "en")
        val stop = LanguageDefault.resolve(auto, "en", multi, he, keyboard = "he")
        assertTrue(start.sessionLanguages.isEmpty())
        assertEquals(listOf("he"), stop.sessionLanguages)
        assertEquals(LoadSet.Language("he"), LoadSet.of(stop.language, hebrewInstalled = true, keepBoth = false) { true })
    }

    @Test fun automaticUsesAnInstalledLanguageModelForItsKeyboardElseDetects() {
        val he = setOf("he")
        val auto = Settings.LANGUAGE_AUTO
        assertEquals(
            "Hebrew keyboard + Hebrew model",
            LanguageDefault.Resolved("he", LanguageDefault.Source.KEYBOARD),
            LanguageDefault.resolve(auto, "en", multi, he, keyboard = "iw"),
        )
        assertEquals("English-only default model", "he", LanguageDefault.effective(auto, "en", parakeet, he, keyboard = "he"))
        assertEquals(
            "English keyboard: detect",
            LanguageDefault.Resolved("auto", LanguageDefault.Source.FIXED),
            LanguageDefault.resolve(auto, "iw", multi, he, keyboard = "en"),
        )
        assertEquals("no Hebrew model: detect, never forced", "auto", LanguageDefault.effective(auto, "en", multi, keyboard = "he"))
        assertEquals("German keyboard on multilingual whisper: detect", "auto", LanguageDefault.effective(auto, "en", multi, he, keyboard = "de"))
        assertEquals("keyboard unknown", "auto", LanguageDefault.effective(auto, "iw", multi, he, keyboard = null))
    }

    /** D239: a phone with a Hebrew model alone could not dictate with an English keyboard: Automatic waited for a default model. */
    @Test fun automaticIsTheLanguageOfTheOnlyModel() {
        val he = setOf("he")
        val auto = Settings.LANGUAGE_AUTO
        for (keyboard in listOf("en", null)) assertEquals(
            LanguageDefault.Resolved("he", LanguageDefault.Source.MODEL),
            LanguageDefault.resolve(auto, "en", null, he, keyboard = keyboard, only = true),
        )
        assertEquals(LanguageDefault.Source.KEYBOARD, LanguageDefault.resolve(auto, "en", null, he, keyboard = "he", only = true).source)
        assertEquals("a server detects it", "auto", LanguageDefault.resolve(auto, "en", null, he, offPhone = true, only = true).language)
        assertEquals("no model at all", "auto", LanguageDefault.resolve(auto, "en", null, only = true).language)
        assertEquals("a choice stays", "en", LanguageDefault.resolve("en", "en", null, he, only = true).language)
    }

    @Test fun keyboardSubtypeMapsToWhisperCodes() {
        assertEquals("he", KeyboardLanguage.of("he-IL", "iw_IL"))
        assertEquals("deprecated locale when the tag is empty", "he", KeyboardLanguage.of("", "iw_IL"))
        assertEquals("he", KeyboardLanguage.of(null, "iw"))
        assertEquals("he", KeyboardLanguage.of("iw-IL", null))
        assertEquals("en", KeyboardLanguage.of("en-US", "en_US"))
        assertEquals("de", KeyboardLanguage.of("DE", ""))
        assertEquals("yi", KeyboardLanguage.of("ji", null))
        assertEquals("id", KeyboardLanguage.of("in-ID", null))
        assertEquals("zh", KeyboardLanguage.of("zh-Hant-TW", null))
    }

    @Test fun keyboardSubtypeWithoutAKnownLanguageIsNull() {
        assertEquals(null, KeyboardLanguage.of(null, null))
        assertEquals(null, KeyboardLanguage.of("", ""))
        assertEquals(null, KeyboardLanguage.of("  ", " "))
        assertEquals("emoji / handwriting subtypes", null, KeyboardLanguage.of("und", ""))
        assertEquals(null, KeyboardLanguage.of("zz", null))
        assertEquals(null, KeyboardLanguage.of("fil-PH", null))
    }

    @Test fun keyboardSettingFollowsTheKeyboard() {
        val he = setOf("he")
        assertEquals(
            LanguageDefault.Resolved("he", LanguageDefault.Source.KEYBOARD),
            LanguageDefault.resolve(Settings.LANGUAGE_KEYBOARD, "en", parakeet, he, keyboard = "he"),
        )
        assertEquals("Hebrew model wins over an English-only default", "he", LanguageDefault.effective(Settings.LANGUAGE_KEYBOARD, "en", english, he, keyboard = "iw"))
        assertEquals("multilingual whisper", "de", LanguageDefault.effective(Settings.LANGUAGE_KEYBOARD, "en", multi, keyboard = "de"))
        assertEquals("English keyboard over a Hebrew phone", "en", LanguageDefault.effective(Settings.LANGUAGE_KEYBOARD, "iw", multi, he, keyboard = "en"))
        assertEquals(
            "English-only model: auto, as with the phone language",
            LanguageDefault.Resolved("auto", LanguageDefault.Source.KEYBOARD),
            LanguageDefault.resolve(Settings.LANGUAGE_KEYBOARD, "en", parakeet, keyboard = "en"),
        )
    }

    @Test fun keyboardSettingFallsBackToThePhoneLanguage() {
        assertEquals(
            LanguageDefault.Resolved("de", LanguageDefault.Source.PHONE),
            LanguageDefault.resolve(Settings.LANGUAGE_KEYBOARD, "de", multi, keyboard = null),
        )
        assertEquals(
            "unknown keyboard language",
            LanguageDefault.Resolved("he", LanguageDefault.Source.PHONE),
            LanguageDefault.resolve(Settings.LANGUAGE_KEYBOARD, "iw", null, setOf("he"), keyboard = "zz"),
        )
        assertEquals(
            LanguageDefault.Resolved("auto", LanguageDefault.Source.PHONE),
            LanguageDefault.resolve(Settings.LANGUAGE_KEYBOARD, "en", parakeet),
        )
    }

    @Test fun otherSettingsIgnoreTheKeyboard() {
        assertEquals(
            LanguageDefault.Resolved("en", LanguageDefault.Source.PHONE),
            LanguageDefault.resolve(Settings.LANGUAGE_UNSET, "en", multi, setOf("he"), keyboard = "he"),
        )
        assertEquals(
            LanguageDefault.Resolved("fr", LanguageDefault.Source.FIXED),
            LanguageDefault.resolve("fr", "en", multi, setOf("he"), keyboard = "he"),
        )
        assertEquals(LanguageDefault.Source.FIXED, LanguageDefault.resolve("auto", "en", multi, keyboard = "he").source)
    }

    @Test fun sessionConfigUsesTheEffectiveLanguage() {
        assertEquals(listOf("de"), Settings().toSessionConfig(emptyList(), language = "de").languages)
        assertTrue("unset, unresolved → auto", Settings(language = Settings.LANGUAGE_UNSET).toSessionConfig(emptyList()).languages.isEmpty())
        assertEquals(listOf("fr"), Settings(language = "fr").toSessionConfig(emptyList()).languages)
    }

    @Test fun label() {
        assertEquals("English (phone language)", LanguageDefault.label(Settings.LANGUAGE_UNSET, "en"))
        assertEquals("Auto-detect (phone language not used: model is English-only or unknown)", LanguageDefault.label(Settings.LANGUAGE_UNSET, "auto"))
        assertEquals("Automatic", LanguageDefault.label("auto", "auto"))
        assertEquals("Hebrew (Automatic: Hebrew keyboard and model)", LanguageDefault.label("auto", "he", LanguageDefault.Source.KEYBOARD))
        assertEquals("Hebrew (Automatic: the one model on this phone)", LanguageDefault.label("auto", "he", LanguageDefault.Source.MODEL))
        assertEquals("German", LanguageDefault.label("de", "de"))
        val kb = Settings.LANGUAGE_KEYBOARD
        assertEquals("Hebrew (keyboard language)", LanguageDefault.label(kb, "he", LanguageDefault.Source.KEYBOARD))
        assertEquals("English (phone language; keyboard language unknown)", LanguageDefault.label(kb, "en", LanguageDefault.Source.PHONE))
        assertEquals("Auto-detect (keyboard language not used: model is English-only or unknown)", LanguageDefault.label(kb, "auto", LanguageDefault.Source.KEYBOARD))
        assertEquals("Auto-detect (keyboard language unknown; phone language not used)", LanguageDefault.label(kb, "auto", LanguageDefault.Source.PHONE))
    }
}
