//! Hybrid local/server dictation (D17): the shell's [`CoreApi`] served by
//! `murmur_router::Router` in every build (invariant I1).
//!
//! * [`LocalBackend`] wraps the existing [`MurmurCoreAdapter`] (its two-phase
//!   model/LLM load and "core of the open session" rule stay as they were)
//!   as the router's `Local` backend.
//! * The remote backend is `murmur_remote::factory()` in builds with the
//!   `remote` feature; client-only builds pass `None`, so they contain no
//!   network code (I3). Cargo features only decide which side is `Some`.
//! * [`RouterAdapter`] maps shell types onto murmur-core's (the same mapping
//!   as the local path, so a remote session sees the identical
//!   `SessionConfig`/`FieldContext`, I2), turns router errors into pill
//!   text, and remembers the last dictation's route for the Developer page
//!   and the optional S/L badge.
//! * Cloud STT (D18, feature `cloud`): `murmur_cloud::attach_with` adds the
//!   opt-in third-party route; it shares the local LLM cleaner (rebuilt via
//!   [`RouterAdapter::refresh_local`] after the two-phase load). Keys come
//!   from Credential Manager through `Router::set_cloud_key` only. Cloud
//!   results carry provider/model/cost into [`LastDictation`] and the `C`
//!   badge, and cloud failures get user-facing text (`crate::cloud`).

use crate::core_adapter::{
    from_core_result, to_core_context, to_core_session, ModelStatus, MurmurCoreAdapter, LOAD_WAIT,
};
use crate::core_api::{
    CommitResult, CommitStatus, CoreApi, FieldContext, LearnCandidate, SessionConfig,
};
use crate::dev_settings::{BuildCaps, DevSettings, NO_ENGINE_MSG};
use murmur_router::{
    Backend, BackendError, CloudCapabilities, CloudUsage, EngineKind, Failure, HealthReport,
    RemoteFactory, RouteStatus, Router, RouterConfig, RouterError, ServerConfig, SessionRoute,
    StartInfo,
};
use serde::Serialize;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use murmur_core::clock::now_unix_ms as now_ms;

// ------------------------------------------------------------------ local

/// The router's `Local` backend: the shell's model slot.
pub struct LocalBackend {
    adapter: Arc<MurmurCoreAdapter>,
}

impl LocalBackend {
    pub fn new(adapter: Arc<MurmurCoreAdapter>) -> Arc<Self> {
        Arc::new(LocalBackend { adapter })
    }
}

impl Backend for LocalBackend {
    fn kind(&self) -> EngineKind {
        EngineKind::Local
    }

    fn ready(&self) -> bool {
        self.adapter.is_ready()
    }

    fn start_session(
        &self,
        cfg: &murmur_core::config::SessionConfig,
    ) -> Result<StartInfo, BackendError> {
        self.adapter
            .core_start(cfg.clone())
            .map(|_| StartInfo::default())
            .map_err(|m| BackendError::new(Failure::Error, m))
    }

    fn push_audio(&self, pcm: &[i16]) -> bool {
        self.adapter.core_push(pcm)
    }

    fn set_context(&self, ctx: &murmur_core::config::FieldContext) {
        self.adapter.core_set_context(ctx.clone())
    }

    fn partial(&self) -> Option<String> {
        self.adapter.core_partial()
    }

    fn commit(&self, _deadline: Instant) -> Result<murmur_core::CommitResult, BackendError> {
        self.adapter
            .core_commit()
            .ok_or_else(|| BackendError::new(Failure::Error, "no active session"))
    }

    fn cancel(&self) {
        CoreApi::cancel(&*self.adapter)
    }

    /// D36: the router's cleanup chain, kept by the model slot across
    /// reloads (without it the trait default dropped the server and cloud
    /// hops, and only this PC's LLM ever cleaned local dictations).
    fn install_cleanup(&self, plan: Option<murmur_router::CleanupPlan>) {
        self.adapter.set_cleanup_plan(plan)
    }

    /// The on-device LLM only (Command Mode, D36 `server_cleans`).
    fn llm_cleaner(&self) -> Option<Arc<dyn murmur_core::cleanup::Cleaner>> {
        self.adapter.cleaner()
    }

    fn probe(&self) -> HealthReport {
        let status = self.adapter.status();
        HealthReport {
            ok: status.is_ready(),
            engine: EngineKind::Local,
            message: status.problem(),
            postprocess_rev: Some(murmur_core::POSTPROCESS_REV.into()),
            postprocess_match: Some(true),
            checked_at_ms: now_ms(),
            ..HealthReport::default()
        }
    }
}

// ------------------------------------------------------------------ views

/// "Active engine (last dictation)" row: route + timings, in memory only.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LastDictation {
    /// False: its start failed, so no engine got any audio.
    pub started: bool,
    /// "local" | "remote" | "cloud"; `None` when no engine ran.
    pub engine: Option<String>,
    pub fallback: Option<String>,
    pub server: Option<String>,
    pub rtt_ms: Option<u32>,
    pub queue_ms: Option<u32>,
    pub server_core: Option<String>,
    pub asr_ms: u64,
    pub total_ms: u64,
    pub audio_ms: u64,
    pub dropped_samples: u64,
    /// D22: release → result on this PC (network included for a server
    /// result); the latency to show. `None` = not measured by the router.
    pub client_ms: Option<u32>,
    pub wait_ms: u64,
    pub segments: u64,
    pub pre_asr_ms: u64,
    pub status: CommitStatus,
    pub empty_reason: Option<String>,
    pub error: Option<String>,
    /// D27: what the LLM did ("AI cleaned", "AI not needed (already
    /// clean)" for `llm_skipped_clean`, …); `None` = LLM off.
    pub llm: Option<String>,
    pub at_ms: u64,
    /// D28: the LLM step's engine (`local` / `cloud` / `server`), model
    /// and cloud cost; `llm_row` = "AI cleaned · OpenRouter · <model> · $x".
    pub llm_engine: Option<String>,
    pub llm_model: Option<String>,
    pub llm_cost_usd: Option<f64>,
    pub llm_row: Option<String>,
    /// D30: `cloud` / `local` / `rules` when AI cleanup was tried, and why
    /// its answer was not used.
    pub cleanup_route: Option<String>,
    pub cloud_fallback: Option<String>,
    /// Cloud (D18): provider id and its label, model, billed audio, cost.
    pub provider: Option<String>,
    pub provider_label: Option<String>,
    pub model: Option<String>,
    pub billed_audio_ms: Option<u32>,
    pub cost_usd: Option<f64>,
    pub cost_estimated: bool,
    /// `cloud · <provider> · <model> · $cost` for a cloud result.
    pub row: Option<String>,
    /// User-facing cloud failure ("Cloud STT failed (key rejected); used
    /// this PC") when the cloud was meant to run but did not.
    pub notice: Option<String>,
}

impl LastDictation {
    fn of(r: &CommitResult, cfg: &RouterConfig) -> Self {
        let route = r.route.as_ref();
        let provider = route.and_then(|x| x.provider.clone());
        // D28: OpenRouter is the only cloud provider.
        let provider_label = provider
            .as_ref()
            .map(|_| crate::cloud::PROVIDER_NAME.to_string());
        let model = route.and_then(|x| x.model.clone());
        let cost_usd = route.and_then(|x| x.cost_usd).map(|c| c.0);
        let cost_estimated = route.and_then(|x| x.cost_estimated).unwrap_or(false);
        let is_cloud = route.is_some_and(|x| x.engine == "cloud");
        let row = is_cloud.then(|| {
            crate::cloud::engine_row(model.as_deref().unwrap_or(""), cost_usd, cost_estimated)
        });
        let llm =
            crate::core_api::llm_outcome_label(crate::core_api::llm_outcome(Some(r)).as_deref());
        let llm_engine = route
            .and_then(|x| x.llm_engine.clone())
            .or_else(|| r.llm.as_ref().and_then(|u| u.engine.clone()));
        let llm_model = route
            .and_then(|x| x.llm_model.clone())
            .or_else(|| r.llm.as_ref().and_then(|u| u.model.clone()));
        let llm_cost_usd = route
            .and_then(|x| x.llm_cost_usd)
            .or_else(|| r.llm.as_ref().and_then(|u| u.cost_usd))
            .map(|c| c.0);
        let llm_row = crate::cloud::llm_row(
            llm.as_deref(),
            llm_engine.as_deref(),
            llm_model.as_deref(),
            llm_cost_usd,
            r.llm.as_ref().is_some_and(|u| u.cost_estimated),
        );
        // D30: the route actually used when AI cleanup's answer was not.
        let cleanup_route = route.and_then(|x| x.cleanup_route.clone());
        let cloud_fallback = route.and_then(|x| x.cloud_fallback.clone());
        let llm_row = crate::cloud::with_cleanup_route(
            llm_row,
            cleanup_route.as_deref(),
            cloud_fallback.as_deref(),
        );
        LastDictation {
            started: true,
            llm_engine,
            llm_model,
            llm_cost_usd,
            llm_row,
            cleanup_route,
            cloud_fallback,
            provider,
            provider_label,
            model,
            billed_audio_ms: route.and_then(|x| x.billed_audio_ms),
            cost_usd,
            cost_estimated,
            row,
            notice: cloud_notice(r, cfg),
            engine: route.map(|x| x.engine.clone()),
            fallback: route.and_then(|x| x.fallback.clone()),
            server: route.and_then(|x| x.server.clone()),
            rtt_ms: route.and_then(|x| x.rtt_ms),
            queue_ms: route.and_then(|x| x.queue_ms),
            server_core: route.and_then(|x| x.server_core.clone()),
            asr_ms: r.timings.asr_ms,
            total_ms: r.timings.total_ms,
            audio_ms: r.timings.audio_ms,
            dropped_samples: r.timings.dropped_samples,
            client_ms: route.and_then(|x| x.client_ms),
            wait_ms: r.timings.wait_ms,
            segments: r.timings.segments,
            pre_asr_ms: r.timings.pre_asr_ms,
            status: r.status,
            empty_reason: r.empty_reason.clone(),
            error: r.error.clone(),
            llm,
            at_ms: now_ms(),
        }
    }

    /// Overlay badge: `S` / `L` / `C`, fallback = red dot. A cloud failure
    /// notice rides along (shown above the pill).
    pub fn badge(&self) -> Option<Badge> {
        let letter = match self.engine.as_deref()? {
            "remote" => "S",
            "cloud" => "C",
            _ => "L",
        };
        Some(Badge {
            letter,
            fallback: self.fallback.is_some(),
            title: self
                .provider_label
                .as_ref()
                .filter(|_| letter == "C")
                .map(|p| format!("Sent to {p}")),
            message: self.notice.clone(),
        })
    }

