package dev.murmur.core

import dev.murmur.data.FailReason
import dev.murmur.data.ShellPages

/**
 * Kotlin mirror of the shared Rust core API (crates/murmur-core,
 * docs/core-architecture.md). One loaded [MurmurCore] = one core `Handle`; one active session at a time.
 *
 * Implementations: [NativeMurmurCore] (JNI → libmurmur_ffi.so, see JNI_CONTRACT.md) and
 * [FakeMurmurCore] (tests / "mock engine" debug setting).
 */
interface MurmurCore {
    /** `start_session(h, SessionConfig)`. @throws CoreException */
    fun startSession(cfg: SessionConfig)

    /**
     * `push_audio(h, pcm16_16k_mono)`. Non-blocking (called from the AudioRecord thread).
     * Returns false if no session is active or samples were dropped.
     */
    fun pushAudio(pcm: ShortArray, length: Int = pcm.size): Boolean

    /** `set_context(h, FieldContext)`; may arrive after audio started. */
    fun setContext(ctx: FieldContext)

    /** `partial(h)` live preview, or null. */
    fun partial(): String?

    /**
     * `start_session_info`: [startSession] that also says which route the session
     * starts on. Blocking on the server route: never call it on Main.
     * @throws CoreException
     */
    fun startSessionInfo(cfg: SessionConfig): StartInfo { startSession(cfg); return StartInfo() }

    /**
     * D55: [startSessionInfo] on the phone's own engine only. A router never sends this session
     * to the server or the cloud, whatever its route order; without a local engine it throws
     * (`local_not_ready`). An engine that can't promise that refuses (this default), so held
     * audio never reaches the server by accident; on-device engines override it.
     * @throws CoreException
     */
    fun startSessionLocal(cfg: SessionConfig): StartInfo =
        throw CoreException("This engine can't keep the recording on the phone.", "local_not_ready")

    /**
     * `poll(h)`: one non-blocking read per preview tick: partial, hands-free
     * endpoint (D19) and the live route. Engines without it report just the partial.
     */
    fun poll(): CorePoll = CorePoll(partial = partial())

    /** `commit(h)`: blocks until ASR (+cleanup) finishes. Never throws; errors are [CommitStatus.ERROR]. */
    fun commit(): CommitResult

    /** `cancel(h)`. */
    fun cancel()

    /** `learn_edit(h, pasted, edited)`. */
    fun learnEdit(pasted: String, edited: String): List<LearnCandidate>

    /** `unload(h)`: frees models. The instance is unusable afterwards. */
    fun unload()

    /**
     * D24 never-fail fallback (router handles): load the on-device engine on demand from
     * [configs] (tried in order) when a session needs the client route and none is warm.
     * False when this engine can't (bare core, old library).
     */
    fun setLocalLoader(configs: List<ModelConfig>): Boolean = false

    /** D24: open the server connection ahead of a dictation. **Blocking**: never on Main. */
    fun prewarm(): Boolean = false

    /** D24: routing details of the last committed session (router handles), else null. */
    fun lastRouteDiag(): RouteDiag? = null

    /**
     * Command Mode (`nativeCommand`): rewrite [selected] as [instruction] says, or
     * (null / blank [selected]) write what it describes. Uses the AI cleanup route (on-device
     * LLM, or OpenRouter under its consent). **Blocking** (up to
     * ~25 s): never on Main. Engines without it answer [CommandOutcome.noLlm].
     */
    fun command(instruction: String, selected: String?): CommandOutcome = CommandOutcome.noLlm

    /**
     * Plugins (`nativePluginInterpret`): a plugin's AI step [aiJson] (`{prompt, fields}`) reads its
     * fields out of [text] on Command Mode's engine (D128); "today" is [nowMs] at [offsetMin] from
     * UTC. `{"ok":true,"fields":{…}}` or `{"ok":false,"error"}`. **Blocking** (≤ 8 s): never on Main.
     */
    fun pluginInterpret(aiJson: String, text: String, nowMs: Long, offsetMin: Int): String = NO_AI_FIELDS

