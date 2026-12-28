//! Toggle matrix (§4): allow_server × allow_client × server state, through
//! the real router, murmur-remote client and an in-process murmur-server.
//! MockAsr records the samples it was given, so loss is measurable.
//! Naming: matrix_<server>_<client>_<state>_<expectation>.

use std::sync::Arc;
use std::time::{Duration, Instant};

use murmur_contract_tests::*;
use murmur_core::asr::MockAsr;
use murmur_core::config::{FieldContext, SessionConfig};
use murmur_core::{CommitResult, CommitStatus, MurmurCore};
use murmur_router::{Backend, Prefer, Router, RouterConfig, RouterError};

const TEXT: &str = "hello world";
const AUDIO_MS: usize = 2000;

struct Rig {
    server: TestServer,
    asr: Arc<MockAsr>,
    router: Router,
}

fn local() -> (Arc<MockAsr>, Arc<MurmurCore>) {
    let asr = Arc::new(MockAsr::new(TEXT));
    (asr.clone(), Arc::new(MurmurCore::from_engines(asr, None)))
}

fn rig_cfg(server_on: bool, client_on: bool, tweak: impl FnOnce(&mut RouterConfig)) -> Rig {
    let server = spawn_mock_server(TEXT);
    let (asr, core) = local();
    let mut cfg = router_config(server.addr(), server_on, client_on);
    cfg.server.commit_timeout_base_ms = 500;
    tweak(&mut cfg);
    let router = hybrid_router(cfg, Some(core));
    Rig {
        server,
        asr,
        router,
    }
}

fn rig(server_on: bool, client_on: bool) -> Rig {
    rig_cfg(server_on, client_on, |_| {})
}

/// VAD off so MockAsr sees every pushed sample; no LLM budget in the
/// commit deadline.
fn session() -> SessionConfig {
    SessionConfig {
        vad: false,
        llm_timeout_ms: 0,
        ..Default::default()
    }
}

/// Start, push AUDIO_MS at a fast pace (calling `mid` halfway), commit.
fn dictate_with(r: &Router, mid: impl FnOnce()) -> (Result<(), RouterError>, CommitResult) {
    let started = r.start_session(session());
    let pcm = speech(AUDIO_MS);
    let half = pcm.len() / 2;
    let mut mid = Some(mid);
    for (i, c) in pcm.chunks(FRAME).enumerate() {
        if i * FRAME >= half {
            if let Some(f) = mid.take() {
                f();
            }
        }
        r.push_audio(c);
        std::thread::sleep(Duration::from_millis(2));
    }
    r.set_context(FieldContext {
        app_id: "notepad".into(),
        ..Default::default()
    });
    (started, r.commit())
}

fn dictate(r: &Router) -> (Result<(), RouterError>, CommitResult) {
    dictate_with(r, || {})
}

fn engine(r: &CommitResult) -> (String, Option<String>) {
    let rt = r.route.clone().expect("route");
    (rt.engine, rt.fallback)
}

fn remote_ok(r: &CommitResult) {
    assert_eq!(engine(r), ("remote".into(), None), "{r:?}");
    assert_eq!(r.status, CommitStatus::RawTranscript);
}

/// The result a failure-free local run gives.
fn reference() -> CommitResult {
    let (_, core) = local();
    let r = Router::new(
        RouterConfig {
            allow_server: false,
            ..Default::default()
        },
        Some(core as Arc<dyn Backend>),
        None,
    );
    dictate(&r).1
}

/// D171: the one engine failed; the error names it and this device's
/// engine never ran.
fn failed_naming(k_asr: &MockAsr, r: &CommitResult, engine_name: &str) {
    assert_eq!(r.status, CommitStatus::Error, "{r:?}");
    let e = r.error.as_deref().unwrap();
    assert!(
        e.contains(&format!("Speech to text is set to {engine_name}")),
        "{e}"
    );
    assert_eq!(k_asr.calls(), 0, "local ASR never ran");
}

fn full_audio_reached_local(k: &Rig, r: &CommitResult) {
    assert_eq!(
        k.asr.last_len(),
        AUDIO_MS * 16,
        "local ASR saw every sample"
    );
    assert_eq!(r.timings.dropped_samples, 0);
    assert_eq!(normalize(r), normalize(&reference()));
}

