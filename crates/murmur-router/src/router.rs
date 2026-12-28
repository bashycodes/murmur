//! The router: routing policy (§1.3, cloud-stt §3), PCM buffer + replay on
//! fallback, circuit breakers, route bookkeeping, cloud usage.
//!
//! One policy walks an ordered list of routes (`server`, `client`,
//! `cloud`): the first route that starts is the primary, the remaining
//! routes form the fallback chain. With `RouterConfig::order` empty the
//! list is the legacy D17 `prefer` order, which never contains the cloud.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use murmur_core::config::{FieldContext, SessionConfig, SAMPLE_RATE};
use murmur_core::dictionary::Dictionary;
use murmur_core::endpoint::{EndpointState, Endpointer};
use murmur_core::learn::Candidate;
use murmur_core::{CommitResult, CommitStatus, RouteInfo, SessionPoll};

use murmur_core::asr::AbortFlag;
use murmur_core::cleanup::{
    ChainCleaner, CleanError, CleanPrompt, CleanUsage, Cleaner, FirstAvailable,
};
use murmur_core::config::CleanupLevel;

use crate::cloud::{
    month_of, CleanupRoute, CleanupView, CloudConfig, CloudProvider, CloudUsage,
    CustomCleanupConfig, OpenRouterConfig, Privacy, Route, SecretString, SttConfig,
    CUSTOM_CLEANUP_ID, OPENROUTER_ID,
};
use crate::gate::Gate;
use crate::local::{LazyLocal, LoadNote, LocalLoader};
use crate::migrate::MigrationReport;
use crate::server_clean::ServerClean;
use crate::{
    effective_connect_timeout_ms, now_unix_ms, Backend, BackendError, Capabilities, CircuitStatus,
    CleanupFactory, CleanupPlan, CleanupStatus, CloudCapabilities, CloudFactory, CommandRoute,
    CustomCleanupFactory, CustomSttFactory, Engine, EngineKind, Failure, Function, HealthReport,
    Prefer, RemoteFactory, RouteCheck, RouteDiag, RouteStatus, RouterConfig, RouterError,
    RouterPoll, ServerConfig, SessionRoute, StartInfo,
};

mod cleanup;
mod commit;
mod probe;
mod settings;
mod start;
mod switch;

/// What the cloud STT backend is built for: OpenRouter's privacy + STT
/// settings, or (D85) the LiteLLM proxy's address, speech model and connect
/// limit. The cleanup settings do not rebuild it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SttView {
    OpenRouter(Privacy, SttConfig),
    LiteLlm {
        base_url: String,
        model: String,
        connect_timeout_ms: u64,
    },
}

impl SttView {
    fn provider_id(&self) -> &'static str {
        match self {
            SttView::OpenRouter(..) => OPENROUTER_ID,
            SttView::LiteLlm { .. } => CUSTOM_CLEANUP_ID,
        }
    }

    /// Base of the cloud commit deadline (ms): OpenRouter's setting; the
    /// proxy uses the same default.
    fn timeout_base_ms(&self) -> u64 {
        match self {
            SttView::OpenRouter(_, s) => s.timeout_base_ms,
            SttView::LiteLlm { .. } => SttConfig::default().timeout_base_ms,
        }
    }

    fn model(&self) -> String {
        match self {
            SttView::OpenRouter(_, s) => s.model.clone(),
            SttView::LiteLlm { model, .. } => model.clone(),
        }
    }
}

fn or_view(o: &OpenRouterConfig) -> SttView {
    SttView::OpenRouter(o.privacy.clone(), o.stt.clone())
}

fn litellm_view(c: &CustomCleanupConfig) -> SttView {
    SttView::LiteLlm {
        base_url: c.base_url.clone(),
        model: c.stt_model.trim().to_string(),
        connect_timeout_ms: c.connect_timeout_ms,
    }
}

/// The STT view of the provider cloud speech goes to (D85, D200).
fn stt_view(c: &RouterConfig) -> SttView {
    match c.speech_provider() {
        CloudProvider::OpenRouter => or_view(&c.cloud.openrouter),
        CloudProvider::LiteLlm => litellm_view(&c.cloud.custom_cleanup),
    }
}

/// Where the cloud route may send this dictation, with its key: what
/// [`State::cloud_check`] allows.
enum CloudGate {
    OpenRouter(OpenRouterConfig, SecretString),
    /// D85: the LiteLLM proxy; its key is optional.
    LiteLlm(CustomCleanupConfig, Option<SecretString>),
}

impl CloudGate {
    fn view(&self) -> SttView {
        match self {
            CloudGate::OpenRouter(o, _) => or_view(o),
            CloudGate::LiteLlm(c, _) => litellm_view(c),
        }
    }
}

const BACKOFF_MIN: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// Headroom added to the local ring when a fallback replays the buffer, so
/// the replay plus live audio never overflows it.
const REPLAY_HEADROOM: usize = SAMPLE_RATE * 30;
/// Cloud commit deadline cap (cloud-stt §3.3).
const CLOUD_DEADLINE_MAX: Duration = Duration::from_secs(90);

/// D126: the end of every `command_unavailable` sentence.
const CHOOSE_ANOTHER: &str =
    "Set it up, or choose another engine for them in the AI cleanup settings.";

pub(crate) struct Circuit {
    open_until: Option<Instant>,
    backoff: Duration,
    pub(crate) reason: Option<Failure>,
    /// Auth/proto (server) or auth/quota (cloud) failures: open until the
    /// config (or key) changes.
    pub(crate) sticky: bool,
    /// Why it is sticky: a later failure of another kind doesn't hide it.
    refused: Option<Failure>,
    /// Cloud rules: quota is sticky, provider errors back off, 429 opens
    /// for 5 s.
    cloud: bool,
}

impl Circuit {
    pub(crate) fn new(cloud: bool) -> Self {
        Self {
            open_until: None,
            backoff: BACKOFF_MIN,
            reason: None,
            sticky: false,
            refused: None,
            cloud,
        }
    }

    pub(crate) fn is_open(&self, now: Instant) -> bool {
        self.sticky || self.open_until.is_some_and(|t| t > now)
    }

    pub(crate) fn record_failure(&mut self, kind: Failure, now: Instant) {
        self.record(kind, None, now);
    }

