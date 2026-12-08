package dev.murmur.data

import dev.murmur.core.CleanupLevel
import dev.murmur.core.DictEntry
import dev.murmur.core.FieldContext
import dev.murmur.core.SessionConfig
import dev.murmur.policy.AppCategorizer
import dev.murmur.policy.BubbleVisibilityPolicy
import dev.murmur.policy.EditorInputType
import dev.murmur.session.SessionCap

/** History retention pref: keep / 24 h / never. */
enum class Retention(val key: String) {
    KEEP("keep"), DAY("day"), NEVER("never");

    val stores: Boolean get() = this != NEVER

    /** Rows older than this (epoch ms) are purged; null = keep everything. */
    fun cutoff(now: Long): Long? = when (this) {
        KEEP -> null
        DAY -> now - 86_400_000L
        NEVER -> Long.MAX_VALUE
    }

    companion object {
        fun fromKey(k: String?): Retention = entries.firstOrNull { it.key == k } ?: KEEP
    }
}

/**
 * Light / dark for the app's screens (Settings → Theme). Dark when nothing is stored: a fresh
 * install starts dark; an install from before the setting keeps System ([ThemeDefault], D104).
 * The bubble is always dark either way.
 */
enum class AppTheme(val key: String) {
    SYSTEM("system"), LIGHT("light"), DARK("dark");

    companion object {
        fun fromKey(k: String?): AppTheme = entries.firstOrNull { it.key == k } ?: DARK
    }
}

object DictionaryMerge {
    /** Import semantics: an incoming row replaces any existing row with the same word (case-insensitive). */
    fun merge(existing: List<DictEntry>, incoming: List<DictEntry>): List<DictEntry> {
        val inc = LinkedHashMap<String, DictEntry>()
        for (e in incoming) { val k = e.word.lowercase(); inc.remove(k); inc[k] = e }
        return existing.filter { it.word.lowercase() !in inc } + inc.values
    }
}