    /**
     * Auto (`nativePluginRoute`, D170): which plugin of [actionsJson] [text] is for, in one AI step on the same
     * engine as [pluginInterpret]: `{"ok":true,"id":<id>|null,"fields":{…}|null}` or `{"ok":false,"error"}`.
     * Blocking (≤ 8 s).
     */
    fun pluginRoute(actionsJson: String, text: String, nowMs: Long, offsetMin: Int): String = NO_AI_FIELDS

    /**
     * D90 (`nativeTranslate`): clean [text] (spoken in [source], when known) and translate it
     * into [target] (null = the first of [installed], the keyboard languages, that is not the
     * dictation's). The AI cleanup route with the server and cloud tried before the on-device
     * model, each with its own consent checks. **Blocking** (up to ~25 s): never on Main.
     * Engines without it answer [TranslateOutcome.noLlm].
     */
    fun translate(text: String, source: String?, target: String?, installed: List<String>, dictionary: List<DictEntry>): TranslateOutcome =
        TranslateOutcome.noLlm

    /**
     * Load 3 (`nativeKeepLlm`): hold this engine's own on-device LLM for the next
     * [MurmurCoreLoader.loadModels] with the same model (a language switch reloads only the speech
     * model). Call it before [unload]. Returns whether there was one; false when unsupported.
     */
    fun keepLlm(): Boolean = false
}

/** [MurmurCore.pluginInterpret] of an engine with no AI (a bare core, an old library). */
const val NO_AI_FIELDS = """{"ok":false,"error":"AI couldn't read fields: turn on AI cleanup or choose an engine for commands"}"""

/** `load_models(ModelConfig) -> Handle`. */
fun interface MurmurCoreLoader {
    /** @throws CoreException when the model (or native library) can't be loaded. */
    fun loadModels(cfg: ModelConfig): MurmurCore

    /**
     * Load 3 (`nativeLastLoadTimings`): per-model / per-phase timings JSON of the last successful
     * [loadModels], once (cleared by the call); null when there is none or the library predates it.
     */
    fun takeLoadTimings(): String? = null

    /**
     * Load 3 (`nativeReleaseKeptLlm`): free an LLM [MurmurCore.keepLlm] holds that no load took.
     * Blocking: may free a model.
     */
    fun releaseKeptLlm() {}
}

/**
 * [kind] is the stable `CoreError::kind()` (`model_not_found`, `llm_lib_not_found`, `load`,
 * `bad_config`, …) or a router error kind (`no_engine_enabled`, `local_not_ready`,
 * `server_not_configured`, `server_unavailable`, `throttled`); null when unknown.
 */
class CoreException(message: String, val kind: String? = null) : Exception(message) {
    companion object {
        /**
         * The app's speech model is still loading (not a failure): the bubble shows a loading
         * state that clears itself once the model is ready, and a tap checks again.
         */
        const val KIND_LOADING = "engine_loading"

        /**
         * Typed load errors (core-p1 CR-1). The JNI message keeps a stable prefix per kind
         * ("model not found: <path>", "llm plugin not found (…)"), so the kind can be
         * recovered even from a library without `nativeLastErrorKind`.
         */
        fun kindOf(message: String?): String? = when {
            message == null -> null
            message.startsWith("model not found:") -> "model_not_found"
            message.startsWith("llm plugin not found") -> "llm_lib_not_found"
            message.startsWith("bad model config") || message.startsWith("bad config") -> "bad_config"
            message.startsWith("model load failed") -> "load"
            else -> RouterErrors.KINDS.firstOrNull { message.startsWith(it) }
        }

        fun of(message: String?, kind: String? = null, fallback: String): CoreException {
            val m = message?.takeIf { it.isNotBlank() } ?: fallback
            return CoreException(m, kind?.takeIf { it.isNotBlank() && it != "error" } ?: kindOf(m))
        }
    }
}

/**
 * D112: the server locked this address out after too many wrong keys (code `throttled` in route
 * fallbacks, health reports, admin and library answers, and as a start error kind).
 */