    /// [`Self::record_failure`] with the server's `Retry-After` of a
    /// [`Failure::Throttled`] (D112): the circuit stays open at least that
    /// long, so no start, pre-warm or cleanup reconnects inside the
    /// lockout. Without it a throttle backs off like a lost connection.
    /// Whether `kind` counts: the server or provider can't be used.
    pub(crate) fn record(
        &mut self,
        kind: Failure,
        retry_after_s: Option<u64>,
        now: Instant,
    ) -> bool {
        match kind {
            Failure::Throttled => match retry_after_s {
                Some(n) => {
                    // Capped, and never an `Instant` overflow panic.
                    let wait = Duration::from_secs(n.min(crate::MAX_RETRY_AFTER_S));
                    let until = now.checked_add(wait).unwrap_or(now + BACKOFF_MAX);
                    self.open_until = Some(self.open_until.map_or(until, |t| t.max(until)));
                    self.reason = Some(kind);
                }
                None => self.back_off(kind, now),
            },
            Failure::AuthFailed | Failure::ProtoMismatch => self.refuse(kind),
            // D28: no zero-retention provider for this model: retrying
            // cannot help until the model or privacy settings change.
            Failure::QuotaExceeded | Failure::NoPrivateRoute if self.cloud => self.refuse(kind),
            Failure::ConnectFailed
            | Failure::CertUntrusted
            | Failure::Timeout
            | Failure::Disconnected => self.back_off(kind, now),
            Failure::ProviderError if self.cloud => self.back_off(kind, now),
            Failure::Busy if self.cloud => {
                self.open_until = Some(now + BACKOFF_MIN);
                self.reason = Some(kind);
            }
            // The server is up (busy) or there is nothing to retry.
            _ => return false,
        }
        true
    }

    fn refuse(&mut self, kind: Failure) {
        self.sticky = true;
        self.refused = Some(kind);
        self.reason = Some(kind);
    }

    /// Why it is open: a running lockout, else what needs the user (a refused
    /// key), else the last failure.
    pub(crate) fn why(&self, now: Instant) -> Option<Failure> {
        if self.throttled_left(now).is_some() {
            return self.reason;
        }
        self.refused.or(self.reason)
    }

    fn back_off(&mut self, kind: Failure, now: Instant) {
        let until = now + self.backoff;
        self.backoff = (self.backoff * 2).min(BACKOFF_MAX);
        // A longer lockout (D112) still holds, whatever fails meanwhile.
        if self.throttled_left(now).is_some() && self.open_until > Some(until) {
            return;
        }
        self.open_until = Some(until);
        self.reason = Some(kind);
    }

    /// Whole seconds (rounded up) left in a server lockout (D112), while
    /// the circuit is open because of one.
    pub(crate) fn throttled_left(&self, now: Instant) -> Option<u64> {
        if self.reason != Some(Failure::Throttled) {
            return None;
        }
        let left = self.open_until?.checked_duration_since(now)?;
        (!left.is_zero()).then(|| left.as_millis().div_ceil(1000) as u64)
    }

    pub(crate) fn status(&self, now: Instant) -> CircuitStatus {
        let open = self.is_open(now);
        CircuitStatus {
            open,
            reason: open
                .then(|| self.why(now).map(|r| r.as_str().to_string()))
                .flatten(),
            retry_in_ms: match (open, self.sticky, self.open_until) {
                (true, false, Some(t)) => Some(t.saturating_duration_since(now).as_millis() as u64),
                _ => None,
            },
            until_config_change: open && self.sticky,
        }
    }
}

/// D254: the newest contact with the saved server, from every source: probe,
/// pre-warm, dictation. Forgotten when the server or its key changes.
#[derive(Default)]
struct Contact {
    /// What [`Router::route_status`] reports.
    newest: Option<HealthReport>,
    /// The last good answer: its models come back with the server, its RTT
    /// sets the connect timeout.
    good: Option<HealthReport>,
    /// When `newest` started.
    seq: u64,
}

struct State {
    cfg: RouterConfig,
    local: Option<Arc<dyn Backend>>,
    local_capable: bool,
    asr_engines: Vec<String>,
    llm: bool,
    /// Remote backend built for this server config and effective connect
    /// timeout (keeps its warm WS).
    remote: Option<(ServerConfig, u64, Arc<dyn Backend>)>,
    /// On-demand local engine (D24): used when `local` is not ready.
    lazy: Option<Arc<LazyLocal>>,
    /// Routing details of the last committed session (D24).
    last_diag: Option<RouteDiag>,
    circuit: Circuit,
    last_route: Option<RouteInfo>,
    contact: Contact,
    /// Orders contacts by when they started ([`State::next_contact`]).
    contacts: u64,
    /// Dictionary of the last session (`learn_edit`).
    last_dictionary: Dictionary,
    /// The OpenRouter key (memory only; never serialised). D28: one key,
    /// bound to the constant host, for both uses.
    cloud_key: Option<SecretString>,
    /// D52: the optional key of the custom cleanup server (memory only).
    custom_key: Option<SecretString>,
    /// D228: the address `custom_key` was saved for, when the shell says.
    custom_key_from: Option<String>,
    /// Legacy provider ids whose key now belongs to `openrouter`
    /// (`set_cloud_key("<old id>")` from a not-yet-migrated shell).
    key_aliases: Vec<String>,
    /// One-time migration notice not yet acknowledged by the shell.
    notice: Option<String>,
    /// The last migration this router applied: restored usage counters
    /// (`set_cloud_usage`) are migrated with it too.
    migration: Option<MigrationReport>,
    /// Cloud backend built for this STT view + key.
    cloud: Option<(SttView, Arc<dyn Backend>)>,
    cloud_circuit: Circuit,
    /// Shared with the cleanup gate (one budget for both uses).
    cloud_usage: Arc<Mutex<CloudUsage>>,
    cloud_adapters: Vec<String>,
    /// The cleanup plan installed on in-process engines (D28; D36: the
    /// whole cleanup order as a chain, always set once refreshed).
    cleanup_plan: Option<CleanupPlan>,
    /// Command Mode's plan: the D28 local/cloud rule (no server), only
    /// while cloud cleanup is wanted; D126: the chosen engine alone.
    command_plan: Option<CleanupPlan>,
    /// (cleanup view, key) the gate's cleaner was built for.
    cleanup_built: Option<(CleanupView, Option<SecretString>)>,
    /// D200: the same for the AI server's text gate.
    own_built: Option<(CleanupView, Option<SecretString>)>,
    /// D126: the same for the command gate.
    command_built: Option<(CleanupView, Option<SecretString>)>,
    /// A `prewarm` is connecting.
    warming: bool,
}

