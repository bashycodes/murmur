package dev.murmur.data

import dev.murmur.core.AsrEngine
import dev.murmur.core.CleanupLevel
import dev.murmur.core.ServerModelNames
import java.util.Locale

/**
 * Main Settings is a hub with focused sub-pages (ui/SettingsActivity), like Developer settings.
 *
 * Save rule: every page applies each change at once and says "Saved" (switches, choices, sliders,
 * steppers, checkboxes; no typed fields); [effects] says what a change triggers. The whole
 * [Settings] is written (the language / endpoint migrations rely on that), starting from what is
 * stored now, so a page only ever changes its own fields.
 */
object SettingsPages {
    /**
     * [APP_STYLES] = Writing style's per-app bucket list (D27), opened from the Style tab (UX A22: the hub's
     * Writing style row opens that tab; no page of its own).
     * [FUNCTIONS] = the functions, or one function's page (D178, D193: Speech to text, AI cleanup and
     * Read aloud have no pages of their own any more). [VOICE] = one language's voice picker, opened
     * from Functions › Read aloud (not a hub row).
     */
    enum class Page { HUB, LANGUAGE, THEME, APP_STYLES, TIMING, BUBBLE, VOICE, APPS, HISTORY, FUNCTIONS, WHATS_NEW }

    val TITLES = mapOf(
        Page.HUB to "Settings", Page.LANGUAGE to "Language", Page.THEME to "Theme", Page.APP_STYLES to "Style per app",
        Page.TIMING to "Timing & limits", Page.BUBBLE to "Bubble & Carousel", Page.VOICE to "Voice", Page.APPS to "Excluded apps", Page.HISTORY to "History",
        Page.FUNCTIONS to "Functions", Page.WHATS_NEW to WhatsNew.TITLE,
    )

    /** Whisper language codes offered in the picker, after Automatic, Keyboard language and Phone language ([languageChoices]). */
    val LANGUAGES = listOf(
        "en" to "English", "es" to "Spanish", "fr" to "French", "de" to "German",
        "it" to "Italian", "pt" to "Portuguese", "nl" to "Dutch", "he" to "Hebrew", "ar" to "Arabic",
        "ru" to "Russian", "uk" to "Ukrainian", "pl" to "Polish", "tr" to "Turkish", "hi" to "Hindi",
        "zh" to "Chinese", "ja" to "Japanese", "ko" to "Korean",
    )

    /**
     * Read aloud's language rows ([Settings.voiceLanguage] keys): English, Hebrew, the language chosen on the
     * Language page (Phone language = [phone], the device's), the [keyboard] languages, then any with a saved voice; each once.
     */
    fun readAloudLanguages(s: Settings, keyboard: List<String>, phone: String = Locale.getDefault().language): List<String> {
        val chosen = when (s.language) {
            Settings.LANGUAGE_AUTO, Settings.LANGUAGE_KEYBOARD -> null
            Settings.LANGUAGE_UNSET -> phone
            else -> s.language
        }
        return (listOf("en", "he") + listOfNotNull(chosen) + keyboard + s.readAloudVoices.keys)
            .map { Settings.voiceLanguage(Locale.forLanguageTag(it)) }
            .filter { it.isNotEmpty() && it != "und" }
            .distinct()
    }

    /** Picker entries; a stored code not in the short list (set elsewhere) is shown as an extra entry and kept. */
    fun languageChoices(stored: String, phoneLanguage: String, keyboardLanguage: String? = null): List<Pair<String, String>> {
        val all = listOf(
            Settings.LANGUAGE_AUTO to "Automatic",
            Settings.LANGUAGE_KEYBOARD to keyboardChoice(keyboardLanguage),
            Settings.LANGUAGE_UNSET to "Phone language ($phoneLanguage)",
        ) + LANGUAGES
        return if (all.any { it.first == stored }) all else all + (stored to LanguageDefault.name(stored))
    }

