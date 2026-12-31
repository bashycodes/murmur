package dev.murmur.data

import dev.murmur.core.MurmurCore
import dev.murmur.core.NativeMurmurCore
import org.json.JSONArray
import org.json.JSONObject

/**
 * One plugin as Rust flattens it ([Plugins.rows]; JNI_CONTRACT.md "Plugins"). The graph itself stays
 * the PC's `voice_actions` JSON, which Kotlin never parses; [json] is this plugin as saved, run by
 * id at the end of a dictation ([Plugins.find]).
 */
data class PluginRow(
    val id: String,
    val name: String,
    val enabled: Boolean,
    /** `paste`, `webhook`, `popup`, `tasker`, `system`, `script` or `""` (no output). */
    val sink: String,
    val url: String = "",
    /** Where a webhook sends ("hooks.example.com"); "" otherwise. */
    val host: String = "",
    val hasAi: Boolean = false,
    /** The AI step as `{prompt, fields:[{name, hint?, contact?}]}` ("" = none): what [Plugins.interpret] reads. */
    val ai: String = "",
    /** It runs on the phone; else [problem] says why ("Windows only"). */
    val runnable: Boolean = true,
    /** The phone's linear editor can change it; else the editor is read-only. */
    val editable: Boolean = true,
    val problem: String = "",
    val json: String = "",
    /** The template it was made from (`tasker_dnd`, …; "" = none): the editor's extra help. */
    val template: String = "",
    /** A `system` output's phone app ([SystemOutput.APPS]: `calendar`, `timer`, …); "" otherwise. */
    val system: String = "",
    /** D170: the one-line "Use when…" Auto reads ("" = none). */
    val useWhen: String = "",
    /** D182: an alarm output sets it without opening the clock app. */
    val skipUi: Boolean = false,
    /** D191: its icon id ([dev.murmur.ui.PluginIcons]), "" = none (the output's icon). */
    val icon: String = "",
    /** D210: a webhook's JSON body template ("" = the usual body). */
    val body: String = "",
    /** D256: the header a webhook sends its key in ("" = none); the key is in [CloudKeyStore] under [Plugins.keyId]. */
    val keyHeader: String = "",
    /** D210: ask before sending: a card with Send and Cancel before the output runs. */
    val confirm: Boolean = false,
) {
    /** Offered on the phone: on and runnable here. */
    val offered: Boolean get() = enabled && runnable
}

/**
 * One send to a plugin's output, kept whole for Send again so it posts the same body. [ai] = the
 * plugin's AI step ("" = none); [fields] = what it read (null = not yet: Send again reads them first).
 */
data class PluginSend(
    val json: String, val name: String, val text: String, val raw: String, val app: String, val nowMs: Long,
    val ai: String = "", val fields: String? = null,
    /** D210: ask before the output runs ([PluginRow.confirm]). */
    val confirm: Boolean = false,
    /** D256: what a body template's `{{id}}` and `{{timezone}}` hold, made once here so Send again repeats them. */
    val id: String = java.util.UUID.randomUUID().toString(),
    val timezone: String = java.util.TimeZone.getDefault().id,
) {
    /** D21: [json] holds the webhook URL (maybe a token), [text] and [fields] the dictation: never printed. */
    override fun toString() = "PluginSend(name=$name)"
}

/** An AI step's field as the editor shows it (`name: hint`); [contact] = looked up in the phone's contacts (D211). */
data class PluginField(val name: String, val hint: String = "", val contact: Boolean = false)

/**
 * One plugin of a plugins file in the import preview ([Plugins.importPreview]). [match] is `new`,
 * `same_id` (an update of a saved one) or `same_name` ([existingName], another id); [choices] ⊂
 * `add`, `replace`, `keep_both`, `skip`, the default first. [problem] = it won't run here (imported anyway).
 * [switchesOff] = a replace turns off the saved one, which is on: more than its icon changed (D224).
 * [undoesEdits] = a replace undoes changes made here to a plugin from the server. [plugin] = the plugin itself.
 */
data class ImportRow(
    val id: String,
    val name: String,
    val match: String,
    val existingName: String,
    val choices: List<String>,
    val plugin: PluginRow,
    val problem: String = "",
    val switchesOff: Boolean = false,
    val undoesEdits: Boolean = false,
)