impl State {
    /// A local engine that can start a session now: the shell's warm one,
    /// or the on-demand one once it is loaded.
    fn warm_local(&self) -> Option<Arc<dyn Backend>> {
        if let Some(l) = self.local.as_ref().filter(|l| l.ready()) {
            return Some(l.clone());
        }
        self.lazy.as_ref().and_then(|z| z.loaded())
    }

    /// No warm local engine, but one can be loaded on demand (D24).
    fn cold_local(&self) -> Option<Arc<LazyLocal>> {
        if self.warm_local().is_some() {
            return None;
        }
        self.lazy.clone()
    }

    /// The AI server's key for a call to `url`: none when it was saved for
    /// another server (D228).
    fn custom_key_for(&self, url: &str) -> Option<SecretString> {
        let from = self.custom_key_from.as_deref();
        let fits = from.is_none_or(|from| crate::cloud::key_may_go(from, url));
        self.custom_key.clone().filter(|_| fits)
    }

    /// Where cloud speech goes and its key, or why the cloud route must
    /// be skipped (C1: consent + key + budget; `allow_cloud` and `order`
    /// are checked by the caller). Counters of a past month count as zero.
    fn cloud_check(&self) -> Result<CloudGate, BackendError> {
        let not_cfg = |m: &str| BackendError::new(Failure::CloudNotConfigured, m);
        if self.cfg.cloud.is_legacy() {
            return Err(not_cfg("cloud settings not migrated"));
        }
        // D85: the LiteLLM proxy once it has a speech model. Its own audio
        // consent, bound to its host; the key is optional; the OpenRouter
        // budget never counts it (D52).
        if self.cfg.speech_provider() == CloudProvider::LiteLlm {
            let c = self.cfg.cloud.custom_cleanup.clone();
            c.validate().map_err(|e| not_cfg(&e))?;
            if !c.stt_ready() {
                return Err(not_cfg("no proxy address or speech model set"));
            }
            if !c.stt_consent_ok() {
                return Err(not_cfg(
                    "no consent recorded for sending audio to the proxy",
                ));
            }
            let key = self.custom_key_for(&c.base_url);
            return Ok(CloudGate::LiteLlm(c, key));
        }
        let o = self.cfg.cloud.openrouter.clone();
        o.validate().map_err(|e| not_cfg(&e))?;
        if !o.stt.consent_ok() {
            return Err(not_cfg("no consent recorded for openrouter.ai"));
        }
        let key = self
            .cloud_key
            .clone()
            .filter(|k| !k.is_empty())
            .ok_or_else(|| not_cfg("no OpenRouter API key set"))?;
        if let Some(b) = self.cfg.cloud.monthly_budget_usd {
            let u = self.cloud_usage.lk();
            let spent = if u.month == month_of(now_unix_ms()) {
                u.budget_cost()
            } else {
                0.0
            };
            if spent >= b.0 {
                return Err(BackendError::new(
                    Failure::BudgetExceeded,
                    "monthly cloud budget reached",
                ));
            }
        }
        Ok(CloudGate::OpenRouter(o, key))
    }
}

/// Which configured endpoint a backend talks to: re-checked against the
/// current config before every hop and replay.
#[derive(Clone)]
struct Ident {
    route: Route,
    /// Cloud: the STT settings it was built for.
    cloud: Option<SttView>,
    /// Server: the server config it was built for.
    server: Option<ServerConfig>,
}

impl Ident {
    fn local() -> Self {
        Self {
            route: Route::Client,
            cloud: None,
            server: None,
        }
    }
}

/// One step of the route list, resolved to a backend.
struct Hop {
    kind: EngineKind,
    backend: Arc<dyn Backend>,
    ident: Ident,
    /// A local engine that is loaded on demand (D24); `backend` is it.
    lazy: Option<Arc<LazyLocal>>,
}

struct Active {
    cfg: SessionConfig,
    /// What the server route is sent (D36): `cfg`, or `cfg` with
    /// `cleanup_level: none` when another engine cleans first.
    remote_cfg: SessionConfig,
    /// D36: the server cleans its own session (first available cleaner).
    server_cleans: bool,
    /// Backend currently fed with audio; `None` = the session is dead.
    engine: Option<Arc<dyn Backend>>,
    kind: EngineKind,
    /// What `engine` talks to (S5 re-checks).
    ident: Ident,
    /// When its server session started ([`State::next_contact`], D254).
    contact: u64,
    /// Backends to switch to, in order, if the current one fails.
    fallbacks: VecDeque<Hop>,
    /// Session PCM (only while a fallback exists), capped at `max_samples`.
    buffer: Option<Vec<i16>>,
    samples: u64,
    last_ctx: Option<FieldContext>,
    route: RouteInfo,
    /// Error the commit reports for a dead session.
    dead: Option<String>,
    /// The primary already failed over once (later hops keep its reason).
    switched: bool,
    /// Hands-free endpointing (D19), computed here from the pushed audio
    /// so every route (local, server, cloud) gives the same signal with no
    /// protocol change, and a fallback replay does not reset it.
    endpointer: Option<Endpointer>,
    /// A failover in progress on a helper thread: audio keeps
    /// going into `buffer` until it is installed.
    switching: Option<Switch>,
    /// Debug-log routing details (D24).
    diag: RouteDiag,
}

/// A failover running off the caller's thread.
struct Switch {
    rx: mpsc::Receiver<SwitchDone>,
    /// Audio pushed while the helper connects and replays; handed to the
    /// new backend on install (capped at `max_samples`).
    tail: Vec<i16>,
    cancel: Arc<AtomicBool>,
    /// The first candidate, shown as the live route meanwhile.
    next: Option<(EngineKind, Ident)>,
    /// The failure that started it (for the dead-session message).
    cause: BackendError,
    /// The first candidate is a local engine loaded on demand (D24).
    lazy: Option<Arc<LazyLocal>>,
}

/// What the helper thread hands back.
struct SwitchDone {
    started: Option<Hop>,
    rest: VecDeque<Hop>,
    /// Hops that failed to start.
    failures: Vec<(Ident, BackendError)>,
    dead: Option<String>,
    /// An on-demand local load that ran (D24).
    load: Option<LoadNote>,
}