    /** The Language page's rows as code to name, no language twice: [first] = what is likely wanted, [rest] = every other one by name. */
    data class LanguageRows(val first: List<Pair<String, String>>, val rest: List<Pair<String, String>>)

    /** [keyboard] = the keyboard's languages, [phone] = the phone's. "Keyboard language" and "Phone language" only while [stored]. */
    fun languageRows(stored: String, keyboard: List<String>, phone: String?): LanguageRows {
        val own = (keyboard + listOfNotNull(phone)).mapNotNull(LanguageDefault::normalize).filter { it in LanguageDefault.WHISPER_LANGUAGES }
        val first = (listOf(Settings.LANGUAGE_AUTO) + own + stored).distinct().map { it to languageName(it) }
        return LanguageRows(first, (LanguageDefault.WHISPER_LANGUAGES - first.map { it.first }.toSet()).map { it to languageName(it) }.sortedBy { it.second })
    }

    private fun languageName(code: String) = when (code) {
        Settings.LANGUAGE_KEYBOARD -> "Keyboard language"
        Settings.LANGUAGE_UNSET -> "Phone language"
        else -> LanguageDefault.name(code)
    }

    /** D37: "Keyboard language · now: Hebrew"; [keyboardLanguage] = [KeyboardLanguage.of] (null = unknown). */
    fun keyboardChoice(keyboardLanguage: String?): String =
        "Keyboard language · now: " + (keyboardLanguage?.let(LanguageDefault::name) ?: "unknown (phone language is used)")

    /**
     * The Language page's line about Hebrew, or null when Hebrew is not the next language.
     * [installed] = the Hebrew slot's model label (null = none).
     */
    fun hebrewNote(effective: String, installed: String?): String? = when {
        !HebrewModels.isHebrew(effective) -> null
        installed == null -> "Hebrew uses whisper. Import a Hebrew model in Settings › Speech to text."
        else -> "Hebrew uses $installed."
    }

    val LEVELS = listOf(
        CleanupLevel.LIGHT to "Light", CleanupLevel.MEDIUM to "Medium", CleanupLevel.HIGH to "High",
    )

    /** Stored NONE (never picked) runs as [Settings.DEFAULT_STRENGTH] when AI cleanup is on, so the picker shows it. */
    fun shownStrength(stored: CleanupLevel) = Settings.strengthOf(stored)

    data class Effects(val reloadEngine: Boolean, val purgeHistory: Boolean, val pruneRecordings: Boolean = false)

    /** What saving [new] over [old] triggers. */
    fun effects(old: Settings, new: Settings) = Effects(
        reloadEngine = new.mockEngine != old.mockEngine || new.llmEnabled != old.llmEnabled || new.asrEngine != old.asrEngine,
        purgeHistory = new.retention != old.retention,
        pruneRecordings = new.retryAudioKeep != old.retryAudioKeep,
    )

    private fun strictness(r: Retention) = when (r) { Retention.KEEP -> 0; Retention.DAY -> 1; Retention.NEVER -> 2 }

    /** A retention change that deletes saved dictations right away: confirm first. */
    fun deletesHistory(old: Retention, new: Retention) = strictness(new) > strictness(old)

    /**
     * Excluded apps' "Your apps" list: the [saved] packages first (also ones not installed, by
     * package name, so they can be unchecked), then the other [installed] apps outside the
     * [builtIn] list, each part by label; [query] matches label or package.
     */
    fun excludedRows(installed: List<AppStyles.App>, saved: Set<String>, builtIn: (String) -> Boolean, query: String = ""): List<AppStyles.App> {
        val q = query.trim()
        val byLabel = compareBy<AppStyles.App, String>(String.CASE_INSENSITIVE_ORDER) { it.label }.thenBy { it.pkg }
        val known = installed.associateBy { it.pkg }
        val mine = saved.map { known[it] ?: AppStyles.App(it, it) }.sortedWith(byLabel)
        val rest = installed.filter { it.pkg !in saved && !builtIn(it.pkg) }.distinctBy { it.pkg }.sortedWith(byLabel)
        return (mine + rest).filter { q.isEmpty() || it.label.contains(q, ignoreCase = true) || it.pkg.contains(q, ignoreCase = true) }
    }
}