/** What a plugin's output did ([Plugins.run]). */
sealed interface PluginOutcome {
    data class Paste(val text: String) : PluginOutcome
    data class Popup(val text: String) : PluginOutcome
    data class Sent(val message: String) : PluginOutcome
    data class Failed(val message: String) : PluginOutcome
    /** D210: nothing ran yet; ask first, showing [text] (the AI's fields, else the cleaned text). */
    data class Confirm(val text: String) : PluginOutcome
}

/** The Rust side of Plugins; tests and the screenshot probe swap it ([Plugins.native]). */
interface PluginsNative {
    fun summary(actionsJson: String): String
    fun save(actionsJson: String, editJson: String): String
    fun run(pluginJson: String, text: String, raw: String, app: String, nowMs: Long, fields: String, send: String): String
    /** The AI step on [core] (its Command Mode engine, D128). Blocking. */
    fun interpret(core: () -> MurmurCore, aiJson: String, text: String, nowMs: Long, offsetMin: Int): String =
        core().pluginInterpret(aiJson, text, nowMs, offsetMin)
    /** Auto's pick (D170) on [core], as [interpret]. Blocking. */
    fun route(core: () -> MurmurCore, actionsJson: String, text: String, nowMs: Long, offsetMin: Int): String =
        core().pluginRoute(actionsJson, text, nowMs, offsetMin)
    fun export(actionsJson: String): String
    fun importPreview(actionsJson: String, fileText: String, server: Boolean): String
    fun importApply(actionsJson: String, fileText: String, choicesJson: String, server: Boolean): String
}

/**
 * Plugins (docs/proposals/android-plugins.md, slice 2): reads and edits the stored block through
 * the shared Rust model, and the list's look (icon from what the plugin does, colour from a stable
 * hash of its id, as on the PC).
 */
object Plugins {
    @Volatile var native: PluginsNative = object : PluginsNative {
        override fun summary(actionsJson: String) = NativeMurmurCore.pluginsSummary(actionsJson)
        override fun save(actionsJson: String, editJson: String) = NativeMurmurCore.pluginsSave(actionsJson, editJson)
        override fun run(pluginJson: String, text: String, raw: String, app: String, nowMs: Long, fields: String, send: String) =
            NativeMurmurCore.pluginRun(pluginJson, text, raw, app, nowMs, fields, send)
        override fun export(actionsJson: String) = NativeMurmurCore.pluginsExport(actionsJson)
        override fun importPreview(actionsJson: String, fileText: String, server: Boolean) =
            NativeMurmurCore.pluginsImportPreview(actionsJson, fileText, server)
        override fun importApply(actionsJson: String, fileText: String, choicesJson: String, server: Boolean) =
            NativeMurmurCore.pluginsImportApply(actionsJson, fileText, choicesJson, server)
    }

    /** D165: hands a Tasker output's envelope on; [dev.murmur.MurmurApp] wires it to [TaskerOutput.send]. */
    @Volatile var tasker: (plugin: String, body: String, action: String) -> PluginOutcome = { _, _, _ -> PluginOutcome.Failed(TaskerOutput.NOT_INSTALLED) }

    /** D256: plugin `id`'s webhook key with the address it was entered for; [dev.murmur.MurmurApp] wires it to its [CloudKeyStore]. */
    @Volatile var webhookKey: (id: String) -> CloudKeyStore.Saved? = { null }

    /** The [CloudKeyStore] id of plugin [id]'s webhook key. */
    fun keyId(id: String) = "plugin_$id"

    /** The plugins of [actionsJson] that send a key; null = it can't be read. */
    fun keyed(actionsJson: String): List<PluginRow>? = rows(actionsJson).getOrNull()?.filter { it.keyHeader.isNotEmpty() }

    /** After an import or a restore over [old]: a plugin that sends no key any more loses its key. */
    fun forgetKeys(keys: CloudKeyStore, old: String, now: String) {
        val kept = keyed(now)?.map { it.id } ?: return
        keyed(old)?.filter { it.id !in kept }?.forEach { keys.remove(keyId(it.id)) }
    }

    /** [r] sends a key, and none is saved for its address. */
    fun needsKey(keys: CloudKeyStore, r: PluginRow): Boolean = r.keyHeader.isNotEmpty() && keys.saved(keyId(r.id))?.address != r.url

    /** The names of the plugins without a key for their address, off ones too. */
    fun missingKeys(keys: CloudKeyStore, actionsJson: String): List<String> = keyed(actionsJson).orEmpty().filter { needsKey(keys, it) }.map { it.name }

