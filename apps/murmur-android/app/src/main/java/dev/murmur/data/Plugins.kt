package dev.murmur.data

import dev.murmur.core.NativeMurmurCore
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
    /** `paste`, `webhook`, `popup`, `script` or `""` (no output). */
    val sink: String,
    val url: String = "",
    /** Where a webhook sends ("hooks.example.com"); "" otherwise. */
    val host: String = "",
    val hasAi: Boolean = false,
    /** It runs on the phone; else [problem] says why ("Windows only"). */
    val runnable: Boolean = true,
    /** The phone's linear editor can change it; else the editor is read-only. */
    val editable: Boolean = true,
    val problem: String = "",
    val json: String = "",
) {
    /** Offered on the phone: on and runnable here. */
    val offered: Boolean get() = enabled && runnable
}

/** One send to a plugin's output, kept whole for Send again so it posts the same body. */
data class PluginSend(val json: String, val name: String, val text: String, val raw: String, val app: String, val nowMs: Long) {
    /** D21: [json] holds the webhook URL (maybe a token) and [text] the dictation: never printed. */
    override fun toString() = "PluginSend(name=$name)"
}

/**
 * One plugin of a plugins file in the import preview ([Plugins.importPreview]). [match] is `new`,
 * `same_id` (an update of a saved one) or `same_name` ([existingName], another id); [choices] ⊂
 * `add`, `replace`, `keep_both`, `skip`, the default first. [problem] = it won't run here (imported anyway).
 */
data class ImportRow(
    val id: String,
    val name: String,
    val match: String,
    val existingName: String,
    val choices: List<String>,
    val problem: String = "",
)

/** What a plugin's output did ([Plugins.run]). */
sealed interface PluginOutcome {
    data class Paste(val text: String) : PluginOutcome
    data class Popup(val text: String) : PluginOutcome
    data class Sent(val message: String) : PluginOutcome
    data class Failed(val message: String) : PluginOutcome
}

