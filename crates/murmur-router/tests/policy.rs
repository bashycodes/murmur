//! Routing policy (§1.3) with fake backends: no network, no models.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use murmur_core::dictionary::{DictEntry, Dictionary};
use murmur_router::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum StartMode {
    Ok,
    Queued,
    Fail(Failure),
    /// D112: the server locked this address out for this many seconds.
    Throttled(u64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum CommitMode {
    Ok,
    OkError,
    Fail(Failure),
}

struct Fake {
    kind: EngineKind,
    ready: AtomicBool,
    start: Mutex<StartMode>,
    commit: Mutex<CommitMode>,
    /// The session dies after this many samples (remote mid-session failure).
    die_after: Mutex<Option<u64>>,
    received: AtomicU64,
    starts: AtomicUsize,
    cancels: AtomicUsize,
    commits: AtomicUsize,
    contexts: Mutex<Vec<FieldContext>>,
    last_cfg: Mutex<Option<SessionConfig>>,
    active: AtomicBool,
    /// start_session takes this long (a slow connect).
    start_delay: Mutex<std::time::Duration>,
    /// commit blocks until cancel() (or 10 s).
    block_commit: AtomicBool,
    /// The next push_audio / start_session panics (C8).
    panic_push: AtomicBool,
    panic_start: AtomicBool,
    /// D24: `warm()` calls, its outcome, and the probe's RTT.
    warms: AtomicUsize,
    warm_fail: Mutex<Option<Failure>>,
    probe_rtt: Mutex<Option<u32>>,
    probe_fail: Mutex<Option<Failure>>,
    /// warm() waits while set.
    block_warm: AtomicBool,
    /// The speech model its hello names; `None` = no hello yet.
    hello_model: Mutex<Option<String>>,
}

impl Fake {
    fn new(kind: EngineKind) -> Arc<Self> {
        Arc::new(Self {
            kind,
            ready: AtomicBool::new(true),
            start: Mutex::new(StartMode::Ok),
            commit: Mutex::new(CommitMode::Ok),
            die_after: Mutex::new(None),
            received: AtomicU64::new(0),
            starts: AtomicUsize::new(0),
            cancels: AtomicUsize::new(0),
            commits: AtomicUsize::new(0),
            contexts: Mutex::new(Vec::new()),
            last_cfg: Mutex::new(None),
            active: AtomicBool::new(false),
            start_delay: Mutex::new(std::time::Duration::ZERO),
            block_commit: AtomicBool::new(false),
            panic_push: AtomicBool::new(false),
            panic_start: AtomicBool::new(false),
            warms: AtomicUsize::new(0),
            warm_fail: Mutex::new(None),
            probe_rtt: Mutex::new(None),
            probe_fail: Mutex::new(None),
            block_warm: AtomicBool::new(false),
            hello_model: Mutex::new(None),
        })
    }
    fn slow_start(self: Arc<Self>, ms: u64) -> Arc<Self> {
        *self.start_delay.lock().unwrap() = std::time::Duration::from_millis(ms);
        self
    }
    fn blocking_commit(self: Arc<Self>) -> Arc<Self> {
        self.block_commit.store(true, Ordering::SeqCst);
        self
    }
    fn with_start(self: Arc<Self>, m: StartMode) -> Arc<Self> {
        *self.start.lock().unwrap() = m;
        self
    }
    fn with_commit(self: Arc<Self>, m: CommitMode) -> Arc<Self> {
        *self.commit.lock().unwrap() = m;
        self
    }
    fn dying_after(self: Arc<Self>, n: u64) -> Arc<Self> {
        *self.die_after.lock().unwrap() = Some(n);
        self
    }
    fn not_ready(self: Arc<Self>) -> Arc<Self> {
        self.ready.store(false, Ordering::SeqCst);
        self
    }
    fn starts(&self) -> usize {
        self.starts.load(Ordering::SeqCst)
    }
    fn received(&self) -> u64 {
        self.received.load(Ordering::SeqCst)
    }
    fn dead(&self) -> bool {
        self.die_after
            .lock()
            .unwrap()
            .is_some_and(|n| self.received() >= n)
    }
}

fn result(text: &str, status: &str) -> CommitResult {
    serde_json::from_value(serde_json::json!({
        "status": status, "asr_text": text, "final_text": text, "language": "en",
        "timings": {"audio_ms":0,"asr_ms":0,"llm_ms":0,"postprocess_ms":0,"total_ms":0,"dropped_samples":0},
        "press_enter": false, "fallback_reason": null, "truncated": false, "error": null
    }))
    .unwrap()
}

impl Backend for Fake {
    fn kind(&self) -> EngineKind {
        self.kind
    }
    fn ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }
    fn start_session(&self, cfg: &SessionConfig) -> Result<StartInfo, BackendError> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        if self.panic_start.swap(false, Ordering::SeqCst) {
            panic!("fake start panic");
        }
        std::thread::sleep(*self.start_delay.lock().unwrap());
        *self.last_cfg.lock().unwrap() = Some(cfg.clone());
        match *self.start.lock().unwrap() {
            StartMode::Fail(f) => Err(BackendError::new(f, "fake start failure")),
            StartMode::Throttled(n) => Err(BackendError::throttled(Some(n))),
            m => {
                self.received.store(0, Ordering::SeqCst);
                self.contexts.lock().unwrap().clear();
                self.active.store(true, Ordering::SeqCst);
                Ok(StartInfo {
                    queued: m == StartMode::Queued,
                    ..Default::default()
                })
            }
        }
    }
    fn push_audio(&self, pcm: &[i16]) -> bool {
        if self.panic_push.swap(false, Ordering::SeqCst) {
            panic!("fake push panic");
        }
        if !self.active.load(Ordering::SeqCst) || self.dead() {
            return false;
        }
        self.received.fetch_add(pcm.len() as u64, Ordering::SeqCst);
        !self.dead()
    }
    fn set_context(&self, ctx: &FieldContext) {
        self.contexts.lock().unwrap().push(ctx.clone());
    }
    fn partial(&self) -> Option<String> {
        Some(format!("{} partial", self.kind.as_str()))
    }
    fn commit(&self, deadline: Instant) -> Result<CommitResult, BackendError> {
        self.commits.fetch_add(1, Ordering::SeqCst);
        if self.block_commit.load(Ordering::SeqCst) {
            let t0 = Instant::now();
            let c0 = self.cancels.load(Ordering::SeqCst);
            while self.cancels.load(Ordering::SeqCst) == c0
                && t0.elapsed() < std::time::Duration::from_secs(10)
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            return Err(BackendError::new(Failure::Error, "cancelled"));
        }
        self.active.store(false, Ordering::SeqCst);
        assert!(deadline > Instant::now());
        if self.dead() {
            return Err(BackendError::new(Failure::Disconnected, "fake died"));
        }
        let app = self
            .contexts
            .lock()
            .unwrap()
            .last()
            .map(|c| c.app_id.clone())
            .unwrap_or_default();
        let text = format!("{} {} {}", self.kind.as_str(), self.received(), app);
        match *self.commit.lock().unwrap() {
            CommitMode::Ok => {
                let mut r = result(&text, "RAW_TRANSCRIPT");
                if self.kind == EngineKind::Remote {
                    r.route = Some(RouteInfo {
                        engine: "remote".into(),
                        rtt_ms: Some(4),
                        queue_ms: Some(0),
                        server_core: Some("0.1.0".into()),
                        ..Default::default()
                    });
                }
                Ok(r)
            }
            CommitMode::OkError => Ok(result("", "ERROR")),
            CommitMode::Fail(f) => Err(BackendError::new(f, "fake commit failure")),
        }
    }
    fn cancel(&self) {
        self.cancels.fetch_add(1, Ordering::SeqCst);
        self.active.store(false, Ordering::SeqCst);
    }
    fn probe(&self) -> HealthReport {
        if let Some(f) = *self.probe_fail.lock().unwrap() {
            return HealthReport::failed(self.kind, &BackendError::new(f, "fake probe failure"));
        }
        HealthReport {
            ok: true,
            engine: self.kind,
            rtt_ms: self.probe_rtt.lock().unwrap().map(|m| Rtt {
                min: m,
                median: m,
                max: m,
            }),
            asr_model: self.hello_model.lock().unwrap().clone(),
            ..Default::default()
        }
    }
    fn warm(&self) -> Result<(), BackendError> {
        self.warms.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(*self.start_delay.lock().unwrap());
        while self.block_warm.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        match *self.warm_fail.lock().unwrap() {
            Some(f) => Err(BackendError::new(f, "fake warm failure")),
            None => Ok(()),
        }
    }
    fn server_hello(&self) -> Option<murmur_protocol::HelloOk> {
        let m = self.hello_model.lock().unwrap().clone()?;
        Some(murmur_protocol::HelloOk {
            asr_model: m,
            ..Default::default()
        })
    }
    fn session_failure(&self) -> Option<BackendError> {
        self.dead()
            .then(|| BackendError::new(Failure::Disconnected, "fake died"))
    }
}

