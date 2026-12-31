package dev.murmur.bubble

import dev.murmur.core.SessionRoute
import dev.murmur.core.TranslateOutcome
import dev.murmur.data.LanguageDefault
import dev.murmur.session.DictationHint
import dev.murmur.session.DictationState

/** "via phone | server | provider" for a live route that isn't the usual one, + why. */
object RouteLabel {
    /** D24: the server is unreachable and the phone model is loading on demand (audio is kept). */
    const val LOADING_PHONE_MODEL = "Loading phone model…"

    /** [usual]: the place chosen for speech, as [SessionRoute.engine] names it; running there without a hitch says nothing. */
    fun of(route: SessionRoute?, usual: String? = null, providerLabel: (String) -> String? = { null }): String? {
        val r = route ?: return null
        if (r.engine == usual && r.fallback == null && !r.loading) return null
        val base = when (r.engine) {
            "local" -> if (r.loading) r.loadingLabel ?: LOADING_PHONE_MODEL else "via phone"
            "remote" -> "via server"
            "cloud" -> {
                val name = r.provider?.let { providerLabel(it) ?: it } ?: "cloud"
                "via $name" + (r.model?.let { " ($it)" } ?: "")
            }
            else -> "via ${r.engine}"
        }
        return base + (r.fallback?.let { " · ${reason(it)}" } ?: "")
    }

    fun reason(fallback: String): String = when (fallback) {
        "connect_failed", "disconnected", "timeout" -> "server unreachable"
        "cert_untrusted" -> "certificate not trusted"
        "throttled" -> "too many wrong keys"
        "busy" -> "server busy"
        "auth_failed" -> "key rejected"
        "proto_mismatch" -> "server version differs"
        "circuit_open" -> "paused after failures"
        "server_not_configured" -> "no server set"
        "local_not_ready" -> "phone model not ready"
        "cloud_not_configured" -> "cloud not set up"
        "budget_exceeded" -> "cloud budget reached"
        "quota_exceeded" -> "cloud out of credits"
        "provider_error" -> "cloud error"
        else -> fallback.replace('_', ' ')
    }
}

/** The live-preview line next to the bubble: partial transcript, or a silence hint. */
object PreviewContent {
    const val MAX_CHARS = 140
    /** Lines a command's answer card shows before it is cut (Copy has all of it). */
    const val CARD_LINES = 12
    /** Read aloud: the card says so and shows the start of what is read. */
    const val READING_ALOUD = "Reading aloud"
    const val READING_CHARS = 80
    const val PAUSED = "Paused"

    /** [lead] and the start of [text] on one line (History uses it for a spoken command too). */
    fun reading(text: String, lead: String = READING_ALOUD): String {
        val t = text.trim().replace(Regex("\\s+"), " ")
        return "$lead: " + if (t.length > READING_CHARS) t.take(READING_CHARS).trimEnd() + "…" else t
    }
    /** D210: the ask-first card: which plugin, then what it would get. */
    fun confirm(k: DictationState.ErrorKind.PluginConfirm): String = "Send to ${k.name}?\n" + (k.pick?.let { noContact(it) } ?: k.text)
    /** D211: why a contact field has no contact to send to (two or more: the pick list asks instead). */
    fun noContact(p: DictationState.ErrorKind.ContactPick): String = when {
        p.failed -> "Couldn't read your contacts"
        p.denied -> "Allow Contacts to find ${p.spoken.ifBlank { p.field }}"
        p.spoken.isBlank() -> "No name heard for ${p.field}"
        else -> "No contact named ${p.spoken}"
    }
    /** D211: [p] shows as the tappable list beside the bubble rather than the card. */
    fun listed(p: DictationState.ErrorKind.ContactPick) = p.chosen == null && (p.matches.size > 1 || (p.denied && !p.failed))
    /** D211: the pick list's title. */
    fun whichContact(p: DictationState.ErrorKind.ContactPick): String = "Which ${p.spoken}?"
    const val CANT_HEAR = "Can't hear you. Check the microphone."
    const val NO_SPEECH = "No speech heard. Nothing was inserted."
    const val ONLY_FILLER = "Only filler words heard. Nothing was inserted."
    /** Command Mode: the bubble is listening for an instruction, not for text to type. */
    const val COMMAND_LISTENING = "Command: say what to do with the selection"
    const val COMMAND_WORKING = "Command: rewriting…"
    /** D90: the translation failed (no more specific reason); the dictation went in as said. */
    const val NOT_TRANSLATED = "Not translated. Typed as said."
    /** D90: the AI didn't answer in time; the dictation went in as said. */
    const val TRANSLATION_TIMED_OUT = "Translation timed out. Typed as said."
    /** D90: no server, cloud or phone model to translate with. */
    const val NO_AI_FOR_TRANSLATION = "No AI set up for translation."
    /** D90: no server or cloud could, so the phone's own model translated. */
    const val TRANSLATED_ON_DEVICE = "Translated on this phone: lower quality"
    /** Shown once, to someone who dictates but never held the bubble. */
    const val HOLD_FOR_MORE = "Hold for more. Tap to dictate."
    /** Shown once ([dev.murmur.session.DictationHint.CleanupTimedOut]); Windows' pill names its own page. */
    const val CLEANUP_TIMED_OUT = "AI cleanup timed out, rules used. To wait longer: Advanced › Give up on AI cleanup after"

