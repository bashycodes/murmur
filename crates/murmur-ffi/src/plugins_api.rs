//! Plugins (voice actions, D124–D139) for the Android shell: JSON in, JSON
//! out over `murmur_core::actions` and the shared webhook code. Kotlin keeps
//! the Windows `voice_actions` block as one opaque string and never reads
//! the graph: [`summary`] flattens it for the list, [`save`] applies one
//! edit from the linear editor, [`run`] sends one dictation to a plugin's
//! output. Pure except [`run`]'s webhook POST (feature `cloud`), which
//! blocks up to `webhook::TIMEOUT` (call it off the main thread).
//!
//! The URL is user config and stays in the JSON (it syncs with the PC), but
//! no message here ever holds its query string (D21).

use murmur_core::actions::{
    Action, Step, StepKind, Trigger, VoiceActions, MAX_NAME_CHARS, MODEL_VERSION,
};
use murmur_core::plugins_file;
use murmur_router::webhook;
use serde_json::{json, Map, Value};

/// The output step id the phone gives a new plugin (as the PC editor does).
const SINK_ID: &str = "send";

/// The saved block (`""` = none yet), migrated like Windows does on load (D133).
fn load(json: &str) -> Result<VoiceActions, String> {
    if json.trim().is_empty() {
        return Ok(VoiceActions::default());
    }
    let mut va: VoiceActions =
        serde_json::from_str(json).map_err(|e| format!("the saved plugins can't be read: {e}"))?;
    va.split_sinks();
    Ok(va)
}

fn sink_kind(a: &Action) -> &'static str {
    match a.sink().map(|s| &s.kind) {
        Some(StepKind::Paste) => "paste",
        Some(StepKind::Webhook { .. }) => "webhook",
        Some(StepKind::Popup) => "popup",
        Some(StepKind::Script { .. }) => "script",
        _ => "",
    }
}

fn url_of(a: &Action) -> &str {
    match a.sink().map(|s| &s.kind) {
        Some(StepKind::Webhook { url }) => url,
        _ => "",
    }
}

/// Why `a` can't run on the phone, as the list's badge says it; `""` = it can.
fn problem(a: &Action) -> &'static str {
    match sink_kind(a) {
        _ if !a.runnable() => "Needs a newer version",
        "script" => "Windows only",
        // shortcut: the AI step runs once the phone's AI fields slice lands.
        _ if a.interpret().is_some() => "AI fields: not on the phone yet",
        "" => "No output yet",
        "webhook" if webhook::check_url(url_of(a)).is_err() => "No valid web address",
        _ => "",
    }
}

/// The phone's linear editor can change it: one output (paste, webhook or
/// pop-up) straight from speech, nothing else.
fn editable(a: &Action) -> bool {
    a.runnable()
        && matches!(sink_kind(a), "paste" | "webhook" | "popup")
        && a.steps.len() == 1
        && a.entry.len() == 1
}

fn item(a: &Action) -> Value {
    let url = url_of(a);
    json!({
        "id": a.id,
        "name": a.name,
        "enabled": a.enabled,
        "sink_kind": sink_kind(a),
        "url": url,
        "host": webhook::host(url).unwrap_or_default(),
        "has_ai": a.interpret().is_some(),
        "runnable_here": problem(a).is_empty(),
        "editable_here": editable(a),
        "problem": problem(a),
        "json": serde_json::to_string(a).unwrap_or_default(),
    })
}

/// `{"ok":true,"items":[…]}`: one flat row per plugin, in list order
/// (`id, name, enabled, sink_kind, url, host, has_ai, runnable_here,
/// editable_here, problem, json`; `json` = the plugin as saved, which
/// [`run`] takes). `{"ok":false,"error":…}` for a block that can't be read.
pub fn summary(json: &str) -> String {
    match load(json) {
        Ok(va) => json!({"ok": true, "items": va.items.iter().map(item).collect::<Vec<_>>()}),
        Err(e) => json!({"ok": false, "error": e}),
    }
    .to_string()
}