data class Settings(
    /**
     * Dictation language: a whisper code, [LANGUAGE_AUTO] = "Automatic" (detect; the default,
     * D113), [LANGUAGE_KEYBOARD] = the active keyboard's language at dictation start (the
     * default before D113), or [LANGUAGE_UNSET] = the phone's language when the loaded
     * whisper model is multilingual and knows it, else auto ([LanguageDefault]).
     */
    val language: String = LANGUAGE_AUTO,
    val cleanup: CleanupLevel = CleanupLevel.NONE,
    val retention: Retention = Retention.KEEP,
    /** D35: how many of the newest History rows keep their recording for "Retry with current settings" (0 = none). */
    val retryAudioKeep: Int = RetryLogic.DEFAULT_KEEP,
    val capMinutes: Int = 5,
    val mockEngine: Boolean = false,
    val userDenylist: Set<String> = emptySet(),
    /** Local LLM cleanup (murmur-llm plugin + an imported GGUF). Off by default. */
    val llmEnabled: Boolean = false,
    /** Live preview of partial transcripts next to the bubble. Off by default. */
    val livePreview: Boolean = DEFAULT_LIVE_PREVIEW,
    /** Shake to bring a snoozed bubble back / reveal it for 10 s. */
    val shakeToReveal: Boolean = true,
    /** Shrink the Ready bubble to 36dp after 5 s. */
    val shrinkBubble: Boolean = true,
    /** "Show the bubble": Everywhere (true, the default for every install) or only in text fields. */
    val bubbleEverywhere: Boolean = true,
    /** "Shrink to a dot": the shrunk bubble is drawn as a plain 16dp dot (touch target stays 36dp); only used while [shrinkBubble]. */
    val shrinkToDot: Boolean = true,
    /** "Bubble size": multiplies every bubble dimension; 0.75..1.5 on a 5 % grid ([bubbleScaleOf]). */
    val bubbleScale: Float = 1f,
    /** Command Mode's ✎ on the bubble's mode wheel (D154): off, while text is selected (default), or always (also speak-to-generate). */
    val commandButton: CommandButton = CommandButton.WITH_SELECTION,
    /**
     * D90: the Translate slice (⇄) on the bubble's mode wheel (D154): dictate, and it is typed translated.
     * null = automatic: shown while two or more keyboard languages are enabled ([showsTranslate]).
     */
    val translateButton: Boolean? = null,
    /** D90: the language the Translate button types in (whisper code); "" = the other keyboard language. */
    val translateTo: String = "",
    /** core-p1 deterministic spoken cleanup ("Auto-format punctuation, fillers and corrections"). */
    val spokenCleanup: Boolean = true,
    /** On-device ASR engine; Parakeet is English-only (D4/D12). */
    val asrEngine: dev.murmur.core.AsrEngine = dev.murmur.core.AsrEngine.WHISPER,
    /**
     * D19: a hands-free (tap) dictation ends after this much trailing silence; 0 = only when tapped
     * again, the default since D104 (it was 1.5 s; an install from before keeps that, [EndpointDefault]).
     */
    val endpointSilenceMs: Int = DEFAULT_ENDPOINT_SILENCE_MS,
    /** D27 "Writing style": per-bucket style; chats casual, email + other formal ([Styles] defaults). */
    val styles: dev.murmur.core.Styles = dev.murmur.core.Styles(),
    /** "Writing style → Apps": package → bucket, over the built-in [AppCategorizer] lists. */
    val appBuckets: Map<String, AppCategorizer.Category> = emptyMap(),
    /**
     * "Learn from my edits" (Windows `learn_from_edits`): after an insert, re-read that field for
     * up to 45 s and offer corrected words as Dictionary suggestions (never added without Add).
     */
    val learnFromEdits: Boolean = true,
    /**
     * D54 "Keep both languages loaded": with a Hebrew model and a default model installed, load
     * both at once so a keyboard-language switch never reloads (more RAM: ≈ 0.5 GB with whisper
     * base + Zipformer Hebrew, up to ≈ 1.1 GB with Parakeet). Off by default.
     */
    val keepBothLanguages: Boolean = false,
    /** Light / dark for the app's screens ([AppTheme]); dark by default (D104). */
    val theme: AppTheme = AppTheme.DARK,
    /** Read aloud's Reading speed, 0.5-2.0 (1 = normal; held to that range when read, [dev.murmur.service.SpeechPlayer.rate]). */
    val readAloudSpeed: Float = 1f,
    /**
     * Read aloud's voice per language: a [voiceLanguage] key ("en", "he") → an installed voice's name.
     * A language without one reads with the automatic voice for the selection's language.
     */
    val readAloudVoices: Map<String, String> = emptyMap(),
    /** Read aloud on the own AI server: its speech model ("" = off, the phone's voice reads) and voice ("" = its default). */
    val readAloudServerModel: String = "",
    val readAloudServerVoice: String = "",
    /**
     * D137: Read aloud with murmur-server's voice first whenever its address and token are saved: a curated voice id
     * ("" = the default, the first one; `ReadAloud.serverVoiceId`), or [SERVER_VOICE_OFF].
     */
    val readAloudMurmurVoice: String = "",
    /** AI cleanup › Give up after: the engine's time before the formatting rules are used ([GIVE_UP_AFTER_MS]). */
    val llmTimeoutMs: Long = ANDROID_LLM_TIMEOUT_MS,
) {
    /** D37 / D58: the dictation language follows the keyboard (read at the start and again at the stop). */
    val followsKeyboard: Boolean get() = language == LANGUAGE_KEYBOARD

    companion object {
        /**
         * D113 "Automatic", the default: the speech decides (whisper / the server's language ID);
         * an installed language model is also used when the keyboard is in that language
         * ([LanguageDefault.resolve]) when the phone has no spoken language ID; with the
         * language-ID model (D119) the phone identifies the language itself (D34).
         */
        const val LANGUAGE_AUTO = "auto"

        /** "Phone language": follow the phone ([LanguageDefault.effective]). */
        const val LANGUAGE_UNSET = ""

        /** D37 "Keyboard language": the active keyboard's language (D58: the one active when the recording stops), else the phone's. */
        const val LANGUAGE_KEYBOARD = "keyboard"

        /** [readAloudMurmurVoice]: never murmur-server's voice. */
        const val SERVER_VOICE_OFF = "off"

        /** A [readAloudVoices] key for a voice's or a selection's locale: its language, Java's old iw / in / ji as he / id / yi. */
        fun voiceLanguage(l: java.util.Locale): String = when (val c = l.language.lowercase()) {
            "iw" -> "he"
            "in" -> "id"
            "ji" -> "yi"
            else -> c
        }

        /** [readAloudVoices] as stored: one "en=voice name" per line. */
        fun formatVoices(m: Map<String, String>): String = m.toSortedMap().entries.joinToString("\n") { "${it.key}=${it.value}" }

        fun parseVoices(s: String): Map<String, String> = s.lines().mapNotNull { l ->
            val parts = l.split('=', limit = 2).map { it.trim() }
            if (parts.size != 2 || parts[0].isEmpty() || parts[1].isEmpty()) null else parts[0] to parts[1]
        }.toMap()

        /**
         * The one voice saved before voices were per language, under its own language: voice names start
         * with their tag ("en-us-x-iol-local").
         * shortcut: a name whose first part is not an ISO 639 language ("Carmit", "hebrew") is dropped and reads as
         * Automatic; look the voice up in the engine if such names turn up.
         */
        fun migrateVoice(old: String): Map<String, String> {
            val name = old.trim()
            val tag = java.util.Locale.forLanguageTag(name)
            val lang = voiceLanguage(tag)
            val iso = java.util.Locale.getISOLanguages().toSet()
            // Java's old codes: a JDK may list either iw or he.
            return if (lang.isNotEmpty() && (lang in iso || tag.language in iso)) mapOf(lang to name) else emptyMap()
        }

        /** [SessionConfig.languages] for an effective [language]: unset / "auto" = detect (empty). */
        fun sessionLanguages(language: String): List<String> =
            if (language == "auto" || language.isBlank()) emptyList() else listOf(language)

        /**
         * The stored language after the first default change (auto → phone language).
         * Settings are saved as a whole and "auto" was the first, default entry, so a stored
         * "auto" from before the change is almost always untouched: it becomes unset once
         * ([migrated] false). Anything else, and "auto" saved after the change, is kept.
         */
        fun migrateLanguage(stored: String?, migrated: Boolean): String = when {
            stored == null -> LANGUAGE_UNSET
            !migrated && stored == "auto" -> LANGUAGE_UNSET
            else -> stored
        }

        /**
         * The stored language after every default change, once each ([migrated] /
         * [keyboardMigrated] false = that change has not run on this store). Nothing stored (a
         * new install) is [LANGUAGE_AUTO] (D113). "Phone language" ([LANGUAGE_UNSET], the untouched
         * default before D37, after [migrateLanguage]) that the D37 move never reached
         * becomes [LANGUAGE_AUTO] too (D37 moved it to Keyboard language; D113 made Automatic the
         * default instead). D113, once ([autoMigrated] false): a stored Keyboard language (the
         * default since D37, so almost always untouched) becomes [LANGUAGE_AUTO]; Keyboard
         * language picked after that move is kept. An explicit language, Automatic and Phone
         * language are always kept.
         */
        fun migrateDefaultLanguage(stored: String?, migrated: Boolean, keyboardMigrated: Boolean, autoMigrated: Boolean): String {
            if (stored == null) return LANGUAGE_AUTO
            val v = migrateLanguage(stored, migrated)
            return when {
                !keyboardMigrated && v == LANGUAGE_UNSET -> LANGUAGE_AUTO
                !autoMigrated && v == LANGUAGE_KEYBOARD -> LANGUAGE_AUTO
                else -> v
            }
        }

        /** "Bubble size" slider: 75 %..150 % in 5 % steps, 100 % = the spec sizes. */
        val BUBBLE_SIZE_PERCENT = 75..150
        const val BUBBLE_SIZE_STEP_PERCENT = 5

        /** A stored or picked size, on the 5 % grid and inside the range (bad input = 100 %). */
        fun bubbleScaleOf(v: Float): Float {
            if (!v.isFinite()) return 1f
            val pct = kotlin.math.round(v * 100f / BUBBLE_SIZE_STEP_PERCENT).toInt() * BUBBLE_SIZE_STEP_PERCENT
            return pct.coerceIn(BUBBLE_SIZE_PERCENT) / 100f
        }

        /**
         * The AI cleanup strength when none was picked (stored NONE: the picker offers only
         * Light / Medium / High). Medium; it was Light. A picked strength is kept, and an
         * install from before keeps the Light it ran at ([StrengthDefault]).
         */
        val DEFAULT_STRENGTH = CleanupLevel.MEDIUM

        /** The strength a [stored] level runs at when AI cleanup is on. */
        fun strengthOf(stored: CleanupLevel) = stored.takeIf { it != CleanupLevel.NONE } ?: DEFAULT_STRENGTH

        /** Phones decode slower than the desktop default budget of 1.5 s. */
        const val ANDROID_LLM_TIMEOUT_MS = 3_000L
        /** AI cleanup › Give up after's choices (Windows' list). */
        val GIVE_UP_AFTER_MS = listOf(1_500L, 3_000L, 5_000L, 8_000L, 15_000L)
        const val PARTIAL_INTERVAL_MS = 1_500
        /**
         * Live preview starts off: partial decodes cost battery and can delay the commit
         * (docs/proposals/streaming-asr-latency.md). A stored choice is kept as is.
         */
        const val DEFAULT_LIVE_PREVIEW = false
        /** D104: a tap dictation ends only when tapped again, unless a silence is set. */
        const val DEFAULT_ENDPOINT_SILENCE_MS = 0
        /**
         * D22: `murmur_core::endpoint::RECOMMENDED_SILENCE_MS` (earlier 2000, [OLD_DEFAULT_ENDPOINT_SILENCE_MS]);
         * the default before D104, which older installs keep.
         */
        const val RECOMMENDED_ENDPOINT_SILENCE_MS = 1_500
        const val OLD_DEFAULT_ENDPOINT_SILENCE_MS = 2_000
        val ENDPOINT_RANGE_MS = 300..10_000
        /**
         * D22 live transcription, always on (D114): every dictation sends this
         * (`murmur_core::segment::RECOMMENDED_PAUSE_MS`). The core ignores it for an engine that
         * must not see audio before commit (the cloud route, D18); an older server ignores it too.
         */
        const val SEGMENT_PAUSE_MS = 800

        /**
         * The stored hands-free endpoint after the D22 default change. Settings are saved as a
         * whole, so a stored 2000 from before the change is almost always the untouched old
         * default: it becomes 1500 once ([migrated] false). Any other value, and anything saved
         * after the migration ran, is the user's and is kept. Nothing stored is a fresh install
         * (D104: [EndpointDefault] writes 1500 down for an install from before), so the default.
         */
        fun migrateEndpointMs(stored: Int?, migrated: Boolean): Int = when {
            stored == null -> DEFAULT_ENDPOINT_SILENCE_MS
            !migrated && stored == OLD_DEFAULT_ENDPOINT_SILENCE_MS -> RECOMMENDED_ENDPOINT_SILENCE_MS
            else -> stored
        }

        /** The Settings field: blank / 0 = off; anything else is clamped to [ENDPOINT_RANGE_MS]. */
        fun parseEndpointMs(text: String): Int {
            val v = text.trim().toIntOrNull() ?: return 0
            return if (v <= 0) 0 else v.coerceIn(ENDPOINT_RANGE_MS)
        }
    }

    /** `SessionConfig.endpoint_silence_ms` for a hands-free session; null = off. */
    fun handsFreeEndpointMs(): Int? = endpointSilenceMs.takeIf { it > 0 }?.coerceIn(ENDPOINT_RANGE_MS)

    /**
     * The effective cleanup level: LLM off → NONE; on with NONE selected → [strength]. NONE
     * (and `raw_mode`) only switch the LLM off: the deterministic formatting still runs whenever
     * [spokenCleanup] ("Auto-format") is on.
     */
    val effectiveCleanup: CleanupLevel
        get() = if (!llmEnabled) CleanupLevel.NONE else strength

    /** The strength AI cleanup runs at when it is on: the picked one, else [DEFAULT_STRENGTH]. */
    val strength: CleanupLevel
        get() = strengthOf(cleanup)

    /**
     * D28: with cloud cleanup on (OpenRouter, consent given) the LLM step runs even when the
     * on-device AI is off, at the chosen strength ([strength]). D36: likewise
     * with your server's cleanup on ([DevSettings.offPhoneCleanup]).
     */
    fun cleanupFor(cloudCleanup: Boolean): CleanupLevel =
        if (cloudCleanup && effectiveCleanup == CleanupLevel.NONE) strength
        else effectiveCleanup

    /** [language]: the effective one ([LanguageDefault.effective]); unset / "auto" = detect. [cloudCleanup]: see [cleanupFor]. */
    fun toSessionConfig(dictionary: List<DictEntry>, language: String = this.language, cloudCleanup: Boolean = false) = SessionConfig(
        languages = sessionLanguages(language),
        dictionary = dictionary,
        cleanupLevel = cleanupFor(cloudCleanup),
        rawMode = cleanupFor(cloudCleanup) == CleanupLevel.NONE,
        maxSamples = sessionCap().maxSamples,
        partialIntervalMs = if (livePreview) PARTIAL_INTERVAL_MS else null,
        llmTimeoutMs = llmTimeoutMs,
        spokenCleanup = spokenCleanup,
        segmentPauseMs = SEGMENT_PAUSE_MS,
        styles = styles,
    )

    /** [ctx] with the user's bucket for its app ([appBuckets]); unchanged when there is none. */
    fun withAppBucket(ctx: FieldContext): FieldContext =
        appBuckets[ctx.appId]?.let { ctx.copy(appCategory = it.coreName) } ?: ctx

    fun sessionCap() = SessionCap(capMinutes.coerceIn(1, 20) * 60_000L)
}