    /** D169: opens a phone-app output; [dev.murmur.MurmurApp] wires it to [SystemOutput.open]. */
    @Volatile var system: (action: String, body: String, skipUi: Boolean) -> PluginOutcome = { _, _, _ -> PluginOutcome.Failed("Plugin failed") }

    /**
     * D187: [answer] written in place of [selected], keeping the selection's own leading and trailing
     * whitespace (the plugin got it trimmed), so the words around it stay apart as they were.
     */
    fun inPlaceOf(selected: String, answer: String): String =
        selected.takeWhile { it.isWhitespace() } + answer.trim() + selected.takeLastWhile { it.isWhitespace() }

    /**
     * D170: Auto, the mode that picks the plugin after the dictation. Its id never clashes with a plugin's
     * (`va_…`); it is offered (Carousel, tile, shortcut) only with at least [AUTO_MIN] plugins.
     */
    const val AUTO = "auto"
    const val AUTO_MIN = 2
    const val MAX_USE_WHEN = 200
    val AUTO_ROW = PluginRow(AUTO, "Auto", enabled = true, sink = AUTO)
    /** The bubble's label once Auto has picked [name]; [autoPick] reads the plugin back out of it. */
    fun autoLabel(name: String) = "${AUTO_ROW.name} → $name"
    fun autoPick(label: String): String? = label.removePrefix(autoLabel("")).takeIf { it != label }

    /** Shown when the run's plugin was deleted or edited while it recorded (D124). */
    const val GONE = "Plugin was removed or changed"
    const val MAX_NAME = 40

    /** The rows of [actionsJson], or the reason it can't be read. */
    fun rows(actionsJson: String): Result<List<PluginRow>> {
        val o = JSONObject(native.summary(actionsJson))
        if (!o.optBoolean("ok")) return Result.failure(IllegalStateException(o.optString("error", "the saved plugins can't be read")))
        val a = o.getJSONArray("items")
        return Result.success(List(a.length()) { row(a.getJSONObject(it)) })
    }

    private fun row(r: JSONObject) = PluginRow(
        r.getString("id"), r.getString("name"), r.getBoolean("enabled"), r.getString("sink_kind"),
        r.optString("url"), r.optString("host"), r.optBoolean("has_ai"), r.optString("ai"),
        r.optBoolean("runnable_here"), r.optBoolean("editable_here"), r.optString("problem"), r.optString("json"), r.optString("template"),
        r.optString("system"), r.optString("use_when"), r.optBoolean("skip_ui"),
        r.optString("icon"), r.optString("body"), r.optString("key_header"), r.optBoolean("confirm"),
    )

    /** Plugin [id] if it runs on the phone now (on, runnable), else null. */
    fun find(actionsJson: String, id: String): PluginRow? =
        rows(actionsJson).getOrNull()?.firstOrNull { it.id == id }?.takeIf { it.offered }

    /** The new block and the plugin's id, or why nothing changed. */
    fun save(actionsJson: String, edit: JSONObject): Result<Pair<String, String>> {
        val o = JSONObject(native.save(actionsJson, edit.toString()))
        return if (o.optBoolean("ok")) Result.success(o.getString("json") to o.getString("id"))
        else Result.failure(IllegalArgumentException(o.optString("error", "not saved")))
    }

    /**
     * [ai] = the AI step to save before the output (null = none); [useWhen] = the "Use when…" line (D170); [skipUi] = D182;
     * [body] = a webhook's body template, [confirm] = ask before sending (D210); [keyHeader] = the header its key goes in, [key] = the key as typed, which Rust only checks (D256).
     */
    fun put(
        id: String?, name: String, enabled: Boolean, sink: String, url: String, template: String = "", ai: JSONObject? = null, system: String = "", useWhen: String = "",
        skipUi: Boolean = false, body: String = "", confirm: Boolean = false, keyHeader: String = "", key: String = "",
    ): JSONObject =
        JSONObject().put("op", "put").put("id", id ?: "").put("name", name).put("enabled", enabled).put("sink", sink).put("url", url).put("template", template).put("use_when", useWhen)
            .put("confirm", confirm)
            .apply { if (ai != null) put("ai", ai); if (sink == "system") put("system", system).put("skip_ui", skipUi); if (sink == "webhook") put("body", body).put("key_header", keyHeader).put("key", key) }

    /** An AI step as Rust takes it. */
    fun ai(prompt: String, fields: List<PluginField>): JSONObject = JSONObject().put("prompt", prompt).put("fields", JSONArray(fields.map {
        JSONObject().put("name", it.name).apply { if (it.hint.isNotEmpty()) put("hint", it.hint); if (it.contact) put("contact", true) }
    }))

