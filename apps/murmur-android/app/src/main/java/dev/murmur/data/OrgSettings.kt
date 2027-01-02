package dev.murmur.data

import dev.murmur.core.CleanupLevel
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import org.json.JSONArray
import org.json.JSONObject

/**
 * The organization setup's entries (docs/server-setup.md) in this app's settings (D225). Whether
 * they go in, and which engine choices change, the native library decides ([dev.murmur.admin.OrgSetup]).
 * What only a PC has is left out: the meeting entries, a speech model on the AI server.
 */
object OrgSettings {
    /** [notes]: a line each on what the person still has to do. [ask]: functions the setup puts on OpenRouter, each waits for a yes. */
    data class Applied(val dev: DevSettings, val settings: Settings, val notes: List<String>, val ask: List<Fn>)

    /** The engines this app has for each function, for the native `next` call. */
    fun runs(): JSONObject = JSONObject().apply {
        for (f in Fn.entries) if (f != Fn.CALLS) put(f.wire, JSONArray(Functions.offered(f).map { it.wire }))
    }

    /** [org]'s entries over [d0] and [s0]; a missing entry leaves its setting alone. [engines] = the choices to change. */
    fun apply(d0: DevSettings, s0: Settings, setup: Functions.Setup, org: JSONObject, engines: Map<Fn, Engine>, nowMs: Long): Applied {
        // First every function gets a choice, from the settings as they were: once one has, the
        // others would count as off (D178), and the setup may name only one.
        var d = d0.copy(functions = Functions.migrate(d0, s0, setup))
        var s = s0
        org.optJSONArray("languages")?.let { a ->
            // One language setting here: several (or none) = Automatic.
            val only = if (a.length() == 1) a.optString(0) else ""
            s = s.copy(language = only.takeIf { it in LanguageDefault.WHISPER_LANGUAGES } ?: Settings.LANGUAGE_AUTO)
        }
        val ai = org.optJSONObject("ai") ?: JSONObject()
        fun model(k: String) = ai.optString(k).ifEmpty { null }
        model("chat_model")?.let { m -> d = CloudPage.withCustom(d) { copy(model = m) } }
        if (ai.has("timeout_ms")) {
            s = s.copy(llmTimeoutMs = ai.getLong("timeout_ms"))
            d = CloudPage.withCleanupTimeouts(d, s.llmTimeoutMs)
        }
        model("voice_model")?.let { m ->
            // The voice was the old model's.
            if (m != s.readAloudServerModel) s = s.copy(readAloudServerModel = m, readAloudServerVoice = "")
        }

        // Only the model: consent, privacy and sort stay the person's.
        org.optJSONObject("openrouter")?.optString("cleanup_model")?.ifEmpty { null }
            ?.let { d = CloudPage.withModel(d, CloudCatalog.Use.CLEANUP, it) }
        org.optJSONObject("android")?.let { o ->
            s = s.copy(
                bubbleScale = if (o.has("bubble_size")) Settings.bubbleScaleOf(o.getInt("bubble_size") / 100f) else s.bubbleScale,
                shrinkToDot = o.optBoolean("shrink_to_dot", s.shrinkToDot),
                theme = AppTheme.fromKey(o.optString("theme", s.theme.key)),
                keepBothLanguages = o.optBoolean("keep_both_languages", s.keepBothLanguages),
                capMinutes = o.optInt("max_dictation_minutes", s.capMinutes),
                retryAudioKeep = o.optInt("keep_recordings", s.retryAudioKeep),
            )
        }

        // A function goes on this phone also before its model is here: the model comes next, or a line says what to add.
        val asIfHere = setup.copy(phoneSpeech = true, hebrewModel = true, phoneAi = true)
        val ask = ArrayList<Fn>()
        val missing = LinkedHashMap<Engine, ArrayList<Fn>>()
        fun pick(f: Fn, e: Engine) {
            when (val o = Functions.set(d, s, asIfHere, f, e, confirmed = false, nowMs)) {
                is Functions.Outcome.Done -> { d = o.change.dev; s = o.change.settings }
                is Functions.Outcome.Confirm -> ask += f
                is Functions.Outcome.Refused -> missing.getOrPut(e) { ArrayList() }.add(f)
            }
        }
        val level = CleanupLevel.entries.firstOrNull { it.wire == org.optString("cleanup_level") }
        for ((f, e) in engines.toSortedMap()) if (!(f == Fn.CLEANUP && level == CleanupLevel.NONE)) pick(f, e)
        // No strength "none" here: AI cleanup is off instead.
        if (level == CleanupLevel.NONE) pick(Fn.CLEANUP, Engine.OFF) else if (level != null) s = s.copy(cleanup = level)
        d = CloudPage.implyOwnServerConsent(d, setup.ownAiKey, nowMs)

        val notes = ArrayList<String>()
        missing[Engine.OPENROUTER]?.let { notes += "Add an OpenRouter key in Settings › Engines for: ${titles(it)}." }
        missing[Engine.OWN_AI]?.let {
            val why = if (d.cloud.customCleanup.baseUrl.isBlank()) "The server names no AI server this phone can use" else "The setup names no AI model"
            notes += "$why. Ask your admin; not set up yet: ${titles(it)}."
        }
        if (Engine.OWN_AI in d.functions.values && !(setup.ownAiKey && d.cloud.customCleanup.consentOk)) {
            notes += "If your AI server needs a key, add it in Settings › Engines."
        }
        return Applied(d, s, notes, ask)
    }

    /** The models this phone lacks for speech and for what [org] puts on it, but not for the functions whose model setup still gets ([coming]). */
    fun phoneNotes(d: DevSettings, setup: Functions.Setup, org: JSONObject, coming: Set<Fn>): List<String> {
        val named = Functions.fromJson(org.optJSONObject("engines")).filterValues { it == Engine.DEVICE }.keys
        val here = named + Fn.SPEECH - coming
        val lacking = here.filter { d.functions[it] == Engine.DEVICE && Functions.missing(d, setup, it, Engine.DEVICE) != null }.sorted()
        return if (lacking.isEmpty()) emptyList() else listOf("Add a model in Settings › Engines › This phone for: ${titles(lacking)}.")
    }

    private fun titles(f: List<Fn>) = f.joinToString(", ") { it.title }
}