/**
 * The dictation language when the user has not chosen one (with `auto`, a 2 s English
 * clip on multilingual base came out as Bulgarian; whisper's language ID is unreliable on short,
 * accented phone speech). Unset = the phone's language if the loaded whisper model is
 * multilingual and whisper knows that language, else "auto". D37: [Settings.LANGUAGE_KEYBOARD]
 * applies the same rule to the active keyboard's language ([KeyboardLanguage]) and falls back to
 * the phone's when the keyboard's is unknown. Explicit choices are kept.
 */
object LanguageDefault {
    /** whisper.cpp's language codes (g_lang). */
    val WHISPER_LANGUAGES: Set<String> = (
        "en zh de es ru ko fr ja pt tr pl ca nl ar sv it id hi fi vi he uk el ms cs ro da hu ta no th ur hr bg lt la " +
            "mi ml cy sk te fa lv bn sr az sl kn et mk br eu is hy ne mn bs kk sq sw gl mr pa si km sn yo so af oc ka be " +
            "tg sd gu am yi lo uz fo ht ps tk nn mt sa lb my bo tl mg as tt haw ln ha ba jw su yue"
        ).split(' ').toSet()

    /** java.util.Locale's legacy codes and whisper's own Javanese code. */
    private val ALIASES = mapOf("iw" to "he", "in" to "id", "ji" to "yi", "jv" to "jw", "nb" to "no")