struct Rig {
    router: Router,
    local: Arc<Fake>,
    remote: Arc<Fake>,
    factory_calls: Arc<AtomicUsize>,
}

fn cfg(server: bool, client: bool) -> RouterConfig {
    RouterConfig {
        allow_server: server,
        allow_client: client,
        server: ServerConfig {
            host: "100.64.0.10".into(),
            token: "0123456789abcdef".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn rig_with(c: RouterConfig, local: Arc<Fake>, remote: Arc<Fake>) -> Rig {
    let calls = Arc::new(AtomicUsize::new(0));
    let (r2, c2) = (remote.clone(), calls.clone());
    let factory: RemoteFactory = Box::new(move |_s: &ServerConfig| {
        c2.fetch_add(1, Ordering::SeqCst);
        r2.clone() as Arc<dyn Backend>
    });
    Rig {
        router: Router::new(c, Some(local.clone() as Arc<dyn Backend>), Some(factory)),
        local,
        remote,
        factory_calls: calls,
    }
}

fn rig(server: bool, client: bool) -> Rig {
    rig_with(
        cfg(server, client),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote),
    )
}

const N: usize = 16_000;

/// Push 1 s of audio in 100 ms frames + a context; commit.
fn dictate(r: &Router) -> CommitResult {
    for _ in 0..10 {
        assert!(r.push_audio(&[100i16; N / 10]));
    }
    r.set_context(FieldContext {
        app_id: "com.slack".into(),
        ..Default::default()
    });
    r.commit()
}

fn route(r: &CommitResult) -> RouteInfo {
    r.route.clone().expect("route set")
}

#[test]
fn on_on_up_uses_remote() {
    let k = rig(true, true);
    k.router.start_session(SessionConfig::default()).unwrap();
    let r = dictate(&k.router);
    assert_eq!(r.final_text, "remote 16000 com.slack");
    let rt = route(&r);
    assert_eq!(rt.engine, "remote");
    assert_eq!(rt.fallback, None);
    assert_eq!(rt.server.as_deref(), Some("100.64.0.10:7313"));
    assert_eq!(rt.rtt_ms, Some(4), "backend route info is merged");
    assert_eq!(k.local.starts(), 0);
}

/// D171: one engine. A server that is down fails the dictation with a
/// sentence naming it; the phone's engine is never tried instead.
#[test]
fn on_on_connect_failure_fails_naming_the_server() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Fail(Failure::ConnectFailed)),
    );
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "server_unavailable: Speech to text is set to the Murmur server, which can't be reached."
    );
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(
        r.error.as_deref(),
        Some("server_unavailable: Speech to text is set to the Murmur server, which can't be reached.")
    );
    assert_eq!(route(&r).engine, "remote");
    assert_eq!(route(&r).fallback.as_deref(), Some("connect_failed"));
    assert_eq!(k.local.starts(), 0);
}

#[test]
fn auth_failure_is_not_retried_until_config_changes() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Fail(Failure::AuthFailed)),
    );
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "server_unavailable: Speech to text is set to the Murmur server, which refused the key."
    );
    assert!(k.router.start_session(SessionConfig::default()).is_err());
    assert_eq!(k.remote.starts(), 1);
    assert!(k.router.route_status().circuit.until_config_change);
    // Same config again: still open.
    k.router.update_config(cfg(true, true));
    let _ = k.router.start_session(SessionConfig::default());
    assert_eq!(k.remote.starts(), 1);
    assert_eq!(k.local.starts(), 0, "no fallback to this device");
    // New token: retried with a freshly built remote backend.
    let mut c = cfg(true, true);
    c.server.token = "another-token-0123456".into();
    k.router.update_config(c);
    *k.remote.start.lock().unwrap() = StartMode::Ok;
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(k.remote.starts(), 2);
    assert_eq!(k.factory_calls.load(Ordering::SeqCst), 2);
    assert_eq!(route(&dictate(&k.router)).engine, "remote");
}

#[test]
fn queued_start_waits_for_the_server_even_with_the_client_on() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Queued),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "remote");
    assert_eq!(k.remote.cancels.load(Ordering::SeqCst), 0);
    assert_eq!(k.local.starts(), 0);
}

#[test]
fn queued_start_without_fallback_waits_for_the_server() {
    let k = rig_with(
        cfg(true, false),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Queued),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "remote");
}

#[test]
fn the_server_gets_the_raw_screen_words() {
    // D107: the server's cleanup uses the raw words; its core derives the
    // ASR name candidates itself.
    let k = rig_with(
        cfg(true, false),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    // Synthetic screen: a sender label and one bubble.
    let bubbles = vec![
        "Orla Venning".to_string(),
        "Can you ask Piet Harlow to bring the projector on Friday?".to_string(),
    ];
    k.router.set_context(FieldContext {
        screen_words: bubbles.clone(),
        ..Default::default()
    });
    let ctxs = k.remote.contexts.lock().unwrap();
    assert_eq!(ctxs[0].screen_words, bubbles);
}

#[test]
fn mid_session_death_fails_naming_the_server() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).dying_after(8000),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(
        r.error.as_deref(),
        Some("server_unavailable: Speech to text is set to the Murmur server, which can't be reached.")
    );
    assert_eq!(route(&r).fallback.as_deref(), Some("disconnected"));
    assert!(k.remote.cancels.load(Ordering::SeqCst) >= 1);
    assert_eq!(k.local.starts(), 0);
}

#[test]
fn commit_timeout_fails_naming_the_server() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_commit(CommitMode::Fail(Failure::Timeout)),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(
        r.error.as_deref(),
        Some(
            "server_unavailable: Speech to text is set to the Murmur server, which took too long."
        )
    );
    assert_eq!(route(&r).fallback.as_deref(), Some("timeout"));
    assert_eq!(k.local.starts(), 0);
    assert!(k.router.route_status().circuit.open);
}

#[test]
fn a_remote_error_result_is_final() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_commit(CommitMode::OkError),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(route(&r).engine, "remote");
    assert_eq!(k.local.starts(), 0, "never two answers for one utterance");
}

#[test]
fn on_off_server_down_is_server_unavailable() {
    let k = rig_with(
        cfg(true, false),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Fail(Failure::ConnectFailed)),
    );
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert_eq!(e.kind(), "server_unavailable");
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::Error);
    assert!(r.error.clone().unwrap().starts_with("server_unavailable"));
    assert_eq!(route(&r).fallback.as_deref(), Some("connect_failed"));
    assert_eq!(k.local.starts(), 0);
    // Without a fallback a transient failure is retried at once.
    let _ = k.router.start_session(SessionConfig::default());
    assert_eq!(k.remote.starts(), 2);
}

