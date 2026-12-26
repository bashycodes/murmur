//! Router JSON fixtures shared with the shells (Android `RouterJsonTest`
//! parses the same files; Windows prefs serialise to `router_config_*`).
//! Every file parses into its type and re-serialises to the same JSON.
//! Regenerate: `MURMUR_REGEN_FIXTURES=1 cargo test -p murmur-router --test fixtures`.

use std::path::PathBuf;
use std::sync::Arc;

use murmur_core::asr::MockAsr;
use murmur_core::MurmurCore;
use murmur_router::*;
use serde_json::Value;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn server() -> ServerConfig {
    ServerConfig {
        host: "100.64.0.10".into(),
        token: "dev-token-0123456789abcdef".into(),
        ..Default::default()
    }
}

fn configs() -> Vec<(&'static str, RouterConfig)> {
    vec![
        ("router_config_default", RouterConfig::default()),
        (
            "router_config_hybrid",
            RouterConfig {
                server: server(),
                ..Default::default()
            },
        ),
        (
            "router_config_remote_only",
            RouterConfig {
                allow_client: false,
                keep_local_warm: false,
                server: ServerConfig {
                    host: "murmur.example.com".into(),
                    port: 443,
                    tls: true,
                    tls_pin_sha256: Some(
                        "3f2a9c0b7e4d1f6a8b5c2e9d0a7f4b1c6e3d8a5f2b9c0e7d4a1f6b3c8e5d2a9f".into(),
                    ),
                    connect_timeout_ms: 1500,
                    ..server()
                },
                ..Default::default()
            },
        ),
        (
            "router_config_local_only",
            RouterConfig {
                allow_server: false,
                prefer: Prefer::Client,
                ..Default::default()
            },
        ),
        ("router_config_command", command_config()),
    ]
}

/// D126: the server cleans dictation (this device and the cloud switched
/// off), commands go to the user's own AI server (set up, no consent
/// recorded: D121) while OpenRouter stays the Cloud provider. Android's
/// `RouterJsonTest` serialises to it; `tests/command_route.rs` runs it.
fn command_config() -> RouterConfig {
    let mut c = RouterConfig {
        server: server(),
        cleanup_order: vec![
            CleanupRoute::Server,
            CleanupRoute::Local,
            CleanupRoute::Cloud,
        ],
        cleanup_off: vec![CleanupRoute::Local, CleanupRoute::Cloud],
        command_route: CommandRoute::OwnServer,
        ..Default::default()
    };
    c.cloud.custom_cleanup = CustomCleanupConfig {
        base_url: "http://ai.example:4000".into(),
        model: "example-chat-model".into(),
        ..Default::default()
    };
    c
}