/// A free `va_xxxx` id (the PC's shape).
fn new_id(va: &VoiceActions) -> String {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    loop {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let mut n = (seed >> 33) % 36u64.pow(4);
        let mut s = String::new();
        for _ in 0..4 {
            s.insert(0, char::from_digit((n % 36) as u32, 36).unwrap_or('0'));
            n /= 36;
        }
        let id = format!("va_{s}");
        if va.items.iter().all(|a| a.id != id) {
            return id;
        }
    }
}

fn sink_step(kind: &str, url: &str) -> Result<StepKind, String> {
    Ok(match kind {
        "paste" => StepKind::Paste,
        "popup" => StepKind::Popup,
        "webhook" => {
            if url.trim().is_empty() {
                return Err("set the web address to send to".into());
            }
            webhook::check_url(url)?;
            StepKind::Webhook {
                url: url.trim().to_string(),
            }
        }
        _ => return Err("choose where to send it".into()),
    })
}

fn apply(va: &mut VoiceActions, edit: &Value) -> Result<String, String> {
    let s = |k: &str| edit.get(k).and_then(Value::as_str).unwrap_or("");
    let id = s("id").to_string();
    let at = va.items.iter().position(|a| a.id == id);
    match s("op") {
        "delete" => {
            va.items.retain(|a| a.id != id);
            Ok(id)
        }
        "enable" => {
            let a = at.map(|i| &mut va.items[i]).ok_or("that plugin is gone")?;
            a.enabled = edit
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(id)
        }
        "put" => {
            let name = s("name").trim().to_string();
            if name.chars().count() > MAX_NAME_CHARS {
                return Err(format!(
                    "the name is longer than {MAX_NAME_CHARS} characters"
                ));
            }
            let kind = sink_step(s("sink"), s("url"))?;
            let enabled = edit.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            match at {
                Some(i) => {
                    let a = &mut va.items[i];
                    if !editable(a) {
                        return Err("this plugin can only be changed on the PC".into());
                    }
                    a.name = name;
                    a.enabled = enabled;
                    a.steps[0].kind = kind;
                    Ok(id)
                }
                None => {
                    let id = new_id(va);
                    va.items.push(Action {
                        id: id.clone(),
                        name,
                        enabled,
                        template: s("template").to_string(),
                        // No chord: on the PC it stays off until it gets a shortcut (D139).
                        trigger: Trigger::Hold {
                            chord: String::new(),
                        },
                        entry: vec![SINK_ID.into()],
                        layout: Map::new(),
                        steps: vec![Step {
                            id: SINK_ID.into(),
                            kind,
                            next: Vec::new(),
                            extra: Map::new(),
                        }],
                        extra: Map::new(),
                    });
                    Ok(id)
                }
            }
        }
        _ => Err("unknown edit".into()),
    }
}

/// Apply one `edit` to the saved block `json`:
/// `{"op":"put","id"?,"name","enabled","sink":"paste|webhook|popup","url"?,"template"?}`
/// (no or unknown `id` = a new plugin), `{"op":"delete","id"}` or
/// `{"op":"enable","id","enabled"}`. `{"ok":true,"json":<the new block>,"id"}`
/// or `{"ok":false,"error":…}` (nothing changed; never the URL's query).
pub fn save(json: &str, edit: &str) -> String {
    let r = (|| {
        let mut va = load(json)?;
        // A newer app's block may hold top-level keys this build would drop on write.
        if va.v > MODEL_VERSION {
            return Err(
                "these plugins were saved by a newer version: update the app to change them".into(),
            );
        }
        let edit: Value = serde_json::from_str(edit).map_err(|e| format!("bad edit: {e}"))?;
        let id = apply(&mut va, &edit)?;
        va.validate()?;
        Ok::<_, String>(json!({
            "ok": true,
            "id": id,
            "json": serde_json::to_string(&va).map_err(|e| e.to_string())?,
        }))
    })();
    r.unwrap_or_else(|e| json!({"ok": false, "error": e}))
        .to_string()
}