/// D112: a lockout is its own error, not "server unavailable", and nothing
/// reconnects inside it: not the next start (even with no fallback), not a
/// pre-warm. The circuit stays open for the server's whole wait.
#[test]
fn a_lockout_is_throttled_and_not_retried_inside_the_wait() {
    let k = rig_with(
        cfg(true, false),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Throttled(120)),
    );
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert_eq!(e.kind(), "throttled");
    assert_eq!(
        e,
        RouterError::Throttled {
            message: throttled_text(Some(120)),
            retry_after_s: Some(120),
        }
    );
    assert_eq!(e.to_string(), throttled_text(Some(120)));
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(route(&r).fallback.as_deref(), Some("throttled"));
    let st = k.router.route_status();
    assert!(st.circuit.open && !st.circuit.until_config_change);
    assert_eq!(st.circuit.reason.as_deref(), Some("throttled"));
    assert!(st.circuit.retry_in_ms.unwrap() > 115_000, "{st:?}");
    // No fallback, still no retry: the lockout says how long is left.
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    let RouterError::Throttled { retry_after_s, .. } = e else {
        panic!("{e:?}")
    };
    assert!(matches!(retry_after_s, Some(n) if n > 115 && n <= 120));
    assert!(!k.router.prewarm(), "no pre-warm inside the lockout");
    let checks = k.router.route_checks();
    let skip = checks[0].skip.as_ref().expect("server skipped");
    assert_eq!(skip.kind, Failure::Throttled);
    assert!(skip.retry_after_s.is_some());
    assert_eq!(k.remote.starts(), 1, "one try in total");
    // The owner fixed the key / waited: a reset tries again.
    k.router.reset_circuit();
    let _ = k.router.start_session(SessionConfig::default());
    assert_eq!(k.remote.starts(), 2);
}

/// D112: once the server's wait is over, the next start tries the server
/// again by itself (no reset needed). Real clock, 1 s wait.
#[test]
fn a_lockout_ends_by_itself_after_the_wait() {
    let k = rig_with(
        cfg(true, false),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Throttled(1)),
    );
    assert!(k.router.start_session(SessionConfig::default()).is_err());
    let _ = dictate(&k.router);
    assert!(k.router.start_session(SessionConfig::default()).is_err());
    assert_eq!(k.remote.starts(), 1, "inside the wait: skipped");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert!(!k.router.route_status().circuit.open, "the window closed");
    let _ = k.router.start_session(SessionConfig::default());
    assert_eq!(k.remote.starts(), 2, "after the wait: tried again");
}

/// D112 + D171: a lockout is the dictation's error even with the client on.
#[test]
fn a_lockout_never_falls_back_to_local() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Throttled(30)),
    );
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert_eq!(e.kind(), "throttled");
    assert_eq!(
        route(&dictate(&k.router)).fallback.as_deref(),
        Some("throttled")
    );
    assert_eq!(k.local.starts(), 0);
}

#[test]
fn on_off_mid_session_death_is_error() {
    let k = rig_with(
        cfg(true, false),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).dying_after(8000),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(route(&r).fallback.as_deref(), Some("disconnected"));
    assert_eq!(k.local.starts(), 0);
}

#[test]
fn off_on_never_builds_a_remote_backend() {
    let k = rig(false, true);
    k.router.start_session(SessionConfig::default()).unwrap();
    let r = dictate(&k.router);
    assert_eq!(route(&r).engine, "local");
    assert_eq!(route(&r).fallback, None);
    assert_eq!(k.factory_calls.load(Ordering::SeqCst), 0);
    assert_eq!(k.local.received(), 16000);
}

#[test]
fn local_only_build_without_factory() {
    let local = Fake::new(EngineKind::Local);
    let r = Router::new(
        cfg(true, true),
        Some(local.clone() as Arc<dyn Backend>),
        None,
    );
    assert!(!r.capabilities().remote);
    assert!(r.capabilities().local);
    r.start_session(SessionConfig::default()).unwrap();
    assert_eq!(route(&dictate(&r)).engine, "local");
    let h = r.probe_server();
    assert!(!h.ok);
}

#[test]
fn off_off_is_no_engine_enabled() {
    let k = rig(false, false);
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert_eq!(e, RouterError::NoEngineEnabled);
    assert_eq!(e.kind(), "no_engine_enabled");
    let r = k.router.commit();
    assert_eq!(r.status, CommitStatus::Error);
    assert!(r.error.clone().unwrap().starts_with("no_engine_enabled"));
    assert_eq!(k.factory_calls.load(Ordering::SeqCst), 0);
    assert_eq!(k.local.starts(), 0);
}

#[test]
fn prefer_client_uses_local_and_never_the_server() {
    let mut c = cfg(true, true);
    c.prefer = Prefer::Client;
    let k = rig_with(
        c.clone(),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "local");
    assert_eq!(k.factory_calls.load(Ordering::SeqCst), 0);

    let k = rig_with(
        c,
        Fake::new(EngineKind::Local).not_ready(),
        Fake::new(EngineKind::Remote),
    );
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert_eq!(e, RouterError::LocalNotReady, "no fallback to the server");
    assert_eq!(k.remote.starts(), 0);
}

#[test]
fn empty_host_is_server_not_configured() {
    let mut c = cfg(true, true);
    c.server.host = " ".into();
    let k = rig_with(
        c.clone(),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote),
    );
    // D171: a server without an address isn't set up, so this device is
    // speech to text's engine.
    k.router.start_session(SessionConfig::default()).unwrap();
    let r = dictate(&k.router);
    assert_eq!(route(&r).engine, "local");
    assert_eq!(route(&r).fallback, None);
    assert_eq!(k.factory_calls.load(Ordering::SeqCst), 0);

    c.allow_client = false;
    k.router.update_config(c);
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert_eq!(e.kind(), "server_not_configured");
}

#[test]
fn update_config_applies_from_the_next_session() {
    let k = rig(true, true);
    k.router.start_session(SessionConfig::default()).unwrap();
    k.router.push_audio(&[1; 1600]);
    k.router.update_config(cfg(false, true));
    let r = dictate(&k.router);
    assert_eq!(
        route(&r).engine,
        "remote",
        "current session keeps its route"
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "local");
}

#[test]
fn set_local_replaces_the_fallback_engine() {
    let k = rig(false, true);
    let other = Fake::new(EngineKind::Local);
    k.router.set_local(Some(other.clone() as Arc<dyn Backend>));
    k.router.start_session(SessionConfig::default()).unwrap();
    dictate(&k.router);
    assert_eq!(other.starts(), 1);
    assert_eq!(k.local.starts(), 0);
    k.router.set_local(None);
    assert_eq!(
        k.router
            .start_session(SessionConfig::default())
            .unwrap_err(),
        RouterError::LocalNotReady
    );
}

#[test]
fn session_api_edges() {
    let k = rig(true, true);
    assert!(!k.router.push_audio(&[1; 10]), "no session");
    assert_eq!(k.router.commit().status, CommitStatus::Error);
    assert!(k.router.commit().route.is_none());
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(k.router.partial().as_deref(), Some("remote partial"));
    k.router.cancel();
    assert_eq!(k.remote.cancels.load(Ordering::SeqCst), 1);
    assert_eq!(
        k.router.commit().status,
        CommitStatus::Error,
        "cancel → commit = ERROR"
    );
    // A new start replaces (cancels) an open session.
    k.router.start_session(SessionConfig::default()).unwrap();
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(k.remote.cancels.load(Ordering::SeqCst), 2);
}

#[test]
fn learn_edit_uses_the_last_session_dictionary() {
    let k = rig(false, true);
    let dict = Dictionary {
        entries: vec![DictEntry::word("Zephyr")],
    };
    k.router
        .start_session(SessionConfig {
            dictionary: dict.clone(),
            ..Default::default()
        })
        .unwrap();
    dictate(&k.router);
    let pasted = "I use mer mur and kubernetes daily";
    let edited = "I use Zephyr Cloud and Kubernetes daily";
    assert_eq!(
        k.router.learn_edit(pasted, edited),
        murmur_core::learn::learn_edit(pasted, edited, &dict)
    );
}

#[test]
fn capabilities_reflect_build_and_hints() {
    let k = rig(true, true);
    let c = k.router.capabilities();
    assert!(c.local && c.remote);
    assert_eq!(c.proto, 1);
    assert_eq!(c.core_version, murmur_core::VERSION);
    let r = Router::new(RouterConfig::default(), None, None)
        .with_local_capability(true)
        .with_local_info(vec!["whisper".into(), "parakeet".into()], true);
    let c = r.capabilities();
    assert!(c.local && !c.remote && c.llm);
    assert_eq!(c.asr_engines, ["whisper", "parakeet"]);
    // Capable but nothing loaded yet: local_not_ready, not no_engine_enabled.
    let cfg = RouterConfig {
        allow_server: false,
        ..Default::default()
    };
    r.update_config(cfg);
    assert_eq!(
        r.start_session(SessionConfig::default()).unwrap_err(),
        RouterError::LocalNotReady
    );
}