object Lockout {
    const val CODE = "throttled"
    const val LEAD = "Too many wrong keys from this address."
    private const val UNCHECKED = "Your key isn't checked until then."
    /** `murmur_router::MAX_RETRY_AFTER_S`: a longer or garbled wait is not believed. */
    const val MAX_WAIT_S = 3600L

    /**
     * The shared sentence (`murmur_router::throttled_text`); [retryAfterS] = the wait left, if
     * known. The last part tells a user who already fixed the key why it still fails.
     */
    fun text(retryAfterS: Long?): String = when {
        retryAfterS == null -> "$LEAD Try again later. $UNCHECKED"
        retryAfterS <= 0 -> "$LEAD The wait is over: try again."
        else -> "$LEAD Try again in $retryAfterS s. $UNCHECKED"
    }

    /** A probe's wait as seen at [nowMs]: `retry_after_s` minus the time since `checked_at_ms`. */
    fun left(h: HealthReport, nowMs: Long): Long? {
        val wait = h.retryAfterS?.coerceIn(0, MAX_WAIT_S) ?: return null
        val at = h.checkedAtMs ?: return wait
        return (wait - (nowMs - at).coerceAtLeast(0) / 1000).coerceAtLeast(0)
    }

    /** [text] for a probe, counted down to [nowMs]. */
    fun text(h: HealthReport, nowMs: Long = System.currentTimeMillis()): String = text(left(h, nowMs))
}

/** murmur_router `RouterError` kinds (docs/hybrid-architecture.md §1.2), surfaced as last error. */
object RouterErrors {
    const val NO_ENGINE_ENABLED = "no_engine_enabled"
    const val LOCAL_NOT_READY = "local_not_ready"
    const val SERVER_NOT_CONFIGURED = "server_not_configured"
    const val SERVER_UNAVAILABLE = "server_unavailable"
    const val BAD_CONFIG = "bad_config"
    /** D112: locked out by the server; the message is the sentence to show ([Lockout.text]). */
    const val THROTTLED = Lockout.CODE
    val KINDS = listOf(NO_ENGINE_ENABLED, LOCAL_NOT_READY, SERVER_NOT_CONFIGURED, SERVER_UNAVAILABLE, BAD_CONFIG, THROTTLED)

    /** User-facing wording for the router's cloud rule: an http:// base URL at a public address (D18). */
    const val CLOUD_NEEDS_TLS = "Provider needs TLS — use an https:// base URL"

    /** The router refused a cloud base URL that is http:// to a public address (`CloudSettings::validate`). */
    fun cloudNeedsTls(message: String?) = message?.contains("https:// is required", ignoreCase = true) == true

    /** User-facing text for the bubble / main screen (§5 "Errors in normal UI"). */
    fun userMessage(kind: String?, message: String): String = ShellPages.uiPath(when (kind) {
        NO_ENGINE_ENABLED -> "Dictation disabled — choose where it runs in Settings"
        // D171: the router's sentence naming speech to text's engine.
        SERVER_UNAVAILABLE -> message.substringAfter(':', message).trim()
        THROTTLED -> message.ifBlank { Lockout.text(null) }
        SERVER_NOT_CONFIGURED -> "No server configured — set it up in Settings"
        LOCAL_NOT_READY -> "On-device speech model is not ready"
        "model_not_found" -> "Speech model file is missing (${message.substringAfter(':').trim()}). Re-import it."
        // The core's own words for a panic name a place in the code.
        else -> if ("internal error" in message) FailReason.OTHER else message
    })
}

/**
 * `ModelConfig.asr_engine`: whisper.cpp (any language) or Parakeet-TDT (English, D12).
 * [SHERPA_ONLINE] (zipformer, D33) is only used for a per-language model (Hebrew), never as the
 * user's default engine.
 */
enum class AsrEngine(val wire: String) { WHISPER("whisper"), PARAKEET("parakeet"), SHERPA_ONLINE("sherpa_online") }