    /** "iw" → "he", "jv" → "jw", …; lowercase; null for null. */
    fun normalize(code: String?): String? = code?.lowercase()?.let { ALIASES[it] ?: it }

    /** English-only whisper files: `*.en.bin`, `*.en-q5_1.bin`, distil-whisper. Parakeet: English only. */
    fun isMultilingual(asr: LoadedAsr): Boolean {
        if (asr.engine != dev.murmur.core.AsrEngine.WHISPER) return false
        val n = asr.model.lowercase()
        return !Regex("""\.en([._-]|$)""").containsMatchIn(n) && "distil" !in n
    }

    /** Where the dictation language came from (debug log `language_source`). */
    enum class Source(val wire: String) { KEYBOARD("keyboard"), PHONE("phone"), FIXED("fixed"), LID("lid") }

    /**
     * The language the next dictation uses ("auto" = detect) and where it came from. [load] = the
     * language whose model the phone keeps loaded for it: [language], except under D119 language
     * ID, where the session detects ("auto") on the model of the language last heard.
     */
    data class Resolved(val language: String, val source: Source, val load: String = language) {
        /** [SessionConfig.languages] for it ([Settings.sessionLanguages]). */
        val sessionLanguages: List<String> get() = Settings.sessionLanguages(language)
    }