#[test]
fn probe_server_caches_health_and_closes_the_circuit() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Fail(Failure::ConnectFailed)),
    );
    let _ = k.router.start_session(SessionConfig::default());
    dictate(&k.router);
    assert!(k.router.route_status().circuit.open);
    let h = k.router.probe_server();
    assert!(h.ok);
    assert_eq!(h.server.as_deref(), Some("100.64.0.10:7313"));
    let st = k.router.route_status();
    assert!(!st.circuit.open);
    assert!(st.health.unwrap().ok);
}

/// The status pages follow the dictations, with no probe in between.
#[test]
fn reported_health_follows_a_failed_and_a_recovered_dictation() {
    let k = rig(true, false);
    *k.remote.probe_rtt.lock().unwrap() = Some(400);
    *k.remote.hello_model.lock().unwrap() = Some("after-restart".into());
    let probed = k.router.probe_server();
    let health = || k.router.route_status().health.unwrap();
    // It works: what the probe measured stays.
    k.router.start_session(SessionConfig::default()).unwrap();
    dictate(&k.router);
    assert_eq!(health().rtt_ms, probed.rtt_ms);
    let built = k.factory_calls.load(Ordering::SeqCst);

    *k.remote.start.lock().unwrap() = StartMode::Fail(Failure::ConnectFailed);
    k.router
        .start_session(SessionConfig::default())
        .unwrap_err();
    let h = health();
    assert_eq!((h.ok, h.error.as_deref()), (false, Some("connect_failed")));
    assert!(h.checked_at_ms > 0);
    // The time of the failure, however long the circuit stays open.
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert_eq!(health(), h);

    *k.remote.start.lock().unwrap() = StartMode::Ok;
    k.router.start_session(SessionConfig::default()).unwrap();
    dictate(&k.router);
    let h = health();
    assert_eq!(
        (h.ok, h.asr_model.as_deref()),
        (true, Some("after-restart"))
    );
    assert_eq!(h.server.as_deref(), Some("100.64.0.10:7313"));
    // The probe's RTT still sets the connect timeout: the same backend.
    assert_eq!(k.factory_calls.load(Ordering::SeqCst), built);
    // Another server: nothing is known about it.
    let mut c = k.router.config();
    c.server.host = "100.64.0.11".into();
    k.router.update_config(c);
    assert_eq!(k.router.route_status().health, None);
}

/// One contact with the server, or a change of what it would do.
#[derive(Debug, Clone, Copy)]
enum Contact {
    Probe(Option<Failure>),
    Prewarm(Option<Failure>),
    /// A dictation that fails at its start.
    Start(Failure),
    /// A dictation that ends like this (`None`: works).
    Commit(Option<Failure>),
    /// The server restarted with this speech model.
    Model(&'static str),
}

/// D254: contacts in, the status and its model name out. Whatever the source,
/// the newest one is what every page shows.
#[test]
fn the_newest_contact_is_the_only_status() {
    use Contact::*;
    use Failure::*;
    type Shown = Option<(Option<&'static str>, Option<&'static str>)>;
    const A: Shown = Some((None, Some("a")));
    const B: Shown = Some((None, Some("b")));
    const fn down(e: &'static str) -> Shown {
        Some((Some(e), None))
    }
    let table: &[(&[Contact], Shown)] = &[
        (&[], None),
        (&[Probe(None)], A),
        (&[Commit(None)], A),
        (&[Prewarm(None)], A),
        (&[Probe(Some(Timeout))], down("timeout")),
        (&[Prewarm(Some(AuthFailed))], down("auth_failed")),
        (&[Start(ConnectFailed)], down("connect_failed")),
        (&[Probe(None), Commit(Some(Timeout))], down("timeout")),
        (&[Probe(None), Start(AuthFailed)], down("auth_failed")),
        (&[Start(ConnectFailed), Commit(None)], A),
        (&[Start(AuthFailed), Probe(None)], A),
        (
            &[Commit(Some(Disconnected)), Probe(Some(Timeout))],
            down("timeout"),
        ),
        // News also without a failure in between.
        (&[Probe(None), Model("b"), Commit(None)], B),
        // Busy, or a session the server or user ended: not down.
        (&[Probe(None), Commit(Some(Busy))], A),
        (&[Start(ConnectFailed), Commit(Some(Busy))], A),
        (&[Probe(None), Commit(Some(Error))], A),
        (
            &[Start(ConnectFailed), Commit(Some(Error))],
            down("connect_failed"),
        ),
    ];
    for (steps, want) in table {
        let k = rig(true, false);
        *k.remote.hello_model.lock().unwrap() = Some("a".into());
        for s in *steps {
            match *s {
                Probe(f) => {
                    *k.remote.probe_fail.lock().unwrap() = f;
                    k.router.probe_server();
                }
                Prewarm(f) => {
                    *k.remote.warm_fail.lock().unwrap() = f;
                    assert_eq!(k.router.prewarm(), f.is_none());
                }
                Start(f) => {
                    *k.remote.start.lock().unwrap() = StartMode::Fail(f);
                    k.router
                        .start_session(SessionConfig::default())
                        .unwrap_err();
                    *k.remote.start.lock().unwrap() = StartMode::Ok;
                }
                Commit(f) => {
                    *k.remote.commit.lock().unwrap() = f.map_or(CommitMode::Ok, CommitMode::Fail);
                    k.router.start_session(SessionConfig::default()).unwrap();
                    dictate(&k.router);
                }
                Model(m) => *k.remote.hello_model.lock().unwrap() = Some(m.into()),
            }
        }
        let h = k.router.route_status().health;
        let shown = h
            .as_ref()
            .map(|h| (h.error.as_deref(), h.asr_model.as_deref()));
        assert_eq!(shown, *want, "{steps:?}");
    }
}

/// A pre-warm that hung while a dictation failed says nothing about now.
#[test]
fn a_slow_old_answer_does_not_beat_a_newer_one() {
    let k = rig(true, false);
    k.remote.block_warm.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let slow = s.spawn(|| k.router.prewarm());
        while k.remote.warms.load(Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }
        *k.remote.start.lock().unwrap() = StartMode::Fail(Failure::ConnectFailed);
        k.router
            .start_session(SessionConfig::default())
            .unwrap_err();
        k.remote.block_warm.store(false, Ordering::SeqCst);
        slow.join().unwrap();
    });
    let st = k.router.route_status();
    assert!(!st.health.unwrap().ok);
    assert!(st.circuit.open);
}

/// The address or key changed while a dictation ran: its failure is the old
/// server's, and the new one is neither shown as failed nor refused.
#[test]
fn a_failure_of_the_old_server_is_not_the_new_ones() {
    for (early, change) in [(false, "key"), (true, "key"), (false, "host")] {
        let k = rig(true, false);
        k.router.start_session(SessionConfig::default()).unwrap();
        let mut c = k.router.config();
        match change {
            "key" => c.server.token = "fedcba9876543210".into(),
            _ => c.server.host = "100.64.0.11".into(),
        }
        k.router.update_config(c);
        if early {
            *k.remote.die_after.lock().unwrap() = Some(1);
        } else {
            *k.remote.commit.lock().unwrap() = CommitMode::Fail(Failure::AuthFailed);
        }
        let r = dictate(&k.router);
        assert_eq!(r.status, CommitStatus::Error);
        let st = k.router.route_status();
        assert_eq!(st.health, None, "{change}");
        assert!(!st.circuit.open, "{change}: {st:?}");
        *k.remote.die_after.lock().unwrap() = None;
        *k.remote.commit.lock().unwrap() = CommitMode::Ok;
        k.router.start_session(SessionConfig::default()).unwrap();
        assert_eq!(dictate(&k.router).status, CommitStatus::RawTranscript);
    }
}

