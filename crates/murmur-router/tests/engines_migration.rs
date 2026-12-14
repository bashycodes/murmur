//! D167 golden tests: the engine each function gets from today's settings
//! (`RouterConfig::engine`), for the router JSON both shells send. Android's
//! shape is `DevSettings.toRouterConfigJson` (the full cleanup order, the
//! cloud's switch in `cleanup_off`); Windows' is `router_config_json`
//! (`apps/murmur-windows/tests/cleanup_order.rs` checks it from prefs).
//! All values are made up.

use murmur_router::*;
use serde_json::{json, Value};

const ROUTER_FUNCTIONS: [Function; 6] = [
    Function::Speech,
    Function::Cleanup,
    Function::Commands,
    Function::Translate,
    Function::Summaries,
    Function::Calls,
];

fn table(cfg: &RouterConfig, device_ai: bool) -> String {
    ROUTER_FUNCTIONS
        .iter()
        .map(|f| {
            let e = cfg.engine(*f, device_ai).map_or("-".to_string(), |e| {
                serde_json::to_value(e)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_string()
            });
            format!("{}={e}", serde_json::to_value(f).unwrap().as_str().unwrap())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn cfg(v: Value) -> RouterConfig {
    let c: RouterConfig = serde_json::from_value(v).unwrap();
    c.validate().unwrap();
    c
}

fn server() -> Value {
    json!({"host": "100.64.0.10", "port": 7313, "tls": false, "tls_pin_sha256": null,
           "token": "dev-token-0123456789abcdef", "connect_timeout_ms": 2500,
           "commit_timeout_base_ms": 3000, "health_ttl_s": 30})
}

fn own_ai(model: &str) -> Value {
    json!({"schema": 2, "cleanup_provider": "custom",
           "custom_cleanup": {"base_url": "http://ai.example:4000", "model": model,
                              "timeout_ms": 4000, "connect_timeout_ms": 1500}})
}

/// Android's defaults with a server: phone, server, cloud (cloud off).
fn android_default() -> Value {
    json!({"allow_server": true, "allow_client": true, "prefer": "server",
           "server": server(), "keep_local_warm": true,
           "allow_cloud_cleanup": false,
           "cleanup_order": ["local", "server", "cloud"], "cleanup_off": ["cloud"]})
}

#[test]
fn android_default_cleans_on_the_phone_when_its_model_is_on_else_the_server() {
    let c = cfg(android_default());
    // Translation keeps D90's order: the server before the phone's model.
    assert_eq!(
        table(&c, true),
        "speech=server cleanup=device commands=device translate=server summaries=device calls=device"
    );
    // No phone model: the server was the first that could clean, and is now
    // the only one; commands (never the server) have nothing.
    assert_eq!(
        table(&c, false),
        "speech=server cleanup=server commands=- translate=server summaries=server calls=device"
    );
}

#[test]
fn every_cleanup_engine_off_means_no_cleanup_engine() {
    let mut v = android_default();
    v["cleanup_off"] = json!(["local", "server", "cloud"]);
    assert_eq!(
        table(&cfg(v), true),
        "speech=server cleanup=- commands=- translate=- summaries=- calls=device"
    );
}

#[test]
fn an_unset_server_is_skipped_for_speech_and_cleanup() {
    let mut v = android_default();
    v["server"]["host"] = json!("");
    v["server"]["token"] = json!("");
    assert_eq!(
        table(&cfg(v), false),
        "speech=device cleanup=- commands=- translate=- summaries=- calls=device"
    );
}

#[test]
fn cloud_cleanup_first_with_the_own_ai_server_is_own_ai() {
    let mut v = android_default();
    v["allow_cloud_cleanup"] = json!(true);
    v["cleanup_order"] = json!(["cloud", "local", "server"]);
    v["cleanup_off"] = json!([]);
    v["cloud"] = own_ai("example-chat-model");
    assert_eq!(
        table(&cfg(v.clone()), true),
        "speech=server cleanup=own_ai commands=own_ai translate=own_ai summaries=own_ai calls=device"
    );
    // The own AI server without a model isn't set up: the next entry.
    v["cloud"] = own_ai("");
    assert_eq!(
        table(&cfg(v), true),
        "speech=server cleanup=device commands=device translate=server summaries=device calls=device"
    );
}

#[test]
fn speech_follows_the_route_order_and_the_allow_switches() {
    let mut v = android_default();
    v["allow_cloud"] = json!(true);
    v["order"] = json!(["cloud", "server", "client"]);
    v["cloud"] = json!({"schema": 2});
    assert_eq!(
        cfg(v.clone()).engine(Function::Speech, false),
        Some(Engine::OpenRouter)
    );
    v["allow_cloud"] = json!(false);
    v["allow_server"] = json!(false);
    assert_eq!(cfg(v).engine(Function::Speech, false), Some(Engine::Device));
}

#[test]
fn commands_on_one_engine_keep_it() {
    for (route, e) in [
        ("own_server", Engine::OwnAi),
        ("openrouter", Engine::OpenRouter),
        ("local", Engine::Device),
    ] {
        let mut v = android_default();
        v["command_route"] = json!(route);
        assert_eq!(cfg(v).engine(Function::Commands, false), Some(e), "{route}");
    }
}

#[test]
fn pre_d36_configs_have_no_single_cleanup_engine() {
    let c = RouterConfig::default();
    assert_eq!(c.engine(Function::Cleanup, true), None);
    assert!(c.cleanup_pre_d36());
}

#[test]
fn an_explicit_choice_wins_and_bad_ones_are_refused() {
    let mut v = android_default();
    v["functions"] = json!({"cleanup": "server", "commands": "local_magic"});
    let c = cfg(v.clone());
    assert_eq!(c.engine(Function::Cleanup, true), Some(Engine::Server));
    assert_eq!(c.effective_cleanup_order(), vec![CleanupRoute::Server]);
    // The unknown engine was dropped: commands keep their migrated engine,
    // which follows cleanup's (never the server: none).
    assert_eq!(c.engine(Function::Commands, true), None);
    v["functions"] = json!({"calls": "server"});
    let c: RouterConfig = serde_json::from_value(v.clone()).unwrap();
    assert!(c.validate().is_err());
    // D200: either cloud engine, whatever the stored provider.
    v["functions"] = json!({"cleanup": "own_ai"});
    let c: RouterConfig = serde_json::from_value(v).unwrap();
    assert!(c.validate().is_ok());
    assert_eq!(c.cloud_cleanup_engine(), Engine::OwnAi);
}

/// The shared fixtures (both shells parse them) as a golden table.
#[test]
fn shared_fixtures() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let mut got = Vec::new();
    for name in [
        "router_config_default",
        "router_config_hybrid",
        "router_config_local_only",
        "router_config_remote_only",
        "router_config_cloud",
        "router_config_command",
    ] {
        let s = std::fs::read_to_string(dir.join(format!("{name}.json"))).unwrap();
        let c: RouterConfig = serde_json::from_str(&s).unwrap();
        got.push(format!("{name}: {}", table(&c, false)));
    }
    assert_eq!(
        got.join("\n"),
        "router_config_default: speech=device cleanup=- commands=- translate=- summaries=- calls=device\n\
         router_config_hybrid: speech=server cleanup=- commands=- translate=- summaries=- calls=device\n\
         router_config_local_only: speech=device cleanup=- commands=- translate=- summaries=- calls=device\n\
         router_config_remote_only: speech=server cleanup=- commands=- translate=- summaries=- calls=device\n\
         router_config_cloud: speech=openrouter cleanup=openrouter commands=openrouter translate=openrouter summaries=openrouter calls=device\n\
         router_config_command: speech=server cleanup=server commands=own_ai translate=server summaries=server calls=device"
    );
}
