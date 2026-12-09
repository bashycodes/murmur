package dev.murmur.data

import dev.murmur.core.AsrEngine
import dev.murmur.core.CleanupLevel
import dev.murmur.core.ServerModelNames
import java.util.Locale

/**
 * Main Settings is a hub with focused sub-pages (ui/SettingsActivity), like Developer settings.
 *
 * Save rule (one for the whole app, matching Developer settings):
 *  * a page with typed fields (Timing & limits, Excluded apps) has Save in the top bar, enabled
 *    only when something changed and every field validates; leaving with unsaved edits asks
 *    "Discard changes?" ([SettingsDraft]);
 *  * a page of switches and choices applies each change at once (Developer → Debug log & audio
 *    and Parakeet decoding work the same way); [effects] says what a change triggers.
 * Either way the whole [Settings] is written (the language / endpoint migrations rely on that),
 * starting from what is stored now, so a page only ever changes its own fields.
 */
object SettingsPages {
    /**
     * [STYLE] = Writing style (D27); [APP_STYLES] = its per-app bucket list, opened from [STYLE] (not a hub row).
     * [FUNCTIONS] = each function's one engine (D178). [SPEECH] = Speech to text (the phone's model); [ENGINE]
     * = the on-device engine choice and model imports, opened from [SPEECH] (not a hub row).
     * [READ_ALOUD] = Reading speed and a voice per language; [VOICE] = one
     * language's voice picker, opened from [READ_ALOUD] (not a hub row).
     */
    enum class Page { HUB, LANGUAGE, STYLE, APP_STYLES, SPEECH, ENGINE, CLEANUP, TIMING, BUBBLE, READ_ALOUD, VOICE, APPS, HISTORY, FUNCTIONS }

    enum class Field { ENDPOINT, CAP, DENYLIST }


    fun hasForm(p: Page) = p == Page.TIMING || p == Page.APPS

    fun pageOf(f: Field): Page = when (f) { Field.DENYLIST -> Page.APPS; else -> Page.TIMING }