/// D112: a Test that fails some other way does not shorten the lockout.
#[test]
fn a_failed_test_does_not_shorten_a_lockout() {
    let k = rig(true, false);
    *k.remote.start.lock().unwrap() = StartMode::Throttled(120);
    k.router
        .start_session(SessionConfig::default())
        .unwrap_err();
    *k.remote.probe_fail.lock().unwrap() = Some(Failure::ConnectFailed);
    k.router.probe_server();
    let st = k.router.route_status();
    assert!(st.circuit.retry_in_ms.unwrap() > 115_000, "{st:?}");
    assert_eq!(st.circuit.reason.as_deref(), Some("throttled"));
    // The page knows how long it still holds.
    let h = st.health.unwrap();
    assert_eq!(h.error.as_deref(), Some("connect_failed"));
    assert!(h.retry_after_s.unwrap() > 115);
    // The server let the key in: over.
    *k.remote.probe_fail.lock().unwrap() = None;
    k.router.probe_server();
    assert!(!k.router.route_status().circuit.open);
}

/// A good Test reopens the server's cleanup too, not only its speech.
#[test]
fn a_good_test_reopens_a_refused_server_cleanup() {
    let mut c = cfg(true, false);
    c.cleanup_order = vec![CleanupRoute::Server];
    let k = rig_with(
        c,
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote),
    );
    *k.remote.warm_fail.lock().unwrap() = Some(Failure::AuthFailed);
    assert!(!k.router.prewarm());
    let cleanup = || k.router.cleanup_status().server_circuit.unwrap();
    assert!(cleanup().until_config_change);
    k.router.probe_server();
    assert!(!cleanup().open, "{:?}", cleanup());
}

/// D254: a pre-warm that failed after a newer answer says nothing, for the
/// server's cleanup too.
#[test]
fn an_old_failed_prewarm_does_not_stop_the_server_cleanup() {
    let mut c = cfg(true, false);
    c.cleanup_order = vec![CleanupRoute::Server];
    let k = rig_with(
        c,
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote),
    );
    *k.remote.warm_fail.lock().unwrap() = Some(Failure::ConnectFailed);
    k.remote.block_warm.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let slow = s.spawn(|| k.router.prewarm());
        while k.remote.warms.load(Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }
        assert!(k.router.probe_server().ok);
        k.remote.block_warm.store(false, Ordering::SeqCst);
        assert!(!slow.join().unwrap());
    });
    let cleanup = || k.router.cleanup_status().server_circuit.unwrap();
    assert!(!cleanup().open, "{:?}", cleanup());
    // The newest one does.
    assert!(!k.router.prewarm());
    assert!(cleanup().open);
}

/// A refused key stays the reason, whatever a Test fails with afterwards.
#[test]
fn a_failed_test_keeps_a_refused_key_as_the_reason() {
    let k = rig(true, false);
    let start = |m| {
        *k.remote.start.lock().unwrap() = m;
        k.router
            .start_session(SessionConfig::default())
            .unwrap_err()
    };
    start(StartMode::Fail(Failure::AuthFailed));
    *k.remote.probe_fail.lock().unwrap() = Some(Failure::ConnectFailed);
    k.router.probe_server();
    let st = k.router.route_status();
    assert_eq!(st.circuit.reason.as_deref(), Some("auth_failed"));
    assert!(st.circuit.until_config_change);
    assert_eq!(
        st.health.unwrap().error.as_deref(),
        Some("connect_failed"),
        "the newest contact is still the Test"
    );
    start(StartMode::Ok);
    let last = k.router.failed_route().unwrap();
    assert_eq!(last.fallback.as_deref(), Some("auth_failed"));
}

/// D254: a dictation that breaks off counts from when it started: a Test
/// begun after that knows better.
#[test]
fn a_broken_off_dictation_counts_from_its_start() {
    for at_commit in [false, true] {
        let k = rig(true, false);
        k.router.start_session(SessionConfig::default()).unwrap();
        assert!(k.router.push_audio(&[100i16; N / 10]));
        assert!(k.router.probe_server().ok);
        *k.remote.die_after.lock().unwrap() = Some(1);
        let r = if at_commit {
            k.router.commit()
        } else {
            dictate(&k.router)
        };
        assert_eq!(r.status, CommitStatus::Error);
        let st = k.router.route_status();
        assert!(st.health.as_ref().unwrap().ok, "{at_commit}: {st:?}");
        assert!(!st.circuit.open, "{at_commit}: {st:?}");
    }
}

/// A Test with other timeouts still asks the saved server; one with another
/// key doesn't.
#[test]
fn a_test_of_the_saved_server_counts_whatever_its_timeouts() {
    let k = rig(true, false);
    let mut c = k.router.config().server;
    c.connect_timeout_ms = 9000;
    assert!(k.router.probe_config(&c).ok);
    assert!(k.router.route_status().health.unwrap().ok);
    *k.remote.probe_fail.lock().unwrap() = Some(Failure::AuthFailed);
    c.token = "fedcba9876543210".into();
    assert!(!k.router.probe_config(&c).ok);
    let st = k.router.route_status();
    assert!(st.health.unwrap().ok);
    assert!(!st.circuit.open);
    // Saving other timeouts keeps what is known.
    let mut saved = k.router.config();
    saved.server.connect_timeout_ms = 9000;
    k.router.update_config(saved);
    assert!(k.router.route_status().health.is_some());
}

#[test]
fn a_busy_server_is_not_reported_as_failed() {
    let k = rig(true, false);
    k.router.probe_server();
    *k.remote.start.lock().unwrap() = StartMode::Fail(Failure::Busy);
    k.router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert!(k.router.route_status().health.unwrap().ok);
}

#[test]
fn old_settings_with_allow_plaintext_still_load() {
    // D100 wrote `allow_plaintext`; D111 dropped it. It is ignored on load.
    for v in ["true", "false"] {
        let j =
            format!(r#"{{"host":"203.0.113.5","port":7313,"tls":false,"allow_plaintext":{v}}}"#);
        let s: murmur_router::ServerConfig = serde_json::from_str(&j).unwrap();
        assert_eq!(s.host, "203.0.113.5");
        assert!(!s.tls);
        assert!(!serde_json::to_string(&s)
            .unwrap()
            .contains("allow_plaintext"));
    }
}

#[test]
fn config_validation() {
    let mut c = cfg(true, true);
    assert!(c.validate().is_ok());
    // D111: plain ws:// to the user's own server is fine at any address.
    for host in [
        "8.8.8.8",
        "203.0.113.5",
        "[2001:db8::1]",
        "asr.corp.example.com",
    ] {
        c.server.host = host.into();
        assert!(!c.server.tls);
        assert!(c.validate().is_ok(), "{host}");
    }
    c.server.host = "8.8.8.8".into();
    c.server.tls = true;
    assert!(c.validate().is_ok());
    c.server.token = "short".into();
    assert!(c.validate().is_err());
    c.server.token = String::new();
    c.server.tls_pin_sha256 = Some("ab:".repeat(32));
    assert!(c.validate().is_ok());
    c.server.tls_pin_sha256 = Some("xyz".into());
    assert!(c.validate().is_err());
    c.server.tls_pin_sha256 = None;
    c.server.connect_timeout_ms = 50;
    assert!(c.validate().is_err());
    assert!(
        RouterConfig::default().validate().is_ok(),
        "empty host is valid"
    );
    let s = ServerConfig {
        host: "[fd7a:115c:a1e0::1]".into(),
        ..Default::default()
    };
    assert_eq!(s.addr(), "[fd7a:115c:a1e0::1]:7313");
}

#[test]
fn router_is_send_and_sync() {
    fn f<T: Send + Sync>() {}
    f::<Router>();
}

#[test]
fn route_order_follows_prefer_and_toggles() {
    use EngineKind::*;
    let mut c = cfg(true, true);
    assert_eq!(c.route_order(), [Remote, Local]);
    c.prefer = Prefer::Client;
    assert_eq!(c.route_order(), [Local, Remote]);
    assert_eq!(cfg(true, false).route_order(), [Remote]);
    assert_eq!(cfg(false, true).route_order(), [Local]);
    assert!(cfg(false, false).route_order().is_empty());
}

// ---- live session route (start info + poll) ---------------------------------

fn live(r: &Router) -> SessionRoute {
    r.poll().route.expect("live session reports its route")
}

/// The route at start equals the committed route when no fallback happened.
fn assert_start_matches_commit(start: &SessionRoute, r: &CommitResult) {
    assert_eq!(*start, SessionRoute::from_route_info(&route(r)), "{r:?}");
}

#[test]
fn start_info_and_poll_report_the_server_route() {
    let k = rig(true, true);
    let info = k
        .router
        .start_session_info(SessionConfig::default())
        .unwrap();
    let start = info.route.clone().expect("start route");
    assert_eq!(start.engine, EngineKind::Remote);
    assert_eq!(start.server.as_deref(), Some("100.64.0.10:7313"));
    assert_eq!(start.fallback, None);
    assert_eq!(start.provider, None);
    assert!(!info.queued);
    assert_eq!(live(&k.router), start);
    assert_eq!(k.router.session_route(), Some(start.clone()));
    let p = k.router.poll();
    assert_eq!(
        p.partial.as_deref(),
        Some("remote partial"),
        "SessionPoll fields kept"
    );
    let r = dictate(&k.router);
    assert_start_matches_commit(&start, &r);
    assert_eq!(k.router.poll().route, None, "no session after commit");
    assert_eq!(k.router.session_route(), None);
}

#[test]
fn start_info_and_poll_report_the_local_route() {
    let k = rig(false, true);
    let start = k
        .router
        .start_session_info(SessionConfig::default())
        .unwrap()
        .route
        .unwrap();
    assert_eq!(start.engine, EngineKind::Local);
    assert_eq!((start.server.clone(), start.fallback.clone()), (None, None));
    assert_eq!(live(&k.router), start);
    assert_start_matches_commit(&start, &dictate(&k.router));
}

#[test]
fn failed_start_reports_no_live_route() {
    let k = rig_with(
        cfg(true, false),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Fail(Failure::ConnectFailed)),
    );
    assert!(k
        .router
        .start_session_info(SessionConfig::default())
        .is_err());
    assert_eq!(k.router.poll(), RouterPoll::default());
    assert_eq!(k.router.session_route(), None);
}