    /**
     * [deviceLanguage] = `Locale.getDefault().language`; [asr] = the loaded local ASR (null: none);
     * [installed] = languages with their own imported model (`he` with a Hebrew model), which
     * the phone (or keyboard) language selects whatever is loaded right now; [keyboard] = the
     * active keyboard's language ([KeyboardLanguage.of]; null = unknown); [offPhone] = the
     * dictation goes to the server or the cloud ([DevSettings.expectedRoute]), which detect the
     * language themselves, so Automatic sends none there (D113); [lid] = the phone has its
     * language-ID model (D119), so Automatic on the phone detects too, starting on the model of
     * [heard] (the language last identified; before any, the keyboard's, as D113).
     */
    fun resolve(
        setting: String, deviceLanguage: String?, asr: LoadedAsr?, installed: Set<String> = emptySet(), keyboard: String? = null,
        offPhone: Boolean = false, lid: Boolean = false, heard: String? = null,
    ): Resolved {
        fun follow(lang: String?): String {
            val l = normalize(lang)
            if (l != null && l in installed) return l
            return if (asr != null && isMultilingual(asr) && l != null && l in WHISPER_LANGUAGES) l else "auto"
        }
        val kb = normalize(keyboard)?.takeIf { it in WHISPER_LANGUAGES }
        return when (setting) {
            Settings.LANGUAGE_KEYBOARD ->
                if (kb != null) Resolved(follow(kb), Source.KEYBOARD) else Resolved(follow(deviceLanguage), Source.PHONE)
            Settings.LANGUAGE_UNSET -> Resolved(follow(deviceLanguage), Source.PHONE)
            // D113: off the phone the server's (or cloud's) language ID decides. On the phone,
            // which has none, a keyboard in a language with its own model (Hebrew) picks that
            // model; anything else is detected from the speech.
            // D119: with the language-ID model the phone detects too; the keyboard is only the first guess of the model to load.
            Settings.LANGUAGE_AUTO -> when {
                !offPhone && lid -> Resolved(setting, Source.LID, load = (heard ?: kb)?.takeIf { it in installed } ?: setting)
                else -> kb?.takeIf { !offPhone && it in installed }?.let { Resolved(it, Source.KEYBOARD) } ?: Resolved(setting, Source.FIXED)
            }
            else -> Resolved(setting, Source.FIXED)
        }
    }

