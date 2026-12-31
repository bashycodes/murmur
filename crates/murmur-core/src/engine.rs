//! Session engine: handle, ring buffer, core-owned worker thread, commit
//! pipeline (ASR -> optional LLM -> deterministic post-processing).

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::asr::{
    build_initial_prompt, dedupe_terms, prior_words, AbortFlag, AsrEngine, AsrError, AsrOutput,
    AsrPurpose, AsrRequest,
};
use crate::cleanup::{self, CleanOutcome, Cleaner};
use crate::config::{
    english_rules, primary_language, AppCategory, CleanupLevel, FieldContext, LanguageModel,
    ModelConfig, SessionConfig, SAMPLE_RATE,
};
use crate::dictionary::Dictionary;
use crate::endpoint::{EndpointState, Endpointer};
use crate::learn::{self, Candidate};
use crate::lid::{self, LanguageId};
use crate::llm_keep::{self, KeptLlm, LlmKey, LlmSlot};
#[cfg(feature = "whisper")]
use crate::load_timings::WhisperBackend;
use crate::load_timings::{ms_since, LoadBackend, LoadTimings, ModelKind, ModelTiming, Phase};
use crate::paste::{self, PasteSegment};
use crate::postprocess::{self, DictMatcher};
use crate::quiet_panic::{quietly, relock};
use crate::segment::{self, SegmentParams, Segmenter};
use crate::{hallucination, vad};

mod finish;
mod language;
mod load;

pub use finish::*;
use language::*;
use load::*;

/// Partials decode at most this much trailing audio: `commit` waits for
/// the decode in flight (it cannot be interrupted), and a full 30 s window
/// cost up to 0.9 s there. Older audio is shown as a leading "… ".
const PARTIAL_WINDOW: usize = SAMPLE_RATE * 12;
/// Preview prefix when the window does not reach back to the start.
const PARTIAL_ELLIPSIS: &str = "… ";
/// No new preview once this much trailing silence follows speech that the
/// last preview already covered: the user is probably about to release,
/// and the decode would only delay the commit.
const PARTIAL_SKIP_SILENCE_MS: u64 = 400;
const WORKER_TICK: Duration = Duration::from_millis(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CommitStatus {
    /// LLM cleanup ran and passed the guardrail.
    Formatted,
    /// Post-processed ASR text (LLM off, skipped, failed or timed out).
    RawTranscript,
    /// No speech.
    Empty,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timings {
    pub audio_ms: u64,
    pub asr_ms: u64,
    pub llm_ms: u64,
    pub postprocess_ms: u64,
    /// Wall time inside `commit()` (release -> text ready).
    pub total_ms: u64,
    /// Samples lost because the ring buffer was full.
    pub dropped_samples: u64,
    /// Audio actually given to ASR after VAD trimming (0 = ASR skipped).
    #[serde(default)]
    pub asr_audio_ms: u64,
    /// Time `commit` waited for the worker to finish what it was doing (a
    /// live-preview or segment decode in flight) before its own work began.
    /// Included in `total_ms`, not in `asr_ms`. Omitted when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wait_ms: u64,
    /// Pause-segmented decoding (D22): pieces that went to ASR (closed
    /// segments + tail). 0 = segmentation off. Omitted when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub segments: u64,
    /// D22: ASR time spent while recording on pieces whose text was used
    /// (not part of `asr_ms`, which is ASR time inside `commit`). Omitted
    /// when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pre_asr_ms: u64,
    /// VAD speech heard in the whole dictation (sum over pieces when
    /// segmented); `Some(0)` = VAD found none, `None` = VAD off. With
    /// `empty_reason: blank_asr` it tells "the ASR heard speech and
    /// returned nothing" from "the VAD failed open on noise".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_ms: Option<u64>,
    /// Peak sample level of the session audio in dBFS, rounded
    /// ([`PEAK_DBFS_FLOOR`] for digital silence); `None` = no audio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_dbfs: Option<i32>,
    /// H6 (D34, D106): total time spent identifying the spoken language of
    /// an auto-detect dictation, summed over all its windows, whether they
    /// were scored while recording (hidden from the user) or at commit.
    /// Not a release-latency figure: `asr_ms` / `total_ms` are. Omitted
    /// when 0 (language ID off).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lid_ms: u64,
    /// Hotword phrases the decoder got for this dictation
    /// ([`AsrEngine::hotwords_used`]); 0 for engines that take none and
    /// when nothing was decoded (no speech). A count, never the phrases.
    /// Omitted when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hotwords: u64,
    /// Entries on the DICTIONARY and SCREEN NAMES lines of the prompt the
    /// cleaner that ran was given ([`cleanup::CleanUsage::prompt_counts`];
    /// zero when none ran), flat as `dict_terms_in_prompt` and
    /// `screen_names_in_prompt`, each omitted when 0. Counts, never words.
    #[serde(flatten)]
    pub prompt_counts: cleanup::PromptCounts,
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// `Timings::peak_dbfs` of all-zero audio.
pub const PEAK_DBFS_FLOOR: i32 = -120;

/// Peak level of `pcm` (samples in -1..1) in whole dBFS.
fn peak_dbfs(pcm: &[f32]) -> i32 {
    let peak = pcm.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak <= 0.0 {
        return PEAK_DBFS_FLOOR;
    }
    ((20.0 * peak.log10()).round() as i32).clamp(PEAK_DBFS_FLOOR, 0)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitResult {
    pub status: CommitStatus,
    pub asr_text: String,
    pub final_text: String,
    pub language: Option<String>,
    pub timings: Timings,
    /// Shell should send Enter after inserting (spoken "press enter").
    pub press_enter: bool,
    /// Why the LLM output was not used, when it should have been.
    pub fallback_reason: Option<String>,
    pub truncated: bool,
    pub error: Option<String>,
    /// `final_text` as a paste plan: text runs split at the `{{BREAK}}` /
    /// `{{TAB}}` markers, plus a trailing Enter when `press_enter` is set.
    /// Empty when there is nothing to paste.
    #[serde(default)]
    pub segments: Vec<PasteSegment>,
    /// `final_text` without paste markers (history, "paste last").
    #[serde(default)]
    pub plain_text: String,
    /// Why an EMPTY result is empty: `no_audio`, `no_speech` (VAD: ASR was
    /// skipped), `blank_asr`, or `hallucination` (`asr_text` holds the
    /// suppressed phrase). `None` for other statuses.
    #[serde(default)]
    pub empty_reason: Option<String>,
    /// Which engine produced this result (hybrid router, D17). `MurmurCore`
    /// never sets it; `murmur_router::Router` always does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<RouteInfo>,
    /// The LLM step of this commit, when it ran (engine `local`/`cloud`,
    /// model, cost, generation id, TTFT; D28 debug-log fields). Omitted
    /// while `None` (LLM off or skipped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llm: Option<cleanup::CleanUsage>,
    /// D30: what produced `final_text`: `"cloud"` (AI cleanup), `"local"`
    /// (fallback rules, then the on-device LLM) or `"rules"` (fallback
    /// rules alone). Set only when AI cleanup was tried (a cloud cleaner
    /// is active).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_route: Option<String>,
    /// D30: why AI cleanup gave no answer (`llm_timeout`, `llm_empty`,
    /// `llm_error: <code>`) when it was tried and the fallback pipeline
    /// ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_fallback: Option<String>,
    /// Why AI cleanup fell back, in detail: the timeout, the error or the
    /// empty answer, for the debug log. Set only with `cloud_fallback`.
    #[serde(
        default,
        rename = "guard_detail",
        skip_serializing_if = "Option::is_none"
    )]
    pub fallback_detail: Option<String>,
    /// D119: as [`SessionPoll::language_wanted`], decided over the whole
    /// dictation at commit: the text was decoded on the resident model,
    /// which is not the one language ID chose. Omitted while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_wanted: Option<String>,
    /// D167: the AI cleanup engine whose failure `fallback_reason` reports
    /// (the cleaner's engine: `local`, `server` or `cloud`), so the shells
    /// can say "AI cleanup: the Murmur server failed". Set only with a failure
    /// (an error, timeout or empty answer); omitted while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_engine: Option<String>,
}

/// One poll of the live session (`MurmurCore::poll`, `Router::poll`): the
/// latest partial plus the hands-free endpoint signal (D19). Every field
/// defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionPoll {
    /// Same as `partial()`.
    pub partial: Option<String>,
    /// `SessionConfig.endpoint_silence_ms` of trailing silence followed
    /// speech: a hands-free shell should commit now. Latched; always false
    /// when endpointing is off or no session is active.
    pub endpoint_reached: bool,
    /// Speech heard so far (0 when endpointing is off).
    pub speech_ms: u64,
    /// Audio since the last speech (0 when endpointing is off).
    pub trailing_silence_ms: u64,
    /// D119: language ID chose a language whose model this one-model core
    /// does not hold ([`MurmurCore::load_models_for`] with `lid_path`): the
    /// shell should load that model and re-run the recording on it. A
    /// route key (`"he"`) or `"en"` for the default model. Omitted while
    /// `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language_wanted: Option<String>,
}

impl SessionPoll {
    pub fn new(partial: Option<String>, ep: Option<EndpointState>) -> Self {
        let ep = ep.unwrap_or_default();
        Self {
            partial,
            endpoint_reached: ep.reached,
            speech_ms: ep.speech_ms,
            trailing_silence_ms: ep.trailing_silence_ms,
            language_wanted: None,
        }
    }
}

/// Where a result came from (`docs/hybrid-architecture.md` §1.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RouteInfo {
    /// `"local"` or `"remote"`.
    pub engine: String,
    /// Why the preferred engine was not used: `connect_failed`,
    /// `auth_failed`, `proto_mismatch`, `busy`, `timeout`, `disconnected`,
    /// `circuit_open`, `server_not_configured`, `local_not_ready`.
    pub fallback: Option<String>,
    /// `"host:port"` of the server, when one was involved.
    pub server: Option<String>,
    pub rtt_ms: Option<u32>,
    pub queue_ms: Option<u32>,
    /// The server's murmur-core version (pipeline skew detection).
    pub server_core: Option<String>,
    /// Wall time of `Router::commit` on the client (release → result, so
    /// for a server result it includes the upload tail, the network and
    /// the server's queue). Set by `murmur_router::Router`; `MurmurCore` never
    /// sets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_ms: Option<u32>,
    /// Engine provider id for engines with several providers (opt-in cloud
    /// STT: the configured provider id, e.g. `"openrouter-1"`; `None` for
    /// local / own server).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Cloud STT model id (D18).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Audio the cloud provider billed (D18).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub billed_audio_ms: Option<u32>,
    /// Cloud cost of this dictation: provider-reported, or an estimate
    /// from the price table when `cost_estimated` (D18).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<Usd>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_estimated: Option<bool>,
    /// D28: engine of the LLM step (`"local"`, `"cloud"`; `"server"` for a
    /// server-cleaned result), its model and cloud cost. Set by the router
    /// from `CommitResult::llm`. Omitted while `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llm_engine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llm_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llm_cost_usd: Option<Usd>,
    /// D30: `CommitResult::cleanup_route` / `cloud_fallback` (which
    /// cleanup produced the text, and why AI cleanup's answer was not
    /// used), for the live route label and the debug log. Omitted while
    /// `None` (no cloud cleanup).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleanup_route: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud_fallback: Option<String>,
    /// `CommitResult::fallback_detail`, for the debug log only (never the
    /// route label). Omitted while `None`.
    #[serde(rename = "guard_detail", skip_serializing_if = "Option::is_none")]
    pub fallback_detail: Option<String>,
}