/// Messages to a blocked `commit`.
enum CommitMsg {
    Done(Box<Result<CommitResult, BackendError>>),
    Cancelled,
}

/// What `cancel()` needs to reach a commit in progress.
struct CommitCtl {
    cancelled: Arc<AtomicBool>,
    engine: Option<Arc<dyn Backend>>,
    wake: mpsc::Sender<CommitMsg>,
}

/// The §9 session API over local, remote and cloud backends. Thread-safe;
/// one active session at a time (like `MurmurCore`).
/// murmur-server's Read aloud voices (D137); empty `names` = none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerVoices {
    /// The default first.
    pub names: Vec<String>,
    /// Base languages they read (empty = not said: ask for any).
    pub languages: Vec<String>,
}

impl ServerVoices {
    fn of(m: &murmur_protocol::ServerModels) -> Self {
        Self {
            names: m.voices.clone(),
            languages: m.voice_languages.clone(),
        }
    }
}

pub struct Router {
    state: Mutex<State>,
    session: Mutex<Option<Active>>,
    /// The commit in progress, if any (`cancel` aborts it).
    committing: Mutex<Option<CommitCtl>>,
    /// Serialises `start_session`: each start cancels the
    /// session open before it, so two concurrent starts never orphan one.
    starting: Mutex<()>,
    remote_factory: Option<RemoteFactory>,
    cloud_factory: Option<CloudFactory>,
    /// D85: cloud speech on the LiteLLM proxy.
    custom_stt_factory: Option<CustomSttFactory>,
    cleanup_factory: Option<CleanupFactory>,
    /// D52: builds the custom-server cleaner.
    custom_cleanup_factory: Option<CustomCleanupFactory>,
    /// OpenRouter's text gate (D28): cleanup checks for AI cleanup,
    /// Translate and Summaries on OpenRouter; its own lock, never taken
    /// while it waits on `state`.
    gate: Arc<Gate>,
    /// D200: the same for those on the AI server (each function picks its
    /// own cloud engine).
    own_gate: Arc<Gate>,
    /// D126: Command Mode's own gate for the provider `command_route`
    /// names, whatever the D78 Cloud provider switch says; same checks and
    /// budget, its own circuit.
    command_gate: Arc<Gate>,
    /// Server cleanup hop (D36); its own lock, a leaf like the gate's.
    server_clean: Arc<ServerClean>,
}

/// Every engine in the cleanup order is switched off (D36): the LLM step
/// is refused up front, so only the deterministic cleanup runs.
struct NoCleanup;

impl Cleaner for NoCleanup {
    fn clean(&self, _p: &CleanPrompt, _d: Instant) -> Result<String, CleanError> {
        Err(CleanError::Unavailable("cleanup_off".into()))
    }

    fn clean_metered(
        &self,
        p: &CleanPrompt,
        d: Instant,
        _c: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        (self.clean(p, d), CleanUsage::default())
    }

    /// The LLM step is skipped altogether (no refusal reported).
    fn available(&self) -> bool {
        false
    }
}

/// D171: speech to text's engine for a backend of `kind`.
pub(super) fn speech_engine(cfg: &RouterConfig, kind: EngineKind) -> Engine {
    match kind {
        EngineKind::Local => Engine::Device,
        EngineKind::Remote => Engine::Server,
        _ => cfg.cloud_speech_engine(),
    }
}

/// D171: speech function `f` (speech to text, Hebrew speech or Meetings,
/// D173) failed on its one engine; the sentence the shells show ("Speech
/// to text is set to the Murmur server, which can't be reached.").
pub(super) fn speech_failed(f: Function, e: Engine, why: &str) -> String {
    murmur_core::engines::unavailable(f, e, "this device", why)
}

/// [`speech_failed`] for a backend error of the engine behind `kind`.
pub(super) fn speech_error(
    cfg: &RouterConfig,
    f: Function,
    kind: EngineKind,
    e: &BackendError,
) -> String {
    let why = murmur_core::engines::why(e.kind.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("failed ({})", e.message));
    speech_failed(f, speech_engine(cfg, kind), &why)
}

/// D167: AI cleanup's engine can't run now. Every call fails with the
/// sentence naming it (the dictation keeps its fallback-rules text); no
/// other engine is tried.
struct EngineUnavailable {
    engine: &'static str,
    why: String,
}

impl EngineUnavailable {
    fn cleaner(e: Engine) -> Arc<dyn Cleaner> {
        Arc::new(Self {
            engine: match e {
                Engine::Device => "local",
                Engine::Server => "server",
                Engine::OwnAi | Engine::OpenRouter => "cloud",
                Engine::Off => "none",
            },
            why: murmur_core::engines::unavailable(
                Function::Cleanup,
                e,
                "this device",
                "can't be reached",
            ),
        })
    }
}

impl EngineUnavailable {
    /// D178: text function `f` is set to `e`, which can't run (`why`).
    fn with(e: Engine, why: String) -> Arc<dyn Cleaner> {
        Arc::new(Self {
            engine: if e.is_cloud() { "cloud" } else { "server" },
            why,
        })
    }

    fn named(f: Function, e: Engine, why: &str) -> Arc<dyn Cleaner> {
        Arc::new(Self {
            engine: if e.is_cloud() { "cloud" } else { "server" },
            why: murmur_core::engines::unavailable(f, e, "this device", why),
        })
    }
}

impl Cleaner for EngineUnavailable {
    fn clean(&self, _p: &CleanPrompt, _d: Instant) -> Result<String, CleanError> {
        Err(CleanError::Unavailable(self.why.clone()))
    }

    fn clean_metered(
        &self,
        p: &CleanPrompt,
        d: Instant,
        _c: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        (self.clean(p, d), CleanUsage::default())
    }

    fn engine(&self) -> &'static str {
        self.engine
    }
}

/// The session config the server route gets (D36): when the server
/// cleans, without D27's "already clean" skip (D43: the skip is for the
/// on-device LLM only), else without its LLM step (the client cleans).
fn remote_cfg(cfg: &SessionConfig, server_cleans: bool) -> SessionConfig {
    let mut c = cfg.clone();
    if server_cleans {
        c.llm_skip_clean = false;
    } else {
        c.cleanup_level = CleanupLevel::None;
    }
    c
}