    /** D167: "AI cleanup: the Murmur server failed — rules only" ([engine] = the core's `fallback_engine`); Windows' pill says the same. */
    fun cleanupFailed(engine: String): String = "AI cleanup: " + when (engine) {
        "local" -> "this phone"
        "server" -> "the Murmur server"
        else -> "the cloud"
    } + " failed — rules only"

    /**
     * D90: why a translation failed, by `TranslateError::kind()` ([target] = the language asked for;
     * [targetName] = the core's name for it, preferred so both shells name it alike, else named
     * here; [message] = the core's sentence for [TranslateOutcome.ENGINE]). The core's `TranslateError::notice` says the same; both are pinned by
     * crates/murmur-core/fixtures/translate/translate_results.json.
     */
    fun notTranslated(kind: String, target: String, targetName: String = "", message: String = ""): String = when (kind) {
        // D173: the engine failed; the core's sentence names it.
        TranslateOutcome.ENGINE -> "$message Typed as said."
        TranslateOutcome.NOT_TRANSLATED -> when {
            targetName.isNotBlank() -> "Couldn't translate to $targetName. Typed as said."
            target.isBlank() -> NOT_TRANSLATED
            else -> "Couldn't translate to ${LanguageDefault.name(target.substringBefore('-').substringBefore('_'))}. Typed as said."
        }
        TranslateOutcome.TIMEOUT -> TRANSLATION_TIMED_OUT
        TranslateOutcome.NO_LLM -> NO_AI_FOR_TRANSLATION
        else -> NOT_TRANSLATED
    }

    /** [card]: a command's answer, shown whole in a larger card instead of one clipped line. */
    data class Line(val text: String, val dim: Boolean, val card: Boolean = false)

    /**
     * [route]: the live session's [RouteLabel] ("via server") when it is worth saying, shown while recording / processing.
     */
    fun line(state: DictationState, partial: String?, hint: DictationHint?, enabled: Boolean, route: String? = null): Line? {
        // A command's answer is the card itself, whatever the live-preview setting.
        val answer = ((state as? DictationState.Error)?.kind as? DictationState.ErrorKind.CommandAnswer)?.text
        if (answer != null) return Line(answer, dim = false, card = true)
        val offered = ((state as? DictationState.Error)?.kind as? DictationState.ErrorKind.FailedToPaste)?.takeIf { it.show }
        if (offered != null) return Line(offered.text, dim = false, card = true)
        val failed = (state as? DictationState.Error)?.kind as? DictationState.ErrorKind.PluginFailed
        if (failed != null) return Line(failed.message, dim = false)
        val ask = (state as? DictationState.Error)?.kind as? DictationState.ErrorKind.PluginConfirm
        // D211: two or more matches, or no permission (a tap opens settings), show as the pick list instead.
        if (ask != null) return if (ask.pick?.let(::listed) == true) null else Line(confirm(ask), dim = false, card = true)
        val spoken = (state as? DictationState.Error)?.kind as? DictationState.ErrorKind.Speaking
        if (spoken != null) {
            // A missing voice ("No Hebrew voice installed") leads while the default one reads.
            val lead = if (spoken.paused) PAUSED else spoken.notice?.let { "$it · $READING_ALOUD" } ?: READING_ALOUD
            return Line(reading(spoken.text, lead), dim = false, card = true)
        }
        val live = state is DictationState.Recording || state is DictationState.Processing
        if (route != null && live) {
            val l = plain(state, partial, hint, enabled)
            return if (l == null) Line(route, dim = true) else l.copy(text = "$route · ${l.text}")
        }
        return plain(state, partial, hint, enabled)
    }