    /** [aiJson]'s prompt and fields ("" = none), to fill the editor. */
    fun aiOf(aiJson: String): Pair<String, List<PluginField>> {
        if (aiJson.isEmpty()) return "" to emptyList()
        val o = JSONObject(aiJson)
        val a = o.optJSONArray("fields") ?: JSONArray()
        return o.optString("prompt") to List(a.length()) { a.getJSONObject(it).let { f -> PluginField(f.optString("name"), f.optString("hint"), f.optBoolean("contact")) } }
    }

    /** The editor's fields box, one per line, `name: what it looks like` (the PC's `parseFields`); a hint may hold `;`. */
    fun parseFields(text: String): List<PluginField> = text.lines().mapNotNull { line ->
        val at = line.indexOf(':')
        val name = (if (at < 0) line else line.substring(0, at)).trim()
        name.takeIf { it.isNotEmpty() }?.let { PluginField(it, if (at < 0) "" else line.substring(at + 1).trim()) }
    }

    fun fieldsText(fields: List<PluginField>): String = fields.joinToString("\n") { if (it.hint.isEmpty()) it.name else "${it.name}: ${it.hint}" }

    /**
     * The fields AI step [aiJson] reads out of [text] (a `fields` JSON object), or why not ("AI
     * couldn't read fields: …"). Blocking (≤ 8 s): off the main thread.
     */
    fun interpret(core: () -> MurmurCore, aiJson: String, text: String, nowMs: Long, engine: String? = null): Result<String> {
        val offsetMin = java.util.TimeZone.getDefault().getOffset(nowMs) / 60_000
        val o = runCatching { JSONObject(native.interpret(core, aiJson, text, nowMs, offsetMin)) }
            .getOrElse { e -> return Result.failure(IllegalStateException("$NO_FIELDS: ${e.message ?: "the AI is not ready"}")) }
        if (o.optBoolean("ok")) return Result.success(o.optJSONObject("fields")?.toString() ?: "{}")
        // D187: a long selection that failed for its length names the engine it was too long for.
        if (o.optBoolean("too_long") && engine != null) return Result.failure(IllegalStateException(tooLong(engine)))
        return Result.failure(IllegalStateException(ShellPages.uiPath(o.optString("error", NO_FIELDS))))
    }

    fun tooLong(engine: String) = "Too long for $engine: select less text"

    const val NO_FIELDS = "AI couldn't read fields"

    /**
     * D170: the id of the plugin of [actionsJson] that [text] is for, among those offered here (on, runnable),
     * with the fields Auto read for its AI step (null = it has none); null = none fits (a normal dictation);
     * or why not. Blocking (≤ 8 s): off the main thread.
     */
    fun route(core: () -> MurmurCore, actionsJson: String, text: String, nowMs: Long): Result<Pair<String, String?>?> {
        val offsetMin = java.util.TimeZone.getDefault().getOffset(nowMs) / 60_000
        val o = runCatching { JSONObject(native.route(core, actionsJson, text, nowMs, offsetMin)) }
            .getOrElse { e -> return Result.failure(IllegalStateException("$NO_FIELDS: ${e.message ?: "the AI is not ready"}")) }
        if (!o.optBoolean("ok")) return Result.failure(IllegalStateException(ShellPages.uiPath(o.optString("error", NO_FIELDS))))
        if (o.isNull("id")) return Result.success(null)
        return Result.success(o.getString("id") to o.optJSONObject("fields")?.toString())
    }

    /**
     * [send] with its AI step's fields read (as is when it has no AI step or already has them), or
     * why not: then nothing may be sent (design "Run pipeline" 3). Blocking (≤ 8 s).
     */
    fun withFields(core: () -> MurmurCore, send: PluginSend, engine: String? = null): Result<PluginSend> =
        if (send.ai.isEmpty() || send.fields != null) Result.success(send)
        else interpret(core, send.ai, send.text, send.nowMs, engine).map { send.copy(fields = it) }