/// `lock()` that survives a panic in a backend or factory called under
/// the lock: without it one panic poisons the mutex and every
/// later call panics too (the FFI turns that into a dead router).
pub(crate) trait LockExt<T> {
    fn lk(&self) -> MutexGuard<'_, T>;
}

impl<T> LockExt<T> for Mutex<T> {
    fn lk(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|e| {
            self.clear_poison();
            e.into_inner()
        })
    }
}

pub(crate) fn error_result(msg: impl Into<String>, route: Option<RouteInfo>) -> CommitResult {
    let mut r: CommitResult = serde_json::from_str(
        r#"{"status":"ERROR","asr_text":"","final_text":"","language":null,"timings":{"audio_ms":0,"asr_ms":0,"llm_ms":0,"postprocess_ms":0,"total_ms":0,"dropped_samples":0},"press_enter":false,"fallback_reason":null,"truncated":false,"error":null}"#,
    )
    .expect("static CommitResult JSON");
    r.status = CommitStatus::Error;
    r.error = Some(msg.into());
    r.route = route;
    r
}

/// Outcome of trying one route at session start.
enum Try {
    /// The backend and whether it queued the session (server busy).
    Started(Arc<dyn Backend>, bool),
    Skip(BackendError),
}

impl Router {
    pub fn new(
        cfg: RouterConfig,
        local: Option<Arc<dyn Backend>>,
        remote: Option<RemoteFactory>,
    ) -> Self {
        let usage = Arc::new(Mutex::new(CloudUsage {
            month: month_of(now_unix_ms()),
            providers: Vec::new(),
        }));
        Self::with_cloud_usage(cfg, local, remote, usage)
    }

    /// [`Router::new`] counting cloud use in `usage`, another router's
    /// [`Router::cloud_usage_handle`]: one monthly counter and budget for
    /// both (a second router for jobs that must not share a session).
    pub fn with_cloud_usage(
        cfg: RouterConfig,
        local: Option<Arc<dyn Backend>>,
        remote: Option<RemoteFactory>,
        usage: Arc<Mutex<CloudUsage>>,
    ) -> Self {
        let mut cfg = cfg;
        let rep = cfg.migrate_d28();
        let r = Self {
            gate: Arc::new(Gate::new(usage.clone())),
            own_gate: Arc::new(Gate::new(usage.clone())),
            command_gate: Arc::new(Gate::new(usage.clone())),
            server_clean: Arc::new(ServerClean::new()),
            cleanup_factory: None,
            custom_cleanup_factory: None,
            state: Mutex::new(State {
                cfg,
                local_capable: local.is_some(),
                local,
                asr_engines: Vec::new(),
                llm: false,
                remote: None,
                lazy: None,
                last_diag: None,
                circuit: Circuit::new(false),
                last_route: None,
                contact: Contact::default(),
                contacts: 0,
                last_dictionary: Dictionary::default(),
                cloud_key: None,
                custom_key: None,
                custom_key_from: None,
                key_aliases: rep.key_from.clone().into_iter().collect(),
                notice: rep.notice.clone(),
                migration: rep.migrated.then(|| rep.clone()),
                cloud: None,
                cloud_circuit: Circuit::new(true),
                cloud_usage: usage,
                cloud_adapters: Vec::new(),
                cleanup_plan: None,
                command_plan: None,
                cleanup_built: None,
                own_built: None,
                command_built: None,
                warming: false,
            }),
            session: Mutex::new(None),
            committing: Mutex::new(None),
            starting: Mutex::new(()),
            remote_factory: remote,
            cloud_factory: None,
            custom_stt_factory: None,
        };
        {
            let mut st = r.state.lk();
            r.refresh_cleanup(&mut st);
        }
        r
    }

    /// This router's monthly cloud counter, to share with another router
    /// ([`Router::with_cloud_usage`]).
    pub fn cloud_usage_handle(&self) -> Arc<Mutex<CloudUsage>> {
        self.state.lk().cloud_usage.clone()
    }

    /// Declare that this build has a local engine even before its models are
    /// loaded (`capabilities().local`, the `allow_client` gate). Default:
    /// whether a local backend was given to `new` / `set_local`.
    pub fn with_local_capability(self, yes: bool) -> Self {
        self.state.lk().local_capable = yes;
        self
    }

    /// Local ASR engines / LLM for `capabilities()`.
    pub fn with_local_info(self, asr_engines: Vec<String>, llm: bool) -> Self {
        {
            let mut st = self.state.lk();
            st.asr_engines = asr_engines;
            st.llm = llm;
        }
        self
    }

    /// Load the local engine on demand (D24, "never-fail fallback"): when
    /// the client route is allowed but no warm local engine was given
    /// (`keep_local_warm = false`), a server that cannot be reached (at
    /// start, mid-session or at commit) or an open circuit makes the router
    /// call `loader` on a helper thread while the session's audio is
    /// buffered, then replay the buffer into it.
    pub fn with_local_loader(self, loader: LocalLoader) -> Self {
        self.set_local_loader(Some(loader));
        self
    }

    /// `with_local_loader` at runtime; `None` removes it (and unloads an
    /// engine it loaded once no session uses it; D24).
    pub fn set_local_loader(&self, loader: Option<LocalLoader>) {
        let mut st = self.state.lk();
        if loader.is_some() {
            st.local_capable = true;
        }
        st.lazy = loader.map(|l| Arc::new(LazyLocal::new(l)));
        self.refresh_cleanup(&mut st);
    }

    /// The on-device engine is being loaded on demand right now.
    pub fn local_loading(&self) -> bool {
        self.state
            .lk()
            .lazy
            .as_ref()
            .is_some_and(|z| z.is_loading())
    }