/** Hub row subtitles and the status card: the current value at a glance. */
object SettingsSummary {
    const val WARN_MOCK = "Mock engine is on: every dictation inserts a fixed test sentence."
    const val WARN_NO_PARAKEET = "Parakeet is selected but no model folder is imported: whisper is used."
    const val WARN_NO_LLM = "AI cleanup is on but no model is imported."

    private val PREFIXES = listOf("sherpa-onnx-", "nemo-", "parakeet-tdt-", "parakeet-", "ggml-")
    private val SUFFIX = Regex("""(-instruct)?([-.](q\d\w*|int8|fp16|f16|f32))?$""", RegexOption.IGNORE_CASE)

    /** "sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8" → "unified-en-0.6b"; "qwen2.5-1.5b-instruct-q4_k_m.gguf" → "qwen2.5-1.5b". */
    fun shortModel(fileName: String?): String? {
        if (fileName.isNullOrEmpty()) return null
        var n = fileName.substringAfterLast('/').removeSuffix(".gguf").removeSuffix(".bin")
        var changed = true
        while (changed) {
            changed = false
            for (p in PREFIXES) if (n.startsWith(p, ignoreCase = true) && n.length > p.length) { n = n.substring(p.length); changed = true }
        }
        return n.replace(SUFFIX, "").ifEmpty { n }
    }

    fun language(s: Settings, effective: String): String {
        val shown = if (effective == "auto") "auto-detect" else LanguageDefault.name(effective)
        val l = when (s.language) {
            Settings.LANGUAGE_AUTO -> if (effective == Settings.LANGUAGE_AUTO) "Automatic" else "Automatic ($shown)"
            Settings.LANGUAGE_KEYBOARD -> "Keyboard language ($shown)"
            Settings.LANGUAGE_UNSET -> "Phone language ($shown)"
            else -> LanguageDefault.name(s.language)
        }
        return l
    }

    /** The "Hebrew model" row (Speech to text, Model on this phone); [installed] = its label, null = none. */
    fun hebrewModel(installed: String?): String =
        installed?.let { "$it · used when the language is Hebrew" } ?: "None yet · Hebrew uses whisper"

    /** D54 "Keep both languages loaded": what it does, or why it does nothing with one language model. */
    fun keepBothLanguages(hebrewInstalled: Boolean, defaultInstalled: Boolean): String =
        if (hebrewInstalled && defaultInstalled) "Switching language never waits; more memory"
        else "No effect with one speech model"

    /** [whisper] / [parakeet]: imported file / folder names (null = none). */
    fun engine(s: Settings, whisper: String?, parakeet: String?): String = when (s.asrEngine) {
        AsrEngine.PARAKEET -> "Parakeet · " + (shortModel(parakeet) ?: "no model folder (whisper is used)")
        else -> "Whisper · " + (shortModel(whisper) ?: "no model imported")
    }

    fun levelName(l: CleanupLevel) = SettingsPages.LEVELS.firstOrNull { it.first == l }?.second ?: "Off"

    /** [cloud]: D28 cloud cleanup line ("OpenRouter (llama-3.3-70b-instruct), then on-device"), null when off. */
    fun cleanup(s: Settings, llm: String?, cloud: String? = null): String {
        if (cloud != null) return "$cloud · ${levelName(s.cleanupFor(true))}"
        // D199: the formatting rules always run, AI or not.
        if (!s.llmEnabled) return "Off · formatting rules still run"
        return "On · ${shortModel(llm) ?: "no model imported"} · ${levelName(s.effectiveCleanup)}"
    }

    /** 1500 → "1.5", 2000 → "2". */
    fun seconds(ms: Int): String {
        val v = ms / 1000.0
        return if (ms % 1000 == 0) "${ms / 1000}" else String.format(Locale.ROOT, "%.1f", v).trimEnd('0').trimEnd('.')
    }

