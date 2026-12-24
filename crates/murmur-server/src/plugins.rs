//! Plugins the apps can add from this server (`murmur_protocol::plugins`,
//! D224): the admin's plugins file, as an app exports it (D155). `GET
//! /v1/plugins` hands it to any active key, with an ETag. A catalogue: each
//! person picks what to add.
//!
//! The file (`plugins` in the config, else `MURMUR_PLUGINS`) is served by
//! [`crate::served_file`] and read strictly: an entry a plugin doesn't have
//! (so cloud consent as well), something that looks like an AI key, hidden
//! characters or a plugin no app can read is an error. It says which plugin
//! by its place and never holds a value from the file.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use murmur_core::plugins_file;
use murmur_protocol::plugins::{check_text, items, place, PATH_PLUGINS};
use serde_json::{json, Value};

use crate::served_file::{self, ServedFile};
use crate::AppState;

const WHAT: &str = "plugins";
/// Largest plugins file read; a client takes at most 1 MiB in one answer.
const MAX_FILE_BYTES: u64 = 256 * 1024;

// Every entry the apps save (`murmur_core::actions`, and D197's `env`).
const FILE: &[&str] = &["format", "version", "voice_actions"];
const BLOCK: &[&str] = &["v", "items"];
const PLUGIN: &[&str] = &[
    "id", "name", "enabled", "template", "use_when", "runs_on", "icon", "confirm", "trigger",
    "entry", "layout", "steps",
];
const TRIGGER: &[&str] = &["kind", "chord"];
const NODE: &[&str] = &["x", "y"];
const STEP: &[&str] = &[
    "id", "kind", "next", "url", "body", "path", "env", "action", "skip_ui", "prompt", "fields",
];
const FIELD: &[&str] = &["name", "hint", "contact"];

/// `v`'s first entry that isn't one of `known`.
fn unknown<'a>(v: &'a Value, known: &[&str]) -> Option<&'a str> {
    let mut names = v.as_object()?.keys().map(String::as_str);
    names.find(|k| !known.contains(k))
}

fn unknown_in_plugin(a: &Value) -> Option<&str> {
    let mut steps = a["steps"].as_array().into_iter().flatten();
    let mut nodes = a["layout"].as_object().into_iter().flat_map(|l| l.values());
    unknown(a, PLUGIN)
        .or_else(|| unknown(&a["trigger"], TRIGGER))
        .or_else(|| nodes.find_map(|n| unknown(n, NODE)))
        .or_else(|| {
            steps.find_map(|s| {
                let mut fields = s["fields"].as_array().into_iter().flatten();
                unknown(s, STEP).or_else(|| fields.find_map(|f| unknown(f, FIELD)))
            })
        })
}

/// `s` holds what looks like an AI provider's key: `sk-` (OpenRouter,
/// LiteLLM and most others) or another provider's mark, then a long word or
/// one with a digit.
fn holds_ai_key(s: &str) -> bool {
    ["sk-", "gsk_", "hf_", "xai-", "AIza"].iter().any(|mark| {
        s.match_indices(mark).any(|(i, _)| {
            let word = &s[i + mark.len()..];
            let in_key = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
            let word = &word[..word.find(|c| !in_key(c)).unwrap_or(word.len())];
            let digit = word.contains(|c: char| c.is_ascii_digit());
            !s[..i].ends_with(char::is_alphanumeric)
                && (word.len() >= 16 || (word.len() >= 4 && digit))
        })
    })
}

/// Parse and check a plugins file: what to serve, or the first problem.
pub fn parse(text: &str) -> Result<Value, String> {
    // Notepad may start the file with a byte order mark.
    let text = text.trim_start_matches('\u{feff}');
    let doc: Value = serde_json::from_str(text)
        .map_err(|e| format!("line {}, column {}: not JSON", e.line(), e.column()))?;
    if let Some(at) = place(&doc, &holds_ai_key) {
        return Err(format!(
            "{at} holds what looks like an AI key: take it out, every app can read this file"
        ));
    }
    // Escaped: a name may hold a line break.
    let refused = |at: &str, name: &str| {
        let name = name.escape_debug();
        Err(format!("{at}`{name}` is not an entry of a plugins file"))
    };
    if let Some(k) = unknown(&doc, FILE).or_else(|| unknown(&doc["voice_actions"], BLOCK)) {
        return refused("", k);
    }
    for (i, a) in items(&doc).iter().enumerate() {
        if let Some(k) = unknown_in_plugin(a) {
            return refused(&format!("plugin {}: ", i + 1), k);
        }
    }
    check_text(&doc)?;
    let good = plugins_file::read(&doc.to_string()).map_err(|_| why_unreadable(&doc))?;
    // What was checked is what is served.
    serde_json::from_str(&plugins_file::export(&good)).map_err(|_| "not a plugins file".into())
}