/// `{"ok":true,…}` with `fields`, or `{"ok":false,"error"}`.
fn answer(r: Result<Value, String>) -> String {
    r.unwrap_or_else(|e| json!({"ok": false, "error": e}))
        .to_string()
}

/// The saved block as a plugins file (D155): `{"ok":true,"file":<text>}`.
pub fn export(json: &str) -> String {
    answer(load(json).and_then(|va| {
        if va.v > MODEL_VERSION {
            return Err(
                "these plugins were saved by a newer version: update the app to export them".into(),
            );
        }
        Ok(json!({"ok": true, "file": plugins_file::export(&va)}))
    }))
}

/// The import preview of `file` against the saved block:
/// `{"ok":true,"rows":[{"id","name","match","existing_id","existing_name","choice","choices","problem"}]}`
/// (`problem` = why it won't run on the phone, as the list's badge says it; it is imported anyway).
pub fn import_preview(json: &str, file: &str) -> String {
    answer((|| {
        let (saved, incoming) = (load(json)?, plugins_file::read(file)?);
        let rows: Vec<Value> = plugins_file::preview(&saved, &incoming)
            .into_iter()
            .zip(&incoming.items)
            .map(|(r, a)| {
                let mut v = serde_json::to_value(r).unwrap_or_default();
                v["problem"] = problem(a).into();
                v
            })
            .collect();
        Ok(json!({"ok": true, "rows": rows}))
    })())
}

/// URLs come in unchecked, as the PC wrote them: an address the phone can't
/// send to shows "No valid web address" on the list ([`problem`]) and [`run`]
/// checks it again before any send.
/// Merge `file` into the saved block by `choices` (`{"<id>":"add|replace|keep_both|skip"}`;
/// a missing id takes the preview's default): `{"ok":true,"json":<new block>,"imported":n}`.
pub fn import_apply(json: &str, file: &str, choices: &str) -> String {
    answer((|| {
        let (saved, incoming) = (load(json)?, plugins_file::read(file)?);
        let chosen = if choices.trim().is_empty() {
            Default::default()
        } else {
            serde_json::from_str(choices).map_err(|e| format!("bad choices: {e}"))?
        };
        let (va, ids) = plugins_file::merge(&saved, &incoming, &chosen)?;
        Ok(json!({
            "ok": true,
            "json": serde_json::to_string(&va).map_err(|e| e.to_string())?,
            "imported": ids.len(),
        }))
    })())
}

#[cfg(feature = "cloud")]
fn post(url: &str, body: &str) -> Result<u16, webhook::Failure> {
    murmur_cloud::webhook::post(url, body)
}

#[cfg(not(feature = "cloud"))]
fn post(_url: &str, _body: &str) -> Result<u16, webhook::Failure> {
    Err(webhook::Failure::Other(
        "this build can't send webhooks".into(),
    ))
}

