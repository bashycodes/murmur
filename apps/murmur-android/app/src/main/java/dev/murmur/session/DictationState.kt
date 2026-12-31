package dev.murmur.session

import dev.murmur.core.CommitResult
import dev.murmur.core.MurmurCore

/** Microphone capture. [start] delivers frames on its own thread until [stop] (which drains the tail). */
interface AudioSource {
    fun start(onFrame: (ShortArray, Int) -> Unit): Boolean

    /** What the frames come from: "mic", or "wav" (debug "WAV as microphone"); debug log `source`. Read after [start]. */
    val source: String get() = "mic"

    /** Like [start]; [onError] runs once (capture thread) when the capture dies mid-session. */
    fun start(onFrame: (ShortArray, Int) -> Unit, onError: () -> Unit): Boolean = start(onFrame)

    fun stop()
}

/** May the transcript go into the field focused now? */
enum class InsertTarget {
    /** Same field as at dictation start (auto insert), or an allowed field (explicit paste). */
    OK,
    /** Focus moved to another app / field since the dictation started. */
    CHANGED,
    /** The focused field is protected (banking app, password / sensitive field, user denylist). */
    PROTECTED,
}

enum class FeedbackEvent {
    StartSound, StopSound, CancelHaptic, CapWarning, CapReached, NeedMicPermission, PasteRetryFailed, NoSpeech,
    /** Focus moved during the dictation; nothing was inserted (Paste puts it in the field focused now). */
    TargetChanged,
    /** The focused field is protected; nothing was inserted there. */
    TargetProtected,
    /** The microphone stopped delivering audio; what was heard is transcribed. */
    MicLost,
    /** Command Mode failed (refused field, no AI, timeout, …): error tone; the field was not touched. */
    CommandFailed,
}

/**
 * D35: a dictation's recording, kept for History's "Retry with current settings". [appCategory]
 * = the style bucket the dictation was sent with, so a retry styles it the same way.
 */
class Recording(val pcm: ShortArray, val appCategory: String?)

/**
 * D55: the speech engine is loading. A dictation records at once, holds its audio on the phone,
 * and [await] (suspending, cancellable) returns the engine once it is loaded, or throws
 * [dev.murmur.core.CoreException] when the load failed. [label] names the model for the bubble.
 */
class LoadWait(val label: String, val await: suspend () -> LoadedEngine)

/**
 * D55: the engine a [LoadWait] got. [phoneOnly]: the load was for the phone's speech model, so
 * the held audio is transcribed there and never sent to the server (owner decision);
 * otherwise (D24 on-demand route, server-only plan) the dictation starts on its normal route.
 */
class LoadedEngine(val core: MurmurCore, val phoneOnly: Boolean)

/** D35: what History's "Retry with current settings" produced. `language` = what the recording was sent as (null = Automatic). */
sealed interface RetryOutcome {
    /** D131: [level] / [style] = the wire names the retry was sent with. */
    data class Done(val result: CommitResult, val level: String? = null, val style: String? = null, val language: String? = null) : RetryOutcome
    /** [reason]: the engine's failure as a sentence to keep ([dev.murmur.data.FailReason]); null = no engine failed. */
    data class Failed(val message: String, val reason: String? = null, val language: String? = null) : RetryOutcome
}

/** Transient hint shown next to the bubble (live preview line). */
sealed interface DictationHint {
    /** Recording, but nothing above the speech threshold for 3 s: "Can't hear you". */
    data object NoSpeechYet : DictationHint
    /** The core returned EMPTY (silence gate / blank ASR): nothing was inserted. */
    data object NoSpeechDetected : DictationHint
    /** EMPTY with `empty_reason = only_filler`: only "um"/"uh" was heard. */
    data object OnlyFiller : DictationHint
    /**
     * D90: the translation failed, so the dictation was typed as said. [kind] =
     * `TranslateError::kind()` (the bar says why, [dev.murmur.bubble.PreviewContent.notTranslated]);
     * [target] = the language asked for ("" = unknown); [targetName] = the core's name for it ("" =
     * name it here).
     */
    data class NotTranslated(val kind: String, val target: String = "", val targetName: String = "", val message: String = "") : DictationHint
    /** D90: no server or cloud could, so the phone's own model translated (lower quality). */
    data object TranslatedOnDevice : DictationHint
    /** Once ever: a hold offers more than a tap. */
    data object HoldForMore : DictationHint
    /** Once ever: the AI cleanup timed out, the rules' text was inserted; a longer "Give up on AI cleanup after" can help. */
    data object CleanupTimedOut : DictationHint
    /** D167: AI cleanup's one engine failed ([engine] = `local` | `server` | `cloud`); the rules' text was inserted. */
    data class CleanupFailed(val engine: String) : DictationHint
    /** A plugin's webhook took it: [message] = "Sent to Notes". */
    data class PluginSent(val message: String) : DictationHint
}