    fun effective(setting: String, deviceLanguage: String?, asr: LoadedAsr?, installed: Set<String> = emptySet(), keyboard: String? = null): String =
        resolve(setting, deviceLanguage, asr, installed, keyboard).language

    /**
     * D58 / D113: the keyboard is read again when the recording stops (a switch re-runs the
     * recording in the stop language): always for Keyboard language; for Automatic only on the
     * phone ([offPhone] false) with a language model [installed], the one case the keyboard decides
     * (D119: with the language-ID model the recording is kept the same way, for a re-run in the
     * language it hears; the keyboard is then not read).
     */
    fun rereadsAtStop(setting: String, installed: Set<String>, offPhone: Boolean): Boolean = when (setting) {
        Settings.LANGUAGE_KEYBOARD -> true
        Settings.LANGUAGE_AUTO -> !offPhone && installed.isNotEmpty()
        else -> false
    }

    fun name(code: String): String = when (code) {
        Settings.LANGUAGE_AUTO -> "Automatic"
        "jw" -> "Javanese"
        "yue" -> "Cantonese"
        else -> java.util.Locale(code).getDisplayLanguage(java.util.Locale.ENGLISH).ifEmpty { code }
    }

    /** Main screen: what the next dictation uses, and why. */
    fun label(setting: String, effective: String, source: Source? = null): String = when {
        setting == Settings.LANGUAGE_KEYBOARD && source == Source.KEYBOARD ->
            if (effective == "auto") "Auto-detect (keyboard language not used: model is English-only or unknown)"
            else "${name(effective)} (keyboard language)"
        setting == Settings.LANGUAGE_KEYBOARD ->
            if (effective == "auto") "Auto-detect (keyboard language unknown; phone language not used)"
            else "${name(effective)} (phone language; keyboard language unknown)"
        setting == Settings.LANGUAGE_AUTO && source == Source.LID -> "Automatic (detected from your speech on this phone)"
        setting == Settings.LANGUAGE_AUTO && effective != Settings.LANGUAGE_AUTO -> "${name(effective)} (Automatic: ${name(effective)} keyboard and model)"
        setting != Settings.LANGUAGE_UNSET -> name(effective)
        effective == "auto" -> "Auto-detect (phone language not used: model is English-only or unknown)"
        else -> "${name(effective)} (phone language)"
    }
}