    /// The badge must show even without "show engine badge": every cloud
    /// dictation, and every cloud failure, is visible (C7). Not a start that
    /// failed: the pill says why, and "Sent to OpenRouter" would be untrue.
    pub fn always_badge(&self) -> bool {
        self.started && (self.engine.as_deref() == Some("cloud") || self.notice.is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Badge {
    pub letter: &'static str,
    pub fallback: bool,
    /// Tooltip ("Sent to OpenRouter").
    pub title: Option<String>,
    /// Cloud failure text for the bubble above the pill.
    pub message: Option<String>,
}

/// The failure code of a cloud attempt that did not produce the result.
fn cloud_failure_code(r: &CommitResult, cfg: &RouterConfig) -> Option<String> {
    let route = r.route.as_ref()?;
    let fb = route.fallback.clone()?;
    let cloud_only_code = matches!(
        fb.as_str(),
        "cloud_not_configured"
            | "budget_exceeded"
            | "quota_exceeded"
            | "provider_error"
            | "no_private_route"
    );
    // The cloud was the first route the toggles allow (a skipped cloud
    // route reports e.g. `auth_failed` like a server would).
    let cloud_was_first =
        cfg.order.iter().find(|r| cfg.route_allowed(**r)) == Some(&murmur_router::Route::Cloud);
    (route.engine != "cloud" && (cloud_only_code || cloud_was_first)).then_some(fb)
}

fn cloud_notice(r: &CommitResult, cfg: &RouterConfig) -> Option<String> {
    let code = cloud_failure_code(r, cfg)?;
    let used = (r.status != CommitStatus::Error)
        .then(|| r.route.as_ref().map(|x| x.engine.as_str()))
        .flatten();
    Some(crate::cloud::failure_message(&code, used))
}

/// `dev_route_status`: the router's view plus the shell's last dictation.
#[derive(Debug, Clone, Serialize)]
pub struct RouteView {
    /// A start that failed counts: its engine and `error`, never an older result.
    pub last: Option<LastDictation>,
    pub circuit: murmur_router::CircuitStatus,
    pub health: Option<HealthReport>,
    /// Cloud route circuit (builds with the cloud client only).
    pub cloud_circuit: Option<murmur_router::CircuitStatus>,
}

/// Result of the Developer page's "Test session" (1 s of silence).
#[derive(Debug, Clone, Serialize)]
pub struct SessionTest {
    pub status: CommitStatus,
    pub empty_reason: Option<String>,
    pub error: Option<String>,
    pub engine: Option<String>,
    pub fallback: Option<String>,
    pub total_ms: u64,
}

/// D75: can a dictation start now? The setup's "try it" step asks before
/// the user talks, so a step that cannot work says why instead of staying
/// silent.
/// Wire: `{"state":"ready","engine":"local"}` or
/// `{"state":"not_ready","message":"…"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Readiness {
    /// A dictation would start on `engine`.
    Ready { engine: EngineKind },
    /// Nothing can start; why, in plain words (the chosen engine's reason).
    NotReady { message: String },
}

// ------------------------------------------------------------------ config

/// Developer settings → `RouterConfig` (via the §1.2 JSON, which the
/// router fixtures pin), validated by the router itself.
pub fn router_config(dev: &DevSettings, caps: BuildCaps) -> Result<RouterConfig, String> {
    let json = dev.router_config_json(caps, &dev.token());
    let cfg: RouterConfig = serde_json::from_value(json).map_err(|e| e.to_string())?;
    cfg.validate().map_err(|e| e.to_string())?;
    Ok(cfg)
}

/// Same, for the unsaved form (Test connection) with the token in clear.
pub fn server_config(dev: &DevSettings, token: &str) -> Result<ServerConfig, String> {
    let json = dev.router_config_json(BuildCaps::current(), token);
    let cfg: RouterConfig = serde_json::from_value(json).map_err(|e| e.to_string())?;
    cfg.validate().map_err(|e| e.to_string())?;
    Ok(cfg.server)
}

/// The remote side of this build: `None` without the `remote` feature.
pub fn remote_factory() -> Option<RemoteFactory> {
    #[cfg(feature = "remote")]
    {
        Some(murmur_remote::factory(&crate::server_admin::client_name()))
    }
    #[cfg(not(feature = "remote"))]
    {
        None
    }
}

// ------------------------------------------------------------------ adapter

type RouteListener = Box<dyn Fn(&LastDictation) + Send + Sync>;

pub struct RouterAdapter {
    router: Router,
    local: Option<Arc<MurmurCoreAdapter>>,
    /// The model an on-demand load would use (D24), for readiness.
    on_demand: Mutex<Option<crate::core_adapter::ModelSpec>>,
    last: Mutex<Option<LastDictation>>,
    listener: Mutex<Option<RouteListener>>,
    /// D141: Read aloud's own server probe and the voices last seen.
    voices: Mutex<VoiceCache>,
    /// Itself, for that probe's thread.
    me: std::sync::Weak<RouterAdapter>,
    /// D177: the functions explicitly off ([`Self::set_off`]); the router
    /// would fall back to the old lists for them, so they are refused here.
    off: Mutex<std::collections::BTreeSet<murmur_router::Function>>,
}

/// D141: when Read aloud last probed the server for its voices, and the
/// voices the server (at that address) last offered.
#[derive(Default)]
struct VoiceCache {
    probed: Option<Instant>,
    known: Option<(String, murmur_router::ServerVoices)>,
}

/// D141: Read aloud probes the server for its voices at most this often...
const VOICE_PROBE_EVERY: Duration = Duration::from_secs(30);
/// ...and waits this long for the answer before reading with this PC's voice.
const VOICE_PROBE_WAIT: Duration = Duration::from_secs(1);

impl RouterAdapter {
    /// `local`: the model slot when this build has an on-device engine
    /// (its models may still be loading). `remote`: [`remote_factory`].
    pub fn new(
        cfg: RouterConfig,
        local: Option<Arc<MurmurCoreAdapter>>,
        remote: Option<RemoteFactory>,
    ) -> Arc<Self> {
        Self::sharing_usage(cfg, local, remote, None)
    }

    /// [`RouterAdapter::new`] whose cloud use counts in `usage` (another
    /// router's `cloud_usage_handle`): one monthly budget for both.
    pub fn sharing_usage(
        cfg: RouterConfig,
        local: Option<Arc<MurmurCoreAdapter>>,
        remote: Option<RemoteFactory>,
        usage: Option<Arc<Mutex<murmur_router::CloudUsage>>>,
    ) -> Arc<Self> {
        let backend = local
            .clone()
            .map(|a| LocalBackend::new(a) as Arc<dyn Backend>);
        let engines = local_engines();
        let router = match usage {
            Some(u) => Router::with_cloud_usage(cfg, backend, remote, u),
            None => Router::new(cfg, backend, remote),
        }
        .with_local_capability(local.is_some())
        .with_local_info(
            if local.is_some() { engines } else { Vec::new() },
            local.is_some(),
        );
        // D18: the cloud route, sharing the local LLM cleaner (looked up per
        // backend build; `refresh_local` drops the cached backend).
        #[cfg(feature = "cloud")]
        let router = {
            let slot = local.clone();
            murmur_cloud::attach_with(router, move || slot.as_ref().and_then(|a| a.cleaner()))
        };
        Arc::new_cyclic(|me| RouterAdapter {
            router,
            local,
            on_demand: Mutex::new(None),
            last: Mutex::new(None),
            listener: Mutex::new(None),
            voices: Mutex::new(VoiceCache::default()),
            me: me.clone(),
            off: Mutex::default(),
        })
    }

    pub fn router(&self) -> &Router {
        &self.router
    }

    pub fn local(&self) -> Option<&Arc<MurmurCoreAdapter>> {
        self.local.as_ref()
    }

    /// D24 never-fail fallback: with `keep_local_warm` off the model slot is
    /// never loaded at startup, so a server that can't be reached used to
    /// fail the dictation ("local model not ready"). With `Some(spec)` the
    /// router loads it on demand (on its failover thread, while the audio is
    /// buffered) and replays the audio into it. `None` = no on-demand load
    /// (the slot is warm, or the client route is off). Re-call on every
    /// prefs save.
    pub fn set_on_demand(&self, spec: Option<crate::core_adapter::ModelSpec>) {
        self.set_on_demand_with(spec, None);
    }

    /// [`RouterAdapter::set_on_demand`] plus the per-language model (D33
    /// Hebrew route). It loads before the loader returns: a background load
    /// let the fallback chunk decode Hebrew on the default model (D144).
    pub fn set_on_demand_with(
        &self,
        spec: Option<crate::core_adapter::ModelSpec>,
        lang: Option<crate::core_adapter::LanguageSpec>,
    ) {
        *self.on_demand.lock().unwrap() = spec.clone();
        let (Some(adapter), Some(spec)) = (self.local.clone(), spec) else {
            self.router.set_local_loader(None);
            return;
        };
        self.router.set_local_loader(Some(Arc::new(move || {
            if !adapter.is_ready() {
                let st = adapter.load_now(&spec);
                if !st.is_ready() {
                    return Err(st
                        .problem()
                        .unwrap_or_else(|| "speech model failed to load".into()));
                }
                if lang.is_some() && adapter.language_spec() != lang {
                    // Logged: otherwise the fallback silently decodes on the default model.
                    match adapter.load_language_now(lang.clone()) {
                        Some(crate::core_adapter::ModelStatus::Ready { .. }) => {
                            if !adapter.has_language_id() {
                                eprintln!("[model] on-demand load: no language ID; auto-detect stays on the default model");
                            }
                        }
                        st => eprintln!("[model] on-demand load: language model not ready ({st:?}); its language decodes on the default model"),
                    }
                }
            }
            Ok(LocalBackend::new(adapter.clone()) as Arc<dyn Backend>)
        })));
    }

    /// D24: open the server connection ahead of a dictation (blocking up to
    /// the connect timeout; call off the UI / hook thread).
    pub fn prewarm(&self) -> bool {
        self.router.prewarm()
    }

    /// The local models (or LLM cleaner) changed: hand the router its local
    /// backend again, which also rebuilds the cloud backend with the
    /// current cleaner (changelog "What W needs").
    pub fn refresh_local(&self) {
        self.router.set_local(
            self.local
                .clone()
                .map(|a| LocalBackend::new(a) as Arc<dyn Backend>),
        );
    }

    pub fn cloud_capabilities(&self) -> CloudCapabilities {
        self.router.cloud_capabilities()
    }

    pub fn cloud_usage(&self) -> CloudUsage {
        self.router.cloud_usage()
    }

    /// Hand the OpenRouter key (Credential Manager
    /// `murmur/cloud/openrouter`, bound to openrouter.ai) to the router,
    /// or forget it. A key stored for another host is deleted, not sent.
    /// The optional custom cleanup server key (D52, `murmur/cloud/custom`)
    /// goes to the router under its own id, with the server it was saved for
    /// (D228): it never stands in for the OpenRouter key, nor the reverse.
    /// Startup and after every key change.
    pub fn load_cloud_keys(&self, store: &dyn crate::credentials::CredentialStore) {
        let key = crate::credentials::openrouter_key(store);
        self.router.set_cloud_key(
            crate::credentials::OPENROUTER,
            key.map(murmur_router::SecretString::new),
        );
        let (custom, saved_for) = crate::credentials::custom_key_and_address(store).unzip();
        self.router.set_custom_key(
            custom.map(murmur_router::SecretString::new),
            saved_for.flatten().as_deref(),
        );
    }

    /// D141: probe a server with an address and a token for Read aloud's
    /// voices (at most every [`VOICE_PROBE_EVERY`]), waiting up to
    /// [`VOICE_PROBE_WAIT`]; a slower answer serves the next reading.
    fn probe_for_voices(&self) {
        let server = self.router.config().server;
        if !server.is_configured() || server.token.is_empty() {
            return;
        }
        {
            let mut c = self.voices.lock().unwrap();
            if c.probed.is_some_and(|t| t.elapsed() < VOICE_PROBE_EVERY) {
                return;
            }
            c.probed = Some(Instant::now());
        }
        let Some(me) = self.me.upgrade() else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("murmur-voices".into())
            .spawn(move || {
                me.router.probe_server();
                let _ = tx.send(());
            });
        if spawned.is_ok() {
            let _ = rx.recv_timeout(VOICE_PROBE_WAIT);
        }
    }

    /// Called after every commit and failed start (overlay badge, Settings' engine pages).
    pub fn on_route(&self, f: impl Fn(&LastDictation) + Send + Sync + 'static) {
        *self.listener.lock().unwrap() = Some(Box::new(f));
    }

    /// What this router can serve (the engines it was built with).
    pub fn caps(&self) -> BuildCaps {
        let c = self.router.capabilities();
        BuildCaps {
            local: c.local,
            remote: c.remote,
            cloud: self.router.cloud_capabilities().cloud,
        }
    }

    /// Settings → router; applies from the next `start_session` (§5).
    pub fn apply(&self, dev: &DevSettings) -> Result<(), String> {
        self.router.update_config(router_config(dev, self.caps())?);
        self.set_off(dev);
        Ok(())
    }

    /// D177: takes `dev`'s functions that are off.
    pub fn set_off(&self, dev: &DevSettings) {
        *self.off.lock().unwrap() = dev
            .functions
            .0
            .iter()
            .filter(|(_, e)| **e == murmur_core::engines::Engine::Off)
            .map(|(f, _)| *f)
            .collect();
    }

    /// The sentence for a function that is off; `None` when it isn't.
    fn off(&self, f: murmur_router::Function) -> Option<String> {
        let name = match f {
            murmur_router::Function::Commands => "Commands & plugins",
            _ => f.title(),
        };
        self.off
            .lock()
            .unwrap()
            .contains(&f)
            .then(|| format!("{name} is off: choose an engine for it under Settings → Functions"))
    }

    /// Record the last dictation and tell the listener.
    fn note_last(&self, last: LastDictation) {
        *self.last.lock().unwrap() = Some(last.clone());
        if let Some(f) = self.listener.lock().unwrap().as_ref() {
            f(&last);
        }
    }

    /// No commit follows a start that failed: record why here, with the
    /// engine that refused it.
    fn start_failed(&self, why: String, route: Option<murmur_router::RouteInfo>) -> String {
        let mut r = CommitResult::failed(why.clone());
        r.route = route;
        self.note_last(LastDictation {
            started: false,
            ..LastDictation::of(&r, &self.router.config())
        });
        why
    }

    pub fn last(&self) -> Option<LastDictation> {
        self.last.lock().unwrap().clone()
    }

    pub fn route_view(&self) -> RouteView {
        let RouteStatus {
            circuit,
            health,
            cloud_circuit,
            ..
        } = self.router.route_status();
        RouteView {
            last: self.last(),
            circuit,
            health,
            cloud_circuit,
        }
    }

    /// "Test connection": a test of the saved server is also the newest thing
    /// known about it, for every page; one of unsaved values changes nothing.
    pub fn test_server(&self, server: &ServerConfig) -> HealthReport {
        if self.router.config().server == *server {
            self.router.probe_server()
        } else {
            self.router.probe_config(server)
        }
    }

    /// 1 s of silence through the full router path with the saved toggles;
    /// a healthy setup answers EMPTY `no_speech` (§5 "Test session").
    pub fn test_session(&self, cfg: SessionConfig) -> SessionTest {
        let r = match CoreApi::start_session(self, cfg) {
            Ok(()) => {
                for _ in 0..10 {
                    CoreApi::push_audio(self, &[0i16; 1600]);
                }
                CoreApi::commit(self)
            }
            Err(e) => CommitResult::failed(e),
        };
        let route = r.route.as_ref();
        SessionTest {
            status: r.status,
            empty_reason: r.empty_reason.clone(),
            error: r.error.clone(),
            engine: route.map(|x| x.engine.clone()),
            fallback: route.and_then(|x| x.fallback.clone()),
            total_ms: r.timings.total_ms,
        }
    }

    /// D75: would a dictation start now, and if not why? Walks
    /// [`Router::route_checks`] (the order, toggles and circuit breakers a
    /// start uses). The first engine that would start wins; a model still
    /// loading counts (a start waits for it). Blocking: a server a start
    /// would try is probed (connect timeout) with `Router::probe_server`,
    /// which, like a failed start, records the result in the server's
    /// circuit breaker and "Server info" health. No session is opened and
    /// no audio is sent. When nothing would start, the message is the
    /// reason of the first route in the order, the engine the user chose.
    pub fn readiness(&self) -> Readiness {
        let mut first_reason: Option<String> = None;
        for check in self.router.route_checks() {
            let reason = match check.kind {
                // A cold slot reports whether the on-demand model's file is
                // there (the same mapping as `get_model_status`).
                EngineKind::Local => match self
                    .local
                    .as_ref()
                    .map(|l| l.reported_status(self.on_demand.lock().unwrap().as_ref()))
                {
                    // A start waits for a load, and a cold slot whose file is
                    // there (Idle) is loaded on demand (D24).
                    Some(ModelStatus::Ready { .. } | ModelStatus::Loading { .. }) => None,
                    Some(ModelStatus::Idle { .. }) if self.on_demand.lock().unwrap().is_some() => {
                        None
                    }
                    // Cold, and nothing would load it.
                    Some(ModelStatus::Idle { .. }) => Some(
                        "The speech model on this PC isn't loaded. \
                         Check it in Settings → Functions → Speech to text."
                            .into(),
                    ),
                    Some(ModelStatus::Missing { path, .. }) => Some(format!(
                        "There's no speech model on this PC yet (nothing at {path}). \
                         Go back to the speech model step and download or choose one."
                    )),
                    Some(ModelStatus::Failed { message, .. }) => Some(format!(
                        "The speech model on this PC didn't load: {}.",
                        message.trim_end().trim_end_matches('.')
                    )),
                    None => Some("This build has no speech engine on this PC.".into()),
                },
                EngineKind::Remote => self.server_reason(check.skip),
                _ => check
                    .skip
                    .map(|e| format!("{}.", crate::cloud::failure_message(e.kind.as_str(), None))),
            };
            match reason {
                None => return Readiness::Ready { engine: check.kind },
                Some(r) => {
                    first_reason.get_or_insert(r);
                }
            }
        }
        Readiness::NotReady {
            message: first_reason.unwrap_or_else(|| NO_ENGINE_MSG.into()),
        }
    }

    /// [`RouterAdapter::readiness`] for the server route: `None` = it answers.
    fn server_reason(&self, skip: Option<BackendError>) -> Option<String> {
        let addr = self.router.config().server.addr();
        let detail = match skip {
            Some(e) if e.kind == Failure::ServerNotConfigured => {
                return Some(
                    "There's no server address yet. Type the Murmur server's address in the \
                     \"where speech runs\" step."
                        .into(),
                )
            }
            // D112: locked out after wrong keys; reachable, so say that.
            Some(e) if e.kind == Failure::Throttled => return Some(e.message),
            Some(e) => format!("{}: {}", e.kind.as_str(), e.message),
            None => {
                let h = self.router.probe_server();
                if h.ok {
                    return None;
                }
                if h.error.as_deref() == Some(Failure::Throttled.as_str()) {
                    return Some(murmur_router::throttled_text(h.retry_after_s));
                }
                h.message.or(h.error).unwrap_or_default()
            }
        };
        Some(format!(
            "Murmur server at {addr} can't be reached ({detail}). Check that it's running \
             and that this PC can reach it."
        ))
    }

    /// Will this session start on the local engine (so a model load in
    /// progress is worth waiting for)? The first route a start would try;
    /// the local one counts even while its model loads.
    fn local_first(&self) -> bool {
        self.router
            .route_checks()
            .into_iter()
            .find(|c| c.kind == EngineKind::Local || c.skip.is_none())
            .is_some_and(|c| c.kind == EngineKind::Local)
    }

    /// Only the cloud route is allowed (start errors then name the cloud).
    fn cloud_only(&self, cfg: &RouterConfig) -> bool {
        let caps = self.router.capabilities();
        self.router.cloud_capabilities().cloud
            && cfg.allow_cloud
            && cfg.order.contains(&murmur_router::Route::Cloud)
            && !(caps.remote
                && cfg.allow_server
                && cfg.order.contains(&murmur_router::Route::Server))
            && !(caps.local
                && cfg.allow_client
                && cfg.order.contains(&murmur_router::Route::Client))
    }

    /// Why the cloud route cannot start (budget, else setup).
    fn cloud_skip_reason(&self, cfg: &RouterConfig) -> &'static str {
        let spent = self.router.cloud_usage().budget_cost();
        if cfg.cloud.monthly_budget_usd.is_some_and(|b| spent >= b.0) {
            "budget_exceeded"
        } else {
            "cloud_not_configured"
        }
    }

    fn start_error(&self, e: RouterError) -> String {
        let cfg = self.router.config();
        match e {
            RouterError::NoEngineEnabled if self.cloud_only(&cfg) => {
                crate::cloud::failure_message(self.cloud_skip_reason(&cfg), None)
            }
            RouterError::NoEngineEnabled => NO_ENGINE_MSG.into(),
            RouterError::LocalNotReady => self
                .local
                .as_ref()
                .and_then(|l| l.status().problem())
                .unwrap_or_else(|| "Speech model is not loaded".into()),
            RouterError::ServerNotConfigured => {
                "Server unreachable (no server address set under Settings → Engines → Murmur server)"
                    .into()
            }
            // D171: the router's sentence naming speech to text's engine.
            RouterError::ServerUnavailable(why) => why,
            RouterError::BadConfig(m) => format!("Murmur server settings are invalid: {m}"),
            // D112: the sentence itself ("Too many wrong keys … Try again in N s.").
            RouterError::Throttled { message, .. } => message,
        }
    }
}

/// ASR engines compiled into this build (Capabilities row).
fn local_engines() -> Vec<String> {
    let mut v = Vec::new();
    if cfg!(feature = "whisper") {
        v.push("whisper".to_string());
    }
    if cfg!(feature = "parakeet") {
        v.push("parakeet".to_string());
    }
    v
}

impl CoreApi for RouterAdapter {
    fn start_session(&self, cfg: SessionConfig) -> Result<(), String> {
        self.start_session_info(cfg).map(|_| ())
    }

