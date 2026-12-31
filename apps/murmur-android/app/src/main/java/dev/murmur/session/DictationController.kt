package dev.murmur.session

import dev.murmur.command.CommandRecord
import dev.murmur.command.CommandTarget
import dev.murmur.data.FailReason
import dev.murmur.data.PluginOutcome
import dev.murmur.data.PluginRow
import dev.murmur.data.PluginSend
import dev.murmur.data.PluginTrace
import dev.murmur.data.Plugins
import dev.murmur.core.CommandOutcome
import dev.murmur.core.TranslateOutcome
import dev.murmur.core.CommitResult
import dev.murmur.core.DEFAULT_MODEL_LANGUAGE
import dev.murmur.core.CommitStatus
import dev.murmur.core.CoreException
import dev.murmur.core.FieldContext
import dev.murmur.core.MurmurCore
import dev.murmur.core.PasteKey
import dev.murmur.core.PasteSegment
import dev.murmur.core.RouteDiag
import dev.murmur.core.RouterErrors
import dev.murmur.core.SessionConfig
import dev.murmur.core.SessionRoute
import dev.murmur.core.Timings
import dev.murmur.debug.DebugLogger
import dev.murmur.debug.DictationTrace
import dev.murmur.debug.InsertOutcome
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Platform-free dictation orchestrator: owns the state machine, the 5-min cap timer,
 * the processing timeout, the 500 ms toggle debounce and the hand-off to insertion.
 * Android specifics (FGS promotion, keep-alive arming, sounds) hang off [Host].
 *
 * Threading: every blocking core call (`startSessionInfo`, `commit`) runs on
 * [startDispatcher] / [commitDispatcher], never on the caller's (Main) thread. The mic starts
 * at once and the [StartGate] holds its frames until the session is up.
 */