/** crates/murmur-core `LanguageModel` (D33): one entry of [ModelConfig.languages]. */
data class LanguageModel(
    val asrEngine: AsrEngine,
    /** The sherpa-onnx model directory (or whisper file). */
    val asrPath: String,
    val parakeetDecoding: ParakeetDecoding = ParakeetDecoding.AUTO,
)

/** crates/murmur-core `ModelConfig`. [mockText] selects the core's `Mock` ASR backend. */
data class ModelConfig(
    /** whisper: the ggml-*.bin file; parakeet: the sherpa-onnx model directory. */
    val asrPath: String,
    val llmPath: String? = null,
    val threads: Int = 4,
    val mockText: String? = null,
    /** murmur-llm plugin path; null = the core's lookup (on Android: the packaged libmurmur_llm.so). */
    val llmLib: String? = null,
    val asrEngine: AsrEngine = AsrEngine.WHISPER,
    /** D22: Parakeet search mode; [ParakeetDecoding.AUTO] is omitted from the JSON. Whisper ignores it. */
    val parakeetDecoding: ParakeetDecoding = ParakeetDecoding.AUTO,
    /** D33 per-language models keyed by ISO 639-1 code (`he`); omitted from the JSON when empty. */
    val languages: Map<String, LanguageModel> = emptyMap(),
    /**
     * Shell-only (murmur-ffi): load only the model this language routes to
     * (`MurmurCore::load_models_for`), so the phone keeps one ASR model in RAM. Null = load all.
     */
    val loadLanguage: String? = null,
    /**
     * D34 / D119: the language-ID model (`ggml-tiny-q5_1.bin`); with [languages] set, an
     * Automatic dictation is identified, and a one-model load reports the language whose model
     * it lacks ([CorePoll.languageWanted]). Omitted from the JSON when null.
     */
    val lidPath: String? = null,
) {
    /** The ASR model this config actually loads: the [loadLanguage] entry, else the default. */
    val routed: LanguageModel
        get() = loadLanguage?.let { languages[it] } ?: LanguageModel(asrEngine, asrPath, parakeetDecoding)

    /** One language's own model loads ([loadLanguage] names a [languages] entry), not the default one. */
    val loadsRoute: Boolean get() = loadLanguage != null && languages.containsKey(loadLanguage)
}

/**
 * crates/murmur-core `ParakeetDecoding`. AUTO loads a second recognizer (≈ +0.6 GB RSS)
 * so hotword-free decodes run greedy and an empty beam result is retried greedy; GREEDY keeps one
 * recognizer without hotword biasing; BEAM is the pre-D22 behaviour.
 */
enum class ParakeetDecoding(val wire: String) {
    AUTO("auto"), GREEDY("greedy"), BEAM("beam");

    companion object {
        fun fromWire(w: String?): ParakeetDecoding? = entries.firstOrNull { it.wire == w }
    }
}

enum class CleanupLevel(val wire: String) { NONE("none"), LIGHT("light"), MEDIUM("medium"), HIGH("high") }

enum class Style(val wire: String) {
    FORMAL("formal"), CASUAL("casual"), VERY_CASUAL("very_casual"), EXCITED("excited"),
    /** The Code style group's fixed style (D134); not a user choice. */
    CODE("code");

    companion object {
        fun fromWire(w: String?): Style? = entries.firstOrNull { it.wire == w }
    }
}

/**
 * Per-bucket style (murmur-core `Styles`). D27 layer 1: chat buckets default to CASUAL
 * (no final period in chats), email and everything else FORMAL.
 */
data class Styles(
    val personal: Style = Style.CASUAL,
    val work: Style = Style.CASUAL,
    val email: Style = Style.FORMAL,
    val other: Style = Style.FORMAL,
) {
    /** murmur-core `Styles::for_category` on the [FieldContext.appCategory] wire name. */
    fun forCategory(category: String): Style = when (category) {
        "personal_chat" -> personal
        "work_chat" -> work
        "email" -> email
        "code", "terminal", "ai_prompt" -> Style.CODE
        else -> other
    }
}

