package dev.murmur.data

import org.json.JSONArray
import org.json.JSONObject

/**
 * D180: what a plugin run did, saved with its History row ([HistoryRow.pluginTrace], JSON) for the
 * detail page. [plugin] = the plugin that ran ("Auto" when Auto ran none); [auto] = Auto's pick, null
 * when the plugin was chosen directly; [engine] = the engine set for the AI step when one ran; [steps]
 * = the AI step and the output, in order. Only redacted text goes in ([redact]): never the plugin's
 * JSON, a URL's path or query, or a key.
 */
data class PluginTrace(
    val plugin: String,
    val auto: Auto? = null,
    val engine: String? = null,
    val steps: List<Step> = emptyList(),
) {
    /** [picked] = the plugin's name, null = none fitted (typed as a dictation) or [error]. */
    data class Auto(val picked: String?, val ms: Long, val error: String? = null)

    /** [label] = what the step does ("AI fields", "Sends to hooks.example.com"); [fields] = what the AI step read. */
    data class Step(val label: String, val ok: Boolean, val ms: Long = 0, val error: String? = null, val fields: List<Pair<String, String>> = emptyList())

    fun with(step: Step) = copy(steps = steps + step)

    fun toJson(): String = JSONObject().put("plugin", plugin).put("engine", engine ?: JSONObject.NULL)
        .put("auto", auto?.let { JSONObject().put("picked", it.picked ?: JSONObject.NULL).put("ms", it.ms).put("error", it.error ?: JSONObject.NULL) } ?: JSONObject.NULL)
        .put("steps", JSONArray(steps.map { s ->
            JSONObject().put("label", s.label).put("ok", s.ok).put("ms", s.ms).put("error", s.error ?: JSONObject.NULL)
                .put("fields", JSONArray(s.fields.map { (k, v) -> JSONArray().put(k).put(v) }))
        }))
        .toString()

    companion object {
        const val AI_FIELDS = "AI fields"
        const val AI_FIELDS_BY_AUTO = "AI fields (read by Auto)"

        /** Null for a row saved before D180, a dictation that ran no plugin, or unreadable JSON. */
        fun parse(json: String?): PluginTrace? = json?.let { runCatching { parseOrThrow(JSONObject(it)) }.getOrNull() }

        private fun JSONObject.str(k: String): String? = if (isNull(k)) null else optString(k)

        private fun parseOrThrow(o: JSONObject): PluginTrace {
            val a = o.optJSONObject("auto")?.let { Auto(it.str("picked"), it.optLong("ms"), it.str("error")) }
            val st = o.optJSONArray("steps") ?: JSONArray()
            return PluginTrace(o.getString("plugin"), a, o.str("engine"), List(st.length()) { i ->
                val s = st.getJSONObject(i)
                val f = s.optJSONArray("fields") ?: JSONArray()
                Step(s.getString("label"), s.getBoolean("ok"), s.optLong("ms"), s.str("error"), List(f.length()) { j ->
                    f.getJSONArray(j).let { p -> p.getString(0) to p.getString(1) }
                })
            })
        }

        /** The engine Commands & plugins is set to on Settings → Functions (D178: also Auto's), as History names it; null = none chosen. */
        fun engineName(d: DevSettings): String? = d.functions[Functions.Fn.COMMANDS]?.label

        /** An AI step's `fields` object (Rust's answer) as name → shown value, redacted; null values show "—". */
        fun fields(json: String?): List<Pair<String, String>> {
            val o = json?.let { runCatching { JSONObject(it) }.getOrNull() } ?: return emptyList()
            return o.keys().asSequence().map { k -> k to (if (o.isNull(k)) "—" else redact(o.get(k).toString())) }.toList()
        }

        private val URL = Regex("""\b([a-zA-Z][a-zA-Z0-9+.-]*)://([^/\s?#"'<>@]*@)?([^/\s?#"'<>:]+)[^\s"'<>]*""")
        private val BEARER = Regex("""(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]+""")
        private val SECRET = Regex("""(?i)\b(authorization|token|api[_-]?key|key|secret|password)(\s*[:=]\s*)("[^"]*"|\S+)""")

        /** A URL down to its scheme and host, and `token=…` / `Bearer …` values masked. */
        fun redact(text: String): String = URL.replace(text) { "${it.groupValues[1]}://${it.groupValues[3]}/…" }
            .let { BEARER.replace(it) { m -> "${m.groupValues[1]} …" } }
            .let { SECRET.replace(it) { m -> "${m.groupValues[1]}${m.groupValues[2]}…" } }
    }
}