    fn start_session_info(&self, cfg: SessionConfig) -> Result<Option<SessionRoute>, String> {
        // D177: off never falls back to the route switches.
        if let Some(why) = self.off(murmur_router::Function::Speech) {
            return Err(self.start_failed(why, None));
        }
        // Keep the old "dictation during model load waits a moment" rule
        // when the local engine is the one that will run.
        if let Some(l) = &self.local {
            if self.local_first() {
                let _ = l.wait_ready(LOAD_WAIT);
            }
        }
        self.router
            .start_session_info(to_core_session(&cfg))
            .map(|info| info.route)
            .map_err(|e| self.start_failed(self.start_error(e), self.router.failed_route()))
    }

    fn push_audio(&self, pcm: &[i16]) {
        self.router.push_audio(pcm);
    }

    fn set_context(&self, ctx: FieldContext) {
        self.router.set_context(to_core_context(&ctx));
    }

    fn partial(&self) -> Option<String> {
        self.router.partial().filter(|p| !p.trim().is_empty())
    }

    fn describe_route(&self, r: &SessionRoute) -> crate::core_api::LiveRouteLabel {
        crate::core_api::live_route_label(r, &|_| {
            Some((
                crate::cloud::PROVIDER_NAME.to_string(),
                crate::cloud::PROVIDER_HOST.to_string(),
            ))
        })
    }

    fn poll(&self) -> crate::core_api::Poll {
        let p = self.router.poll();
        crate::core_api::Poll {
            partial: p.partial.clone().filter(|s| !s.trim().is_empty()),
            endpoint_reached: p.endpoint_reached,
            route: p.route,
        }
    }

    fn commit(&self) -> CommitResult {
        let mut r = from_core_result(self.router.commit());
        // Esc / timeout during the commit (C4): dropped, not a failure.
        if r.status == CommitStatus::Error && r.error.as_deref() == Some(crate::core_api::CANCELLED)
        {
            return r;
        }
        let cfg = self.router.config();
        // Server-only failure: say so in the pill (§5 "Errors in normal UI").
        if r.status == CommitStatus::Error {
            // A session that never started reports the start error again;
            // give it the same pill text as `start_session` would.
            let detail = r.error.clone().unwrap_or_default();
            let cloud_failed = cloud_failure_code(&r, &cfg).or_else(|| {
                r.route
                    .as_ref()
                    .filter(|x| x.engine == "cloud")
                    .and_then(|x| x.fallback.clone())
            });
            if let Some(why) = detail.strip_prefix("server_unavailable: ") {
                // D171: the router's sentence naming speech to text's engine.
                r.error = Some(why.to_string());
            } else if let Some(code) = cloud_failed.filter(|_| self.cloud_only(&cfg)) {
                r.error = Some(crate::cloud::failure_message(&code, None));
            } else if detail.starts_with("no_engine_enabled") {
                r.error = Some(if self.cloud_only(&cfg) {
                    crate::cloud::failure_message(self.cloud_skip_reason(&cfg), None)
                } else {
                    NO_ENGINE_MSG.into()
                });
            } else if detail.starts_with("local_not_ready") {
                r.error = Some(self.start_error(RouterError::LocalNotReady));
            } else if r.route.as_ref().and_then(|x| x.fallback.as_deref())
                == Some(Failure::Throttled.as_str())
            {
                // D112: the start's sentence (the router's error), not
                // "Server unreachable"; rebuilt with the wait left if empty.
                if detail.is_empty() {
                    let left = self.router.route_status().circuit.retry_in_ms;
                    r.error = Some(murmur_router::throttled_text(
                        left.map(|ms| ms.div_ceil(1000)),
                    ));
                }
            } else if let Some(fb) = r.route.as_ref().and_then(|x| x.fallback.clone()) {
                let detail = r.error.clone().unwrap_or_default();
                r.error = Some(if detail.is_empty() {
                    format!("{SERVER_UNREACHABLE} ({fb})")
                } else {
                    format!("{SERVER_UNREACHABLE} ({fb}): {detail}")
                });
            }
        }
        if r.route.is_some() || r.error.as_deref() != Some("no active session") {
            self.note_last(LastDictation::of(&r, &cfg));
        }
        r
    }

    fn cancel(&self) {
        self.router.cancel();
    }

    fn learn_edit(&self, pasted: &str, edited: &str) -> Vec<LearnCandidate> {
        self.router
            .learn_edit(pasted, edited)
            .into_iter()
            .map(|c| LearnCandidate {
                word: c.corrected,
                heard: c.original,
                replacement: None,
            })
            .collect()
    }

    fn server_speech_model(&self, language: Option<&str>) -> Option<String> {
        self.router.server_speech_model(language)
    }