// ---- both allowed ---------------------------------------------------------

#[test]
fn matrix_on_on_up_uses_remote() {
    let k = rig(true, true);
    let (s, r) = dictate(&k.router);
    s.unwrap();
    remote_ok(&r);
    assert_eq!(k.asr.calls(), 0, "local ASR never ran");
    assert_eq!(normalize(&r), normalize(&reference()));
    let rt = r.route.unwrap();
    assert_eq!(rt.server.unwrap(), k.server.addr().to_string());
    assert!(rt.rtt_ms.is_some() && rt.server_core.is_some());
}

#[test]
fn matrix_on_on_down_fails_naming_the_server() {
    let k = rig(true, true);
    k.server.kill();
    let t = Instant::now();
    let (s, r) = dictate(&k.router);
    assert!(
        t.elapsed() < Duration::from_secs(3),
        "start ≤ connect_timeout"
    );
    assert_eq!(s.unwrap_err().kind(), "server_unavailable");
    assert_eq!(engine(&r), ("remote".into(), Some("connect_failed".into())));
    failed_naming(&k.asr, &r, "the Murmur server");
}

#[test]
fn matrix_on_on_stalls_commit_times_out_naming_the_server() {
    let k = rig(true, true);
    k.server.stall_commits(true);
    let t = Instant::now();
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r).1.as_deref(), Some("timeout"));
    failed_naming(&k.asr, &r, "the Murmur server, which took too long");
    // Deadline = 500 base + 0.3 × 2000 ms audio + 0 LLM = 1.1 s, plus pushes.
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

#[test]
fn matrix_on_on_dies_mid_session_fails_naming_the_server() {
    let k = rig(true, true);
    let (_, r) = dictate_with(&k.router, || k.server.kill());
    assert_eq!(engine(&r).1.as_deref(), Some("disconnected"));
    failed_naming(&k.asr, &r, "the Murmur server");
}

#[test]
fn matrix_on_on_bad_token_auth_failed_not_retried() {
    let k = rig_cfg(true, true, |c| {
        c.server.token = "wrong-token-0123456789".into()
    });
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r), ("remote".into(), Some("auth_failed".into())));
    failed_naming(&k.asr, &r, "the Murmur server, which refused the key");
    let conns = k.server.connections();
    assert_eq!(conns, 1);
    let (s, _) = dictate(&k.router);
    assert!(s.is_err());
    assert_eq!(
        k.server.connections(),
        conns,
        "second session opens no connection"
    );
    let st = k.router.route_status();
    assert!(st.circuit.open && st.circuit.until_config_change);
    // Fixing the token closes the circuit.
    let mut cfg = k.router.config();
    cfg.server.token = TOKEN.into();
    k.router.update_config(cfg);
    remote_ok(&dictate(&k.router).1);
}

/// D227: the key is revoked while the app keeps its connection open. The
/// next dictation says the key was refused, and nothing reconnects after it.
#[test]
fn matrix_on_on_key_revoked_between_dictations_is_auth_failed() {
    let k = rig(true, true);
    remote_ok(&dictate(&k.router).1);
    k.server.keys().revoke("owner", true).unwrap();
    std::thread::sleep(murmur_server::keys::RECHECK * 2);
    assert_eq!(k.server.connections(), 1, "nobody reconnected by itself");
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r), ("remote".into(), Some("auth_failed".into())));
    failed_naming(&k.asr, &r, "the Murmur server, which refused the key");
    assert!(dictate(&k.router).0.is_err() && !k.router.prewarm());
    assert_eq!(k.server.connections(), 2, "asked once, then not again");
}