#[test]
fn queued_start_without_fallback_reports_queued() {
    let k = rig_with(
        cfg(true, false),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).with_start(StartMode::Queued),
    );
    let info = k
        .router
        .start_session_info(SessionConfig::default())
        .unwrap();
    assert!(info.queued);
    assert_eq!(info.route.unwrap().engine, EngineKind::Remote);
}

#[test]
fn router_poll_json_is_session_poll_plus_optional_route() {
    // No session: byte-identical to the core SessionPoll JSON.
    let idle = serde_json::to_string(&RouterPoll::default()).unwrap();
    assert_eq!(
        idle,
        serde_json::to_string(&murmur_core::SessionPoll::default()).unwrap()
    );
    let p: RouterPoll = serde_json::from_str(
        r#"{"partial":"hi","endpoint_reached":true,"speech_ms":5,"trailing_silence_ms":7,
            "route":{"engine":"remote","server":"h:1"}}"#,
    )
    .unwrap();
    assert!(p.endpoint_reached);
    assert_eq!(p.route.as_ref().unwrap().engine, EngineKind::Remote);
    let core: murmur_core::SessionPoll = p.clone().into();
    assert_eq!(core.speech_ms, 5);
    // StartInfo: `route` omitted while None.
    assert_eq!(
        serde_json::to_string(&StartInfo::default()).unwrap(),
        r#"{"queued":false}"#
    );
}

// ---- C3: an on-demand load never blocks the audio thread ---------------------

#[test]
fn audio_pushed_while_loading_reaches_the_engine() {
    let l = Loader::new(150);
    let (r, _) = cold_rig(cfg(false, true), Fake::new(EngineKind::Remote), &l);
    r.start_session(SessionConfig::default()).unwrap();
    let mut worst = std::time::Duration::ZERO;
    for _ in 0..10 {
        let t = Instant::now();
        assert!(r.push_audio(&[100i16; N / 10]));
        worst = worst.max(t.elapsed());
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    assert!(
        worst < std::time::Duration::from_millis(100),
        "push blocked {worst:?} on the load"
    );
    let res = r.commit();
    assert_eq!(res.final_text, "local 16000 ");
    assert_eq!(l.local.starts(), 1);
}

// ---- C4: cancel during commit aborts it ----------------------------------------

fn cancel_while_committing(k: &Rig) -> (CommitResult, std::time::Duration) {
    for _ in 0..10 {
        k.router.push_audio(&[100i16; N / 10]);
    }
    std::thread::scope(|sc| {
        let h = sc.spawn(|| {
            let t = Instant::now();
            (k.router.commit(), t.elapsed())
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        k.router.cancel();
        h.join().unwrap()
    })
}

#[test]
fn cancel_during_a_remote_commit_aborts_without_fallback() {
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote).blocking_commit(),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    let (r, took) = cancel_while_committing(&k);
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    assert_eq!(r.status, CommitStatus::Error);
    assert!(r.error.as_deref().unwrap().contains("cancelled"), "{r:?}");
    assert!(k.remote.cancels.load(Ordering::SeqCst) >= 1, "server told");
    assert_eq!(
        k.local.starts(),
        0,
        "a cancelled dictation never falls back"
    );
}

#[test]
fn cancel_during_a_local_commit_aborts() {
    let k = rig_with(
        cfg(false, true),
        Fake::new(EngineKind::Local).blocking_commit(),
        Fake::new(EngineKind::Remote),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    let (r, took) = cancel_while_committing(&k);
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    assert_eq!(r.status, CommitStatus::Error);
    assert!(k.local.cancels.load(Ordering::SeqCst) >= 1);
}

#[test]
fn replay_past_max_samples_reports_truncated() {
    let l = Loader::new(200);
    let (r, _) = cold_rig(cfg(false, true), Fake::new(EngineKind::Remote), &l);
    r.start_session(SessionConfig {
        max_samples: 12_000,
        ..Default::default()
    })
    .unwrap();
    for _ in 0..20 {
        r.push_audio(&[1; 1000]);
    }
    let res = r.commit();
    assert_eq!(route(&res).engine, "local");
    assert_eq!(l.local.received(), 12_000, "replay is capped");
    assert!(res.truncated, "audio past max_samples was lost: {res:?}");
}

#[test]
fn concurrent_starts_cancel_the_session_they_replace() {
    // C7: the second start must not orphan the first session.
    let k = rig_with(
        cfg(false, true),
        Fake::new(EngineKind::Local).slow_start(300),
        Fake::new(EngineKind::Remote),
    );
    std::thread::scope(|sc| {
        let a = sc.spawn(|| k.router.start_session(SessionConfig::default()));
        // B gets past its own "cancel the open session" step while A is
        // still starting, then waits for A.
        std::thread::sleep(std::time::Duration::from_millis(100));
        let b = sc.spawn(|| k.router.start_session(SessionConfig::default()));
        a.join().unwrap().unwrap();
        b.join().unwrap().unwrap();
    });
    assert_eq!(k.local.starts(), 2);
    assert_eq!(
        k.local.cancels.load(Ordering::SeqCst),
        1,
        "the replaced session is cancelled"
    );
    k.router.cancel();
}

#[test]
fn a_backend_panic_does_not_wedge_the_router() {
    // C8: a panic while the router holds its session (push) or state
    // (start) lock must not poison it for good.
    let k = rig(false, true);
    k.router.start_session(SessionConfig::default()).unwrap();
    k.local.panic_push.store(true, Ordering::SeqCst);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        k.router.push_audio(&[1; 100])
    }));
    assert!(r.is_err(), "the panic reaches the caller");
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(dictate(&k.router).final_text, "local 16000 com.slack");

    k.local.panic_start.store(true, Ordering::SeqCst);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        k.router.start_session(SessionConfig::default())
    }));
    assert!(r.is_err());
    let _ = k.router.config();
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(dictate(&k.router).final_text, "local 16000 com.slack");
    assert!(k.router.poll().route.is_none(), "no session left open");
}