/// An amount in US dollars. A plain JSON number; a newtype only so the
/// structs holding it keep `Eq` (compared by bit pattern).
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Usd(pub f64);

impl Eq for Usd {}

impl std::hash::Hash for Usd {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.0.to_bits().hash(h)
    }
}

impl std::fmt::Display for Usd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "${:.4}", self.0)
    }
}

impl CommitResult {
    fn status(status: CommitStatus) -> Self {
        Self {
            status,
            asr_text: String::new(),
            final_text: String::new(),
            language: None,
            timings: Timings::default(),
            press_enter: false,
            fallback_reason: None,
            truncated: false,
            error: None,
            segments: Vec::new(),
            plain_text: String::new(),
            empty_reason: None,
            route: None,
            llm: None,
            cleanup_route: None,
            cloud_fallback: None,
            fallback_detail: None,
            language_wanted: None,
            fallback_engine: None,
        }
    }
    fn error(msg: impl Into<String>) -> Self {
        Self {
            error: Some(msg.into()),
            ..Self::status(CommitStatus::Error)
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CoreError {
    #[error("model load failed: {0}")]
    Load(String),
    #[error("core worker is gone")]
    WorkerGone,
    /// The ASR or LLM model file does not exist (checked before the engine
    /// is invoked).
    #[error("model not found: {path}")]
    ModelNotFound { path: String },
    /// The `murmur-llm` plugin library could not be opened from any lookup
    /// location (`tried`, in order, each with its loader error).
    #[error("llm plugin not found ({})", tried.join("; "))]
    LlmLibNotFound { tried: Vec<String> },
}

impl CoreError {
    /// Stable snake_case kind for FFI callers (`murmur_last_error_kind`).
    pub fn kind(&self) -> &'static str {
        match self {
            CoreError::Load(_) => "load",
            CoreError::WorkerGone => "worker_gone",
            CoreError::ModelNotFound { .. } => "model_not_found",
            CoreError::LlmLibNotFound { .. } => "llm_lib_not_found",
        }
    }
}

/// The ASR engines of a core (D33): the default one, plus one per
/// language from `ModelConfig::languages`.
#[derive(Clone)]
struct AsrRoutes {
    default: Arc<dyn AsrEngine>,
    /// `(language key, engine)`; keys as configured (`"he"`).
    by_language: Vec<(String, Arc<dyn AsrEngine>)>,
    /// H6 (D34): identifies an auto-detect dictation's language so it can
    /// take a `by_language` route. `None` = auto-detect uses `default`.
    lid: Option<Arc<dyn LanguageId>>,
    /// D119: a one-model core ([`MurmurCore::load_models_for`]) with an
    /// identifier: the routes it was configured with but does not hold.
    /// `None` for a core that holds all its models.
    resident: Option<Resident>,
}

/// D119: what a one-model core holds and what it does not.
#[derive(Clone, Debug)]
struct Resident {
    /// The route key `default` serves (`None` = the default model).
    loaded: Option<String>,
    /// Every configured route key (`ModelConfig::languages`).
    routes: Vec<String>,
}

impl Resident {
    /// The route key serving `language` (`None` = the default model).
    fn key_for(&self, language: Option<&str>) -> Option<String> {
        let w = primary_language(language?)?;
        self.routes
            .iter()
            .find(|k| primary_language(k).as_deref() == Some(w.as_str()))
            .cloned()
    }

    /// The language to ask the shell for when `language` (a [`lid::choose`]
    /// answer) needs a model this core does not hold, else `None`.
    fn wanted(&self, language: Option<&str>) -> Option<String> {
        let key = self.key_for(language);
        (key != self.loaded).then(|| key.unwrap_or_else(|| DEFAULT_LANGUAGE.to_string()))
    }
}

impl AsrRoutes {
    /// The engine for a session, and the language key when it is a
    /// language route: the forced language's entry, else the default
    /// engine (auto-detect included).
    fn pick(&self, cfg: &SessionConfig) -> (Arc<dyn AsrEngine>, Option<String>) {
        match cfg.forced_language().and_then(|l| self.route(l)) {
            Some((k, e)) => (e.clone(), Some(k.clone())),
            None => (self.default.clone(), None),
        }
    }

    /// The `by_language` entry for `language` (matched by primary code).
    fn route(&self, language: &str) -> Option<&(String, Arc<dyn AsrEngine>)> {
        let w = primary_language(language)?;
        self.by_language
            .iter()
            .find(|(k, _)| primary_language(k).as_deref() == Some(w.as_str()))
    }

    /// H6: true when a session must have its language identified before
    /// decoding: auto-detect, with an identifier and a language route. Not
    /// on a one-model core's re-run, which has no other model to ask for.
    fn needs_lid(&self, cfg: &SessionConfig) -> bool {
        self.lid.is_some()
            && !self.route_keys().is_empty()
            && cfg.forced_language().is_none()
            && !(self.resident.is_some() && cfg.lid_rerun)
    }

    /// Every language route key, held or not (D119).
    fn route_keys(&self) -> Vec<&str> {
        match &self.resident {
            Some(r) => r.routes.iter().map(String::as_str).collect(),
            None => self.by_language.iter().map(|(k, _)| k.as_str()).collect(),
        }
    }

    /// The languages an identifier chooses between: the session's own
    /// list when it names several, else the default model's language
    /// ([`DEFAULT_LANGUAGE`]) and every route.
    fn lid_candidates(&self, cfg: &SessionConfig) -> Vec<String> {
        let mut c: Vec<String> = Vec::new();
        let listed: Vec<String> = cfg
            .languages
            .iter()
            .filter_map(|l| primary_language(l))
            .collect();
        let src = if listed.len() >= 2 {
            listed
        } else {
            std::iter::once(DEFAULT_LANGUAGE.to_string())
                .chain(self.route_keys().into_iter().filter_map(primary_language))
                .collect()
        };
        for l in src {
            if !c.contains(&l) {
                c.push(l);
            }
        }
        c
    }
}

/// The language of the default model as far as language ID is concerned
/// (D34): auto-detect is English-first (D33 decision 6).
const DEFAULT_LANGUAGE: &str = "en";

enum Ctrl {
    Start {
        id: u64,
        cfg: Box<SessionConfig>,
        consumer: rtrb::Consumer<i16>,
        spill: Spill,
        /// Set by `cancel()` / a newer `start_session`: stops this
        /// session's segment decodes (D22).
        abort: Arc<AtomicBool>,
    },
    Commit {
        id: u64,
        /// The session's field context, snapshotted when `commit` was
        /// called: a `start_session` overlapping this commit resets the
        /// shared one for the next dictation.
        ctx: Box<FieldContext>,
        reply: mpsc::Sender<CommitResult>,
        /// Set by `cancel()` while this commit runs.
        abort: Arc<AtomicBool>,
        /// When `commit()` sent it (`timings.wait_ms`).
        sent: Instant,
    },
    Cancel {
        id: u64,
    },
    /// Replace the cleaner from the next commit on (D28 `set_cleaner`).
    SetCleaner(Option<Arc<dyn Cleaner>>),
    Shutdown,
}

/// Audio that did not fit the ring, read by the worker after the ring.
/// One `Arc` per session, held by its `Producer` and its `Session`.
type Spill = Arc<Mutex<SpillBuf>>;

#[derive(Default)]
struct SpillBuf {
    pcm: Vec<i16>,
    /// Audio past `max_samples` was dropped (the result is `truncated`).
    capped: bool,
}

struct Producer {
    id: u64,
    prod: rtrb::Producer<i16>,
    /// Overflow of a full ring, in order after it: a recording pushed
    /// faster than real time (History retry, re-run, a server queue)
    /// loses nothing while the worker is busy decoding.
    spill: Spill,
    /// Samples taken so far (ring + spill); the spill stops at `max_samples`.
    taken: usize,
    max_samples: usize,
    /// Hands-free endpointing, fed on the pushing thread so a long partial
    /// decode on the worker cannot delay the signal.
    endpointer: Option<Endpointer>,
}

struct Shared {
    producer: Mutex<Option<Producer>>,
    context: Mutex<FieldContext>,
    partial: Mutex<Option<String>>,
    dictionary: Mutex<Dictionary>,
    dropped: AtomicU64,
    next_id: AtomicU64,
    /// Bumped by every `set_context` (drives LLM prefill-ahead).
    context_ver: AtomicU64,
    /// DictMatcher compilations (the cache is keyed by dictionary).
    dict_builds: AtomicU64,
    /// Set by commit/cancel so an in-flight partial decode stops early.
    stop_partial: Arc<AtomicBool>,
    /// Id of the session whose partial may be shown (0 = none). A partial
    /// decode publishes only while this still equals its session id, so a
    /// decode of a cancelled/committed session that finishes late never
    /// shows up in the next session's preview.
    current: AtomicU64,
    /// The commit in progress: its session id and abort flag.
    inflight: Mutex<Option<(u64, Arc<AtomicBool>)>>,
    /// Abort flag of the latest session's segment decodes (D22). Not set by
    /// `commit`: a segment decode in flight at release is work the commit
    /// needs anyway.
    session_abort: Mutex<Arc<AtomicBool>>,
    /// D119: `(session id, language)` once language ID asked a one-model
    /// core for a model it does not hold (read by `poll`).
    wanted: Mutex<Option<(u64, String)>>,
}

impl Shared {
    /// Session `id` ended: hide its preview and stop late decodes from
    /// publishing one (a newer session keeps its own).
    fn clear_partial(&self, id: u64) {
        let mut p = self.partial.lock().unwrap();
        if self
            .current
            .compare_exchange(id, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            *p = None;
        }
    }
}

/// Opaque core handle (§9 `Handle`). One active session at a time.
pub struct MurmurCore {
    shared: Arc<Shared>,
    /// The cleaner the core was built with (the on-device LLM).
    cleaner_info: Option<Arc<dyn Cleaner>>,
    /// The cleaner commits use: `cleaner_info` unless `set_cleaner` replaced it.
    active_cleaner: Mutex<Option<Arc<dyn Cleaner>>>,
    load_timings: LoadTimings,
    /// The load `cleaner_info` came from, when it is a loaded on-device
    /// LLM ([`MurmurCore::keep_llm`]).
    llm_key: Option<LlmKey>,
    ctrl: mpsc::Sender<Ctrl>,
    worker: Option<JoinHandle<()>>,
}

impl MurmurCore {
    /// Load models and keep them warm until [`MurmurCore::unload`] / drop:
    /// the default ASR model, every model in `cfg.languages` (D33) and the
    /// LLM. Sessions whose forced language has a map entry decode on that
    /// model, all others on the default one.
    pub fn load_models(cfg: &ModelConfig) -> Result<Self, CoreError> {
        let mut load = Load::start(&llm_keep::SLOT, cfg);
        let mut by_language = Vec::with_capacity(cfg.languages.len());
        for (k, m) in &cfg.languages {
            by_language.push((k.clone(), load.add(load_asr(m, cfg, Some(k))?)));
        }
        let default = load.add(load_asr(&cfg.default_model(), cfg, None)?);
        let lid = load_lid(cfg)?.map(|l| load.add(l));
        let routes = AsrRoutes {
            default,
            by_language,
            lid,
            resident: None,
        };
        load.finish(cfg, routes)
    }

    /// Like [`MurmurCore::load_models`] but with one ASR model in memory
    /// (D33 decision 4, for RAM-tight shells such as Android): the model
    /// that serves `language` ([`ModelConfig::language_route`]: the map
    /// entry, else the default model), plus the LLM. Every session then
    /// decodes on that model, whatever its language, so the shell reloads
    /// when the user switches to a language that routes elsewhere (compare
    /// `language_route` of the old and new language). Before freeing the
    /// old core it can [`MurmurCore::keep_llm`], which this load then reuses
    /// instead of loading the LLM again.
    ///
    /// D119: with `lid_path` (and a language route) the language-ID model
    /// loads too: an auto-detect session is identified as on a full core,
    /// and when the language needs the model this core does not hold, the
    /// session still decodes on the loaded one and reports the language
    /// ([`SessionPoll::language_wanted`], [`CommitResult::language_wanted`])
    /// so the shell can switch models and re-run the recording.
    pub fn load_models_for(cfg: &ModelConfig, language: Option<&str>) -> Result<Self, CoreError> {
        Self::load_models_for_in(&llm_keep::SLOT, cfg, language)
    }

    fn load_models_for_in(
        slot: &LlmSlot,
        cfg: &ModelConfig,
        language: Option<&str>,
    ) -> Result<Self, CoreError> {
        let mut load = Load::start(slot, cfg);
        let loaded = cfg.language_route(language).map(|k| k.to_string());
        let asr = load.add(match loaded.as_deref() {
            Some(k) => load_asr(&cfg.languages[k], cfg, Some(k))?,
            None => load_asr(&cfg.default_model(), cfg, None)?,
        });
        let lid = load_lid(cfg)?.map(|l| load.add(l));
        let resident = lid.is_some().then(|| Resident {
            loaded,
            routes: cfg.languages.keys().cloned().collect(),
        });
        load.finish(
            cfg,
            AsrRoutes {
                default: asr,
                by_language: Vec::new(),
                lid,
                resident,
            },
        )
    }

    /// Load 3: hold this core's on-device LLM for the next load that names
    /// the same model, thread count and plugin ([`crate::llm_keep`]), so a
    /// language switch reloads only the speech model. Call it before
    /// freeing this core. Returns whether there was an LLM to keep (none
    /// for cores built from engines, or without `llm_path`).
    pub fn keep_llm(&self) -> bool {
        self.keep_llm_in(&llm_keep::SLOT)
    }

    fn keep_llm_in(&self, slot: &LlmSlot) -> bool {
        let (Some(key), Some(c)) = (&self.llm_key, &self.cleaner_info) else {
            return false;
        };
        slot.keep((key.clone(), c.clone()));
        true
    }

    /// How long this core's load took, per model and phase (empty for
    /// cores built from engines).
    pub fn load_timings(&self) -> &LoadTimings {
        &self.load_timings
    }

    /// Build a core around caller-supplied engines (tests, custom backends).
    pub fn from_engines(asr: Arc<dyn AsrEngine>, cleaner: Option<Arc<dyn Cleaner>>) -> Self {
        Self::from_language_engines(asr, Vec::new(), cleaner)
    }

    /// [`MurmurCore::from_engines`] with per-language engines (D33): a
    /// session whose forced language matches a key (`"he"`; matched like
    /// [`ModelConfig::language_route`]) decodes on that engine, every other
    /// session on `default`.
    pub fn from_language_engines(
        default: Arc<dyn AsrEngine>,
        by_language: Vec<(String, Arc<dyn AsrEngine>)>,
        cleaner: Option<Arc<dyn Cleaner>>,
    ) -> Self {
        Self::from_language_engines_with_lid(default, by_language, None, cleaner)
    }

    /// [`MurmurCore::from_language_engines`] with a language identifier
    /// (H6, D34): an auto-detect session with `lid` and at least one
    /// language engine has its first [`crate::lid::LID_SAMPLES`] of speech
    /// identified and decodes on that language's engine when there is one.
    pub fn from_language_engines_with_lid(
        default: Arc<dyn AsrEngine>,
        by_language: Vec<(String, Arc<dyn AsrEngine>)>,
        lid: Option<Arc<dyn LanguageId>>,
        cleaner: Option<Arc<dyn Cleaner>>,
    ) -> Self {
        Self::from_routes(
            AsrRoutes {
                default,
                by_language,
                lid,
                resident: None,
            },
            cleaner,
        )
    }

    /// D119: a one-model core as [`MurmurCore::load_models_for`] builds it
    /// with a language identifier: `engine` serves route `loaded` (`None` =
    /// the default model) of the configured `routes`; an auto-detect
    /// session identified as another route's language decodes on `engine`
    /// and reports that language.
    pub fn from_resident_engine_with_lid(
        engine: Arc<dyn AsrEngine>,
        loaded: Option<String>,
        routes: Vec<String>,
        lid: Arc<dyn LanguageId>,
        cleaner: Option<Arc<dyn Cleaner>>,
    ) -> Self {
        Self::from_routes(
            AsrRoutes {
                default: engine,
                by_language: Vec::new(),
                lid: Some(lid),
                resident: Some(Resident { loaded, routes }),
            },
            cleaner,
        )
    }

    fn from_routes(routes: AsrRoutes, cleaner: Option<Arc<dyn Cleaner>>) -> Self {
        let shared = Arc::new(Shared {
            producer: Mutex::new(None),
            context: Mutex::new(FieldContext::default()),
            partial: Mutex::new(None),
            dictionary: Mutex::new(Dictionary::default()),
            dropped: AtomicU64::new(0),
            next_id: AtomicU64::new(1),
            dict_builds: AtomicU64::new(0),
            context_ver: AtomicU64::new(0),
            stop_partial: Arc::new(AtomicBool::new(false)),
            current: AtomicU64::new(0),
            inflight: Mutex::new(None),
            session_abort: Mutex::new(Arc::new(AtomicBool::new(false))),
            wanted: Mutex::new(None),
        });
        let (tx, rx) = mpsc::channel();
        let ws = shared.clone();
        let cleaner_info = cleaner.clone();
        let worker = std::thread::Builder::new()
            .name("murmur-core-worker".into())
            .spawn(move || {
                Worker {
                    shared: ws,
                    routes,
                    cleaner,
                    session: None,
                    failed: None,
                    dict_cache: None,
                }
                .run(rx)
            })
            .expect("spawn worker");
        Self {
            shared,
            active_cleaner: Mutex::new(cleaner_info.clone()),
            cleaner_info,
            load_timings: LoadTimings::default(),
            llm_key: None,
            ctrl: tx,
            worker: Some(worker),
        }
    }

    /// Free models and stop the worker (Android onTrimMemory, idle timeout).
    /// Dropping joins the worker, which drops the ASR engine and the cleaner;
    /// `LlamaCleaner` joins its own thread, freeing context then model.
    pub fn unload(self) {}

    /// Begin a dictation. Replaces any session still open.
    pub fn start_session(&self, cfg: SessionConfig) -> Result<(), CoreError> {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        let (prod, consumer) = rtrb::RingBuffer::new(cfg.ring_capacity_samples.max(SAMPLE_RATE));
        *self.shared.context.lock().unwrap() = FieldContext::default();
        {
            let mut p = self.shared.partial.lock().unwrap();
            self.shared.current.store(id, Ordering::SeqCst);
            *p = None;
        }
        *self.shared.dictionary.lock().unwrap() = cfg.dictionary.clone();
        self.shared.dropped.store(0, Ordering::Relaxed);
        self.shared.stop_partial.store(false, Ordering::Relaxed);
        let abort = Arc::new(AtomicBool::new(false));
        std::mem::replace(
            &mut *self.shared.session_abort.lock().unwrap(),
            abort.clone(),
        )
        .store(true, Ordering::SeqCst);
        let spill = Spill::default();
        let mut slot = self.shared.producer.lock().unwrap();
        *slot = Some(Producer {
            id,
            prod,
            spill: spill.clone(),
            taken: 0,
            max_samples: cfg.max_samples,
            endpointer: Endpointer::for_session(&cfg),
        });
        self.ctrl
            .send(Ctrl::Start {
                id,
                cfg: Box::new(cfg),
                consumer,
                spill,
                abort,
            })
            .map_err(|_| CoreError::WorkerGone)
    }

    /// Non-blocking: copy PCM16 16 kHz mono into the ring buffer. Returns
    /// false when no session is active. What a full ring cannot take waits
    /// in a spill buffer, never on the worker; only overflow past
    /// `max_samples` is counted as dropped.
    pub fn push_audio(&self, pcm: &[i16]) -> bool {
        let mut slot = self.shared.producer.lock().unwrap();
        let Some(p) = slot.as_mut() else { return false };
        // Held while writing the ring too: the worker reads ring and spill
        // under it, so spilled audio never overtakes ring audio.
        let mut spill = p.spill.lock().unwrap();
        let to_ring = if spill.pcm.is_empty() {
            pcm.len().min(p.prod.slots())
        } else {
            0
        };
        if to_ring > 0 {
            if let Ok(chunk) = p.prod.write_chunk_uninit(to_ring) {
                chunk.fill_from_iter(pcm[..to_ring].iter().copied());
            }
        }
        p.taken += to_ring;
        let to_spill = (pcm.len() - to_ring).min(p.max_samples.saturating_sub(p.taken));
        spill
            .pcm
            .extend_from_slice(&pcm[to_ring..to_ring + to_spill]);
        p.taken += to_spill;
        let lost = (pcm.len() - to_ring - to_spill) as u64;
        if lost > 0 {
            spill.capped = true;
        }
        drop(spill);
        if let Some(ep) = p.endpointer.as_mut() {
            ep.push_i16(pcm);
        }
        if lost > 0 {
            self.shared.dropped.fetch_add(lost, Ordering::Relaxed);
        }
        true
    }

    /// Field context; may arrive any time before `commit`.
    pub fn set_context(&self, ctx: FieldContext) {
        *self.shared.context.lock().unwrap() = ctx;
        self.shared.context_ver.fetch_add(1, Ordering::Relaxed);
    }

    /// Cleanup backend counters (JSON), when the backend reports them.
    pub fn llm_info(&self) -> Option<String> {
        self.active_cleaner().and_then(|c| c.info_json())
    }

    /// Replace the cleaner used by commits (D28: the router installs a
    /// `RoutedCleaner` of cloud + on-device LLM). `None` restores the one
    /// the core was built with. Applies from the next commit; a commit in
    /// progress keeps its cleaner.
    pub fn set_cleaner(&self, cleaner: Option<Arc<dyn Cleaner>>) {
        let eff = cleaner.or_else(|| self.cleaner_info.clone());
        *self.active_cleaner.lock().unwrap() = eff.clone();
        let _ = self.ctrl.send(Ctrl::SetCleaner(eff));
    }

    /// The cleaner commits use now ([`MurmurCore::set_cleaner`], else the
    /// built-in one) (D28).
    pub fn active_cleaner(&self) -> Option<Arc<dyn Cleaner>> {
        self.active_cleaner.lock().unwrap().clone()
    }

    /// The LLM cleaner this core was built with, if any. Lets a second
    /// core (e.g. the cloud STT backend) share the loaded model instead of
    /// loading it twice (D18).
    pub fn cleaner(&self) -> Option<Arc<dyn Cleaner>> {
        self.cleaner_info.clone()
    }

    /// Latest live-preview transcript, if partials are enabled.
    pub fn partial(&self) -> Option<String> {
        self.shared.partial.lock().unwrap().clone()
    }

    /// Hands-free endpoint state, when `endpoint_silence_ms` is set and a
    /// session is active.
    pub fn endpoint(&self) -> Option<EndpointState> {
        let slot = self.shared.producer.lock().unwrap();
        slot.as_ref()?.endpointer.as_ref().map(Endpointer::state)
    }

    /// True once the active session's endpoint was reached (D19).
    pub fn endpoint_reached(&self) -> bool {
        self.endpoint().is_some_and(|e| e.reached)
    }

    /// Partial + endpoint in one call (what a shell polls while recording).
    pub fn poll(&self) -> SessionPoll {
        SessionPoll {
            language_wanted: self.language_wanted(),
            ..SessionPoll::new(self.partial(), self.endpoint())
        }
    }

    /// D119: the language the live session's language ID chose when this
    /// one-model core does not hold its model; `None` otherwise (also
    /// before the language is known and after commit or cancel).
    pub fn language_wanted(&self) -> Option<String> {
        let current = self.shared.current.load(Ordering::SeqCst);
        match &*self.shared.wanted.lock().unwrap() {
            Some((id, l)) if *id == current && current != 0 => Some(l.clone()),
            _ => None,
        }
    }

    /// Stop capture and run the full pipeline. Blocks until the result is ready.
    pub fn commit(&self) -> CommitResult {
        let t0 = Instant::now();
        // Snapshot the per-session state now: a `start_session` overlapping
        // this commit (hands-free back-to-back) resets it.
        // `dropped` only grows under the producer lock, taken here.
        let (id, dropped) = {
            let mut slot = self.shared.producer.lock().unwrap();
            let Some(Producer { id, .. }) = slot.take() else {
                return CommitResult::error("no active session");
            };
            (id, self.shared.dropped.load(Ordering::Relaxed))
        };
        let ctx = Box::new(self.shared.context.lock().unwrap().clone());
        self.shared.stop_partial.store(true, Ordering::Relaxed);
        self.shared.clear_partial(id);
        let (tx, rx) = mpsc::channel();
        let abort = Arc::new(AtomicBool::new(false));
        *self.shared.inflight.lock().unwrap() = Some((id, abort.clone()));
        if self
            .ctrl
            .send(Ctrl::Commit {
                id,
                ctx,
                reply: tx,
                abort,
                sent: Instant::now(),
            })
            .is_err()
        {
            return CommitResult::error("core worker is gone");
        }
        let mut r = rx
            .recv()
            .unwrap_or_else(|_| CommitResult::error("core worker is gone"));
        {
            let mut g = self.shared.inflight.lock().unwrap();
            if g.as_ref().is_some_and(|(i, _)| *i == id) {
                *g = None;
            }
        }
        r.timings.total_ms = t0.elapsed().as_millis() as u64;
        r.timings.dropped_samples = dropped;
        r
    }

    /// Abort the session; audio is discarded. With no open session, abort
    /// the commit running on another thread instead: its ASR gets the abort
    /// flag, the LLM step is skipped, and that `commit` returns ERROR
    /// `cancelled`.
    pub fn cancel(&self) {
        // Stops a segment decode in flight (an open session's, or the one
        // a running commit is queued behind).
        self.shared
            .session_abort
            .lock()
            .unwrap()
            .store(true, Ordering::SeqCst);
        if let Some(Producer { id, .. }) = self.shared.producer.lock().unwrap().take() {
            self.shared.stop_partial.store(true, Ordering::Relaxed);
            self.shared.clear_partial(id);
            let _ = self.ctrl.send(Ctrl::Cancel { id });
        } else if let Some((_, abort)) = self.shared.inflight.lock().unwrap().as_ref() {
            abort.store(true, Ordering::SeqCst);
        }
    }

    /// How many times a dictionary matcher was compiled (tests, benchmarks).
    /// Sessions with an unchanged dictionary reuse the previous one.
    #[doc(hidden)]
    pub fn dict_matcher_builds(&self) -> u64 {
        self.shared.dict_builds.load(Ordering::Relaxed)
    }

    /// Word-align pasted vs edited and return dictionary candidates.
    pub fn learn_edit(&self, pasted: &str, edited: &str) -> Vec<Candidate> {
        learn::learn_edit(pasted, edited, &self.shared.dictionary.lock().unwrap())
    }
}

impl Drop for MurmurCore {
    fn drop(&mut self) {
        let _ = self.ctrl.send(Ctrl::Shutdown);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// A session's language identification (H6, D34, D106).
struct LidState {
    /// The language is not identified yet; segment decodes and previews
    /// wait for it (they would run on the wrong engine).
    pending: bool,
    /// Buffer length at the last speech check for the first window.
    checked: usize,
    /// Time spent on language ID, all windows (`Timings::lid_ms`).
    ms: u64,
    /// The identifier's answer for each window of speech so far; empty
    /// unless the session is identified (auto-detect).
    windows: Vec<lid::LidWindow>,
    /// Buffer offset where the next window starts.
    next: usize,
    /// The languages the identifier chooses between (fixed at the start).
    candidates: Vec<String>,
    /// The session's own `cfg.languages`, restored when the dictation
    /// turns out to be in the default language.
    own_languages: Vec<String>,
    /// D119: the language a one-model core was asked for and does not hold
    /// ([`Resident::wanted`]).
    wanted: Option<String>,
}

struct Session {
    id: u64,
    cfg: SessionConfig,
    /// The engine this session decodes on (D33 routing).
    asr: Arc<dyn AsrEngine>,
    /// The language key of a per-language route (`None` = default engine).
    route_language: Option<String>,
    /// H6 (D34, D106): language identification of an auto-detect session.
    lid: LidState,
    consumer: rtrb::Consumer<i16>,
    spill: Spill,
    buf: Vec<f32>,
    truncated: bool,
    last_partial_len: usize,
    /// End (buffer length) of the audio the last preview decode covered.
    partial_upto: usize,
    /// Streaming VAD over `buf` while previews are on (skip previews in
    /// trailing silence); fed up to `buf.len()`. `None` with `seg`, which
    /// has its own.
    track: Option<vad::StreamVad>,
    /// D22 pause segmenter, fed up to `buf.len()` (`None` = off).
    seg: Option<Segmenter>,
    /// Pieces decoded while recording, in order (`done[k]` ends at cut k).
    done: Vec<SegOut>,
    /// Boundary decodes, in order (`bridges[k]` spans cut k): the audio
    /// around a cut, so commit can punctuate across it.
    bridges: Vec<SegOut>,
    /// A segment decode failed: leave the rest to commit.
    seg_failed: bool,
    /// Cancel flag of this session's segment decodes.
    abort: Arc<AtomicBool>,
    /// Compiled dictionary for this session (shared with later sessions
    /// that use the same dictionary).
    matcher: Arc<DictMatcher>,
    /// (context version, partial) of the last LLM prefill hint.
    prefilled: Option<(u64, Option<String>)>,
}

impl Session {
    fn drain(&mut self) {
        // Ring count and spill taken together: the producer writes the ring
        // again only once the spill is empty, so audio it adds now lies
        // past `n` and is read next time, after this spill.
        let (n, spill) = {
            let mut sp = self.spill.lock().unwrap();
            self.truncated |= sp.capped;
            (self.consumer.slots(), std::mem::take(&mut sp.pcm))
        };
        if n == 0 && spill.is_empty() {
            return;
        }
        let Ok(chunk) = self.consumer.read_chunk(n) else {
            return;
        };
        let room = self.cfg.max_samples.saturating_sub(self.buf.len());
        if n + spill.len() > room {
            self.truncated = true;
        }
        let (x, y) = chunk.as_slices();
        let from = self.buf.len();
        self.buf.extend(
            x.iter()
                .chain(y)
                .chain(&spill)
                .take(room)
                .map(|&s| s as f32 / 32768.0),
        );
        // Free the whole chunk, the samples past `max_samples` too: left in
        // the ring they would fill it and count every later push as
        // dropped.
        chunk.commit_all();
        if let Some(t) = self.track.as_mut() {
            for &v in &self.buf[from..] {
                t.sample(v);
            }
        }
        if let Some(sg) = self.seg.as_mut() {
            sg.push(&self.buf[from..]);
        }
    }

    /// First sample not covered by a decoded piece.
    fn next(&self) -> usize {
        self.done.last().map_or(0, |d| d.range.end)
    }

    /// True when the preview should not be re-decoded now: speech was
    /// followed by at least `PARTIAL_SKIP_SILENCE_MS` of silence, and the
    /// last preview already covered that speech.
    fn preview_is_current(&self) -> bool {
        let (speech_end, trailing_ms) = match (&self.seg, &self.track) {
            (Some(sg), _) => (sg.speech_end_sample(), sg.trailing_silence_ms()),
            (None, Some(t)) => (
                t.speech_end() as usize * vad::FRAME,
                t.trailing_frames() * (vad::FRAME * 1000 / SAMPLE_RATE) as u64,
            ),
            (None, None) => return false,
        };
        trailing_ms >= PARTIAL_SKIP_SILENCE_MS && self.partial_upto >= speech_end
    }
}

/// One piece of a segmented dictation (D22).
#[derive(Clone)]
struct SegOut {
    /// Sample range in the session buffer (before VAD trimming).
    range: std::ops::Range<usize>,
    /// The request it was decoded with (abort and purpose cleared), so
    /// commit can tell whether a late context or prompt change needs a
    /// re-decode.
    key: AsrRequest,
    /// `None` = no speech in the piece (ASR skipped).
    out: Option<AsrOutput>,
    /// VAD speech in the piece (`None` with the VAD off).
    speech_ms: Option<u64>,
    /// Samples given to ASR.
    asr_samples: usize,
    asr_ms: u64,
}

impl SegOut {
    /// The piece's text after the per-segment hallucination guard: a piece
    /// that is only a stock phrase on its own evidence is dropped, and a
    /// non-final piece loses a trailing "Thank you." whisper put into the
    /// pause.
    fn kept_text(&self, last: bool, guard: bool) -> &str {
        let Some(o) = &self.out else { return "" };
        let t = o.text.trim();
        if !guard {
            return t;
        }
        let ev = hallucination::Evidence {
            speech_ms: self.speech_ms,
            no_speech_prob: o.no_speech_prob,
            avg_logprob: o.avg_logprob,
        };
        if hallucination::is_hallucination(t, ev) {
            return "";
        }
        if !last && hallucination::whisper_says_no_speech(o.no_speech_prob, o.avg_logprob) {
            if let Some(h) = hallucination::strip_trailing_stock(t) {
                return h;
            }
        }
        t
    }
}

/// Join piece texts with one space, skipping empty ones.
fn join_pieces<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    texts
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `prior_text` for the piece after `done`.
fn prior_for(done: &[SegOut], guard: bool) -> Option<String> {
    prior_words(&join_pieces(done.iter().map(|d| d.kept_text(false, guard))))
}

/// Audio before a piece that sets its gain ([`piece_gain`]): the same
/// 30 s the streaming VAD takes its noise floor from.
const GAIN_CONTEXT: usize = SAMPLE_RATE * 30;

/// The gain for a piece's VAD span `span` (D72): [`vad::asr_gain`] of the
/// span when the dictation is quiet, else none (1.0). Quiet means the
/// typical speech of the dictation up to the piece's end (at most
/// [`GAIN_CONTEXT`] before it, [`vad::speech_level`]) is under
/// [`vad::ASR_LEVEL_BELOW`]. The level is a property of the recording, not
/// of one piece: a pause cut can leave a piece that holds only a key click
/// on a near-silent floor, and raised on its own (+40 dB) the recognizer
/// writes a word for it, while a whole-clip decode hears the click at its
/// true level next to the speech. A median, not the peak, so one cough in a
/// quiet dictation does not stop the pieces after it from being raised. A
/// pure function of the audio, so pieces decoded while recording and at
/// commit agree.
fn piece_gain(buf: &[f32], range: std::ops::Range<usize>, span: &[f32]) -> f32 {
    let own = vad::asr_gain(span);
    if own <= 1.0 {
        return own;
    }
    let ctx = &buf[range.start.min(range.end.saturating_sub(GAIN_CONTEXT))..range.end];
    match vad::speech_level(ctx) {
        Some(level) if level >= vad::ASR_LEVEL_BELOW => 1.0,
        _ => own,
    }
}

#[cfg(test)]
mod piece_gain_tests {
    use super::*;

    const S: usize = SAMPLE_RATE;

    fn tone(buf: &mut [f32], from_s: f32, secs: f32, amp: f32) {
        let a = (from_s * S as f32) as usize;
        let b = a + (secs * S as f32) as usize;
        for (i, x) in buf[a..b].iter_mut().enumerate() {
            *x = (i as f32 * 0.05).sin() * amp;
        }
    }

    /// 3 s of normal speech ending just before the last [`GAIN_CONTEXT`]
    /// (30 s) of a quiet piece no longer counts: the piece is raised. Inside
    /// it, the speech makes the dictation normal-level: not raised.
    #[test]
    fn only_the_last_30_s_set_the_level() {
        let quiet = 0.0076; // frame RMS ≈ 0.0054: raised on its own
        let piece = 37 * S..40 * S;
        for (loud_at, raised) in [(6.9, true), (10.0, false)] {
            let mut buf = vec![0f32; 40 * S];
            tone(&mut buf, loud_at, 3.0, 0.1);
            tone(&mut buf, 37.5, 2.0, quiet);
            let sp = vad::detect(&buf[piece.clone()]).unwrap();
            let span = &buf[piece.start + sp.start..piece.start + sp.end];
            let g = piece_gain(&buf, piece.clone(), span);
            assert_eq!(g > 1.0, raised, "loud at {loud_at} s: gain {g}");
            if raised {
                assert_eq!(g, vad::asr_gain(span));
            }
        }
    }
}

/// Decode `buf[range]` (VAD-trimmed when `vad`). `key` is stored; `req`
/// is what the engine gets (with its abort flag and purpose).
fn decode_piece(
    asr: &dyn AsrEngine,
    buf: &[f32],
    range: std::ops::Range<usize>,
    use_vad: bool,
    key: AsrRequest,
    req: &AsrRequest,
) -> Result<SegOut, AsrError> {
    let mut pcm = &buf[range.clone()];
    let mut speech_ms = None;
    if use_vad {
        match vad::detect(pcm) {
            Some(sp) => {
                pcm = &pcm[sp.start..sp.end];
                speech_ms = Some(sp.speech_ms());
            }
            None => {
                return Ok(SegOut {
                    range,
                    key,
                    out: None,
                    speech_ms: Some(0),
                    asr_samples: 0,
                    asr_ms: 0,
                })
            }
        }
    }
    // Quiet speech the VAD passed: raise it above the engines' own gate,
    // by no more than the dictation around it would be raised.
    let level = if use_vad {
        vad::with_gain(pcm, piece_gain(buf, range.clone(), pcm))
    } else {
        pcm.into()
    };
    let t = Instant::now();
    let out = asr.transcribe(&level, req)?;
    Ok(SegOut {
        range,
        key,
        out: Some(out),
        speech_ms,
        asr_samples: pcm.len(),
        asr_ms: t.elapsed().as_millis() as u64,
    })
}

/// The pause segmenter (D22) or preview VAD a session on `asr` uses.
fn listeners(
    cfg: &SessionConfig,
    asr: &dyn AsrEngine,
) -> (Option<Segmenter>, Option<vad::StreamVad>) {
    let seg = SegmentParams::for_session(cfg)
        .filter(|_| asr.segmentable())
        .map(Segmenter::new);
    let track = cfg
        .partial_interval_ms
        .filter(|_| seg.is_none())
        .map(|_| vad::StreamVad::new());
    (seg, track)
}

struct Worker {
    shared: Arc<Shared>,
    routes: AsrRoutes,
    cleaner: Option<Arc<dyn Cleaner>>,
    session: Option<Session>,
    /// The last session a panic ended, and the error its commit gets.
    failed: Option<(u64, String)>,
    dict_cache: Option<(Dictionary, Arc<DictMatcher>)>,
}

impl Worker {
    fn run(mut self, rx: mpsc::Receiver<Ctrl>) {
        loop {
            let msg = match rx.recv_timeout(WORKER_TICK) {
                Ok(Ctrl::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
            };
            // Whose dictation a panic in this step ends, and who waits for it.
            let (id, reply) = match &msg {
                Some(Ctrl::Commit { id, reply, .. }) => (Some(*id), Some(reply.clone())),
                Some(Ctrl::Start { id, .. }) => (Some(*id), None),
                _ => (self.session.as_ref().map(|s| s.id), None),
            };
            // `drop_failed` drops what the step was changing.
            if let Err(why) = quietly(|| self.step(msg)) {
                self.drop_failed(id, reply, why);
            }
        }
    }

    /// End session `id` after a caught panic: one bad input costs one
    /// dictation, not the engine. What the next one meets:
    ///
    /// * Audio, pieces, language ID and abort flag live in the `Session`,
    ///   dropped here; a new one starts with its own ring and spill.
    /// * `Shared`: the worker holds no lock of it while it runs code that
    ///   can panic, so none is poisoned here; the values are reset by
    ///   `start_session` or belong to a session id.
    /// * `routes` never changes; `cleaner` and `dict_cache` are replaced
    ///   whole, with values built before.
    /// * An engine that keeps native state behind a lock must take the lock
    ///   back after a panic (see `WhisperEngine::decode`).
    fn drop_failed(
        &mut self,
        id: Option<u64>,
        reply: Option<mpsc::Sender<CommitResult>>,
        why: String,
    ) {
        self.session = None;
        let Some(id) = id else { return };
        self.shared.clear_partial(id);
        if let Some(reply) = reply {
            let _ = reply.send(CommitResult::error(why));
            return;
        }
        // Still recording: the producer stays, so that the hands-free
        // endpoint still comes and `commit` gets `why`; it keeps no more
        // audio than its ring holds.
        if let Some(p) = relock(&self.shared.producer).as_mut() {
            if p.id == id {
                p.max_samples = 0;
            }
        }
        self.failed = Some((id, why));
    }

    /// One control message, or a tick (`None`).
    fn step(&mut self, msg: Option<Ctrl>) {
        match msg {
            Some(Ctrl::Start {
                id,
                cfg,
                consumer,
                spill,
                abort,
            }) => {
                let matcher = self.matcher_for(&cfg.dictionary);
                let (asr, route_language) = self.routes.pick(&cfg);
                let (seg, track) = listeners(&cfg, &*asr);
                let lid = LidState {
                    pending: self.routes.needs_lid(&cfg),
                    checked: 0,
                    ms: 0,
                    windows: Vec::new(),
                    next: 0,
                    candidates: self.routes.lid_candidates(&cfg),
                    own_languages: cfg.languages.clone(),
                    wanted: None,
                };
                self.session = Some(Session {
                    id,
                    cfg: *cfg,
                    asr,
                    route_language,
                    lid,
                    consumer,
                    spill,
                    buf: Vec::new(),
                    truncated: false,
                    last_partial_len: 0,
                    partial_upto: 0,
                    track,
                    seg,
                    done: Vec::new(),
                    bridges: Vec::new(),
                    seg_failed: false,
                    abort,
                    matcher,
                    prefilled: None,
                });
                self.maybe_prefill();
            }
            Some(Ctrl::Commit {
                id,
                ctx,
                reply,
                abort,
                sent,
            }) => {
                let wait_ms = sent.elapsed().as_millis() as u64;
                let mut r = match self.session.take() {
                    Some(mut s) if s.id == id => {
                        if let Some(cl) = &self.cleaner {
                            cl.cancel_prefill();
                        }
                        s.drain();
                        if s.lid.pending {
                            identify_language(&self.routes, &mut s, true);
                        }
                        identify_at_commit(&self.routes, &mut s, &abort);
                        let mut r = self.finalize(&mut s, &ctx, &abort);
                        if r.empty_reason.as_deref() == Some("blank_asr") {
                            let other = try_other_language(&self.routes, &mut s, &abort);
                            // D119: a one-model core can only ask for it.
                            if other && s.lid.wanted.is_none() {
                                let blank_ms = r.timings.asr_ms;
                                r = self.finalize(&mut s, &ctx, &abort);
                                r.timings.asr_ms += blank_ms;
                            }
                            r.language_wanted = s.lid.wanted.take();
                            r.timings.lid_ms = s.lid.ms;
                        }
                        if abort.load(Ordering::SeqCst) {
                            CommitResult::error("cancelled")
                        } else {
                            r
                        }
                    }
                    other => {
                        self.session = other;
                        match self.failed.take_if(|f| f.0 == id) {
                            Some((_, why)) => CommitResult::error(why),
                            None => CommitResult::error("session superseded"),
                        }
                    }
                };
                r.timings.wait_ms = wait_ms;
                let _ = reply.send(r);
            }
            Some(Ctrl::SetCleaner(c)) => self.cleaner = c,
            Some(Ctrl::Cancel { id }) => {
                if self.session.as_ref().is_some_and(|s| s.id == id) {
                    self.session = None;
                }
            }
            // Handled by `run`.
            Some(Ctrl::Shutdown) => {}
            None => {
                self.tick();
                self.maybe_prefill();
            }
        }
    }

    /// Hint the cleaner with the prompt it will probably get at commit:
    /// current context + latest partial. Sent only when either changed,
    /// and only when the LLM would run for this session.
    fn maybe_prefill(&mut self) {
        let (Some(cl), Some(s)) = (&self.cleaner, self.session.as_mut()) else {
            return;
        };
        if !s.cfg.llm_prefill || self.shared.stop_partial.load(Ordering::Relaxed) {
            return;
        }
        let ver = self.shared.context_ver.load(Ordering::Relaxed);
        let partial = self.shared.partial.lock().unwrap().clone();
        let key = (ver, partial);
        if s.prefilled.as_ref() == Some(&key) {
            return;
        }
        let mut ctx = self.shared.context.lock().unwrap().clone();
        ctx.app_category = postprocess::effective_category(s.cfg.platform, &ctx);
        let mut transcript = key.1.clone().unwrap_or_default();
        s.prefilled = Some(key);
        if !cleanup::should_run(&s.cfg) {
            return;
        }
        // The commit's prompt v2 carries the rules' text, not the raw
        // partial: hint with the same text so the cached tokens run past
        // the user message's header into the transcript.
        if s.cfg.spoken_cleanup && !transcript.is_empty() {
            let english = english_rules(s.cfg.forced_language());
            transcript = spoken_rules(&transcript, &s.cfg, ctx.app_category, english);
        }
        cl.prefill(&cleanup::session_prompt(
            &transcript,
            &s.cfg,
            &ctx,
            cl.prompt_scope(),
            cleanup::PromptVersion::V2,
            s.cfg.forced_language(),
        ));
    }

    /// The compiled matcher for `dict`, rebuilt only when it changed.
    fn matcher_for(&mut self, dict: &Dictionary) -> Arc<DictMatcher> {
        if let Some((d, m)) = &self.dict_cache {
            if d == dict {
                return m.clone();
            }
        }
        let m = Arc::new(DictMatcher::new(&dict.entries, &[]));
        self.shared.dict_builds.fetch_add(1, Ordering::Relaxed);
        self.dict_cache = Some((dict.clone(), m.clone()));
        m
    }

    fn asr_request(cfg: &SessionConfig, ctx: &FieldContext, purpose: AsrPurpose) -> AsrRequest {
        let mut seen = Vec::new();
        let dictionary_terms = dedupe_terms(cfg.dictionary.vocabulary(), &mut seen);
        // D107: ASR hints get the screen's name candidates, newest first;
        // the context keeps the raw words for cleanup.
        let names = crate::screen_names::name_candidates(&ctx.screen_words);
        let screen_terms = dedupe_terms(names.iter().map(String::as_str), &mut seen);
        AsrRequest {
            initial_prompt: build_initial_prompt(&cfg.dictionary, &names),
            language: cfg.forced_language().map(str::to_string),
            abort: AbortFlag::default(),
            dictionary_terms,
            screen_terms,
            purpose,
            prior_text: None,
        }
    }

    /// Publish `text` as the preview while session `id` is the shown one.
    fn publish_partial(&self, id: u64, text: String) {
        let mut p = self.shared.partial.lock().unwrap();
        // Only while this session is still the shown one (S11).
        if self.shared.current.load(Ordering::SeqCst) == id {
            *p = Some(text);
        }
    }

    /// D22: decode the oldest closed segment not decoded yet. True when it
    /// did (one decode per tick, so a commit waits for at most one).
    fn decode_closed_segment(&mut self) -> bool {
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        if s.seg_failed {
            return false;
        }
        let Some(&cut) = s.seg.as_ref().and_then(|sg| sg.cuts().get(s.done.len())) else {
            return false;
        };
        let ctx = self.shared.context.lock().unwrap().clone();
        let mut key = Self::asr_request(&s.cfg, &ctx, AsrPurpose::Segment);
        key.prior_text = prior_for(&s.done, s.cfg.hallucination_guard);
        let mut req = key.clone();
        req.abort = AbortFlag(Some(s.abort.clone()));
        let range = s.next()..cut;
        match decode_piece(&*s.asr.clone(), &s.buf, range, s.cfg.vad, key, &req) {
            Ok(o) => s.done.push(o),
            Err(_) => {
                s.seg_failed = true;
                return true;
            }
        }
        let (id, text) = (s.id, Self::done_text(s));
        if !text.is_empty() && !self.shared.stop_partial.load(Ordering::Relaxed) {
            self.publish_partial(id, text);
        }
        true
    }

    /// D22: decode the audio around the oldest cut without a bridge once
    /// `BRIDGE_SAMPLES` follow it. True when it did.
    fn decode_bridge(&mut self) -> bool {
        let Some(s) = self.session.as_mut() else {
            return false;
        };
        if s.seg_failed {
            return false;
        }
        let k = s.bridges.len();
        let Some(cuts) = s.seg.as_ref().map(|sg| sg.cuts()) else {
            return false;
        };
        let Some(&cut) = cuts.get(k) else {
            return false;
        };
        if s.buf.len() < cut + segment::BRIDGE_SAMPLES && cuts.get(k + 1).is_none() {
            return false;
        }
        let lo = if k == 0 { 0 } else { cuts[k - 1] };
        let hi = cuts.get(k + 1).copied().unwrap_or(s.buf.len());
        let range = segment::bridge_range(cut, lo, hi);
        let ctx = self.shared.context.lock().unwrap().clone();
        let key = Self::asr_request(&s.cfg, &ctx, AsrPurpose::Segment);
        let mut req = key.clone();
        req.abort = AbortFlag(Some(s.abort.clone()));
        match decode_piece(&*s.asr.clone(), &s.buf, range, s.cfg.vad, key, &req) {
            Ok(o) => s.bridges.push(o),
            Err(_) => s.seg_failed = true,
        }
        true
    }

    fn done_text(s: &Session) -> String {
        join_pieces(
            s.done
                .iter()
                .map(|d| d.kept_text(false, s.cfg.hallucination_guard)),
        )
    }

    fn tick(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        s.drain();
        // H6: nothing is decoded before the language is known.
        if s.lid.pending {
            if !identify_language(&self.routes, s, false) {
                return;
            }
            // D119: tell the shell now, while the user is still speaking,
            // so the other model's load overlaps the rest of the dictation.
            if let Some(l) = &s.lid.wanted {
                *self.shared.wanted.lock().unwrap() = Some((s.id, l.clone()));
            }
        }
        identify_while_recording(&self.routes, s);
        // D22: closed segments first (their text is part of the result);
        // previews only cover the open one.
        if self.decode_closed_segment() || self.decode_bridge() {
            return;
        }
        let s = self.session.as_mut().unwrap();
        let Some(ms) = s.cfg.partial_interval_ms else {
            return;
        };
        let step = ms as usize * SAMPLE_RATE / 1000;
        if s.buf.len() < s.last_partial_len + step.max(1) {
            return;
        }
        s.last_partial_len = s.buf.len();
        let open = s.next();
        let start = s.buf.len().saturating_sub(PARTIAL_WINDOW).max(open);
        if self.shared.stop_partial.load(Ordering::Relaxed) || s.preview_is_current() {
            return;
        }
        s.partial_upto = s.buf.len();
        let s = self.session.as_ref().unwrap();
        let mut window = &s.buf[start..];
        if s.cfg.vad {
            // No speech yet: nothing to preview, and no CPU spent on it.
            let Some(sp) = vad::detect(window) else {
                return;
            };
            window = &window[sp.start..sp.end];
        }
        let window = if s.cfg.vad {
            vad::asr_level(window)
        } else {
            window.into()
        };
        let ctx = self.shared.context.lock().unwrap().clone();
        let mut req = Self::asr_request(&s.cfg, &ctx, AsrPurpose::Partial);
        req.abort = AbortFlag(Some(self.shared.stop_partial.clone()));
        if s.seg.is_some() {
            req.prior_text = prior_for(&s.done, s.cfg.hallucination_guard);
        }
        if let Ok(out) = s.asr.transcribe(&window, &req) {
            let t = out.text.trim();
            if !t.is_empty() {
                let t = if start > open {
                    format!("{PARTIAL_ELLIPSIS}{t}")
                } else {
                    t.to_string()
                };
                let done = Self::done_text(s);
                let t = if done.is_empty() {
                    t
                } else {
                    format!("{done} {t}")
                };
                self.publish_partial(s.id, t);
            }
        }
    }

    fn finalize(
        &self,
        s: &mut Session,
        ctx: &FieldContext,
        abort: &Arc<AtomicBool>,
    ) -> CommitResult {
        // D119: text from the model the language does not want is re-run by
        // the shell on the other model; no AI cleanup is spent on it.
        if s.lid.wanted.is_some() {
            s.cfg.raw_mode = true;
        }
        let audio_ms = (s.buf.len() * 1000 / SAMPLE_RATE) as u64;
        let mut r = CommitResult::status(CommitStatus::Empty);
        r.truncated = s.truncated;
        r.timings.audio_ms = audio_ms;
        r.timings.lid_ms = s.lid.ms;
        r.language_wanted = s.lid.wanted.clone();
        if s.buf.is_empty() {
            r.empty_reason = Some("no_audio".into());
            return r;
        }
        r.timings.peak_dbfs = Some(peak_dbfs(&s.buf));
        // Only the key taps that start and stop the recording: raised, a
        // recognizer writes a word for them ("Yeah.").
        if s.cfg.vad && vad::detect(&s.buf).is_some_and(|sp| sp.only_taps()) {
            r.timings.speech_ms = Some(0);
            r.empty_reason = Some("no_speech".into());
            return r;
        }
        if s.seg.is_some() {
            return self.finalize_segmented(s, ctx, abort, r);
        }
        let (pcm, speech_ms) = if s.cfg.vad {
            match vad::detect(&s.buf) {
                Some(sp) => (&s.buf[sp.start..sp.end], Some(sp.speech_ms())),
                None => {
                    r.timings.speech_ms = Some(0);
                    r.empty_reason = Some("no_speech".into());
                    return r;
                }
            }
        } else {
            (&s.buf[..], None)
        };
        r.timings.speech_ms = speech_ms;
        r.timings.asr_audio_ms = (pcm.len() * 1000 / SAMPLE_RATE) as u64;
        let mut req = Self::asr_request(&s.cfg, ctx, AsrPurpose::Final);
        req.abort = AbortFlag(Some(abort.clone()));
        let t = Instant::now();
        // Quiet speech the VAD passed: raise it above the engines' own gate.
        let level = if s.cfg.vad {
            vad::asr_level(pcm)
        } else {
            pcm.into()
        };
        let out = match s.asr.transcribe(&level, &req) {
            Ok(o) => o,
            Err(e) => {
                let mut e = CommitResult::error(e.to_string());
                e.timings = r.timings;
                return e;
            }
        };
        r.timings.asr_ms = t.elapsed().as_millis() as u64;
        // A decode ran: the decoder got the hotwords.
        r.timings.hotwords = s.asr.hotwords_used(&req) as u64;
        r.language = out.language.or_else(|| s.route_language.clone());
        r.asr_text = out.text.trim().to_string();
        if r.asr_text.is_empty() {
            r.empty_reason = Some("blank_asr".into());
            return r;
        }
        let evidence = hallucination::Evidence {
            speech_ms,
            no_speech_prob: out.no_speech_prob,
            avg_logprob: out.avg_logprob,
        };
        self.finish(s, ctx, abort, r, evidence)
    }

    /// D22 commit: decode the closed segments still pending (or whose
    /// request changed since, e.g. a late context), then the tail, join,
    /// and run the rest of the pipeline on the joined text.
    fn finalize_segmented(
        &self,
        s: &mut Session,
        ctx: &FieldContext,
        abort: &Arc<AtomicBool>,
        mut r: CommitResult,
    ) -> CommitResult {
        let guard = s.cfg.hallucination_guard;
        let mut bounds = vec![0];
        bounds.extend_from_slice(s.seg.as_ref().map_or(&[][..], |sg| sg.cuts()));
        if *bounds.last().unwrap() < s.buf.len() {
            bounds.push(s.buf.len());
        }
        let n = bounds.len() - 1;
        let base = Self::asr_request(&s.cfg, ctx, AsrPurpose::Segment);
        let mut pieces: Vec<SegOut> = Vec::with_capacity(n);
        let done = std::mem::take(&mut s.done);
        let t = Instant::now();
        for k in 0..n {
            let range = bounds[k]..bounds[k + 1];
            let mut key = base.clone();
            key.prior_text = prior_for(&pieces, guard);
            if let Some(d) = done.get(k).filter(|d| d.range == range && d.key == key) {
                r.timings.pre_asr_ms += d.asr_ms;
                pieces.push(d.clone());
                continue;
            }
            if abort.load(Ordering::SeqCst) {
                return CommitResult::error("cancelled");
            }
            let mut req = key.clone();
            req.abort = AbortFlag(Some(abort.clone()));
            if k + 1 == n {
                req.purpose = AsrPurpose::Final;
            }
            match decode_piece(&*s.asr, &s.buf, range, s.cfg.vad, key, &req) {
                Ok(o) => pieces.push(o),
                Err(e) => {
                    let mut e = CommitResult::error(e.to_string());
                    e.timings = r.timings;
                    return e;
                }
            }
        }
        let spoken: Vec<&SegOut> = pieces.iter().filter(|p| p.out.is_some()).collect();
        r.timings.segments = spoken.len() as u64;
        r.timings.speech_ms = s
            .cfg
            .vad
            .then(|| pieces.iter().filter_map(|p| p.speech_ms).sum());
        r.timings.asr_audio_ms =
            (pieces.iter().map(|p| p.asr_samples).sum::<usize>() * 1000 / SAMPLE_RATE) as u64;
        if spoken.is_empty() {
            // No piece had speech: nothing was decoded, so no hotwords.
            r.empty_reason = Some("no_speech".into());
            return r;
        }
        // A decode ran: the decoder got the hotwords.
        r.timings.hotwords = s.asr.hotwords_used(&base) as u64;
        // The language of the piece with the most audio.
        r.language = spoken
            .iter()
            .max_by_key(|p| p.asr_samples)
            .and_then(|p| p.out.as_ref()?.language.clone())
            .or_else(|| s.route_language.clone());
        let raw = join_pieces(
            spoken
                .iter()
                .map(|p| p.out.as_ref().map_or("", |o| o.text.trim())),
        );
        let mut texts: Vec<String> = pieces
            .iter()
            .enumerate()
            .map(|(k, p)| p.kept_text(k + 1 == n, guard).to_string())
            .collect();
        // Punctuate across each cut: a piece decoded alone ends every pause
        // with a sentence break ("ask not. What your country"). A decode of
        // the audio around the cut decides the words next to it, at least
        // the two at the cut when the wider splice is refused (it also
        // starts every piece with a capital: "familiar with Things", D70).
        let bridges = std::mem::take(&mut s.bridges);
        for k in 0..n.saturating_sub(1) {
            if texts[k].is_empty() || texts[k + 1].is_empty() {
                continue;
            }
            let range = segment::bridge_range(bounds[k + 1], bounds[k], bounds[k + 2]);
            let key = base.clone();
            let b = match bridges.get(k).filter(|b| b.range == range && b.key == key) {
                Some(b) => {
                    r.timings.pre_asr_ms += b.asr_ms;
                    b.clone()
                }
                None => {
                    if abort.load(Ordering::SeqCst) {
                        return CommitResult::error("cancelled");
                    }
                    let mut req = key.clone();
                    req.abort = AbortFlag(Some(abort.clone()));
                    match decode_piece(&*s.asr, &s.buf, range, s.cfg.vad, key, &req) {
                        Ok(b) => b,
                        Err(e) => {
                            let mut e = CommitResult::error(e.to_string());
                            e.timings = r.timings;
                            return e;
                        }
                    }
                }
            };
            let bt = b.out.as_ref().map_or("", |o| o.text.trim());
            let joined = segment::splice(&texts[k], &texts[k + 1], bt)
                .or_else(|| segment::respell_cut(&texts[k], &texts[k + 1], bt));
            if let Some((l, rt)) = joined {
                texts[k] = l;
                texts[k + 1] = rt;
            }
        }
        // Sentence-case repair across cuts is an English rule (D33).
        if english_rules(r.language.as_deref()) {
            segment::capitalize_joins(&mut texts);
        }
        r.timings.asr_ms = t.elapsed().as_millis() as u64;
        r.asr_text = join_pieces(texts.iter().map(String::as_str));
        if r.asr_text.is_empty() {
            if raw.is_empty() {
                r.empty_reason = Some("blank_asr".into());
            } else {
                r.empty_reason = Some("hallucination".into());
                r.asr_text = raw;
            }
            return r;
        }
        // The piece with the highest no-speech probability, with its own
        // log-probability (D91).
        let whisper = spoken
            .iter()
            .filter_map(|p| p.out.as_ref())
            .filter_map(|o| Some((o.no_speech_prob?, o.avg_logprob)))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let evidence = hallucination::Evidence {
            speech_ms: s
                .cfg
                .vad
                .then(|| pieces.iter().filter_map(|p| p.speech_ms).sum()),
            no_speech_prob: whisper.map(|w| w.0),
            avg_logprob: whisper.and_then(|w| w.1),
        };
        self.finish(s, ctx, abort, r, evidence)
    }

    /// Guard, spoken cleanup, LLM and post-processing on `r.asr_text`.
    fn finish(
        &self,
        s: &Session,
        ctx: &FieldContext,
        abort: &Arc<AtomicBool>,
        r: CommitResult,
        evidence: hallucination::Evidence,
    ) -> CommitResult {
        finish_text(
            self.cleaner.as_ref(),
            &s.cfg,
            &s.matcher,
            ctx,
            abort,
            r,
            evidence,
        )
    }
}

#[cfg(test)]
mod failed_session_tests {
    use super::*;

    struct FailsAtStart;
    impl AsrEngine for FailsAtStart {
        fn transcribe(&self, _: &[f32], _: &AsrRequest) -> Result<AsrOutput, AsrError> {
            unreachable!("nothing is decoded")
        }
        fn segmentable(&self) -> bool {
            panic!("at the start")
        }
    }

    /// The commit of a replaced session can reach the worker after the new
    /// session failed: the new one still learns why.
    #[test]
    fn a_late_commit_of_another_session_leaves_the_reason() {
        let core = MurmurCore::from_engines(Arc::new(FailsAtStart), None);
        core.start_session(SessionConfig {
            segment_pause_ms: Some(800),
            ..Default::default()
        })
        .unwrap();
        let (reply, late) = mpsc::channel();
        let sent = core.ctrl.send(Ctrl::Commit {
            id: 0,
            ctx: Box::default(),
            reply,
            abort: Arc::default(),
            sent: Instant::now(),
        });
        assert!(sent.is_ok());
        let error = late.recv().unwrap().error;
        assert_eq!(error.as_deref(), Some("session superseded"));
        let error = core.commit().error.unwrap();
        assert!(error.starts_with(crate::INTERNAL_ERROR), "{error}");
    }
}

#[cfg(test)]
mod keep_llm_tests {
    use std::sync::Weak;

    use super::*;
    use crate::cleanup::{CleanError, CleanPrompt};

    struct Fake;
    impl Cleaner for Fake {
        fn clean(&self, p: &CleanPrompt, _: Instant) -> Result<String, CleanError> {
            Ok(p.transcript.clone())
        }
    }

    /// A mock-ASR config naming an LLM no test loads: only a kept one can
    /// serve it.
    fn cfg() -> ModelConfig {
        ModelConfig {
            asr_backend: crate::config::AsrBackend::Mock { text: "hi".into() },
            llm_path: Some("invented.gguf".into()),
            ..Default::default()
        }
    }

    /// A core whose LLM was loaded for `cfg()`, as [`Load::finish`] builds it.
    fn core_with_llm() -> (MurmurCore, Weak<dyn Cleaner>) {
        let c: Arc<dyn Cleaner> = Arc::new(Fake);
        let w = Arc::downgrade(&c);
        let mut core = MurmurCore::from_engines(Arc::new(crate::asr::MockAsr::new("hi")), Some(c));
        core.llm_key = LlmKey::of(&cfg());
        (core, w)
    }

    fn same(a: &Arc<dyn Cleaner>, b: &Weak<dyn Cleaner>) -> bool {
        Weak::ptr_eq(&Arc::downgrade(a), b)
    }

    #[test]
    fn keep_holds_the_freed_engines_own_llm() {
        let slot = LlmSlot::new();
        let (old, old_llm) = core_with_llm();
        // Another engine loaded since (a router's on-demand local core):
        // keeping must not pick its LLM instead.
        let (_other, _) = core_with_llm();
        assert!(old.keep_llm_in(&slot));
        drop(old);
        let next =
            MurmurCore::load_models_for_in(&slot, &cfg(), None).expect("reuses the kept LLM");
        assert!(same(&next.cleaner().unwrap(), &old_llm));
        assert!(next.load_timings().llm().unwrap().reused);
        // The new core can keep it again for the switch after.
        assert!(next.keep_llm_in(&slot));
    }

    #[test]
    fn a_core_without_a_loaded_llm_keeps_nothing() {
        let slot = LlmSlot::new();
        let built = MurmurCore::from_engines(
            Arc::new(crate::asr::MockAsr::new("hi")),
            Some(Arc::new(Fake)),
        );
        assert!(!built.keep_llm_in(&slot));
        assert!(slot.take(LlmKey::of(&cfg()).as_ref()).is_none());
    }

    #[test]
    fn a_failed_speech_model_load_puts_the_kept_llm_back() {
        let slot = LlmSlot::new();
        let (old, old_llm) = core_with_llm();
        assert!(old.keep_llm_in(&slot));
        drop(old);
        let missing = ModelConfig {
            asr_backend: crate::config::AsrBackend::Whisper,
            asr_path: "invented/missing-model.bin".into(),
            ..cfg()
        };
        assert!(MurmurCore::load_models_for_in(&slot, &missing, None).is_err());
        assert!(old_llm.upgrade().is_some(), "still kept");
        // The retry (model now there) reuses it.
        let retry = MurmurCore::load_models_for_in(&slot, &cfg(), None).expect("retry");
        assert!(same(&retry.cleaner().unwrap(), &old_llm));
    }
}