/// D18/D28: a hybrid config with OpenRouter STT and cloud cleanup enabled
/// and consented (no key: keys never appear in config JSON). Schema 2.
fn cloud_config() -> RouterConfig {
    let mut o = OpenRouterConfig::default();
    o.stt.consent_host = "openrouter.ai".into();
    o.stt.consent_at_ms = 1_792_540_800_000;
    o.cleanup.consent_host = "openrouter.ai".into();
    o.cleanup.consent_at_ms = 1_792_540_900_000;
    RouterConfig {
        server: server(),
        allow_cloud: true,
        order: vec![Route::Cloud, Route::Server, Route::Client],
        allow_cloud_cleanup: true,
        cleanup_order: vec![CleanupRoute::Cloud, CleanupRoute::Local],
        cloud: CloudConfig {
            openrouter: o,
            monthly_budget_usd: Some(Usd(5.0)),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn cloud_route() -> RouteInfo {
    RouteInfo {
        engine: "cloud".into(),
        provider: Some("openrouter".into()),
        model: Some("openai/whisper-large-v3-turbo".into()),
        billed_audio_ms: Some(1000),
        cost_usd: Some(Usd(0.000011)),
        cost_estimated: Some(false),
        llm_engine: Some("cloud".into()),
        llm_model: Some("meta-llama/llama-3.3-70b-instruct".into()),
        llm_cost_usd: Some(Usd(0.0007)),
        // D30: AI cleanup's answer was used.
        cleanup_route: Some("cloud".into()),
        ..Default::default()
    }
}

fn capabilities() -> Vec<(&'static str, Capabilities)> {
    let base = Capabilities {
        proto: 1,
        core_version: "0.1.0".into(),
        ..Default::default()
    };
    vec![
        (
            "capabilities_local",
            Capabilities {
                local: true,
                asr_engines: vec!["whisper".into()],
                llm: true,
                ..base.clone()
            },
        ),
        (
            "capabilities_hybrid",
            Capabilities {
                local: true,
                remote: true,
                asr_engines: vec!["whisper".into(), "parakeet".into()],
                llm: true,
                ..base.clone()
            },
        ),
        (
            "capabilities_remote",
            Capabilities {
                remote: true,
                ..base
            },
        ),
    ]
}

fn health_ok() -> HealthReport {
    HealthReport {
        ok: true,
        engine: EngineKind::Remote,
        server: Some("100.64.0.10:7313".into()),
        rtt_ms: Some(Rtt {
            min: 3,
            median: 4,
            max: 6,
        }),
        server_version: Some("murmur-server 0.1.0".into()),
        server_core: Some("0.1.0".into()),
        postprocess_rev: Some("2026-10-21.1".into()),
        postprocess_match: Some(true),
        proto: Some(1),
        asr_backend: Some("parakeet".into()),
        asr_model: Some("sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8".into()),
        llm: Some(false),
        workers: Some(1),
        busy: Some(0),
        checked_at_ms: 1_792_540_800_000,
        ..Default::default()
    }
}

/// D98: a newer server's probe names its models (an older one omits `models`).
fn health_ok_models() -> HealthReport {
    let m = |id: &str, title: &str| murmur_protocol::ServerModel {
        id: id.into(),
        title: title.into(),
    };
    HealthReport {
        llm: Some(true),
        models: murmur_protocol::ServerModels {
            cleanup: Some(m("qwen2.5-1.5b-instruct-q4_k_m", "Qwen 2.5 1.5B (cleanup)")),
            speech: Some(m(
                "parakeet-unified-en-0.6b-int8",
                "parakeet-unified-en-0.6b-int8",
            )),
            languages: [("he".to_string(), m("zipformer-he", "Hebrew (zipformer)"))].into(),
            ..Default::default()
        },
        ..health_ok()
    }
}

fn health_auth_failed() -> HealthReport {
    HealthReport {
        ok: false,
        engine: EngineKind::Remote,
        error: Some("auth_failed".into()),
        message: Some("server rejected the Murmur key (HTTP 401)".into()),
        server: Some("100.64.0.10:7313".into()),
        checked_at_ms: 1_792_540_800_000,
        ..Default::default()
    }
}

fn result(route: RouteInfo) -> CommitResult {
    let core = MurmurCore::from_engines(
        Arc::new(MockAsr::new("ask not what your country can do")),
        None,
    );
    core.start_session(SessionConfig::default()).unwrap();
    let pcm: Vec<i16> = (0..16_000)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    core.push_audio(&pcm);
    let mut r = core.commit();
    r.timings = murmur_core::Timings {
        audio_ms: 1000,
        asr_ms: 310,
        llm_ms: 0,
        postprocess_ms: 0,
        total_ms: 330,
        dropped_samples: 0,
        asr_audio_ms: 1000,
        ..Default::default()
    };
    r.route = Some(route);
    r
}

fn remote_route() -> RouteInfo {
    RouteInfo {
        engine: "remote".into(),
        fallback: None,
        server: Some("100.64.0.10:7313".into()),
        rtt_ms: Some(4),
        queue_ms: Some(0),
        server_core: Some("0.1.0".into()),
        ..Default::default()
    }
}

fn fallback_route() -> RouteInfo {
    RouteInfo {
        engine: "local".into(),
        fallback: Some("connect_failed".into()),
        server: Some("100.64.0.10:7313".into()),
        ..Default::default()
    }
}

fn route_status() -> RouteStatus {
    RouteStatus {
        last: Some(fallback_route()),
        circuit: CircuitStatus {
            open: true,
            reason: Some("connect_failed".into()),
            retry_in_ms: Some(4200),
            until_config_change: false,
        },
        health: Some(health_ok()),
        cloud_circuit: None,
        last_diag: None,
        cleanup_circuit: None,
    }
}

#[allow(clippy::vec_init_then_push)]
fn cloud_fixtures() -> Vec<(String, Value)> {
    let mut v: Vec<(String, Value)> = Vec::new();
    v.push((
        "router_config_cloud".into(),
        serde_json::to_value(cloud_config()).unwrap(),
    ));
    v.push((
        "commit_result_cloud".into(),
        serde_json::to_value(result(cloud_route())).unwrap(),
    ));
    v.push((
        "route_status_cloud".into(),
        serde_json::to_value(RouteStatus {
            last: Some(RouteInfo {
                engine: "local".into(),
                fallback: Some("auth_failed".into()),
                ..Default::default()
            }),
            cloud_circuit: Some(CircuitStatus {
                open: true,
                reason: Some("auth_failed".into()),
                retry_in_ms: None,
                until_config_change: true,
            }),
            ..Default::default()
        })
        .unwrap(),
    ));
    v.push((
        "health_cloud_ok".into(),
        serde_json::to_value(HealthReport {
            ok: true,
            engine: EngineKind::Cloud,
            provider: Some("openrouter".into()),
            model: Some("openai/whisper-large-v3-turbo".into()),
            transcript: Some("And so, my fellow Americans,".into()),
            latency_ms: Some(820),
            cost_usd: Some(Usd(0.000225)),
            checked_at_ms: 1_792_540_800_000,
            ..Default::default()
        })
        .unwrap(),
    ));
    v.push((
        "cloud_capabilities".into(),
        serde_json::to_value(CloudCapabilities {
            cloud: true,
            adapters: murmur_router::cloud::ADAPTERS
                .iter()
                .map(|s| s.to_string())
                .collect(),
        })
        .unwrap(),
    ));
    v.push((
        "cloud_usage".into(),
        serde_json::to_value(CloudUsage {
            month: "2026-10".into(),
            providers: vec![
                ProviderUsage {
                    provider_id: "openrouter".into(),
                    purpose: "stt".into(),
                    requests: 42,
                    billed_audio_ms: 312_000,
                    cost_usd: Usd(0.0234),
                    cost_estimated: false,
                },
                ProviderUsage {
                    provider_id: "openrouter".into(),
                    purpose: "cleanup".into(),
                    requests: 20,
                    billed_audio_ms: 0,
                    cost_usd: Usd(0.014),
                    cost_estimated: true,
                },
            ],
        })
        .unwrap(),
    ));
    v.push((
        "cleanup_status".into(),
        serde_json::to_value(CleanupStatus {
            supported: true,
            enabled: true,
            order: vec![
                CleanupRoute::Cloud,
                CleanupRoute::Local,
                CleanupRoute::Server,
            ],
            server_llm: Some(true),
            server_circuit: Some(CircuitStatus::default()),
            server_llm_model: None,
            server_ai_url: None,
            provider: Default::default(),
            host: String::new(),
            consent: true,
            blocked: None,
            circuit: Some(CircuitStatus::default()),
            model: "meta-llama/llama-3.3-70b-instruct".into(),
            timeout_ms: 2500,
            last: Some(CleanUsage {
                engine: Some("cloud".into()),
                model: Some("meta-llama/llama-3.3-70b-instruct".into()),
                cost_usd: Some(Usd(0.0007)),
                cost_estimated: false,
                generation_id: Some("gen-0000000000-fixture".into()),
                ttft_ms: Some(310),
                latency_ms: Some(640),
                ..Default::default()
            }),
            month_cost_usd: Usd(0.014),
            custom_month_cost_usd: Usd(0.0),
        })
        .unwrap(),
    ));
    v
}

fn all() -> Vec<(String, Value)> {
    let mut v: Vec<(String, Value)> = Vec::new();
    for (n, c) in configs() {
        v.push((n.into(), serde_json::to_value(c).unwrap()));
    }
    for (n, c) in capabilities() {
        v.push((n.into(), serde_json::to_value(c).unwrap()));
    }
    v.push((
        "health_ok".into(),
        serde_json::to_value(health_ok()).unwrap(),
    ));
    v.push((
        "health_ok_models".into(),
        serde_json::to_value(health_ok_models()).unwrap(),
    ));
    v.push((
        "health_auth_failed".into(),
        serde_json::to_value(health_auth_failed()).unwrap(),
    ));
    v.push((
        "route_status".into(),
        serde_json::to_value(route_status()).unwrap(),
    ));
    v.push((
        "commit_result_remote".into(),
        serde_json::to_value(result(remote_route())).unwrap(),
    ));
    v.push((
        "commit_result_fallback".into(),
        serde_json::to_value(result(fallback_route())).unwrap(),
    ));
    v.extend(cloud_fixtures());
    v.extend(live_route_fixtures());
    v
}

/// 2026-10-22: the live route (`Router::start_session_info`, `Router::poll`).
fn live_route_fixtures() -> Vec<(String, Value)> {
    let cloud = SessionRoute {
        engine: EngineKind::Cloud,
        provider: Some("openrouter".into()),
        model: Some("openai/whisper-large-v3-turbo".into()),
        ..Default::default()
    };
    let remote = SessionRoute {
        engine: EngineKind::Remote,
        server: Some("100.64.0.10:7313".into()),
        ..Default::default()
    };
    vec![
        (
            "start_info_remote".into(),
            serde_json::to_value(StartInfo {
                queued: false,
                route: Some(remote),
                ..Default::default()
            })
            .unwrap(),
        ),
        (
            "poll_cloud".into(),
            serde_json::to_value(RouterPoll {
                session: SessionPoll {
                    partial: Some("ask not what".into()),
                    endpoint_reached: false,
                    speech_ms: 1200,
                    trailing_silence_ms: 300,
                    ..Default::default()
                },
                route: Some(cloud),
                ..Default::default()
            })
            .unwrap(),
        ),
        (
            "poll_fallback".into(),
            serde_json::to_value(RouterPoll {
                session: SessionPoll {
                    partial: None,
                    endpoint_reached: true,
                    speech_ms: 2400,
                    trailing_silence_ms: 2000,
                    ..Default::default()
                },
                route: Some(SessionRoute {
                    engine: EngineKind::Local,
                    fallback: Some("disconnected".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .unwrap(),
        ),
        (
            "poll_idle".into(),
            serde_json::to_value(RouterPoll::default()).unwrap(),
        ),
        // D24: server unreachable, phone model loading on demand.
        (
            "poll_loading".into(),
            serde_json::to_value(RouterPoll {
                session: SessionPoll::default(),
                route: Some(SessionRoute {
                    engine: EngineKind::Local,
                    fallback: Some("connect_failed".into()),
                    ..Default::default()
                }),
                loading: true,
            })
            .unwrap(),
        ),
        (
            "start_info_loading".into(),
            serde_json::to_value(StartInfo {
                queued: false,
                route: Some(SessionRoute {
                    engine: EngineKind::Local,
                    fallback: Some("connect_failed".into()),
                    ..Default::default()
                }),
                loading: true,
            })
            .unwrap(),
        ),
        (
            "route_status_diag".into(),
            serde_json::to_value(RouteStatus {
                last_diag: Some(RouteDiag {
                    connect_ms: Some(2503),
                    local_cold: true,
                    local_load_ms: Some(1840),
                    local_load_error: None,
                }),
                ..route_status()
            })
            .unwrap(),
        ),
    ]
}

#[test]
fn canonical_values_equal_fixtures() {
    for (name, v) in all() {
        let p = dir().join(format!("{name}.json"));
        if std::env::var_os("MURMUR_REGEN_FIXTURES").is_some() {
            std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
            continue;
        }
        let disk: Value = serde_json::from_str(
            &std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{name}: {e}")),
        )
        .unwrap();
        assert_eq!(disk, v, "fixture {name}");
    }
}

fn round_trip<T: serde::de::DeserializeOwned + serde::Serialize>(v: &Value) -> Value {
    serde_json::to_value(serde_json::from_value::<T>(v.clone()).unwrap()).unwrap()
}

#[test]
fn every_fixture_parses_and_round_trips() {
    let mut n = 0;
    for e in std::fs::read_dir(dir()).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            continue; // migration/ (tests/migration.rs)
        }
        let name = p.file_stem().unwrap().to_str().unwrap().to_string();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let back = match name.as_str() {
            "cloud_capabilities" => round_trip::<CloudCapabilities>(&v),
            "cloud_usage" => round_trip::<CloudUsage>(&v),
            "cleanup_status" => round_trip::<CleanupStatus>(&v),
            _ => match name.split('_').next().unwrap() {
                "router" => round_trip::<RouterConfig>(&v),
                "capabilities" => round_trip::<Capabilities>(&v),
                "health" => round_trip::<HealthReport>(&v),
                "route" => round_trip::<RouteStatus>(&v),
                "commit" => round_trip::<CommitResult>(&v),
                "start" => round_trip::<StartInfo>(&v),
                "poll" => round_trip::<RouterPoll>(&v),
                other => panic!("unknown fixture kind {other} ({name})"),
            },
        };
        assert_eq!(back, v, "{name}");
        n += 1;
    }
    assert_eq!(n, 28);
}

#[test]
fn configs_validate_and_partial_json_gets_defaults() {
    for (n, c) in configs() {
        assert!(c.validate().is_ok(), "{n}");
    }
    assert_eq!(cloud_config().validate(), Ok(()));
    let c: RouterConfig = serde_json::from_str(r#"{"server":{"host":"desktop"}}"#).unwrap();
    assert!(c.allow_server && c.allow_client && c.keep_local_warm);
    assert_eq!(c.prefer, Prefer::Server);
    assert_eq!(c.server.port, 7313);
    assert_eq!(c.server.connect_timeout_ms, DEFAULT_CONNECT_TIMEOUT_MS);
    assert_eq!(DEFAULT_CONNECT_TIMEOUT_MS, 2500);
    assert_eq!(c.server.commit_timeout_base_ms, 3000);
    assert_eq!(c.server.health_ttl_s, 30);
    let c: RouterConfig = serde_json::from_str(r#"{"prefer":"client","unknown":1}"#).unwrap();
    assert_eq!(c.prefer, Prefer::Client);
}

#[test]
fn router_produces_fixture_shaped_json() {
    let r = Router::new(RouterConfig::default(), None, None);
    let caps = serde_json::to_value(r.capabilities()).unwrap();
    let want: Value = serde_json::from_str(
        &std::fs::read_to_string(dir().join("capabilities_remote.json")).unwrap(),
    )
    .unwrap();
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&caps), keys(&want));
    let st = serde_json::to_value(r.route_status()).unwrap();
    assert!(st.get("circuit").is_some() && st.get("last").is_some());
}