/**
 * Shared dictionary/snippet export row `{word, replacement, isSnippet, uses}`. D213: [uses] = dictations
 * whose text held the entry's term ([DictionaryStore.recordUse]); ranks it for the AI cleanup.
 */
data class DictEntry(val word: String, val replacement: String? = null, val isSnippet: Boolean = false, val uses: Int = 0)

/**
 * murmur_router `SessionRoute`: the route a live session is on (`nativeStartSessionInfo` /
 * `nativePoll`). [provider]/[model] only for `cloud`, [server] only for `remote`; [fallback] =
 * why the first route is not the one in use.
 */
data class SessionRoute(
    /** "local" | "remote" | "cloud" */
    val engine: String,
    val provider: String? = null,
    val model: String? = null,
    val server: String? = null,
    val fallback: String? = null,
    /** Shell-side (not in the route JSON): StartInfo / RouterPoll `loading` (D24 on-demand phone model). */
    val loading: Boolean = false,
    /** Shell-side: what the bubble says while [loading] instead of "Loading phone model…" (D55: the model a dictation waits for). */
    val loadingLabel: String? = null,
)

/** `StartInfo` JSON: `queued` = the server accepted but has no free worker yet. */
data class StartInfo(
    val queued: Boolean = false,
    val route: SessionRoute? = null,
    /** D24: the server is unreachable and the phone model is loading on demand ("Loading phone model…"). */
    val loading: Boolean = false,
)

/** `RouterPoll` JSON (`SessionPoll` + live `route`). */
data class CorePoll(
    val partial: String? = null,
    /** D19, latched: the hands-free endpoint fired; finish the dictation. Always false without `endpoint_silence_ms`. */
    val endpointReached: Boolean = false,
    val speechMs: Long = 0,
    val trailingSilenceMs: Long = 0,
    /** Absent with no session, or mid-recording when every route failed (keep the last label). */
    val route: SessionRoute? = null,
    /** D24: the phone model is being loaded for this session (audio is buffered). */
    val loading: Boolean = false,
    /** D119: language ID chose a language whose model is not loaded ([CommitResult.languageWanted]). */
    val languageWanted: String? = null,
)

/** murmur_router `RouteDiag` (D24): how the last committed session was routed, for the D21 debug log. */
data class RouteDiag(
    /** Time the start spent on the server (connect + hello + start); null = not tried. */
    val connectMs: Long? = null,
    /** The phone model was loaded on demand for this session. */
    val localCold: Boolean = false,
    val localLoadMs: Long? = null,
    val localLoadError: String? = null,
)

data class SessionConfig(
    val languages: List<String> = emptyList(),
    val dictionary: List<DictEntry> = emptyList(),
    val styles: Styles = Styles(),
    val cleanupLevel: CleanupLevel = CleanupLevel.NONE,
    val rawMode: Boolean = false,
    /** Hard core-side bound; the shell owns the real cap (5 min). */
    val maxSamples: Long = 300L * 16_000,
    val partialIntervalMs: Int? = null,
    val llmTimeoutMs: Long = 1500,
    // core-p1 session flags (all default on in the core; the shell always sends them).
    val vad: Boolean = true,
    val hallucinationGuard: Boolean = true,
    /** Deterministic spoken cleanup (punctuation words, fillers, backtracking, ITN). User pref. */
    val spokenCleanup: Boolean = true,
    val llmPrefill: Boolean = true,
    /**
     * D19 hands-free endpointing: trailing silence (ms, 300-10000) after which `poll()` reports
     * `endpoint_reached`. Hands-free sessions only; null (omitted from the JSON) for push-to-talk.
     */
    val endpointSilenceMs: Int? = null,
    /**
     * D22 live transcription: decode each finished phrase while the user keeps talking, cutting
     * in pauses of at least this long (dictations always send 800, D114). Null (omitted) = off,
     * as for call recordings. The core turns it off by itself for engines that must not see audio
     * before commit (cloud, D18).
     */
    val segmentPauseMs: Int? = null,
    /** D119: a re-run of a kept recording: the core asks for no other model, so its text is final. */
    val lidRerun: Boolean = false,
)

