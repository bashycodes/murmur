package dev.murmur.data

import dev.murmur.core.CommitStatus
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** [fn] failed on [engine]; [reason] is a sentence to show, never the engine's own words. */
data class PlaceFailure(val fn: Fn, val engine: Engine, val reason: String, val atMs: Long)

/** The places off the phone that failed the last dictation. In memory only: a restart tries them again. */
class PlaceFailures {
    private val _speech = MutableStateFlow<PlaceFailure?>(null)
    val speech: StateFlow<PlaceFailure?> = _speech
    private val _cleanup = MutableStateFlow<PlaceFailure?>(null)
    val cleanup: StateFlow<PlaceFailure?> = _cleanup

    /**
     * A dictation (or a retry) ended as [row]; [hebrew] = it was sent as Hebrew, which has a place of its own. A
     * timeout says nothing about the place, and a failure on this phone or a place that is Off is not this class's.
     */
    fun after(d: DevSettings, row: HistoryRow, hebrew: Boolean, nowMs: Long) {
        if (row.isCommand) return
        val fn = if (hebrew) Fn.HEBREW_SPEECH else Fn.SPEECH
        place(d, fn)?.let { e ->
            if (row.status == CommitStatus.ERROR.name) {
                if (row.fallbackReason != FailReason.TIMEOUT) _speech.value = PlaceFailure(fn, e, row.fallbackReason ?: FailReason.OTHER, nowMs)
            } else if (row.route != null && row.finalText.isNotBlank()) _speech.clear(e) // no route: typed text an app sent to a plugin
        }
        place(d, Fn.CLEANUP)?.let { e ->
            if (row.status == CommitStatus.FORMATTED.name) _cleanup.clear(e)
            else if (row.status != CommitStatus.ERROR.name && row.fallbackReason?.startsWith(LLM_ERROR) == true) {
                val code = row.fallbackReason.removePrefix(LLM_ERROR).trim()
                val why = CloudText.hint(code) ?: "${e.inSentence} gave an error"
                if (code != "timeout") _cleanup.value = PlaceFailure(Fn.CLEANUP, e, why.replaceFirstChar(Char::uppercase) + ".", nowMs)
            }
        }
    }

    /** [engine] works again, or a job was moved away from it. */
    fun clear(engine: Engine) { _speech.clear(engine); _cleanup.clear(engine) }

    private fun MutableStateFlow<PlaceFailure?>.clear(e: Engine) { if (value?.engine == e) value = null }

    private fun place(d: DevSettings, f: Fn) = Functions.engine(d, f)?.takeIf { it != Engine.DEVICE && it != Engine.OFF }

    private companion object { const val LLM_ERROR = "llm_error:" }
}