#[test]
fn endpoint_survives_an_on_demand_load() {
    // P4: the endpointer lives in the router, so a replay after the model
    // loads neither resets nor re-triggers it.
    let l = Loader::new(50);
    let (r, _) = cold_rig(cfg(false, true), Fake::new(EngineKind::Remote), &l);
    r.start_session(SessionConfig {
        endpoint_silence_ms: Some(1000),
        ..Default::default()
    })
    .unwrap();
    let speech: Vec<i16> = (0..16 * 1200)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    for c in speech.chunks(640) {
        r.push_audio(c);
    }
    assert!(!r.endpoint_reached());
    for c in vec![0i16; 16 * 1100].chunks(640) {
        r.push_audio(c);
    }
    let p = r.poll();
    assert_eq!(p.route.as_ref().map(|r| r.engine), Some(EngineKind::Local));
    assert!(p.session.endpoint_reached, "{p:?}");
    assert!(p.session.speech_ms >= 1000, "{p:?}");
    let res = r.commit();
    assert_eq!(route(&res).engine, "local");
    assert_eq!(l.local.received(), 16 * 2300, "replay + live, nothing lost");
}

// ---- D24 never-fail fallback: the local engine is loaded on demand -------

/// Loader for an on-demand local engine: counts loads, takes `delay_ms`,
/// fails when `fail` is set.
struct Loader {
    local: Arc<Fake>,
    loads: Arc<AtomicUsize>,
    delay_ms: u64,
    fail: Option<&'static str>,
}

impl Loader {
    fn new(delay_ms: u64) -> Self {
        Self {
            local: Fake::new(EngineKind::Local),
            loads: Arc::new(AtomicUsize::new(0)),
            delay_ms,
            fail: None,
        }
    }
    fn loader(&self) -> LocalLoader {
        let (l, n, d, f) = (
            self.local.clone(),
            self.loads.clone(),
            self.delay_ms,
            self.fail,
        );
        Arc::new(move || {
            n.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(d));
            match f {
                Some(e) => Err(e.to_string()),
                None => Ok(l.clone() as Arc<dyn Backend>),
            }
        })
    }
    fn loads(&self) -> usize {
        self.loads.load(Ordering::SeqCst)
    }
}

/// Router with no warm local engine (keep_local_warm = false) but a loader.
fn cold_rig(
    c: RouterConfig,
    remote: Arc<Fake>,
    l: &Loader,
) -> (Router, Arc<Mutex<Vec<ServerConfig>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (r2, s2) = (remote.clone(), seen.clone());
    let factory: RemoteFactory = Box::new(move |s: &ServerConfig| {
        s2.lock().unwrap().push(s.clone());
        r2.clone() as Arc<dyn Backend>
    });
    let mut c = c;
    c.keep_local_warm = false;
    let router = Router::new(c, None, Some(factory)).with_local_loader(l.loader());
    (router, seen)
}

#[test]
fn client_cold_loads_on_demand_and_inserts() {
    let l = Loader::new(150);
    let remote = Fake::new(EngineKind::Remote);
    let (r, _) = cold_rig(cfg(false, true), remote.clone(), &l);
    let t0 = Instant::now();
    let info = r
        .start_session_info(SessionConfig::default())
        .expect("never fails while client is allowed");
    assert!(
        t0.elapsed() < std::time::Duration::from_millis(100),
        "start does not wait for the load"
    );
    assert!(info.loading, "the shell shows Loading phone model…");
    let rt = info.route.clone().unwrap();
    assert_eq!(rt.engine, EngineKind::Local);
    assert_eq!(
        rt.fallback, None,
        "loading this device's model is no fallback"
    );
    assert!(r.poll().loading);
    // Audio pushed while the model loads is buffered, then replayed.
    let res = dictate(&r);
    assert_eq!(res.final_text, "local 16000 com.slack");
    assert_eq!(route(&res).engine, "local");
    assert_start_matches_commit(&rt, &res);
    assert_eq!(l.loads(), 1);
    let d = r.route_status().last_diag.unwrap();
    assert!(d.local_cold);
    assert!(d.local_load_ms.unwrap() >= 150, "{d:?}");
    assert_eq!(d.local_load_error, None);
    // Next dictation: the now warm local engine.
    let info = r.start_session_info(SessionConfig::default()).unwrap();
    assert!(!info.loading);
    let res = dictate(&r);
    assert_eq!(res.final_text, "local 16000 com.slack");
    assert_eq!(route(&res).fallback, None);
    assert_eq!(remote.starts(), 0);
    assert_eq!(l.loads(), 1, "loaded once, kept");
    let d = r.route_status().last_diag.unwrap();
    assert!(!d.local_cold && d.local_load_ms.is_none(), "{d:?}");
}

#[test]
fn cancel_during_on_demand_load_inserts_nothing() {
    let l = Loader::new(300);
    let (r, _) = cold_rig(cfg(false, true), Fake::new(EngineKind::Remote), &l);
    r.start_session(SessionConfig::default()).unwrap();
    assert!(r.push_audio(&[100i16; 1600]));
    assert!(r.local_loading() || l.loads() == 0 || r.poll().loading);
    r.cancel();
    assert_eq!(
        r.poll(),
        RouterPoll::default(),
        "no live session after cancel"
    );
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(
        l.local.commits.load(Ordering::SeqCst),
        0,
        "nothing transcribed"
    );
    let res = r.commit();
    assert_eq!(res.status, CommitStatus::Error);
    assert_eq!(res.route, None, "no session to commit: nothing inserted");
    // The model stays loaded for the next dictation.
    r.start_session(SessionConfig::default()).unwrap();
    assert_eq!(dictate(&r).final_text, "local 16000 com.slack");
    assert_eq!(l.loads(), 1);
}

#[test]
fn load_failure_says_why() {
    let mut l = Loader::new(10);
    l.fail = Some("no Parakeet model folder imported");
    let (r, _) = cold_rig(cfg(false, true), Fake::new(EngineKind::Remote), &l);
    r.start_session(SessionConfig::default()).unwrap();
    let res = dictate(&r);
    assert_eq!(res.status, CommitStatus::Error);
    assert_eq!(
        res.error.as_deref(),
        Some(
            "server_unavailable: Speech to text is set to this device, which couldn't load \
             its speech model (no Parakeet model folder imported)."
        )
    );
    let d = r.route_status().last_diag.unwrap();
    assert_eq!(
        d.local_load_error.as_deref(),
        Some("no Parakeet model folder imported")
    );
}

#[test]
fn no_route_possible_still_fails_at_start() {
    // Client off: the loader is never used; server-only + down = start error.
    let l = Loader::new(0);
    let remote = Fake::new(EngineKind::Remote).with_start(StartMode::Fail(Failure::ConnectFailed));
    let (r, _) = cold_rig(cfg(true, false), remote, &l);
    let e = r.start_session(SessionConfig::default()).unwrap_err();
    assert_eq!(e.kind(), "server_unavailable");
    assert_eq!(l.loads(), 0);
    let (r, _) = cold_rig(cfg(false, false), Fake::new(EngineKind::Remote), &l);
    assert_eq!(
        r.start_session(SessionConfig::default()).unwrap_err(),
        RouterError::NoEngineEnabled
    );
}

#[test]
fn client_first_with_cold_local_loads_it_and_never_asks_the_server() {
    let l = Loader::new(10);
    let mut c = cfg(true, true);
    c.prefer = Prefer::Client;
    let remote = Fake::new(EngineKind::Remote);
    let (r, _) = cold_rig(c, remote.clone(), &l);
    r.start_session(SessionConfig::default()).unwrap();
    let res = dictate(&r);
    assert_eq!(res.final_text, "local 16000 com.slack");
    assert_eq!(route(&res).fallback, None);
    assert_eq!(l.loads(), 1);
    assert_eq!(remote.starts(), 0);
}

#[test]
fn connect_timeout_adapts_to_the_measured_rtt() {
    assert_eq!(effective_connect_timeout_ms(2500, None), 2500);
    assert_eq!(effective_connect_timeout_ms(2500, Some(150)), 2500);
    assert_eq!(
        effective_connect_timeout_ms(800, Some(5)),
        1500,
        "min 1.5 s once measured"
    );
    assert_eq!(effective_connect_timeout_ms(2500, Some(600)), 3600);
    assert_eq!(effective_connect_timeout_ms(2500, Some(5000)), 10_000);
    assert_eq!(
        effective_connect_timeout_ms(9000, Some(10)),
        9000,
        "never lowers"
    );
    let l = Loader::new(0);
    let remote = Fake::new(EngineKind::Remote);
    *remote.probe_rtt.lock().unwrap() = Some(700);
    let (r, seen) = cold_rig(cfg(true, true), remote, &l);
    assert!(r.probe_server().ok);
    r.start_session(SessionConfig::default()).unwrap();
    dictate(&r);
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen.first().unwrap().connect_timeout_ms,
        2500,
        "before the probe"
    );
    assert_eq!(
        seen.last().unwrap().connect_timeout_ms,
        4200,
        "700 ms RTT × 6"
    );
}