/** crates/murmur-core `FieldContext`; [before]/[after] ≤ 500 chars (shell truncates). */
data class FieldContext(
    val appId: String = "",
    val urlHost: String = "",
    /** email | work_chat | personal_chat | ai_prompt | terminal | document | code | other */
    val appCategory: String = "other",
    val before: String = "",
    val selected: String = "",
    val after: String = "",
    val screenWords: List<String> = emptyList(),
)

enum class CommitStatus { FORMATTED, RAW_TRANSCRIPT, EMPTY, ERROR }

data class Timings(
    val audioMs: Long = 0,
    val asrMs: Long = 0,
    val llmMs: Long = 0,
    val postprocessMs: Long = 0,
    val totalMs: Long = 0,
    val droppedSamples: Long = 0,
    /** D22: commit waited this long for a decode already in flight (preview / segment); part of [totalMs]. */
    val waitMs: Long = 0,
    /** D22: pieces that went to ASR (closed segments + tail); 0 = segmentation off. */
    val segments: Long = 0,
    /** D22: ASR time spent while recording on pieces whose text was used (not part of [asrMs]). */
    val preAsrMs: Long = 0,
    /** Core VAD speech in the dictation (0 = none found); null = VAD off / older core. */
    val speechMs: Long? = null,
    /** Peak sample level in dBFS (-120 = digital silence); null = older core / no audio. */
    val peakDbfs: Int? = null,
)

/** A key the shell sends between text runs (crates/murmur-core `paste::PasteKey`). */
enum class PasteKey(val wire: String) {
    /** Spoken "press enter"; always last. */
    ENTER("Enter"),
    TAB("Tab"),
    /** Paste boundary: finish inserting, pause briefly, continue. No key is sent. */
    BREAK("Break"),
}

/** CommitResult.segments entry: `{"text": "…"}` or `{"key": "Enter"|"Tab"|"Break"}` (CR-2). */
sealed interface PasteSegment {
    data class Text(val text: String) : PasteSegment
    data class Key(val key: PasteKey) : PasteSegment
}

/**
 * CommitResult.route (D17): which engine produced the result. Set by murmur_router only;
 * null when the result came straight from a MurmurCore handle (or an older native lib).
 */
data class RouteInfo(
    /** "local" | "remote" | "cloud" (D18) */
    val engine: String,
    /**
     * connect_failed, auth_failed, proto_mismatch, busy, timeout, disconnected, circuit_open, server_not_configured,
     * local_not_ready; D18: cloud_not_configured, budget_exceeded, quota_exceeded, provider_error; D112: throttled
     */
    val fallback: String? = null,
    /** "host:port" */
    val server: String? = null,
    val rttMs: Long? = null,
    val queueMs: Long? = null,
    val serverCore: String? = null,
    /** D18, cloud results only: provider id, model, billed audio, cost (reported, or estimated when [costEstimated]). */
    val provider: String? = null,
    val model: String? = null,
    val billedAudioMs: Long? = null,
    val costUsd: Double? = null,
    val costEstimated: Boolean? = null,
    /**
     * D22, router only: wall time of `Router::commit` on the phone = release → result including
     * the network for server results (a server's own `total_ms` excludes it). The latency to show.
     */
    val clientMs: Long? = null,
    /** D28: who ran the AI cleanup: "local" | "cloud" (OpenRouter) | "server"; null = no LLM step. */
    val llmEngine: String? = null,
    val llmModel: String? = null,
    /** D28: what the cloud cleanup cost (exact `usage.cost`, else an estimate). */
    val llmCostUsd: Double? = null,
    /** D30, only when AI cleanup (cloud) was tried: what produced the text, "cloud" | "local" | "rules". */
    val cleanupRoute: String? = null,
    /** D30: why AI cleanup fell back (llm_timeout, llm_empty, llm_error: <code>). */
    val cloudFallback: String? = null,
    /** Debug log only: why AI cleanup fell back, in detail (timeout, error, empty answer). */
    val fallbackDetail: String? = null,
)