class DictationController(
    private val scope: CoroutineScope,
    private val audio: AudioSource,
    private val host: Host,
    /** Loaded core; throws [CoreException] when the engine is unavailable. */
    private val core: () -> MurmurCore,
    /** Where the blocking `commit()` runs (Dispatchers.Default in the app). */
    private val commitDispatcher: CoroutineDispatcher,
    /** Read at each recording start, so a settings change applies to the next session. */
    var cap: SessionCap = SessionCap(),
    private val now: () -> Long,
    /**
     * Where the blocking `start_session` runs (Dispatchers.IO in the app: the server route
     * connects there). Unconfined = inline, for tests that need no thread hop.
     */
    private val startDispatcher: CoroutineDispatcher = Dispatchers.Unconfined,
    /** Epoch ms for the D21 debug trace's `ts` (the state machine itself runs on [now]). */
    private val wallClock: () -> Long = System::currentTimeMillis,
    /**
     * D55: asked when [core] says the speech model is loading. A [LoadWait] = record now
     * and transcribe on the phone once it is loaded; null = refuse the start.
     */
    private val loadWait: () -> LoadWait? = { null },
) {
    constructor(
        scope: CoroutineScope, audio: AudioSource, host: Host, core: () -> MurmurCore,
        commitDispatcher: CoroutineDispatcher, now: () -> Long,
    ) : this(scope, audio, host, core, commitDispatcher, SessionCap(), now)

    interface Host {
        fun feedback(e: FeedbackEvent)
        /** insertTextAndVerify (incl. clipboard fallback on failure). */
        suspend fun insert(text: String): Boolean
        /** Send Enter / Tab into the focused field after a text run (paste `segments`). */
        suspend fun sendKey(key: PasteKey): Boolean = false
        /** [outcome] = the [InsertOutcome] wire value this dictation ended with (History shows why). */
        fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?)

        /**
         * D35: [recordHistory] with the dictation's [recording] for Retry (null = not kept: off,
         * Command Mode, or a protected target). Must return at once.
         */
        fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?, recording: Recording?) =
            recordHistory(result, inserted, appId, outcome)

        /** D131: [recordHistory] with the cleanup [level] and [style] (wire names) the dictation was sent with. */
        fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?, recording: Recording?, level: String?, style: String?) =
            recordHistory(result, inserted, appId, outcome, recording)

        /** D35: keep this dictation's recording for Retry (read at record start). */
        fun keepRetryAudio(): Boolean = false
        fun hasMicPermission(): Boolean
        /** captureFieldSnapshot at dictation start (also pins the target field); null when extraction isn't allowed. */
        fun captureContext(): FieldContext?
        fun sessionConfig(): SessionConfig
        /** [sessionConfig] for a dictation in [language], whatever the settings and the keyboard say now. */
        fun sessionConfig(language: String): SessionConfig = sessionConfig()
        /** true at record start (promote FGS to microphone, arm keep-alive), false when audio stops. */
        fun onRecordingActive(active: Boolean)
        /** D19: trailing silence that ends a hands-free (tap) dictation, 300-10000 ms; null = never. */
        fun endpointSilenceMs(): Int? = null
        /**
         * Re-check the target right before inserting. [explicit] = the user pressed Paste
         * (any allowed field is fine); otherwise the field must still be the one pinned by
         * [captureContext], and it must still pass the banking / password / denylist guard.
         */
        fun insertTarget(explicit: Boolean): InsertTarget = InsertTarget.OK
        /**
         * D21: one trace per dictation outcome. Called on the controller's thread; must return at
         * once (the app enqueues it). Whatever it does or throws never changes the dictation.
         */
        fun onDictationTrace(trace: DictationTrace) = Unit

        /** Developer "Keep last dictation audio (debug)": copy this dictation's PCM (read at record start). */
        fun keepDictationAudio(): Boolean = false

        /**
         * Called with the dictation's 16 kHz mono PCM just before [onDictationTrace] when
         * [keepDictationAudio] was on (never for a cancelled dictation). Returns the saved file's
         * name for the trace's `audio` field, or null (not kept). Must return at once (enqueue).
         */
        fun onDictationAudio(trace: DictationTrace, pcm: ShortArray): String? = null

        /**
         * A transcript that did not go into the target ([outcome] = target_changed |
         * target_protected | paste_failed). D24 spirit (never lose a dictation): the app keeps it
         * recoverable beyond the bubble (tap-to-copy notification), because dismissing the bubble
         * or starting the next dictation drops the bubble's Paste. Must return at once.
         */
        fun onNotInserted(text: String, outcome: String) = Unit

        /**
         * Learn from my edits: every text run of [pasted] went into the field captured at start
         * ([context], null = none). [sentKey] = the plan pressed Enter (the field is likely
         * cleared). Must return at once (the app starts its watch in the background).
         */
        fun onInserted(pasted: String, context: FieldContext?, sentKey: Boolean) = Unit

        /** The text the bubble offered ([DictationState.ErrorKind.FailedToPaste]) went in with its ✓. Must return at once. */
        fun offerInserted() = Unit

        /**
         * Command Mode: read the focused field's text + selection, refusing password / sensitive
         * fields, banking apps and the denylist. Also pins the field for [insertTarget].
         */
        fun captureCommand(): CommandTarget = CommandTarget.Refused(CommandTarget.NO_FIELD_MESSAGE)

        /**
         * Command Mode: put [text] in place of [target]'s selection, keeping the text around it
         * (or at the cursor without a selection). False = nothing was changed.
         */
        suspend fun applyCommand(target: CommandTarget.Field, text: String): Boolean = false

        /** Command Mode history row (instruction, original, result). Must return at once. */
        fun recordCommand(record: CommandRecord) = Unit

        /** A start found the speech model still loading ([message] names it); every time, so each tap says so. */
        fun engineLoading(message: String) = Unit

        /** D58: the dictation language follows the keyboard (read at record start: keep the recording for [stopLanguage]). */
        fun followsKeyboard(): Boolean = false

        /**
         * D58: the dictation languages the keyboard gives now, at the stop, and where they came
         * from; null = not read (the start ones stand). Must return at once; no side effects.
         */
        fun stopLanguage(): StopLanguage? = null

        /** D58: the stop language differs from the start one: make the engine serve it (loads its model if needed). */
        fun prepareStopLanguage() = Unit

        /**
         * D119: the phone's language ID heard [language] (`he`, or `en` for the default model),
         * whose model is not loaded: remember it and start loading that model now (the loaded
         * engine is freed: one model in RAM). Called off the caller's thread.
         */
        fun languageDetected(language: String) = Unit

        /** True once ever: the first AI cleanup timeout shows [DictationHint.CleanupTimedOut]. */
        fun takeCleanupTimeoutHint(): Boolean = false

        /** D90: the language a translation types in; null = automatic (the other keyboard language). */
        fun translateTarget(): String? = null

        /** D90: the languages of the enabled keyboard subtypes (whisper codes), for the automatic target. */
        fun keyboardLanguages(): List<String> = emptyList()

        /**
         * Read aloud: speak [text] in [lang] (BCP-47, "" = unknown) on a voice installed on the
         * phone, at the saved speed and voice. [notice] gets a pill text when no voice for [lang] is
         * installed (the default one reads); [done] gets null once it finished, else why it could not
         * (pill text); neither after [stopSpeaking]. Must return at once.
         */
        fun speak(text: String, lang: String, notice: (String) -> Unit, done: (error: String?) -> Unit) = done(SPEAK_UNAVAILABLE)

        /** Read aloud: stop speaking now (nothing playing = nothing to do). */
        fun stopSpeaking() = Unit

        /** Read aloud: hold the voice ([paused]) or go on from the sentence it held in. */
        fun pauseSpeaking(paused: Boolean) = Unit

        /** Plugins: plugin [id] as saved now, if it runs on the phone (on, runnable); else null. */
        fun plugin(id: String): PluginRow? = null

        /** D170: the saved plugins block, which Auto picks from. */
        fun plugins(): String = ""

        /** Plugins: send to the plugin's output. Blocking for a webhook (runs on the commit dispatcher). */
        fun runPlugin(send: PluginSend): PluginOutcome = PluginOutcome.Failed(Plugins.GONE)

        /**
         * Plugins: before [p] records, the privacy sheet for its webhook host, if not yet accepted.
         * True = the sheet was opened instead (nothing records), so no trigger can skip it.
         */
        fun askPluginConsent(p: PluginRow): Boolean = false

        /** D157: [p]'s webhook host was accepted on the privacy sheet (or it has none). */
        fun pluginHostAccepted(p: PluginRow): Boolean = false

        /** D157: the keyguard is up: a plugin's answer card must not draw over it. */
        fun screenLocked(): Boolean = false

        /** D157: plugin [name]'s answer waits for the unlock; a lock-screen-private notice says so. Must return at once. */
        fun pluginAnswerWaits(name: String) = Unit

        /** Plugins: Send again went through; the last "Plugin: failed" History row is now sent. */
        fun pluginResent() = Unit

        /** Plugins: [id] passed every check and starts recording now (the wheel's most-used count, D154). */
        fun pluginStarted(id: String) = Unit

        /** D180: Commands & plugins' engine on Settings → Functions (D178; Auto follows it), for History; null = unknown. */
        fun aiEngine(): String? = null

        /**
         * D211: before [p] records, the Contacts permission prompt when it has a contact field and the
         * prompt was never shown. True = the prompt was opened instead (nothing records).
         */
        fun askContacts(p: PluginRow): Boolean = false

        /** D211: every phone number in the phone's contacts, or null without the Contacts permission; throws when they can't be read. Blocking. */
        fun contacts(): List<dev.murmur.data.Contact>? = null
    }

    /** D58: [languages] in the [SessionConfig.languages] shape; [source] = debug log `language_source`. */
    data class StopLanguage(val languages: List<String>, val source: String)

    /** What the debug trace needs from the dictation's start. */
    private data class TraceStart(
        val wallMs: Long, val hold: Boolean, val appId: String?, val language: String? = null,
        /** D27: the style sent for the target's bucket (debug log `style`). */
        val style: String? = null,
        /** [AudioSource.source] of this dictation (debug log `source`: mic | wav). */
        val source: String? = null,
        /** Command Mode (debug log `mode` = command). */
        val command: Boolean = false,
        /** A plugin run (debug log `mode` = plugin; the plugin and its URL are never logged, D21). */
        val plugin: Boolean = false,
        /** D58: the language read at the stop ("auto" = none forced); null = not read. */
        val stopLanguage: String? = null,
        /** D58: where [stopLanguage] came from (debug log `language_source`); null = the host's. */
        val languageSource: String? = null,
    )

    companion object {
        /** Read aloud asked for with nothing selected: nothing is spoken. */
        const val SELECT_TO_SPEAK = "Select text to read aloud"
        /** Read aloud on a host without a player. */
        const val SPEAK_UNAVAILABLE = "Read aloud isn't available"
        const val TOGGLE_DEBOUNCE_MS = 500L
        const val PROCESSING_TIMEOUT_MS = 20_000L

        /**
         * The dictation's limit with AI cleanup › Give up after at [llmTimeoutMs]: a longer wait than
         * the default may run on each of the three cleanup engines (phone, server, cloud), as on Windows.
         */
        fun processingTimeoutMs(llmTimeoutMs: Long) =
            PROCESSING_TIMEOUT_MS + 3 * (llmTimeoutMs - dev.murmur.data.Settings.ANDROID_LLM_TIMEOUT_MS).coerceAtLeast(0L)
        /** How often the preview tick polls the core (partial, endpoint, live route). */
        const val PARTIAL_POLL_MS = 250L
        const val NO_SPEECH_HINT_AFTER_MS = 3_000L
        const val HINT_MS = 2_500L
        /** A hint that never comes again. */
        const val ONCE_HINT_MS = 6_000L
        /** "Sent to <plugin>" is a confirmation, not something to read: shorter. */
        const val SENT_HINT_MS = 1_500L
        /** `Break` segment: let the app react (e.g. open an @-mention popup) before the next run. */
        const val BREAK_PAUSE_MS = 150L
        /**
         * Command Mode: the AI's budget after the instruction is transcribed (the core's own LLM
         * timeout is 25 s; an on-demand phone model load comes on top).
         */
        const val COMMAND_TIMEOUT_MS = 35_000L
        /** D90: the translation's budget after the dictation is transcribed (as Command Mode's). */
        const val TRANSLATE_TIMEOUT_MS = 35_000L
        /** D24: at most one server pre-warm per this interval (field focus can flap). */
        const val PREWARM_MIN_INTERVAL_MS = 20_000L
        /** D35: a retry transcribes a whole recording again (up to the cap) after the user asked: more room than a dictation. */
        const val RETRY_TIMEOUT_MS = 90_000L
        /** D35: samples per push when a recording is fed back (100 ms, like the microphone). */
        const val RETRY_CHUNK = 1600
        /**
         * D58: the whole budget of a re-run in the stop language, from the stop: a model load
         * (at most [LOAD_WAIT_MS], leaving [PROCESSING_TIMEOUT_MS]) plus the transcription (at
         * most [RETRY_TIMEOUT_MS]).
         */
        const val RERUN_TIMEOUT_MS = 150_000L

        /** D119: the debug line's `language_source` when the phone's language ID chose the language. */
        const val LID_SOURCE = "lid"

        /**
         * D55: the longest a dictation waits for the speech model (an unload wait of up to 30 s,
         * then a cold Hebrew + LLM load of about a minute on the phone). A recording still
         * waiting then stops and goes to History's Retry (D35).
         */
        const val LOAD_WAIT_MS = 150_000L
        /** D55: audio held while waiting: [LOAD_WAIT_MS] plus 5 s for the start (~5 MB of PCM). */
        const val LOAD_HOLD_SAMPLES = ((LOAD_WAIT_MS + 5_000L) / 1000L * SAMPLE_RATE).toInt()
        const val LOAD_TIMEOUT = "The speech model took too long to load. Try again."
        /** How a load failure of the phone's model starts; its detail may follow. */
        const val PHONE_LOAD_FAILED = "The phone speech model did not load"

        /** The router kind of a commit ERROR: a lockout by its route's fallback code (D112), else by the error's prefix. */
        fun commitKind(r: CommitResult): String? =
            if (r.route?.fallback == RouterErrors.THROTTLED) RouterErrors.THROTTLED else CoreException.kindOf(r.error)

        /** A commit ERROR caused by the router (both engines off, server-only and unreachable). */
        fun routerFailure(r: CommitResult, kind: String? = commitKind(r)): String? {
            if (kind == null || kind !in RouterErrors.KINDS) return null
            return RouterErrors.userMessage(kind, r.error ?: kind)
        }

        /** The History result of a dictation that [e] ended before its commit ([msg] = what the bubble says). */
        private fun failed(e: CoreException, msg: String) =
            CommitResult(CommitStatus.ERROR, error = msg, fallbackReason = FailReason.of(e.kind, e.message))

        /** ERROR `cancelled` = the dictation was dropped on purpose; nothing to insert or report. */
        fun isCancelled(r: CommitResult) = r.status == CommitStatus.ERROR && r.error?.trim() == "cancelled"
    }

    private val _state = MutableStateFlow<DictationState>(DictationState.Idle)
    val state: StateFlow<DictationState> = _state
    private val _level = MutableStateFlow(0f)
    val level: StateFlow<Float> = _level
    private val _partial = MutableStateFlow<String?>(null)
    /** Latest live-preview text while recording / processing (only with `partialIntervalMs`). */
    val partial: StateFlow<String?> = _partial
    private val _route = MutableStateFlow<SessionRoute?>(null)
    /** Route of the live session ("via phone | server | provider"), updated on failover; null when idle. */
    val route: StateFlow<SessionRoute?> = _route
    private val _hint = MutableStateFlow<DictationHint?>(null)
    val hint: StateFlow<DictationHint?> = _hint
    private var pollJob: Job? = null
    private var hintJob: Job? = null
    private val silence = SilenceTracker()

    private var fieldFocused = false
    private var lastToggleAt = Long.MIN_VALUE / 2
    private var capJob: Job? = null
    private var processingJob: Job? = null
    private var processingCore: MurmurCore? = null
    private var session: MurmurCore? = null
    /** Completes with the engine once the session started (null: start failed or the dictation was dropped). */
    private var started: Deferred<MurmurCore?>? = null
    /** D55: the dictation's wait for the speech model; cancelled with the dictation. */
    private var loadJob: Job? = null
    /** D55: the dictation recording (or stopped) while its engine loads; null once it started. */
    private var waiting: Waiting? = null
    /** D55: how long the dictation waited for the model (debug log `load_wait_ms`). */
    private var loadWaitMs: Long? = null

    /**
     * D55: a dictation waiting for [wait]. [endpointing]: still recording with no engine to
     * endpoint it, so its own silence endpoint applies. [recording]: set once it stopped, so a
     * failed load keeps it for History's Retry (D35); [dictation] = not a command.
     */
    private class Waiting(val wait: LoadWait, val dictation: Boolean) {
        @Volatile var endpointing = true
        var recording: Recording? = null
    }
    private var sessionAppId: String? = null
    private var sessionContext: FieldContext? = null
    /** Bumped by every start / cancel: late frames, start results and mic errors of an older dictation are ignored. */
    @Volatile private var generation = 0L
    /** Generation whose mic frames are accepted; 0 once its audio stopped (no stale tail). */
    @Volatile private var liveFrames = 0L
    private val meter = LevelMeter()
    private var traceStart: TraceStart? = null
    /** "Keep last dictation audio (debug)" or D35 Retry: this dictation's PCM; null when neither keeps it. */
    private var capture: PcmCapture? = null
    /** The [capture] is for the debug log (else only for Retry). */
    private var captureDebug = false
    /** The [capture] is for Retry. */
    private var captureRetry = false
    /** D58: the language follows the keyboard: the [capture] is for a re-run in the stop language. */
    private var captureRelang = false
    /** D58: the config the dictation started with (the re-run takes it with the stop languages). */
    private var startCfg: SessionConfig? = null
    /**
     * D119: dictation [gen]'s session was dropped mid-recording because language ID heard
     * [heard], whose model was not loaded; the stop re-runs the recording in it (as D58). No
     * core endpoints that dictation any more, so a hands-free one ends on the silence here
     * while [endpointing] (as D55).
     */
    private class LidSwitch(val gen: Long, val heard: String) {
        @Volatile var endpointing = true
    }
    @Volatile private var lidSwitch: LidSwitch? = null

    /** A re-run in flight: the engine it runs on, its result, and the wait it gets. */
    private class Rerun(val core: MurmurCore, val pending: Deferred<CommitResult>, val budget: Long)
    /** D35: a History retry holds the core; no dictation starts meanwhile. */
    @Volatile var retrying = false
        private set
    /**
     * D58: a dictation's re-run in the stop language is being awaited; no dictation or retry
     * starts meanwhile. Cleared when the wait ends (result, timeout or X), not when the native
     * call returns: a hung call is abandoned and its late result dropped by the generation check.
     */
    @Volatile private var replaying = false

    /** D21: build + hand off the trace; never throws, never suspends. */
    private fun trace(
        start: TraceStart?, outcome: String, result: CommitResult? = null, stoppedAt: Long? = null,
        endpointWaitMs: Long? = null, liveRoute: SessionRoute? = null, error: String? = null,
        fallback: String? = null, cause: Throwable? = null, text: String? = null, pcm: ShortArray? = null,
        diag: RouteDiag? = null,
    ) {
        try {
            val s = start ?: return
            val t = result?.timings
            val trace = DictationTrace(
                    tsMs = s.wallMs, mode = if (s.command) "command" else if (s.plugin) "plugin" else if (s.hold) "hold" else "tap",
                    route = result?.route?.engine ?: liveRoute?.engine,
                    fallback = result?.route?.fallback ?: liveRoute?.fallback ?: fallback,
                    model = result?.route?.model ?: liveRoute?.model, language = s.stopLanguage ?: s.language,
                    startLanguage = s.language, stopLanguage = s.stopLanguage,
                    rttMs = result?.route?.rttMs,
                    audioMs = t?.audioMs, endpointWaitMs = endpointWaitMs, asrMs = t?.asrMs,
                    postMs = t?.let { it.llmMs + it.postprocessMs }, totalMs = t?.totalMs,
                    perceivedMs = stoppedAt?.let { now() - it },
                    waitMs = t?.waitMs, segments = t?.segments, preAsrMs = t?.preAsrMs, clientMs = result?.route?.clientMs,
                    connectMs = diag?.connectMs, localCold = diag?.localCold?.takeIf { it }, localLoadMs = diag?.localLoadMs,
                    target = s.appId?.ifEmpty { null }, insert = InsertOutcome(outcome),
                    raw = result?.asrText?.ifEmpty { null }, text = text ?: result?.typedText?.ifEmpty { null },
                    error = error ?: result?.error, stack = DebugLogger.stackOf(cause),
                    style = s.style, llm = dev.murmur.data.LlmOutcome.code(result),
                    speechMs = t?.speechMs, peakDbfs = t?.peakDbfs,
                    llmEngine = result?.route?.llmEngine ?: result?.llm?.engine, llmModel = result?.route?.llmModel ?: result?.llm?.model,
                    llmCostUsd = result?.route?.llmCostUsd ?: result?.llm?.costUsd, llmTtftMs = result?.llm?.ttftMs,
                    llmGenerationId = result?.llm?.generationId,
                    cleanupRoute = result?.route?.cleanupRoute, cloudFallback = result?.route?.cloudFallback,
                    fallbackDetail = result?.route?.fallbackDetail,
                    sttCostUsd = result?.route?.takeIf { it.engine == "cloud" }?.costUsd,
                    source = s.source, loadWaitMs = loadWaitMs, languageSource = s.languageSource,
                )
            val audioName = if (pcm == null || pcm.isEmpty()) null else try { host.onDictationAudio(trace, pcm) } catch (_: Throwable) { null }
            host.onDictationTrace(if (audioName != null) trace.copy(audio = audioName) else trace)
        } catch (_: Throwable) {
            // D21: logging never affects dictation.
        }
    }

    private fun restingState(): DictationState = if (fieldFocused) DictationState.Ready else DictationState.Idle

    fun onFieldFocusChanged(focused: Boolean) {
        fieldFocused = focused
        val s = _state.value
        when {
            s == DictationState.Idle || s == DictationState.Ready -> {
                _state.value = restingState()
                if (focused) prewarm()
            }
            // "Still loading" is no error to keep: without a field there is no bubble.
            s is DictationState.Error && s.kind is DictationState.ErrorKind.EngineLoading -> if (!focused) _state.value = restingState()
            else -> Unit // recording / processing / error survive focus changes
        }
    }

    private var lastPrewarmAt = Long.MIN_VALUE / 2

    /**
     * D24: the bubble is about to be used: open the server connection now so the handshake is
     * off the dictation's critical path (and a dead server opens the circuit, so the dictation
     * goes straight to the phone). Off the caller's thread; never affects dictation.
     */
    private fun prewarm() {
        val t = now()
        if (t - lastPrewarmAt < PREWARM_MIN_INTERVAL_MS) return
        lastPrewarmAt = t
        scope.launch(startDispatcher) {
            try { core().prewarm() } catch (_: Throwable) { }
        }
    }

    /** Tap (hold=false) or long-press start (hold=true). Debounced 500 ms. */
    fun toggle(hold: Boolean) {
        val t = now()
        if (t - lastToggleAt < TOGGLE_DEBOUNCE_MS) return
        lastToggleAt = t
        when (_state.value) {
            // A previous start still connecting (it was cancelled): one session start at a time.
            DictationState.Idle, DictationState.Ready, is DictationState.Error -> if (started?.isActive != true && !retrying && !replaying) start(hold)
            is DictationState.Recording -> stopAndSubmit()
            is DictationState.Processing -> Unit
        }
    }

    /**
     * Command Mode button: starts a hands-free command (the instruction ends on silence or ✓,
     * like a tap dictation), or stops one. Debounced with [toggle].
     */
    fun toggleCommand() {
        val t = now()
        if (t - lastToggleAt < TOGGLE_DEBOUNCE_MS) return
        when (_state.value) {
            DictationState.Idle, DictationState.Ready, is DictationState.Error -> {
                if (started?.isActive == true || retrying || replaying) return
                lastToggleAt = t
                when (val target = host.captureCommand()) {
                    is CommandTarget.Refused -> failCommand(target.message)
                    is CommandTarget.Field -> start(hold = false, command = target)
                }
            }
            is DictationState.Recording -> { lastToggleAt = t; stopAndSubmit() }
            is DictationState.Processing -> Unit
        }
    }

    /**
     * D90 Translate button: starts a hands-free dictation that is typed translated (it ends on
     * silence, ✓ or a second tap), or stops one. Debounced with [toggle].
     */
    fun toggleTranslate() {
        val t = now()
        if (t - lastToggleAt < TOGGLE_DEBOUNCE_MS) return
        when (_state.value) {
            DictationState.Idle, DictationState.Ready, is DictationState.Error -> {
                if (started?.isActive == true || retrying || replaying) return
                lastToggleAt = t
                start(hold = false, translate = true)
            }
            is DictationState.Recording -> { lastToggleAt = t; stopAndSubmit() }
            is DictationState.Processing -> Unit
        }
    }

    /**
     * Plugins: starts a hands-free dictation that goes to plugin [id]'s output (it ends on silence,
     * ✓ or a second call), or stops one. The plugin is read now and run by id at the end; one
     * deleted or changed meanwhile runs nothing (D124). Debounced with [toggle]. [app]: the automation
     * intent's label for the body's `app` (D157); null = the focused app.
     */
    fun startPlugin(id: String, app: String? = null) {
        val t = now()
        if (t - lastToggleAt < TOGGLE_DEBOUNCE_MS) return
        when (_state.value) {
            DictationState.Idle, DictationState.Ready, is DictationState.Error -> {
                if (started?.isActive == true || retrying || replaying) return
                lastToggleAt = t
                // D170: Auto picks its plugin after the dictation.
                val p = (if (id == Plugins.AUTO) Plugins.AUTO_ROW else runCatching { host.plugin(id) }.getOrNull()) ?: return failCommand(Plugins.GONE)
                if (p.sink == "webhook" && host.askPluginConsent(p)) return
                if (host.askContacts(p)) return
                if (p !== Plugins.AUTO_ROW) host.pluginStarted(p.id)
                pluginApp = app
                start(hold = false, plugin = p)
            }
            is DictationState.Recording -> { lastToggleAt = t; stopAndSubmit() }
            is DictationState.Processing -> Unit
        }
    }

    /**
     * The mode wheel with a selection (slice 11): read [text] aloud, as Command Mode's "read this" does.
     * Only from rest (Idle, Ready, an error card); a running dictation is left alone. True = it reads.
     */
    fun readAloud(text: String): Boolean {
        if (!resting()) return false
        lastToggleAt = now()
        stopSpeech()
        speak(text, "")
        return true
    }

    /**
     * The mode wheel with a selection (slice 11): send [text] to plugin [id] with no recording and no
     * cleanup (`text` = `raw`, the share target's send), [app] = the package it was selected in. The
     * AI step and the output run as after a dictation: Sent flash, card, or Send again / Copy / Dismiss.
     * [record] gets the History outcome. A paste plugin's answer replaces the selection (D187, D190: any plugin)
     * when [editable] and the focused field's selection is still exactly [text], else it shows in a card. True = it sends now (false: busy, refused, or
     * the privacy sheet opened instead).
     */
    fun sendText(id: String, text: String, app: String, editable: Boolean = false, record: (PluginSend, outcome: String, PluginTrace?) -> Unit): Boolean {
        if (!resting()) return false
        lastToggleAt = now()
        val p = runCatching { host.plugin(id) }.getOrNull() ?: run { failCommand(Plugins.GONE); return false }
        if (p.sink == "webhook" && host.askPluginConsent(p)) return false
        if (host.askContacts(p)) return false
        // Captured now, before the AI step: the field and its selection that the answer replaces (Command Mode's rules).
        // The wheel's selection is trimmed (SelectionRead); the field's own whitespace is put back round the answer.
        val target = if (editable && p.sink == "paste") (host.captureCommand() as? CommandTarget.Field)?.takeIf { it.selected?.trim() == text } else null
        stopSpeech()
        runText(p, text, app, target, record)
        return true
    }

    /** At rest and free to start: no dictation, start, retry or replay running; debounced with [toggle]. */
    private fun resting(): Boolean {
        val s = _state.value
        if (s != DictationState.Idle && s != DictationState.Ready && s !is DictationState.Error) return false
        return started?.isActive != true && !retrying && !replaying && now() - lastToggleAt >= TOGGLE_DEBOUNCE_MS
    }

    /**
     * D157 automation with text: no recording and no cleanup; [text] is both `text` and `raw`, and the
     * plugin's AI step (D156) and output run as after a dictation (bubble outcome, History row). Ignored while a dictation
     * records or processes. A webhook whose host was never accepted is refused, not asked about: the privacy
     * sheet's Send records, which this caller never asked for.
     */
    fun runPluginText(id: String, text: String, app: String) {
        when (_state.value) {
            is DictationState.Recording, is DictationState.Processing -> return
            else -> if (started?.isActive == true || retrying || replaying) return
        }
        val p = runCatching { host.plugin(id) }.getOrNull() ?: return failCommand(Plugins.GONE)
        if (p.sink == "webhook" && !host.pluginHostAccepted(p)) return failCommand(consentFirst(p))
        val result = CommitResult(CommitStatus.RAW_TRANSCRIPT, asrText = text, finalText = text, plainText = text)
        runText(p, text, app) { _, outcome, t -> host.recordHistory(result.copy(plugin = t), false, app.ifEmpty { null }, outcome) }
    }

    /**
     * Text without speaking (D157 automation, D160 wheel selection): [text] is both `text` and `raw`, then the
     * plugin's AI step and output run as after a dictation; [record] gets the History outcome.
     */
    private fun runText(
        p: PluginRow, text: String, app: String, replace: CommandTarget.Field? = null, record: (PluginSend, outcome: String, PluginTrace?) -> Unit,
    ) {
        host.pluginStarted(p.id)
        val gen = ++generation
        // The AI step runs as on the bubble; a paste plugin's answer replaces [replace]'s selection, else shows as a card (D164: its text field).
        val send = PluginSend(p.json, p.name, text, text, app, wallClock(), p.ai, confirm = p.confirm)
        traceStart = null // no dictation: an X here must not trace the last one again
        _state.value = DictationState.Processing(false, now(), plugin = p.name)
        val run = TraceRun().also { traceFor(it, p.name, p, null) }
        val output = Plugins.does(if (p.sink == "paste" && replace == null) p.copy(sink = "popup") else p)
        processingJob = scope.launch { runPlugin(send, gen, output, run, replace) { outcome, _ -> record(send, outcome, run.trace) } }
    }

    /** D157: a plugin answer that came while locked; [unlocked] shows it. */
    private var lockedAnswer: String? = null

    /** The user unlocked: show the answer card held back on the lock screen, if nothing else is on. */
    fun unlocked() {
        val text = lockedAnswer ?: return
        lockedAnswer = null
        when (_state.value) {
            DictationState.Idle, DictationState.Ready -> _state.value = DictationState.Error(DictationState.ErrorKind.CommandAnswer(text))
            else -> Unit
        }
    }

    private fun consentFirst(p: PluginRow) = "Run ${p.name} once from the bubble to allow ${p.host}"

    private var resending = false

    /** A failed plugin's Send again: the same body once more; the card stays until it goes through. */
    fun resendPlugin() {
        val s = _state.value as? DictationState.Error ?: return
        val k = s.kind as? DictationState.ErrorKind.PluginFailed ?: return
        if (resending) return
        resending = true
        scope.launch {
            // The History row keeps the first run's trace (D180): Send again traces nothing, so it never
            // touches a run's trace (a new dictation may already be running).
            val (send, out) = try { withContext(commitDispatcher) { sendOnce(k.send, null, null) } } finally { resending = false }
            if (_state.value !== s) return@launch
            when (out) {
                is PluginOutcome.Sent -> { host.pluginResent(); showHint(DictationHint.PluginSent(out.message)); _state.value = restingState() }
                is PluginOutcome.Failed -> _state.value = DictationState.Error(k.copy(message = out.message, send = send))
                // An AI step that failed before: its pop-up, or a paste plugin's text (the field is gone), shows now.
                is PluginOutcome.Popup -> { host.pluginResent(); _state.value = DictationState.Error(DictationState.ErrorKind.CommandAnswer(out.text)) }
                is PluginOutcome.Paste -> { host.pluginResent(); _state.value = DictationState.Error(DictationState.ErrorKind.CommandAnswer(out.text)) }
                else -> _state.value = restingState()
            }
        }
    }

    /** Command Mode outcome without text: error tone + the reason; the field is left as it was. */
    private fun failCommand(message: String) {
        host.feedback(FeedbackEvent.CommandFailed)
        _state.value = DictationState.Error(DictationState.ErrorKind.CommandFailed(message))
    }

    /** Finger lifted after a hold: always stop + submit (not debounced). Also the ✓ button. */
    fun release() {
        if (_state.value is DictationState.Recording) stopAndSubmit()
    }

    /** X button: discards a recording, or abandons processing (the core aborts the commit; late result dropped). */
    fun cancel() {
        if (_state.value is DictationState.Processing) {
            trace(traceStart, InsertOutcome.CANCELLED, liveRoute = _route.value)
            generation++
            waiting = null
            loadJob?.cancel(); loadJob = null
            processingJob?.cancel(); processingJob = null
            processingCore?.cancel(); processingCore = null
            _partial.value = null
            _route.value = null
            host.feedback(FeedbackEvent.CancelHaptic)
            _state.value = restingState()
            return
        }
        if (_state.value !is DictationState.Recording) return
        trace(traceStart, InsertOutcome.CANCELLED, liveRoute = _route.value)
        capture = null
        commandTarget = null
        translating = false
        plugin = null
        generation++
        // D55: stop waiting for the model (the load itself goes on); the held audio is dropped.
        waiting = null
        loadJob?.cancel(); loadJob = null
        endAudio()
        _partial.value = null
        _hint.value = null
        _route.value = null
        // Started: cancel it now. Still starting: the start sees the new generation and cancels itself.
        if (started?.isCompleted == true) session?.cancel()
        session = null
        host.feedback(FeedbackEvent.CancelHaptic)
        host.feedback(FeedbackEvent.StopSound)
        _state.value = restingState()
    }

    fun pasteRetry() {
        val s = _state.value
        if (s !is DictationState.Error || s.kind !is DictationState.ErrorKind.FailedToPaste) return
        val text = s.kind.text
        scope.launch {
            // An explicit paste may go into another field, never into a protected one.
            if (host.insertTarget(explicit = true) == InsertTarget.PROTECTED) {
                host.feedback(FeedbackEvent.TargetProtected)
                return@launch
            }
            if (host.insert(text)) { _state.value = restingState(); host.offerInserted() }
            else host.feedback(FeedbackEvent.PasteRetryFailed)
        }
    }

    /**
     * History → "Insert with the bubble": arm the bubble's ✓ insert ([pasteRetry]: the field
     * focused when ✓ is tapped, never a protected one) with a saved [text]. Only while resting,
     * so it never interrupts a dictation or replaces a pending not-inserted text.
     */
    fun offerInsert(text: String): Boolean {
        if (text.isBlank()) return false
        val s = _state.value
        if (s != DictationState.Idle && s != DictationState.Ready) return false
        _state.value = DictationState.Error(DictationState.ErrorKind.FailedToPaste(text))
        return true
    }

    /**
     * The engine finished loading: [failure] = why it failed, null = ready. A "still loading"
     * bubble goes back to rest (or shows the real error); any other state is left alone.
     */
    fun engineSettled(failure: String?) {
        val s = _state.value
        if (s !is DictationState.Error || s.kind !is DictationState.ErrorKind.EngineLoading) return
        _state.value = if (failure == null) restingState() else DictationState.Error(DictationState.ErrorKind.EngineUnavailable(failure))
    }

    fun dismissError() {
        if (_state.value !is DictationState.Error) return
        stopSpeech()
        _state.value = restingState()
    }

    /** Read aloud: Pause, or Resume when paused. Stop and a new start still stop it ([stopSpeech]). */
    fun togglePauseSpeech() {
        val k = (_state.value as? DictationState.Error)?.kind as? DictationState.ErrorKind.Speaking ?: return
        host.pauseSpeaking(!k.paused)
        _state.value = DictationState.Error(k.copy(paused = !k.paused))
    }

    /** Read aloud: silence the voice, and its card goes with it. */
    private fun stopSpeech() {
        host.stopSpeaking()
        if ((_state.value as? DictationState.Error)?.kind is DictationState.ErrorKind.Speaking) _state.value = restingState()
    }

    /**
     * D35 History "Retry with current settings": transcribe [pcm] again through the full
     * pipeline with the settings active now ([Host.sessionConfig]), styled for [ctx] (the
     * original app; no field text). Never inserts anything. Refused while a dictation records,
     * processes or starts, or another retry runs.
     *
     * [onBubble]: asked for on the bubble's error, so the bubble works on it (✕ drops it), waits for a model that
     * loads, and offers the text with ✓ ⧉ ✕, or shows the new error. [language]: the one it was spoken in; null = as
     * the next dictation.
     */
    suspend fun retry(pcm: ShortArray, ctx: FieldContext?, onBubble: Boolean = false, language: String? = null): RetryOutcome {
        if (retrying) return RetryOutcome.Failed(dev.murmur.data.RetryLogic.RUNNING)
        if (replaying) return RetryOutcome.Failed(dev.murmur.data.RetryLogic.BUSY)
        val s = _state.value
        if (s is DictationState.Recording || s is DictationState.Processing || started?.isActive == true) {
            return RetryOutcome.Failed(dev.murmur.data.RetryLogic.BUSY)
        }
        if (pcm.isEmpty()) return RetryOutcome.Failed(dev.murmur.data.RetryLogic.GONE)
        retrying = true
        val gen = if (onBubble) ++generation else generation
        try {
            if (!onBubble) return replayed(pcm, ctx, gen, language) { core() }
            traceStart = null // no dictation: an X here must not trace the last one again
            _state.value = DictationState.Processing(false, now())
            val out = replayed(pcm, ctx, gen, language) { engineForRetry(gen)?.also { processingCore = it } }
            if (generation != gen) return out
            processingCore = null
            _state.value = DictationState.Error(
                when (out) {
                    // Never over the keyguard, like a plugin's answer.
                    is RetryOutcome.Done -> DictationState.ErrorKind.FailedToPaste(out.result.typedText.ifBlank { out.result.historyText }, show = !host.screenLocked())
                    is RetryOutcome.Failed -> DictationState.ErrorKind.EngineUnavailable(out.message)
                },
            )
            return out
        } finally {
            retrying = false
            // It threw: the bubble must not go on working for ever.
            if (onBubble && generation == gen && _state.value is DictationState.Processing) _state.value = restingState()
        }
    }

    /** The engine for a retry on the bubble, once it is loaded; null = ✕ meanwhile. */
    private suspend fun engineForRetry(gen: Long): MurmurCore? {
        // A job of its own, so ✕ ([loadJob]) ends the wait at once.
        val wait = scope.async { runCatching { engineForStopLanguage(gen, now() + LOAD_WAIT_MS + PROCESSING_TIMEOUT_MS, swap = false) } }
        loadJob = wait
        val got = try { wait.await() } catch (e: CancellationException) { if (generation == gen) throw e else null }
        if (loadJob === wait) loadJob = null
        return got?.getOrThrow()?.core
    }

    /** [retry]'s work; [engine] null = dropped. */
    private suspend fun replayed(pcm: ShortArray, ctx: FieldContext?, gen: Long, spoken: String?, engine: suspend () -> MurmurCore?): RetryOutcome {
        val cfg = (if (spoken == null) host.sessionConfig() else host.sessionConfig(spoken))
            .copy(maxSamples = cap.maxSamples, endpointSilenceMs = null, partialIntervalMs = null)
        val language = cfg.languages.singleOrNull()
        val c = try {
            engine() ?: return RetryOutcome.Failed("Cancelled")
        } catch (e: CoreException) {
            return RetryOutcome.Failed(RouterErrors.userMessage(e.kind, e.message ?: "engine unavailable"), FailReason.of(e.kind, e.message), language)
        }
        // Not a child: a hung native call must be abandonable.
        val pending = CoroutineScope(commitDispatcher).async { replay(c, cfg, ctx, pcm, gen) { !isActive || generation != gen } }
        val r = try {
            withTimeoutOrNull(RETRY_TIMEOUT_MS) { pending.await() }
        } catch (e: CoreException) {
            val msg = RouterErrors.userMessage(e.kind, e.message ?: "start failed")
            return RetryOutcome.Failed(msg, FailReason.of(e.kind, e.message), language)
        }
        if (r == null) {
            pending.cancel()
            c.cancel()
            return RetryOutcome.Failed("No result after ${RETRY_TIMEOUT_MS / 1000} s")
        }
        if (isCancelled(r)) return RetryOutcome.Failed("Cancelled")
        if (r.status == CommitStatus.ERROR) {
            val routed = routerFailure(r)
            return RetryOutcome.Failed(routed ?: dev.murmur.data.RetryLogic.failure(r)!!, FailReason.of(commitKind(r), r.error), language)
        }
        dev.murmur.data.RetryLogic.failure(r)?.let { return RetryOutcome.Failed(it) }
        return RetryOutcome.Done(r, cfg.cleanupLevel.wire, cfg.styles.forCategory(ctx?.appCategory ?: "other").wire, language)
    }

    /**
     * D35 / D58: feeds a whole recording into a new session on [c] (100 ms chunks, like the
     * microphone) and commits; History's Retry and the re-run in the stop language. [stop] is
     * checked before the start, before every chunk and before the commit: once true the result
     * is `cancelled`, so nothing of it reaches a later dictation, and the session is cancelled
     * unless a dictation started since [gen] (the core is then that dictation's). Blocking: run it
     * on [commitDispatcher]. Throws the start's [CoreException].
     */
    private fun replay(
        c: MurmurCore, cfg: SessionConfig, ctx: FieldContext?, pcm: ShortArray, gen: Long,
        phoneOnly: Boolean = false, stop: () -> Boolean,
    ): CommitResult {
        val cancelled = CommitResult(CommitStatus.ERROR, error = "cancelled")
        // An abandoned replay that sees its stop late: the core may hold a newer dictation by now.
        fun abandon(): CommitResult {
            if (generation == gen) runCatching { c.cancel() }
            return cancelled
        }
        if (stop()) return cancelled
        if (phoneOnly) c.startSessionLocal(cfg) else c.startSessionInfo(cfg)
        ctx?.let(c::setContext)
        var i = 0
        while (i < pcm.size) {
            if (stop()) return abandon()
            val n = minOf(RETRY_CHUNK, pcm.size - i)
            c.pushAudio(pcm.copyOfRange(i, i + n), n)
            i += n
        }
        if (stop()) return abandon()
        return c.commit()
    }

    /** Command Mode target of the recording / processing command; null for a dictation. */
    private var commandTarget: CommandTarget.Field? = null

    /** D90: the recording / processing dictation is typed translated. */
    private var translating = false

    /** Plugins: the plugin the recording / processing dictation goes to; null = typed as usual. */
    private var plugin: PluginRow? = null

    /** D157: an automation call's `app` label for the body; null = the focused app. */
    private var pluginApp: String? = null

    /**
     * D180: what one plugin run did so far, saved with its History row ([recordHistory]). One per run, passed
     * along (never shared), so a late Send again or the next dictation can't write into it. [pasteStep] = a
     * paste plugin's output label: its paste is traced when the row is saved.
     */
    private class TraceRun {
        @Volatile var trace: PluginTrace? = null
        @Volatile var pasteStep: String? = null
    }

    /** [run]'s new trace for plugin [p] ([auto] = Auto's pick); the engine only when an AI step may run. */
    private fun traceFor(run: TraceRun, name: String, p: PluginRow?, auto: PluginTrace.Auto?) {
        run.pasteStep = p?.takeIf { it.sink == "paste" }?.let(Plugins::does)
        run.trace = PluginTrace(name, auto, if (auto != null || p?.ai?.isNotEmpty() == true) runCatching { host.aiEngine() }.getOrNull() else null)
    }

    /** [host]'s recordHistory with [run]'s trace (and a paste plugin's paste, unless a step already failed). */
    private fun recordHistory(run: TraceRun, result: CommitResult, inserted: Boolean, appId: String?, outcome: String?, recording: Recording?, level: String?, style: String?) {
        val t = run.trace?.let { t ->
            val paste = run.pasteStep?.takeIf { t.steps.all { it.ok } && t.auto?.error == null }
            if (paste == null) t else t.with(PluginTrace.Step(paste, inserted, error = if (inserted) null else dev.murmur.data.HistoryPages.reasonOf(outcome)))
        }
        host.recordHistory(if (t == null) result else result.copy(plugin = t), inserted, appId, outcome, recording, level, style)
    }

    /** Bubble everywhere: the dictation started with no field focused, so its text goes to the answer card. */
    private var noField = false

    private fun start(hold: Boolean, command: CommandTarget.Field? = null, translate: Boolean = false, plugin: PluginRow? = null) {
        // Read aloud: every dictation, command and translation starts here; the mic must never record the voice.
        stopSpeech()
        if (!host.hasMicPermission()) {
            host.feedback(FeedbackEvent.NeedMicPermission)
            return
        }
        // D55: while the speech model loads, record anyway and wait for it.
        var wait: LoadWait? = null
        val ready: MurmurCore? = try {
            core()
        } catch (e: CoreException) {
            if (e.kind == CoreException.KIND_LOADING) wait = try { loadWait() } catch (_: Exception) { null }
            if (wait == null) { refuseStart(hold, e); return }
            null
        }
        val lw = wait?.let { Waiting(it, dictation = command == null) }
        val handsFree = !hold
        val base = host.sessionConfig()
        val cfg = base.copy(
            maxSamples = cap.maxSamples,
            // D19: only hands-free sessions end themselves on silence; push-to-talk leaves it unset.
            endpointSilenceMs = if (handsFree) host.endpointSilenceMs() else null,
            // Command Mode: the instruction is transcribed as spoken (no cleanup; Windows does the same).
            // D90: so is a dictation to translate: the translation call cleans it too.
            rawMode = base.rawMode || command != null || translate,
        )
        val gen = ++generation
        // A command's field was read by captureCommand; its text is not dictation context.
        val ctx = if (command != null) null else host.captureContext()
        commandTarget = command
        translating = translate
        this.plugin = plugin
        noField = !fieldFocused
        sessionAppId = command?.appId ?: ctx?.appId
        sessionContext = ctx
        traceStart = TraceStart(
            wallClock(), hold, sessionAppId, cfg.languages.firstOrNull() ?: "auto",
            style = cfg.styles.forCategory(ctx?.appCategory ?: "other").wire,
            command = command != null,
            plugin = plugin != null,
        )
        session = ready
        waiting = lw
        loadWaitMs = null
        meter.reset()
        silence.reset()
        captureDebug = runCatching { host.keepDictationAudio() }.getOrDefault(false)
        captureRetry = command == null && runCatching { host.keepRetryAudio() }.getOrDefault(false)
        captureRelang = runCatching { host.followsKeyboard() }.getOrDefault(false)
        startCfg = cfg
        lidSwitch = null
        val pcmCapture = if (captureDebug || captureRetry || captureRelang) PcmCapture(cap.maxSamples.toInt()) else null
        capture = pcmCapture
        hintJob?.cancel(); _hint.value = null; _partial.value = null; _route.value = null
        // D55: up to the whole load wait is held (the wait gives up before the gate is full).
        val gate = if (lw != null) StartGate(LOAD_HOLD_SAMPLES) else StartGate()
        val endpointMs = cfg.endpointSilenceMs
        host.onRecordingActive(true)
        liveFrames = gen
        val ok = audio.start({ pcm, n ->
            if (liveFrames != gen) return@start // a late tail of a stopped or older dictation
            gate.push(pcm, n)
            pcmCapture?.append(pcm, n)
            _level.value = meter.update(pcm, n)
            silence.update(pcm, n)
            val h = _hint.value
            if (silence.heardSpeech) { if (h == DictationHint.NoSpeechYet) _hint.value = null }
            else if (h == null && silence.leadingSilenceMs >= NO_SPEECH_HINT_AFTER_MS) _hint.value = DictationHint.NoSpeechYet
            // D55: no engine to endpoint yet; a hands-free dictation ends on the same silence here.
            val switched = lidSwitch?.takeIf { it.gen == gen && it.endpointing }
            val selfEndpoint = (lw != null && lw.endpointing) || switched != null
            if (selfEndpoint && endpointMs != null && silence.heardSpeech && silence.trailingSilenceMs >= endpointMs) {
                lw?.endpointing = false
                switched?.endpointing = false
                scope.launch { if (generation == gen && _state.value is DictationState.Recording) stopAndSubmit() }
            }
        }, {
            scope.launch {
                if (generation == gen && _state.value is DictationState.Recording) {
                    host.feedback(FeedbackEvent.MicLost)
                    stopAndSubmit()
                }
            }
        })
        traceStart = traceStart?.copy(source = runCatching { audio.source }.getOrNull())
        if (!ok) {
            generation++
            waiting = null
            liveFrames = 0
            session = null
            capture = null
            commandTarget = null
            translating = false
            this.plugin = null
            host.onRecordingActive(false)
            trace(traceStart, InsertOutcome.START_FAILED, error = "microphone unavailable")
            _state.value = DictationState.Error(DictationState.ErrorKind.MicUnavailable)
            return
        }
        host.feedback(FeedbackEvent.StartSound)
        _state.value = DictationState.Recording(hold, now(), command = command != null, plugin = plugin?.name)
        // D55: the bubble names the model the recording waits for.
        if (lw != null) _route.value = SessionRoute("local", loading = true, loadingLabel = lw.wait.label)
        // The (possibly network-bound) start runs off the caller's thread; frames wait in the gate.
        started = scope.async(start = CoroutineStart.UNDISPATCHED) {
            val loaded = if (lw == null) null else awaitLoad(lw, gen) ?: return@async null
            val c = loaded?.core ?: ready!!
            val info = try {
                // D55: audio held for the phone's model is transcribed on the phone, never the server.
                withContext(startDispatcher) { if (loaded?.phoneOnly == true) c.startSessionLocal(cfg) else c.startSessionInfo(cfg) }
            } catch (e: CoreException) {
                if (generation == gen) failStart(e)
                return@async null
            }
            if (generation != gen) { c.cancel(); return@async null } // cancelled while connecting
            if (lw != null) {
                waiting = null
                if (_state.value is DictationState.Recording) session = c // X cancels it from now on
            }
            ctx?.let(c::setContext)
            // Off the caller's thread: up to [LOAD_HOLD_SAMPLES] of held audio replays here.
            if (lw == null) gate.open { pcm, n -> c.pushAudio(pcm, n) }
            else withContext(startDispatcher) { gate.open { pcm, n -> c.pushAudio(pcm, n) } }
            // D24: "Loading phone model…" while the router loads the on-device engine on demand.
            if (_route.value == null || lw != null) _route.value = info.route?.copy(loading = info.loading)
            c
        }
        val preview = cfg.partialIntervalMs != null
        pollJob = scope.launch {
            val c = started?.await() ?: return@launch
            while (generation == gen) {
                delay(PARTIAL_POLL_MS)
                if (generation != gen || _state.value !is DictationState.Recording) break
                val p = c.poll()
                if (preview) p.partial?.takeIf { it.isNotBlank() }?.let { _partial.value = it.trim() }
                // Absent route mid-recording = the session is dead: keep the last label (the commit reports it).
                p.route?.copy(loading = p.loading)?.let { if (it != _route.value) _route.value = it }
                // D119: language ID wants the other model. Drop this session and start that load
                // now, while the user still speaks; the stop re-runs the kept recording in it.
                val heard = p.languageWanted
                if (heard != null && lidSwitch?.gen != gen && captureRelang && capture != null) {
                    lidSwitch = LidSwitch(gen, heard)
                    _partial.value = null
                    withContext(commitDispatcher) {
                        runCatching { c.cancel() }
                        runCatching { host.languageDetected(heard) }
                    }
                    continue
                }
                if (handsFree && p.endpointReached) {
                    stopAndSubmit() // D19: exactly as if the user tapped stop
                    break
                }
            }
        }
        capJob = scope.launch {
            delay(cap.warnAtMs)
            host.feedback(FeedbackEvent.CapWarning)
            delay(cap.stopAtMs - cap.warnAtMs)
            host.feedback(FeedbackEvent.CapReached)
            stopAndSubmit()
        }
    }

    /** No engine to start on: the still-loading notice (a tap checks again), or why there is none. */
    private fun refuseStart(hold: Boolean, e: CoreException) {
        val msg = RouterErrors.userMessage(e.kind, e.message ?: "engine unavailable")
        loadWaitMs = null
        trace(TraceStart(wallClock(), hold, null), InsertOutcome.START_FAILED, error = msg, fallback = e.kind, cause = e)
        if (e.kind == CoreException.KIND_LOADING) {
            // Not a failure: the bubble shows "loading" until the engine settles; a tap checks again.
            host.engineLoading(msg)
            _state.value = DictationState.Error(DictationState.ErrorKind.EngineLoading(msg))
            return
        }
        _state.value = DictationState.Error(DictationState.ErrorKind.EngineUnavailable(msg))
    }

    /**
     * D55: waits (cancellably, at most [LOAD_WAIT_MS]) for the speech model [w] names. The
     * engine, or null when the dictation was dropped meanwhile or the load failed (shown, and
     * the recording kept for Retry by [failStart]).
     */
    private suspend fun awaitLoad(w: Waiting, gen: Long): LoadedEngine? {
        val t0 = now()
        val out = CompletableDeferred<Result<LoadedEngine?>>()
        val job = scope.launch {
            out.complete(
                try { Result.success(withTimeoutOrNull(LOAD_WAIT_MS) { w.wait.await() }) }
                catch (e: CancellationException) { throw e }
                catch (e: Exception) { Result.failure(e) },
            )
        }
        job.invokeOnCompletion { out.complete(Result.success(null)) } // cancelled: no engine
        loadJob = job
        val r = out.await()
        if (loadJob === job) loadJob = null
        if (generation != gen) return null // cancelled while loading
        w.endpointing = false
        loadWaitMs = now() - t0
        r.exceptionOrNull()?.let { e ->
            failStart(e as? CoreException ?: CoreException(e.message ?: "Speech model failed to load", null))
            return null
        }
        return r.getOrNull() ?: run {
            failStart(CoreException(LOAD_TIMEOUT, null))
            null
        }
    }

    /**
     * The session could not start (router: no engine, its one engine unreachable, …). A dictation
     * is never dropped: it goes to History as an error with its recording for Retry (D35, D55, D171).
     */
    private fun failStart(e: CoreException) {
        val msg = RouterErrors.userMessage(e.kind, e.message ?: "start failed")
        trace(traceStart, InsertOutcome.START_FAILED, error = msg, fallback = e.kind, cause = e)
        if (_state.value is DictationState.Recording) endAudio()
        val lw = waiting
        waiting = null
        if (lw?.dictation ?: (commandTarget == null)) {
            val recording = lw?.recording
                ?: capture?.take()?.takeIf { captureRetry && it.isNotEmpty() }?.let { Recording(it, sessionContext?.appCategory) }
            runCatching {
                host.recordHistory(failed(e, msg), false, sessionAppId, InsertOutcome.ERROR, recording, startCfg?.cleanupLevel?.wire, traceStart?.style)
            }
        }
        session = null
        capture = null
        commandTarget = null
        translating = false
        plugin = null
        _route.value = null
        _partial.value = null
        // e.g. router `no_engine_enabled`: "Dictation disabled — enable server or client …"
        _state.value = DictationState.Error(DictationState.ErrorKind.EngineUnavailable(msg))
    }

    private fun endAudio() {
        capJob?.cancel(); capJob = null
        pollJob?.cancel(); pollJob = null
        audio.stop() // drains the tail into the session
        liveFrames = 0
        if (_hint.value == DictationHint.NoSpeechYet) _hint.value = null
        _level.value = 0f
        host.onRecordingActive(false)
    }

    private fun stopAndSubmit() {
        val rec = _state.value as? DictationState.Recording ?: return
        val stoppedAt = now()
        endAudio()
        val kept = capture?.take()
        capture = null
        // D58: the keyboard at the stop decides the language; a change since the start re-runs
        // the whole recording in the stop language (hands-free endpoint and cap stops too).
        val begun = startCfg
        // D119: the language heard while recording decides; else the keyboard (D58).
        val heard = lidSwitch?.takeIf { it.gen == generation && captureRelang }?.heard
        lidSwitch = null
        val stopLang = when {
            heard != null && begun != null -> StopLanguage(lidLanguages(heard, begun), LID_SOURCE)
            captureRelang -> runCatching { host.stopLanguage() }.getOrNull()
            else -> null
        }
        // The replay ends itself: no hands-free endpoint, no live preview. D119: a switch always
        // re-runs (its session was dropped), also on the session's own languages.
        val relangCfg = if (stopLang != null && begun != null && (heard != null || stopLang.languages != begun.languages) && kept != null && kept.isNotEmpty()) {
            begun.copy(languages = stopLang.languages, endpointSilenceMs = null, partialIntervalMs = null)
        } else null
        val deadline = stoppedAt + RERUN_TIMEOUT_MS
        // D21 trace inputs, captured before the next dictation can reset them.
        var ts = traceStart?.let { t ->
            if (stopLang == null) t
            else t.copy(stopLanguage = heard ?: stopLang.languages.firstOrNull() ?: "auto", languageSource = stopLang.source)
        }
        val endpointWait = if (silence.heardSpeech) silence.trailingSilenceMs else null
        val live = _route.value
        val pcm = kept?.takeIf { captureDebug }
        val recording = kept?.takeIf { captureRetry && it.isNotEmpty() }?.let { Recording(it, sessionContext?.appCategory) }
        // D131 History details: what this dictation was sent with.
        val sentLevel = begun?.cleanupLevel?.wire
        val sentStyle = traceStart?.style
        // D24 routing details for the trace, read on the commit thread right after the commit
        // (never on the caller's thread: logging must not block dictation).
        var diag: RouteDiag? = null
        fun done(outcome: String, r: CommitResult? = null, error: String? = null, text: String? = null) =
            trace(ts, outcome, r, stoppedAt, endpointWait, live, error = error, text = text,
                pcm = pcm?.takeIf { outcome != InsertOutcome.CANCELLED },
                diag = diag.takeIf { r != null })
        host.feedback(FeedbackEvent.StopSound)
        // D55: no engine yet while the model loads; the start below hands it over.
        val known = session
        session = null
        waiting?.let { it.endpointing = false; it.recording = recording }
        val appId = sessionAppId
        val ctx = sessionContext
        val cmd = commandTarget
        commandTarget = null
        val tr = translating
        translating = false
        val held = plugin
        plugin = null
        val pluginRun = TraceRun()
        val plugApp = pluginApp
        val toCard = noField
        val start = started ?: return
        val gen = generation
        _state.value = DictationState.Processing(rec.hold, now(), rec.command, rec.plugin)
        processingCore = known
        processingJob = scope.launch {
            // The start may still be connecting (or waiting for the model); a failed start already showed its error.
            val first = start.await() ?: return@launch
            processingCore = first
            // The existing timeout outcome; [budget] is the one used, for the trace.
            fun timedOut(budget: Long) {
                _route.value = null
                _state.value = DictationState.Error(DictationState.ErrorKind.FailedToTranscribe)
                val why = "no result after $budget ms"
                // D241: a dictation is never dropped: it goes to History like any other failure.
                val length = Timings(audioMs = (kept?.size ?: 0) * 1000L / SAMPLE_RATE)
                if (cmd == null) recordHistory(pluginRun, CommitResult(CommitStatus.ERROR, error = why, timings = length, fallbackReason = FailReason.TIMEOUT), false, appId, InsertOutcome.ERROR, recording, sentLevel, sentStyle)
                done(InsertOutcome.TIMEOUT, error = why)
            }
            val job = this
            // Why a re-run's start was refused; its result has only the message.
            var rerunKind: String? = null
            /**
             * D58 / D119: re-runs the whole kept recording with [cfg] (the new language) on the
             * engine serving it, after [prev]'s session is dropped. Null = handled (error shown,
             * timed out or dropped).
             */
            suspend fun rerun(prev: MurmurCore, cfg: SessionConfig): Rerun? {
                // The start-language session (and its live preview) is dropped.
                _partial.value = null
                withContext(commitDispatcher) { runCatching { prev.cancel() } }
                // A start that took the whole budget (connecting, or waiting for the model): no re-run.
                if (deadline - now() <= 0) { timedOut(RERUN_TIMEOUT_MS); return null }
                val got = try {
                    // Hybrid: a dictation the server (or cloud) took goes back there; the phone model stays.
                    engineForStopLanguage(gen, deadline, swap = live?.engine.let { it == null || it == "local" })
                } catch (e: CoreException) {
                    if (generation != gen) return null
                    val msg = RouterErrors.userMessage(e.kind, e.message ?: "start failed")
                    if (cmd == null) recordHistory(pluginRun, failed(e, msg), false, appId, InsertOutcome.ERROR, recording, sentLevel, sentStyle)
                    _route.value = null
                    _state.value = DictationState.Error(DictationState.ErrorKind.EngineUnavailable(msg))
                    done(InsertOutcome.START_FAILED, error = msg)
                    return null
                } ?: return null
                val c = got.core
                processingCore = c
                // A re-run transcribes the whole recording again, within what is left of its budget.
                val left = deadline - now()
                if (left <= 0) { timedOut(RERUN_TIMEOUT_MS); return null }
                val pcmAll = kept!!
                replaying = true
                // A child of this job: X, a timeout or the service's end cancels it, and it
                // stops before the next chunk once this dictation is no longer the live one.
                // Its own isActive: a parent waiting for a running child stays active.
                val pending = job.async(commitDispatcher) {
                    try {
                        replay(c, cfg.copy(lidRerun = true), ctx, pcmAll, gen, got.phoneOnly) { !isActive || generation != gen }
                            .also { diag = try { c.lastRouteDiag() } catch (_: Throwable) { null } }
                    } catch (e: CoreException) {
                        rerunKind = e.kind
                        CommitResult(CommitStatus.ERROR, error = e.message ?: "start failed")
                    }
                }
                return Rerun(c, pending, minOf(RETRY_TIMEOUT_MS, left))
            }
            /** The result within [budget], else null (the timeout shown); null too for a dropped dictation. */
            suspend fun await(c: MurmurCore, pending: Deferred<CommitResult>, budget: Long): CommitResult? {
                val result = try {
                    withTimeoutOrNull(budget) { pending.await() }
                } finally {
                    replaying = false
                }
                _partial.value = null
                if (generation != gen) return null
                if (result == null) {
                    pending.cancel()
                    c.cancel() // the core aborts the running commit
                    timedOut(budget)
                }
                return result
            }
            val run = if (relangCfg == null) {
                // Not a child: a hung native commit must be abandonable.
                Rerun(first, CoroutineScope(commitDispatcher).async {
                    first.commit().also { diag = try { first.lastRouteDiag() } catch (_: Throwable) { null } }
                }, processingTimeoutMs(begun?.llmTimeoutMs ?: 0L))
            } else rerun(first, relangCfg) ?: return@launch
            var c = run.core
            var result = await(c, run.pending, run.budget) ?: return@launch
            // D119: a short dictation is identified at its commit: the text came from the other
            // language's model, so load the one it wants and re-run the kept recording in it.
            val wanted = result.languageWanted
            if (relangCfg == null && wanted != null && begun != null && captureRelang && kept != null && kept.isNotEmpty() &&
                result.status != CommitStatus.ERROR && !isCancelled(result)
            ) {
                ts = ts?.copy(stopLanguage = wanted, languageSource = LID_SOURCE)
                withContext(commitDispatcher) { runCatching { host.languageDetected(wanted) } }
                if (generation != gen) return@launch
                val cfg = begun.copy(languages = lidLanguages(wanted, begun), endpointSilenceMs = null, partialIntervalMs = null)
                val again = rerun(c, cfg) ?: return@launch
                c = again.core
                result = await(c, again.pending, again.budget) ?: return@launch
            }
            _route.value = null
            if (isCancelled(result)) {
                _state.value = restingState()
                done(InsertOutcome.CANCELLED, result)
                return@launch
            }
            if (result.status == CommitStatus.ERROR) {
                val kind = rerunKind ?: commitKind(result)
                if (cmd == null) recordHistory(pluginRun, result.copy(fallbackReason = FailReason.of(kind, result.error)), false, appId, InsertOutcome.ERROR, recording, sentLevel, sentStyle)
                val routed = routerFailure(result, kind)
                _state.value = DictationState.Error(
                    if (routed != null) DictationState.ErrorKind.EngineUnavailable(routed) else DictationState.ErrorKind.FailedToTranscribe,
                )
                done(InsertOutcome.ERROR, result)
                return@launch
            }
            // core-p1: paste `segments` (text runs + Break/Tab/Enter) instead of final_text + press_enter.
            var plan = result.pastePlan()
            if (result.status == CommitStatus.EMPTY || plan.none { it is PasteSegment.Text && it.text.isNotBlank() }) {
                if (cmd == null) recordHistory(pluginRun, result, false, appId, InsertOutcome.EMPTY, recording, sentLevel, sentStyle)
                host.feedback(FeedbackEvent.NoSpeech)
                showHint(if (result.emptyReason == "only_filler") DictationHint.OnlyFiller else DictationHint.NoSpeechDetected)
                _state.value = restingState()
                done(InsertOutcome.EMPTY, result, error = result.emptyReason?.let { "empty_reason=$it" })
                return@launch
            }
            if (cmd != null) {
                runCommand(c, cmd, result, appId, gen) { outcome, r, error, text -> done(outcome, r, error, text) }
                return@launch
            }
            // D170: Auto picks the plugin now, with the fields its AI step would read; none fits = a normal dictation.
            var routed: String? = null
            val plug = if (held?.id != Plugins.AUTO) held?.also { traceFor(pluginRun, it.name, it, null) } else {
                val text = plan.filterIsInstance<PasteSegment.Text>().joinToString("") { it.text }
                val routeAt = now()
                val pick = withContext(commitDispatcher) { Plugins.route(core, runCatching { host.plugins() }.getOrDefault(""), text, wallClock()) }
                if (generation != gen) return@launch
                val routeMs = now() - routeAt
                val (id, fields) = pick.getOrElse {
                    traceFor(pluginRun, Plugins.AUTO_ROW.name, null, PluginTrace.Auto(null, routeMs, PluginTrace.redact(it.message ?: Plugins.NO_FIELDS)))
                    recordHistory(pluginRun, result, false, appId, InsertOutcome.PLUGIN_FAILED, recording, sentLevel, sentStyle)
                    failCommand(it.message ?: Plugins.NO_FIELDS)
                    done(InsertOutcome.PLUGIN_FAILED, result, error = it.message)
                    return@launch
                } ?: (null to null)
                val p = id?.let { runCatching { host.plugin(it) }.getOrNull() }
                traceFor(pluginRun, p?.name ?: Plugins.AUTO_ROW.name, p, PluginTrace.Auto(p?.name, routeMs, Plugins.GONE.takeIf { id != null && p == null }))
                if (id != null && p == null) {
                    // Picked, then removed or switched off meanwhile: never typed instead.
                    recordHistory(pluginRun, result, false, appId, InsertOutcome.PLUGIN_FAILED, recording, sentLevel, sentStyle)
                    failCommand(Plugins.GONE)
                    done(InsertOutcome.PLUGIN_FAILED, result, error = Plugins.GONE)
                    return@launch
                }
                if (p != null && p.sink == "webhook" && !host.pluginHostAccepted(p)) {
                    pluginRun.trace = pluginRun.trace?.with(PluginTrace.Step(Plugins.does(p), false, error = consentFirst(p)))
                    recordHistory(pluginRun, result, false, appId, InsertOutcome.PLUGIN_FAILED, recording, sentLevel, sentStyle)
                    failCommand(consentFirst(p))
                    done(InsertOutcome.PLUGIN_FAILED, result, error = "host not accepted")
                    return@launch
                }
                // D211: Auto picked a plugin with a contact field before Contacts was ever asked for: the prompt
                // opens (then that plugin starts again by voice); this run sends nothing.
                if (p != null && host.askContacts(p)) {
                    recordHistory(pluginRun, result, false, appId, InsertOutcome.CANCELLED, recording, sentLevel, sentStyle)
                    _state.value = restingState()
                    done(InsertOutcome.CANCELLED, result)
                    return@launch
                }
                routed = fields
                // The bubble says which plugin Auto ran.
                if (p != null) _state.value = DictationState.Processing(rec.hold, now(), rec.command, Plugins.autoLabel(p.name))
                p
            }
            // Plugins: a paste plugin types it as usual (below), after its AI step's text if it has one (D164);
            // the others never touch the field.
            if (plug != null) {
                val now = runCatching { host.plugin(plug.id) }.getOrNull()
                if (now?.json != plug.json) {
                    pluginRun.trace = pluginRun.trace?.with(PluginTrace.Step(Plugins.does(plug), false, error = Plugins.GONE))
                    recordHistory(pluginRun, result, false, appId, InsertOutcome.PLUGIN_FAILED, recording, sentLevel, sentStyle)
                    failCommand(Plugins.GONE)
                    done(InsertOutcome.PLUGIN_FAILED, result, error = Plugins.GONE)
                    return@launch
                }
                if (plug.sink != "paste") {
                    val text = plan.filterIsInstance<PasteSegment.Text>().joinToString("") { it.text }
                    runPlugin(PluginSend(plug.json, plug.name, text, result.asrText, plugApp ?: appId.orEmpty(), wallClock(), plug.ai, routed, plug.confirm), gen, Plugins.does(plug), pluginRun) { outcome, error ->
                        recordHistory(pluginRun, result, false, appId, outcome, recording, sentLevel, sentStyle)
                        done(outcome, result, error = error)
                    }
                    return@launch
                }
                if (plug.ai.isNotEmpty()) {
                    val text = plan.filterIsInstance<PasteSegment.Text>().joinToString("") { it.text }
                    val first = PluginSend(plug.json, plug.name, text, result.asrText, plugApp ?: appId.orEmpty(), wallClock(), plug.ai, routed)
                    val (send, out) = withContext(commitDispatcher) { sendOnce(first, null, pluginRun) }
                    if (generation != gen) return@launch
                    if (out is PluginOutcome.Failed) {
                        recordHistory(pluginRun, result, false, appId, InsertOutcome.PLUGIN_FAILED, recording, sentLevel, sentStyle)
                        host.feedback(FeedbackEvent.CommandFailed)
                        _state.value = DictationState.Error(DictationState.ErrorKind.PluginFailed(out.message, send))
                        done(InsertOutcome.PLUGIN_FAILED, result, error = out.message)
                        return@launch
                    }
                    // The core's pick (actions::paste_field); the dictation itself when it fell back.
                    val picked = (out as? PluginOutcome.Paste)?.text
                    if (picked != null && picked != text) {
                        // Typed like a translation (D90): History keeps both, nothing is learned from it.
                        result = result.copy(applied = dev.murmur.core.AppliedTransform(plug.name, picked))
                        plan = listOf(PasteSegment.Text(picked))
                    }
                }
            }
            // D90: a translation types the translated text (the dictation as said when it fails).
            val (res, typed) = if (tr) translated(c, result, plan, gen) ?: return@launch else result to plan
            val wasTranslated = res.applied != null
            // Nowhere to paste: the text goes to the answer card (Copy), History keeps it.
            if (toCard) {
                recordHistory(pluginRun, res, false, appId, InsertOutcome.NO_FIELD, recording, sentLevel, sentStyle)
                _state.value = DictationState.Error(
                    DictationState.ErrorKind.CommandAnswer(res.typedText.ifBlank { typed.filterIsInstance<PasteSegment.Text>().joinToString("") { it.text } }),
                )
                done(InsertOutcome.NO_FIELD, res)
                return@launch
            }
            // Only into the field focused at dictation start, and only while it is still allowed.
            when (host.insertTarget(explicit = false)) {
                InsertTarget.OK -> Unit
                InsertTarget.CHANGED, InsertTarget.PROTECTED -> {
                    val protected = host.insertTarget(explicit = true) == InsertTarget.PROTECTED
                    host.feedback(if (protected) FeedbackEvent.TargetProtected else FeedbackEvent.TargetChanged)
                    val text = typed.filterIsInstance<PasteSegment.Text>().joinToString("") { it.text }
                    val outcome = if (protected) InsertOutcome.TARGET_PROTECTED else InsertOutcome.TARGET_CHANGED
                    // D35: never keep a recording meant for a protected field.
                    recordHistory(pluginRun, res, false, appId, outcome, recording.takeIf { !protected }, sentLevel, sentStyle)
                    notInserted(res, text, outcome)
                    _state.value = DictationState.Error(DictationState.ErrorKind.FailedToPaste(text))
                    done(outcome, res)
                    return@launch
                }
            }
            val unpasted = paste(typed)
            val inserted = unpasted == null
            recordHistory(pluginRun, res, inserted, appId, if (inserted) InsertOutcome.INSERTED else InsertOutcome.PASTE_FAILED, recording, sentLevel, sentStyle)
            if (inserted && res.fallbackReason == "llm_timeout" && runCatching { host.takeCleanupTimeoutHint() }.getOrDefault(false)) {
                showHint(DictationHint.CleanupTimedOut)
            } else if (inserted && res.fallbackEngine != null) {
                // D167: no other engine stepped in; say which one failed.
                showHint(DictationHint.CleanupFailed(res.fallbackEngine))
            }
            if (!inserted) notInserted(res, unpasted!!, InsertOutcome.PASTE_FAILED)
            // D90: a translation is the AI's wording: nothing to learn from.
            else if (!wasTranslated) try {
                host.onInserted(
                    typed.filterIsInstance<PasteSegment.Text>().joinToString("") { it.text }, ctx,
                    typed.any { it is PasteSegment.Key && it.key == PasteKey.ENTER },
                )
            } catch (_: Throwable) { }
            _state.value = if (inserted) restingState()
            else DictationState.Error(DictationState.ErrorKind.FailedToPaste(unpasted!!))
            done(if (inserted) InsertOutcome.INSERTED else InsertOutcome.PASTE_FAILED, res)
        }
    }

    /**
     * D119: the languages a re-run in [heard] sends: a language model's own language is forced
     * (the session then runs on that model), the default model keeps the session's own (`auto`
     * detects, as D113: a language without its own model is never forced to English).
     */
    private fun lidLanguages(heard: String, begun: SessionConfig): List<String> =
        if (heard == DEFAULT_MODEL_LANGUAGE) begun.languages else listOf(heard)

    /**
     * D58: the engine for the stop language. [Host.prepareStopLanguage] reloads the phone model
     * when the stop language needs another one (nothing with both languages kept loaded; not
     * at all when ![swap]: the server took the dictation); while it loads, the bubble shows the
     * model being loaded (as D55) and this waits until [PROCESSING_TIMEOUT_MS] before
     * [deadline] (at most [LOAD_WAIT_MS]). Null = the dictation was dropped meanwhile; throws
     * why there is no engine.
     */
    private suspend fun engineForStopLanguage(gen: Long, deadline: Long, swap: Boolean): LoadedEngine? {
        if (swap) runCatching { host.prepareStopLanguage() }
        try {
            return LoadedEngine(core(), phoneOnly = false)
        } catch (e: CoreException) {
            if (e.kind != CoreException.KIND_LOADING) throw e
            val w = loadWait() ?: throw e
            _route.value = SessionRoute("local", loading = true, loadingLabel = w.label)
            val t0 = now()
            val wait = minOf(LOAD_WAIT_MS, (deadline - PROCESSING_TIMEOUT_MS - now()).coerceAtLeast(0L))
            val loaded = withTimeoutOrNull(wait) { w.await() }
            loadWaitMs = (loadWaitMs ?: 0L) + (now() - t0)
            if (generation != gen) return null
            _route.value = null
            return loaded ?: throw CoreException(LOAD_TIMEOUT, null)
        }
    }

    /**
     * Command Mode, after the instruction was transcribed: ask the AI (off the caller's thread,
     * bounded by [COMMAND_TIMEOUT_MS]), then replace the selection, or write at the cursor. Any
     * failure leaves the field as it was: error tone + the reason in the bubble. A question about
     * the selection is answered in the bubble's card, and the field is left as it was too.
     */
    private suspend fun runCommand(
        c: MurmurCore, target: CommandTarget.Field, result: CommitResult, appId: String?, gen: Long,
        done: (outcome: String, r: CommitResult?, error: String?, text: String?) -> Unit,
    ) {
        val instruction = result.historyText.ifBlank { result.asrText }.trim()
        val selected = target.selected
        fun record(text: String?, outcome: String, error: String? = null) = try {
            host.recordCommand(CommandRecord(instruction, selected, text, appId, outcome, error))
        } catch (_: Throwable) { }
        // Not a child: a hung native call must be abandonable (cancel / timeout).
        val pending = CoroutineScope(commitDispatcher).async { c.command(instruction, selected) }
        val answer = withTimeoutOrNull(COMMAND_TIMEOUT_MS) { pending.await() }
            ?: CommandOutcome.Failed(CommandOutcome.TIMEOUT, "AI didn't answer within ${COMMAND_TIMEOUT_MS / 1000} s")
        if (generation != gen) return
        val text = when (answer) {
            is CommandOutcome.Failed -> {
                record(null, InsertOutcome.COMMAND_FAILED, answer.message)
                failCommand(answer.message)
                done(InsertOutcome.COMMAND_FAILED, result, answer.kind, null)
                return
            }
            is CommandOutcome.Answer -> {
                record(answer.text, InsertOutcome.ANSWERED)
                _state.value = DictationState.Error(DictationState.ErrorKind.CommandAnswer(answer.text))
                done(InsertOutcome.ANSWERED, result, null, null)
                return
            }
            is CommandOutcome.Speak -> {
                // The selection itself is spoken, never the AI's reply.
                if (selected.isNullOrBlank()) {
                    record(null, InsertOutcome.COMMAND_FAILED, SELECT_TO_SPEAK)
                    failCommand(SELECT_TO_SPEAK)
                    done(InsertOutcome.COMMAND_FAILED, result, "no_selection", null)
                    return
                }
                record(null, InsertOutcome.SPOKEN)
                speak(selected, answer.lang)
                done(InsertOutcome.SPOKEN, result, null, null)
                return
            }
            is CommandOutcome.Text -> answer.text
        }
        // Only into the field the command started in, and only while it is still allowed (applyToField).
        val outcome = applyToField(target, text)
        record(text, outcome)
        done(outcome, result, null, text)
    }

    /**
     * Puts [text] in place of [target]'s selection (Command Mode, D187's selected-text plugins), only into the
     * field it was captured in and while that is still allowed; the outcome, with the bubble's state set. A
     * write that didn't happen leaves the field as it was and keeps [text] recoverable (Copy).
     */
    private suspend fun applyToField(target: CommandTarget.Field, text: String): String {
        if (host.insertTarget(explicit = false) != InsertTarget.OK) {
            val protected = host.insertTarget(explicit = true) == InsertTarget.PROTECTED
            host.feedback(if (protected) FeedbackEvent.TargetProtected else FeedbackEvent.TargetChanged)
            val outcome = if (protected) InsertOutcome.TARGET_PROTECTED else InsertOutcome.TARGET_CHANGED
            try { host.onNotInserted(text, outcome) } catch (_: Throwable) { }
            _state.value = DictationState.Error(DictationState.ErrorKind.FailedToPaste(text))
            return outcome
        }
        val applied = try { host.applyCommand(target, text) } catch (e: Exception) { false }
        val outcome = if (applied) InsertOutcome.INSERTED else InsertOutcome.PASTE_FAILED
        if (applied) {
            _state.value = restingState()
        } else {
            // The selection moved or the app refused the write: nothing changed; keep the answer recoverable.
            host.feedback(FeedbackEvent.CommandFailed)
            try { host.onNotInserted(text, outcome) } catch (_: Throwable) { }
            _state.value = DictationState.Error(DictationState.ErrorKind.FailedToPaste(text))
        }
        return outcome
    }

    /** Read aloud [text] with the Speaking card (pause, stop); [lang] BCP-47, "" = unknown. */
    private fun speak(text: String, lang: String) {
        _state.value = DictationState.Error(DictationState.ErrorKind.Speaking(text))
        // This read's card, paused or not (same text object); a stopped or newer read is left alone.
        fun card() = ((_state.value as? DictationState.Error)?.kind as? DictationState.ErrorKind.Speaking)?.takeIf { it.text === text }
        host.speak(text, lang, notice = { n ->
            scope.launch { card()?.let { _state.value = DictationState.Error(it.copy(notice = n)) } }
        }) { error ->
            scope.launch {
                if (card() == null) return@launch
                if (error == null) _state.value = restingState() else failCommand(error)
            }
        }
    }

    /**
     * Plugins: [send] to a webhook or pop-up output (off the caller's thread). Sent: a "Sent to …"
     * flash; pop-up: the Command Mode answer card; failed: error tone and round Send again / Copy /
     * Dismiss. [done] gets the History / debug-log outcome and the failure text (never the URL).
     */
    private suspend fun runPlugin(
        first: PluginSend, gen: Long, output: String, run: TraceRun, replace: CommandTarget.Field? = null, done: (outcome: String, error: String?) -> Unit,
    ) {
        // D211: a contact field always stops before the output, to look the name up.
        val contacts = dev.murmur.data.Contacts.fields(first.ai)
        var (send, out) = withContext(commitDispatcher) { sendOnce(first, output, run, ask = first.confirm || contacts.isNotEmpty()) }
        if (generation != gen) return
        if (out is PluginOutcome.Confirm) {
            // D210: ask first; whatever replaces the card but Send (Cancel, a new dictation) runs nothing.
            // The bubble's label ("Auto → Notes") comes back after Send, so the Live Update keeps "via Auto".
            val label = (_state.value as? DictationState.Processing)?.plugin ?: send.name
            // D211: one match fills the field in; two or more, none, or no permission ask on the card, even without Ask before sending.
            val read = if (contacts.isEmpty()) null else withContext(commitDispatcher) { runCatching { host.contacts() } }
            val book = read?.getOrNull()
            val picks = ArrayDeque<DictationState.ErrorKind.ContactPick>()
            for (f in contacts) {
                val spoken = dev.murmur.data.Contacts.spoken(send.fields, f)
                val m = book?.let { dev.murmur.data.Contacts.match(spoken, it) }.orEmpty()
                if (m.size == 1) send = send.copy(fields = dev.murmur.data.Contacts.put(send.fields, f, m[0]))
                else picks += DictationState.ErrorKind.ContactPick(f, spoken, m.take(dev.murmur.data.Contacts.MAX_MATCHES),
                    denied = read?.isSuccess == true && book == null, failed = read?.isFailure == true)
            }
            if (first.confirm || picks.isNotEmpty()) {
                var pick = picks.removeFirstOrNull()
                while (true) {
                    val ask = DictationState.ErrorKind.PluginConfirm(Plugins.confirmText(send), send.name, label, pick)
                    val card = DictationState.Error(ask)
                    _state.value = card
                    val next = _state.first { it !== card }
                    // A tapped match ([pickContact]) fills its field in; the next pick, or the card with Send, follows.
                    val chosen = (((next as? DictationState.Error)?.kind as? DictationState.ErrorKind.PluginConfirm)?.pick)?.chosen
                    if (pick != null && chosen != null) {
                        send = send.copy(fields = dev.murmur.data.Contacts.put(send.fields, pick.field, pick.matches[chosen]))
                        pick = picks.removeFirstOrNull()
                        // Without Ask before sending, the tap was the choice: it sends now.
                        if (pick == null && !first.confirm) { _state.value = DictationState.Processing(false, now(), plugin = label); break }
                        continue
                    }
                    if (confirmed !== ask) return done(InsertOutcome.CANCELLED, null)
                    confirmed = null
                    break
                }
            }
            out = withContext(commitDispatcher) {
                val (o, step) = Plugins.traceOutput(send, output, now, host::runPlugin)
                if (step != null) run.trace = run.trace?.with(step)
                o
            }
            if (generation != gen) return
        }
        // D187: a selected-text paste plugin's answer replaces the selection it ran on.
        if (out is PluginOutcome.Paste && replace != null) return done(applyToField(replace, Plugins.inPlaceOf(replace.selected.orEmpty(), out.text)), null)
        when (out) {
            is PluginOutcome.Sent -> {
                showHint(DictationHint.PluginSent(out.message))
                _state.value = restingState()
                done(InsertOutcome.PLUGIN_SENT, null)
            }
            // A paste answer can't come here (paste plugins are typed as usual): shown, not lost.
            is PluginOutcome.Popup, is PluginOutcome.Paste -> {
                val text = if (out is PluginOutcome.Popup) out.text else (out as PluginOutcome.Paste).text
                // D157: never over the keyguard (an automation text call runs locked); shown at the unlock.
                if (host.screenLocked()) {
                    lockedAnswer = text
                    _state.value = restingState()
                    host.pluginAnswerWaits(send.name)
                } else {
                    _state.value = DictationState.Error(DictationState.ErrorKind.CommandAnswer(text))
                }
                done(InsertOutcome.PLUGIN_SHOWN, null)
            }
            is PluginOutcome.Failed -> {
                host.feedback(FeedbackEvent.CommandFailed)
                _state.value = DictationState.Error(DictationState.ErrorKind.PluginFailed(out.message, send))
                done(InsertOutcome.PLUGIN_FAILED, out.message)
            }
            // Asked once above; never twice.
            is PluginOutcome.Confirm -> { _state.value = restingState(); done(InsertOutcome.CANCELLED, null) }
        }
    }

    /** D210: the ask-first card's Send, which [runPlugin] waits for. */
    private var confirmed: DictationState.ErrorKind.PluginConfirm? = null

    /** D210: Send on the ask-first card: the output runs now (Cancel is [dismissError]); D211: not before the contact is found. */
    fun confirmPlugin() {
        val k = (_state.value as? DictationState.Error)?.kind as? DictationState.ErrorKind.PluginConfirm ?: return
        if (k.pick != null) return
        confirmed = k
        _state.value = DictationState.Processing(false, now(), plugin = k.label)
    }

    /** D211: the pick list's tap: match [index] of the card's contact field; [runPlugin] fills it in. */
    fun pickContact(index: Int) {
        val k = (_state.value as? DictationState.Error)?.kind as? DictationState.ErrorKind.PluginConfirm ?: return
        val p = k.pick?.takeIf { index in it.matches.indices && it.chosen == null } ?: return
        _state.value = DictationState.Error(k.copy(pick = p.copy(chosen = index)))
    }

    /**
     * Plugins (blocking): the AI step's fields first when [send] has an AI step and none yet (a
     * failure there sends nothing: design "Run pipeline" 3), then the output. The send as it went,
     * fields included, so Send again posts the same body.
     */
    private fun sendOnce(send: PluginSend, output: String?, run: TraceRun?, ask: Boolean = false): Pair<PluginSend, PluginOutcome> {
        val (s, out, steps) = Plugins.traced(core, send, output, now, runCatching { host.aiEngine() }.getOrNull(), ask = ask, run = host::runPlugin)
        run?.let { r -> r.trace = r.trace?.let { it.copy(steps = it.steps + steps) } }
        return s to out
    }

    /**
     * D90: translate the transcribed dictation (off the caller's thread, bounded by
     * [TRANSLATE_TIMEOUT_MS]): the result and paste plan to type. A failure keeps the dictation
     * as said, with the [DictationHint.NotTranslated] hint, which says why. Null = the dictation was dropped meanwhile.
     */
    private suspend fun translated(
        c: MurmurCore, result: CommitResult, plan: List<PasteSegment>, gen: Long,
    ): Pair<CommitResult, List<PasteSegment>>? {
        val text = result.historyText.ifBlank { result.asrText }.trim()
        val target = runCatching { host.translateTarget() }.getOrNull()
        val installed = runCatching { host.keyboardLanguages() }.getOrDefault(emptyList())
        val dictionary = startCfg?.dictionary.orEmpty()
        // Not a child: a hung native call must be abandonable (cancel / timeout).
        val pending = CoroutineScope(commitDispatcher).async { c.translate(text, result.language, target, installed, dictionary) }
        val answer = withTimeoutOrNull(TRANSLATE_TIMEOUT_MS) { pending.await() }
            ?: TranslateOutcome.Failed(TranslateOutcome.TIMEOUT, "AI didn't translate within ${TRANSLATE_TIMEOUT_MS / 1000} s")
        if (generation != gen) return null
        return when (answer) {
            is TranslateOutcome.Text -> {
                val enter = plan.filter { it is PasteSegment.Key && it.key == PasteKey.ENTER }
                val typed = listOf(PasteSegment.Text(answer.text)) + enter
                // History keeps the dictation; the translation rides along as the applied transform.
                val name = answer.target.ifEmpty { target.orEmpty() }
                    .let { if (it.isEmpty()) "Translate" else "Translate to ${dev.murmur.data.LanguageDefault.name(it)}" }
                if (answer.onDevice) showHint(DictationHint.TranslatedOnDevice)
                result.copy(applied = dev.murmur.core.AppliedTransform(name, answer.text)) to typed
            }
            is TranslateOutcome.Failed -> {
                val asked = answer.target.ifEmpty { target.orEmpty() }
                showHint(DictationHint.NotTranslated(answer.kind, asked, answer.targetName, answer.message))
                result to plan
            }
        }
    }

    fun showHint(h: DictationHint) {
        _hint.value = h
        val stays = when (h) { is DictationHint.PluginSent -> SENT_HINT_MS; DictationHint.HoldForMore -> ONCE_HINT_MS; else -> HINT_MS }
        hintJob = scope.launch { delay(stays); if (_hint.value == h) _hint.value = null }
    }

    /**
     * The notification copies what History saved ([CommitResult.historyText], line breaks
     * included) so both recovery paths give the same text; [runs] (the bare text runs) only
     * when the result has no history text.
     */
    private fun notInserted(result: CommitResult, runs: String, outcome: String) {
        val text = result.typedText.ifBlank { runs }
        if (text.isBlank()) return
        try { host.onNotInserted(text, outcome) } catch (_: Throwable) { }
    }

    /** Runs the paste plan. Returns null when every text run went in, else the text not inserted. */
    private suspend fun paste(plan: List<PasteSegment>): String? {
        for ((i, seg) in plan.withIndex()) when (seg) {
            is PasteSegment.Text -> if (seg.text.isNotEmpty() && !host.insert(seg.text)) {
                return plan.drop(i).filterIsInstance<PasteSegment.Text>().joinToString("") { it.text }
            }
            is PasteSegment.Key -> when (seg.key) {
                PasteKey.BREAK -> delay(BREAK_PAUSE_MS)
                // A missing key is not worth an error state: the text is in.
                PasteKey.TAB, PasteKey.ENTER -> host.sendKey(seg.key)
            }
        }
        return null
    }
}

/**
 * The notification that keeps a
 * dictation which did not go in recoverable (tap = copy). Says why and how long, never the text
 * itself (it shows on the lock screen).
 */
object NotInsertedNotice {
    const val TITLE = "Dictation not inserted"

    fun words(text: String): Int = text.split(Regex("\\s+")).count { it.isNotEmpty() }

    fun text(outcome: String, transcript: String): String {
        val n = words(transcript)
        val size = if (n == 1) "1 word" else "$n words"
        val why = when (outcome) {
            dev.murmur.debug.InsertOutcome.TARGET_CHANGED -> "You switched fields while dictating"
            dev.murmur.debug.InsertOutcome.TARGET_PROTECTED -> "The field is protected"
            else -> "It could not be typed into the field"
        }
        return "$why ($size). Tap to copy it."
    }
}
