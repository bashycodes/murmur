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

    /** Permissions' mic row: where speech becomes text, from Speech to text's engine. */
    fun mic(d: DevSettings, keepDebugAudio: Boolean): String {
        val where: String? = when (engine(d, Fn.SPEECH)) {
            Engine.DEVICE -> "Audio is turned into text on this phone"
            Engine.SERVER -> "Audio is turned into text on your server"
            Engine.OPENROUTER -> "Audio is turned into text by OpenRouter"
            Engine.OWN_AI, Engine.OFF -> null
        }
        return (where?.let { "$it; never stored" } ?: "Audio is never stored") + if (keepDebugAudio) " (except debug audio)" else ""
    }

    /**
     * Permissions' footer: what leaves the phone, per engine ("Sent to OpenRouter: AI cleanup and
     * Commands & plugins"), one line each. "Nothing leaves this phone" only when every function runs here (or is off).
     */
    fun leaves(d: DevSettings): String =
        listOf(Engine.SERVER, Engine.OWN_AI, Engine.OPENROUTER).mapNotNull { e ->
            usedBy(d, e).takeIf { it.isNotEmpty() }?.let { fs ->
                val to = if (e == Engine.OPENROUTER) e.label else e.label.replaceFirstChar(Char::lowercase)
                "Sent to $to: " + Prose.list(fs.map { it.title })
            }
        }.ifEmpty { listOf("Nothing leaves this phone") }.joinToString("\n")
}