    /**
     * D180: [send]'s AI step when it still needs one, then [run] on the send as it went, each timed on
     * [clock] (ms). [output] = the output step's label for the trace ([does]); null = not traced here (a
     * paste plugin's paste comes later). An AI failure runs no output; [engine] names Commands & plugins' engine in a too-long failure (D187). Blocking (≤ 25 s plus the output).
     */
    fun traced(
        core: () -> MurmurCore, send: PluginSend, output: String?, clock: () -> Long, engine: String? = null, ask: Boolean = false, run: (PluginSend) -> PluginOutcome,
    ): Triple<PluginSend, PluginOutcome, List<PluginTrace.Step>> {
        val steps = mutableListOf<PluginTrace.Step>()
        // Fields already there on a first run: Auto read them in its pick (D170).
        if (send.ai.isNotEmpty() && send.fields != null) steps += PluginTrace.Step(PluginTrace.AI_FIELDS_BY_AUTO, true, fields = PluginTrace.fields(send.fields))
        var t = clock()
        val s = withFields(core, send, engine).getOrElse {
            val why = it.message ?: NO_FIELDS
            steps += PluginTrace.Step(PluginTrace.AI_FIELDS, false, clock() - t, PluginTrace.redact(why))
            return Triple(send, PluginOutcome.Failed(why), steps)
        }
        if (send.fields == null && s.fields != null) steps += PluginTrace.Step(PluginTrace.AI_FIELDS, true, clock() - t, fields = PluginTrace.fields(s.fields))
        // D210: [ask] stops before the output; [traceOutput] runs it after Send.
        if (ask) return Triple(s, PluginOutcome.Confirm(confirmText(s)), steps)
        val (out, step) = traceOutput(s, output, clock, run)
        return Triple(s, out, steps + listOfNotNull(step))
    }

    /** [run] on [s], timed on [clock] as the trace's [output] step (null = not traced). */
    fun traceOutput(s: PluginSend, output: String?, clock: () -> Long, run: (PluginSend) -> PluginOutcome): Pair<PluginOutcome, PluginTrace.Step?> {
        val t = clock()
        val out = runCatching { run(s) }.getOrElse { PluginOutcome.Failed("Plugin failed") }
        return out to output?.let { PluginTrace.Step(it, out !is PluginOutcome.Failed, clock() - t, (out as? PluginOutcome.Failed)?.message?.let(PluginTrace::redact)) }
    }

    /**
     * D210: what the ask-first card shows: the AI's fields as `name: value` lines, else the cleaned text.
     * D211: a found contact shows as its name and number ("to: Dana Levi, +15550100").
     */
    fun confirmText(s: PluginSend): String {
        val o = s.fields?.let { runCatching { JSONObject(it) }.getOrNull() } ?: return s.text
        fun v(k: String) = if (o.isNull(k)) "" else o.optString(k)
        return o.keys().asSequence().filterNot { k -> o.has("${k.substringBeforeLast('.')}.name") && (k.endsWith(".phone") || k.endsWith(".name")) }
            .joinToString("\n") { k -> "$k: " + if (o.has("$k.name")) "${v("$k.name")}, +${v("$k.phone")}" else v(k) }
    }

    /** murmur_core::command::MAX_SELECTION_CHARS: the PC's limit on a Preview's sample. */
    const val MAX_SAMPLE = 4000

    /** Why Preview can't run yet (the PC's `check_try`), or null. */
    fun checkPreview(fields: List<PluginField>, sample: String): String? = when {
        fields.isEmpty() -> "List at least one field."
        sample.isBlank() -> "Type some sample text."
        sample.codePointCount(0, sample.length) > MAX_SAMPLE -> "Sample text is longer than $MAX_SAMPLE characters."
        else -> null
    }

    fun enable(id: String, on: Boolean): JSONObject = JSONObject().put("op", "enable").put("id", id).put("enabled", on)
    fun delete(id: String): JSONObject = JSONObject().put("op", "delete").put("id", id)

    /** Blocking for a webhook: call off the main thread. */
    fun run(s: PluginSend): PluginOutcome {
        val send = JSONObject().put("id", s.id).put("timezone", s.timezone)
        // Read at each send, so Send again works once the key is entered.
        if ("\"key_header\"" in s.json) runCatching { webhookKey(JSONObject(s.json).getString("id")) }.getOrNull()?.let { send.put("key", it.key).put("key_address", it.address) }
        val o = runCatching { JSONObject(native.run(s.json, s.text, s.raw, s.app, s.nowMs, s.fields.orEmpty(), send.toString())) }.getOrElse { return PluginOutcome.Failed("Plugin failed") }
        return when (o.optString("outcome")) {
            "paste" -> PluginOutcome.Paste(o.optString("text"))
            "popup" -> PluginOutcome.Popup(o.optString("text"))
            "sent" -> PluginOutcome.Sent(o.optString("message"))
            "tasker" -> when (runCatching { JSONObject(s.json).optString("template") }.getOrNull()) {
                DoNotDisturb.TEMPLATE -> DoNotDisturb.run(o.optString("body"), System.currentTimeMillis()) { tasker(s.name, it, DoNotDisturb.ACTION) }
                PlaySong.TEMPLATE -> PlaySong.run(o.optString("body")) { tasker(s.name, it, PlaySong.ACTION) }
                else -> tasker(s.name, o.optString("body"), TaskerOutput.ACTION)
            }
            "system" -> system(o.optString("action"), o.optString("body"), o.optBoolean("skip_ui"))
            else -> PluginOutcome.Failed(o.optString("message", "Plugin failed"))
        }
    }