/** Idle → Ready → Recording(hold|tap) → Processing → Ready | Error. */
sealed interface DictationState {
    /** No allowed field focused: bubble hidden. */
    data object Idle : DictationState
    data object Ready : DictationState
    /**
     * [command] = Command Mode: the speech is an instruction for the selection, not text to type.
     * [plugin] = the name of the plugin the dictation goes to (null = typed as usual).
     */
    data class Recording(val hold: Boolean, val startedAt: Long, val command: Boolean = false, val plugin: String? = null) : DictationState
    data class Processing(val hold: Boolean, val since: Long, val command: Boolean = false, val plugin: String? = null) : DictationState
    data class Error(val kind: ErrorKind) : DictationState

    sealed interface ErrorKind {
        /** [show]: the text wasn't seen yet (a failed dictation that worked when tried again), so the card shows it. */
        data class FailedToPaste(val text: String, val show: Boolean = false) : ErrorKind
        data object FailedToTranscribe : ErrorKind
        data object MicUnavailable : ErrorKind
        data class EngineUnavailable(val message: String) : ErrorKind
        /**
         * The speech model is still loading ([message] names it). Not a failure: it clears once the
         * engine settles ([DictationController.engineSettled]); a tap checks again.
         */
        data class EngineLoading(val message: String) : ErrorKind
        /** Command Mode produced nothing to write ([message] says why); the field is unchanged. */
        data class CommandFailed(val message: String) : ErrorKind
        /**
         * Command Mode answered a question about the selection: the bubble's card shows [text]
         * (copy or dismiss); the field is unchanged. Not a failure: no error tone.
         */
        data class CommandAnswer(val text: String) : ErrorKind
        /**
         * A plugin's output failed ([message]: "Webhook failed (HTTP 500)"): round Send again (the same
         * [send], so the same body), Copy (its text) and Dismiss, like a failed paste.
         */
        data class PluginFailed(val message: String, val send: dev.murmur.data.PluginSend) : ErrorKind
        /**
         * D210: ask before sending to plugin [name]: the card shows [text] (the AI's fields, else the
         * cleaned text) with Send and Cancel; nothing has run yet. Not a failure: no error tone. [label] = the
         * Processing label to show after Send ("Auto → Notes" for an Auto pick, else [name]).
         */
        data class PluginConfirm(val text: String, val name: String, val label: String = name, val pick: ContactPick? = null) : ErrorKind {
            /** D21: [text] is the dictation, [pick] holds contacts: never printed. */
            override fun toString() = "PluginConfirm(name=$name)"
        }
        /**
         * D211: contact field [field]'s spoken name [spoken] found no single contact: [matches] to tap one
         * of (≥ 2; none = "No contact named …"), [denied] (no Contacts permission) or [failed] (the contacts
         * couldn't be read). No Send until one is picked; [chosen] = the tapped match's index.
         */
        data class ContactPick(
            val field: String, val spoken: String, val matches: List<dev.murmur.data.Contact>, val denied: Boolean = false, val chosen: Int? = null,
            val failed: Boolean = false,
        )
        /**
         * Read aloud: the selection [text] is being spoken ([paused]: held, Resume goes on); the card
         * shows its start, Pause/Resume and Stop, and [notice] when the voice it wanted is missing ("No
         * Hebrew voice installed": the default voice reads). The field is unchanged. Not a failure: no error tone.
         */
        data class Speaking(val text: String, val paused: Boolean = false, val notice: String? = null) : ErrorKind
    }
}