/// Send dictation `text` (cleaned) / `raw` from `app` at `now_ms` to the
/// output of `plugin` (one item's `json` from [`summary`]):
/// `{"outcome":"paste","text"}` / `{"outcome":"popup","text"}` (the shell
/// shows it), `{"outcome":"sent","message":"Sent to <name>"}` or
/// `{"outcome":"failed","message":…}`. The same arguments send the same
/// body bytes, so the shell's Send again repeats the call.
pub fn run(plugin: &str, text: &str, raw: &str, app: &str, now_ms: u64) -> String {
    let fail = |m: String| json!({"outcome": "failed", "message": m}).to_string();
    let a: Action = match serde_json::from_str(plugin) {
        Ok(a) => a,
        Err(_) => return fail("Plugin was removed or changed".into()),
    };
    let why = problem(&a);
    if !why.is_empty() {
        return fail(format!("{} can't run on this phone: {why}", a.name.trim()));
    }
    match sink_kind(&a) {
        "paste" => json!({"outcome": "paste", "text": text}).to_string(),
        "popup" => json!({"outcome": "popup", "text": text}).to_string(),
        _ => {
            let body = webhook::body(text, raw, app, now_ms, None);
            match webhook::outcome(post(url_of(&a), &body)) {
                Ok(()) => {
                    json!({"outcome": "sent", "message": format!("Sent to {}", a.name.trim())})
                        .to_string()
                }
                Err(m) => fail(m),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str =
        include_str!("../../murmur-core/fixtures/plugins/windows_voice_actions.json");

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    fn items(json: &str) -> Vec<Value> {
        let s = v(&summary(json));
        assert_eq!(s["ok"], true, "{s}");
        s["items"].as_array().unwrap().clone()
    }

    #[test]
    fn a_windows_file_round_trips_byte_for_byte() {
        let canonical = serde_json::to_string(&load(WINDOWS).unwrap()).unwrap();
        // A save of an untouched plugin rewrites exactly what the PC wrote.
        let first = items(&canonical)[0]["id"].as_str().unwrap().to_string();
        let r = v(&save(
            &canonical,
            &json!({"op":"enable","id":first,"enabled":true}).to_string(),
        ));
        assert_eq!(r["json"].as_str().unwrap(), canonical);
        // And that is the PC's own serialisation of the fixture.
        let pc: VoiceActions = serde_json::from_str(WINDOWS).unwrap();
        assert_eq!(canonical, serde_json::to_string(&pc).unwrap());
    }

    #[test]
    fn a_phone_edit_keeps_the_pc_shortcut_and_layout() {
        let r = v(&save(
            WINDOWS,
            &json!({"op":"put","id":"va_k3m9","name":"Notes","enabled":true,"sink":"webhook",
                "url":"https://hooks.example.com/v2?token=abc123"})
            .to_string(),
        ));
        let out: Value = serde_json::from_str(r["json"].as_str().unwrap()).unwrap();
        let a = &out["items"][0];
        assert_eq!(a["name"], "Notes");
        assert_eq!(a["trigger"], json!({"kind":"hold","chord":"Ctrl+Alt+N"}));
        assert_eq!(a["layout"], json!({"send":{"x":420,"y":80}}));
        assert_eq!(
            a["steps"][0]["url"],
            "https://hooks.example.com/v2?token=abc123"
        );
    }

    #[test]
    fn a_newer_versions_block_is_never_rewritten() {
        let newer = r#"{"v":2,"items":[],"groups":[{"id":"g1"}]}"#;
        for edit in [
            json!({"op":"put","name":"X","sink":"paste"}),
            json!({"op":"delete","id":"g1"}),
        ] {
            let r = v(&save(newer, &edit.to_string()));
            assert_eq!(r["ok"], false);
            assert!(r["error"].as_str().unwrap().contains("newer version"));
        }
    }

    #[test]
    fn summary_flags_what_the_phone_cannot_run_or_edit() {
        let it = items(WINDOWS);
        let by = |name: &str| it.iter().find(|i| i["name"] == name).unwrap().clone();
        let hook = by("Send to notes");
        assert_eq!(hook["sink_kind"], "webhook");
        assert_eq!(hook["host"], "hooks.example.com");
        assert_eq!(hook["runnable_here"], true);
        assert_eq!(hook["editable_here"], true);
        assert_eq!(by("Start agent")["problem"], "Windows only");
        assert_eq!(by("Start agent")["runnable_here"], false);
        assert_eq!(by("Add a task")["has_ai"], true);
        assert_eq!(by("Add a task")["editable_here"], false);
        assert_eq!(by("From the future")["problem"], "Needs a newer version");
        assert_eq!(by("Show it")["sink_kind"], "popup");
        assert_eq!(by("Show it")["runnable_here"], true);
    }

    #[test]
    fn a_phone_plugin_has_no_shortcut_and_one_output() {
        let r = v(&save(
            "",
            r#"{"op":"put","name":" Notes ","sink":"webhook","url":"http://192.168.1.20:5678/hook?token=s3cret","template":"webhook"}"#,
        ));
        assert_eq!(r["ok"], true, "{r}");
        let id = r["id"].as_str().unwrap();
        assert!(id.starts_with("va_") && id.len() == 7, "{id}");
        let saved = v(r["json"].as_str().unwrap());
        assert_eq!(
            saved["items"][0],
            json!({"id":id,"name":"Notes","enabled":true,"template":"webhook",
                "trigger":{"kind":"hold","chord":""},"entry":["send"],
                "steps":[{"id":"send","next":[],"kind":"webhook","url":"http://192.168.1.20:5678/hook?token=s3cret"}]})
        );
        // Edit in place, then delete.
        let r2 = v(&save(
            r["json"].as_str().unwrap(),
            &json!({"op":"put","id":id,"name":"Card","sink":"popup","enabled":false}).to_string(),
        ));
        let it = items(r2["json"].as_str().unwrap());
        assert_eq!(
            (
                it.len(),
                it[0]["sink_kind"].clone(),
                it[0]["enabled"].clone()
            ),
            (1, json!("popup"), json!(false))
        );
        let r3 = v(&save(
            r2["json"].as_str().unwrap(),
            &json!({"op":"delete","id":id}).to_string(),
        ));
        assert!(items(r3["json"].as_str().unwrap()).is_empty());
    }

    #[test]
    fn bad_edits_change_nothing_and_never_echo_the_query() {
        for e in [
            r#"{"op":"put","name":"","sink":"paste"}"#,
            r#"{"op":"put","name":"X","sink":"webhook","url":""}"#,
            r#"{"op":"put","name":"X","sink":"webhook","url":"ftp://h.example.com/?token=s3cret"}"#,
            r#"{"op":"put","name":"X","sink":"script"}"#,
        ] {
            let r = v(&save("", e));
            assert_eq!(r["ok"], false, "{e}");
            assert!(!r.to_string().contains("s3cret"), "{r}");
        }
        let agent = items(WINDOWS)
            .into_iter()
            .find(|i| i["name"] == "Start agent")
            .unwrap();
        let r = v(&save(
            WINDOWS,
            &json!({"op":"put","id":agent["id"],"name":"Y","sink":"paste"}).to_string(),
        ));
        assert_eq!(r["error"], "this plugin can only be changed on the PC");
    }

    #[test]
    fn a_windows_file_imports_on_the_phone_and_exports_back_unchanged() {
        let pc = v(&export(WINDOWS));
        let file = pc["file"].as_str().unwrap();
        let p = v(&import_preview("", file));
        let rows = p["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        let by = |name: &str| rows.iter().find(|r| r["name"] == name).unwrap().clone();
        assert_eq!(by("Start agent")["problem"], "Windows only");
        assert_eq!(
            by("Start agent")["choice"],
            "add",
            "a PC-only plugin is imported too"
        );
        assert_eq!(by("Show it")["problem"], "");
        let r = v(&import_apply("", file, ""));
        assert_eq!(r["imported"], 5);
        let phone = r["json"].as_str().unwrap();
        assert_eq!(v(&export(phone))["file"].as_str().unwrap(), file);
        // Back on the PC: each one updates itself.
        let again = v(&import_preview(WINDOWS, file));
        assert!(again["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["match"] == "same_id"));
        let skip = v(&import_apply(phone, file, r#"{"va_k3m9":"skip"}"#));
        assert_eq!(skip["imported"], 4);
    }

    #[test]
    fn import_errors_are_sentences() {
        let newer = r#"{"format":"murmur-plugins","version":9,"voice_actions":{"v":1,"items":[]}}"#;
        let r = v(&import_preview("", newer));
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("Update Murmur"));
        let file = v(&export(WINDOWS))["file"].as_str().unwrap().to_string();
        assert!(v(&import_apply("", &file, "{"))["error"]
            .as_str()
            .unwrap()
            .starts_with("bad choices"));
        assert_eq!(v(&export(r#"{"v":2,"items":[]}"#))["ok"], false);
    }

    #[test]
    fn paste_and_popup_hand_the_text_back() {
        let p = r#"{"id":"va_1","name":"P","enabled":true,"trigger":{"kind":"hold","chord":""},"entry":["s"],"steps":[{"id":"s","kind":"popup","next":[]}]}"#;
        assert_eq!(
            v(&run(p, "Hi.", "hi", "", 0)),
            json!({"outcome":"popup","text":"Hi."})
        );
        let p = p.replace("popup", "paste");
        assert_eq!(
            v(&run(&p, "Hi.", "hi", "", 0)),
            json!({"outcome":"paste","text":"Hi."})
        );
        let script = items(WINDOWS)
            .into_iter()
            .find(|i| i["name"] == "Start agent")
            .unwrap();
        let r = v(&run(script["json"].as_str().unwrap(), "x", "x", "", 0));
        assert_eq!(
            r,
            json!({"outcome":"failed","message":"Start agent can't run on this phone: Windows only"})
        );
        assert_eq!(
            v(&run("{}", "x", "x", "", 0))["message"],
            "Plugin was removed or changed"
        );
    }

    /// A one-request listener on loopback: answers `status`, hands back the request.
    #[cfg(feature = "cloud")]
    fn listener(status: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                req.extend_from_slice(&buf[..n]);
                let t = String::from_utf8_lossy(&req).to_string();
                if let Some(end) = t.find("\r\n\r\n") {
                    let len = t[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if req.len() >= end + 4 + len {
                        break;
                    }
                }
            }
            let _ = s.write_all(
                format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .as_bytes(),
            );
            String::from_utf8_lossy(&req).to_string()
        });
        (format!("http://127.0.0.1:{port}/hook?token=s3cret"), h)
    }

    #[cfg(feature = "cloud")]
    fn hook(url: &str) -> String {
        json!({"id":"va_1","name":"Notes","enabled":true,"trigger":{"kind":"hold","chord":""},
            "entry":["s"],"steps":[{"id":"s","kind":"webhook","url":url,"next":[]}]})
        .to_string()
    }

    /// The golden D105 body (murmur_router::webhook's test), sent through this API.
    #[cfg(feature = "cloud")]
    #[test]
    fn webhook_posts_the_golden_body() {
        let (url, h) = listener("204 No Content");
        let r = v(&run(
            &hook(&url),
            "Buy oat milk.",
            "buy oat milk",
            "",
            1_793_096_130_123,
        ));
        assert_eq!(r, json!({"outcome":"sent","message":"Sent to Notes"}));
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /hook?token=s3cret HTTP/1.1"), "{req}");
        assert!(req.ends_with(
            r#"{"text":"Buy oat milk.","raw":"buy oat milk","app":"","time":"2026-10-27T10:15:30.123Z"}"#
        ), "{req}");
    }

    #[cfg(feature = "cloud")]
    #[test]
    fn webhook_failures_name_the_status_never_the_url() {
        let (url, h) = listener("500 Internal Server Error");
        let r = run(&hook(&url), "a", "a", "", 0);
        h.join().unwrap();
        assert_eq!(
            v(&r),
            json!({"outcome":"failed","message":"Webhook failed (HTTP 500)"})
        );
        // Nobody listening: a connect failure, still without the URL.
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = dead.local_addr().unwrap().port();
        drop(dead);
        let r = run(
            &hook(&format!("http://127.0.0.1:{port}/h?token=s3cret")),
            "a",
            "a",
            "",
            0,
        );
        assert!(!r.contains("s3cret") && !r.contains("127.0.0.1"), "{r}");
        assert_eq!(v(&r)["outcome"], "failed");
    }
}