    // ---- the plugins file (D155): the format and the merge are Rust's ----

    /** Rust refuses a bigger file too; this stops reading it. */
    const val MAX_FILE_BYTES = 1024 * 1024

    /** `murmur-plugins-2026-12-07.json` (the PC names it the same way). */
    fun fileName(date: java.time.LocalDate): String = "murmur-plugins-$date.json"

    private fun <T> answer(json: String, ok: (JSONObject) -> T): Result<T> {
        val o = runCatching { JSONObject(json) }.getOrElse { return Result.failure(IllegalStateException("Plugins failed")) }
        return if (o.optBoolean("ok")) Result.success(ok(o)) else Result.failure(IllegalStateException(o.optString("error", "Plugins failed")))
    }

    /** The saved plugins as a plugins file's text. */
    fun exportFile(actionsJson: String): Result<String> = answer(native.export(actionsJson)) { it.getString("file") }

    /** The file's plugins against the saved ones, in file order; or why the file can't be imported. [server] = the server's (D224). */
    fun importPreview(actionsJson: String, fileText: String, server: Boolean = false): Result<List<ImportRow>> = answer(native.importPreview(actionsJson, fileText, server)) { o ->
        val a = o.getJSONArray("rows")
        List(a.length()) { i ->
            val r = a.getJSONObject(i)
            val cs = r.getJSONArray("choices")
            ImportRow(
                r.getString("id"), r.getString("name"), r.getString("match"), r.optString("existing_name"), List(cs.length()) { cs.getString(it) }, row(r),
                r.optString("problem"), r.optBoolean("switches_off"), r.optBoolean("undoes_edits"),
            )
        }
    }

    /** The new block and how many plugins came from the file; of the [server]'s, only those in [choices]. */
    fun importApply(actionsJson: String, fileText: String, choices: Map<String, String>, server: Boolean = false): Result<Pair<String, Int>> =
        answer(native.importApply(actionsJson, fileText, JSONObject(choices).toString(), server)) { it.getString("json") to it.getInt("imported") }

    // ---- the list's look ----

    /** The PC's card colours (fathom, dawn, glow). */
    enum class Accent { FATHOM, DAWN, GLOW }

    /** The PC's `pluginAccent`: a stable hash of the id, so a plugin keeps its colour on both. */
    fun accent(id: String): Accent {
        var h = 0L
        for (c in id) h = (h * 31 + c.code) and 0xffffffffL
        return Accent.entries[(h % Accent.entries.size).toInt()]
    }

    /** What the plugin's output does, with a webhook's host (the editor, a run's steps); the lists show [subtitle]. */
    fun does(r: PluginRow): String = when (r.sink) {
        "paste" -> "Pastes where you are"
        "popup" -> "Shows in a card"
        "webhook" -> if (r.host.isNotEmpty()) "Sends to ${r.host}" else "Sends to a web address"
        "script" -> "Runs a script"
        "tasker" -> "Sends to Tasker"
        "system" -> SystemOutput.app(r.system)?.let { "Opens ${it.noun}" } ?: "Opens an app"
        else -> "No output yet"
    }