    /// D141: only the [`crate::tts::curated`] ones. None known (the
    /// server was unreachable at start-up, or its switch is off): probe it,
    /// briefly; an unreachable server keeps the voices it last offered.
    fn server_voices(&self) -> murmur_router::ServerVoices {
        let mut v = self.router.server_tts_voices();
        if v.names.is_empty() {
            self.probe_for_voices();
            v = self.router.server_tts_voices();
        }
        let addr = self.router.config().server.addr();
        let mut c = self.voices.lock().unwrap();
        if !v.names.is_empty() {
            c.known = Some((addr, v.clone()));
        } else if let Some((_, known)) = c.known.as_ref().filter(|(a, _)| *a == addr) {
            // shortcut: also kept when the server dropped its voice model;
            // its reading then fails over to this PC's voice (D137).
            v = known.clone();
        }
        v.names = crate::tts::curated(&v.names);
        v
    }

    /// D137: murmur-server's voice, on the stream's address, TLS and key.
    #[cfg(feature = "remote")]
    fn server_speech_audio(
        &self,
        text: &str,
        voice: &str,
        lang: &str,
        speed: f32,
    ) -> Option<Result<Vec<u8>, String>> {
        let server = self.router.config().server;
        if !server.is_configured() {
            return None;
        }
        let client =
            murmur_remote::admin::AdminClient::new(server, &crate::server_admin::client_name());
        Some(
            client
                .speech(text, voice, lang, speed)
                .map_err(|e| crate::server_admin::error_text(&e)),
        )
    }

    /// Only the own AI server (D121 key binding, `Router::own_server_speech`):
    /// never OpenRouter; murmur-server is `server_speech_audio`.
    #[cfg(feature = "cloud")]
    fn read_aloud_audio(
        &self,
        text: &str,
        model: &str,
        voice: &str,
        speed: f32,
    ) -> Option<Result<Vec<u8>, String>> {
        let (base, key) = self.router.own_server_speech()?;
        Some(
            murmur_cloud::custom::speech(&base, key.as_ref(), model, voice, text, speed)
                .map_err(|e| murmur_cloud::custom::describe(&e)),
        )
    }

    /// Command Mode on its route ([`Self::command_cleaner_for`]). The server
    /// route never runs commands.
    fn command(
        &self,
        instruction: &str,
        selected: Option<&str>,
        timeout: std::time::Duration,
    ) -> Result<murmur_core::command::CommandOutput, String> {
        let cleaner = self.command_cleaner_for(instruction)?;
        murmur_core::command::run(cleaner, instruction, selected, timeout)
            .map_err(|e| crate::openrouter::windows_destination_names(e.to_string()))
    }

    /// A selected-text plugin's rewrite (D189) on the same route as Command Mode (consent, budget,
    /// the cloud then this PC); a selection keeps the surrounding-text
    /// gate, a dictation's transcript doesn't need it.
    fn transform(
        &self,
        instruction: &str,
        text: &str,
        source: murmur_core::transform::Source,
        timeout: std::time::Duration,
    ) -> Result<String, String> {
        let cleaner = self.command_cleaner_for(text)?;
        murmur_core::transform::run_transform(cleaner, instruction, text, source, timeout)
            .map_err(|e| crate::openrouter::windows_destination_names(e.to_string()))
    }

    /// Voice actions' AI step on Command Mode's route: a dictation, so
    /// no surrounding-text gate; the server never runs it.
    fn interpret(
        &self,
        instruction: &str,
        fields: &[murmur_core::actions::Field],
        text: &str,
        timeout: std::time::Duration,
        abort: &Arc<AtomicBool>,
    ) -> Result<serde_json::Map<String, serde_json::Value>, murmur_core::actions::InterpretError>
    {
        use murmur_core::actions::InterpretError;
        let cleaner = self
            .command_cleaner_for(text)
            .map_err(InterpretError::Unavailable)?;
        let today = crate::core_api::today();
        murmur_core::actions::run_interpret_until(
            cleaner,
            instruction,
            fields,
            today,
            text,
            timeout,
            abort,
        )
    }

    /// D90: on the AI cleanup route (this PC's LLM, the server, OpenRouter
    /// under the cleanup consent, each hop's own checks), reordered so the
    /// server and the cloud are tried before this PC's small model.
    fn translate(
        &self,
        req: &murmur_core::translate::Request,
        timeout: std::time::Duration,
    ) -> Result<murmur_core::translate::Translation, murmur_core::translate::TranslateError> {
        if let Some(why) = self.off(murmur_router::Function::Translate) {
            return Err(murmur_core::translate::TranslateError::Backend(why));
        }
        let base = self.local.as_ref().and_then(|a| a.cleaner());
        // D171: translation's own engine (an explicit one, else D90's order).
        let cleaner = self
            .router
            .function_cleaner(murmur_router::Function::Translate, base);
        if cleaner.is_none() && self.local_llm_loading() && !req.text.trim().is_empty() {
            return Err(murmur_core::translate::TranslateError::Backend(
                LLM_LOADING_MSG.into(),
            ));
        }
        crate::core_api::translate_on(cleaner, req, timeout)
    }
}

impl RouterAdapter {
    /// Command Mode's and plugins' cleaner: the engine Settings chose
    /// (D126), by default the dictation cleanup route (this PC's LLM and/or
    /// the cloud when cloud cleanup is allowed; the router's gate re-checks
    /// consent and budget per call). A chosen engine that can't run is a
    /// bar message, never another engine.
    fn command_cleaner_for(
        &self,
        input: &str,
    ) -> Result<Option<Arc<dyn murmur_core::cleanup::Cleaner>>, String> {
        if let Some(why) = self.off(murmur_router::Function::Commands) {
            return Err(why);
        }
        let base = self.local.as_ref().and_then(|a| a.cleaner());
        let loading = self.local_llm_loading();
        if let Some(why) = self
            .router
            .command_unavailable(base.is_some() || loading, "this PC")
        {
            return Err(crate::openrouter::windows_destination_names(why));
        }
        let cleaner = self.router.command_cleaner(base);
        if cleaner.is_none() && loading && !input.trim().is_empty() {
            return Err(LLM_LOADING_MSG.into());
        }
        Ok(cleaner)
    }

    /// This PC's LLM is still loading (the app just started).
    pub fn local_llm_loading(&self) -> bool {
        self.local.as_ref().is_some_and(|a| {
            matches!(
                a.llm_status(),
                crate::core_adapter::LlmStatus::Loading { .. }
            )
        })
    }

    /// D53: what a meeting summary runs on: the user's whole AI cleanup
    /// order (this PC's LLM when loaded, the server, OpenRouter under the
    /// cleanup consent), as for a dictation's cleanup. While this PC's LLM
    /// is still loading (the app just started) it waits up to `wait` so
    /// the model is not skipped. `None` = no AI engine is on.
    pub fn summary_cleaner(
        &self,
        wait: std::time::Duration,
    ) -> Option<Arc<dyn murmur_core::cleanup::Cleaner>> {
        if self.off(murmur_router::Function::Summaries).is_some() {
            return None;
        }
        let t0 = Instant::now();
        while t0.elapsed() < wait && self.local_llm_loading() {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let base = self.local.as_ref().and_then(|a| a.cleaner());
        self.router
            .function_cleaner(murmur_router::Function::Summaries, base)
    }
}

/// Command Mode pill while the on-device LLM is still loading.
pub const LLM_LOADING_MSG: &str = "AI model is still loading, try again in a moment";

/// How the error of a dictation the Murmur server didn't finish begins.
pub const SERVER_UNREACHABLE: &str = "Server unreachable";

/// D90: the translate pill's notice after a dictation was typed as said
/// because this PC's LLM was still loading (`translate` refuses with
/// [`LLM_LOADING_MSG`]).
pub const TRANSLATE_LOADING_NOTICE: &str = "AI still loading. Typed as said.";

/// D90: what the translate pill says for `e`: the core's
/// `TranslateError::notice`, or [`TRANSLATE_LOADING_NOTICE`] for this
/// shell's own "still loading" refusal.
pub fn translate_notice(e: &murmur_core::translate::TranslateError) -> String {
    match e {
        murmur_core::translate::TranslateError::Backend(m) if m == LLM_LOADING_MSG => {
            TRANSLATE_LOADING_NOTICE.into()
        }
        e => e.notice(),
    }
}

// ------------------------------------------------------------------ meetings

/// The on-device side of a meeting engine (D45).
#[derive(Debug, Clone)]
pub struct MeetingLocal {
    pub spec: crate::core_adapter::ModelSpec,
    pub lang: Option<crate::core_adapter::LanguageSpec>,
    /// Load it before the first chunk (the client route is primary or kept
    /// warm); otherwise it loads on demand when the server fails (D24).
    pub warm: bool,
}

/// How a meeting job's engine is built from the saved settings (D47).
#[derive(Debug, Clone)]
pub struct MeetingPlan {
    /// The meeting order as a router config ([`DevSettings::for_meetings`]).
    pub cfg: RouterConfig,
    /// Meetings may use this PC: the job gets its own on-device slot.
    pub local: bool,
    /// This PC is the first route meetings try: load its model before the
    /// first chunk. Otherwise it loads on demand, only when it is the
    /// meeting's engine after all (D173: an earlier one not set up; a
    /// server-routed meeting loads no second model, D45).
    pub warm: bool,
}

/// D47: the meeting engine's plan from the saved settings: the meeting
/// order (not dictation's). Err when no route is on for meetings.
pub fn meeting_plan(dev: &DevSettings, caps: BuildCaps) -> Result<MeetingPlan, String> {
    use murmur_core::engines::Function;
    // D177: an explicit engine is the meeting's only route (the router
    // fails naming it when this build can't run it).
    if crate::functions::is_off(dev, Function::Meetings) {
        return Err(crate::dev_settings::NO_MEETING_ROUTE_MSG.into());
    }
    let usable = match dev.functions.get(Function::Meetings) {
        Some(e) => crate::functions::route_of(e).into_iter().collect(),
        None => dev.meeting_routes_usable(caps),
    };
    if usable.is_empty() {
        return Err(crate::dev_settings::NO_MEETING_ROUTE_MSG.into());
    }
    // D173: the meeting router's speech is Meetings, named in its failures.
    let mut cfg = router_config(&dev.for_meetings(), caps)?;
    cfg.meetings = true;
    // D215: this setting would win over the page's pick and over a redo;
    // `meetings::default_language` follows it instead.
    cfg.cloud.openrouter.stt.language.clear();
    Ok(MeetingPlan {
        cfg,
        local: usable.contains(&crate::dev_settings::Route::Client),
        warm: usable[0] == crate::dev_settings::Route::Client,
    })
}

/// What a meeting transcription runs on (D45): **its own** router and
/// on-device slot, built for one job and dropped after it. The dictation
/// router holds one session at a time, so a meeting chunk on it would
/// cancel a dictation and vice versa; with its own engine both run.
pub struct MeetingEngine {
    adapter: Arc<RouterAdapter>,
    save: Option<Box<dyn Fn() + Send + Sync>>,
}

/// The dictation router's monthly cloud counter (`cloud_usage_handle`) and
/// how to save it, for a job router that must count against the same budget.
pub type SharedUsage = (
    Arc<Mutex<murmur_router::CloudUsage>>,
    Box<dyn Fn() + Send + Sync>,
);

impl MeetingEngine {
    /// `cfg` = the meeting route order ([`meeting_plan`]), `local` = the
    /// on-device model when this build has one, `remote` =
    /// [`remote_factory`], `keys` = where the OpenRouter key is, `usage` =
    /// dictation's counter: a chunk's cloud spend is checked against, added
    /// to and saved with the same monthly total.
    pub fn new(
        cfg: RouterConfig,
        local: Option<MeetingLocal>,
        remote: Option<RemoteFactory>,
        keys: Option<&dyn crate::credentials::CredentialStore>,
        usage: Option<SharedUsage>,
    ) -> Arc<MeetingEngine> {
        let slot = local.as_ref().map(|_| MurmurCoreAdapter::new());
        let (usage, save) = usage.unzip();
        let adapter = RouterAdapter::sharing_usage(cfg, slot.clone(), remote, usage);
        if let Some(k) = keys {
            adapter.load_cloud_keys(k);
        }
        if let (Some(core), Some(l)) = (&slot, local) {
            if l.warm {
                core.load_now(&l.spec);
                core.load_language_now(l.lang.clone());
                adapter.refresh_local();
            }
            adapter.set_on_demand_with(Some(l.spec), l.lang);
        }
        Arc::new(MeetingEngine { adapter, save })
    }