/// D227: revoked in the middle of a dictation: that one still comes out. One
/// that runs into the server's limit says why it stopped.
#[test]
fn matrix_on_on_key_revoked_mid_dictation() {
    let revoke = |k: &Rig| {
        k.server.keys().revoke("owner", true).unwrap();
        std::thread::sleep(murmur_server::keys::RECHECK * 2);
    };
    let k = rig(true, true);
    remote_ok(&dictate_with(&k.router, || revoke(&k)).1);
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r).1.as_deref(), Some("auth_failed"));

    let mut cfg = server_cfg(mock_model(TEXT));
    cfg.max_session_s = 1;
    let server = spawn_server(cfg);
    let (asr, core) = local();
    let router = hybrid_router(router_config(server.addr(), true, true), Some(core));
    let k = Rig {
        server,
        asr,
        router,
    };
    let (_, r) = dictate_with(&k.router, || revoke(&k));
    assert_eq!(engine(&r).1.as_deref(), Some("auth_failed"), "{r:?}");
    failed_naming(&k.asr, &r, "the Murmur server, which refused the key");
}

/// Nothing about these dictations says the server is down.
fn still_up(k: &Rig, r: &CommitResult, why: &str) {
    assert_eq!(r.status, CommitStatus::Error, "{r:?}");
    assert!(r.error.as_deref().unwrap().contains(why), "{r:?}");
    let st = k.router.route_status();
    assert!(!st.circuit.open, "{st:?}");
    assert!(st.health.as_ref().is_none_or(|h| h.ok), "{st:?}");
}

/// Every worker is busy until the deadline: the session only queued.
#[test]
fn a_queued_session_does_not_report_the_server_down() {
    let k = rig(true, false);
    assert!(k.router.probe_server().ok);
    k.server.set_busy(true);
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r).1.as_deref(), Some("busy"), "{r:?}");
    still_up(&k, &r, "is busy");
    k.server.set_busy(false);
    remote_ok(&dictate(&k.router).1);
}

/// The server ends a dictation over its limits (`too_large`, not fatal).
#[test]
fn a_dictation_over_the_limit_does_not_report_the_server_down() {
    let mut cfg = server_cfg(mock_model(TEXT));
    cfg.max_session_s = 1;
    let server = spawn_server(cfg);
    let (asr, core) = local();
    let router = hybrid_router(router_config(server.addr(), true, false), Some(core));
    let k = Rig {
        server,
        asr,
        router,
    };
    let (_, r) = dictate_with(&k.router, || {
        std::thread::sleep(Duration::from_millis(1200))
    });
    still_up(&k, &r, "failed (");
}

#[test]
fn matrix_on_on_prefer_client_uses_local() {
    let k = rig_cfg(true, true, |c| c.prefer = Prefer::Client);
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r), ("local".into(), None));
    assert_eq!(k.server.connections(), 0);
}

#[test]
fn matrix_on_on_prefer_client_local_not_ready_never_uses_remote() {
    let server = spawn_mock_server(TEXT);
    let mut cfg = router_config(server.addr(), true, true);
    cfg.prefer = Prefer::Client;
    let router = hybrid_router(cfg, None).with_local_capability(true);
    let (s, r) = dictate(&router);
    assert_eq!(s.unwrap_err(), RouterError::LocalNotReady);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(server.connections(), 0);
}

// ---- server only ------------------------------------------------------------

#[test]
fn matrix_on_off_up_uses_remote() {
    let k = rig(true, false);
    let (s, r) = dictate(&k.router);
    s.unwrap();
    remote_ok(&r);
    assert_eq!(k.asr.calls(), 0);
}

#[test]
fn matrix_on_off_down_is_error_server_unavailable() {
    let k = rig(true, false);
    k.server.kill();
    let (s, r) = dictate(&k.router);
    assert_eq!(s.unwrap_err().kind(), "server_unavailable");
    assert_eq!(r.status, CommitStatus::Error);
    assert!(r
        .error
        .as_deref()
        .unwrap()
        .starts_with("server_unavailable"));
    assert_eq!(engine(&r).1.as_deref(), Some("connect_failed"));
    assert_eq!(k.asr.calls(), 0);
}

#[test]
fn matrix_on_off_dies_mid_session_is_error() {
    let k = rig(true, false);
    let t = Instant::now();
    let (_, r) = dictate_with(&k.router, || k.server.kill());
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(engine(&r).1.as_deref(), Some("disconnected"));
    assert!(
        t.elapsed() < Duration::from_secs(3),
        "no hang past the deadline"
    );
    assert_eq!(k.asr.calls(), 0);
}

