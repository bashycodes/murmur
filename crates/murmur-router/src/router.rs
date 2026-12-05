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
    ChainCleaner, CleanError, CleanPrompt, CleanUsage, Cleaner, RoutedCleaner,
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
    CustomCleanupFactory, CustomSttFactory, EngineKind, Failure, HealthReport, Prefer,
    RemoteFactory, RouteCheck, RouteDiag, RouteStatus, RouterConfig, RouterError, RouterPoll,
    ServerConfig, SessionRoute, StartInfo,
};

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

/// The STT view of the provider cloud speech goes to (D85).
fn stt_view(c: &CloudConfig) -> SttView {
    match c.speech_provider() {
        CloudProvider::OpenRouter => or_view(&c.openrouter),
        CloudProvider::LiteLlm => litellm_view(&c.custom_cleanup),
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
            cloud,
        }
    }

    pub(crate) fn is_open(&self, now: Instant) -> bool {
        self.sticky || self.open_until.is_some_and(|t| t > now)
    }

    pub(crate) fn record_failure(&mut self, kind: Failure, now: Instant) {
        self.record(kind, None, now)
    }

    /// [`Self::record_failure`] with the server's `Retry-After` of a
    /// [`Failure::Throttled`] (D112): the circuit stays open at least that
    /// long, so no start, pre-warm or cleanup reconnects inside the
    /// lockout. Without it a throttle backs off like a lost connection.
    pub(crate) fn record(&mut self, kind: Failure, retry_after_s: Option<u64>, now: Instant) {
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
            Failure::AuthFailed | Failure::ProtoMismatch => {
                self.sticky = true;
                self.reason = Some(kind);
            }
            // D28: no zero-retention provider for this model: retrying
            // cannot help until the model or privacy settings change.
            Failure::QuotaExceeded | Failure::NoPrivateRoute if self.cloud => {
                self.sticky = true;
                self.reason = Some(kind);
            }
            Failure::ConnectFailed | Failure::Timeout | Failure::Disconnected => {
                self.back_off(kind, now)
            }
            Failure::ProviderError if self.cloud => self.back_off(kind, now),
            Failure::Busy if self.cloud => {
                self.open_until = Some(now + BACKOFF_MIN);
                self.reason = Some(kind);
            }
            // The server is up (busy) or there is nothing to retry.
            _ => {}
        }
    }

    fn back_off(&mut self, kind: Failure, now: Instant) {
        self.open_until = Some(now + self.backoff);
        self.backoff = (self.backoff * 2).min(BACKOFF_MAX);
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
                .then(|| self.reason.map(|r| r.as_str().to_string()))
                .flatten(),
            retry_in_ms: match (open, self.sticky, self.open_until) {
                (true, false, Some(t)) => Some(t.saturating_duration_since(now).as_millis() as u64),
                _ => None,
            },
            until_config_change: open && self.sticky,
        }
    }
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
    health: Option<HealthReport>,
    /// Dictionary of the last session (`learn_edit`).
    last_dictionary: Dictionary,
    /// The OpenRouter key (memory only; never serialised). D28: one key,
    /// bound to the constant host, for both uses.
    cloud_key: Option<SecretString>,
    /// D52: the optional key of the custom cleanup server (memory only).
    custom_key: Option<SecretString>,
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
        if self.cfg.cloud.speech_provider() == CloudProvider::LiteLlm {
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
            return Ok(CloudGate::LiteLlm(c, self.custom_key.clone()));
        }
        // D78: "one Cloud provider at a time" is a Windows settings rule
        // (prefs), not the router's: Android still pairs LiteLLM cleanup
        // (without a speech model) with OpenRouter speech.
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
/// current config before every hop and replay (review S5).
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
    /// A failover in progress on a helper thread (review C3): audio keeps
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
    /// Hops that failed to start: route, kind, the throttle's `Retry-After`.
    failures: Vec<(EngineKind, Failure, Option<u64>)>,
    dead: Option<String>,
    /// An on-demand local load that ran (D24).
    load: Option<LoadNote>,
}