/** D28 `CommitResult.llm` (`murmur_core::CleanUsage`): the LLM step's usage; null when it did not run. */
data class CleanUsage(
    val engine: String = "local",
    val model: String? = null,
    val costUsd: Double? = null,
    val costEstimated: Boolean = false,
    val generationId: String? = null,
    val ttftMs: Long? = null,
    val latencyMs: Long? = null,
)

/**
 * D119: what [CommitResult.languageWanted] / [CorePoll.languageWanted] say for the default
 * model: the core's `DEFAULT_LANGUAGE` (crates/murmur-core/src/engine.rs), the language
 * language ID gives the default model; no language route has it.
 */
const val DEFAULT_MODEL_LANGUAGE = "en"

data class CommitResult(
    val status: CommitStatus,
    val asrText: String = "",
    val finalText: String = "",
    val language: String? = null,
    val timings: Timings = Timings(),
    val pressEnter: Boolean = false,
    val fallbackReason: String? = null,
    /** D167: the AI cleanup engine that failed (`local` | `server` | `cloud`), with [fallbackReason]. */
    val fallbackEngine: String? = null,
    val truncated: Boolean = false,
    val error: String? = null,
    /** Paste plan: [finalText] split at {{BREAK}}/{{TAB}}, plus a trailing Enter for press_enter. */
    val segments: List<PasteSegment> = emptyList(),
    /** [finalText] without paste markers (history, copy-last). */
    val plainText: String = "",
    /** EMPTY only: no_audio | no_speech | blank_asr | hallucination | only_filler. */
    val emptyReason: String? = null,
    val route: RouteInfo? = null,
    /** D28: the LLM step's usage (engine, model, cost, ttft); null = LLM off, skipped or refused up front. */
    val llm: CleanUsage? = null,
    /** D90: a transform applied after the commit (the translation); not from the core's JSON. */
    val applied: AppliedTransform? = null,
    /** D180: what the plugin run did (History's detail page); not from the core's JSON. */
    val plugin: dev.murmur.data.PluginTrace? = null,
    /**
     * D119: language ID chose a language whose model the phone did not have loaded (the text
     * is from the loaded one): `he`, or `en` for the default model. Null otherwise.
     */
    val languageWanted: String? = null,
) {
    /** What to paste: [segments] when the core sent them, else the pre-core-p1 fields. */
    fun pastePlan(): List<PasteSegment> = segments.ifEmpty {
        buildList {
            if (finalText.isNotBlank()) add(PasteSegment.Text(finalText))
            if (pressEnter && isNotEmpty()) add(PasteSegment.Key(PasteKey.ENTER))
        }
    }

    /** History / copy text: [plainText], else [finalText] (older libs). */
    val historyText: String get() = plainText.ifEmpty { finalText }

    /** What was typed: the [applied] transform's text, else [historyText]. */
    val typedText: String get() = applied?.text ?: historyText
}

/**
 * D90: what replaced the dictation when it was typed ([name] e.g. "Translate to French"). History
 * keeps the dictation itself and shows this beside it (Windows' `AppliedTransform`).
 */
data class AppliedTransform(val name: String, val text: String)

/** murmur_core `learn::Candidate`; [looksLikeName]: the correction reads as a name (D68, `learn::looks_like_name`). */
data class LearnCandidate(val original: String, val corrected: String, val looksLikeName: Boolean = false)

/**
 * StrictMode-style guard: native calls that can block (model load, session start
 * on the server route, commit, probes) must never run on the main thread. [NativeMurmurCore] and
 * [FakeMurmurCore] call [check] on entry; the app wires [isMainThread] to the main Looper and
 * [onViolation] to a loud log line, tests wire both to assertions.
 */
object BlockingCalls {
    @Volatile var isMainThread: () -> Boolean = { false }
    @Volatile var onViolation: (String) -> Unit = {}

    fun check(what: String) {
        if (isMainThread()) onViolation(what)
    }
}