    val TITLES = mapOf(
        Page.HUB to "Settings", Page.LANGUAGE to "Language", Page.STYLE to "Writing style", Page.APP_STYLES to "Style per app", Page.SPEECH to "Speech to text",
        Page.ENGINE to "Model on this phone", Page.CLEANUP to "AI cleanup",
        Page.TIMING to "Timing & limits", Page.BUBBLE to "Carousel", Page.READ_ALOUD to "Read aloud", Page.VOICE to "Voice", Page.APPS to "Excluded apps", Page.HISTORY to "History",
        Page.FUNCTIONS to "Functions",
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

    /** D37: "Keyboard language · now: Hebrew"; [keyboardLanguage] = [KeyboardLanguage.of] (null = unknown). */
    fun keyboardChoice(keyboardLanguage: String?): String =
        "Keyboard language · now: " + (keyboardLanguage?.let(LanguageDefault::name) ?: "unknown (phone language is used)")

    /**
     * The Language page's line about Hebrew, or null when Hebrew is not the next language.
     * [installed] = the Hebrew slot's model label (null = none).
     */
    fun hebrewNote(effective: String, installed: String?): String? = when {
        !HebrewModels.isHebrew(effective) -> null
        installed == null -> "Hebrew on this phone uses whisper (about 50–65 % word errors). Import a Hebrew model: Settings → Speech to text → Hebrew model."
        else -> "Hebrew uses $installed. Switching between Hebrew and another language reloads the speech model (a few seconds)."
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

    private val PACKAGE = Regex("""[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+""")

    /** The form pages' inputs as typed. */
    data class Input(val endpointMs: String, val capMinutes: String, val denylist: String) {
        companion object {
            fun of(s: Settings) = Input(
                endpointMs = s.endpointSilenceMs.toString(), capMinutes = s.capMinutes.toString(),
                denylist = s.userDenylist.sorted().joinToString("\n"),
            )
        }
    }

    /** [settings] = [base] with [p]'s fields from [i], or null while any error is shown. */
    data class Result(val errors: Map<Field, String>, val settings: Settings?)

    fun validate(base: Settings, i: Input, p: Page): Result {
        val errors = LinkedHashMap<Field, String>()
        var out = base
        if (p == Page.TIMING) {
            val e = i.endpointMs.trim()
            val ms = if (e.isEmpty()) 0 else e.toIntOrNull()
            val r = Settings.ENDPOINT_RANGE_MS
            if (ms == null || (ms != 0 && ms !in r)) errors[Field.ENDPOINT] = "Enter ${r.first}–${r.last} ms, or 0 to stop only when you tap"
            val cap = i.capMinutes.trim().toIntOrNull()
            if (cap == null || cap !in 1..20) errors[Field.CAP] = "Enter 1–20 minutes"
            if (errors.isEmpty()) out = out.copy(endpointSilenceMs = ms!!, capMinutes = cap!!)
        }
        if (p == Page.APPS) {
            val lines = i.denylist.lines().map { it.trim() }.filter { it.isNotEmpty() }
            val bad = lines.filter { !PACKAGE.matches(it) }
            if (bad.isNotEmpty()) errors[Field.DENYLIST] = "Not a package name: " + bad.distinct().joinToString(", ") + " (e.g. com.example.app)"
            else out = out.copy(userDenylist = lines.toSet())
        }
        return Result(errors, if (errors.isEmpty()) out else null)
    }
}

/** One form page's edit state: what is stored ([saved]) and what the page shows ([draft]). */
data class SettingsDraft(val base: Settings, val saved: SettingsPages.Input, val draft: SettingsPages.Input, val page: SettingsPages.Page) {
    val dirty: Boolean get() = when (page) {
        SettingsPages.Page.TIMING -> draft.copy(denylist = "") != saved.copy(denylist = "")
        SettingsPages.Page.APPS -> draft.denylist != saved.denylist
        else -> false
    }

    fun edit(f: SettingsPages.Input.() -> SettingsPages.Input) = copy(draft = draft.f())

    /** Validated against the store as it is now ([stored]), so Save never undoes another page. */
    fun result(stored: Settings = base) = SettingsPages.validate(stored, draft, page)

    fun canSave(stored: Settings = base) = dirty && result(stored).settings != null

    /** The store changed under the page: keep this page's edits, take the new stored values. */
    fun rebase(stored: Settings) = copy(base = stored, saved = SettingsPages.Input.of(stored))

    companion object {
        fun of(s: Settings, page: SettingsPages.Page) = SettingsPages.Input.of(s).let { SettingsDraft(s, it, it, page) }
    }
}

/** Hub row subtitles and the status card: the current value at a glance. */
object SettingsSummary {
    const val WARN_MOCK = "Mock engine is on: every dictation inserts a fixed test sentence."
    const val WARN_NO_PARAKEET = "Parakeet is selected but no model folder is imported: whisper is used."
    const val WARN_NO_LLM = "AI cleanup is on but no GGUF model is imported: formatted transcripts are inserted without it."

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
        return "$l · auto-format ${if (s.spokenCleanup) "on" else "off"}"
    }

    /** The "Hebrew model" row (Speech to text, Model on this phone); [installed] = its label, null = none. */
    fun hebrewModel(installed: String?): String =
        installed?.let { "$it · used when the language is Hebrew" } ?: "None imported · Hebrew uses whisper"

    /** D54 "Keep both languages loaded": what it does, or why it does nothing with one language model. */
    fun keepBothLanguages(hebrewInstalled: Boolean, defaultInstalled: Boolean): String =
        if (hebrewInstalled && defaultInstalled) "Switching keyboard language never waits for a model to load. Uses more memory (up to about 1.1 GB, depending on the models)"
        else "No effect with only one speech model installed: needs the Hebrew model and a default one"

    /** [whisper] / [parakeet]: imported file / folder names (null = none). */
    fun engine(s: Settings, whisper: String?, parakeet: String?): String = when (s.asrEngine) {
        AsrEngine.PARAKEET -> "Parakeet · " + (shortModel(parakeet) ?: "no model folder (whisper is used)")
        else -> "Whisper · " + (shortModel(whisper) ?: "no model imported")
    }

    fun levelName(l: CleanupLevel) = SettingsPages.LEVELS.firstOrNull { it.first == l }?.second ?: "Off"

    /** [cloud]: D28 cloud cleanup line ("OpenRouter (llama-3.3-70b-instruct), then on-device"), null when off. */
    fun cleanup(s: Settings, llm: String?, cloud: String? = null): String {
        if (cloud != null) return "$cloud · ${levelName(s.cleanupFor(true))}"
        // D27: the LLM switch no longer gates the deterministic formatting ("Auto-format" does).
        if (!s.llmEnabled) return if (s.spokenCleanup) "Off · auto-format still runs" else "Off · no formatting (auto-format off)"
        return "On · ${shortModel(llm) ?: "no model imported"} · ${levelName(s.effectiveCleanup)}"
    }

    private fun seconds(ms: Int): String {
        val v = ms / 1000.0
        return if (ms % 1000 == 0) "${ms / 1000}" else String.format(Locale.ROOT, "%.1f", v).trimEnd('0').trimEnd('.')
    }

    /** Timing and limits row (AndroidSettings.dc.html): "Stops after a 2 s pause · 5 min max". */
    fun timing(s: Settings): String =
        (if (s.endpointSilenceMs > 0) "Stops after a ${seconds(s.endpointSilenceMs)} s pause" else "Stops when you tap") + " · ${s.capMinutes} min max"

    /** Carousel row (D168): the bubble's size ("100%"), then what else its Bubble card has on. */
    fun bubble(s: Settings): String = listOfNotNull(
        "${bubbleSizePercent(s.bubbleScale)}%",
        if (s.livePreview) "live preview" else null,
        if (!s.shrinkBubble) null else if (s.shrinkToDot) "shrinks to a dot" else "shrinks when idle",
        if (s.shakeToReveal) "shake to restore" else null,
    ).joinToString(" · ")

    /** Reading speed as shown: "1×", "1.25×". */
    fun speed(x: Float): String = "%.2f".format(Locale.ROOT, x).trimEnd('0').trimEnd('.') + "×"

    /** Read aloud row: the speed, then whose voice reads ("1× · voice set for Hebrew", "1.5× · your server's voice first"). */
    fun readAloud(s: Settings, rate: Float): String = speed(rate) + " · " + when {
        s.readAloudServerModel.isNotBlank() -> "your server's voice first"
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

    /** An engine's name on the Speech to text page and in summaries. */
    fun engineName(r: DevSettings.Route): String = when (r) {
        DevSettings.Route.SERVER -> "Your server"
        DevSettings.Route.CLIENT -> "This phone"
        // D78: "Cloud" everywhere; the provider is named only on the Cloud page.
        DevSettings.Route.CLOUD -> CLOUD
    }

    /** D178: where an engine picker used to be, a row that opens Settings → Functions. */
    const val ENGINE_ROW = "Engine"

    /** That row's line: "Your server · chosen in Functions" (AI cleanup with none: "Off"). */
    fun functionLine(f: Functions.Fn, d: DevSettings, s: Settings, setup: Functions.Setup): String =
        (Functions.engine(d, s, setup, f)?.label ?: if (f == Functions.Fn.CLEANUP) "Off" else "None chosen") + " · chosen in Functions"

    /** Settings hub "Functions" row: "Speech to text: Your server · AI cleanup: This phone". */
    fun functions(d: DevSettings, s: Settings, setup: Functions.Setup): String =
        listOf(Functions.Fn.SPEECH, Functions.Fn.CLEANUP).joinToString(" · ") { f ->
            "${f.title}: " + (Functions.engine(d, s, setup, f)?.label ?: if (f == Functions.Fn.CLEANUP) "Off" else "None")
        }

    /** D78: the umbrella name of the online models (the Cloud page, engine rows, summaries). */
    const val CLOUD = "Cloud"

    /**
     * Speech to text row, and the drawer's line ([ShellPages.speechLine]): the engines a dictation
     * will try, in order ("Your server, then this phone"; [SpeechEngines.planned]), then the engines
     * that are on but cannot run ("This phone · server not set up"), or "Not set up: …" when none
     * can run yet. [phoneReady] = [dev.murmur.EngineHolder.phoneSpeechReady]. D98: names the
     * models the [server] runs ([speechLabel]): "Your server · Parakeet · Hebrew: Zipformer, then this phone".
     */
    fun speech(d: DevSettings, phoneReady: Boolean, server: ServerModelNames = ServerModelNames()): String {
        val on = SpeechEngines.on(d)
        if (on.isEmpty()) return "Off: no engine is on"
        val planned = SpeechEngines.planned(d, phoneReady)
        val waiting = on - planned.toSet()
        if (planned.isEmpty()) return "Not set up: " + Prose.list(waiting.map { SpeechEngines.setupHint(it) }, "or")
        fun name(r: DevSettings.Route) = if (r == DevSettings.Route.SERVER) withModel(engineName(r), server.speechLabel()) else engineName(r)
        val chain = if (planned.size == 1 && waiting.isEmpty()) "${name(planned[0])} only"
        else planned.mapIndexed { i, r -> if (i == 0) name(r) else name(r).replaceFirstChar { it.lowercase() } }.joinToString(", then ")
        return (listOf(chain) + waiting.map { SpeechEngines.notReady(it) }).joinToString(" · ")
    }

    /**
     * AI cleanup row: strength, then the engines in the order they are tried, then the formatting
     * rules ("Medium · Cloud, then rules"). [d] = the effective DevSettings (D36 cleanup order);
     * [serverLlm] from `cleanup_status` ([CleanupEngines.planned]). D98: names the
     * [server]'s cleanup model ([cleanupLabel]): "Medium · Your server · Qwen 2.5 1.5B (cleanup), then rules".
     */
    fun cleanupRow(
        s: Settings, d: DevSettings, serverLlm: Boolean? = null,
        server: ServerModelNames = ServerModelNames(),
    ): String {
        val engines = CleanupEngines.plannedFor(s, d, serverLlm).map { r ->
            if (r == DevSettings.CleanupRoute.SERVER) withModel(CleanupEngines.planName(r), server.cleanupLabel()) else CleanupEngines.planName(r)
        }
        val chain = engines + listOfNotNull(if (s.spokenCleanup) "rules" else null)
        if (engines.isEmpty()) return if (s.spokenCleanup) "Rules only" else "Off"
        return levelName(s.cleanupFor(d.offPhoneCleanup)) + " · " + chain.mapIndexed { i, e -> if (i == 0) e.replaceFirstChar { it.uppercase() } else e }.joinToString(", then ")
    }

    /**
     * "Your server" row from the router's last health probe ([h], null = none; [checking] while one runs):
     * "Connected · 41 ms" / "Not reachable" / "Not set up" / "Off".
     */
    fun server(d: DevSettings, h: dev.murmur.core.HealthReport?, checking: Boolean = false): String = when {
        !d.serverConfigured -> "Not set up"
        !d.allowServer -> "Off · ${d.host}"
        h == null -> if (checking) "Checking…" else "Not checked yet"
        h.ok -> "Connected" + (h.rttMs?.let { " · ${it.median} ms" } ?: "")
        h.error == dev.murmur.core.Lockout.CODE -> dev.murmur.core.Lockout.text(h)
        else -> "Not reachable"
    }

    /**
     * D98: Speech to text's "Your server" engine row: [server], then the server's speech models once
     * connected ("Connected · 41 ms · Parakeet · Hebrew: Zipformer"). An older server names none: [server] as is.
     */
    fun serverEngine(d: DevSettings, h: dev.murmur.core.HealthReport?, checking: Boolean = false): String =
        withModel(server(d, h, checking), h.serverModelNames().speechLabel())

    /**
     * D78 "Cloud" row, named by the provider (usage counted on this phone only):
     * "OpenRouter · key saved · $0.42 this month" (OpenRouter's spend, what the budget counts) or
     * "LiteLLM · 10.0.0.5 · $4.00 this month" (the proxy's reported cost, once it reported one).
     */
    fun cloud(d: DevSettings, hasKey: Boolean, usage: CloudUsage): String {
        val c = d.cloud
        if (!c.customProvider) return "${OpenRouter.NAME} · ${if (hasKey) "key saved" else "no key"} · ${CloudText.usd(usage.budgetCostUsd)} this month"
        if (c.customNotSetUp) return "${LiteLLM.NAME} · not set up"
        return "${LiteLLM.NAME} · ${c.customCleanup.host}" + if (usage.customCostUsd > 0) " · ${CloudText.usd(usage.customCostUsd)} this month" else ""
    }

    /** "This phone" engine line: the on-device engine that runs ("Parakeet · works offline"). */
    fun phoneEngine(s: Settings, whisper: String?, parakeet: String?): String = when {
        s.mockEngine -> "Mock engine (test sentence)"
        s.asrEngine == AsrEngine.PARAKEET && parakeet != null -> "Parakeet · works offline"
        whisper != null -> "Whisper · works offline"
        else -> "No model imported"
    }

    /** Cloud engine line: "Sends audio · asks first" until consent, then its model; D78: [CloudText.STT_NOT_AVAILABLE] with LiteLLM. */
    fun cloudEngine(d: DevSettings, hasKey: Boolean): String =
        if (!d.cloud.sttAvailable) CloudText.STT_NOT_AVAILABLE
        else "Sends audio · " + (if (!d.cloud.stt.consentOk) "asks first" else d.cloud.stt.model.substringAfter('/')) +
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
