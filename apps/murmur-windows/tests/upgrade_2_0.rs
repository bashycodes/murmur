//! The 1.x → 2.0 upgrade (D181): a `prefs.json` as 1.16.x wrote it
//! (synthetic values) loads, gets each function's engine (D177) and saves
//! with nothing lost; no function lands on OpenRouter without its key and
//! consent; a fresh install starts with every function set and a config
//! the router takes; a 1.x plugins export imports.

use murmur_core::actions::VoiceActions;
use murmur_core::engines::{Engine, Function};
use murmur_router::RouterConfig;
use murmur_windows::dev_settings::BuildCaps;
use murmur_windows::functions::{self, WINDOWS};
use murmur_windows::prefs::Prefs;
use serde_json::{json, Value};
use std::path::PathBuf;

const ALL: BuildCaps = BuildCaps {
    local: true,
    remote: true,
    cloud: true,
};

const PLUGINS: &str =
    include_str!("../../../crates/murmur-core/fixtures/plugins/windows_voice_actions.json");

fn tmp(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "murmur-win-2-0-{tag}-{}-{:?}.json",
        std::process::id(),
        std::thread::current().id()
    ))
}

/// Deep merge `over` into `base` (objects merge, anything else replaces).
fn merge(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                merge(b.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (b, o) => *b = o.clone(),
    }
}

/// A 1.16.x `prefs.json`: every field the shell saves (2.0 adds only
/// `developer.functions`, written once a function has an engine), set
/// up, with plugins, `over` laid on top.
fn v1(over: Value) -> Value {
    let mut j = serde_json::to_value(Prefs::default()).unwrap();
    j.as_object_mut().unwrap().remove("whats_new_2");
    assert!(
        j["developer"].get("functions").is_none(),
        "1.x had no functions"
    );
    merge(
        &mut j,
        &json!({
            "onboarded": true,
            "llm_enabled": true,
            "voice_actions": saved_plugins(),
        }),
    );
    merge(&mut j, &over);
    j
}

/// The fixture's plugins this build could have saved (a save refuses the
/// rest): which ones depends on the host (a `C:` script path is full only
/// on Windows) and the features (a client-only build has no webhooks).
fn saved_plugins() -> Value {
    let all: VoiceActions = serde_json::from_str(PLUGINS).unwrap();
    let items = all
        .items
        .into_iter()
        .filter(|a| {
            let one = VoiceActions {
                items: vec![a.clone()],
                ..Default::default()
            };
            murmur_windows::voice_actions::validate(&one).is_ok()
        })
        .collect();
    serde_json::to_value(VoiceActions { items, ..all }).unwrap()
}

/// Start 2.0 on `file` the way `app::run` does; the saved file back.
fn upgrade(tag: &str, file: &Value, or_key: bool) -> (Prefs, Value) {
    let path = tmp(tag);
    std::fs::write(&path, serde_json::to_string_pretty(file).unwrap()).unwrap();
    let (mut p, _) = Prefs::load(&path);
    assert!(functions::migrate(&mut p, ALL, or_key), "{tag}: migrated");
    p.save(&path).unwrap();
    let saved = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    (p, saved)
}

/// Every value of the 1.x file is still in the saved one, unchanged.
fn nothing_lost(at: &str, before: &Value, after: &Value) {
    match (before, after) {
        (Value::Object(b), Value::Object(a)) => {
            for (k, v) in b {
                let got = a.get(k).unwrap_or_else(|| panic!("{at}.{k} lost"));
                nothing_lost(&format!("{at}.{k}"), v, got);
            }
        }
        _ => assert_eq!(before, after, "{at} changed"),
    }
}

fn engines(p: &Prefs) -> Vec<(Function, Engine)> {
    WINDOWS
        .iter()
        .map(|f| {
            (
                *f,
                p.developer
                    .functions
                    .get(*f)
                    .expect("every function has a choice"),
            )
        })
        .collect()
}

/// The router takes the migrated config, and nothing is on OpenRouter
/// unless `or_ok` (key and consent).
fn router_takes(p: &Prefs, or_ok: bool) {
    let rc: RouterConfig = serde_json::from_value(p.developer.router_config_json(ALL, "")).unwrap();
    rc.validate().unwrap();
    if !or_ok {
        assert!(engines(p).iter().all(|(_, e)| *e != Engine::OpenRouter));
    }
}

fn consent() -> Value {
    json!({ "consent_host": "openrouter.ai", "consent_at_ms": 1_790_000_000_000u64 })
}

#[test]
fn everything_on_this_pc_stays_on_this_pc() {
    let file = v1(json!({
        "developer": {
            "allow_server": false, "allow_client": true, "allow_cloud": false,
            "route_order": ["client", "server", "cloud"],
            "cleanup_engines": [
                {"route": "local", "enabled": true},
                {"route": "server", "enabled": false},
                {"route": "cloud", "enabled": false}
            ],
            "meeting_routes": [
                {"route": "client", "enabled": true},
                {"route": "server", "enabled": false},
                {"route": "cloud", "enabled": false}
            ]
        },
        "read_aloud_voice": "voice-en-US"
    }));
    let (p, saved) = upgrade("local", &file, false);
    nothing_lost("prefs", &file, &saved);
    use Engine::Device;
    assert!(
        engines(&p).iter().all(|(_, e)| *e == Device),
        "{:?}",
        engines(&p)
    );
    router_takes(&p, false);
}