/**
 * D37: the active keyboard's language, from `InputMethodManager.getCurrentInputMethodSubtype()`:
 * its `languageTag` ("he-IL"), else the deprecated `locale` ("iw_IL") when the tag is empty.
 * Returns whisper's code ("he"), or null when there is none or whisper does not know it (emoji /
 * handwriting subtypes, "und", "zz"): the caller then falls back to the phone language.
 */
object KeyboardLanguage {
    fun of(languageTag: String?, locale: String?): String? {
        val raw = languageTag?.trim()?.takeIf { it.isNotEmpty() } ?: locale?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        val primary = raw.split('-', '_').first()
        return LanguageDefault.normalize(primary)?.takeIf { it in LanguageDefault.WHISPER_LANGUAGES }
    }
}

/**
 * captureFieldSnapshot → core `FieldContext`: ±500 chars around the selection
 * from `getSurroundingText(500, 500, 0)`; blank for context-extraction-excluded fields
 * (sensitive / URI inputType) and banking apps.
 */
object FieldContextBuilder {
    const val WINDOW = 500

    fun build(pkg: String?, inputType: Int, surrounding: String?, selStart: Int, selEnd: Int, browserHost: String? = null): FieldContext {
        val category = AppCategorizer.categorize(pkg, browserHost).coreName
        val base = FieldContext(appId = pkg.orEmpty(), urlHost = browserHost.orEmpty(), appCategory = category)
        if (surrounding == null || EditorInputType.isContentExtractionExcluded(inputType) || BubbleVisibilityPolicy.isRestricted(pkg)) return base
        val len = surrounding.length
        val a = minOf(selStart, selEnd).coerceIn(0, len)
        val b = maxOf(selStart, selEnd).coerceIn(0, len)
        return base.copy(
            before = surrounding.substring(0, a).takeLast(WINDOW),
            selected = surrounding.substring(a, b),
            after = surrounding.substring(b).take(WINDOW),
        )
    }
}

/** When the bubble shows Command Mode's ✎ button (Settings → Bubble). */
enum class CommandButton(val key: String) {
    OFF("off"),
    /** Only while the focused field has a selection: tap ✎, say "make it shorter". */
    WITH_SELECTION("selection"),
    /** Whenever the bubble is up; without a selection the instruction writes new text at the cursor. */
    ALWAYS("always");

    /** Show ✎ now? [hasSelection] = the focused field has a non-empty selection. */
    fun shows(hasSelection: Boolean): Boolean = this == ALWAYS || (this == WITH_SELECTION && hasSelection)

    companion object {
        fun fromKey(k: String?): CommandButton = entries.firstOrNull { it.key == k } ?: WITH_SELECTION
    }
}

/** D90: the ⇄ shows when the setting says so; unset, when [keyboardLanguages] offers something to translate into. */
fun Settings.showsTranslate(keyboardLanguages: Int): Boolean = translateButton ?: (keyboardLanguages >= 2)

/** Small wording helpers shared by the summaries and banners. */
object Prose {
    /** "a", "a and b", "a, b and c" ([conjunction] "or" for alternatives). */
    fun list(items: List<String>, conjunction: String = "and"): String = when (items.size) {
        0 -> ""
        1 -> items[0]
        else -> items.dropLast(1).joinToString(", ") + " $conjunction " + items.last()
    }
}