    pub fn adapter(&self) -> &Arc<RouterAdapter> {
        &self.adapter
    }
}

impl murmur_router::meeting::ChunkTranscriber for MeetingEngine {
    fn transcribe_chunk(
        &self,
        pcm: &[i16],
        cfg: &murmur_core::config::SessionConfig,
    ) -> murmur_core::CommitResult {
        let r = self.adapter.router().transcribe_chunk(pcm, cfg);
        let cloud = r
            .route
            .as_ref()
            .is_some_and(|x| x.engine == "cloud" || x.llm_engine.as_deref() == Some("cloud"));
        if let (true, Some(save)) = (cloud, &self.save) {
            save();
        }
        r
    }

    fn abort(&self) {
        self.adapter.router().cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_adapter::ModelSpec;
    use crate::dev_settings::{Route, ServerSettings};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    const BOTH: BuildCaps = BuildCaps {
        local: true,
        remote: true,
        cloud: true,
    };

    /// A "server": a real MurmurCore with MockAsr behind `kind() == Remote`,
    /// that can be switched off. Counts connections (factory calls that
    /// reached `start_session`) and received samples.
    struct FakeServer {
        core: murmur_core::MurmurCore,
        up: AtomicBool,
        starts: AtomicUsize,
        samples: AtomicU64,
        /// D112: locked out for this many seconds (every connect is refused).
        locked_s: Mutex<Option<u64>>,
        /// Connects tried while locked out.
        locked_tries: AtomicUsize,
    }

    impl FakeServer {
        fn new(text: &str) -> Arc<Self> {
            let core = murmur_core::MurmurCore::load_models(&murmur_core::config::ModelConfig {
                asr_backend: murmur_core::config::AsrBackend::Mock { text: text.into() },
                ..Default::default()
            })
            .unwrap();
            Arc::new(FakeServer {
                core,
                up: AtomicBool::new(true),
                starts: AtomicUsize::new(0),
                samples: AtomicU64::new(0),
                locked_s: Mutex::new(None),
                locked_tries: AtomicUsize::new(0),
            })
        }
    }

    struct FakeRemote(Arc<FakeServer>);

    impl Backend for FakeRemote {
        fn kind(&self) -> EngineKind {
            EngineKind::Remote
        }
        fn ready(&self) -> bool {
            self.0.up.load(Ordering::SeqCst)
        }
        fn start_session(
            &self,
            cfg: &murmur_core::config::SessionConfig,
        ) -> Result<StartInfo, BackendError> {
            if let Some(n) = *self.0.locked_s.lock().unwrap() {
                self.0.locked_tries.fetch_add(1, Ordering::SeqCst);
                return Err(BackendError::throttled(Some(n)));
            }
            if !self.0.up.load(Ordering::SeqCst) {
                return Err(BackendError::new(Failure::ConnectFailed, "refused"));
            }
            self.0.starts.fetch_add(1, Ordering::SeqCst);
            Backend::start_session(&self.0.core, cfg)
        }
        fn push_audio(&self, pcm: &[i16]) -> bool {
            self.0.samples.fetch_add(pcm.len() as u64, Ordering::SeqCst);
            Backend::push_audio(&self.0.core, pcm)
        }
        fn set_context(&self, ctx: &murmur_core::config::FieldContext) {
            Backend::set_context(&self.0.core, ctx)
        }
        fn partial(&self) -> Option<String> {
            Backend::partial(&self.0.core)
        }
        fn commit(&self, d: Instant) -> Result<murmur_core::CommitResult, BackendError> {
            if !self.0.up.load(Ordering::SeqCst) {
                return Err(BackendError::new(Failure::Disconnected, "gone"));
            }
            Backend::commit(&self.0.core, d)
        }
        fn cancel(&self) {
            Backend::cancel(&self.0.core)
        }
        fn probe(&self) -> HealthReport {
            if let Some(n) = *self.0.locked_s.lock().unwrap() {
                self.0.locked_tries.fetch_add(1, Ordering::SeqCst);
                return HealthReport::failed(EngineKind::Remote, &BackendError::throttled(Some(n)));
            }
            if !self.0.up.load(Ordering::SeqCst) {
                // Like a real probe of a stopped server: a failure kind the
                // router's circuit breaker records.
                return HealthReport::failed(
                    EngineKind::Remote,
                    &BackendError::new(Failure::ConnectFailed, "connection refused"),
                );
            }
            HealthReport {
                ok: true,
                engine: EngineKind::Remote,
                models: murmur_protocol::ServerModels {
                    voices: ["F1", "F2", "F3", "F4", "F5", "M1", "M2", "M3", "M4", "M5"]
                        .map(String::from)
                        .to_vec(),
                    ..Default::default()
                },
                ..HealthReport::default()
            }
        }
    }

    struct Rig {
        router: Arc<RouterAdapter>,
        server: Arc<FakeServer>,
        factory_calls: Arc<AtomicUsize>,
    }

    fn dev(server: bool, client: bool) -> DevSettings {
        let mut d = DevSettings {
            allow_server: server,
            allow_client: client,
            server: ServerSettings {
                host: "100.64.0.10".into(),
                ..ServerSettings::default()
            },
            ..DevSettings::for_build(BOTH)
        };
        // D36: server cleanup is its own switch (a configured server with
        // it on is reached for text even when it does not transcribe);
        // "server off" here means not used at all.
        d.set_cleanup_on(murmur_router::CleanupRoute::Server, server);
        d
    }

    fn rig(d: &DevSettings) -> Rig {
        let local = MurmurCoreAdapter::new();
        assert!(local
            .load_now(&ModelSpec::Mock {
                text: "from this pc".into()
            })
            .is_ready());
        let server = FakeServer::new("from the server");
        let calls = Arc::new(AtomicUsize::new(0));
        let (s2, c2) = (server.clone(), calls.clone());
        let factory: RemoteFactory = Box::new(move |_cfg: &ServerConfig| {
            c2.fetch_add(1, Ordering::SeqCst);
            Arc::new(FakeRemote(s2.clone())) as Arc<dyn Backend>
        });
        let router =
            RouterAdapter::new(router_config(d, BOTH).unwrap(), Some(local), Some(factory));
        Rig {
            router,
            server,
            factory_calls: calls,
        }
    }

    fn session() -> SessionConfig {
        SessionConfig {
            max_samples: 16_000 * 60,
            ..SessionConfig::default()
        }
    }

    fn dictate(r: &RouterAdapter) -> Result<CommitResult, String> {
        r.start_session(session())?;
        for _ in 0..10 {
            r.push_audio(&[3000; 1600]);
        }
        Ok(r.commit())
    }

    /// Settings and setup's try step go by this event.
    #[test]
    fn a_start_the_server_refuses_reaches_the_route_listener() {
        let Rig { router, server, .. } = rig(&dev(true, false));
        assert!(router.router().probe_server().ok);
        dictate(&router).unwrap();
        assert!(router.route_view().last.is_some());
        server.up.store(false, Ordering::SeqCst);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (s, r) = (seen.clone(), Arc::downgrade(&router));
        router.on_route(move |last| {
            let v = r.upgrade().unwrap().route_view();
            assert_eq!(v.last.as_ref(), Some(last));
            s.lock()
                .unwrap()
                .push((v.health.map(|h| h.ok), last.clone()));
        });
        let why = router.start_session(session()).unwrap_err();
        // The server failed; the last dictation is this one, with its reason.
        let (ok, last) = seen.lock().unwrap()[0].clone();
        assert_eq!((ok, last.status), (Some(false), CommitStatus::Error));
        assert_eq!(last.engine.as_deref(), Some("remote"));
        assert_eq!(last.fallback.as_deref(), Some("connect_failed"));
        assert_eq!(last.error, Some(why));
        assert!(!last.always_badge());
        // Back again: the next dictation says so.
        server.up.store(true, Ordering::SeqCst);
        dictate(&router).unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!((seen[1].0, seen[1].1.error.as_deref()), (Some(true), None));
    }

    #[test]
    fn a_test_of_the_saved_server_is_its_newest_state() {
        let Rig { router, server, .. } = rig(&dev(true, false));
        let ok = || router.route_view().health.map(|h| h.ok);
        let saved = router.router().config().server;
        let mut other = saved.clone();
        other.host = "100.64.0.11".into();
        assert!(router.test_server(&other).ok);
        assert_eq!(ok(), None);
        server.up.store(false, Ordering::SeqCst);
        router.start_session(session()).unwrap_err();
        assert_eq!(ok(), Some(false));
        server.up.store(true, Ordering::SeqCst);
        assert!(router.test_server(&saved).ok);
        assert_eq!(ok(), Some(true));
        assert!(!router.route_view().circuit.open);
    }

    /// Echoes the command prompt's user message (proves the selection and
    /// instruction reached the LLM).
    struct EchoLlm;
    impl murmur_core::cleanup::Cleaner for EchoLlm {
        fn clean(
            &self,
            p: &murmur_core::cleanup::CleanPrompt,
            _deadline: Instant,
        ) -> Result<String, murmur_core::cleanup::CleanError> {
            // D90: a translation's transcript, upper-cased.
            if let Some(t) = p.user.split("TRANSCRIPT: \u{ab}").nth(1) {
                return Ok(t.trim_end_matches('\u{bb}').to_uppercase());
            }
            // Upper-case the selection (a transform's text) out of the
            // user message.
            let tag = if p.user.contains("<selected_text>") {
                "selected_text"
            } else {
                "text"
            };
            let sel = p
                .user
                .split(&format!("<{tag}>\n"))
                .nth(1)
                .and_then(|s| s.split(&format!("\n</{tag}>")).next())
                .unwrap_or_default();
            Ok(format!("Here's the result:\n\"{}\"", sel.to_uppercase()))
        }
    }

    fn command_rig(llm: bool) -> Arc<RouterAdapter> {
        use crate::core_adapter::LlmSpec;
        let local = MurmurCoreAdapter::with_llm_loader(Arc::new(|_s: &LlmSpec| {
            Ok(crate::core_adapter::LlmLoaded {
                cleaner: Arc::new(EchoLlm),
                plugin: "fake-plugin".into(),
                backend: None,
            })
        }));
        assert!(local
            .load_now(&ModelSpec::Mock { text: "x".into() })
            .is_ready());
        if llm {
            local.load_llm_now(Some(LlmSpec {
                model_path: "/m/qwen.gguf".into(),
                lib_path: None,
                threads: Some(1),
            }));
        }
        RouterAdapter::new(
            router_config(&dev(false, true), BOTH).unwrap(),
            Some(local),
            None,
        )
    }

    #[test]
    fn command_runs_on_the_local_llm_and_sanitises_the_answer() {
        let r = command_rig(true);
        let t = std::time::Duration::from_secs(5);
        assert_eq!(
            r.command("shout it", Some("hello there"), t),
            Ok(murmur_core::command::CommandOutput::Text(
                "HELLO THERE".into()
            ))
        );
    }

    #[test]
    fn transform_runs_on_the_local_llm_for_a_selection_and_a_dictation() {
        use murmur_core::transform::Source;
        let r = command_rig(true);
        let t = std::time::Duration::from_secs(5);
        for src in [Source::Selection, Source::Dictation] {
            assert_eq!(
                r.transform("shout it", "hello there", src, t).as_deref(),
                Ok("HELLO THERE")
            );
        }
        let e = command_rig(false)
            .transform("polish", "hey", Source::Selection, t)
            .unwrap_err();
        assert!(e.starts_with("Transforms need AI"), "{e}");
    }

    #[test]
    fn translate_runs_on_the_cleanup_route_with_this_pcs_llm() {
        let r = command_rig(true);
        let t = std::time::Duration::from_secs(5);
        let req = murmur_core::translate::Request {
            text: "hello there".into(),
            source: Some("en".into()),
            target: Some("fr".into()),
            ..Default::default()
        };
        let out = r.translate(&req, t).unwrap();
        // This PC's LLM answered: the shell flags the lower quality.
        assert_eq!(
            (out.text.as_str(), out.target.as_str(), out.on_device),
            ("HELLO THERE", "fr", true)
        );
        let e = command_rig(false).translate(&req, t).unwrap_err();
        assert_eq!(e, murmur_core::translate::TranslateError::NoLlm);
    }

    /// D177: a function that is off fails named, never on the old lists.
    #[test]
    fn a_function_that_is_off_never_runs() {
        use murmur_router::Function;
        let r = command_rig(true);
        let mut d = dev(false, true);
        for f in [Function::Translate, Function::Commands, Function::Summaries] {
            d.functions.0.insert(f, murmur_core::engines::Engine::Off);
        }
        r.set_off(&d);
        let t = std::time::Duration::from_secs(5);
        let req = murmur_core::translate::Request {
            text: "hello there".into(),
            ..Default::default()
        };
        assert_eq!(
            r.translate(&req, t).unwrap_err(),
            murmur_core::translate::TranslateError::Backend(
                "Translate is off: choose an engine for it under Settings → Functions".into()
            )
        );
        // Speech off: a dictation never starts (no route switch is read).
        d.functions
            .0
            .insert(Function::Speech, murmur_core::engines::Engine::Off);
        r.set_off(&d);
        let e = r.start_session(SessionConfig::default()).unwrap_err();
        assert_eq!(
            e,
            "Speech to text is off: choose an engine for it under Settings → Functions"
        );
        let e = r.command("shout it", Some("hi"), t).unwrap_err();
        assert!(e.starts_with("Commands & plugins is off"), "{e}");
        assert!(r.summary_cleaner(std::time::Duration::ZERO).is_none());
        // AI cleanup off: no engine in the order the router sees.
        d.functions
            .0
            .insert(Function::Cleanup, murmur_core::engines::Engine::Off);
        let cfg = router_config(&d, BOTH).unwrap();
        assert_eq!(cfg.engine_now(Function::Cleanup, true, true), None);
    }

    #[test]
    fn summaries_run_on_the_cleanup_order_with_this_pcs_llm() {
        let t = std::time::Duration::ZERO;
        let r = command_rig(true);
        let cl = r.summary_cleaner(t).expect("the local LLM is on");
        assert_eq!(murmur_core::cleanup::first_ready_engine(&cl), "local");
        // No LLM loaded and nothing else on: no engine.
        assert!(command_rig(false).summary_cleaner(t).is_none());
    }

    #[test]
    fn command_without_any_llm_is_a_clear_error() {
        let r = command_rig(false);
        let e = r
            .command(
                "make it formal",
                Some("hey"),
                std::time::Duration::from_secs(5),
            )
            .unwrap_err();
        assert_eq!(e, murmur_core::command::CommandError::NoLlm.to_string());
    }

    #[test]
    fn last_dictation_carries_the_d22_timings_and_client_ms() {
        let cfg = router_config(&dev(true, true), BOTH).unwrap();
        let mut r = CommitResult::text(CommitStatus::RawTranscript, "hi", false);
        r.timings.total_ms = 400;
        r.timings.wait_ms = 50;
        r.timings.segments = 4;
        r.timings.pre_asr_ms = 2100;
        r.route = Some(crate::core_api::RouteInfo {
            engine: "remote".into(),
            client_ms: Some(620),
            ..Default::default()
        });
        let l = LastDictation::of(&r, &cfg);
        assert_eq!(
            (l.client_ms, l.wait_ms, l.segments, l.pre_asr_ms),
            (Some(620), 50, 4, 2100)
        );
        let j = serde_json::to_value(&l).unwrap();
        assert_eq!(j["client_ms"], 620);
        r.route = None;
        assert_eq!(LastDictation::of(&r, &cfg).client_ms, None);
    }

    #[test]
    fn last_dictation_shows_llm_skipped_clean_as_a_normal_result() {
        let cfg = router_config(&dev(true, true), BOTH).unwrap();
        let mut r = CommitResult::text(CommitStatus::RawTranscript, "hi", false);
        assert_eq!(LastDictation::of(&r, &cfg).llm, None, "LLM off");
        r.fallback_reason = Some("llm_skipped_clean".into());
        assert_eq!(
            LastDictation::of(&r, &cfg).llm.as_deref(),
            Some("AI not needed (already clean)")
        );
        r.fallback_reason = Some("llm_timeout".into());
        assert_eq!(
            LastDictation::of(&r, &cfg).llm.as_deref(),
            Some("AI too slow, formatted text used")
        );
        r.fallback_reason = None;
        r.status = CommitStatus::Formatted;
        assert_eq!(
            LastDictation::of(&r, &cfg).llm.as_deref(),
            Some("AI cleaned")
        );
    }

    #[test]
    fn a_real_router_commit_reports_client_ms() {
        let d = dev(false, true);
        let rig = rig(&d);
        let out = dictate(&rig.router).unwrap();
        let ms = out.route.as_ref().and_then(|x| x.client_ms);
        assert!(ms.is_some(), "{:?}", out.route);
        assert_eq!(rig.router.last().unwrap().client_ms, ms);
    }

    /// D141: Read aloud's server voices (the curated ones) with the
    /// dictation switch off, from the health probe; dictation stays here.
    #[test]
    fn server_voices_without_the_dictation_switch() {
        let r = rig(&dev(false, true));
        assert!(r.router.server_voices().names.is_empty(), "not probed yet");
        assert!(r.router.router().probe_server().ok);
        assert_eq!(r.router.server_voices().names, ["F4", "F5", "M3", "M5"]);
        let out = dictate(&r.router).unwrap();
        assert_eq!(out.final_text.trim(), "from this pc", "{out:?}");
        assert_eq!(r.server.starts.load(Ordering::SeqCst), 0);
    }

    /// D141: no voices at start-up (server unreachable) heal at the next
    /// look, and a later failed probe keeps the voices last offered.
    #[test]
    fn read_aloud_probes_for_voices_and_keeps_the_last_ones() {
        let mut d = dev(false, true);
        d.token_dpapi = crate::secrets::protect("0123456789abcdef").unwrap();
        let r = rig(&d);
        r.server.up.store(false, Ordering::SeqCst);
        assert!(r.router.server_voices().names.is_empty(), "unreachable");
        r.server.up.store(true, Ordering::SeqCst);
        assert!(
            r.router.server_voices().names.is_empty(),
            "probed at most every 30 s"
        );
        r.router.voices.lock().unwrap().probed = None;
        let four = ["F4", "F5", "M3", "M5"];
        assert_eq!(r.router.server_voices().names, four, "healed");
        r.server.up.store(false, Ordering::SeqCst);
        assert!(!r.router.router().probe_server().ok);
        r.router.voices.lock().unwrap().probed = None;
        assert_eq!(r.router.server_voices().names, four, "kept");
        let out = dictate(&r.router).unwrap();
        assert_eq!(out.final_text.trim(), "from this pc", "{out:?}");
    }

    #[test]
    fn both_on_server_up_uses_the_server() {
        let r = rig(&dev(true, true));
        let out = dictate(&r.router).unwrap();
        assert_eq!(out.final_text.trim(), "from the server", "{out:?}");
        let route = out.route.unwrap();
        assert_eq!(route.engine, "remote");
        assert_eq!(route.fallback, None);
        let last = r.router.last().unwrap();
        assert_eq!(last.badge().unwrap().letter, "S");
        assert!(!last.badge().unwrap().fallback);
    }

    /// D24: this PC is speech to text's engine and its slot is cold
    /// (keep_local_warm off): the model is loaded on demand and the
    /// dictation still produces text; the server is never asked.
    #[test]
    fn a_cold_local_slot_loads_on_demand() {
        let mut d = dev(true, true);
        d.keep_local_warm = false;
        d.route_order = vec![Route::Client, Route::Server];
        let server = FakeServer::new("from the server");
        let s2 = server.clone();
        let factory: RemoteFactory = Box::new(move |_cfg: &ServerConfig| {
            Arc::new(FakeRemote(s2.clone())) as Arc<dyn Backend>
        });
        let local = MurmurCoreAdapter::new();
        assert!(!local.is_ready(), "cold: never loaded at startup");
        let r = RouterAdapter::new(
            router_config(&d, BOTH).unwrap(),
            Some(local.clone()),
            Some(factory),
        );
        assert!(dictate(&r).is_err(), "nothing would load it");
        r.set_on_demand(Some(ModelSpec::Mock {
            text: "loaded on demand".into(),
        }));
        let out = dictate(&r).unwrap();
        assert_eq!(out.final_text.trim(), "loaded on demand", "{out:?}");
        assert_eq!(out.route.unwrap().engine, "local");
        assert!(local.is_ready(), "stays loaded for the next dictation");
        assert_eq!(server.starts.load(Ordering::SeqCst), 0);
    }

    /// D228: a job copies the settings, then reads the key. The AI server and
    /// its key changed in between: the old server doesn't get the new key.
    #[test]
    fn a_job_on_old_settings_sends_no_key_saved_since() {
        use crate::credentials::{store_custom_key, CredentialStore, MemoryStore, CUSTOM};
        let (old_at, new_at) = ("https://old.example.lan", "https://new.example.lan");
        let mut d = dev(false, true);
        crate::openrouter::bind_custom_key(&mut d, old_at, 7).unwrap();
        let creds = MemoryStore::new();
        let lent = |url: &str| {
            let cfg = router_config(&d, BOTH).unwrap();
            let job = MeetingEngine::new(cfg, None, None, Some(&*creds), None);
            job.adapter()
                .router()
                .with_custom_cleanup_key(url, |k| k.is_some())
        };
        store_custom_key(&*creds, "sk-LEAKCHECK-new", new_at).unwrap();
        assert!(!lent(old_at));
        store_custom_key(&*creds, "sk-LEAKCHECK-old", old_at).unwrap();
        assert!(lent(old_at) && !lent(new_at));
        // Saved before keys had an address: it goes where the consent says.
        creds.set(CUSTOM, "sk-LEAKCHECK-old").unwrap();
        assert!(lent(old_at) && !lent(new_at));
    }

    /// D45: a meeting chunk runs on its own engine while a dictation is
    /// open on the dictation router; neither cancels the other.
    #[test]
    fn a_meeting_chunk_does_not_disturb_an_open_dictation() {
        use murmur_router::meeting::ChunkTranscriber;
        let d = dev(false, true);
        let rig = rig(&d);
        rig.router.start_session(session()).unwrap();
        rig.router.push_audio(&[3000; 16_000]);
        let meeting = MeetingEngine::new(
            router_config(&d, BOTH).unwrap(),
            Some(MeetingLocal {
                spec: ModelSpec::Mock {
                    text: "meeting words".into(),
                },
                lang: None,
                warm: true,
            }),
            None,
            None,
            None,
        );
        let cfg = murmur_core::config::SessionConfig {
            raw_mode: true,
            ..murmur_core::config::SessionConfig::default()
        };
        let chunk = meeting.transcribe_chunk(&[3000; 32_000], &cfg);
        assert_eq!(chunk.final_text.trim(), "meeting words", "{chunk:?}");
        rig.router.push_audio(&[3000; 16_000]);
        let out = rig.router.commit();
        assert_eq!(out.final_text.trim(), "from this pc", "{out:?}");
        assert!(!Arc::ptr_eq(
            meeting.adapter().local().unwrap(),
            rig.router.local().unwrap()
        ));
    }

    /// D47 + D171: a meeting on this PC whose model is cold loads the
    /// Hebrew model, so the chunk decodes Hebrew, not on the default
    /// (English) model.
    #[test]
    fn a_cold_meeting_chunk_waits_for_the_hebrew_model() {
        use murmur_router::meeting::ChunkTranscriber;
        let mut d = dev(false, true);
        d.keep_local_warm = false;
        let he = crate::core_adapter::LanguageSpec {
            language: crate::core_adapter::HEBREW.into(),
            model: murmur_core::config::LanguageModel {
                asr_backend: murmur_core::config::AsrBackend::Mock {
                    text: "שלום עולם".into(),
                },
                asr_path: "mock-he-slow".into(),
                ..murmur_core::config::LanguageModel::default()
            },
            lid_path: None,
        };
        let meeting = MeetingEngine::new(
            router_config(&d, BOTH).unwrap(),
            Some(MeetingLocal {
                spec: ModelSpec::Mock {
                    text: "english gibberish".into(),
                },
                lang: Some(he),
                warm: false,
            }),
            None,
            None,
            None,
        );
        let cfg = murmur_core::config::SessionConfig {
            raw_mode: true,
            languages: vec!["he".into()],
            ..murmur_core::config::SessionConfig::default()
        };
        let chunk = meeting.transcribe_chunk(&[3000; 32_000], &cfg);
        assert_eq!(chunk.final_text.trim(), "שלום עולם", "{chunk:?}");
    }

    /// Probe (D45): the extra memory of a meeting engine next to a loaded
    /// dictation model. Linux only (reads VmRSS). Run with
    /// `MURMUR_RSS_MODEL=<ggml .bin> cargo test --lib meeting_engine_rss --
    /// --ignored --nocapture`.
    #[test]
    #[ignore = "probe: needs a real model in MURMUR_RSS_MODEL"]
    fn meeting_engine_rss() {
        use murmur_router::meeting::ChunkTranscriber;
        let Ok(path) = std::env::var("MURMUR_RSS_MODEL") else {
            return;
        };
        let rss_mb = || {
            std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|s| {
                    let l = s.lines().find(|l| l.starts_with("VmRSS:"))?.to_string();
                    l.split_whitespace().nth(1)?.parse::<u64>().ok()
                })
                .unwrap_or(0)
                / 1024
        };
        let spec = ModelSpec::Whisper {
            path: path.into(),
            threads: None,
        };
        let base = rss_mb();
        let dictation = MurmurCoreAdapter::new();
        dictation.load_now(&spec);
        let one = rss_mb();
        let meeting = MeetingEngine::new(
            router_config(&dev(false, true), BOTH).unwrap(),
            Some(MeetingLocal {
                spec: spec.clone().background(),
                lang: None,
                warm: true,
            }),
            None,
            None,
            None,
        );
        let loaded = rss_mb();
        let pcm: Vec<i16> = (0..16_000 * 20)
            .map(|i| ((i as f32 * 0.07).sin() * 6000.0) as i16)
            .collect();
        let cfg = murmur_core::config::SessionConfig {
            raw_mode: true,
            max_samples: 16_000 * 60,
            ..murmur_core::config::SessionConfig::default()
        };
        let r = meeting.transcribe_chunk(&pcm, &cfg);
        let ran = rss_mb();
        eprintln!(
            "RSS MB: start {base}, dictation model {one} (+{}), meeting engine loaded {loaded} (+{}), after a 20 s chunk {ran} (+{}); status {:?}",
            one - base,
            loaded - one,
            ran - one,
            r.status
        );
        drop(meeting);
        eprintln!("RSS MB after the job's engine is dropped: {}", rss_mb());
    }