// ---- client only ------------------------------------------------------------

#[test]
fn matrix_off_on_up_never_connects() {
    let k = rig(false, true);
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r), ("local".into(), None));
    assert_eq!(k.server.connections(), 0);
    let _ = k.router.route_status();
    // Client-only build: no remote factory at all.
    let (_, core) = local();
    let r = Router::new(
        router_config(k.server.addr(), true, true),
        Some(core as Arc<dyn Backend>),
        None,
    );
    assert!(!r.capabilities().remote);
    assert_eq!(engine(&dictate(&r).1), ("local".into(), None));
    assert_eq!(k.server.connections(), 0);
}

#[test]
fn matrix_off_on_down_never_connects() {
    let k = rig(false, true);
    k.server.kill();
    let (s, r) = dictate(&k.router);
    s.unwrap();
    assert_eq!(engine(&r), ("local".into(), None));
    full_audio_reached_local(&k, &r);
    assert_eq!(k.server.connections(), 0);
}

// ---- nothing allowed --------------------------------------------------------

fn off_off(kill: bool) {
    let k = rig(false, false);
    if kill {
        k.server.kill();
    }
    let (s, r) = dictate(&k.router);
    assert_eq!(s.unwrap_err(), RouterError::NoEngineEnabled);
    assert_eq!(r.status, CommitStatus::Error);
    assert_eq!(k.server.connections(), 0);
    assert_eq!(k.asr.calls(), 0);
}

#[test]
fn matrix_off_off_start_fails_no_engine_enabled_up() {
    off_off(false);
}

#[test]
fn matrix_off_off_start_fails_no_engine_enabled_down() {
    off_off(true);
}

// ---- config changes and the address gate ------------------------------------

#[test]
fn matrix_update_config_applies_next_session() {
    let k = rig(true, true);
    k.router.start_session(session()).unwrap();
    k.router.push_audio(&speech(500));
    let mut cfg = k.router.config();
    cfg.allow_server = false;
    k.router.update_config(cfg);
    k.router.push_audio(&speech(500));
    let r = k.router.commit();
    assert_eq!(
        engine(&r).0,
        "remote",
        "the running session keeps its route"
    );
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r), ("local".into(), None));
}

#[test]
fn matrix_plaintext_public_host_is_dialled() {
    // D111: ws:// to a public address is not refused. TEST-NET-3 goes
    // nowhere, so the dial fails for the network's reasons and the
    // dictation fails naming the server (D171).
    let (_, core) = local();
    let mut cfg = RouterConfig::default();
    cfg.server.host = "203.0.113.5".into();
    cfg.server.token = TOKEN.into();
    cfg.server.connect_timeout_ms = 300;
    assert!(cfg.validate().is_ok());
    let r = hybrid_router(cfg, Some(core));
    let (_, res) = dictate(&r);
    assert_eq!(
        engine(&res),
        ("remote".into(), Some("connect_failed".into()))
    );
    assert_eq!(res.status, CommitStatus::Error);
    let h = r.probe_server();
    assert!(!h.ok);
    let m = h.message.unwrap();
    assert!(!m.contains("plaintext") && !m.contains("enable TLS"), "{m}");
}

#[test]
fn probe_server_reports_latency_and_server_info() {
    let k = rig(true, true);
    let h = k.router.probe_server();
    assert!(h.ok, "{h:?}");
    let rtt = h.rtt_ms.unwrap();
    assert!(rtt.min <= rtt.median && rtt.median <= rtt.max);
    assert_eq!(h.asr_backend.as_deref(), Some("mock"));
    assert_eq!(h.postprocess_match, Some(true));
    assert_eq!(h.proto, Some(1));
    assert!(k.router.route_status().health.unwrap().ok);
    let mut bad = k.router.config().server;
    bad.token = "nope-nope-nope-nope".into();
    let h = k.router.probe_config(&bad);
    assert_eq!(h.error.as_deref(), Some("auth_failed"));
}

#[test]
fn warm_connection_is_reused_across_sessions() {
    let k = rig(true, true);
    for _ in 0..3 {
        remote_ok(&dictate(&k.router).1);
    }
    assert_eq!(k.server.connections(), 1);
    assert_eq!(k.server.sessions(), 3);
}