    private fun plain(state: DictationState, partial: String?, hint: DictationHint?, enabled: Boolean): Line? {
        when (hint) {
            DictationHint.NoSpeechDetected -> return Line(NO_SPEECH, dim = false)
            DictationHint.OnlyFiller -> return Line(ONLY_FILLER, dim = false)
            is DictationHint.NotTranslated -> return Line(notTranslated(hint.kind, hint.target, hint.targetName, hint.message), dim = false)
            DictationHint.TranslatedOnDevice -> return Line(TRANSLATED_ON_DEVICE, dim = false)
            DictationHint.HoldForMore -> return Line(HOLD_FOR_MORE, dim = false)
            DictationHint.CleanupTimedOut -> return Line(CLEANUP_TIMED_OUT, dim = false)
            is DictationHint.CleanupFailed -> return Line(cleanupFailed(hint.engine), dim = false)
            is DictationHint.PluginSent -> return Line(hint.message, dim = false)
            DictationHint.NoSpeechYet -> if (state is DictationState.Recording) return Line(CANT_HEAR, dim = false)
            null -> Unit
        }
        val command = (state as? DictationState.Recording)?.command == true || (state as? DictationState.Processing)?.command == true
        if (command) {
            // Always shown (the only cue that this is a command); the instruction itself only with the live preview on.
            val said = partial?.takeIf { enabled && it.isNotBlank() }?.let { "Command: " + tail(it, MAX_CHARS - 9) }
            return if (state is DictationState.Recording) Line(said ?: COMMAND_LISTENING, dim = false) else Line(COMMAND_WORKING, dim = true)
        }
        val plugin = (state as? DictationState.Recording)?.plugin ?: (state as? DictationState.Processing)?.plugin
        if (plugin != null) {
            // Always shown: the only cue that this dictation goes to a plugin, not the field.
            val said = partial?.takeIf { enabled && it.isNotBlank() }?.let { tail(it, MAX_CHARS - plugin.length - 3) }
            return if (state is DictationState.Recording) Line("$plugin ▸ ${said ?: "recording"}", dim = false)
            else Line("Sending to $plugin…", dim = true)
        }
        if (!enabled || partial.isNullOrBlank()) return null
        return when (state) {
            is DictationState.Recording -> Line(tail(partial), dim = false)
            is DictationState.Processing -> Line(tail(partial), dim = true)
            else -> null
        }
    }

    /** Keep the newest words: cut at a word boundary and prefix an ellipsis. */
    fun tail(text: String, max: Int = MAX_CHARS): String {
        val t = text.trim().replace(Regex("\\s+"), " ")
        if (t.length <= max) return t
        val cut = t.substring(t.length - max + 1)
        val sp = cut.indexOf(' ')
        return "…" + if (sp in 0..20) cut.substring(sp + 1) else cut
    }
}

/**
 * Where the preview window goes: above the bubble (below it when there's no room), aligned
 * to the bubble's docked side so it grows away from the screen edge.
 */
object PreviewPlacement {
    data class Place(val alignRight: Boolean, val x: Int, val y: Int)

    fun place(bubbleX: Int, bubbleY: Int, bubbleW: Int, bubbleH: Int, previewH: Int, screenW: Int, gapPx: Int, topMarginPx: Int): Place {
        val right = bubbleX + bubbleW / 2 > screenW / 2
        val above = bubbleY - gapPx - previewH
        val y = if (above >= topMarginPx) above else bubbleY + bubbleH + gapPx
        val x = if (right) maxOf(0, screenW - (bubbleX + bubbleW)) else maxOf(0, bubbleX)
        return Place(right, x, y)
    }
}