    /** Timing and limits row (AndroidSettings.dc.html): "Stops after a 2 s pause · 5 min max". */
    fun timing(s: Settings): String =
        (if (s.endpointSilenceMs > 0) "Stops after a ${seconds(s.endpointSilenceMs)} s pause" else "Stops when you tap") + " · ${s.capMinutes} min max"

    /** Bubble & Carousel row (D168, UX A13): the Carousel's [items] shown, the bubble's size, how it shrinks ("5 items · 75% · shrinks when idle"). */
    fun bubble(s: Settings, items: Int): String = listOfNotNull(
        if (items == 1) "1 item" else "$items items",
        "${bubbleSizePercent(s.bubbleScale)}%",
        if (!s.shrinkBubble) null else if (s.shrinkToDot) "shrinks to a dot" else "shrinks when idle",
    ).joinToString(" · ")

    /** Reading speed as shown: "1×", "1.25×". */
    fun speed(x: Float): String = "%.2f".format(Locale.ROOT, x).trimEnd('0').trimEnd('.') + "×"

    /** Read aloud row: the speed, then whose voice reads ("1× · voice set for Hebrew", "1.5× · the Murmur server's voice first"). */
    fun readAloud(s: Settings, rate: Float): String = speed(rate) + " · " + when {
        s.readAloudServerModel.isNotBlank() -> "the Murmur server's voice first"
        s.readAloudVoices.isEmpty() -> "automatic voices"
        else -> "voice set for " + Prose.list(s.readAloudVoices.keys.sorted().map(LanguageDefault::name), "and")
    }

    /** The "Bubble size" slider's value: 75..150 in steps of 5. */
    fun bubbleSizePercent(scale: Float): Int = kotlin.math.round(Settings.bubbleScaleOf(scale) * 100f).toInt()

    /** Excluded apps row: the built-in banking list is always on ("Banking apps and 2 more"). */
    fun apps(s: Settings): String = when (val n = s.userDenylist.size) {
        0 -> "Banking apps"
        else -> "Banking apps and $n more"
    }

    /** History's "Keep dictations" row (History page, Home). */
    fun history(r: Retention): String = when (r) {
        Retention.KEEP -> "Keep everything"
        Retention.DAY -> "Last 24 hours"
        Retention.NEVER -> "Never saved"
    }

    /** Settings hub "Keep history" row ("1 day. Stored only on this phone."). */
    fun keepHistory(r: Retention): String = when (r) {
        Retention.KEEP -> "Until you delete it. Stored only on this phone."
        Retention.DAY -> "1 day. Stored only on this phone."
        Retention.NEVER -> "Off. Nothing is saved."
    }

    const val DEBUG_LOG_DESC = "Saves what you said and timings for bug reports. Never uploaded."

    /** D178: where an engine picker used to be, a row that opens Settings → Functions. */
    const val ENGINE_ROW = "Engine"

    /** That row's line: "Murmur server · chosen in Settings" ("Off" when off or none chosen). */
    fun functionLine(f: Functions.Fn, d: DevSettings): String = FunctionStatus.text(f, d) + " · chosen in Settings"

    /** Settings hub "Functions" row, one [FunctionStatus.line] each: "Speech to text: Murmur server\nAI cleanup: OpenRouter · gemma-4-31b-it". */
    fun functions(d: DevSettings, server: dev.murmur.core.ServerModelNames = dev.murmur.core.ServerModelNames()): String =
        listOf(Functions.Fn.SPEECH, Functions.Fn.CLEANUP).joinToString("\n") { FunctionStatus.line(it, d, server) }

