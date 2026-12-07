package dev.murmur.data

import org.json.JSONArray
import org.json.JSONObject

/**
 * [PluginsNative] without the Rust library (JVM tests, screenshots): [rows] is what every summary
 * returns, a save answers [saveError] or ok (recording the edit), a run answers [reply].
 */
class FakePluginsNative(var rows: List<PluginRow> = emptyList()) : PluginsNative {
    val edits = mutableListOf<JSONObject>()
    val runs = mutableListOf<List<Any>>()
    var saveError: String? = null
    var file: String = """{"ok":true,"file":"{\\"format\\":\\"murmur-plugins\\"}"}"""
    var preview: String = """{"ok":true,"rows":[]}"""
    val applied = mutableListOf<List<String>>()
    var reply: String = """{"outcome":"sent","message":"Sent to Notes"}"""

    override fun summary(actionsJson: String): String = JSONObject().put("ok", true).put("items", JSONArray(rows.map {
        JSONObject().put("id", it.id).put("name", it.name).put("enabled", it.enabled).put("sink_kind", it.sink).put("url", it.url)
            .put("host", it.host).put("has_ai", it.hasAi).put("runnable_here", it.runnable).put("editable_here", it.editable)
            .put("problem", it.problem).put("json", it.json)
    })).toString()

    override fun save(actionsJson: String, editJson: String): String {
        val e = JSONObject(editJson).also { edits += it }
        saveError?.let { return JSONObject().put("ok", false).put("error", it).toString() }
        return JSONObject().put("ok", true).put("json", "saved").put("id", e.optString("id").ifEmpty { rows.firstOrNull { it.url == e.optString("url") }?.id ?: rows.firstOrNull()?.id ?: "va_new" }).toString()
    }

    override fun run(pluginJson: String, text: String, raw: String, app: String, nowMs: Long): String {
        runs += listOf(pluginJson, text, raw, app, nowMs)
        return reply
    }

    override fun export(actionsJson: String): String = file
    override fun importPreview(actionsJson: String, fileText: String): String = preview
    override fun importApply(actionsJson: String, fileText: String, choicesJson: String): String {
        applied += listOf(actionsJson, fileText, choicesJson)
        return JSONObject().put("ok", true).put("json", "imported").put("imported", 2).toString()
    }

    companion object {
        /** A plugin of each kind the list shows (synthetic). */
        val SAMPLE = listOf(
            PluginRow("va_k3m9", "Add a task", true, "webhook", "https://hooks.example.com/in?token=abc123", "hooks.example.com", json = "{\"id\":\"va_k3m9\"}"),
            PluginRow("va_abcd", "Ask my notes", true, "popup", json = "{\"id\":\"va_abcd\"}"),
            PluginRow("va_0002", "Reply politely", false, "paste", json = "{\"id\":\"va_0002\"}"),
            PluginRow("va_q1w2", "Home lights", true, "webhook", "http://192.168.1.20:8123/api/webhook/x", "192.168.1.20", json = "{\"id\":\"va_q1w2\"}"),
            PluginRow("va_a7q2", "Start coding agent", true, "script", runnable = false, editable = false, problem = "Windows only"),
            PluginRow("va_t5x1", "Meeting digest", false, "webhook", host = "hooks.example.com", hasAi = true, runnable = false, editable = false, problem = "AI fields: not on the phone yet"),
        )
    }
}