/// Messages to a blocked `commit` (review C4).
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
    /// The commit in progress, if any (`cancel` aborts it, review C4).
    committing: Mutex<Option<CommitCtl>>,
    /// Serialises `start_session` (review C7): each start cancels the
    /// session open before it, so two concurrent starts never orphan one.
    starting: Mutex<()>,
    remote_factory: Option<RemoteFactory>,
    cloud_factory: Option<CloudFactory>,
    /// D85: cloud speech on the LiteLLM proxy.
    custom_stt_factory: Option<CustomSttFactory>,
    cleanup_factory: Option<CleanupFactory>,
    /// D52: builds the custom-server cleaner.
    custom_cleanup_factory: Option<CustomCleanupFactory>,
    /// Cloud cleanup checks (D28); its own lock, never taken while it
    /// waits on `state`.
    gate: Arc<Gate>,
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
/// the lock (review C8): without it one panic poisons the mutex and every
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
        let mut cfg = cfg;
        let rep = cfg.migrate_d28();
        let r = Self {
            gate: Arc::new(Gate::new(usage.clone())),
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
                health: None,
                last_dictionary: Dictionary::default(),
                cloud_key: None,
                custom_key: None,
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

    /// Declare that this build has a local engine even before its models are
    /// loaded (`capabilities().local`, the `allow_client` gate). Default:
    /// whether a local backend was given to `new` / `set_local`. Additive.
    pub fn with_local_capability(self, yes: bool) -> Self {
        self.state.lk().local_capable = yes;
        self
    }

    /// Local ASR engines / LLM for `capabilities()`. Additive.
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
    /// buffered, then replay the buffer into it. Additive.
    pub fn with_local_loader(self, loader: LocalLoader) -> Self {
        self.set_local_loader(Some(loader));
        self
    }

    /// `with_local_loader` at runtime; `None` removes it (and unloads an
    /// engine it loaded once no session uses it). Additive (D24).
    pub fn set_local_loader(&self, loader: Option<LocalLoader>) {
        let mut st = self.state.lk();
        if loader.is_some() {
            st.local_capable = true;
        }
        st.lazy = loader.map(|l| Arc::new(LazyLocal::new(l)));
        self.refresh_cleanup(&mut st);
    }

    /// The on-device engine is being loaded on demand right now. Additive.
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
    /// connection exists afterwards. Additive.
    pub fn prewarm(&self) -> bool {
        if self.session().is_some() {
            return false;
        }
        let (backend, server) = {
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
            (self.remote_for(&mut st), st.cfg.server.clone())
        };
        let r = backend.warm();
        let mut st = self.state.lk();
        st.warming = false;
        if st.cfg.server != server {
            return false;
        }
        match r {
            Ok(()) => true,
            Err(e) => {
                let now = Instant::now();
                st.circuit.record(e.kind, e.retry_after_s, now);
                // D36: the server cleanup hop skips it too, instead of
                // spending the next dictation's LLM budget connecting.
                self.server_clean
                    .st
                    .lk()
                    .circuit
                    .record(e.kind, e.retry_after_s, now);
                false
            }
        }
    }

    /// Enable the cloud route (D18): `f` builds a provider backend
    /// (`murmur_cloud::factory`). Without it the cloud is never used and
    /// `capabilities().cloud` is false. Additive.
    pub fn with_cloud(mut self, f: CloudFactory) -> Self {
        self.cloud_factory = Some(f);
        self
    }

    /// D85: enable cloud speech on the user's LiteLLM proxy: `f` builds its
    /// backend (`murmur_cloud::custom_stt_factory`). Used while
    /// `cloud.speech_provider()` is LiteLLM. Additive.
    pub fn with_custom_stt(mut self, f: CustomSttFactory) -> Self {
        self.custom_stt_factory = Some(f);
        self
    }

    /// This build can send speech to the provider `c` picks (D85).
    fn cloud_supported(&self, c: &CloudConfig) -> bool {
        match c.speech_provider() {
            CloudProvider::OpenRouter => self.cloud_factory.is_some(),
            CloudProvider::LiteLlm => self.custom_stt_factory.is_some(),
        }
    }

    /// Cloud adapters for `capabilities().cloud_adapters`. Additive.
    pub fn with_cloud_adapters(self, adapters: Vec<String>) -> Self {
        self.state.lk().cloud_adapters = adapters;
        self
    }

    /// Replace the clock that expires a cached "server has no AI cleanup"
    /// answer after `server.health_ttl_s` (tests). Additive.
    pub fn with_clock(self, now: crate::Clock) -> Self {
        self.server_clean.st.lk().now = now;
        self
    }

    /// Enable opt-in cloud text cleanup (D28): `f` builds the OpenRouter
    /// cleaner (`murmur_cloud::cleanup_factory`). Without it cloud cleanup is
    /// never used, whatever the config says. Additive.
    pub fn with_cleanup_factory(mut self, f: CleanupFactory) -> Self {
        self.cleanup_factory = Some(f);
        let mut st = self.state.lk();
        self.refresh_cleanup(&mut st);
        drop(st);
        self
    }

    /// Enable cleanup through the user's own OpenAI-compatible server
    /// (D52): `f` builds the custom cleaner (`murmur_cloud::custom_cleanup_factory`).
    /// Used when `cloud.provider` is `custom`. Additive.
    pub fn with_custom_cleanup_factory(mut self, f: CustomCleanupFactory) -> Self {
        self.custom_cleanup_factory = Some(f);
        let mut st = self.state.lk();
        self.refresh_cleanup(&mut st);
        drop(st);
        self
    }

    /// This build can clean up with the provider `cfg` selects (D52).
    fn cleanup_supported(&self, cfg: &RouterConfig) -> bool {
        match cfg.cloud.provider {
            CloudProvider::OpenRouter => self.cleanup_factory.is_some(),
            CloudProvider::LiteLlm => self.custom_cleanup_factory.is_some(),
        }
    }

    /// Cloud cleanup is supported and wanted by `cfg`.
    fn cloud_cleanup_on(&self, cfg: &RouterConfig) -> bool {
        self.cleanup_supported(cfg) && cfg.cloud_cleanup_wanted()
    }

    /// D126: the cloud config of the provider `command_route` names, set as
    /// its provider whatever the D78 switch says, when this build supports
    /// it; `None` for the cleanup order or this device. The command gate
    /// checks its consent, key, budget and circuit per call. D121: the
    /// user's own AI server needs no consent (the typed address is it), so
    /// its text consent is taken as given for that address, unless a key
    /// is saved (`custom_key_saved`): then the recorded consent stays the
    /// key's binding to the host it was typed with. OpenRouter's consent
    /// is checked as recorded.
    fn command_cloud(&self, cfg: &RouterConfig, custom_key_saved: bool) -> Option<CloudConfig> {
        let (provider, supported) = match cfg.command_route {
            CommandRoute::OwnServer => (
                CloudProvider::LiteLlm,
                self.custom_cleanup_factory.is_some(),
            ),
            CommandRoute::OpenRouter => (CloudProvider::OpenRouter, self.cleanup_factory.is_some()),
            CommandRoute::Cleanup | CommandRoute::Local => return None,
        };
        if !supported {
            return None;
        }
        let mut cloud = CloudConfig {
            provider,
            ..cfg.cloud.clone()
        };
        let cc = &mut cloud.custom_cleanup;
        if provider == CloudProvider::LiteLlm && !custom_key_saved && !cc.consent_ok() {
            cc.consent_host = cc.host();
            cc.consent_at_ms = 1;
        }
        Some(cloud)
    }

    /// Bring `gate` in line with `cloud` (its provider decides the
    /// factory and the key) and build its cleaner when `wanted`. `built` =
    /// what the gate's cleaner was built for.
    fn sync_gate(
        &self,
        gate: &Gate,
        built: &mut Option<(CleanupView, Option<SecretString>)>,
        cloud: &CloudConfig,
        wanted: bool,
        key: Option<SecretString>,
    ) {
        let view = cloud.cleanup_view();
        let custom = !cloud.cleanup_needs_key();
        let key = key.filter(|k| !k.is_empty());
        let mut g = gate.st.lk();
        let view_changed = g.cfg.cleanup_view() != view;
        let key_changed = g.key != key;
        if view_changed || key_changed {
            g.circuit = Circuit::new(true);
            g.epoch += 1;
        }
        g.wanted = wanted;
        g.cfg = cloud.clone();
        g.budget = cloud.monthly_budget_usd;
        g.key = key.clone();
        // OpenRouter needs a key; a custom server may run without one.
        // A custom server without a model yet is not built (D52).
        let now = (cloud.cleanup_ready() && (custom || key.is_some())).then(|| (view, key.clone()));
        if !wanted || now.is_none() {
            g.inner = None;
            *built = None;
        } else if *built != now || g.inner.is_none() {
            g.inner = Some(if custom {
                let f = self
                    .custom_cleanup_factory
                    .as_ref()
                    .expect("custom cleanup factory");
                f(&cloud.custom_cleanup, cloud.cleanup_scope(), key.clone())
            } else {
                let f = self.cleanup_factory.as_ref().expect("cleanup factory");
                f(&cloud.openrouter, key.clone().expect("key"))
            });
            *built = now;
        }
    }

    /// The saved key of `provider`'s cleanup.
    fn cleanup_key(st: &State, provider: CloudProvider) -> Option<SecretString> {
        match provider {
            CloudProvider::LiteLlm => st.custom_key.clone(),
            CloudProvider::OpenRouter => st.cloud_key.clone(),
        }
    }

    /// Change only the cleanup part of the config (D28): `allow_cloud_cleanup`,
    /// `cleanup_order` and `cloud.openrouter.cleanup`. Errors as
    /// `RouterConfig::validate`. Additive.
    pub fn set_cleanup(
        &self,
        allow: bool,
        order: Vec<CleanupRoute>,
        cleanup: crate::cloud::CleanupConfig,
    ) -> Result<(), RouterError> {
        let mut cfg = self.config();
        cfg.allow_cloud_cleanup = allow;
        cfg.cleanup_order = order;
        cfg.cloud.openrouter.cleanup = cleanup;
        cfg.validate()?;
        self.update_config(cfg);
        Ok(())
    }

    /// Cloud cleanup state for the settings page (D28): whether it is on,
    /// why a call would be refused now, the circuit, model, timeout, the
    /// last call's usage and this month's cleanup cost. Additive.
    pub fn cleanup_status(&self) -> CleanupStatus {
        let (cfg, spent) = {
            let st = self.state.lk();
            let mut u = st.cloud_usage.lk();
            u.roll(&month_of(now_unix_ms()));
            (
                st.cfg.clone(),
                (u.cost_for(crate::cloud::PURPOSE_CLEANUP), u.custom_cost()),
            )
        };
        let supported = self.cleanup_supported(&cfg);
        CleanupStatus {
            supported,
            enabled: supported && cfg.cloud_cleanup_wanted(),
            provider: cfg.cloud.provider,
            host: cfg.cloud.cleanup_host(),
            order: cfg.effective_cleanup_order(),
            server_llm: self.server_clean.server_llm(),
            server_circuit: self.server_clean.circuit_status(),
            server_llm_model: self.server_clean.server_llm_model(),
            server_ai_url: self.server_clean.server_ai_url(),
            consent: cfg.cloud.cleanup_consent_ok(),
            blocked: supported
                .then(|| self.gate.not_ready().map(|f| f.as_str().to_string()))
                .flatten(),
            circuit: supported.then(|| self.gate.circuit_status()),
            model: cfg.cloud.cleanup_model().to_string(),
            timeout_ms: cfg.cloud.cleanup_timeout_ms(),
            last: self.gate.last(),
            month_cost_usd: crate::Usd(spent.0),
            custom_month_cost_usd: crate::Usd(spent.1),
        }
    }

    /// The pending one-time migration notice (D28 §2.1 rule 3), if any.
    pub fn cloud_notice(&self) -> Option<String> {
        self.state.lk().notice.clone()
    }

    /// The shell showed the notice; it is not returned again. Additive.
    pub fn ack_cloud_notice(&self) {
        self.state.lk().notice = None;
    }

    /// Bring the cleanup gate in line with the config, key and factory,
    /// and (re)install the cleanup plan on every in-process engine (local,
    /// on-demand local, cloud STT). Never on the server route.
    fn refresh_cleanup(&self, st: &mut State) {
        let wanted = self.cloud_cleanup_on(&st.cfg);
        let cloud = st.cfg.cloud.clone();
        let key = Self::cleanup_key(st, cloud.provider);
        let mut built = st.cleanup_built.take();
        self.sync_gate(&self.gate, &mut built, &cloud, wanted, key);
        st.cleanup_built = built;
        let command = self.command_cloud(&st.cfg, st.custom_key.is_some());
        let key = command
            .as_ref()
            .and_then(|c| Self::cleanup_key(st, c.provider));
        let mut built = st.command_built.take();
        let cmd_cloud = command.clone().unwrap_or(cloud);
        self.sync_gate(
            &self.command_gate,
            &mut built,
            &cmd_cloud,
            command.is_some(),
            key,
        );
        st.command_built = built;
        self.refresh_server_clean(st);
        st.cleanup_plan = Some(self.plan(&st.cfg, false));
        let legacy: Vec<CleanupRoute> = st
            .cfg
            .cleanup_order
            .iter()
            .copied()
            .filter(|r| *r != CleanupRoute::Server && !st.cfg.cleanup_off.contains(r))
            .collect();
        st.command_plan = match st.cfg.command_route {
            CommandRoute::Cleanup => wanted.then(|| self.legacy_plan(&legacy)),
            CommandRoute::Local => Some(Arc::new(|base| base) as CleanupPlan),
            CommandRoute::OwnServer | CommandRoute::OpenRouter => {
                // Not set up (no address / model): nothing to run on.
                let gate = command
                    .as_ref()
                    .is_some_and(|c| c.cleanup_ready())
                    .then(|| self.command_gate.clone() as Arc<dyn Cleaner>);
                Some(Arc::new(move |_| gate.clone()) as CleanupPlan)
            }
        };
        let plan = st.cleanup_plan.clone();
        for b in [
            st.local.clone(),
            st.lazy.clone().map(|z| z as Arc<dyn Backend>),
            st.cloud.as_ref().map(|(_, b)| b.clone()),
        ]
        .into_iter()
        .flatten()
        {
            if b.kind() != EngineKind::Remote {
                b.install_cleanup(plan.clone());
            }
        }
    }

    /// Point the server cleanup hop at the remote backend of the current
    /// server config, or switch it off (D36): wanted when `server` is in
    /// the cleanup order, a server is configured and this build has remote
    /// support.
    fn refresh_server_clean(&self, st: &mut State) {
        // Explicitly listed only: an empty (pre-D36) order never sends
        // text to the server outside its own sessions.
        let wanted = self.remote_factory.is_some()
            && st.cfg.server.is_configured()
            && !st.cfg.cleanup_order.is_empty()
            && st
                .cfg
                .effective_cleanup_order()
                .contains(&CleanupRoute::Server);
        let backend = wanted.then(|| self.remote_for(st));
        let mut g = self.server_clean.st.lk();
        g.ttl = Duration::from_secs(st.cfg.server.health_ttl_s);
        let same = match (&g.backend, &backend) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            g.epoch += 1;
        }
        g.backend = backend;
    }

    /// The dictation cleaner for an engine with built-in cleaner `base`
    /// (D36): the cleanup order as a [`ChainCleaner`] of the on-device LLM
    /// (`base`, when loaded), the server (when wanted; not with
    /// `skip_server`) and the cloud gate (when wanted), tried in order.
    /// Nothing listed but a `base` loaded: [`NoCleanup`] (the user switched
    /// the on-device LLM off too).
    fn plan(&self, cfg: &crate::RouterConfig, skip_server: bool) -> CleanupPlan {
        let gate: Option<Arc<dyn Cleaner>> = self
            .cloud_cleanup_on(cfg)
            .then(|| self.gate.clone() as Arc<dyn Cleaner>);
        let server: Option<Arc<dyn Cleaner>> = (!skip_server
            && self.server_clean.backend().is_some())
        .then(|| self.server_clean.clone() as Arc<dyn Cleaner>);
        let order = cfg.effective_cleanup_order();
        Arc::new(move |base: Option<Arc<dyn Cleaner>>| {
            let hops: Vec<Arc<dyn Cleaner>> = order
                .iter()
                .filter_map(|r| match r {
                    CleanupRoute::Local => base.clone(),
                    CleanupRoute::Server => server.clone(),
                    CleanupRoute::Cloud => gate.clone(),
                })
                .collect();
            ChainCleaner::build(hops).or_else(|| {
                base.is_some()
                    .then(|| Arc::new(NoCleanup) as Arc<dyn Cleaner>)
            })
        })
    }

    /// Does the server clean the dictations it transcribes (D36)? Yes when
    /// it is the first engine in the cleanup order that is available now
    /// (on-device LLM loaded; cloud cleanup allowed and not refused;
    /// server cleanup wanted with a closed circuit and an LLM, or not yet
    /// known). Then a server-route session is one pass; otherwise the
    /// server skips its LLM and the client cleans the transcript.
    fn server_cleans(&self, st: &State) -> bool {
        if st.cfg.cleanup_order.is_empty() {
            // Pre-D36: the server cleans its own sessions.
            return true;
        }
        let local = st.warm_local().and_then(|l| l.llm_cleaner()).is_some();
        let cloud = self.cloud_cleanup_on(&st.cfg) && self.gate.not_ready().is_none();
        for r in st.cfg.effective_cleanup_order() {
            match r {
                CleanupRoute::Local if local => return false,
                CleanupRoute::Cloud if cloud => return false,
                CleanupRoute::Server if self.server_clean.ready() => return true,
                _ => {}
            }
        }
        false
    }

    /// The cleaner that re-cleans a server-route result on the client
    /// (D36), or `None` when the server's own result stands: the server
    /// cleaned (or skipped an already clean text), or there is nothing to
    /// clean. When the server was meant to clean but could not (no LLM,
    /// timeout, error) the rest of the order (without the server) cleans.
    fn refinish_cleaner(&self, a: &Active, r: &CommitResult) -> Option<Option<Arc<dyn Cleaner>>> {
        if a.cfg.cleanup_level == CleanupLevel::None
            || matches!(r.status, CommitStatus::Empty | CommitStatus::Error)
        {
            return None;
        }
        if a.server_cleans
            && (r.status == CommitStatus::Formatted
                || r.fallback_reason.as_deref() == Some("llm_skipped_clean"))
        {
            return None;
        }
        let (cfg, base) = {
            let st = self.state.lk();
            (
                st.cfg.clone(),
                st.warm_local().and_then(|l| l.llm_cleaner()),
            )
        };
        if cfg.cleanup_order.is_empty() {
            // Pre-D36: the server's result stands.
            return None;
        }
        Some(self.plan(&cfg, a.server_cleans)(base))
    }

    /// Command Mode's cleaner for `order` (D28 §2.5, local/cloud only).
    /// `[cloud, …]`: cloud first, `base` on a fast failure when `local` is
    /// listed. `[local, cloud]`: `base` when loaded (full on-device
    /// prompt), else the cloud.
    fn legacy_plan(&self, order: &[CleanupRoute]) -> CleanupPlan {
        let gate: Arc<dyn Cleaner> = self.gate.clone();
        let order = order.to_vec();
        Arc::new(move |base: Option<Arc<dyn Cleaner>>| {
            let local_ok = order.contains(&CleanupRoute::Local);
            match order.first() {
                Some(CleanupRoute::Cloud) => {
                    let fb = base.filter(|_| local_ok);
                    Some(match fb {
                        Some(fb) => {
                            Arc::new(RoutedCleaner::new(gate.clone(), Some(fb))) as Arc<dyn Cleaner>
                        }
                        None => gate.clone(),
                    })
                }
                Some(CleanupRoute::Local) if base.is_some() => None,
                Some(CleanupRoute::Local) => {
                    order.contains(&CleanupRoute::Cloud).then(|| gate.clone())
                }
                _ => None,
            }
        })
    }

    /// The cleaner a one-off LLM request outside a dictation should use
    /// (Command Mode, `murmur_core::command`): the same route as dictation
    /// cleanup. `base` is the shell's on-device LLM, if loaded. With cloud
    /// cleanup wanted (consent, key, `cloud` in `cleanup_order`) this is
    /// the cleanup plan applied to `base`, so the gate's consent, budget
    /// and circuit checks apply per call; otherwise `base` alone. D126: with
    /// `command_route` set to one engine, that engine alone (`None` when it
    /// can't run; [`Self::command_unavailable`] says why), never another.
    /// Additive.
    pub fn command_cleaner(&self, base: Option<Arc<dyn Cleaner>>) -> Option<Arc<dyn Cleaner>> {
        let (plan, route) = {
            let st = self.state.lk();
            (st.command_plan.clone(), st.cfg.command_route)
        };
        match plan {
            Some(p) if route != CommandRoute::Cleanup => p(base),
            Some(p) => p(base.clone()).or(base),
            None => base,
        }
    }

    /// D126: why the engine `command_route` names can't run a command now,
    /// as a sentence for the shell's bar; `None` when it can (or the route
    /// is the cleanup order). `local` = the shell's on-device LLM is loaded
    /// or loading; `this_device` = what the shell calls it ("this PC"). A
    /// refusal the gate decides per call (circuit, budget) is left to the
    /// call. Additive.
    pub fn command_unavailable(&self, local: bool, this_device: &str) -> Option<String> {
        let (cfg, custom_key_saved) = {
            let st = self.state.lk();
            (st.cfg.clone(), st.custom_key.is_some())
        };
        let name = match cfg.command_route {
            CommandRoute::Cleanup => return None,
            CommandRoute::Local if local => return None,
            CommandRoute::Local => {
                return Some(format!(
                    "Commands and transforms are set to the AI model on {this_device}, which isn't on. {CHOOSE_ANOTHER}"
                ))
            }
            CommandRoute::OwnServer => "your own AI server",
            CommandRoute::OpenRouter => "OpenRouter",
        };
        let Some(cloud) = self.command_cloud(&cfg, custom_key_saved) else {
            return Some(format!(
                "Commands and transforms are set to {name}, which this build can't reach. {CHOOSE_ANOTHER}"
            ));
        };
        let why = if !cloud.cleanup_ready() {
            "isn't set up"
        } else if !cloud.cleanup_consent_ok() {
            "has no permission to get your text yet"
        } else if self.command_gate.not_ready() == Some(Failure::CloudCleanupNotConfigured) {
            // Only a missing OpenRouter key is left.
            "has no key saved"
        } else {
            return None;
        };
        Some(format!(
            "Commands and transforms are set to {name}, which {why}. {CHOOSE_ANOTHER}"
        ))
    }

    /// D53: the user's cleanup order as one cleaner for a long text task
    /// outside a dictation (meeting summaries, `murmur_core::summary`): the
    /// on-device LLM `base` (when loaded and listed), the server (when
    /// listed and configured) and the cloud gate (when listed and allowed,
    /// with its consent, key, budget and circuit checked per call), in
    /// the order the user set; switched-off entries are left out. `None` =
    /// nothing to run on. Unlike [`Self::command_cleaner`] the server is
    /// included. Additive.
    pub fn cleanup_cleaner(&self, base: Option<Arc<dyn Cleaner>>) -> Option<Arc<dyn Cleaner>> {
        let cfg = self.state.lk().cfg.clone();
        let cl = self.plan(&cfg, false)(base)?;
        // Everything off but a loaded on-device model: no engine.
        cl.available().then_some(cl)
    }

    /// D90: translation (`murmur_core::translate::run`) for a shell whose
    /// local engine the router owns (Android `nativeTranslate`): the
    /// dictation cleanup route ([`Self::cleanup_cleaner`]: the order the
    /// user set, server included, every hop with its own consent, budget
    /// and circuit checks), which `translate::run` tries with the server and
    /// cloud first. The on-device LLM is the warm local engine's; a cold
    /// on-demand engine (D24) is loaded only when nothing else could
    /// answer. Blocking (LLM calls bounded by `timeout`, plus a possible
    /// model load). `dictionary` = the user's, for the terms the prompt
    /// names (D64). Additive.
    pub fn translate(
        &self,
        req: &murmur_core::translate::Request,
        timeout: std::time::Duration,
    ) -> Result<murmur_core::translate::Translation, murmur_core::translate::TranslateError> {
        let base = self.one_off_llm(&req.text, |b| self.cleanup_cleaner(b));
        murmur_core::translate::run(self.cleanup_cleaner(base), req, timeout)
    }

    /// The on-device LLM for a one-off request outside a dictation
    /// (Command Mode, translation): the warm local engine's; a cold
    /// on-demand engine (D24) is loaded only when `route(None)` (the route
    /// without it) has nothing to run on and there is `input` to work on.
    fn one_off_llm(
        &self,
        input: &str,
        route: impl Fn(Option<Arc<dyn Cleaner>>) -> Option<Arc<dyn Cleaner>>,
    ) -> Option<Arc<dyn Cleaner>> {
        let (warm, cold) = {
            let st = self.state.lk();
            (st.warm_local(), st.cold_local())
        };
        let base = warm.and_then(|l| l.llm_cleaner());
        if base.is_some() || route(None).is_some() || input.trim().is_empty() {
            return base;
        }
        cold.and_then(|z| z.ensure().0.ok().and_then(|l| l.llm_cleaner()))
    }

    /// Load 3: hold the warm local engine's on-device LLM for the next
    /// local load (`MurmurCore::keep_llm`), before the shell frees this
    /// router for a language switch. Whether there was one.
    pub fn keep_llm(&self) -> bool {
        let local = self.state.lk().warm_local();
        local.is_some_and(|l| l.keep_llm())
    }

    /// Command Mode (`murmur_core::command::run`) for a shell whose local
    /// engine the router owns (Android, `nativeCommand`): the base LLM is
    /// the warm local engine's on-device model, then [`Self::command_cleaner`]
    /// applies the cleanup route (cloud first / local first, consent,
    /// budget). A
    /// cold on-demand engine (D24) is loaded only when nothing else could
    /// answer. The server route never runs commands. D126: an engine
    /// `command_route` names that can't run is [`Self::command_unavailable`]'s
    /// sentence (`this_device` = what the shell calls itself, "this phone"),
    /// never another engine. Blocking (LLM call, bounded by `timeout`, plus
    /// a possible model load).
    pub fn command(
        &self,
        instruction: &str,
        selected: Option<&str>,
        timeout: std::time::Duration,
        this_device: &str,
    ) -> Result<murmur_core::command::CommandOutput, murmur_core::command::CommandError> {
        let base = self.one_off_llm(instruction, |b| self.command_cleaner(b));
        if let Some(why) = self.command_unavailable(base.is_some(), this_device) {
            return Err(murmur_core::command::CommandError::Unavailable(why));
        }
        murmur_core::command::run(self.command_cleaner(base), instruction, selected, timeout)
    }

    /// Takes effect at the next `start_session`, except (review S5): the
    /// live session's fallback hops that the new config no longer allows
    /// are dropped, and a live cloud session that is no longer allowed
    /// switches to the next allowed route at once. A changed server config
    /// drops the cached remote backend and resets the circuit; changed STT
    /// settings do the same for the cloud route, changed cleanup settings
    /// for the cleanup circuit.
    ///
    /// D28: a schema-1 cloud config is migrated in memory first
    /// (`RouterConfig::migrate_d28`; the shell should persist its own
    /// migrated copy and move/delete keys, see `nativeMigrateCloud`), so a
    /// removed provider is never used.
    pub fn update_config(&self, cfg: RouterConfig) {
        let mut cfg = cfg;
        let rep = cfg.migrate_d28();
        let mut st = self.state.lk();
        self.note_migration(&mut st, &rep);
        if st.cfg.server != cfg.server {
            st.remote = None;
            st.circuit = Circuit::new(false);
            st.health = None;
            self.server_clean.reset_circuit();
        }
        if stt_view(&st.cfg.cloud) != stt_view(&cfg.cloud) {
            st.cloud = None;
            st.cloud_circuit = Circuit::new(true);
        }
        st.cfg = cfg;
        self.refresh_cleanup(&mut st);
        drop(st);
        self.recheck_active();
    }

    fn note_migration(&self, st: &mut State, rep: &MigrationReport) {
        if !rep.migrated {
            return;
        }
        if let Some(from) = &rep.key_from {
            if !st.key_aliases.contains(from) {
                st.key_aliases.push(from.clone());
            }
        }
        if rep.notice.is_some() {
            st.notice = rep.notice.clone();
        }
        st.cloud_usage.lk().migrate_d28(rep);
        st.migration = Some(rep.clone());
    }

    /// Set (or with `None` forget) the OpenRouter API key. Keys only ever
    /// enter the router here: never through config JSON, and nothing the
    /// router returns contains them. A changed key resets both cloud
    /// circuits (auth/quota failures are retried). D28: `provider_id` must
    /// be `"openrouter"` (or the legacy id of the migrated OpenRouter
    /// entry); any other id is ignored, so a removed provider's key never
    /// enters the router. The key is only ever sent to openrouter.ai.
    ///
    /// D52: `provider_id == "custom"` sets the optional key of the custom
    /// cleanup server instead; it is only ever sent to that server's host
    /// and never used for speech-to-text.
    pub fn set_cloud_key(&self, provider_id: &str, key: Option<SecretString>) {
        let mut st = self.state.lk();
        if provider_id == CUSTOM_CLEANUP_ID {
            let key = key.filter(|k| !k.is_empty());
            // D85: the proxy's key is its speech key too.
            let speech = st.cfg.cloud.speech_provider() == CloudProvider::LiteLlm;
            if st.custom_key != key && speech {
                st.cloud = None;
                st.cloud_circuit = Circuit::new(true);
            }
            st.custom_key = key;
            self.refresh_cleanup(&mut st);
            drop(st);
            if speech {
                self.recheck_active();
            }
            return;
        }
        if provider_id != OPENROUTER_ID && !st.key_aliases.iter().any(|a| a == provider_id) {
            return;
        }
        let key = key.filter(|k| !k.is_empty());
        if st.cloud_key != key {
            st.cloud_key = key;
            st.cloud = None;
            st.cloud_circuit = Circuit::new(true);
        }
        self.refresh_cleanup(&mut st);
        drop(st);
        self.recheck_active();
    }

    /// Legacy (D18) form: the key of a schema-1 provider entry. D28: only an
    /// `adapter == "openrouter"` entry pointing at openrouter.ai sets the
    /// OpenRouter key; any other entry's key is ignored. Kept so shells
    /// migrate at their own pace; new code calls `set_cloud_key("openrouter", …)`.
    pub fn set_cloud_key_for(&self, p: &crate::CloudProviderConfig, key: Option<SecretString>) {
        let host = p.host();
        if p.adapter == "openrouter" && (host.is_empty() || host == crate::cloud::OPENROUTER_HOST) {
            self.set_cloud_key(OPENROUTER_ID, key);
        }
    }

    /// Run `f` with the OpenRouter key (or `None`), for murmur-cloud calls
    /// to openrouter.ai that are not dictations: the model catalogue's
    /// account filter and the key-info page (`nativeCloudKeyInfo`). The
    /// key is lent, never returned. Additive (D28).
    pub fn with_cloud_key<R>(&self, f: impl FnOnce(Option<&SecretString>) -> R) -> R {
        let key = self.state.lk().cloud_key.clone();
        f(key.as_ref().filter(|k| !k.is_empty()))
    }

    /// Run `f` with the custom cleanup server's saved key (D52), for calls
    /// to `base_url` that are not dictations (the settings page's model
    /// list, "Test connection", "Test cleanup"). The key is lent only when
    /// `base_url`'s host is the consented one
    /// ([`crate::cloud::CustomCleanupConfig::saved_key_allowed_for`]); else `f` gets
    /// `None`, so a URL typed into the page never receives it. Additive.
    pub fn with_custom_cleanup_key<R>(
        &self,
        base_url: &str,
        f: impl FnOnce(Option<&SecretString>) -> R,
    ) -> R {
        let key = {
            let st = self.state.lk();
            st.cfg
                .cloud
                .custom_cleanup
                .saved_key_allowed_for(base_url)
                .then(|| st.custom_key.clone())
                .flatten()
        };
        f(key.as_ref().filter(|k| !k.is_empty()))
    }

    /// Read aloud through the user's own AI server: its API root and the
    /// key to send, or `None` (the AI provider is not the own server, this
    /// build has no own-server support, no usable address, or a saved key
    /// bound to another host). D121 as for commands: no consent asked, the typed
    /// address is it, except that a saved key goes only to the host it was
    /// tested on. Never OpenRouter. Additive.
    pub fn own_server_speech(&self) -> Option<(String, Option<SecretString>)> {
        let st = self.state.lk();
        // A leftover address must not get the text while OpenRouter is chosen.
        if st.cfg.cloud.provider != CloudProvider::LiteLlm || self.custom_cleanup_factory.is_none()
        {
            return None;
        }
        let c = &st.cfg.cloud.custom_cleanup;
        let base = c.api_base().ok()?;
        if c.host().eq_ignore_ascii_case(crate::cloud::OPENROUTER_HOST) {
            return None;
        }
        match st.custom_key.clone().filter(|k| !k.is_empty()) {
            Some(k) => c.consent_ok().then_some((base, Some(k))),
            None => Some((base, None)),
        }
    }

    /// Whether a key is set for `provider_id` (`"openrouter"` or its
    /// migrated legacy id). Additive.
    pub fn has_cloud_key(&self, provider_id: &str) -> bool {
        let st = self.state.lk();
        if provider_id == CUSTOM_CLEANUP_ID {
            return st.custom_key.as_ref().is_some_and(|k| !k.is_empty());
        }
        (provider_id == OPENROUTER_ID || st.key_aliases.iter().any(|a| a == provider_id))
            && st.cloud_key.as_ref().is_some_and(|k| !k.is_empty())
    }

    /// This month's cloud counters (the shell persists them). Additive.
    pub fn cloud_usage(&self) -> CloudUsage {
        let st = self.state.lk();
        let mut u = st.cloud_usage.lk();
        u.roll(&month_of(now_unix_ms()));
        u.clone()
    }

    /// Restore persisted counters at startup; counters of another month are
    /// dropped. Additive.
    pub fn set_cloud_usage(&self, mut usage: CloudUsage) {
        usage.roll(&month_of(now_unix_ms()));
        let st = self.state.lk();
        // Counters persisted before D28 carry the old provider ids.
        if let Some(rep) = &st.migration {
            usage.migrate_d28(rep);
        }
        *st.cloud_usage.lk() = usage;
    }

    /// Developer "Reset counters". Additive.
    pub fn reset_cloud_usage(&self) {
        let st = self.state.lk();
        *st.cloud_usage.lk() = CloudUsage {
            month: month_of(now_unix_ms()),
            providers: Vec::new(),
        };
    }

    /// The shell (re)loaded (or unloaded) its local models. Also drops the
    /// cached cloud backend, which shares the local LLM cleaner, so the next
    /// cloud session is built with the current one.
    pub fn set_local(&self, local: Option<Arc<dyn Backend>>) {
        let mut st = self.state.lk();
        st.cloud = None;
        if local.is_some() {
            st.local_capable = true;
        }
        st.local = local;
        self.refresh_cleanup(&mut st);
    }

    /// D137: the Read aloud voices the configured server offers, the
    /// default first: from the warm connection's last hello, else the last
    /// successful probe of that server; empty = none known (no server, not
    /// reached yet, or no voice model).
    pub fn server_tts_voices(&self) -> ServerVoices {
        let (backend, probed) = {
            let st = self.state.lk();
            if !st.cfg.server.is_configured() {
                return ServerVoices::default();
            }
            let addr = st.cfg.server.addr();
            let backend = st
                .remote
                .as_ref()
                .filter(|(c, _, _)| *c == st.cfg.server)
                .map(|(_, _, b)| b.clone());
            let probed = st
                .health
                .as_ref()
                .filter(|h| h.ok && h.server.as_deref() == Some(addr.as_str()))
                .map(|h| ServerVoices::of(&h.models));
            (backend, probed)
        };
        // The backend's own lock: taken after ours is released.
        match backend.and_then(|b| b.server_hello()) {
            Some(h) if h.features.iter().any(|f| f == murmur_protocol::FEATURE_TTS) => {
                ServerVoices::of(&h.models)
            }
            Some(_) => ServerVoices::default(),
            None => probed.unwrap_or_default(),
        }
    }

    /// History: the speech model the configured server's last hello names
    /// for `language` (else its default one); `None` before any hello.
    pub fn server_speech_model(&self, language: Option<&str>) -> Option<String> {
        let backend = {
            let st = self.state.lk();
            st.remote
                .as_ref()
                .filter(|(c, _, _)| *c == st.cfg.server)
                .map(|(_, _, b)| b.clone())
        };
        // The backend's own lock: taken after ours is released.
        let h = backend?.server_hello()?;
        let named = language
            .and_then(|l| h.models.languages.get(l))
            .or(h.models.speech.as_ref())
            .and_then(|m| m.name().map(str::to_owned));
        named.or_else(|| Some(h.asr_model).filter(|m| !m.is_empty()))
    }

    pub fn config(&self) -> RouterConfig {
        self.state.lk().cfg.clone()
    }

    pub fn capabilities(&self) -> Capabilities {
        let st = self.state.lk();
        Capabilities {
            local: st.local_capable,
            remote: self.remote_factory.is_some(),
            asr_engines: st.asr_engines.clone(),
            llm: st.llm,
            proto: murmur_protocol::PROTO_MAX,
            core_version: murmur_core::VERSION.into(),
        }
    }

    /// Cloud STT support of this build (D18). Additive.
    pub fn cloud_capabilities(&self) -> CloudCapabilities {
        let st = self.state.lk();
        let cloud = self.cloud_factory.is_some();
        CloudCapabilities {
            cloud,
            adapters: if cloud {
                st.cloud_adapters.clone()
            } else {
                Vec::new()
            },
        }
    }

    // ---- §9 mirror -------------------------------------------------------

    pub fn start_session(&self, cfg: SessionConfig) -> Result<(), RouterError> {
        self.start_session_info(cfg).map(|_| ())
    }

    /// `start_session` that also says how the session started: the route
    /// (engine, cloud provider/model, server, start-time fallback) for a
    /// "Transcribing via …" label, and `queued` (server busy, waiting for
    /// a worker). Additive (2026-10-22).
    pub fn start_session_info(&self, cfg: SessionConfig) -> Result<StartInfo, RouterError> {
        self.start_with(cfg, false)
    }

    /// D55: `start_session_info` on the client route alone, whatever the
    /// route order says: audio recorded while the phone's speech model was
    /// loading is transcribed on the phone (owner decision 2026-11-05), so
    /// neither the server nor the cloud ever sees it, and there is no
    /// fallback hop. A cold local engine with a loader loads on demand (D24);
    /// without a local engine the start fails with `local_not_ready`.
    /// Cleanup follows the cleanup order as for any phone dictation.
    pub fn start_session_local(&self, cfg: SessionConfig) -> Result<StartInfo, RouterError> {
        self.start_with(cfg, true)
    }

    fn start_with(&self, cfg: SessionConfig, local_only: bool) -> Result<StartInfo, RouterError> {
        // One start at a time: a concurrent start must see (and cancel) the
        // session this one installs, never overwrite it (review C7).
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
    /// half-updated: it is cancelled and dropped (review C8).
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
    /// failure switches route); `None` without a live session. Additive.
    pub fn session_route(&self) -> Option<SessionRoute> {
        self.session().as_ref()?.live_route()
    }

    /// Never blocks on the network: a failover found here connects on a
    /// helper thread while the audio keeps being buffered (review C3).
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
            self.note_failure(a.kind, e.kind, e.retry_after_s);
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
    /// is told to abort; no fallback is tried; review C4).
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
        // fallback replay lost the rest even if its engine saw no overflow
        // (review C18).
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

    /// Blocking health probe of the configured server (Developer "Test
    /// connection"). Never panics; failures come back in the report.
    pub fn probe_server(&self) -> HealthReport {
        let (server, backend) = {
            let mut st = self.state.lk();
            let server = st.cfg.server.clone();
            if self.remote_factory.is_none() {
                return HealthReport::failed(
                    EngineKind::Remote,
                    &BackendError::new(
                        Failure::ServerNotConfigured,
                        "this build has no server support",
                    ),
                );
            }
            if !server.is_configured() {
                return HealthReport::failed(
                    EngineKind::Remote,
                    &BackendError::new(Failure::ServerNotConfigured, "no server host set"),
                );
            }
            (server, self.remote_for(&mut st))
        };
        let mut h = backend.probe();
        h.server.get_or_insert_with(|| server.addr());
        let mut st = self.state.lk();
        if st.cfg.server == server {
            if h.ok {
                st.circuit = Circuit::new(false);
            } else if let Some(k) = h.error.as_deref().and_then(failure_from_str) {
                st.circuit.record(k, h.retry_after_s, Instant::now());
            }
            st.health = Some(h.clone());
        }
        h
    }

    /// Blocking probe of an arbitrary (unsaved) server config, e.g. the
    /// Developer form before Save. Does not touch router state. Additive.
    pub fn probe_config(&self, server: &ServerConfig) -> HealthReport {
        match &self.remote_factory {
            None => HealthReport::failed(
                EngineKind::Remote,
                &BackendError::new(
                    Failure::ServerNotConfigured,
                    "this build has no server support",
                ),
            ),
            Some(_) if !server.is_configured() => HealthReport::failed(
                EngineKind::Remote,
                &BackendError::new(Failure::ServerNotConfigured, "no server host set"),
            ),
            Some(f) => {
                let mut h = f(server).probe();
                h.server.get_or_insert_with(|| server.addr());
                h
            }
        }
    }

    /// Developer "Test" (D18/D28): transcribe the bundled test clip with
    /// an (unsaved) OpenRouter config. `key: None` = the stored key.
    /// Blocking; never panics. Does not need consent (the clip is
    /// public-domain audio, not the user's). A success with the saved STT
    /// settings closes the cloud circuit.
    pub fn probe_cloud(&self, o: &OpenRouterConfig, key: Option<SecretString>) -> HealthReport {
        let fail = |k: Failure, m: &str| {
            let mut h = HealthReport::failed(EngineKind::Cloud, &BackendError::new(k, m));
            h.provider = Some(OPENROUTER_ID.into());
            h.model = Some(o.stt.model.clone());
            h
        };
        let Some(f) = &self.cloud_factory else {
            return fail(
                Failure::CloudNotConfigured,
                "this build has no cloud support",
            );
        };
        if let Err(e) = o.validate() {
            return fail(Failure::CloudNotConfigured, &e);
        }
        let typed = key.filter(|k| !k.is_empty());
        let key = typed.or_else(|| self.state.lk().cloud_key.clone());
        let Some(key) = key.filter(|k| !k.is_empty()) else {
            return fail(Failure::CloudNotConfigured, "no API key");
        };
        let mut h = f(o, key).probe();
        h.engine = EngineKind::Cloud;
        h.provider.get_or_insert_with(|| OPENROUTER_ID.into());
        h.model.get_or_insert_with(|| o.stt.model.clone());
        self.note_probe(&or_view(o), &h);
        h
    }

    /// D85: the Speech page's "Test" on the LiteLLM proxy: transcribe the
    /// bundled public-domain clip with `c` (its address and `stt_model`).
    /// `key: None` = the saved proxy key, which only goes to a host the
    /// user agreed to send text or audio to. Blocking; never panics; no
    /// consent needed (the clip is not the user's audio).
    pub fn probe_custom_stt(
        &self,
        c: &CustomCleanupConfig,
        key: Option<SecretString>,
    ) -> HealthReport {
        let fail = |k: Failure, m: &str| {
            let mut h = HealthReport::failed(EngineKind::Cloud, &BackendError::new(k, m));
            h.provider = Some(CUSTOM_CLEANUP_ID.into());
            h.model = Some(c.stt_model.trim().to_string());
            h
        };
        let Some(f) = &self.custom_stt_factory else {
            return fail(
                Failure::CloudNotConfigured,
                "this build has no cloud support",
            );
        };
        if let Err(e) = c.validate() {
            return fail(Failure::CloudNotConfigured, &e);
        }
        if !c.stt_ready() {
            return fail(
                Failure::CloudNotConfigured,
                "no proxy address or speech model set",
            );
        }
        let key = key.filter(|k| !k.is_empty()).or_else(|| {
            (c.consent_ok() || c.stt_consent_ok())
                .then(|| self.state.lk().custom_key.clone())
                .flatten()
        });
        let mut h = f(c, key).probe();
        h.engine = EngineKind::Cloud;
        h.provider = Some(CUSTOM_CLEANUP_ID.into());
        h.model
            .get_or_insert_with(|| c.stt_model.trim().to_string());
        self.note_probe(&litellm_view(c), &h);
        h
    }

    /// A probe of the saved speech settings closes the cloud circuit on
    /// success and records a failure otherwise.
    fn note_probe(&self, view: &SttView, h: &HealthReport) {
        let mut st = self.state.lk();
        if stt_view(&st.cfg.cloud) == *view {
            if h.ok {
                st.cloud_circuit = Circuit::new(true);
            } else if let Some(k) = h.error.as_deref().and_then(failure_from_str) {
                st.cloud_circuit.record_failure(k, Instant::now());
            }
        }
    }

    /// D75: the dictation routes a start would walk right now, in order,
    /// each with the reason a start would skip it *without trying* (no
    /// server host, an open or sticky circuit with a viable fallback,
    /// missing cloud consent/key/budget, no local engine). Read-only and
    /// no network: a route with `skip: None` would be tried, and a server
    /// may still fail to answer. A cold local engine with an on-demand
    /// loader (D24) counts as triable. Additive.
    pub fn route_checks(&self) -> Vec<RouteCheck> {
        let st = self.state.lk();
        if st.cfg.validate_order().is_err() {
            return Vec::new();
        }
        let routes = self.routes(&st);
        let now = Instant::now();
        routes
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let skip = match r {
                    Route::Client => (st.warm_local().is_none() && st.lazy.is_none()).then(|| {
                        BackendError::new(Failure::LocalNotReady, "local model not loaded")
                    }),
                    Route::Server => {
                        if !st.cfg.server.is_configured() {
                            Some(BackendError::new(
                                Failure::ServerNotConfigured,
                                "no server host set",
                            ))
                        } else if let Some(left) = st.circuit.throttled_left(now) {
                            Some(BackendError::throttled(Some(left)))
                        } else if st.circuit.sticky
                            || (st.circuit.is_open(now) && self.viable_after(&st, &routes, i))
                        {
                            Some(BackendError::new(
                                st.circuit.reason.unwrap_or(Failure::CircuitOpen),
                                "paused after recent failures",
                            ))
                        } else {
                            None
                        }
                    }
                    Route::Cloud => {
                        if st.cloud_circuit.sticky
                            || (st.cloud_circuit.is_open(now) && self.viable_after(&st, &routes, i))
                        {
                            Some(BackendError::new(Failure::CircuitOpen, "circuit open"))
                        } else {
                            st.cloud_check().err()
                        }
                    }
                };
                RouteCheck {
                    kind: r.engine(),
                    skip,
                }
            })
            .collect()
    }

    pub fn route_status(&self) -> RouteStatus {
        let st = self.state.lk();
        let now = Instant::now();
        RouteStatus {
            last: st.last_route.clone(),
            circuit: st.circuit.status(now),
            health: st.health.clone(),
            last_diag: st.last_diag.clone(),
            cloud_circuit: self
                .cloud_factory
                .is_some()
                .then(|| st.cloud_circuit.status(now)),
            cleanup_circuit: (self.cleanup_factory.is_some()
                || self.custom_cleanup_factory.is_some())
            .then(|| self.gate.circuit_status()),
        }
    }

    /// Close the circuit breakers (Developer "Reset circuit"). Additive.
    pub fn reset_circuit(&self) {
        let mut st = self.state.lk();
        st.circuit = Circuit::new(false);
        st.cloud_circuit = Circuit::new(true);
        self.gate.reset_circuit();
        self.command_gate.reset_circuit();
        self.server_clean.reset_circuit();
    }

    // ---- internals --------------------------------------------------------

    /// The remote backend for the current server config, built with the
    /// adaptive connect timeout (D24): the configured value, raised to
    /// `rtt × 6` (1.5-10 s) after a probe of this server measured its RTT.
    fn remote_for(&self, st: &mut State) -> Arc<dyn Backend> {
        let rtt = st
            .health
            .as_ref()
            .filter(|h| h.ok && h.server.as_deref() == Some(st.cfg.server.addr().as_str()))
            .and_then(|h| h.rtt_ms)
            .map(|r| r.median);
        let timeout = effective_connect_timeout_ms(st.cfg.server.connect_timeout_ms, rtt);
        if let Some((c, t, b)) = &st.remote {
            if *c == st.cfg.server && *t == timeout {
                return b.clone();
            }
        }
        let f = self.remote_factory.as_ref().expect("remote factory");
        let mut eff = st.cfg.server.clone();
        eff.connect_timeout_ms = timeout;
        let b = f(&eff);
        st.remote = Some((st.cfg.server.clone(), timeout, b.clone()));
        // The server cleanup hop talks through the same backend (one warm
        // connection); a rebuilt one replaces it there too.
        let mut g = self.server_clean.st.lk();
        if g.backend.is_some() {
            g.backend = Some(b.clone());
        }
        b
    }

    fn cloud_for(&self, st: &mut State, gate: CloudGate) -> Arc<dyn Backend> {
        let view = gate.view();
        if let Some((c, b)) = &st.cloud {
            if *c == view {
                return b.clone();
            }
        }
        let b = match gate {
            CloudGate::OpenRouter(o, key) => {
                let f = self.cloud_factory.as_ref().expect("cloud factory");
                f(&o, key)
            }
            CloudGate::LiteLlm(c, key) => {
                let f = self
                    .custom_stt_factory
                    .as_ref()
                    .expect("custom stt factory");
                f(&c, key)
            }
        };
        // The cloud STT backend runs a client-side pipeline: it cleans with
        // the same plan as the local engine (D28 §2.5 table).
        b.install_cleanup(st.cleanup_plan.clone());
        st.cloud = Some((view, b.clone()));
        b
    }

    fn note_failure(&self, kind: EngineKind, f: Failure, retry_after_s: Option<u64>) {
        let mut st = self.state.lk();
        let now = Instant::now();
        match kind {
            EngineKind::Remote => st.circuit.record(f, retry_after_s, now),
            EngineKind::Cloud => st.cloud_circuit.record(f, retry_after_s, now),
            _ => {}
        }
    }

    /// Routes this build + the user toggles allow, in order.
    fn routes(&self, st: &State) -> Vec<Route> {
        let server_eff = self.remote_factory.is_some() && st.cfg.allow_server;
        let client_eff = st.local_capable && st.cfg.allow_client;
        let cloud_eff = self.cloud_supported(&st.cfg.cloud) && st.cfg.allow_cloud;
        let list = if st.cfg.order.is_empty() {
            // Legacy D17 policy: never the cloud.
            match st.cfg.prefer {
                Prefer::Client => vec![Route::Client, Route::Server],
                _ => vec![Route::Server, Route::Client],
            }
        } else {
            st.cfg.order.clone()
        };
        list.into_iter()
            .filter(|r| match r {
                Route::Server => server_eff,
                Route::Client => client_eff,
                Route::Cloud => cloud_eff,
            })
            .collect()
    }

    /// Is some route after `i` likely to serve the session (a ready local
    /// engine, a closed-circuit server, or a closed-circuit cloud that has
    /// a provider, consent, key and budget)? Open circuits are only
    /// honoured when it is (an unusable cloud is no fallback, review C10).
    fn viable_after(&self, st: &State, routes: &[Route], i: usize) -> bool {
        self.viable_after_with(st, routes, i, true)
    }

    /// `cold`: whether a local engine that must first be loaded on demand
    /// counts (D24: yes for an unreachable server; no for a merely busy
    /// one, where waiting for a worker beats loading a model).
    fn viable_after_with(&self, st: &State, routes: &[Route], i: usize, cold: bool) -> bool {
        let now = Instant::now();
        routes[i + 1..].iter().any(|r| match r {
            Route::Client => st.warm_local().is_some() || (cold && st.lazy.is_some()),
            Route::Server => st.cfg.server.is_configured() && !st.circuit.is_open(now),
            Route::Cloud => !st.cloud_circuit.is_open(now) && st.cloud_check().is_ok(),
        })
    }

    /// Resolve route `r` to a backend for the fallback chain (no network).
    fn hop(&self, st: &mut State, r: Route) -> Option<Hop> {
        let mut ident = Ident::local();
        ident.route = r;
        let mut lazy = None;
        let (kind, backend) = match r {
            Route::Client => match (st.warm_local(), st.cold_local()) {
                (Some(l), _) => (EngineKind::Local, l),
                (None, Some(z)) => {
                    lazy = Some(z.clone());
                    (EngineKind::Local, z as Arc<dyn Backend>)
                }
                (None, None) => (EngineKind::Local, st.local.clone()?),
            },
            Route::Server => {
                if !st.cfg.server.is_configured() || st.circuit.sticky {
                    return None;
                }
                ident.server = Some(st.cfg.server.clone());
                (EngineKind::Remote, self.remote_for(st))
            }
            Route::Cloud => {
                if st.cloud_circuit.sticky {
                    return None;
                }
                let gate = st.cloud_check().ok()?;
                ident.cloud = Some(gate.view());
                (EngineKind::Cloud, self.cloud_for(st, gate))
            }
        };
        Some(Hop {
            kind,
            backend,
            ident,
            lazy,
        })
    }

    /// Is the endpoint `id` still allowed by the *current* config, toggles,
    /// consent and key? Checked before every fallback hop / replay and when
    /// the config or a key changes mid-session (review S5).
    fn ident_allowed(&self, st: &mut State, id: &Ident) -> bool {
        if !self.routes(st).contains(&id.route) {
            return false;
        }
        match id.route {
            Route::Client => true,
            Route::Server => id.server.as_ref() == Some(&st.cfg.server) && !st.circuit.sticky,
            Route::Cloud => {
                !st.cloud_circuit.sticky
                    && match (st.cloud_check(), id.cloud.as_ref()) {
                        (Ok(g), Some(c)) => g.view() == *c,
                        _ => false,
                    }
            }
        }
    }

    /// The config or a key changed: drop fallback hops that are no longer
    /// allowed and leave a server/cloud engine that is no longer allowed
    /// right away (its audio is replayed to the next allowed route).
    fn recheck_active(&self) {
        let mut g = self.session();
        let Some(a) = g.as_mut() else { return };
        let current_ok = {
            let mut st = self.state.lk();
            a.fallbacks
                .retain(|h| self.ident_allowed(&mut st, &h.ident));
            // A running server session keeps going (the user's own
            // machine; the config applies from the next session), but a
            // third-party cloud upload stops now.
            a.engine.is_none()
                || a.kind != EngineKind::Cloud
                || self.ident_allowed(&mut st, &a.ident)
        };
        if !current_ok {
            self.begin_switch(
                a,
                BackendError::new(Failure::CloudNotConfigured, "cloud turned off mid-session"),
            );
        }
        if a.fallbacks.is_empty() && a.switching.is_none() {
            a.buffer = None;
        }
    }

    fn start_routes(
        &self,
        st: &mut State,
        cfg: SessionConfig,
        diag: &mut RouteDiag,
        local_only: bool,
    ) -> (Active, Result<bool, RouterError>) {
        if let Err(e) = st.cfg.validate_order() {
            return (Active::dead(cfg, e.to_string(), None), Err(e));
        }
        let mut routes = self.routes(st);
        if local_only {
            routes.retain(|r| *r == Route::Client);
            if routes.is_empty() {
                return (
                    Active::dead(cfg, RouterError::LocalNotReady.to_string(), None),
                    Err(RouterError::LocalNotReady),
                );
            }
        }
        if routes.is_empty() {
            return (
                Active::dead(cfg, RouterError::NoEngineEnabled.to_string(), None),
                Err(RouterError::NoEngineEnabled),
            );
        }
        let server_cleans = self.server_cleans(st);
        let rcfg = remote_cfg(&cfg, server_cleans);
        let mut route = RouteInfo::default();
        // Last non-local failure (engine, error, index) for the error path.
        let mut last_fail: Option<(EngineKind, BackendError, usize)> = None;
        let mut local_not_ready = false;
        // The client route is first but cold: the later routes are tried
        // before loading it (client-first semantics, D17); if none starts,
        // it is loaded on demand (D24).
        let mut cold_pending = false;
        for (i, r) in routes.iter().copied().enumerate() {
            let kind = r.engine();
            if r == Route::Client {
                if let Some(z) = st.cold_local() {
                    if i == 0 && routes.len() > 1 {
                        cold_pending = true;
                        route
                            .fallback
                            .get_or_insert_with(|| Failure::LocalNotReady.as_str().into());
                        continue;
                    }
                    let cause = last_fail.map(|(_, e, _)| e).unwrap_or_else(|| {
                        BackendError::new(Failure::LocalNotReady, "local model not loaded")
                    });
                    let remote = (rcfg, server_cleans);
                    let a = self.start_cold(st, cfg, remote, route, z, &routes[i + 1..], cause);
                    return (a, Ok(false));
                }
            }
            let tried = match r {
                Route::Client => match st.warm_local() {
                    Some(l) => match l.start_session(&cfg) {
                        Ok(i) => Try::Started(l, i.queued),
                        Err(e) => {
                            // A broken local engine is final, as in D17.
                            let msg = format!("local engine: {}", e.message);
                            route.engine = EngineKind::Local.as_str().into();
                            return (
                                Active::dead(cfg, msg.clone(), Some(route)),
                                Err(RouterError::ServerUnavailable(msg)),
                            );
                        }
                    },
                    None => {
                        local_not_ready = true;
                        Try::Skip(BackendError::new(
                            Failure::LocalNotReady,
                            "local model not loaded",
                        ))
                    }
                },
                Route::Server => {
                    route.server = Some(st.cfg.server.addr());
                    self.try_server(st, &rcfg, &routes, i, &mut diag.connect_ms)
                }
                Route::Cloud => self.try_cloud(st, &cfg, &routes, i, &mut route),
            };
            match tried {
                Try::Started(backend, queued) => {
                    route.engine = kind.as_str().into();
                    if kind != EngineKind::Cloud {
                        route.provider = None;
                        route.model = None;
                    }
                    let mut fallbacks: VecDeque<Hop> = VecDeque::new();
                    if kind != EngineKind::Local {
                        for r in &routes[i + 1..] {
                            if let Some(h) = self.hop(st, *r) {
                                fallbacks.push_back(h);
                            }
                        }
                    }
                    let ident = Ident {
                        route: r,
                        cloud: (r == Route::Cloud)
                            .then(|| st.cloud.as_ref().map(|(p, _)| p.clone()))
                            .flatten(),
                        server: (r == Route::Server).then(|| st.cfg.server.clone()),
                    };
                    let mut a = Active::live(cfg, backend, kind, route);
                    a.ident = ident;
                    a.remote_cfg = rcfg;
                    a.server_cleans = server_cleans;
                    if !fallbacks.is_empty() {
                        a.buffer = Some(Vec::new());
                    }
                    a.fallbacks = fallbacks;
                    return (a, Ok(queued));
                }
                Try::Skip(e) => {
                    route.fallback.get_or_insert_with(|| e.kind.as_str().into());
                    if kind != EngineKind::Local {
                        last_fail = Some((kind, e, i));
                    }
                }
            }
        }
        // Nothing started.
        if cold_pending {
            if let Some(z) = st.cold_local() {
                let cause = last_fail.map(|(_, e, _)| e).unwrap_or_else(|| {
                    BackendError::new(Failure::LocalNotReady, "local model not loaded")
                });
                let remote = (rcfg, server_cleans);
                let a = self.start_cold(st, cfg, remote, route, z, &[], cause);
                return (a, Ok(false));
            }
        }
        let Some((kind, e, i)) = last_fail else {
            // Only local routes, none ready.
            return (
                Active::dead(cfg, RouterError::LocalNotReady.to_string(), None),
                Err(RouterError::LocalNotReady),
            );
        };
        route.engine = kind.as_str().into();
        route.fallback = Some(e.kind.as_str().into());
        let local_after = routes[i + 1..].contains(&Route::Client) && st.local.is_some();
        let err = if local_after && local_not_ready {
            RouterError::ServerUnavailable(format!("{e}; local model not ready"))
        } else if kind == EngineKind::Cloud
            && matches!(
                e.kind,
                Failure::CloudNotConfigured | Failure::BudgetExceeded
            )
            && routes.iter().all(|r| *r == Route::Cloud)
        {
            // The only listed route is the cloud and it is not usable.
            RouterError::NoEngineEnabled
        } else if e.kind == Failure::ServerNotConfigured {
            RouterError::ServerNotConfigured
        } else if e.kind == Failure::Throttled {
            RouterError::Throttled {
                message: e.message.clone(),
                retry_after_s: e.retry_after_s,
            }
        } else {
            RouterError::ServerUnavailable(e.to_string())
        };
        let msg = match &err {
            RouterError::NoEngineEnabled => format!("{err} ({e})"),
            _ => err.to_string(),
        };
        (Active::dead(cfg, msg, Some(route)), Err(err))
    }

    /// D24: no warm local engine, and the routes before the client did not
    /// start. The session goes live at once on the client route: audio is
    /// buffered while a helper thread loads the on-device engine, then it
    /// is replayed (the same machinery as a mid-session failover). The
    /// routes after the client stay fallbacks if the load fails.
    /// `remote`: the server route's config and whether it cleans (D36).
    #[allow(clippy::too_many_arguments)]
    fn start_cold(
        &self,
        st: &mut State,
        cfg: SessionConfig,
        remote: (SessionConfig, bool),
        mut route: RouteInfo,
        z: Arc<LazyLocal>,
        later: &[Route],
        cause: BackendError,
    ) -> Active {
        route.engine = EngineKind::Local.as_str().into();
        route
            .fallback
            .get_or_insert_with(|| cause.kind.as_str().into());
        route.provider = None;
        route.model = None;
        let mut hops = VecDeque::from([Hop {
            kind: EngineKind::Local,
            backend: z.clone() as Arc<dyn Backend>,
            ident: Ident::local(),
            lazy: Some(z),
        }]);
        for r in later {
            if let Some(h) = self.hop(st, *r) {
                hops.push_back(h);
            }
        }
        let mut a = Active::dead(cfg, String::new(), Some(route));
        (a.remote_cfg, a.server_cleans) = remote;
        a.dead = None;
        a.switched = true;
        a.diag.local_cold = true;
        a.buffer = Some(Vec::new());
        self.spawn_switch(&mut a, hops, cause);
        a
    }

    /// `connect_ms`: set to the time spent connecting + starting, when the
    /// server was actually tried.
    fn try_server(
        &self,
        st: &mut State,
        cfg: &SessionConfig,
        routes: &[Route],
        i: usize,
        connect_ms: &mut Option<u32>,
    ) -> Try {
        if !st.cfg.server.is_configured() {
            return Try::Skip(BackendError::new(
                Failure::ServerNotConfigured,
                "no server host set",
            ));
        }
        // D112: the server locked this address out; even with no fallback
        // a start inside the lockout would only be refused again.
        if let Some(left) = st.circuit.throttled_left(Instant::now()) {
            return Try::Skip(BackendError::throttled(Some(left)));
        }
        let viable = self.viable_after(st, routes, i);
        if viable && st.circuit.is_open(Instant::now()) {
            return Try::Skip(BackendError::new(Failure::CircuitOpen, "circuit open"));
        }
        // Auth/proto failures are not retried until the config changes,
        // even without a fallback.
        if st.circuit.sticky {
            let kind = st.circuit.reason.unwrap_or(Failure::AuthFailed);
            return Try::Skip(BackendError::new(
                kind,
                "not retried until the server settings change",
            ));
        }
        let remote = self.remote_for(st);
        let t0 = Instant::now();
        let started = remote.start_session(cfg);
        *connect_ms = Some(t0.elapsed().as_millis().min(u32::MAX as u128) as u32);
        match started {
            Ok(info) if info.queued && self.viable_after_with(st, routes, i, false) => {
                remote.cancel();
                Try::Skip(BackendError::new(
                    Failure::Busy,
                    "server queued the session",
                ))
            }
            Ok(i) => Try::Started(remote, i.queued),
            Err(e) => {
                st.circuit.record(e.kind, e.retry_after_s, Instant::now());
                Try::Skip(e)
            }
        }
    }

    fn try_cloud(
        &self,
        st: &mut State,
        cfg: &SessionConfig,
        routes: &[Route],
        i: usize,
        route: &mut RouteInfo,
    ) -> Try {
        let gate = match st.cloud_check() {
            Ok(x) => x,
            Err(e) => return Try::Skip(e),
        };
        let view = gate.view();
        route.provider = Some(view.provider_id().into());
        route.model = Some(view.model());
        if st.cloud_circuit.is_open(Instant::now()) && self.viable_after(st, routes, i) {
            return Try::Skip(BackendError::new(
                Failure::CircuitOpen,
                "cloud circuit open",
            ));
        }
        if st.cloud_circuit.sticky {
            let kind = st.cloud_circuit.reason.unwrap_or(Failure::AuthFailed);
            return Try::Skip(BackendError::new(
                kind,
                "not retried until the cloud key or provider changes",
            ));
        }
        let cloud = self.cloud_for(st, gate);
        match cloud.start_session(cfg) {
            Ok(i) => Try::Started(cloud, i.queued),
            Err(e) => Try::Skip(e),
        }
    }

    fn commit_active(
        &self,
        a: &mut Active,
        rx: &mpsc::Receiver<CommitMsg>,
        tx: &mpsc::Sender<CommitMsg>,
        cancelled: &AtomicBool,
    ) -> CommitResult {
        let cancelled_result = |a: &Active| error_result("cancelled", Some(a.route.clone()));
        loop {
            if cancelled.load(Ordering::SeqCst) {
                return cancelled_result(a);
            }
            if a.switching.is_some() && !self.wait_switch(a, cancelled) {
                return cancelled_result(a);
            }
            if let Some(msg) = a.dead.clone() {
                return error_result(msg, Some(a.route.clone()));
            }
            let engine = a.engine.clone().expect("live session has an engine");
            let deadline = if a.kind == EngineKind::Local {
                far_deadline()
            } else {
                if let Some(e) = a.relevant_failure(engine.session_failure()) {
                    let e = normalize_mid_session(e);
                    self.note_failure(a.kind, e.kind, e.retry_after_s);
                    self.begin_switch(a, e);
                    continue;
                }
                let audio_ms = a.samples * 1000 / SAMPLE_RATE as u64;
                self.commit_deadline(a.kind, audio_ms, &a.cfg)
            };
            // The engine commits on a helper thread so `cancel()` can stop
            // the wait (and tell the engine) at any time.
            if let Some(c) = self
                .committing
                .lk()
                .as_mut()
                .filter(|c| std::ptr::eq(Arc::as_ptr(&c.cancelled), cancelled))
            {
                c.engine = Some(engine.clone());
            }
            if cancelled.load(Ordering::SeqCst) {
                engine.cancel();
                return cancelled_result(a);
            }
            let (e2, tx2) = (engine.clone(), tx.clone());
            std::thread::Builder::new()
                .name("murmur-router-commit".into())
                .spawn(move || {
                    let _ = tx2.send(CommitMsg::Done(Box::new(e2.commit(deadline))));
                })
                .expect("spawn commit thread");
            let out = match rx.recv() {
                Ok(CommitMsg::Done(r)) => *r,
                Ok(CommitMsg::Cancelled) | Err(_) => return cancelled_result(a),
            };
            if cancelled.load(Ordering::SeqCst) {
                return cancelled_result(a);
            }
            if a.kind == EngineKind::Local {
                return finish(out, &a.route);
            }
            match out {
                Ok(r) => return self.finish_remote(a, r),
                Err(e) => {
                    // `begin_switch` cancels the failed session.
                    self.note_failure(a.kind, e.kind, e.retry_after_s);
                    self.begin_switch(a, e);
                }
            }
        }
    }

    fn commit_deadline(&self, kind: EngineKind, audio_ms: u64, cfg: &SessionConfig) -> Instant {
        let st = self.state.lk();
        let ms = match kind {
            EngineKind::Cloud => {
                let base = st.cloud.as_ref().map_or(6000, |(v, _)| v.timeout_base_ms());
                // D28: the cloud cleanup has its own timeout.
                // D36: the whole cleanup chain may run (one budget per
                // engine in the order).
                let llm = self.cleanup_budget_ms(&st, cfg.llm_timeout_ms);
                let d = Duration::from_millis(base + audio_ms / 2 + llm);
                return Instant::now() + d.min(CLOUD_DEADLINE_MAX);
            }
            _ => st.cfg.server.commit_timeout_base_ms + audio_ms * 3 / 10 + cfg.llm_timeout_ms,
        };
        Instant::now() + Duration::from_millis(ms)
    }

    /// Time the cleanup chain may take: one `session_ms` per on-device /
    /// server hop, the cloud cleanup timeout for the cloud (D36).
    fn cleanup_budget_ms(&self, st: &State, session_ms: u64) -> u64 {
        let cloud = self.cloud_cleanup_on(&st.cfg);
        let server = self.server_clean.backend().is_some();
        let ms: u64 = st
            .cfg
            .effective_cleanup_order()
            .iter()
            .map(|r| match r {
                CleanupRoute::Local => session_ms,
                CleanupRoute::Server if server => session_ms,
                CleanupRoute::Cloud if cloud => st.cfg.cloud.cleanup_timeout_ms(),
                _ => 0,
            })
            .sum();
        ms.max(session_ms)
    }

    /// A remote/cloud backend produced the (final) result. D36: a server
    /// result is re-cleaned on the client when another engine comes first
    /// in the cleanup order, or the server could not clean it.
    fn finish_remote(&self, a: &Active, mut r: CommitResult) -> CommitResult {
        let mut engine = if a.kind == EngineKind::Remote {
            "server"
        } else {
            "local"
        };
        if a.kind == EngineKind::Remote {
            if let Some(cl) = self.refinish_cleaner(a, &r) {
                let ctx = a.last_ctx.clone().unwrap_or_default();
                // Keeps the server's route info (taken below).
                r = murmur_core::refinish(&a.cfg, &ctx, cl, r);
                engine = "local";
            }
        }
        let mut st = self.state.lk();
        let mut route = a.route.clone();
        let rr = r.route.take();
        match a.kind {
            EngineKind::Cloud => {
                // Success closes a half-open circuit.
                if !st.cloud_circuit.sticky {
                    st.cloud_circuit = Circuit::new(true);
                }
                if let Some(rr) = rr {
                    route.provider = rr.provider.or(route.provider);
                    route.model = rr.model.or(route.model);
                    route.billed_audio_ms = rr.billed_audio_ms;
                    route.cost_usd = rr.cost_usd;
                    route.cost_estimated = rr.cost_estimated;
                }
                if let (Some(id), Some(ms)) = (route.provider.clone(), route.billed_audio_ms) {
                    let mut u = st.cloud_usage.lk();
                    u.roll(&month_of(now_unix_ms()));
                    u.record(
                        &id,
                        ms,
                        route.cost_usd,
                        route.cost_estimated.unwrap_or(false),
                    );
                }
            }
            _ => {
                if !st.circuit.sticky {
                    st.circuit = Circuit::new(false);
                }
                if let Some(rr) = rr {
                    route.rtt_ms = rr.rtt_ms.or(route.rtt_ms);
                    route.queue_ms = rr.queue_ms.or(route.queue_ms);
                    route.server_core = rr.server_core.or(route.server_core);
                    route.server = rr.server.or(route.server);
                }
            }
        }
        llm_into_route(&r, &mut route, engine);
        r.route = Some(route);
        r
    }

    /// The current backend failed: continue on the next allowed one in
    /// the chain with the buffered audio, or die. The new backend's
    /// connect + replay run on a helper thread (review C3); audio pushed
    /// meanwhile is buffered and handed over on install.
    fn begin_switch(&self, a: &mut Active, e: BackendError) {
        if let Some(r) = a.engine.take() {
            r.cancel();
        }
        // The primary's failure explains the route; later hops keep it.
        if !a.switched {
            a.route.fallback = Some(e.kind.as_str().into());
            a.switched = true;
        }
        // S5: never replay to a route the current config no longer allows.
        let hops: VecDeque<Hop> = {
            let mut st = self.state.lk();
            std::mem::take(&mut a.fallbacks)
                .into_iter()
                .filter(|h| self.ident_allowed(&mut st, &h.ident))
                .collect()
        };
        if hops.is_empty() {
            a.dead = Some(format!("server_unavailable: {e}"));
            a.buffer = None;
            return;
        }
        self.spawn_switch(a, hops, e);
    }

    /// Start the failover to `hops` on a helper thread.
    fn spawn_switch(&self, a: &mut Active, hops: VecDeque<Hop>, e: BackendError) {
        let snapshot = a.buffer.clone().unwrap_or_default();
        if a.buffer.is_none() {
            a.buffer = Some(Vec::new());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let next = hops.front().map(|h| (h.kind, h.ident.clone()));
        let lazy = hops.front().and_then(|h| h.lazy.clone());
        let (tx, rx) = mpsc::channel();
        let (cfg, ctx, c2, cause) = (a.cfg.clone(), a.last_ctx.clone(), cancel.clone(), e.clone());
        let rcfg = a.remote_cfg.clone();
        std::thread::Builder::new()
            .name("murmur-router-failover".into())
            .spawn(move || {
                let cfgs = (&cfg, &rcfg);
                let done = run_switch(hops, snapshot, cfgs, ctx.as_ref(), &c2, &cause);
                if let Err(mpsc::SendError(done)) = tx.send(done) {
                    // The session is gone (cancel / commit cancelled).
                    if let Some(h) = done.started {
                        h.backend.cancel();
                    }
                }
            })
            .expect("spawn failover thread");
        a.switching = Some(Switch {
            rx,
            tail: Vec::new(),
            cancel,
            next,
            cause: e,
            lazy,
        });
    }

    /// Install a finished failover (`block`: wait for it).
    fn poll_switch(&self, a: &mut Active, block: bool) {
        let Some(sw) = a.switching.as_ref() else {
            return;
        };
        let done = if block {
            sw.rx.recv().ok()
        } else {
            match sw.rx.try_recv() {
                Ok(d) => Some(d),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        let sw = a.switching.take().unwrap();
        let Some(done) = done else {
            a.dead = Some(format!("server_unavailable: {}; failover failed", sw.cause));
            return;
        };
        self.install_switch(a, sw, done);
    }

    /// Wait for a failover, giving up when `cancelled` (false then).
    fn wait_switch(&self, a: &mut Active, cancelled: &AtomicBool) -> bool {
        while a.switching.is_some() {
            if cancelled.load(Ordering::SeqCst) {
                return false;
            }
            let sw = a.switching.as_ref().unwrap();
            match sw.rx.recv_timeout(Duration::from_millis(20)) {
                Ok(done) => {
                    let sw = a.switching.take().unwrap();
                    self.install_switch(a, sw, done);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let sw = a.switching.take().unwrap();
                    a.dead = Some(format!("server_unavailable: {}; failover failed", sw.cause));
                }
            }
        }
        true
    }

    fn install_switch(&self, a: &mut Active, sw: Switch, done: SwitchDone) {
        if let Some(n) = &done.load {
            a.diag.local_cold = true;
            a.diag.local_load_ms = Some(n.ms);
            a.diag.local_load_error = n.error.clone();
        }
        for (k, f, after) in &done.failures {
            self.note_failure(*k, *f, *after);
        }
        a.fallbacks = done.rest;
        let Some(hop) = done.started else {
            a.dead = done
                .dead
                .or_else(|| Some(format!("server_unavailable: {}", sw.cause)));
            a.buffer = None;
            return;
        };
        // S5 at replay time: the config may have changed while connecting.
        if !self.ident_allowed(&mut self.state.lk(), &hop.ident) {
            hop.backend.cancel();
            let cause =
                BackendError::new(Failure::CloudNotConfigured, "route turned off mid-session");
            return self.begin_switch(a, cause);
        }
        // Audio that arrived while the helper connected and replayed.
        let tail = sw.tail;
        let mut ok = true;
        for chunk in tail.chunks(murmur_protocol::RECOMMENDED_FRAME_SAMPLES * 10) {
            ok &= hop.backend.push_audio(chunk);
        }
        if let Some(ctx) = &a.last_ctx {
            hop.backend.set_context(ctx);
        }
        if hop.kind == EngineKind::Remote {
            let st = self.state.lk();
            a.route.server.get_or_insert_with(|| st.cfg.server.addr());
        }
        if hop.kind != EngineKind::Cloud {
            a.route.provider = None;
            a.route.model = None;
        } else if let Some(v) = &hop.ident.cloud {
            a.route.provider = Some(v.provider_id().into());
            a.route.model = Some(v.model());
        }
        a.route.engine = hop.kind.as_str().into();
        // Local never fails over: no buffer to keep (review C9).
        if hop.kind == EngineKind::Local || a.fallbacks.is_empty() {
            a.fallbacks.clear();
            a.buffer = None;
        }
        a.engine = Some(hop.backend);
        a.kind = hop.kind;
        a.ident = hop.ident;
        if !ok && a.kind != EngineKind::Local {
            let e = BackendError::new(Failure::Disconnected, "audio not accepted after failover");
            self.note_failure(a.kind, e.kind, e.retry_after_s);
            self.begin_switch(a, e);
        }
    }
}

/// The failover itself (helper thread): start the next usable hop, replay
/// the buffer into it (checking every push), set the last context.
/// `cfgs`: (the session config, what the server route gets, D36).
fn run_switch(
    mut hops: VecDeque<Hop>,
    buf: Vec<i16>,
    cfgs: (&SessionConfig, &SessionConfig),
    ctx: Option<&FieldContext>,
    cancel: &AtomicBool,
    e: &BackendError,
) -> SwitchDone {
    let mut failures = Vec::new();
    let mut load: Option<LoadNote> = None;
    let dead = |m: String, failures, hops, load| SwitchDone {
        started: None,
        rest: hops,
        failures,
        dead: Some(m),
        load,
    };
    while let Some(hop) = hops.pop_front() {
        if cancel.load(Ordering::SeqCst) {
            return dead("cancelled".into(), failures, hops, load);
        }
        if let Some(z) = hop.lazy.as_ref().filter(|z| !z.ready()) {
            // D24: load the on-device engine now (the audio waits in the buffer).
            let (r, note) = z.ensure();
            if note.is_some() {
                load = note;
            }
            if let Err(err) = r {
                if hops.is_empty() {
                    return dead(
                        format!("server_unavailable: {e}; phone model failed to load: {err}"),
                        failures,
                        hops,
                        load,
                    );
                }
                continue;
            }
            if cancel.load(Ordering::SeqCst) {
                return dead("cancelled".into(), failures, hops, load);
            }
        }
        if hop.kind == EngineKind::Local && !hop.backend.ready() {
            if hops.is_empty() {
                return dead(
                    format!("server_unavailable: {e}; local model not ready"),
                    failures,
                    hops,
                    load,
                );
            }
            continue;
        }
        let mut cfg = if hop.kind == EngineKind::Remote {
            cfgs.1.clone()
        } else {
            cfgs.0.clone()
        };
        cfg.ring_capacity_samples = cfg.ring_capacity_samples.max(buf.len() + REPLAY_HEADROOM);
        match hop.backend.start_session(&cfg) {
            Ok(_) => {}
            Err(le) if hop.kind == EngineKind::Local => {
                return dead(
                    format!("server_unavailable: {e}; local engine: {}", le.message),
                    failures,
                    hops,
                    load,
                );
            }
            Err(le) => {
                failures.push((hop.kind, le.kind, le.retry_after_s));
                continue;
            }
        }
        let mut replayed = true;
        for chunk in buf.chunks(murmur_protocol::RECOMMENDED_FRAME_SAMPLES * 10) {
            if !hop.backend.push_audio(chunk) && hop.kind != EngineKind::Local {
                replayed = false;
                break;
            }
        }
        if !replayed {
            hop.backend.cancel();
            failures.push((hop.kind, Failure::Disconnected, None));
            continue;
        }
        if let Some(ctx) = ctx {
            hop.backend.set_context(ctx);
        }
        if cancel.load(Ordering::SeqCst) {
            hop.backend.cancel();
            return dead("cancelled".into(), failures, hops, load);
        }
        return SwitchDone {
            started: Some(hop),
            rest: hops,
            failures,
            dead: None,
            load,
        };
    }
    dead(format!("server_unavailable: {e}"), failures, hops, load)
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
