package dev.murmur.data

import dev.murmur.core.ServerModelNames
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn

/**
 * The one answer to "what runs this?", read from the Functions map (D178, D193):
 * the Settings rows, the setup's microphone text, Privacy & backup and About Murmur all use it, so
 * no two screens disagree. A function with no choice reads as [Engine.OFF].
 */
object FunctionStatus {
    private fun engine(d: DevSettings, f: Fn) = Functions.engine(d, f) ?: Engine.OFF
    /** Without a choice of its own the router sends Hebrew where Speech to text goes. */
    private fun hebrew(d: DevSettings) = Functions.engine(d, Fn.HEBREW_SPEECH) ?: engine(d, Fn.SPEECH)

    /** [f]'s engine and, where known, its model: "OpenRouter · gemma-4-31b-it", "Murmur server · Parakeet", "Off". */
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

    /**
     * Where speech becomes text, and Hebrew's place when it differs. Only where it goes: what Murmur keeps is
     * [recordingsKept], and a third party's storage is never promised.
     */
    fun speechGoes(d: DevSettings): String {
        fun line(f: Fn) = when (val e = engine(d, f)) {
            Engine.OFF -> "${f.title} is off."
            Engine.DEVICE -> "${if (f == Fn.SPEECH) "Speech" else f.title} stays on this phone."
            else -> "${if (f == Fn.SPEECH) "Speech" else f.title} is sent to ${e.inSentence}."
        }
        val speech = line(Fn.SPEECH)
        return if (hebrew(d) == engine(d, Fn.SPEECH)) speech else speech + " " + line(Fn.HEBREW_SPEECH)
    }

    /** The recordings Murmur itself keeps ([RetryLogic.keepsRecording]); [debugAudio] = [dev.murmur.MurmurApp.debugAudioKept]. */
    fun recordingsKept(s: Settings, debugAudio: Boolean): String {
        val n = if (s.retention.stores) RetryLogic.keepOf(s.retryAudioKeep) else 0
        val kept = when (n) {
            0 -> if (debugAudio) "only debug audio" else return "Murmur keeps no recordings."
            1 -> "the newest recording"
            else -> "the newest $n recordings"
        }
        return "Murmur keeps $kept${if (debugAudio && n > 0) " and debug audio" else ""} on this phone."
    }

    /** The setup's microphone text: [speechGoes] and [recordingsKept], shorter when Hebrew speech has a place of its own, so it stays one line. */
    fun mic(d: DevSettings, s: Settings, debugAudio: Boolean): String {
        val (speech, hebrew) = engine(d, Fn.SPEECH) to hebrew(d)
        val kept = recordingsKept(s, debugAudio)
        return if (speech == hebrew) (if (speech == Engine.OFF) "" else speechGoes(d) + " ") + kept
        else "Speech: ${speech.label}. Hebrew: ${hebrew.label}. " + kept.replace(" on this phone.", ".")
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

    /** A line of [leaves], and what it comes from: the first of its jobs, or the plugins. */
    data class Leaves(val text: String, val job: Fn? = null, val plugins: Boolean = false)

    /**
     * Privacy & backup: what leaves the phone, one line per engine ("Sent to OpenRouter: AI cleanup
     * and Commands & plugins"; speech alone: "Speech is sent to the Murmur server.") and one for [webPlugins] ("Plugins send to web addresses: Tasks").
     * "Nothing leaves this phone" only when every function is chosen and runs here (or is off) and no
     * such plugin is on. With no choices yet (an unmigrated map) the router still uses the old
     * settings, so it says nothing either way. Read aloud on This phone uses the phone's text-to-speech
     * engine, which may itself use the network; that is the phone's setting, not Murmur's.
     */
    fun leaves(d: DevSettings, webPlugins: List<String> = emptyList()): List<Leaves> {
        val lines = listOf(Engine.SERVER, Engine.OWN_AI, Engine.OPENROUTER).mapNotNull { e ->
            val fs = usedBy(d, e)
            val text = when {
                fs.isEmpty() -> return@mapNotNull null
                fs == listOf(Fn.HEBREW_SPEECH) -> "Hebrew speech is sent to ${e.inSentence}."
                fs - Fn.HEBREW_SPEECH == listOf(Fn.SPEECH) -> "Speech is sent to ${e.inSentence}."
                else -> capped("Sent to ${e.inSentence}: ", fs.map { it.title })
            }
            Leaves(text, fs.first())
        } + listOfNotNull(webPlugins.takeIf { it.isNotEmpty() }?.let { Leaves(capped("Plugins send to web addresses: ", it), plugins = true) })
        return when {
            d.functions.isEmpty() -> listOf(Leaves("Pick where things run in Settings")) + lines
            lines.isEmpty() -> listOf(Leaves("Nothing leaves this phone"))
            else -> lines
        }
    }
}
