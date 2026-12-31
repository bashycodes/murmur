package dev.murmur.data

import dev.murmur.core.AsrEngine
import dev.murmur.core.CleanupLevel
import dev.murmur.core.ServerModelNames
import java.util.Locale

/**
 * The Settings tab's pages (ui/settings, hosted by ui/SettingsActivity).
 *
 * Save rule: every page applies each change at once and says "Saved" (switches, choices, sliders,
 * steppers, checkboxes; no typed fields); [effects] says what a change triggers. The whole
 * [Settings] is written (the language / endpoint migrations rely on that), starting from what is
 * stored now, so a page only ever changes its own fields.
 */
object SettingsPages {
    /**
     * The settings pages, in the Settings tab's order. [HOLD] and [APPS] from
     * [BUBBLE]; [VOICE] = one language's voice, from Read aloud; [FUNCTIONS] = one function's page (D178).
     */
    enum class Page { LANGUAGE, STYLE, BUBBLE, HOLD, APPS, PRIVACY, ADVANCED, ABOUT, VOICE, FUNCTIONS }

    val TITLES = mapOf(
        Page.LANGUAGE to "Language", Page.STYLE to "Style", Page.BUBBLE to "Bubble",
        Page.HOLD to "When you hold the bubble", Page.APPS to "Hidden in apps", Page.PRIVACY to "Privacy & backup", Page.ADVANCED to "Advanced",
        Page.ABOUT to "About Murmur", Page.VOICE to "Voice",
    )

    /** The page an intent names, with the 2.x names of pages that moved; null = the Settings tab. */
    fun pageOf(name: String?): Page? = when (name) {
        "TIMING" -> Page.ADVANCED
        "HISTORY" -> Page.PRIVACY
        "WHATS_NEW" -> Page.ABOUT
        "APP_STYLES" -> Page.STYLE
        else -> Page.entries.firstOrNull { it.name == name }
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
     * The list of Hidden in apps: the [saved] packages first (also ones not installed, by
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

/** The settings rows' values. */
object SettingsSummary {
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

    /** D54 "Keep both languages loaded": what it does, or why it does nothing with one language model. */
    fun keepBothLanguages(hebrewInstalled: Boolean, defaultInstalled: Boolean): String =
        if (hebrewInstalled && defaultInstalled) "Switching language never waits; more memory"
        else "No effect with one speech model"

    /** 1500 → "1.5", 2000 → "2". */
    fun seconds(ms: Int): String {
        val v = ms / 1000.0
        return if (ms % 1000 == 0) "${ms / 1000}" else String.format(Locale.ROOT, "%.1f", v).trimEnd('0').trimEnd('.')
    }

    /** Reading speed as shown: "1×", "1.25×". */
    fun speed(x: Float): String = "%.2f".format(Locale.ROOT, x).trimEnd('0').trimEnd('.') + "×"

    /** The "Bubble size" slider's value: 75..150 in steps of 5. */
    fun bubbleSizePercent(scale: Float): Int = kotlin.math.round(Settings.bubbleScaleOf(scale) * 100f).toInt()
}