// ---- cloud route (D18, docs/cloud-stt.md §3.2) ------------------------------

use murmur_cloud::testing::Reply;
use murmur_router::Route;
use std::sync::atomic::{AtomicU16, Ordering};

struct CloudRig {
    server: TestServer,
    asr: Arc<MockAsr>,
    router: Router,
    provider: MockCloud,
    status: Arc<AtomicU16>,
}

/// Real murmur-server + a mock provider answering `status` (200 = "hello
/// world" from the cloud) + a local MockAsr core.
fn cloud_rig(order: &[Route]) -> CloudRig {
    let server = spawn_mock_server(TEXT);
    let (asr, core) = local();
    let status = Arc::new(AtomicU16::new(200));
    let s2 = status.clone();
    let provider = mock_cloud(move |_, _| match s2.load(Ordering::SeqCst) {
        200 => Reply::json(
            200,
            serde_json::json!({"text": "cloud words", "language": "en"}),
        ),
        s => Reply::json(s, serde_json::json!({})),
    });
    let mut cfg = router_config(server.addr(), true, true);
    cfg.server.commit_timeout_base_ms = 500;
    let cfg = with_cloud(cfg, cloud_provider(), order);
    let router = cloud_router(cfg, Some(core));
    CloudRig {
        server,
        asr,
        router,
        provider,
        status,
    }
}

#[test]
fn matrix_cloud_first_uses_the_provider() {
    let k = cloud_rig(&[Route::Cloud, Route::Client]);
    let (s, r) = dictate(&k.router);
    s.unwrap();
    assert_eq!(engine(&r), ("cloud".into(), None));
    assert_eq!(r.asr_text, "cloud words");
    assert_eq!(k.asr.calls(), 0);
    assert_eq!(k.provider.count(), 1);
    assert_eq!(k.server.sessions(), 0, "server not involved");
}

#[test]
fn matrix_cloud_401_is_auth_failed_sticky_and_names_the_cloud() {
    let k = cloud_rig(&[Route::Cloud, Route::Client]);
    k.status.store(401, Ordering::SeqCst);
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r).1.as_deref(), Some("auth_failed"));
    failed_naming(&k.asr, &r, "OpenRouter, which refused the key");
    // Sticky: the provider is not asked again until the key changes.
    k.status.store(200, Ordering::SeqCst);
    let (s, _) = dictate(&k.router);
    assert!(s.is_err());
    assert_eq!(k.provider.count(), 1);
    k.router.set_cloud_key(
        CLOUD_ID,
        Some(murmur_router::SecretString::new("sk-another-key-000")),
    );
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r), ("cloud".into(), None));
}

#[test]
fn matrix_cloud_500_names_the_cloud() {
    let k = cloud_rig(&[Route::Cloud, Route::Client]);
    k.status.store(500, Ordering::SeqCst);
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r).1.as_deref(), Some("provider_error"));
    failed_naming(&k.asr, &r, "OpenRouter, which returned an error");
}

#[test]
fn matrix_cloud_server_down_never_uses_the_cloud() {
    let k = cloud_rig(&[Route::Server, Route::Cloud, Route::Client]);
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r), ("remote".into(), None));
    k.server.kill();
    k.router.reset_circuit();
    let (_, r) = dictate(&k.router);
    // A dead warm connection fails as `disconnected`, a fresh one as
    // `connect_failed`: either way the server is named and nothing else runs.
    failed_naming(&k.asr, &r, "the Murmur server");
    assert_eq!(k.provider.count(), 0);
}

#[test]
fn matrix_cloud_airplane_mode_names_the_cloud() {
    let k = cloud_rig(&[Route::Cloud, Route::Client]);
    // Provider unreachable: point the config at a closed port.
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = dead.local_addr().unwrap().port();
    drop(dead);
    k.provider
        .point_at(&format!("http://127.0.0.1:{port}/api/v1"));
    let (_, r) = dictate(&k.router);
    assert_eq!(engine(&r).1.as_deref(), Some("connect_failed"));
    failed_naming(&k.asr, &r, "OpenRouter, which can't be reached");
}