    #[test]
    fn a_cold_meeting_engine_loads_its_model_on_demand() {
        use murmur_router::meeting::ChunkTranscriber;
        let mut d = dev(false, true);
        d.keep_local_warm = false;
        let meeting = MeetingEngine::new(
            router_config(&d, BOTH).unwrap(),
            Some(MeetingLocal {
                spec: ModelSpec::Mock {
                    text: "local meeting".into(),
                },
                lang: None,
                warm: false,
            }),
            None,
            None,
            None,
        );
        assert!(!meeting.adapter().local().unwrap().is_ready());
        let cfg = murmur_core::config::SessionConfig::default();
        let r = meeting.transcribe_chunk(&[3000; 32_000], &cfg);
        assert_eq!(r.final_text.trim(), "local meeting", "{r:?}");
    }

    fn meeting_order(d: &mut DevSettings, order: &[(Route, bool)]) {
        let list: Vec<crate::dev_settings::MeetingRoute> = order
            .iter()
            .map(|(route, enabled)| crate::dev_settings::MeetingRoute {
                route: *route,
                enabled: *enabled,
            })
            .collect();
        d.set_meeting_order(&list).unwrap();
    }

    fn meeting_engine(plan: MeetingPlan, server: &Arc<FakeServer>) -> Arc<MeetingEngine> {
        let s2 = server.clone();
        let factory: RemoteFactory = Box::new(move |_cfg: &ServerConfig| {
            Arc::new(FakeRemote(s2.clone())) as Arc<dyn Backend>
        });
        MeetingEngine::new(
            plan.cfg,
            plan.local.then(|| MeetingLocal {
                spec: ModelSpec::Mock {
                    text: "local meeting".into(),
                },
                lang: None,
                warm: plan.warm,
            }),
            Some(factory),
            None,
            None,
        )
    }

