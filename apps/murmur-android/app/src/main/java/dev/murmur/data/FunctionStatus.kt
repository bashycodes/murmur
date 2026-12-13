package dev.murmur.data

import dev.murmur.core.ServerModelNames
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn

/**
 * The one answer to "what runs this?", read from the Functions map (D178, D193): the drawer's engine
 * card, the Settings rows, Permissions' mic row and footer, and Server & diagnostics all use it, so
 * no two screens disagree. A function with no choice reads as [Engine.OFF].
 */
object FunctionStatus {
    private fun engine(d: DevSettings, f: Fn) = Functions.engine(d, f) ?: Engine.OFF

    /** [f]'s engine and, where known, its model: "OpenRouter · gemma-4-31b-it", "Your server · Parakeet", "Off". */
    fun text(f: Fn, d: DevSettings, server: ServerModelNames = ServerModelNames()): String {
        val e = engine(d, f)
        val speech = f == Fn.SPEECH || f == Fn.HEBREW_SPEECH
        val model = when (e) {
            Engine.OPENROUTER -> (if (speech) d.cloud.stt.model else d.cloud.cleanup.model).substringAfter('/')
            Engine.OWN_AI -> d.cloud.customCleanup.model.takeIf { f != Fn.READ_ALOUD }?.substringAfter('/')
            Engine.SERVER -> when (f) {
                Fn.SPEECH -> server.speechLabel()
                Fn.CLEANUP, Fn.TRANSLATE -> server.cleanupLabel()
                else -> null
            }
            Engine.DEVICE, Engine.OFF -> null
        }
        return withModel(e.label, model?.ifBlank { null })
    }

    /** "AI cleanup: OpenRouter · gemma-4-31b-it". */
    fun line(f: Fn, d: DevSettings, server: ServerModelNames = ServerModelNames()) = "${f.title}: ${text(f, d, server)}"

    /** The functions that run on [e], in page order. */
    fun usedBy(d: DevSettings, e: Engine): List<Fn> = Fn.entries.filter { engine(d, it) == e }

    /** An engine row's usage: "Used by Read aloud" / "Not used". */
    fun usage(d: DevSettings, e: Engine): String =
        usedBy(d, e).let { fs -> if (fs.isEmpty()) "Not used" else "Used by " + Prose.list(fs.map { it.title }) }

    private fun where(e: Engine): String? = when (e) {
        Engine.DEVICE -> "on this phone"
        Engine.SERVER -> "on your server"
        Engine.OPENROUTER -> "by OpenRouter"
        Engine.OWN_AI, Engine.OFF -> null
    }

    /**
     * Permissions' mic row: where speech becomes text, from Speech to text's engine, and Hebrew's when it
     * differs ("…on this phone; Hebrew on your server"). Storage is promised for Murmur only, never for
     * a third party it sends audio to.
     */
    fun mic(d: DevSettings, keepDebugAudio: Boolean): String {
        val speech = engine(d, Fn.SPEECH)
        val hebrew = engine(d, Fn.HEBREW_SPEECH).takeIf { it != speech }?.let(::where)
        val store = "Murmur never stores it" + if (keepDebugAudio) " (except debug audio)" else ""
        val main = where(speech)?.let { "Audio is turned into text $it" + (hebrew?.let { h -> "; Hebrew $h" } ?: "") }
        return if (main == null) "Murmur never stores audio" + if (keepDebugAudio) " (except debug audio)" else "" else "$main. $store"
    }

    /** The enabled plugins whose output posts to a web address (webhooks): their names, never the host. */
    fun webPlugins(rows: List<PluginRow>): List<String> = rows.filter { it.offered && it.sink == "webhook" }.map { it.name }

    /** "[lead]A, B and C", cut to "…and N more" so the line fits [MAX] characters. */
    private fun capped(lead: String, names: List<String>): String {
        for (k in names.size downTo 1) {
            val shown = names.take(k) + listOfNotNull("${names.size - k} more".takeIf { k < names.size })
            val line = lead + Prose.list(shown)
            if (line.length <= MAX || k == 1) return line
        }
        return lead
    }

    private const val MAX = 90

    /**
     * Permissions' footer: what leaves the phone, one line per engine ("Sent to OpenRouter: AI cleanup
     * and Commands & plugins") and one for [webPlugins] ("Plugins send to web addresses: Tasks").
     * "Nothing leaves this phone" only when every function is chosen and runs here (or is off) and no
     * such plugin is on. With no choices yet (an unmigrated map) the router still uses the old
     * settings, so it says nothing either way. Read aloud on This phone uses the phone's text-to-speech
     * engine, which may itself use the network; that is the phone's setting, not Murmur's.
     */
    fun leaves(d: DevSettings, webPlugins: List<String> = emptyList()): String {
        val lines = listOf(Engine.SERVER, Engine.OWN_AI, Engine.OPENROUTER).mapNotNull { e ->
            usedBy(d, e).takeIf { it.isNotEmpty() }?.let { fs ->
                val to = if (e == Engine.OPENROUTER) e.label else e.label.replaceFirstChar(Char::lowercase)
                capped("Sent to $to: ", fs.map { it.title })
            }
        } + listOfNotNull(webPlugins.takeIf { it.isNotEmpty() }?.let { capped("Plugins send to web addresses: ", it) })
        return when {
            d.functions.isEmpty() -> (listOf("Choose engines in Functions to see what leaves this phone") + lines).joinToString("\n")
            lines.isEmpty() -> "Nothing leaves this phone"
            else -> lines.joinToString("\n")
        }
    }
}