    /// Open the server connection ahead of a dictation (bubble shown, text
    /// field focused) so the handshake is off the critical path (D24).
    /// **Blocking** (up to the connect timeout): call it off the UI thread.
    /// Does nothing when the server route is off, not configured, its
    /// circuit is open, a session is live, or another pre-warm is running.
    /// A failure opens the circuit like a failed start, so the next
    /// dictation goes straight to the local route. Returns whether a warm
    /// connection exists afterwards.
    pub fn prewarm(&self) -> bool {
        // A commit in progress is already using the connection.
        if self.session().is_some() || self.committing.lk().is_some() {
            return false;
        }
        let (backend, server, n) = {
            let mut st = self.state.lk();
            // D36: also when the server only cleans (its first `clean`
            // would otherwise pay the handshake out of the LLM budget).
            if (!self.routes(&st).contains(&Route::Server) && self.server_clean.backend().is_none())
                || !st.cfg.server.is_configured()
                || st.circuit.is_open(Instant::now())
            {
                return false;
            }
            if st.warming {
                return false;
            }
            st.warming = true;
            let n = st.next_contact();
            (self.remote_for(&mut st), st.cfg.server.clone(), n)
        };
        let r = backend.warm();
        // The backend's own lock: taken before the router's.
        let hello = backend.server_hello();
        let mut st = self.state.lk();
        st.warming = false;
        if !st.cfg.server.same_server(&server) {
            return false;
        }
        match r {
            Ok(()) => {
                self.server_answered(&mut st, &server, n, hello);
                true
            }
            Err(e) => {
                // D36: the server cleanup hop skips it too, instead of
                // spending the next dictation's LLM budget connecting.
                if self.server_failed(&mut st, &server, n, &e, hello) {
                    self.server_clean.st.lk().circuit.record(
                        e.kind,
                        e.retry_after_s,
                        Instant::now(),
                    );
                }
                false
            }
        }
    }

    /// Enable the cloud route (D18): `f` builds a provider backend
    /// (`murmur_cloud::factory`). Without it the cloud is never used and
    /// `capabilities().cloud` is false.
    pub fn with_cloud(mut self, f: CloudFactory) -> Self {
        self.cloud_factory = Some(f);
        self
    }

    /// D85: enable cloud speech on the user's LiteLLM proxy: `f` builds its
    /// backend (`murmur_cloud::custom_stt_factory`). Used while
    /// `cloud.speech_provider()` is LiteLLM.
    pub fn with_custom_stt(mut self, f: CustomSttFactory) -> Self {
        self.custom_stt_factory = Some(f);
        self
    }

    /// This build can send speech to the provider `c` picks (D85, D200).
    fn cloud_supported(&self, c: &RouterConfig) -> bool {
        match c.speech_provider() {
            CloudProvider::OpenRouter => self.cloud_factory.is_some(),
            CloudProvider::LiteLlm => self.custom_stt_factory.is_some(),
        }
    }

    /// Cloud adapters for `capabilities().cloud_adapters`.
    pub fn with_cloud_adapters(self, adapters: Vec<String>) -> Self {
        self.state.lk().cloud_adapters = adapters;
        self
    }

    /// Replace the clock that expires a cached "server has no AI cleanup"
    /// answer after `server.health_ttl_s` (tests).
    pub fn with_clock(self, now: crate::Clock) -> Self {
        self.server_clean.st.lk().now = now;
        self
    }

    /// Enable opt-in cloud text cleanup (D28): `f` builds the OpenRouter
    /// cleaner (`murmur_cloud::cleanup_factory`). Without it cloud cleanup is
    /// never used, whatever the config says.
    pub fn with_cleanup_factory(mut self, f: CleanupFactory) -> Self {
        self.cleanup_factory = Some(f);
        let mut st = self.state.lk();
        self.refresh_cleanup(&mut st);
        drop(st);
        self
    }

    /// Enable cleanup through the user's own OpenAI-compatible server
    /// (D52): `f` builds the custom cleaner (`murmur_cloud::custom_cleanup_factory`).
    /// Used when `cloud.provider` is `custom`.
    pub fn with_custom_cleanup_factory(mut self, f: CustomCleanupFactory) -> Self {
        self.custom_cleanup_factory = Some(f);
        let mut st = self.state.lk();
        self.refresh_cleanup(&mut st);
        drop(st);
        self
    }

    pub fn start_session(&self, cfg: SessionConfig) -> Result<(), RouterError> {
        self.start_session_info(cfg).map(|_| ())
    }

    /// `start_session` that also says how the session started: the route
    /// (engine, cloud provider/model, server, start-time fallback) for a
    /// "Transcribing via …" label, and `queued` (server busy, waiting for
    /// a worker).
    pub fn start_session_info(&self, cfg: SessionConfig) -> Result<StartInfo, RouterError> {
        self.start_with(cfg, false)
    }

    /// D55: `start_session_info` on the client route alone, whatever the
    /// route order says: audio recorded while the phone's speech model was
    /// loading is transcribed on the phone, so
    /// neither the server nor the cloud ever sees it, and there is no
    /// fallback hop. A cold local engine with a loader loads on demand (D24);
    /// without a local engine the start fails with `local_not_ready`.
    /// Cleanup follows the cleanup order as for any phone dictation.
    pub fn start_session_local(&self, cfg: SessionConfig) -> Result<StartInfo, RouterError> {
        self.start_with(cfg, true)
    }

    fn start_with(&self, cfg: SessionConfig, local_only: bool) -> Result<StartInfo, RouterError> {
        // One start at a time: a concurrent start must see (and cancel) the
        // session this one installs, never overwrite it.
        let _starting = self.starting.lk();
        // Only the open session: a commit still running for the previous
        // dictation (hands-free back-to-back) is not aborted.
        self.cancel_session();
        let mut st = self.state.lk();
        st.last_dictionary = cfg.dictionary.clone();
        let mut diag = RouteDiag::default();
        let (mut active, res) = self.start_routes(&mut st, cfg, &mut diag, local_only);
        drop(st);
        diag.local_cold |= active.diag.local_cold;
        active.diag = diag;
        let res = res.map(|queued| StartInfo {
            queued,
            route: active.live_route(),
            loading: active.loading(),
        });
        *self.session() = Some(active);
        res
    }