    /// D47 + D171: server first for meetings, this PC second. The server
    /// answers while it is up and no second model loads; when it is
    /// unreachable the chunk fails naming it (this PC is not tried).
    #[test]
    fn a_meeting_runs_on_the_first_of_its_order() {
        use murmur_router::meeting::ChunkTranscriber;
        let mut d = dev(true, true);
        d.route_order = vec![Route::Client, Route::Server];
        meeting_order(&mut d, &[(Route::Server, true), (Route::Client, true)]);
        let plan = meeting_plan(&d, BOTH).unwrap();
        assert!(plan.local && !plan.warm, "{plan:?}");
        let cfg = murmur_core::config::SessionConfig {
            raw_mode: true,
            ..murmur_core::config::SessionConfig::default()
        };

        let up = FakeServer::new("from the server");
        let m = meeting_engine(plan.clone(), &up);
        let r = m.transcribe_chunk(&[3000; 32_000], &cfg);
        assert_eq!(r.final_text.trim(), "from the server", "{r:?}");
        assert!(
            !m.adapter().local().unwrap().is_ready(),
            "no second model while the server answers"
        );

        let down = FakeServer::new("from the server");
        down.up.store(false, Ordering::SeqCst);
        let m = meeting_engine(plan, &down);
        let r = m.transcribe_chunk(&[3000; 32_000], &cfg);
        assert_eq!(r.status, murmur_core::CommitStatus::Error, "{r:?}");
        assert!(r
            .error
            .unwrap()
            .contains("Meetings is set to the Murmur server"));
        assert!(!m.adapter().local().unwrap().is_ready());
    }

    /// D47: this PC first for meetings while dictation prefers the server:
    /// meetings never reach the server, dictation still does.
    #[test]
    fn meeting_order_does_not_change_dictation() {
        use murmur_router::meeting::ChunkTranscriber;
        let mut d = dev(true, true);
        meeting_order(&mut d, &[(Route::Client, true), (Route::Server, false)]);
        let plan = meeting_plan(&d, BOTH).unwrap();
        assert!(plan.local && plan.warm, "{plan:?}");
        let server = FakeServer::new("from the server");
        let m = meeting_engine(plan, &server);
        let r = m.transcribe_chunk(
            &[3000; 32_000],
            &murmur_core::config::SessionConfig::default(),
        );
        assert_eq!(r.final_text.trim(), "local meeting", "{r:?}");
        assert_eq!(
            server.starts.load(Ordering::SeqCst),
            0,
            "server is off for meetings"
        );
        let rig = rig(&d);
        let out = dictate(&rig.router).unwrap();
        assert_eq!(out.final_text.trim(), "from the server", "{out:?}");
    }

    /// D47: no route on for meetings = the job fails with a message
    /// instead of three failed chunks; a server-only meeting gets no slot.
    #[test]
    fn meeting_plan_needs_a_route() {
        let mut d = dev(true, true);
        meeting_order(&mut d, &[(Route::Server, false), (Route::Client, false)]);
        assert_eq!(
            meeting_plan(&d, BOTH).unwrap_err(),
            crate::dev_settings::NO_MEETING_ROUTE_MSG
        );
        meeting_order(&mut d, &[(Route::Server, true), (Route::Client, false)]);
        let plan = meeting_plan(&d, BOTH).unwrap();
        assert!(!plan.local && !plan.warm);
        // Unedited: dictation's order (server first, this PC on demand).
        let plan = meeting_plan(&dev(true, true), BOTH).unwrap();
        assert!(plan.local && !plan.warm);
    }

    /// D215: OpenRouter's own Language setting would win over the meeting's.
    #[test]
    fn a_meetings_router_has_no_language_of_its_own() {
        let mut d = dev(true, true);
        d.cloud.openrouter.stt.language = "he".into();
        let own = |c: RouterConfig| c.cloud.openrouter.stt.language;
        assert_eq!(own(router_config(&d, BOTH).unwrap()), "he");
        assert_eq!(own(meeting_plan(&d, BOTH).unwrap().cfg), "");
    }

    /// D177: Meetings chosen on the own AI server: its cloud speech, no
    /// slot on this PC, every other route ignored.
    #[test]
    fn meetings_on_the_own_ai_server() {
        use murmur_core::engines::{Engine, Function};
        let mut d = dev(true, true);
        meeting_order(&mut d, &[(Route::Server, false), (Route::Client, false)]);
        d.cloud.provider = murmur_router::CloudProvider::LiteLlm;
        let cc = &mut d.cloud.custom_cleanup;
        cc.base_url = "http://aibox:4000/v1".into();
        cc.model = "m".into();
        cc.stt_model = "s".into();
        cc.stt_consent_host = cc.host();
        cc.stt_consent_at_ms = 1;
        d.functions.0.insert(Function::Meetings, Engine::OwnAi);
        let plan = meeting_plan(&d, BOTH).unwrap();
        assert!(!plan.local && !plan.warm && plan.cfg.meetings);
        assert_eq!(
            plan.cfg.engine_now(Function::Meetings, true, true),
            Some(Engine::OwnAi)
        );
    }

    #[test]
    fn on_demand_load_failure_says_why() {
        let mut d = dev(false, true);
        d.keep_local_warm = false;
        let r = RouterAdapter::new(
            router_config(&d, BOTH).unwrap(),
            Some(MurmurCoreAdapter::new()),
            None,
        );
        r.set_on_demand(Some(ModelSpec::Whisper {
            path: "/nonexistent/ggml-base.bin".into(),
            threads: None,
        }));
        let out = dictate(&r).unwrap();
        assert_eq!(out.status, CommitStatus::Error);
        let e = out.error.unwrap();
        assert!(
            e.starts_with(
                "Speech to text is set to this device, which couldn't load its speech model"
            ),
            "{e}"
        );
    }

    /// D171: one engine. With the server down this PC does not take over;
    /// the dictation fails with a sentence naming the server.
    #[test]
    fn both_on_server_down_names_the_server() {
        let r = rig(&dev(true, true));
        r.server.up.store(false, Ordering::SeqCst);
        assert_eq!(
            dictate(&r.router).unwrap_err(),
            "Speech to text is set to the Murmur server, which can't be reached."
        );
    }

    #[test]
    fn server_dies_mid_session_names_the_server() {
        let r = rig(&dev(true, true));
        r.router.start_session(session()).unwrap();
        for _ in 0..5 {
            r.router.push_audio(&[3000; 1600]);
        }
        r.server.up.store(false, Ordering::SeqCst);
        for _ in 0..5 {
            r.router.push_audio(&[3000; 1600]);
        }
        let out = r.router.commit();
        assert_eq!(out.status, CommitStatus::Error, "{out:?}");
        assert_eq!(
            out.error.as_deref(),
            Some("Speech to text is set to the Murmur server, which can't be reached.")
        );
        assert_eq!(out.route.unwrap().engine, "remote");
    }

    #[test]
    fn a_cancelled_commit_is_returned_as_is() {
        let r = rig(&dev(true, true));
        CoreApi::start_session(&*r.router, session()).unwrap();
        CoreApi::push_audio(&*r.router, &[0i16; 1600]);
        let router = r.router.clone();
        let t = std::thread::spawn(move || CoreApi::commit(&*router));
        std::thread::sleep(std::time::Duration::from_millis(5));
        CoreApi::cancel(&*r.router);
        let res = t.join().unwrap();
        // Either the commit finished first, or it was cancelled, or (slow
        // runner: the commit thread had not started within 5 ms) the cancel
        // ended the session before commit ran. A cancel is never rewritten
        // into a "Server unreachable" pill.
        if res.status == CommitStatus::Error {
            let err = res.error.as_deref();
            assert!(
                err == Some(crate::core_api::CANCELLED) || err == Some("no active session"),
                "{res:?}"
            );
        }
    }

    #[test]
    fn server_only_down_is_a_clear_error() {
        let r = rig(&dev(true, false));
        r.server.up.store(false, Ordering::SeqCst);
        let err = match dictate(&r.router) {
            Err(e) => e,
            Ok(res) => res.error.unwrap_or_default(),
        };
        assert_eq!(
            err,
            "Speech to text is set to the Murmur server, which can't be reached."
        );
    }

    /// D112: a server lockout says so ("Too many wrong keys …"), not
    /// "Server unreachable", and the next dictation does not reconnect.
    #[test]
    fn server_only_lockout_says_so_and_waits() {
        let r = rig(&dev(true, false));
        *r.server.locked_s.lock().unwrap() = Some(90);
        let want = murmur_router::throttled_text(Some(90));
        assert_eq!(dictate(&r.router).unwrap_err(), want);
        assert_eq!(r.server.locked_tries.load(Ordering::SeqCst), 1);
        let err = dictate(&r.router).unwrap_err();
        assert!(err.starts_with("Too many wrong keys"), "{err}");
        assert!(!r.router.prewarm());
        assert_eq!(
            r.server.locked_tries.load(Ordering::SeqCst),
            1,
            "no reconnect inside the lockout"
        );
        let m = match r.router.readiness() {
            Readiness::NotReady { message } => message,
            other => panic!("{other:?}"),
        };
        assert!(m.starts_with("Too many wrong keys"), "{m}");
        // A commit after the failed start keeps the sentence and its wait.
        let res = r.router.commit();
        if let Some(e) = res.error.as_deref().filter(|e| *e != "no active session") {
            assert!(e.starts_with("Too many wrong keys"), "{e}");
            assert!(!e.contains("Try again later"), "{e}");
        }
    }