    /**
     * A8: the line under a plugin's name in the lists (Plugins, Carousel, Selected text sheet): its AI
     * step's "What it is", else "When …" from its "Use when…" line, else [does] without the host (that
     * shows only in the editor). Always one line.
     */
    fun subtitle(r: PluginRow): String {
        val what = aiOf(r.ai).first.lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() }.orEmpty()
        val use = r.useWhen.replace(Regex("\\s+"), " ").trim()
        return when {
            what.isNotEmpty() -> what.replaceFirstChar { it.uppercase() }
            use.isNotEmpty() -> if (use.startsWith("when", ignoreCase = true)) use.replaceFirstChar { it.uppercase() } else "When $use"
            r.sink == "webhook" -> "Sends to a web address"
            else -> does(r)
        }
    }

    /** The URL with its query masked: what is shown outside the URL field. */
    fun redact(url: String): String {
        val u = url.trim()
        val cut = u.indexOfFirst { it == '?' || it == '#' }
        return if (cut < 0) u else u.substring(0, cut) + "?…"
    }

    /**
     * A10: each template's "Use when…" example and test sample. The Windows app's EXAMPLES
     * (ui/src/lib/voice-action-templates.ts) holds the same entry for an id both apps have;
     * PluginExamplesTest checks they agree. Blank has none.
     */
    val EXAMPLES = mapOf(
        "webhook" to ("I want to send something to my web app" to "log a thirty minute run in the park"),
        "webhook_ai" to ("I ask to send a task to my list" to "buy oat milk on friday"),
        "popup" to ("I want to see the text in a card" to "the meeting room code is four two seven one"),
        "popup_ai" to ("I ask to note down a task" to "call the dentist next tuesday"),
        DoNotDisturb.TEMPLATE to ("I ask to silence my phone for a while" to "don't disturb me until three pm"),
        PlaySong.TEMPLATE to ("I ask to play or put on a song" to "play Bohemian Rhapsody by Queen"),
        "system_calendar" to ("I ask to add an event to my calendar" to "lunch with Sam on friday at noon"),
        "system_timer" to ("I ask for a timer" to "set a timer for ten minutes for the pasta"),
        "system_alarm" to ("I ask to set an alarm" to "alarm at seven thirty called gym"),
        "system_contact" to ("I ask to save a new contact" to "new contact Alex Rivera, phone 555 0100"),
        "system_email" to ("I ask to write an email" to "email the team that the demo moves to monday"),
        "system_sms" to ("I ask to text someone" to "text Sam that I'm running ten minutes late"),
        "system_wake_alarm" to ("I ask to be woken up" to "wake me up at six forty five"),
        "selection_arabic" to ("I ask to write Arabic in Arabic script" to "marhaba, kifak?"),
        "selection_grammar" to ("I ask to fix the grammar" to "their going too the store tomorow"),
        "selection_shorter" to ("I ask to make text shorter" to "I just wanted to follow up and ask if you saw it"),
    )

    /** Test sample when the template has none (custom plugins). */
    const val FALLBACK_SAMPLE = "Remind me to water the plants tomorrow morning"

    /** The "Use when…" placeholder: the template's example, else one from the plugin's name. */
    fun useWhenHint(template: String?, name: String): String =
        EXAMPLES[template]?.let { "e.g. ${it.first}" }
            ?: if (name.isBlank()) "e.g. I ask to send it to my notes" else "e.g. I ask for “${name.trim()}”"

    /** The test sample of a plugin made from [template]. */
    fun sampleFor(template: String?): String = EXAMPLES[template]?.second ?: FALLBACK_SAMPLE

    /** A template a plugin starts from; [ai] = its AI step's prompt and fields (null = none). */
    data class Template(
        val id: String, val title: String, val description: String, val sink: String, val ai: Pair<String, List<PluginField>>? = null, val system: String = "",
        val useWhen: String = "", val skipUi: Boolean = false,
        /** D191: the icon a plugin made from it starts with. */
        val icon: String = "",
    ) {
        /** Works as it is: added with one tap, without the form. */
        val ready: Boolean get() = id != "blank" && sink != "webhook" && sink != "tasker"
    }

    /** What "Add a plugin" offers, in its order; the other [TEMPLATES] only stay known for the plugins made from them. */
    fun picker(taskerInstalled: Boolean): List<Template> = (
        listOf("system_calendar", "system_timer", "system_wake_alarm", "system_contact", "system_email", "system_sms", "selection_grammar", "selection_shorter", "webhook") +
            (if (taskerInstalled) listOf(DoNotDisturb.TEMPLATE, PlaySong.TEMPLATE) else emptyList()) + "blank"
        ).map { id -> TEMPLATES.first { it.id == id } }

    /** The edit that adds [t] as it is, switched on. */
    fun fromTemplate(t: Template): JSONObject =
        put(null, t.title, true, t.sink, "", t.id, t.ai?.let { ai(it.first, it.second) }, t.system, t.useWhen, t.skipUi).put("icon", t.icon)

    /** Something the editor keeps under More was set by hand: it differs from [r]'s template (without one, from a plain plugin's). */
    fun expert(r: PluginRow): Boolean {
        val t = TEMPLATES.firstOrNull { it.id == r.template } ?: TEMPLATES.first { it.id == if (r.sink == "webhook") "webhook" else "blank" }
        return r.sink != t.sink || r.system != t.system || r.skipUi != t.skipUi || r.useWhen != t.useWhen || r.body.isNotEmpty() ||
            r.hasAi != (t.ai != null) || (t.ai != null && aiOf(r.ai) != t.ai) || (r.confirm && r.sink != "webhook" && r.sink != "paste")
    }

    private val TASK = "A task for my to-do list." to listOf(PluginField("title"), PluginField("due", "YYYY-MM-DD or null"))

    // D182: the AI turns "half past six" or "seven tomorrow" into a time of day; the output checks the range.
    private val WAKE = "An alarm to set: the time of day I ask to wake up or be alerted at." to listOf(
        PluginField("hour", "0-23, 24-hour clock (6 pm is 18)"), PluginField("minute", "0-59, 0 if not said"), PluginField("label", "a short name, or null"))

    /** Each phone-app template's line in "Add a plugin", by [SystemOutput.App.id]. */
    private val SYSTEM_DOES = mapOf("calendar" to "Puts it in your calendar", "timer" to "Starts a timer", "contact" to "Opens a new contact", "email" to "Opens a draft", "sms" to "Opens a draft")

    /** D191: each phone-app template's icon, by [SystemOutput.App.id]. */
    private val SYSTEM_ICONS = mapOf("calendar" to "event", "timer" to "timer", "alarm" to "alarm", "contact" to "contacts", "email" to "mail", "sms" to "sms")

    val TEMPLATES = listOf(
        Template("webhook", "Web address", "Sends what you say to a web address", "webhook", icon = "webhook"),
        Template("webhook_ai", "Webhook with AI fields", "Sends a task's title and due date from what you say.", "webhook", TASK, icon = "task_alt"),
        Template("popup", "Show in a card", "Shows the cleaned text in a card above the bubble, with Copy.", "popup", icon = "sticky_note_2"),
        Template("popup_ai", "Card with AI fields", "Shows a task's title and due date from what you say.", "popup", TASK, icon = "checklist"),
        // D185: the AI reads the end time or a length; Tasker turns Do not disturb on, then off again.
        Template(DoNotDisturb.TEMPLATE, "Do not disturb", "With Tasker", "tasker", DoNotDisturb.AI,
            useWhen = "I ask to silence or mute my phone, or for do not disturb, until a time or for a while", icon = "do_not_disturb_on"),
        // D209: the AI reads song and artist; Tasker asks Spotify to play the best match.
        Template(PlaySong.TEMPLATE, "Play a song", "With Tasker", "tasker", PlaySong.AI,
            useWhen = "I ask to play or put on a song, maybe by an artist", icon = "music_note"),
    ) + SystemOutput.APPS.map {
        // D169: one per phone app; the AI reads its fields and the app opens with them for you to confirm.
        Template("system_${it.id}", if (it.id == "email") "Email" else if (it.id == "sms") "Text message" else it.title, SYSTEM_DOES[it.id].orEmpty(), "system", it.prompt to it.fields, it.id, icon = SYSTEM_ICONS[it.id].orEmpty())
    } + listOf(
        Template("system_wake_alarm", "Wake-up alarm", "Sets an alarm", "system", WAKE, "alarm",
            useWhen = "I ask to be woken up, or to set an alarm for a time", skipUi = true, icon = "alarm"),
        Template("blank", "Start from scratch", "", "paste"),
        // D187: on selected text the answer replaces it; D190: or say the text instead.
        Template("selection_arabic", "Arabic letters", "Rewrites selected Latin-letter Arabic in Arabic script.", "paste",
            "Write this Arabic, typed in Latin letters and digits, in Arabic script. Keep exactly the same words and their order; do not translate or reword." to
                listOf(PluginField("text", "the same words in Arabic script")), icon = "translate"),
        Template("selection_grammar", "Fix grammar", "Corrects the selected text", "paste",
            "Fix the spelling, grammar and punctuation. Keep the words, meaning, tone and language; change nothing else." to
                listOf(PluginField("text", "the corrected text")), icon = "spellcheck"),
        Template("selection_shorter", "Make it shorter", "Shortens the selected text", "paste",
            "Make this shorter: say the same thing in fewer words, in the same language and tone." to
                listOf(PluginField("text", "the shorter text")), icon = "short_text"),
    )
}