    /// The open session. After a panic under this lock the session may be
    /// half-updated: it is cancelled and dropped.
    fn session(&self) -> MutexGuard<'_, Option<Active>> {
        match self.session.lock() {
            Ok(g) => g,
            Err(e) => {
                self.session.clear_poison();
                let mut g = e.into_inner();
                if let Some(mut a) = g.take() {
                    if let Some(sw) = a.switching.take() {
                        sw.cancel.store(true, Ordering::SeqCst);
                    }
                    if let Some(e) = a.engine.take() {
                        e.cancel();
                    }
                }
                g
            }
        }
    }

    /// The route the live session uses now (changes when a mid-session
    /// failure switches route); `None` without a live session.
    pub fn session_route(&self) -> Option<SessionRoute> {
        self.session().as_ref()?.live_route()
    }

    /// The route of a start that failed, with why (`fallback`): what a commit
    /// would report, for a shell that shows the failure without one.
    pub fn failed_route(&self) -> Option<RouteInfo> {
        let g = self.session();
        let a = g.as_ref().filter(|a| a.dead.is_some())?;
        (!a.route.engine.is_empty()).then(|| a.route.clone())
    }

    /// Never blocks on the network: a failover found here connects on a
    /// helper thread while the audio keeps being buffered.
    pub fn push_audio(&self, pcm: &[i16]) -> bool {
        let mut g = self.session();
        let Some(a) = g.as_mut() else { return false };
        if let Some(ep) = a.endpointer.as_mut() {
            ep.push_i16(pcm);
        }
        if let Some(sw) = a.switching.as_mut() {
            let room = a.cfg.max_samples.saturating_sub(sw.tail.len());
            sw.tail.extend_from_slice(&pcm[..pcm.len().min(room)]);
            a.samples += pcm.len() as u64;
            a.buffer_audio(pcm);
            self.poll_switch(a, false);
            return true;
        }
        if a.engine.is_none() {
            return true;
        }
        a.samples += pcm.len() as u64;
        a.buffer_audio(pcm);
        let engine = a.engine.clone().unwrap();
        if a.kind == EngineKind::Local {
            engine.push_audio(pcm);
            return true;
        }
        let ok = engine.push_audio(pcm);
        let failure = a.relevant_failure(engine.session_failure()).or_else(|| {
            (!ok).then(|| BackendError::new(Failure::Disconnected, "audio not accepted"))
        });
        if let Some(e) = failure {
            let e = normalize_mid_session(e);
            self.note_failure(&a.ident, Some(a.contact), &e, engine.server_hello());
            self.begin_switch(a, e);
        }
        true
    }

    pub fn set_context(&self, ctx: FieldContext) {
        let mut g = self.session();
        let Some(a) = g.as_mut() else { return };
        if a.switching.is_some() {
            self.poll_switch(a, false);
        }
        if let Some(e) = &a.engine {
            e.set_context(&ctx);
        }
        a.last_ctx = Some(ctx);
    }

    pub fn partial(&self) -> Option<String> {
        let g = self.session();
        g.as_ref()?.engine.as_ref()?.partial()
    }

    /// Hands-free endpoint state of the active session (D19), when
    /// `endpoint_silence_ms` is set. Same on every route.
    pub fn endpoint(&self) -> Option<EndpointState> {
        let g = self.session();
        g.as_ref()?.endpointer.as_ref().map(Endpointer::state)
    }

    pub fn endpoint_reached(&self) -> bool {
        self.endpoint().is_some_and(|e| e.reached)
    }

    /// Partial + endpoint (mirrors `MurmurCore::poll`) + the live route, in
    /// one call. Poll it on the partial timer: `route` changes when a
    /// mid-session failure switches route (e.g. server dies → local).
    pub fn poll(&self) -> RouterPoll {
        let mut g = self.session();
        let Some(a) = g.as_mut() else {
            return RouterPoll::default();
        };
        if a.switching.is_some() {
            self.poll_switch(a, false);
        }
        let partial = a.engine.as_ref().and_then(|e| e.partial());
        RouterPoll {
            session: SessionPoll {
                language_wanted: a.engine.as_ref().and_then(|e| e.language_wanted()),
                ..SessionPoll::new(partial, a.endpointer.as_ref().map(Endpointer::state))
            },
            route: a.live_route(),
            loading: a.loading(),
        }
    }

    /// Never fails: errors come back as an `ERROR` result. `route` is set
    /// whenever a session was started. A `cancel()` from another thread
    /// while this blocks returns at once with ERROR `cancelled` (the engine
    /// is told to abort; no fallback is tried).
    pub fn commit(&self) -> CommitResult {
        let t0 = Instant::now();
        let Some(mut a) = self.session().take() else {
            return error_result("no active session", None);
        };
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        *self.committing.lk() = Some(CommitCtl {
            cancelled: cancelled.clone(),
            engine: None,
            wake: tx.clone(),
        });
        let mut r = self.commit_active(&mut a, &rx, &tx, &cancelled);
        // The replay buffer holds at most `max_samples`: a result from a
        // fallback replay lost the rest even if its engine saw no overflow.
        if r.status != CommitStatus::Error && a.samples > a.cfg.max_samples as u64 {
            r.truncated = true;
        }
        {
            // Only our own slot: a later session's commit may have replaced it.
            let mut g = self.committing.lk();
            if g.as_ref()
                .is_some_and(|c| Arc::ptr_eq(&c.cancelled, &cancelled))
            {
                *g = None;
            }
        }
        if cancelled.load(Ordering::SeqCst) {
            if let Some(sw) = a.switching.take() {
                sw.cancel.store(true, Ordering::SeqCst);
            }
        }
        // Release → result as the shell sees it (a server's `total_ms` is
        // its own commit time and misses the network).
        if let Some(rt) = r.route.as_mut() {
            rt.client_ms = Some(t0.elapsed().as_millis().min(u32::MAX as u128) as u32);
        }
        let mut st = self.state.lk();
        st.last_route = r.route.clone();
        st.last_diag = Some(a.diag.clone());
        r
    }

    /// Abort the open session, or (with none open) the commit in progress
    /// on another thread. Idempotent.
    pub fn cancel(&self) {
        if self.cancel_session() {
            return;
        }
        if let Some(c) = self.committing.lk().as_ref() {
            c.cancelled.store(true, Ordering::SeqCst);
            if let Some(e) = &c.engine {
                e.cancel();
            }
            let _ = c.wake.send(CommitMsg::Cancelled);
        }
    }

    /// Drop the open session (not a running commit). True if there was one.
    fn cancel_session(&self) -> bool {
        let Some(mut a) = self.session().take() else {
            return false;
        };
        if let Some(sw) = a.switching.take() {
            sw.cancel.store(true, Ordering::SeqCst);
        }
        if let Some(e) = a.engine {
            e.cancel();
        }
        true
    }

    /// Always local and model-free: same answer in every build.
    pub fn learn_edit(&self, pasted: &str, edited: &str) -> Vec<Candidate> {
        let st = self.state.lk();
        murmur_core::learn::learn_edit(pasted, edited, &st.last_dictionary)
    }
}