#[test]
fn your_server_and_openrouter_with_consent_keep_their_engines() {
    // Speech on the Murmur server (it reads Hebrew itself), AI cleanup and the
    // other text functions on OpenRouter, consents given, key saved.
    let file = v1(json!({
        "developer": {
            "allow_server": true, "allow_client": true, "allow_cloud": true,
            "route_order": ["server", "cloud", "client"],
            "server": { "host": "homebox", "port": 7313 },
            "cleanup_engines": [
                {"route": "cloud", "enabled": true},
                {"route": "server", "enabled": true},
                {"route": "local", "enabled": false}
            ],
            "command_route": "openrouter",
            "cloud": { "openrouter": { "stt": consent(), "cleanup": consent() } }
        },
        "hebrew_model": "none"
    }));
    let (p, saved) = upgrade("server-or", &file, true);
    nothing_lost("prefs", &file, &saved);
    use Engine::*;
    use Function::*;
    assert_eq!(
        engines(&p),
        vec![
            (Speech, Server),
            (Meetings, Server),
            (Cleanup, OpenRouter),
            (Commands, OpenRouter),
            (Translate, OpenRouter),
            (ReadAloud, Server),
            (Summaries, OpenRouter),
        ]
    );
    router_takes(&p, true);
}

#[test]
fn openrouter_without_consent_or_key_never_gets_a_function() {
    let over = json!({
        "developer": {
            "allow_server": true, "allow_client": true, "allow_cloud": true,
            "route_order": ["cloud", "server", "client"],
            "server": { "host": "homebox", "port": 7313 },
            "cleanup_engines": [
                {"route": "cloud", "enabled": true},
                {"route": "server", "enabled": true},
                {"route": "local", "enabled": true}
            ],
            "command_route": "openrouter"
        }
    });
    // Key saved, no consent; then consent given but no key.
    let no_consent = v1(over.clone());
    let mut no_key = v1(over);
    merge(
        &mut no_key,
        &json!({"developer": {"cloud": {"openrouter": {"stt": consent(), "cleanup": consent()}}}}),
    );
    for (tag, file, key) in [("no-consent", no_consent, true), ("no-key", no_key, false)] {
        let (p, saved) = upgrade(tag, &file, key);
        nothing_lost("prefs", &file, &saved);
        let f = &p.developer.functions;
        assert_eq!(f.get(Function::Speech), Some(Engine::Server), "{tag}");
        assert_eq!(f.get(Function::Cleanup), Some(Engine::Server), "{tag}");
        assert_eq!(f.get(Function::Commands), Some(Engine::Device), "{tag}");
        router_takes(&p, false);
    }
}

#[test]
fn a_fresh_install_starts_with_every_function_set() {
    let path = tmp("fresh");
    let _ = std::fs::remove_file(&path);
    let (mut p, _) = Prefs::load(&path);
    assert!(!p.whats_new_2, "a fresh install has nothing new to show");
    functions::migrate(&mut p, ALL, false);
    assert_eq!(engines(&p).len(), WINDOWS.len());
    router_takes(&p, false);
}

#[test]
fn whats_new_shows_once_after_an_upgrade() {
    let (p, saved) = upgrade("whats-new", &v1(json!({})), false);
    assert!(p.whats_new_2, "a 1.x file has not seen it");
    assert_eq!(saved["whats_new_2"], json!(true), "until dismissed");
    let mut seen = p.clone();
    seen.whats_new_2 = false;
    let back: Prefs = serde_json::from_value(serde_json::to_value(&seen).unwrap()).unwrap();
    assert!(!back.whats_new_2, "dismissed stays dismissed");
}

#[test]
fn a_1x_plugins_export_imports_into_2_0() {
    use murmur_core::plugins_file;
    // As 1.x exported it (D155, unchanged in 2.0): format version 1, the
    // block as stored.
    let file = json!({
        "format": "murmur-plugins",
        "version": 1,
        "voice_actions": serde_json::from_str::<Value>(PLUGINS).unwrap(),
    });
    let incoming = plugins_file::read(&file.to_string()).unwrap();
    assert!(!incoming.items.is_empty());
    // Into an upgraded 2.0 install that already holds them, and a fresh one.
    let (mut upgraded, _) = upgrade("plugins", &v1(json!({})), false);
    let before: Vec<String> = upgraded
        .voice_actions
        .items
        .iter()
        .map(|a| a.id.clone())
        .collect();
    upgraded
        .import_plugins(&incoming, &Default::default())
        .unwrap();
    let mut fresh = Prefs::default();
    fresh
        .import_plugins(&incoming, &Default::default())
        .unwrap();
    let ids = |p: &Prefs| {
        p.voice_actions
            .items
            .iter()
            .map(|a| a.id.clone())
            .collect::<Vec<_>>()
    };
    let file_ids: Vec<String> = incoming.items.iter().map(|a| a.id.clone()).collect();
    // The saved ones are updated, never doubled. What else the import adds
    // depends on the host and the features (see `saved_plugins`).
    let after = ids(&upgraded);
    assert!(before.iter().all(|i| after.contains(i)));
    let mut unique = after.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), after.len(), "nothing doubled");
    assert!(ids(&upgraded).iter().all(|i| file_ids.contains(i)));
    assert!(!fresh.voice_actions.items.is_empty());
    assert!(ids(&fresh).iter().all(|i| file_ids.contains(i)));
}