#[test]
fn prewarm_warms_only_an_allowed_closed_server() {
    let l = Loader::new(0);
    let remote = Fake::new(EngineKind::Remote);
    let (r, _) = cold_rig(cfg(true, true), remote.clone(), &l);
    assert!(r.prewarm());
    assert_eq!(remote.warms.load(Ordering::SeqCst), 1);
    r.start_session(SessionConfig::default()).unwrap();
    assert!(!r.prewarm(), "never during a session");
    r.cancel();
    let (r, _) = cold_rig(cfg(false, true), remote.clone(), &l);
    assert!(!r.prewarm(), "server route off: no socket");
    assert_eq!(remote.warms.load(Ordering::SeqCst), 1);
}

#[test]
fn busy_server_with_a_cold_local_waits_instead_of_loading() {
    let l = Loader::new(0);
    let remote = Fake::new(EngineKind::Remote).with_start(StartMode::Queued);
    let (r, _) = cold_rig(cfg(true, true), remote, &l);
    let info = r.start_session_info(SessionConfig::default()).unwrap();
    assert!(info.queued, "waits for a server worker");
    assert_eq!(info.route.unwrap().engine, EngineKind::Remote);
    assert_eq!(dictate(&r).final_text, "remote 16000 com.slack");
    assert_eq!(l.loads(), 0, "busy is not down: no 1 GB load");
}

// ---- D55: audio recorded while the phone model loaded stays on the phone ----

#[test]
fn local_start_skips_a_reachable_server_first_route() {
    // Server first, server up, warm local engine: a normal start goes to the server …
    let k = rig(true, true);
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "remote");
    let calls = k.factory_calls.load(Ordering::SeqCst);
    let starts = k.remote.starts();
    // … a local start never does.
    let info = k
        .router
        .start_session_local(SessionConfig::default())
        .unwrap();
    assert_eq!(info.route.unwrap().engine, EngineKind::Local);
    let r = dictate(&k.router);
    assert_eq!(r.final_text, "local 16000 com.slack");
    assert_eq!(route(&r).engine, "local");
    assert_eq!(k.remote.starts(), starts, "no server session");
    assert_eq!(k.factory_calls.load(Ordering::SeqCst), calls);
    assert_eq!(
        k.remote.received(),
        16_000,
        "only the first dictation's audio reached the server"
    );
}

#[test]
fn local_start_never_fails_over_to_the_server() {
    // A broken local engine is final for a local start: no hop to the server.
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local).with_commit(CommitMode::Fail(Failure::Error)),
        Fake::new(EngineKind::Remote),
    );
    k.router
        .start_session_local(SessionConfig::default())
        .unwrap();
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(k.remote.starts(), 0);
    assert_eq!(k.factory_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn local_start_without_a_local_engine_is_local_not_ready() {
    // Local engine not loaded and no loader: the server is not asked instead.
    let k = rig_with(
        cfg(true, true),
        Fake::new(EngineKind::Local).not_ready(),
        Fake::new(EngineKind::Remote),
    );
    let e = k
        .router
        .start_session_local(SessionConfig::default())
        .unwrap_err();
    assert_eq!(e.kind(), "local_not_ready");
    assert_eq!(k.remote.starts(), 0);
    // Client route off: same.
    let k = rig(true, false);
    let e = k
        .router
        .start_session_local(SessionConfig::default())
        .unwrap_err();
    assert_eq!(e.kind(), "local_not_ready");
    assert_eq!(k.remote.starts(), 0);
}

#[test]
fn local_start_with_a_cold_engine_loads_it_and_replays() {
    let l = Loader::new(80);
    let remote = Fake::new(EngineKind::Remote);
    let (r, seen) = cold_rig(cfg(true, true), remote.clone(), &l);
    let info = r
        .start_session_local(SessionConfig::default())
        .expect("buffers while the model loads");
    assert!(info.loading);
    let res = dictate(&r);
    assert_eq!(res.final_text, "local 16000 com.slack");
    assert_eq!(l.loads(), 1);
    assert_eq!(remote.starts(), 0, "the server route was not tried");
    assert!(
        seen.lock().unwrap().is_empty(),
        "no server backend was built"
    );
}

// ---- D171: speech to text runs on one engine -------------------------------

#[test]
fn an_explicit_speech_engine_wins_over_the_order_and_toggles() {
    let mut c = cfg(true, false);
    c.functions = Functions([(Function::Speech, Engine::Device)].into());
    let k = rig_with(
        c,
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "local");
    assert_eq!(k.remote.starts(), 0);
    // D200: either cloud engine, whatever the stored provider (OpenRouter
    // here); the AI server without a speech model is its own failure, never
    // OpenRouter.
    let mut c = cfg(true, true);
    c.functions = Functions([(Function::Speech, Engine::OwnAi)].into());
    c.validate().unwrap();
    assert_eq!(c.speech_provider(), CloudProvider::LiteLlm);
    assert_eq!(c.cloud_speech_engine(), Engine::OwnAi);
}

// ---- D173: Hebrew speech and Meetings name themselves ------------------------

#[test]
fn a_hebrew_dictation_names_hebrew_speech_and_takes_its_own_engine() {
    let hebrew = || SessionConfig {
        languages: vec!["he-IL".into()],
        ..Default::default()
    };
    let down = || Fake::new(EngineKind::Remote).with_start(StartMode::Fail(Failure::ConnectFailed));
    let mut c = cfg(true, true);
    c.hebrew_speech = true;
    let k = rig_with(c.clone(), Fake::new(EngineKind::Local), down());
    assert_eq!(
        k.router.start_session(hebrew()).unwrap_err().to_string(),
        "server_unavailable: Hebrew speech is set to the Murmur server, which can't be reached."
    );
    // English on the same router still says speech to text.
    let e = k
        .router
        .start_session(SessionConfig::default())
        .unwrap_err();
    assert!(
        e.to_string()
            .contains("Speech to text is set to the Murmur server"),
        "{e}"
    );
    // A shell without the function (Windows) keeps speech to text's name.
    let k = rig_with(cfg(true, true), Fake::new(EngineKind::Local), down());
    let e = k.router.start_session(hebrew()).unwrap_err();
    assert!(
        e.to_string()
            .contains("Speech to text is set to the Murmur server"),
        "{e}"
    );
    // Without its own engine, Hebrew speech takes speech to text's
    // explicit one before the order (D173).
    let mut only_speech = c.clone();
    only_speech.functions = Functions([(Function::Speech, Engine::Device)].into());
    let k = rig_with(only_speech, Fake::new(EngineKind::Local), down());
    k.router.start_session(hebrew()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "local");
    assert_eq!(k.remote.starts(), 0);
    // Hebrew speech's own engine wins for a Hebrew dictation only.
    c.functions = Functions([(Function::HebrewSpeech, Engine::Device)].into());
    let k = rig_with(c, Fake::new(EngineKind::Local), down());
    k.router.start_session(hebrew()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "local");
    assert!(k.router.start_session(SessionConfig::default()).is_err());
}

#[test]
fn a_meeting_router_takes_the_meetings_engine() {
    let mut c = cfg(true, true);
    c.meetings = true;
    c.functions = Functions(
        [
            (Function::Speech, Engine::Server),
            (Function::Meetings, Engine::Device),
        ]
        .into(),
    );
    let k = rig_with(
        c,
        Fake::new(EngineKind::Local),
        Fake::new(EngineKind::Remote),
    );
    k.router.start_session(SessionConfig::default()).unwrap();
    assert_eq!(route(&dictate(&k.router)).engine, "local");
    assert_eq!(k.remote.starts(), 0);
}