impl Active {
    /// A failover to a cold on-demand local engine is loading it (D24).
    fn loading(&self) -> bool {
        self.switching
            .as_ref()
            .and_then(|s| s.lazy.as_ref())
            .is_some_and(|z| !z.ready())
    }

    /// The route in use, or `None` when no backend is live (dead session).
    fn live_route(&self) -> Option<SessionRoute> {
        if let Some((kind, id)) = self.switching.as_ref().and_then(|s| s.next.as_ref()) {
            // Failover in progress: name the route being switched to.
            return Some(SessionRoute {
                engine: *kind,
                provider: id.cloud.as_ref().map(|v| v.provider_id().to_string()),
                model: id.cloud.as_ref().map(SttView::model),
                server: id.server.as_ref().map(ServerConfig::addr),
                fallback: self.route.fallback.clone(),
            });
        }
        self.engine
            .as_ref()
            .map(|_| SessionRoute::from_route_info(&self.route))
    }

    /// Keep `pcm` for a possible replay (capped at `max_samples`).
    fn buffer_audio(&mut self, pcm: &[i16]) {
        if let Some(buf) = self.buffer.as_mut() {
            let room = self.cfg.max_samples.saturating_sub(buf.len());
            buf.extend_from_slice(&pcm[..pcm.len().min(room)]);
        }
    }

    /// A queued (busy) server is only a failure when there is a ready local
    /// engine (or another remote route) to go to; otherwise the session
    /// waits for a server worker.
    fn relevant_failure(&self, e: Option<BackendError>) -> Option<BackendError> {
        e.filter(|e| {
            e.kind != Failure::Busy
                || self
                    .fallbacks
                    .iter()
                    .any(|h| h.kind != EngineKind::Local || h.backend.ready())
        })
    }

    fn live(
        cfg: SessionConfig,
        engine: Arc<dyn Backend>,
        kind: EngineKind,
        route: RouteInfo,
    ) -> Self {
        Self {
            endpointer: Endpointer::for_session(&cfg),
            remote_cfg: cfg.clone(),
            server_cleans: true,
            cfg,
            engine: Some(engine),
            kind,
            ident: Ident::local(),
            contact: 0,
            fallbacks: VecDeque::new(),
            buffer: None,
            samples: 0,
            last_ctx: None,
            route,
            dead: None,
            switched: false,
            switching: None,
            diag: RouteDiag::default(),
        }
    }

    fn dead(cfg: SessionConfig, msg: String, route: Option<RouteInfo>) -> Self {
        Self {
            endpointer: Endpointer::for_session(&cfg),
            remote_cfg: cfg.clone(),
            server_cleans: true,
            cfg,
            engine: None,
            kind: EngineKind::Local,
            ident: Ident::local(),
            contact: 0,
            fallbacks: VecDeque::new(),
            buffer: None,
            samples: 0,
            last_ctx: None,
            route: route.unwrap_or_default(),
            dead: Some(msg),
            switched: false,
            switching: None,
            diag: RouteDiag::default(),
        }
    }
}

fn finish(r: Result<CommitResult, BackendError>, route: &RouteInfo) -> CommitResult {
    match r {
        Ok(mut r) => {
            let mut route = route.clone();
            llm_into_route(&r, &mut route, "local");
            r.route = Some(route);
            r
        }
        Err(e) => error_result(e.to_string(), Some(route.clone())),
    }
}

/// A connect-time failure seen mid-session is a lost connection.
fn normalize_mid_session(e: BackendError) -> BackendError {
    match e.kind {
        Failure::ConnectFailed => BackendError::new(Failure::Disconnected, e.message),
        _ => e,
    }
}

fn far_deadline() -> Instant {
    Instant::now() + Duration::from_secs(24 * 3600)
}

/// Copy the LLM step's engine / model / cost into the route (D28 D21
/// fields). A server-cleaned result is reported as `"server"`.
fn llm_into_route(r: &CommitResult, route: &mut RouteInfo, default_engine: &str) {
    if let Some(l) = r.llm.as_ref().filter(|l| l.engine.is_some()) {
        route.llm_engine = Some(if default_engine == "server" {
            "server".into()
        } else {
            l.engine.clone().unwrap_or_default()
        });
        route.llm_model = l.model.clone();
        route.llm_cost_usd = l.cost_usd;
    }
    // D30: which cleanup produced the text (cloud / local / rules) and why
    // AI cleanup fell back. Only set when AI cleanup was tried.
    route.cleanup_route = r.cleanup_route.clone();
    route.cloud_fallback = r.cloud_fallback.clone();
    // Why, in detail (debug log only).
    route.fallback_detail = r.fallback_detail.clone();
}

pub(crate) fn failure_from_str(s: &str) -> Option<Failure> {
    serde_json::from_value(serde_json::Value::String(s.into())).ok()
}

#[allow(dead_code)]
fn _assert_send_sync() {
    fn f<T: Send + Sync>() {}
    f::<Router>();
}

#[cfg(test)]
mod circuit_tests {
    use super::*;

    /// D112: the window opens for the server's wait and closes by itself
    /// (clock injected through `now`).
    #[test]
    fn a_lockout_window_closes_after_the_wait() {
        let t0 = Instant::now();
        let mut c = Circuit::new(false);
        c.record(Failure::Throttled, Some(120), t0);
        assert!(c.is_open(t0 + Duration::from_secs(119)));
        assert_eq!(c.throttled_left(t0 + Duration::from_millis(500)), Some(120));
        assert_eq!(c.throttled_left(t0 + Duration::from_secs(119)), Some(1));
        assert!(!c.is_open(t0 + Duration::from_secs(120)));
        assert_eq!(c.throttled_left(t0 + Duration::from_secs(121)), None);
    }

    /// A huge `Retry-After` neither panics nor parks the route past an hour.
    #[test]
    fn a_huge_wait_is_capped_without_panicking() {
        let t0 = Instant::now();
        let mut c = Circuit::new(false);
        c.record(Failure::Throttled, Some(u64::MAX), t0);
        let cap = crate::MAX_RETRY_AFTER_S;
        assert!(c.is_open(t0 + Duration::from_secs(cap - 1)));
        assert!(!c.is_open(t0 + Duration::from_secs(cap)));
    }
}