/// Why the apps' own reader refuses `doc`, without its words: they may quote
/// the file.
fn why_unreadable(doc: &Value) -> String {
    let with = |items: Value| {
        let mut d = doc.clone();
        let block = d.get_mut("voice_actions").and_then(Value::as_object_mut)?;
        block.insert("items".into(), items);
        plugins_file::read(&d.to_string()).ok()
    };
    if with(json!([])).is_none() {
        return "not a plugins file of this version: use Export on an app's Plugins page".into();
    }
    match items(doc).iter().position(|a| with(json!([a])).is_none()) {
        Some(i) => format!(
            "plugin {} can't be read: import the file in an app to see why",
            i + 1
        ),
        None => "`items` must be a list of plugins, each with an id of its own".into(),
    }
}

/// The file's plugins; `None` = there is no file.
pub fn read(path: &Path) -> Result<Option<Value>, String> {
    let text = served_file::text(path, MAX_FILE_BYTES)?;
    text.map(|t| parse(&t)).transpose()
}

pub fn open(path: PathBuf) -> ServedFile<Value> {
    ServedFile::open(path, WHAT, read, |_| None)
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route(PATH_PLUGINS, get(handler))
}

async fn handler(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Response {
    let file = state.plugins.clone();
    served_file::answer(&state, peer, &headers, file, WHAT).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str =
        include_str!("../../murmur-core/fixtures/plugins/windows_voice_actions.json");

    fn file(items: Value) -> Value {
        json!({"format": "murmur-plugins", "version": 1, "voice_actions": {"v": 1, "items": items}})
    }

    fn hook() -> Value {
        json!({"id": "va_h", "name": "Notes", "enabled": true,
            "trigger": {"kind": "hold", "chord": ""}, "entry": ["ai"], "layout": {"ai": {"x": 1, "y": 2}},
            "steps": [
                {"id": "ai", "kind": "interpret", "prompt": "A note.", "fields": [{"name": "title"}], "next": ["s"]},
                {"id": "s", "kind": "webhook", "url": "https://hooks.example.com/in?token=abc123", "next": []}]})
    }

    fn script() -> Value {
        json!({"id": "va_s", "name": "Agent", "trigger": {"kind": "meeting_end"}, "entry": ["s"],
            "steps": [{"id": "s", "kind": "script", "path": "C:\\Tools\\a.py",
                "env": {"MURMUR_NOTES_FILE": "C:\\Notes\\n.md"}, "next": []}]})
    }

    #[test]
    fn what_an_app_exports_is_served() {
        let text = file(json!([hook(), script()])).to_string();
        let doc = parse(&format!("\u{feff}{text}")).unwrap();
        assert_eq!(items(&doc).len(), 2);
        assert_eq!(
            items(&doc)[0]["steps"][1]["url"],
            "https://hooks.example.com/in?token=abc123"
        );
        assert_eq!(
            items(&doc)[1]["steps"][0]["env"]["MURMUR_NOTES_FILE"],
            "C:\\Notes\\n.md"
        );
        // Every kind the PC saves, but for the fixture's made-up entries.
        let mut all: Value = serde_json::from_str(WINDOWS).unwrap();
        let list = all["items"].as_array_mut().unwrap();
        list.retain(|a| unknown_in_plugin(a).is_none());
        let n = list.len();
        assert!(n >= 5, "{n}");
        let doc = parse(&file(all["items"].take()).to_string()).unwrap();
        assert_eq!(items(&doc).len(), n);
        // None at all is a catalogue too: the apps show nothing.
        assert!(items(&parse(&file(json!([])).to_string()).unwrap()).is_empty());
    }

    /// Every entry of the lists above is one an app writes, and is served.
    #[test]
    fn every_entry_an_app_saves_is_served() {
        let steps = [
            json!([
                {"id": "ai", "kind": "interpret", "prompt": "A note.", "next": ["s"],
                 "fields": [{"name": "who", "hint": "a name", "contact": true}]},
                {"id": "s", "kind": "webhook", "url": "https://hooks.example.com/in", "body": "{}", "next": []}]),
            json!([{"id": "s", "kind": "script", "path": "C:\\Tools\\a.py", "env": {"MURMUR_MODE": "a"}, "next": []}]),
            json!([{"id": "s", "kind": "system", "action": "alarm", "skip_ui": true, "next": []}]),
        ];
        let plugins = steps.iter().enumerate().map(|(i, steps)| {
            json!({"id": format!("va_{i}"), "name": "Note", "enabled": true, "template": "webhook",
                "use_when": "A note.", "runs_on": "selection", "icon": "alarm", "confirm": true,
                "trigger": {"kind": "hold", "chord": "Ctrl+Alt+N"}, "entry": [steps[0]["id"]],
                "layout": {"s": {"x": 1, "y": 2}}, "steps": steps})
        });
        let doc = file(plugins.collect());
        let served = parse(&doc.to_string()).unwrap();
        assert_eq!(items(&served)[0], items(&doc)[0]);
        let has = |list: &[&str], all: &[&Value]| {
            let missing = list
                .iter()
                .find(|k| !all.iter().any(|v| v.get(**k).is_some()));
            assert_eq!(missing, None, "not in this test");
        };
        let p = &items(&doc)[0];
        let steps: Vec<&Value> = items(&doc)
            .iter()
            .flat_map(|a| a["steps"].as_array().unwrap())
            .collect();
        has(PLUGIN, &[p]);
        has(TRIGGER, &[&p["trigger"]]);
        has(NODE, &[&p["layout"]["s"]]);
        has(STEP, &steps);
        has(FIELD, &[&steps[0]["fields"][0]]);
    }

    #[test]
    fn a_key_or_consent_anywhere_is_refused_and_never_shown() {
        const KEY: &str = "sk-LEAKCHECK-value-0123";
        let step = |k: &str, v: Value| {
            let mut a = hook();
            a["steps"][1][k] = v;
            file(json!([script(), a]))
        };
        let top = |k: &str, v: Value| {
            let mut f = file(json!([hook()]));
            f[k] = v;
            f
        };
        let plugin = |k: &str, v: Value| {
            let mut a = hook();
            a[k] = v;
            file(json!([script(), a]))
        };
        let mut env = script();
        env["steps"][0]["env"]["MURMUR_X"] = KEY.into();
        for (doc, says) in [
            // An AI key in every entry that takes text, and in a name.
            (
                step(
                    "url",
                    format!("https://hooks.example.com/?key={KEY}").into(),
                ),
                "plugin 2 holds",
            ),
            (
                step("body", format!("{{\"k\": \"Bearer {KEY}\"}}").into()),
                "plugin 2 holds",
            ),
            (plugin("name", KEY.into()), "plugin 2 holds"),
            (plugin("use_when", KEY.into()), "plugin 2 holds"),
            (plugin(KEY, 1.into()), "plugin 2 holds"),
            (file(json!([env])), "plugin 1 holds"),
            (top("cloud", json!({"key": KEY})), "the file holds"),
            // A key without a mark, and consent, by the entry's name.
            (top("api_key", "LEAKCHECK".into()), "`api_key` is not"),
            (top("cloud", json!({"consent": true})), "`cloud` is not"),
            (
                plugin("cloud_consent", true.into()),
                "plugin 2: `cloud_consent` is not",
            ),
            (
                plugin("server_copy", json!({})),
                "plugin 2: `server_copy` is not",
            ),
            (
                step("headers", json!({"Authorization": "LEAKCHECK"})),
                "plugin 2: `headers` is not",
            ),
            (
                step("consent_at_ms", 5.into()),
                "plugin 2: `consent_at_ms` is not",
            ),
            (
                step("fields", json!([{"name": "a", "key": "LEAKCHECK"}])),
                "plugin 2: `key` is not",
            ),
            (
                plugin("trigger", json!({"kind": "hold", "key": "LEAKCHECK"})),
                "plugin 2: `key` is not",
            ),
            (
                plugin("layout", json!({"s": {"key": "LEAKCHECK"}})),
                "plugin 2: `key` is not",
            ),
            (
                plugin("a\nERROR b", 1.into()),
                "plugin 2: `a\\nERROR b` is not",
            ),
        ] {
            let e = parse(&doc.to_string()).unwrap_err();
            assert!(e.starts_with(says), "{e}\n{doc}");
            assert!(!e.contains("LEAKCHECK") && !e.contains('\n'), "{e}");
        }
        for word in [
            "task-1234",
            "sk-learn",
            "ask-me-anything-about-it",
            "sk-",
            "hf_a1",
        ] {
            assert!(!holds_ai_key(word), "{word}");
        }
        for key in [
            "sk-1234",
            "sk-or-v1-LEAKCHECK0",
            "(gsk_LEAKCHECK1)",
            "sk-LEAKCHECKLEAKCHECK",
        ] {
            assert!(holds_ai_key(key), "{key}");
        }
    }

    #[test]
    fn a_file_no_app_can_read_says_where_and_never_what() {
        let bad = |k: &str, v: Value| {
            let mut a = hook();
            a[k] = v;
            file(json!([script(), a]))
        };
        let mut newer = file(json!([hook()]));
        newer["version"] = 2.into();
        let mut odd_v = file(json!([]));
        odd_v["voice_actions"]["v"] = "LEAKCHECK".into();
        for (doc, says) in [
            (json!([]), "not a plugins file"),
            (json!({"v": 1, "items": []}), "`"),
            (newer, "not a plugins file of this version"),
            (odd_v, "not a plugins file of this version"),
            (file("LEAKCHECK".into()), "`items` must be"),
            (file(json!([hook(), hook()])), "`items` must be"),
            (bad("entry", json!(["LEAKCHECK"])), "plugin 2 can't be read"),
            (bad("id", "auto".into()), "plugin 2 can't be read"),
            (bad("name", json!(["LEAKCHECK"])), "plugin 2 can't be read"),
            (
                bad("name", "LEAKCHECK".repeat(9).into()),
                "plugin 2 can't be read",
            ),
            (
                bad("name", "LEAK\u{202e}CHECK".into()),
                "plugin 2 has invisible",
            ),
        ] {
            let e = parse(&doc.to_string()).unwrap_err();
            assert!(e.starts_with(says), "{e}\n{doc}");
            assert!(!e.contains("LEAKCHECK"), "{e}");
        }
        let e = parse("{\n \"format\": LEAKCHECK }").unwrap_err();
        assert!(
            e.starts_with("line 2, column ") && !e.contains("LEAK"),
            "{e}"
        );
        // An editor that empties the file before it writes it.
        assert!(parse("").is_err());
    }

    #[test]
    fn a_broken_edit_keeps_the_last_good_version() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("plugins.json");
        let s = open(p.clone());
        let count = |s: &ServedFile<Value>| s.get().map(|d| d.map(|d| items(&d).len()));
        assert_eq!(count(&s), Ok(None));
        std::fs::write(&p, "{").unwrap();
        assert!(count(&s).is_err());
        std::fs::write(&p, file(json!([hook()])).to_string()).unwrap();
        assert_eq!(count(&s), Ok(Some(1)));
        let mut consent = file(json!([hook(), script()]));
        consent["consent"] = true.into();
        for bad in [
            String::new(),
            consent.to_string(),
            " ".repeat(MAX_FILE_BYTES as usize + 1),
        ] {
            std::fs::write(&p, bad).unwrap();
            assert_eq!(count(&s), Ok(Some(1)));
        }
        std::fs::write(&p, file(json!([hook(), script()])).to_string()).unwrap();
        assert_eq!(count(&s), Ok(Some(2)));
        std::fs::remove_file(&p).unwrap();
        assert_eq!(count(&s), Ok(None));
    }
}