    /// D112 + D171: a lockout is the dictation's error even with this PC on.
    #[test]
    fn lockout_never_falls_back() {
        let r = rig(&dev(true, true));
        *r.server.locked_s.lock().unwrap() = Some(30);
        let e = dictate(&r.router).unwrap_err();
        assert!(e.starts_with("Too many wrong keys"), "{e}");
    }

    #[test]
    fn client_only_never_builds_a_remote() {
        let r = rig(&dev(false, true));
        let out = dictate(&r.router).unwrap();
        assert_eq!(out.final_text.trim(), "from this pc");
        assert_eq!(r.factory_calls.load(Ordering::SeqCst), 0);
        assert_eq!(r.server.starts.load(Ordering::SeqCst), 0);
    }

    /// D246: rewording one of these must not give History the vague sentence.
    #[test]
    fn a_failed_rows_reason_knows_these_start_errors() {
        let r = rig(&dev(true, false));
        let reason = |e| crate::fail_reason::of(&r.router.start_error(e));
        assert_eq!(
            reason(RouterError::ServerNotConfigured),
            "No server configured — set it up in Settings → Engines."
        );
        assert_eq!(
            reason(RouterError::BadConfig("bad port".into())),
            "The engine settings aren't valid."
        );
    }

    #[test]
    fn both_off_is_dictation_disabled() {
        let r = rig(&dev(false, false));
        assert_eq!(dictate(&r.router).unwrap_err(), NO_ENGINE_MSG);
        assert_eq!(r.factory_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn settings_apply_to_the_next_session_without_reload() {
        let r = rig(&dev(true, true));
        assert_eq!(dictate(&r.router).unwrap().route.unwrap().engine, "remote");
        let client_first = DevSettings {
            route_order: vec![Route::Client, Route::Server],
            ..dev(true, true)
        };
        r.router.apply(&client_first).unwrap();
        assert_eq!(dictate(&r.router).unwrap().route.unwrap().engine, "local");
        r.router.apply(&dev(false, false)).unwrap();
        assert!(dictate(&r.router).is_err());
        assert!(
            r.router.local().unwrap().status().is_ready(),
            "never reloaded"
        );
    }

    #[test]
    fn test_session_reports_no_speech_and_route() {
        let r = rig(&dev(true, true));
        let t = r.router.test_session(session());
        assert_eq!(t.status, CommitStatus::Empty, "{t:?}");
        assert_eq!(t.empty_reason.as_deref(), Some("no_speech"));
        assert_eq!(t.engine.as_deref(), Some("remote"));
    }

    #[test]
    fn learn_edit_runs_locally_with_the_last_dictionary() {
        let r = rig(&dev(true, true));
        let cands = r.router.learn_edit("I use cora note", "I use Korra Note");
        assert!(cands.iter().any(|c| c.word.contains("Korra")), "{cands:?}");
    }

    #[test]
    fn local_not_ready_message_names_the_model_problem() {
        let local = MurmurCoreAdapter::new();
        local.load_now(&ModelSpec::Whisper {
            path: "/nonexistent/ggml-base.bin".into(),
            threads: None,
        });
        let router = RouterAdapter::new(
            router_config(&dev(false, true), BOTH).unwrap(),
            Some(local),
            None,
        );
        let err = router.start_session(session()).unwrap_err();
        assert!(err.contains("not found"), "{err}");
    }

    fn not_ready(r: Readiness) -> String {
        match r {
            Readiness::NotReady { message } => message,
            other => panic!("expected not ready, got {other:?}"),
        }
    }

    /// D75 fixture: a fresh install with no speech model on this PC and no
    /// server address, dictation routes in `order`.
    fn nothing_set_up(order: Vec<Route>) -> Arc<RouterAdapter> {
        let local = MurmurCoreAdapter::new();
        local.load_now(&ModelSpec::Whisper {
            path: "/nonexistent/ggml-base.bin".into(),
            threads: None,
        });
        let mut d = dev(true, true);
        d.server.host = String::new();
        d.route_order = order;
        let factory: RemoteFactory = Box::new(|_cfg: &ServerConfig| -> Arc<dyn Backend> {
            unreachable!("no host, no connection")
        });
        RouterAdapter::new(router_config(&d, BOTH).unwrap(), Some(local), Some(factory))
    }

    /// D75 + D171: "Murmur server" first but with no address isn't set up,
    /// so this PC is speech to text's engine and its missing model is the
    /// reason.
    #[test]
    fn readiness_skips_a_server_without_an_address() {
        let m = not_ready(nothing_set_up(vec![Route::Server, Route::Client]).readiness());
        assert!(m.contains("no speech model on this PC"), "{m}");
        assert!(!m.contains("server"), "{m}");
    }

    /// D75: "On this PC" chosen (first), no model: the model reason only.
    #[test]
    fn readiness_names_the_missing_model_when_this_pc_was_chosen() {
        let m = not_ready(nothing_set_up(vec![Route::Client, Route::Server]).readiness());
        assert!(m.contains("no speech model on this PC"), "{m}");
        assert!(!m.contains("server"), "{m}");
    }

    /// D24 cold slot as speech to text's engine: ready only when the
    /// on-demand model's file is there (it used to count as ready even with
    /// no file, so setup's last step said "ready" with no model).
    #[test]
    fn readiness_with_a_cold_slot_checks_the_on_demand_file() {
        let mut d = dev(false, true);
        d.keep_local_warm = false;
        let r = RouterAdapter::new(
            router_config(&d, BOTH).unwrap(),
            Some(MurmurCoreAdapter::new()),
            None,
        );
        // Nothing would load it.
        assert!(!matches!(r.readiness(), Readiness::Ready { .. }));
        r.set_on_demand(Some(ModelSpec::Whisper {
            path: "/nonexistent/ggml-base.bin".into(),
            threads: None,
        }));
        // Was Ready before (the raw Idle slot counted).
        let m = not_ready(r.readiness());
        assert!(m.contains("no speech model on this PC"), "{m}");
        r.set_on_demand(Some(ModelSpec::Mock { text: "x".into() }));
        assert_eq!(
            r.readiness(),
            Readiness::Ready {
                engine: EngineKind::Local
            }
        );
    }

    #[test]
    fn readiness_with_the_server_up_names_the_server() {
        let r = rig(&dev(true, true));
        assert_eq!(
            r.router.readiness(),
            Readiness::Ready {
                engine: EngineKind::Remote
            }
        );
    }

    /// D171: server down with a model on this PC: a dictation fails, so
    /// not ready, and the message names the server.
    #[test]
    fn readiness_server_down_is_not_ready_even_with_this_pc_on() {
        let r = rig(&dev(true, true));
        r.server.up.store(false, Ordering::SeqCst);
        let m = not_ready(r.router.readiness());
        assert!(m.contains("can't be reached"), "{m}");
    }

    #[test]
    fn readiness_server_only_and_down_says_it_cannot_be_reached() {
        let r = rig(&dev(true, false));
        r.server.up.store(false, Ordering::SeqCst);
        let m = not_ready(r.router.readiness());
        assert!(m.contains("can't be reached"), "{m}");
        assert!(m.contains("100.64.0.10"), "{m}");
    }

    #[test]
    fn readiness_with_every_engine_off_is_the_no_engine_message() {
        let r = rig(&dev(false, false));
        assert_eq!(not_ready(r.router.readiness()), NO_ENGINE_MSG);
    }

    /// The router fixtures are the spec for the settings → config mapping.
    #[test]
    fn dev_settings_map_to_the_router_fixtures() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/murmur-router/fixtures");
        let fixture = |name: &str| -> serde_json::Value {
            let t = std::fs::read_to_string(dir.join(name)).unwrap();
            serde_json::from_str(&t).unwrap()
        };
        // D36: the shell always sends the whole cleanup order, which the
        // pre-D36 fixtures leave out (= the same behaviour): compared
        // without it here, checked in tests/cleanup_order.rs.
        let fixture_cfg = fixture;
        let fixture = |name: &str| -> serde_json::Value {
            let mut j = fixture_cfg(name);
            assert!(j.get("cleanup_order").is_none(), "{name}");
            j.as_object_mut().unwrap().remove("cleanup_off");
            // D138: the shell sends no health TTL; the router's default is the fixed 30 s.
            let server = j["server"].as_object_mut().unwrap();
            assert_eq!(server.remove("health_ttl_s"), Some(30.into()), "{name}");
            j
        };
        let without_cleanup = |mut j: serde_json::Value| -> serde_json::Value {
            let o = j.as_object_mut().unwrap();
            assert_eq!(
                o.remove("cleanup_order").unwrap().as_array().unwrap().len(),
                3
            );
            o.remove("cleanup_off");
            j
        };
        let def = DevSettings::for_build(BOTH);
        assert_eq!(
            without_cleanup(def.router_config_json(BOTH, "")),
            fixture("router_config_default.json")
        );
        let hybrid = DevSettings {
            server: ServerSettings {
                host: "100.64.0.10".into(),
                ..ServerSettings::default()
            },
            ..def.clone()
        };
        assert_eq!(
            without_cleanup(hybrid.router_config_json(BOTH, "dev-token-0123456789abcdef")),
            fixture("router_config_hybrid.json")
        );
        let local_caps = BuildCaps {
            local: true,
            remote: false,
            cloud: false,
        };
        let local_only = DevSettings {
            route_order: vec![Route::Client, Route::Server],
            ..DevSettings::for_build(local_caps)
        };
        assert_eq!(
            without_cleanup(local_only.router_config_json(local_caps, "")),
            fixture("router_config_local_only.json")
        );
        let remote_caps = BuildCaps {
            local: false,
            remote: true,
            cloud: false,
        };
        let remote_only = DevSettings {
            keep_local_warm: false,
            server: ServerSettings {
                host: "wss://murmur.example.com".into(),
                port: 443,
                tls_pin_sha256: "3f2a9c0b7e4d1f6a8b5c2e9d0a7f4b1c6e3d8a5f2b9c0e7d4a1f6b3c8e5d2a9f"
                    .into(),
                connect_timeout_ms: 1500,
                ..ServerSettings::default()
            },
            ..DevSettings::for_build(remote_caps)
        };
        assert_eq!(
            without_cleanup(
                remote_only.router_config_json(remote_caps, "dev-token-0123456789abcdef")
            ),
            fixture("router_config_remote_only.json")
        );
        // ...and every one of them is a valid RouterConfig.
        for f in [
            "router_config_default.json",
            "router_config_hybrid.json",
            "router_config_local_only.json",
            "router_config_remote_only.json",
            "router_config_cloud.json",
        ] {
            let c: RouterConfig = serde_json::from_value(fixture_cfg(f)).unwrap();
            c.validate().unwrap();
        }
    }

    /// Shell host validation and the router's agree on the §5 table; any
    /// address passes with TLS off (D111).
    #[test]
    fn host_rules_agree_with_the_router() {
        for h in [
            "100.64.0.10",
            "fd7a:115c:a1e0::1",
            "box.tailnet.ts.net",
            "mybox",
            "example.com",
            "203.0.113.5",
            "2001:db8::1",
        ] {
            let mut d = dev(true, true);
            d.server.host = crate::dev_settings::normalize_host(h).unwrap();
            assert!(router_config(&d, BOTH).is_ok(), "{h}");
        }
    }

    /// D76: setup's "Where should your voice become text?" saves through
    /// `dev_set` → `server_config`, which validates the whole config. The
    /// kept prefs.json had Custom cleanup picked with an address and no
    /// model (saved by a build that allows it); that is "not configured",
    /// and a real bad model id is a sentence, not
    /// `bad_config: invalid custom cleanup model id …`.
    #[test]
    fn custom_cleanup_without_model_does_not_block_setup() {
        let mut d: DevSettings = serde_json::from_value(serde_json::json!({
            "allow_server": true, "allow_client": true, "route_order": ["server", "client"],
            "cloud": {"schema": 2, "cleanup_provider": "custom",
                      "custom_cleanup": {"base_url": "http://cleanup.example.lan:4000/v1", "model": "",
                                         "timeout_ms": 4000, "connect_timeout_ms": 1500,
                                         "consent_host": "", "consent_at_ms": 0}}
        }))
        .unwrap();
        // The engine step's save (This PC first).
        d.route_order = vec![Route::Client, Route::Server];
        assert_eq!(server_config(&d, "").err(), None);
        assert!(router_config(&d, BOTH).is_ok());
        d.cloud.custom_cleanup.model = "two words".into();
        let e = router_config(&d, BOTH).unwrap_err();
        assert!(e.starts_with("The AI cleanup server's model name"), "{e}");
        assert!(!e.contains("bad_config"), "{e}");
    }
}