    /**
     * Settings hub "Engines" row (D235): the set-up engines' names ("Murmur server · OpenRouter"; none: "This phone").
     * With a problem in one that a function uses, only that ("Murmur server: not reachable"; the first, in the Engines
     * page's order). [errors]: the engines whose last check failed, with its code.
     */
    fun engines(d: DevSettings, setup: Functions.Setup, errors: Map<Functions.Engine, String> = emptyMap()): String {
        val engines = listOf(Functions.Engine.SERVER, Functions.Engine.OWN_AI, Functions.Engine.OPENROUTER)
        return engines.firstNotNullOfOrNull { e -> problem(d, setup, e, errors[e])?.let { "${e.label}: $it" } }
            ?: engines.filter { EngineStatus.setUp(d, it, setup.openRouterKey) }.joinToString(" · ") { it.label }
                .ifEmpty { Functions.Engine.DEVICE.label }
    }

    /** What keeps [e] from running a function that is on it, in a word or two; null = nothing known. */
    private fun problem(d: DevSettings, setup: Functions.Setup, e: Functions.Engine, error: String?): String? {
        val noKey = if (e == Functions.Engine.SERVER) d.token.isBlank() else e == Functions.Engine.OWN_AI && !setup.ownAiKey
        val fns = FunctionStatus.usedBy(d, e)
        return when {
            fns.isEmpty() -> null
            // The Murmur server with an address lacks only the key Read aloud needs; OpenRouter is only a key.
            fns.any { Functions.missing(d, setup, it, e) != null } ->
                if (e == Functions.Engine.OPENROUTER || (e == Functions.Engine.SERVER && d.serverConfigured)) "no key" else "not set up"
            // The saved key is another AI server's (D228).
            e == Functions.Engine.OWN_AI && CloudPage.keyElsewhere(d, setup.ownAiKey) != null -> "no key"
            error == "auth_failed" && noKey -> "no key"
            else -> error?.let(EngineStatus::short)
        }
    }

    /** OpenRouter's own line (Engines › OpenRouter › Models & limits): "OpenRouter · key saved · $0.42 this month". */
    fun openRouter(hasKey: Boolean, usage: CloudUsage) =
        "${OpenRouter.NAME} · ${if (hasKey) "key saved" else "no key"} · ${CloudText.usd(usage.budgetCostUsd)} this month"

    /** "This phone" engine line: the on-device engine that runs ("Parakeet · works offline"). */
    fun phoneEngine(s: Settings, whisper: String?, parakeet: String?): String = when {
        s.mockEngine -> "Mock engine (test sentence)"
        s.asrEngine == AsrEngine.PARAKEET && parakeet != null -> "Parakeet · works offline"
        whisper != null -> "Whisper · works offline"
        else -> "No model yet"
    }

    /** Cloud engine line: "Sends audio · asks first" until consent, then its model. */
    fun cloudEngine(d: DevSettings, hasKey: Boolean): String =
        "Sends audio · " + (if (!d.cloud.stt.consentOk) "asks first" else d.cloud.stt.model.substringAfter('/')) +
            if (d.allowCloud && !hasKey) " · no key" else ""

    /** "English" for Parakeet and *.en whisper models, else "Many languages". */
    fun modelLanguage(engine: AsrEngine, fileName: String): String =
        if (engine == AsrEngine.PARAKEET || Regex("""[.-]en([.-]|$)""").containsMatchIn(fileName.substringAfterLast('/'))) "English" else "Many languages"

    /** The phone's model card: "English · 640 MB · imported Oct 20" ([date] formats the file's time). */
    fun modelLine(engine: AsrEngine, fileName: String, bytes: Long, modifiedMs: Long, date: (Long) -> String): String =
        listOfNotNull(modelLanguage(engine, fileName), ModelPages.size(bytes), if (modifiedMs > 0) "imported ${date(modifiedMs)}" else null).joinToString(" · ")

    /** Hub status card warnings, in this order. */
    fun warnings(s: Settings, parakeet: String?, llm: String?): List<String> = buildList {
        if (s.mockEngine) add(WARN_MOCK)
        if (s.asrEngine == AsrEngine.PARAKEET && parakeet == null) add(WARN_NO_PARAKEET)
        // No whisper warning: the phone can dictate through the server without any local model.
        if (s.llmEnabled && llm == null) add(WARN_NO_LLM)
    }
}