/** The Rust side of Plugins; tests and the screenshot probe swap it ([Plugins.native]). */
interface PluginsNative {
    fun summary(actionsJson: String): String
    fun save(actionsJson: String, editJson: String): String
    fun run(pluginJson: String, text: String, raw: String, app: String, nowMs: Long): String
    fun export(actionsJson: String): String
    fun importPreview(actionsJson: String, fileText: String): String
    fun importApply(actionsJson: String, fileText: String, choicesJson: String): String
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
        override fun run(pluginJson: String, text: String, raw: String, app: String, nowMs: Long) =
            NativeMurmurCore.pluginRun(pluginJson, text, raw, app, nowMs)
        override fun export(actionsJson: String) = NativeMurmurCore.pluginsExport(actionsJson)
        override fun importPreview(actionsJson: String, fileText: String) = NativeMurmurCore.pluginsImportPreview(actionsJson, fileText)
        override fun importApply(actionsJson: String, fileText: String, choicesJson: String) =
            NativeMurmurCore.pluginsImportApply(actionsJson, fileText, choicesJson)
    }

    /** Shown when the run's plugin was deleted or edited while it recorded (D124). */
    const val GONE = "Plugin was removed or changed"
    const val MAX_NAME = 40

    /** The rows of [actionsJson], or the reason it can't be read. */
    fun rows(actionsJson: String): Result<List<PluginRow>> {
        val o = JSONObject(native.summary(actionsJson))
        if (!o.optBoolean("ok")) return Result.failure(IllegalStateException(o.optString("error", "the saved plugins can't be read")))
        val a = o.getJSONArray("items")
        return Result.success(List(a.length()) { i ->
            val r = a.getJSONObject(i)
            PluginRow(
                r.getString("id"), r.getString("name"), r.getBoolean("enabled"), r.getString("sink_kind"),
                r.optString("url"), r.optString("host"), r.optBoolean("has_ai"), r.optBoolean("runnable_here"),
                r.optBoolean("editable_here"), r.optString("problem"), r.optString("json"),
            )
        })
    }

    /** Plugin [id] if it runs on the phone now (on, runnable), else null. */
    fun find(actionsJson: String, id: String): PluginRow? =
        rows(actionsJson).getOrNull()?.firstOrNull { it.id == id }?.takeIf { it.offered }

    /** The new block and the plugin's id, or why nothing changed. */
    fun save(actionsJson: String, edit: JSONObject): Result<Pair<String, String>> {
        val o = JSONObject(native.save(actionsJson, edit.toString()))
        return if (o.optBoolean("ok")) Result.success(o.getString("json") to o.getString("id"))
        else Result.failure(IllegalArgumentException(o.optString("error", "not saved")))
    }

    fun put(id: String?, name: String, enabled: Boolean, sink: String, url: String, template: String = ""): JSONObject =
        JSONObject().put("op", "put").put("id", id ?: "").put("name", name).put("enabled", enabled).put("sink", sink).put("url", url).put("template", template)

    fun enable(id: String, on: Boolean): JSONObject = JSONObject().put("op", "enable").put("id", id).put("enabled", on)
    fun delete(id: String): JSONObject = JSONObject().put("op", "delete").put("id", id)

    /** Blocking for a webhook: call off the main thread. */
    fun run(s: PluginSend): PluginOutcome {
        val o = runCatching { JSONObject(native.run(s.json, s.text, s.raw, s.app, s.nowMs)) }.getOrElse { return PluginOutcome.Failed("Plugin failed") }
        return when (o.optString("outcome")) {
            "paste" -> PluginOutcome.Paste(o.optString("text"))
            "popup" -> PluginOutcome.Popup(o.optString("text"))
            "sent" -> PluginOutcome.Sent(o.optString("message"))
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

    /** The file's plugins against the saved ones, in file order; or why the file can't be imported. */
    fun importPreview(actionsJson: String, fileText: String): Result<List<ImportRow>> = answer(native.importPreview(actionsJson, fileText)) { o ->
        val a = o.getJSONArray("rows")
        List(a.length()) { i ->
            val r = a.getJSONObject(i)
            val cs = r.getJSONArray("choices")
            ImportRow(r.getString("id"), r.getString("name"), r.getString("match"), r.optString("existing_name"), List(cs.length()) { cs.getString(it) }, r.optString("problem"))
        }
    }

    /** The new block and how many plugins came from the file. */
    fun importApply(actionsJson: String, fileText: String, choices: Map<String, String>): Result<Pair<String, Int>> =
        answer(native.importApply(actionsJson, fileText, JSONObject(choices).toString())) { it.getString("json") to it.getInt("imported") }

    // ---- the list's look ----

    /** The PC's card colours (fathom, dawn, glow). */
    enum class Accent { FATHOM, DAWN, GLOW }

    /** The PC's `pluginAccent`: a stable hash of the id, so a plugin keeps its colour on both. */
    fun accent(id: String): Accent {
        var h = 0L
        for (c in id) h = (h * 31 + c.code) and 0xffffffffL
        return Accent.entries[(h % Accent.entries.size).toInt()]
    }

    /** The row's line under the name: what the plugin does (the badge says why it can't run). */
    fun does(r: PluginRow): String = when (r.sink) {
        "paste" -> "Pastes where you are"
        "popup" -> "Shows in a card"
        "webhook" -> if (r.host.isNotEmpty()) "Sends to ${r.host}" else "Sends to a webhook"
        "script" -> "Runs a script"
        else -> "No output yet"
    }

    /** The URL with its query masked: what is shown outside the URL field. */
    fun redact(url: String): String {
        val u = url.trim()
        val cut = u.indexOfFirst { it == '?' || it == '#' }
        return if (cut < 0) u else u.substring(0, cut) + "?…"
    }

    /** A template in the "New plugin" picker. */
    data class Template(val id: String, val title: String, val description: String, val sink: String)

    // shortcut: no AI-fields templates until the AI step reaches the phone (design slice 4).
    val TEMPLATES = listOf(
        Template("webhook", "Send to a webhook", "Posts what you say as JSON to a web address (n8n, Make, Zapier, Home Assistant).", "webhook"),
        Template("popup", "Show in a card", "Shows the cleaned text in a card above the bubble, with Copy.", "popup"),
        Template("blank", "Paste here", "Pastes where you are, like a dictation; change it to anything.", "paste"),
    )
}
