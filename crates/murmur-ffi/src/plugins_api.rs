//! Plugins (voice actions, D124–D139) for the Android shell: JSON in, JSON
//! out over `murmur_core::actions` and the shared webhook code. Kotlin keeps
//! the Windows `voice_actions` block as one opaque string and never reads
//! the graph: [`summary`] flattens it for the list, [`save`] applies one
//! edit from the linear editor, [`interpret`] reads an AI step's fields
//! (the shell passes the engine), [`run`] sends one dictation to a plugin's
//! output. Pure except [`run`]'s webhook POST (feature `cloud`), which
//! blocks up to `webhook::TIMEOUT` (call it off the main thread).
//!
//! The URL is user config and stays in the JSON (it syncs with the PC), but
//! no message here ever holds its query string (D21).

use std::collections::BTreeMap;

use murmur_core::actions::{
    Action, Field, InterpretError, Step, StepKind, Trigger, VoiceActions, MAX_NAME_CHARS,
    MAX_USE_WHEN_CHARS, MODEL_VERSION, SYSTEM_ACTIONS,
};
use murmur_core::insights::LocalDate;
use murmur_core::plugins_file;
use murmur_router::webhook;
use serde_json::{json, Map, Value};

/// The output step id the phone gives a new plugin (as the PC editor does).
const SINK_ID: &str = "send";
/// The AI step's id when the phone adds one.
const AI_ID: &str = "ai";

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
        Some(StepKind::Tasker) => "tasker",
        Some(StepKind::System { .. }) => "system",
        _ => "",
    }
}

/// A phone-app output's app (D169: `calendar`, `timer`, …); `""` otherwise.
fn system_of(a: &Action) -> &str {
    match a.sink().map(|s| &s.kind) {
        Some(StepKind::System { action, .. }) => action,
        _ => "",
    }
}

/// A phone-app output sets its alarm without opening the clock (D182).
fn skip_ui_of(a: &Action) -> bool {
    matches!(
        a.sink().map(|s| &s.kind),
        Some(StepKind::System { skip_ui: true, .. })
    )
}

fn url_of(a: &Action) -> &str {
    match a.sink().map(|s| &s.kind) {
        Some(StepKind::Webhook { url, .. }) => url,
        _ => "",
    }
}

/// A webhook output's body template (D210); `""` = the envelope.
fn body_of(a: &Action) -> &str {
    match a.sink().map(|s| &s.kind) {
        Some(StepKind::Webhook { body, .. }) => body,
        _ => "",
    }
}

/// The header a webhook output sends its key in (D256); `""` = none.
fn key_header_of(a: &Action) -> &str {
    a.webhook_key().map_or("", |(_, name)| name)
}

/// The PC's rule (Windows `voice_actions::validate`): an AI step with no
/// fields may be saved, but only while its plugin is off.
const NO_FIELDS: &str = "List the fields its AI step reads";

fn no_fields(a: &Action) -> bool {
    a.interpret().is_some_and(|(_, f)| f.is_empty())
}

/// A newer build's step, or a phone app this build doesn't know.
const NEWER: &str = "Needs a newer version";

/// Why `a` can't run on the phone, as the list's badge says it; `""` = it can.
fn problem(a: &Action) -> &'static str {
    match sink_kind(a) {
        _ if !a.runnable() => NEWER,
        "system" if !SYSTEM_ACTIONS.contains(&system_of(a)) => NEWER,
        // D217: only the PC records meetings.
        _ if a.trigger == Trigger::MeetingEnd => "Windows only",
        "script" => "Windows only",
        _ if no_fields(a) => NO_FIELDS,
        "" => "No output yet",
        "webhook" if webhook::check_url(url_of(a)).is_err() => "No valid web address",
        "webhook" if webhook::check_url_with_key(url_of(a), key_header_of(a)).is_err() => {
            "A key needs an https:// address"
        }
        _ => "",
    }
}

/// The phone's linear editor can change it: one output (paste, webhook,
/// pop-up, Tasker or a phone app) straight from speech, or after one AI step, nothing else.
fn editable(a: &Action) -> bool {
    let (Some(sink), [entry]) = (a.sink(), a.entry.as_slice()) else {
        return false;
    };
    let linear = match a.steps.len() {
        1 => entry == &sink.id,
        2 => a.step(entry).is_some_and(|s| {
            matches!(s.kind, StepKind::Interpret { .. }) && s.next == [sink.id.clone()]
        }),
        _ => false,
    };
    problem(a) != NEWER
        && a.trigger != Trigger::MeetingEnd
        && matches!(
            sink_kind(a),
            "paste" | "webhook" | "popup" | "tasker" | "system"
        )
        && linear
}

/// An AI step as the editor and [`interpret`] take it: `{prompt, fields}`
/// as a string (`""` = none), passed on verbatim like `json`.
fn ai_json(a: &Action) -> String {
    a.interpret().map_or(String::new(), |(prompt, fields)| {
        json!({"prompt": prompt, "fields": fields}).to_string()
    })
}

fn item(a: &Action) -> Value {
    let url = url_of(a);
    json!({
        "id": a.id,
        "name": a.name,
        "enabled": a.enabled,
        "sink_kind": sink_kind(a),
        "system": system_of(a),
        "skip_ui": skip_ui_of(a),
        "url": url,
        "body": body_of(a),
        "key_header": key_header_of(a),
        "confirm": a.confirm,
        "host": webhook::host(url).unwrap_or_default(),
        "has_ai": a.interpret().is_some(),
        "template": a.template,
        "use_when": a.use_when,
        "icon": a.icon,
        "ai": ai_json(a),
        "runnable_here": problem(a).is_empty(),
        "editable_here": editable(a),
        "problem": problem(a),
        "json": serde_json::to_string(a).unwrap_or_default(),
    })
}

/// `{"ok":true,"items":[…]}`: one flat row per plugin, in list order
/// (`id, name, enabled, sink_kind, system, skip_ui, url, body, key_header, confirm, host, has_ai, template, use_when, icon, ai, runnable_here,
/// editable_here, problem, json`; `ai` = `{prompt, fields:[{name, hint?, contact?}]}`
/// as a string or `""`, which [`interpret`] takes; `json` = the plugin as saved, which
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

fn sink_step(
    kind: &str,
    url: &str,
    body: &str,
    key_header: &str,
    system: &str,
    skip_ui: bool,
) -> Result<StepKind, String> {
    Ok(match kind {
        "paste" => StepKind::Paste,
        "popup" => StepKind::Popup,
        "tasker" => StepKind::Tasker,
        "system" if SYSTEM_ACTIONS.contains(&system) => StepKind::System {
            action: system.into(),
            skip_ui,
        },
        "system" => return Err("choose which app it opens".into()),
        "webhook" => {
            if url.trim().is_empty() {
                return Err("set the web address to send to".into());
            }
            webhook::check_url_with_key(url, key_header)?;
            murmur_core::actions::check_body(body)?;
            murmur_core::actions::check_key_header(key_header)?;
            StepKind::Webhook {
                url: url.trim().to_string(),
                body: if body.trim().is_empty() {
                    String::new()
                } else {
                    body.to_string()
                },
                key_header: key_header.to_string(),
            }
        }
        _ => return Err("choose where to send it".into()),
    })
}

/// The edit's `ai` (`{prompt, fields:[{name, hint?, contact?}]}`; absent or null =
/// no AI step), checked like the PC checks it (no fields is allowed while
/// the plugin is off, [`NO_FIELDS`]).
fn ai_step(v: Option<&Value>) -> Result<Option<StepKind>, String> {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let prompt = v.get("prompt").and_then(Value::as_str).unwrap_or("").trim();
    let fields: Vec<Field> = serde_json::from_value(v.get("fields").cloned().unwrap_or_default())
        .map_err(|_| "the AI step's fields can't be read")?;
    let fields: Vec<Field> = fields
        .into_iter()
        .map(|f| Field {
            name: f.name.trim().into(),
            hint: f.hint.trim().into(),
            ..f
        })
        .collect();
    murmur_core::actions::check_interpret(prompt, &fields)?;
    Ok(Some(StepKind::Interpret {
        prompt: prompt.into(),
        fields,
    }))
}

/// `[ai →] sink`: the AI step keeps `old`'s id and unknown keys when there was
/// one, and each field those of `old`'s field with its name.
fn linear(ai: Option<StepKind>, old: Option<Step>, mut sink: Step) -> Vec<Step> {
    sink.next.clear();
    let Some(mut kind) = ai else {
        return vec![sink];
    };
    if let (StepKind::Interpret { fields, .. }, Some(StepKind::Interpret { fields: was, .. })) =
        (&mut kind, old.as_ref().map(|s| &s.kind))
    {
        for f in fields {
            if let Some(w) = was.iter().find(|w| w.name.trim() == f.name) {
                f.extra = w.extra.clone();
            }
        }
    }
    let mut s = old.unwrap_or_else(|| Step {
        id: AI_ID.into(),
        kind: StepKind::Unknown,
        next: Vec::new(),
        extra: Map::new(),
    });
    s.kind = kind;
    s.next = vec![sink.id.clone()];
    vec![s, sink]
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
            let skip_ui = edit
                .get("skip_ui")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let kind = sink_step(
                s("sink"),
                s("url"),
                s("body"),
                s("key_header").trim(),
                s("system"),
                skip_ui,
            )?;
            // D256: only checked here; the app stores it apart from the plugin.
            if !s("key").is_empty() {
                webhook::clean_key(s("key"))?;
            }
            // D210: left out = unchanged on an edit, off on a new plugin.
            let confirm = edit.get("confirm").and_then(Value::as_bool);
            let ai = ai_step(edit.get("ai"))?;
            let enabled = edit.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let use_when: String = s("use_when")
                .trim()
                .chars()
                .take(MAX_USE_WHEN_CHARS)
                .collect();
            // An icon id (D191); left out = unchanged on an edit, none on a new plugin.
            let icon = edit.get("icon").map(|_| s("icon").to_string());
            if icon
                .as_deref()
                .is_some_and(|i| !murmur_core::actions::valid_icon(i))
            {
                return Err("choose an icon".into());
            }
            match at {
                Some(i) => {
                    let a = &mut va.items[i];
                    if !editable(a) {
                        return Err("this plugin can only be changed on the PC".into());
                    }
                    a.name = name;
                    a.enabled = enabled;
                    // D190: an older build's `runs_on` is kept as saved; nothing reads it.
                    a.use_when = use_when;
                    if let Some(icon) = icon {
                        a.icon = icon;
                    }
                    if let Some(c) = confirm {
                        a.confirm = c;
                    }
                    // Keep the PC's step ids (its layout is keyed by them) and unknown keys.
                    let mut sink = a.sink().cloned().ok_or("that plugin is gone")?;
                    let old_ai = a
                        .steps
                        .iter()
                        .find(|s| matches!(s.kind, StepKind::Interpret { .. }))
                        .cloned();
                    sink.kind = kind;
                    a.steps = linear(ai, old_ai, sink);
                    a.entry = vec![a.steps[0].id.clone()];
                    Ok(id)
                }
                None => {
                    let id = new_id(va);
                    va.items.push(Action {
                        id: id.clone(),
                        name,
                        enabled,
                        template: s("template").to_string(),
                        use_when,
                        runs_on: String::new(),
                        icon: icon.unwrap_or_default(),
                        confirm: confirm.unwrap_or(false),
                        // No chord: on the PC it stays off until it gets a shortcut (D139).
                        trigger: Trigger::Hold {
                            chord: String::new(),
                        },
                        entry: vec![if ai.is_some() { AI_ID } else { SINK_ID }.into()],
                        layout: Map::new(),
                        steps: linear(
                            ai,
                            None,
                            Step {
                                id: SINK_ID.into(),
                                kind,
                                next: Vec::new(),
                                extra: Map::new(),
                            },
                        ),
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
/// `{"op":"put","id"?,"name","enabled","sink":"paste|webhook|popup|tasker|system","system"?,"skip_ui"?,"url"?,"body"?,"key_header"?,"key"?,"confirm"?,"template"?,"use_when"?,"icon"?,"ai"?}`
/// (`body` = a webhook's JSON body template, `""` the envelope; `confirm` = ask before sending, left out = unchanged; D210)
/// (`key_header` = the header a webhook sends its key in, `""` none; `key` = the key as typed, only checked, never in the block; D256)
/// (`icon` = a plugin icon id, `""` none, D191; left out = unchanged)
/// (`skip_ui` = set an alarm without opening the clock, D182)
/// (`use_when` = the one-line "Use when…" Auto reads, D170)
/// (`system` = one of [`SYSTEM_ACTIONS`] for a phone-app output, D169)
/// (`ai` = `{prompt, fields:[{name, hint?, contact?}]}`, the optional AI step before the output)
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
        if let Some(a) = va
            .items
            .iter()
            .find(|a| a.id == id && a.enabled && no_fields(a))
        {
            return Err(format!(
                "{}: list the fields its AI step reads, or turn it off",
                a.name.trim()
            ));
        }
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

/// The saved block and the plugins of `file`, which came from the `server`
/// (D224) or from a file.
fn both(json: &str, file: &str, server: bool) -> Result<(VoiceActions, VoiceActions), String> {
    let (saved, incoming) = (load(json)?, plugins_file::read(file)?);
    let incoming = match server {
        true => plugins_file::from_server(&saved, &incoming),
        false => incoming,
    };
    Ok((saved, incoming))
}

/// The import preview of `file` against the saved block; `server` = it is
/// the server's plugins file (D224):
/// `{"ok":true,"rows":[{"id","name","match","existing_id","existing_name","choice","choices","switches_off","undoes_edits",…}]}`
/// and each row also has the entries of a [`summary`] item
/// (`problem` = why it won't run on the phone, as the list's badge says it; it is imported anyway).
pub fn import_preview(json: &str, file: &str, server: bool) -> String {
    answer((|| {
        let (saved, incoming) = both(json, file, server)?;
        let rows: Vec<Value> = plugins_file::preview(&saved, &incoming)
            .into_iter()
            .zip(&incoming.items)
            .map(|(r, a)| {
                let mut v = item(a);
                let row = serde_json::to_value(r).unwrap_or_default();
                if let (Some(v), Value::Object(row)) = (v.as_object_mut(), row) {
                    v.extend(row);
                }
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
/// a missing id takes the preview's default, or is left out when `file` is the `server`'s,
/// which people pick from): `{"ok":true,"json":<new block>,"imported":n}`.
pub fn import_apply(json: &str, file: &str, choices: &str, server: bool) -> String {
    answer((|| {
        let (saved, incoming) = both(json, file, server)?;
        let mut chosen: BTreeMap<String, plugins_file::Choice> = if choices.trim().is_empty() {
            Default::default()
        } else {
            serde_json::from_str(choices).map_err(|e| format!("bad choices: {e}"))?
        };
        for a in incoming.items.iter().filter(|_| server) {
            chosen
                .entry(a.id.clone())
                .or_insert(plugins_file::Choice::Skip);
        }
        let (va, ids) = plugins_file::merge(&saved, &incoming, &chosen)?;
        Ok(json!({
            "ok": true,
            "json": serde_json::to_string(&va).map_err(|e| e.to_string())?,
            "imported": ids.len(),
        }))
    })())
}

#[cfg(feature = "cloud")]
fn post(url: &str, body: &str, key: Option<(&str, &str)>) -> Result<u16, webhook::Failure> {
    murmur_cloud::webhook::post(url, body, key)
}

#[cfg(not(feature = "cloud"))]
fn post(_url: &str, _body: &str, _key: Option<(&str, &str)>) -> Result<u16, webhook::Failure> {
    Err(webhook::Failure::Other(
        "this build can't send webhooks".into(),
    ))
}

/// The engine for [`interpret`]: `(prompt, fields, today, text)` → fields.
pub type Interpreter<'a> =
    dyn FnOnce(&str, &[Field], LocalDate, &str) -> Result<Map<String, Value>, InterpretError> + 'a;

/// Read the fields of AI step `ai` (`{prompt, fields}`: a summary item's
/// `ai`, or the editor's unsaved one for Preview) out of `text`, dictated
/// on `today`, with `engine` (the shell's Command Mode route, D128):
/// `{"ok":true,"fields":{…}}` or `{"ok":false,"error":"AI couldn't read
/// fields: …"}` (never the text or the model's answer), with `"too_long":true`
/// when a long text most likely failed for its length (D187,
/// `actions::too_long`), so the shell can name the engine.
pub fn interpret(ai: &str, text: &str, today: LocalDate, engine: Box<Interpreter>) -> String {
    let mut long = false;
    let r = ai_step(serde_json::from_str::<Value>(ai).ok().as_ref())
        .map_err(|e| format!("AI couldn't read fields: {e}"))
        .and_then(|k| match k {
            Some(StepKind::Interpret { fields, .. }) if fields.is_empty() => {
                Err("AI couldn't read fields: list the fields its AI step reads".into())
            }
            Some(StepKind::Interpret { prompt, fields }) => engine(&prompt, &fields, today, text)
                .map_err(|e| {
                    long = murmur_core::actions::too_long(&e, text.chars().count());
                    if long {
                        "Too long for the AI engine: select less text".into()
                    } else {
                        e.to_string()
                    }
                }),
            _ => Err("AI couldn't read fields: the plugin has no AI step".into()),
        });
    match r {
        Ok(f) => json!({"ok": true, "fields": f}),
        Err(e) if long => json!({"ok": false, "error": e, "too_long": true}),
        Err(e) => json!({"ok": false, "error": e}),
    }
    .to_string()
}

/// Auto (D170): which plugin of the saved block `json` that is offered here
/// (on and runnable on the phone) dictation `text` is for, read in one AI
/// step on `engine` (as [`interpret`]): `{"ok":true,"id":<id>|null,
/// "fields":{…}|null}` (`id` null = none fits: a normal dictation; `fields`
/// = the picked plugin's AI step fields, for [`run`]) or
/// `{"ok":false,"error":"AI couldn't read fields: …"}`.
pub fn route(json: &str, text: &str, today: LocalDate, engine: Box<Interpreter>) -> String {
    let r = load(json).and_then(|va| {
        let offered: Vec<&Action> = va
            .items
            .iter()
            .filter(|a| a.enabled && problem(a).is_empty())
            .collect();
        if offered.is_empty() {
            return Ok(None);
        }
        let (prompt, fields) = murmur_core::actions::route_step(&offered);
        let got = engine(&prompt, &fields, today, text).map_err(|e| e.to_string())?;
        Ok(murmur_core::actions::route_pick(&offered, &got))
    });
    match r {
        Ok(p) => json!({
            "ok": true,
            "id": p.as_ref().map(|p| p.id.clone()),
            "fields": p.and_then(|p| p.fields),
        }),
        Err(e) => json!({"ok": false, "error": e}),
    }
    .to_string()
}

/// Send dictation `text` (cleaned) / `raw` from `app` at `now_ms` to the
/// output of `plugin` (one item's `json` from [`summary`]), with `fields`
/// (the `fields` object [`interpret`] read, `""` = none; a plugin with an
/// AI step needs them): `{"outcome":"paste","text"}` (after an AI step,
/// its `text` or first field: `actions::paste_field`) /
/// `{"outcome":"popup","text"}` (the shell shows it; with fields, their
/// `name: value` lines), `{"outcome":"tasker","body"}` (the shell broadcasts
/// envelope `body` to Tasker, D165), `{"outcome":"system","action","skip_ui","body"}`
/// (the shell opens phone app `action` pre-filled from `body`, D169; with
/// `skip_ui`, sets it without opening the app where it can, D182),
/// `{"outcome":"sent","message":"Sent to <name>"}` or
/// `{"outcome":"failed","message":…}`. The same arguments send the same
/// body bytes, so the shell's Send again repeats the call.
/// `send` = `{"id","timezone","key"?,"key_address"?}` (D256): the capture's
/// UUID and the phone's IANA time zone for a body template, and the plugin's
/// saved key with the address it was entered for (`Add the key for <name>`
/// without one that fits; nothing is sent then).
pub fn run(
    plugin: &str,
    text: &str,
    raw: &str,
    app: &str,
    now_ms: u64,
    fields: &str,
    send: &str,
) -> String {
    let fail = |m: String| json!({"outcome": "failed", "message": m}).to_string();
    let a: Action = match serde_json::from_str(plugin) {
        Ok(a) => a,
        Err(_) => return fail("Plugin was removed or changed".into()),
    };
    let why = problem(&a);
    if !why.is_empty() {
        return fail(format!("{} can't run on this phone: {why}", a.name.trim()));
    }
    let fields = match (a.interpret(), serde_json::from_str::<Value>(fields)) {
        (None, _) => None,
        (Some(_), Ok(Value::Object(f))) => Some(f),
        (Some(_), _) => return fail("AI couldn't read fields: try again".into()),
    };
    let pasted = murmur_core::actions::paste_field(&a, fields.as_ref());
    let body = webhook::body(text, raw, app, now_ms, fields);
    match sink_kind(&a) {
        "paste" => {
            json!({"outcome": "paste", "text": pasted.as_deref().unwrap_or(text)}).to_string()
        }
        "popup" => json!({"outcome": "popup", "text": murmur_core::actions::popup_text(&a, &body)})
            .to_string(),
        "tasker" => json!({"outcome": "tasker", "body": body}).to_string(),
        "system" => json!({"outcome": "system", "action": system_of(&a), "skip_ui": skip_ui_of(&a), "body": body})
            .to_string(),
        _ => {
            let send: Value = serde_json::from_str(send).unwrap_or_default();
            let given = |k: &str| send[k].as_str().unwrap_or("");
            let saved = Some((given("key"), given("key_address")));
            let key = match webhook::key_to_send(&a.name, url_of(&a), key_header_of(&a), saved) {
                Ok(key) => key,
                Err(why) => return fail(why),
            };
            let template = body_of(&a);
            let (id, zone) = (given("id"), given("timezone"));
            let body = murmur_core::actions::with_capture(template, body, id, zone, "android");
            let body = murmur_core::actions::render_body(template, &body);
            match webhook::outcome(post(url_of(&a), &body, key)) {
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
        let task = by("Add a task");
        assert_eq!(task["has_ai"], true);
        assert_eq!(task["editable_here"], true);
        assert_eq!(task["runnable_here"], true);
        assert_eq!(
            v(task["ai"].as_str().unwrap()),
            json!({"prompt":"A task for my to-do list.",
                "fields":[{"name":"title"},{"name":"due","hint":"YYYY-MM-DD or null"}]})
        );
        assert_eq!(by("Send to notes")["ai"], "");
        assert_eq!(by("From the future")["problem"], "Needs a newer version");
        assert_eq!(by("Show it")["sink_kind"], "popup");
        assert_eq!(by("Show it")["runnable_here"], true);
    }

    #[test]
    fn a_meeting_plugin_is_kept_but_never_runs_or_changes_here() {
        let saved = r#"{"v":1,"items":[{"id":"va_m1","name":"Minutes","enabled":true,"trigger":{"kind":"meeting_end"},"entry":["send"],"steps":[{"id":"send","next":[],"body":"{\"t\":\"{{fields.meeting.title}}\"}","kind":"webhook","url":"https://hooks.example.com/in"}]}]}"#;
        let row = items(saved)[0].clone();
        assert_eq!(row["problem"], "Windows only");
        assert_eq!(row["runnable_here"], false);
        assert_eq!(row["editable_here"], false);
        let r = v(&run(
            row["json"].as_str().unwrap(),
            "hi",
            "hi",
            "",
            1,
            "",
            "",
        ));
        assert_eq!(r["outcome"], "failed", "{r}");
        // Auto doesn't offer it: no engine call.
        let today = LocalDate::from_ymd(2026, 12, 1);
        let picked = v(&route(
            saved,
            "hi",
            today,
            Box::new(|_, _, _, _| unreachable!()),
        ));
        assert_eq!(picked["id"], Value::Null);
        // Another plugin's save leaves it as the PC wrote it.
        let r = v(&save(saved, r#"{"op":"put","name":"P","sink":"paste"}"#));
        let out = v(r["json"].as_str().unwrap());
        assert_eq!(out["items"][0], v(saved)["items"][0]);
        assert_eq!(out["items"].as_array().unwrap().len(), 2);
        let put = json!({"op":"put","id":"va_m1","name":"P","sink":"paste"});
        assert_eq!(v(&save(saved, &put.to_string()))["ok"], false);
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
        let p = v(&import_preview("", file, false));
        let rows = p["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 7);
        let by = |name: &str| rows.iter().find(|r| r["name"] == name).unwrap().clone();
        assert_eq!(by("Start agent")["problem"], "Windows only");
        assert_eq!(
            by("Start agent")["choice"],
            "add",
            "a PC-only plugin is imported too"
        );
        assert_eq!(by("Show it")["problem"], "");
        assert_eq!(by("Diary note")["problem"], "");
        assert_eq!(by("Calendar event")["problem"], "");
        let r = v(&import_apply("", file, "", false));
        assert_eq!(r["imported"], 7);
        let phone = r["json"].as_str().unwrap();
        assert_eq!(v(&export(phone))["file"].as_str().unwrap(), file);
        // Back on the PC: each one updates itself.
        let again = v(&import_preview(WINDOWS, file, false));
        assert!(again["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["match"] == "same_id"));
        let skip = v(&import_apply(phone, file, r#"{"va_k3m9":"skip"}"#, false));
        assert_eq!(skip["imported"], 6);
    }

    /// D224: the phone picks one plugin of the server's; it arrives off with
    /// what it does in the row, and the rest stay out.
    #[test]
    fn one_plugin_from_the_server_arrives_off() {
        let file = v(&export(WINDOWS))["file"].as_str().unwrap().to_owned();
        let p = v(&import_preview("", &file, true));
        let row = &p["rows"][0];
        assert_eq!(
            (&row["id"], &row["choice"]),
            (&json!("va_k3m9"), &json!("add"))
        );
        assert_eq!(row["sink_kind"], "webhook", "{row}");
        let pick = r#"{"va_k3m9":"add"}"#;
        let r = v(&import_apply("", &file, pick, true));
        assert_eq!(r["imported"], 1, "{r}");
        let mine = r["json"].as_str().unwrap();
        let list = items(mine);
        assert_eq!((list.len(), &list[0]["enabled"]), (1, &json!(false)));
        // Unchanged there: nothing to take. Elsewhere it sends: off again.
        let row = v(&import_preview(mine, &file, true))["rows"][0].clone();
        assert_eq!(row["choices"], json!(["skip"]));
        let on = save(mine, r#"{"op":"enable","id":"va_k3m9","enabled":true}"#);
        let on = v(&on)["json"].as_str().unwrap().to_owned();
        let moved = file.replace("token=abc123", "token=other");
        assert_ne!(moved, file);
        let row = v(&import_preview(&on, &moved, true))["rows"][0].clone();
        assert_eq!(
            (&row["choice"], &row["switches_off"]),
            (&json!("replace"), &json!(true))
        );
        let r = v(&import_apply(&on, &moved, r#"{"va_k3m9":"replace"}"#, true));
        assert_eq!(items(r["json"].as_str().unwrap())[0]["enabled"], false);
    }

    #[test]
    fn import_errors_are_sentences() {
        let newer = r#"{"format":"murmur-plugins","version":9,"voice_actions":{"v":1,"items":[]}}"#;
        let r = v(&import_preview("", newer, false));
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("Update Murmur"));
        let file = v(&export(WINDOWS))["file"].as_str().unwrap().to_string();
        assert!(v(&import_apply("", &file, "{", false))["error"]
            .as_str()
            .unwrap()
            .starts_with("bad choices"));
        assert_eq!(v(&export(r#"{"v":2,"items":[]}"#))["ok"], false);
    }

    #[test]
    fn paste_and_popup_hand_the_text_back() {
        let p = r#"{"id":"va_1","name":"P","enabled":true,"trigger":{"kind":"hold","chord":""},"entry":["s"],"steps":[{"id":"s","kind":"popup","next":[]}]}"#;
        assert_eq!(
            v(&run(p, "Hi.", "hi", "", 0, "", "")),
            json!({"outcome":"popup","text":"Hi."})
        );
        let p = p.replace("popup", "paste");
        assert_eq!(
            v(&run(&p, "Hi.", "hi", "", 0, "", "")),
            json!({"outcome":"paste","text":"Hi."})
        );
        // After an AI step a paste takes its first field; null = the text.
        let ai = p.replace(
            r#""steps":[{"id":"s","#,
            r#""steps":[{"id":"ai","kind":"interpret","prompt":"Emojis.","fields":[{"name":"out"}],"next":["s"]},{"id":"s","#,
        ).replace(r#""entry":["s"]"#, r#""entry":["ai"]"#);
        assert_eq!(
            v(&run(&ai, "Hi.", "hi", "", 0, r#"{"out":"Hi 👋"}"#, ""))["text"],
            "Hi 👋"
        );
        assert_eq!(
            v(&run(&ai, "Hi.", "hi", "", 0, r#"{"out":null}"#, ""))["text"],
            "Hi."
        );
        let script = items(WINDOWS)
            .into_iter()
            .find(|i| i["name"] == "Start agent")
            .unwrap();
        let r = v(&run(
            script["json"].as_str().unwrap(),
            "x",
            "x",
            "",
            0,
            "",
            "",
        ));
        assert_eq!(
            r,
            json!({"outcome":"failed","message":"Start agent can't run on this phone: Windows only"})
        );
        assert_eq!(
            v(&run("{}", "x", "x", "", 0, "", ""))["message"],
            "Plugin was removed or changed"
        );
    }

    fn task(it: &[Value]) -> Value {
        it.iter()
            .find(|i| i["name"] == "Add a task")
            .unwrap()
            .clone()
    }

    #[test]
    fn the_phone_adds_edits_and_removes_an_ai_step() {
        let ai = json!({"prompt":" A task. ","fields":[{"name":" title "},{"name":"due","hint":"YYYY-MM-DD or null"}]});
        let r = v(&save(
            "",
            &json!({"op":"put","name":"Tasks","sink":"popup","ai":ai}).to_string(),
        ));
        assert_eq!(r["ok"], true, "{r}");
        let saved = v(r["json"].as_str().unwrap());
        assert_eq!(
            saved["items"][0]["entry"],
            json!(["ai"]),
            "the AI step runs first"
        );
        assert_eq!(
            saved["items"][0]["steps"],
            json!([{"id":"ai","next":["send"],"kind":"interpret","prompt":"A task.",
                    "fields":[{"name":"title"},{"name":"due","hint":"YYYY-MM-DD or null"}]},
                   {"id":"send","next":[],"kind":"popup"}])
        );
        let it = items(r["json"].as_str().unwrap());
        assert_eq!(
            (it[0]["editable_here"].clone(), it[0]["has_ai"].clone()),
            (json!(true), json!(true))
        );
        // Off again: back to one output step.
        let id = r["id"].as_str().unwrap();
        let r2 = v(&save(
            r["json"].as_str().unwrap(),
            &json!({"op":"put","id":id,"name":"Tasks","sink":"popup"}).to_string(),
        ));
        let saved = v(r2["json"].as_str().unwrap());
        assert_eq!(saved["items"][0]["entry"], json!(["send"]));
        assert_eq!(
            saved["items"][0]["steps"],
            json!([{"id":"send","next":[],"kind":"popup"}])
        );
    }

    #[test]
    fn editing_a_pc_ai_plugin_keeps_its_step_ids_and_shortcut() {
        let t = task(&items(WINDOWS));
        let r = v(&save(
            WINDOWS,
            &json!({"op":"put","id":t["id"],"name":"Add a task","enabled":true,"sink":"webhook",
                "url":"http://192.168.1.20:5678/webhook/tasks",
                "ai":{"prompt":"A task for my to-do list.","fields":[{"name":"title"},{"name":"list"}]}})
            .to_string(),
        ));
        assert_eq!(r["ok"], true, "{r}");
        let out = v(r["json"].as_str().unwrap());
        let a = &out["items"][2];
        assert_eq!(a["entry"], json!(["ai"]));
        assert_eq!(
            a["steps"][0]["fields"],
            json!([{"name":"title"},{"name":"list"}])
        );
        assert_eq!(a["steps"][0]["next"], json!(["send"]));
        assert_eq!(
            a["steps"][1]["url"],
            "http://192.168.1.20:5678/webhook/tasks"
        );
    }

    #[test]
    fn an_edit_keeps_a_fields_unknown_entries_by_its_name() {
        let t = task(&items(WINDOWS));
        let mut block = v(WINDOWS);
        let newer = json!([{"name":"title","from_a_newer_app":{"a":1}},{"name":"due","hint":"a date","b":2}]);
        block["items"][2]["steps"][0]["fields"] = newer.clone();
        let put = |fields: Value| {
            let edit = json!({"op":"put","id":t["id"],"name":"Add a task","enabled":true,"sink":"webhook",
                "url":"http://192.168.1.20:5678/webhook/tasks","ai":{"prompt":"A task.","fields":fields}});
            let r = v(&save(&block.to_string(), &edit.to_string()));
            assert_eq!(r["ok"], true, "{r}");
            v(r["json"].as_str().unwrap())["items"][2]["steps"][0]["fields"].clone()
        };
        // The phone's editor sends only what it shows.
        assert_eq!(
            put(json!([{"name":"title"},{"name":"due","hint":"a date"}])),
            newer
        );
        assert_eq!(
            put(json!([{"name":"when"},{"name":" title ","hint":"short"}])),
            json!([{"name":"when"},{"name":"title","hint":"short","from_a_newer_app":{"a":1}}]),
            "another name is another field"
        );
    }

    #[test]
    fn an_ai_step_needs_named_unique_fields() {
        for (ai, want) in [
            (
                json!({"prompt":"x","fields":[]}),
                "list the fields its AI step reads",
            ),
            (
                json!({"prompt":"x","fields":[{"name":""}]}),
                "a field has no name",
            ),
            (
                json!({"prompt":"x","fields":[{"name":"a"},{"name":"a"}]}),
                "two fields share a name",
            ),
        ] {
            let r = v(&save(
                "",
                &json!({"op":"put","name":"X","sink":"popup","ai":ai}).to_string(),
            ));
            assert_eq!(r["ok"], false);
            assert!(r["error"].as_str().unwrap().contains(want), "{r}");
        }
    }

    /// Like the PC: no fields is fine while off, but then it can't run or be turned on.
    #[test]
    fn an_ai_step_with_no_fields_is_saved_off_and_never_runs() {
        let r = v(&save(
            "",
            &json!({"op":"put","name":"Draft","enabled":false,"sink":"popup","ai":{"prompt":"x","fields":[]}})
                .to_string(),
        ));
        assert_eq!(r["ok"], true, "{r}");
        let it = items(r["json"].as_str().unwrap());
        assert_eq!(it[0]["problem"], NO_FIELDS);
        assert_eq!(it[0]["runnable_here"], false);
        assert_eq!(it[0]["editable_here"], true);
        let on = v(&save(
            r["json"].as_str().unwrap(),
            &json!({"op":"enable","id":it[0]["id"],"enabled":true}).to_string(),
        ));
        assert_eq!(on["ok"], false);
        let today = LocalDate::from_ymd(2026, 12, 7);
        let got = v(&interpret(
            it[0]["ai"].as_str().unwrap(),
            "x",
            today,
            Box::new(|_, _, _, _| unreachable!()),
        ));
        assert_eq!(got["ok"], false);
        assert_eq!(
            v(&run(
                it[0]["json"].as_str().unwrap(),
                "x",
                "x",
                "",
                0,
                "{}",
                ""
            ))["outcome"],
            "failed"
        );
    }

    #[test]
    fn interpret_hands_the_step_to_the_engine_and_reports_its_failure() {
        let today = LocalDate::from_ymd(2026, 12, 7);
        let ai = task(&items(WINDOWS))["ai"].as_str().unwrap().to_string();
        let r = v(&interpret(
            &ai,
            "remind me to call the plumber",
            today,
            Box::new(|prompt, fields, day, text| {
                assert_eq!(prompt, "A task for my to-do list.");
                assert_eq!(fields.len(), 2);
                assert_eq!(day, LocalDate::from_ymd(2026, 12, 7));
                assert_eq!(text, "remind me to call the plumber");
                Ok(json!({"title":"Call the plumber","due":null})
                    .as_object()
                    .cloned()
                    .unwrap())
            }),
        ));
        assert_eq!(
            r,
            json!({"ok":true,"fields":{"title":"Call the plumber","due":null}})
        );
        let r = v(&interpret(
            &ai,
            "secret words",
            today,
            Box::new(|_, _, _, _| {
                Err(InterpretError::NotJson {
                    raw: "secret words".into(),
                })
            }),
        ));
        assert_eq!(
            r,
            json!({"ok":false,"error":"AI couldn't read fields: its answer wasn't JSON"})
        );
        let r = v(&interpret(
            "null",
            "x",
            today,
            Box::new(|_, _, _, _| unreachable!()),
        ));
        assert_eq!(r["ok"], false);
    }

    #[test]
    fn a_popup_after_an_ai_step_shows_name_value_lines() {
        let p = json!({"id":"va_1","name":"P","enabled":true,"trigger":{"kind":"hold","chord":""},
            "entry":["ai"],"steps":[
                {"id":"ai","kind":"interpret","prompt":"","fields":[{"name":"title"},{"name":"due"}],"next":["s"]},
                {"id":"s","kind":"popup","next":[]}]})
        .to_string();
        assert_eq!(
            v(&run(
                &p,
                "Buy milk.",
                "buy milk",
                "",
                0,
                r#"{"title":"Buy milk","due":null}"#,
                ""
            )),
            json!({"outcome":"popup","text":"title: Buy milk\ndue: "})
        );
        // No fields for a plugin that needs them: nothing runs.
        assert_eq!(
            v(&run(&p, "Buy milk.", "buy milk", "", 0, "", ""))["outcome"],
            "failed"
        );
    }

    #[test]
    fn a_tasker_plugin_is_made_on_the_phone_and_hands_back_the_envelope() {
        let ai = json!({"prompt":"Tidy my diary note.","fields":[{"name":"note"}]});
        let r = v(&save(
            "",
            &json!({"op":"put","name":"Diary","sink":"tasker","ai":ai}).to_string(),
        ));
        assert_eq!(r["ok"], true, "{r}");
        let it = &items(r["json"].as_str().unwrap())[0];
        assert_eq!(it["sink_kind"], "tasker");
        assert_eq!(it["template"], "");
        assert_eq!(
            (it["runnable_here"].clone(), it["editable_here"].clone()),
            (json!(true), json!(true))
        );
        let out = v(&run(
            it["json"].as_str().unwrap(),
            "Calm day.",
            "calm day",
            "notes",
            0,
            r#"{"note":"A calm day."}"#,
            "",
        ));
        assert_eq!(out["outcome"], "tasker");
        assert_eq!(
            v(out["body"].as_str().unwrap()),
            json!({"text":"Calm day.","raw":"calm day","app":"notes",
                "time":"1970-01-01T00:00:00.000Z","fields":{"note":"A calm day."}})
        );
    }

    #[test]
    fn a_phone_app_plugin_is_made_on_the_phone_and_hands_back_its_app_and_envelope() {
        let ai = json!({"prompt":"A timer.","fields":[{"name":"length"},{"name":"label"}]});
        let edit = |system: &str| {
            json!({"op":"put","name":"Tea","sink":"system","system":system,"ai":ai}).to_string()
        };
        assert_eq!(
            v(&save("", &edit("fax")))["error"],
            "choose which app it opens"
        );
        let r = v(&save("", &edit("timer")));
        assert_eq!(r["ok"], true, "{r}");
        let saved = r["json"].as_str().unwrap();
        let it = &items(saved)[0];
        assert_eq!(
            (it["sink_kind"].clone(), it["system"].clone()),
            (json!("system"), json!("timer"))
        );
        assert_eq!(
            (it["runnable_here"].clone(), it["editable_here"].clone()),
            (json!(true), json!(true))
        );
        let out = v(&run(
            it["json"].as_str().unwrap(),
            "Tea timer five minutes.",
            "tea timer five minutes",
            "",
            0,
            r#"{"length":"PT5M","label":"Tea"}"#,
            "",
        ));
        assert_eq!(
            (out["outcome"].clone(), out["action"].clone()),
            (json!("system"), json!("timer"))
        );
        assert_eq!(v(out["body"].as_str().unwrap())["fields"]["length"], "PT5M");
        assert_eq!(
            (it["skip_ui"].clone(), out["skip_ui"].clone()),
            (json!(false), json!(false))
        );
        // D182: set without opening the clock.
        let mut quiet = v(&edit("alarm"));
        quiet["skip_ui"] = json!(true);
        let r = v(&save("", &quiet.to_string()));
        let it = &items(r["json"].as_str().unwrap())[0];
        assert_eq!(it["skip_ui"], true);
        let out = v(&run(
            it["json"].as_str().unwrap(),
            "x",
            "x",
            "",
            0,
            r#"{"time":"06:30"}"#,
            "",
        ));
        assert_eq!(
            (out["action"].clone(), out["skip_ui"].clone()),
            (json!("alarm"), json!(true))
        );
        // A newer build's app: kept, read-only, never run here.
        let newer = saved.replace(r#""timer""#, r#""notes_app""#);
        let it = &items(&newer)[0];
        assert_eq!(it["problem"], "Needs a newer version");
        assert_eq!(it["editable_here"], false);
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
            "",
            "",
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
        let r = run(&hook(&url), "a", "a", "", 0, "", "");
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
            "",
            "",
        );
        assert!(!r.contains("s3cret") && !r.contains("127.0.0.1"), "{r}");
        assert_eq!(v(&r)["outcome"], "failed");
    }

    /// The golden body with fields (murmur_router::webhook's
    /// `golden_body_with_and_without_ai_fields`), sent by the Windows
    /// fixture's AI plugin through this API: the PC's bytes.
    #[cfg(feature = "cloud")]
    #[test]
    fn webhook_with_ai_fields_posts_the_golden_body() {
        let (url, h) = listener("200 OK");
        let mut a: Value =
            serde_json::from_str(task(&items(WINDOWS))["json"].as_str().unwrap()).unwrap();
        a["steps"][1]["url"] = url.into();
        let r = v(&run(
            &a.to_string(),
            "Buy oat milk.",
            "buy oat milk",
            "notepad.exe",
            0,
            r#"{"title":"Buy oat milk","due":null,"list":"errands"}"#,
            "",
        ));
        assert_eq!(r, json!({"outcome":"sent","message":"Sent to Add a task"}));
        let req = h.join().unwrap();
        assert!(req.ends_with(
            r#"{"text":"Buy oat milk.","raw":"buy oat milk","app":"notepad.exe","time":"1970-01-01T00:00:00.000Z","fields":{"due":null,"list":"errands","title":"Buy oat milk"}}"#
        ), "{req}");
    }

    /// D210: a body template is what the webhook posts, filled and escaped.
    #[cfg(feature = "cloud")]
    #[test]
    fn webhook_with_a_body_template_posts_the_filled_template() {
        let (url, h) = listener("200 OK");
        let mut a: Value = serde_json::from_str(&hook(&url)).unwrap();
        a["steps"][0]["body"] = r#"{"to":"{{fields.to}}","message":"{{text}}"}"#.into();
        // The template's fields come from an AI step; without one the field is empty.
        let r = v(&run(&a.to_string(), "Say \"hi\"", "say hi", "", 0, "", ""));
        assert_eq!(r["outcome"], "sent", "{r}");
        let req = h.join().unwrap();
        assert!(
            req.ends_with(r#"{"to":"","message":"Say \"hi\""}"#),
            "{req}"
        );
    }

    /// D256: the capture's own values, and the same bytes on Send again.
    #[cfg(feature = "cloud")]
    #[test]
    fn a_template_gets_the_captures_id_time_zone_and_source() {
        let send =
            json!({"id": "3f2b8c1e-5d4a-4b6f-9a7e-0c1d2e3f4a5b", "timezone": "Europe/Paris"});
        let bytes = || {
            let (url, h) = listener("200 OK");
            let mut a: Value = serde_json::from_str(&hook(&url)).unwrap();
            a["steps"][0]["body"] = r#"{"captureId":"{{id}}","text":"{{text}}","capturedAt":"{{time}}","timezone":"{{timezone}}","source":"{{source}}"}"#.into();
            let text = "שלום \"עולם\"\nline two";
            let r = v(&run(&a.to_string(), text, "", "", 0, "", &send.to_string()));
            assert_eq!(r["outcome"], "sent", "{r}");
            let req = h.join().unwrap();
            req.split_once("\r\n\r\n").unwrap().1.to_string()
        };
        let first = bytes();
        assert_eq!(
            first,
            r#"{"captureId":"3f2b8c1e-5d4a-4b6f-9a7e-0c1d2e3f4a5b","text":"שלום \"עולם\"\nline two","capturedAt":"1970-01-01T00:00:00.000Z","timezone":"Europe/Paris","source":"android"}"#
        );
        assert_eq!(bytes(), first);
    }

    /// D256: no key, another address's key, or http://: nothing is sent.
    #[cfg(feature = "cloud")]
    #[test]
    fn a_key_header_without_its_key_or_over_http_sends_nothing() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let at = l.local_addr().unwrap();
        let with = |url: &str| {
            let mut a: Value = serde_json::from_str(&hook(url)).unwrap();
            a["steps"][0]["key_header"] = "X-Api-Key".into();
            a.to_string()
        };
        let https = format!("https://{at}/hook");
        let key = |address: &str| json!({"key": "s3cret-k3y", "key_address": address}).to_string();
        let other = key("https://hooks.example.com/hook");
        for send in ["", "{}", other.as_str()] {
            let r = v(&run(&with(&https), "a", "a", "", 0, "", send));
            assert_eq!(
                r,
                json!({"outcome":"failed","message":"Add the key for Notes"})
            );
        }
        let plain = format!("http://{at}/hook");
        let r = run(&with(&plain), "a", "a", "", 0, "", &key(&plain));
        assert!(r.contains("https://") && !r.contains("s3cret"), "{r}");
        assert!(l.accept().is_err(), "nothing connected");
    }

    #[test]
    fn a_key_header_saves_lists_and_travels_but_not_over_http() {
        let put = json!({"op":"put","name":"Capture","sink":"webhook","url":"https://hooks.example.com/in",
            "body": r#"{"t":"{{text}}"}"#, "key_header": " X-Api-Key "});
        let r = v(&save("", &put.to_string()));
        assert_eq!(r["ok"], true, "{r}");
        let block = r["json"].as_str().unwrap();
        assert_eq!(items(block)[0]["key_header"], "X-Api-Key");
        // Out, in on another phone, and edited there.
        let file = v(&export(block))["file"].as_str().unwrap().to_string();
        let there = v(&import_apply("", &file, "", false));
        let there = there["json"].as_str().unwrap();
        let mut edit = put.clone();
        edit["id"] = r["id"].clone();
        edit["name"] = "Renamed".into();
        let there = v(&save(there, &edit.to_string()));
        let it = &items(there["json"].as_str().unwrap())[0];
        assert_eq!(
            (&it["name"], &it["key_header"], &it["body"]),
            (&"Renamed".into(), &"X-Api-Key".into(), &put["body"])
        );
        for (k, bad) in [
            ("url", "http://hooks.example.com/in"),
            ("key_header", "Host"),
        ] {
            let mut e = put.clone();
            e[k] = bad.into();
            assert_eq!(v(&save("", &e.to_string()))["ok"], false, "{bad}");
        }
        assert_eq!(items(WINDOWS)[0]["key_header"], "", "an older file");
        // A typed key is checked and never saved.
        let mut e = put.clone();
        e["key"] = "sk-LEAKCHECK-1".into();
        let r = save("", &e.to_string());
        assert!(v(&r)["ok"] == true && !r.contains("LEAKCHECK"), "{r}");
        e["key"] = "sk-LEAKCHECK\n1".into();
        let r = save("", &e.to_string());
        assert!(v(&r)["ok"] == false && !r.contains("LEAKCHECK"), "{r}");
        // An imported one with http:// says so and never runs.
        let http = block.replace("https://", "http://");
        assert_eq!(
            items(&http)[0]["problem"],
            "A key needs an https:// address"
        );
    }

    #[test]
    fn ask_before_sending_and_the_body_template_save_and_list() {
        let t = r#"{"to":"{{fields.to}}","message":"{{fields.message}}"}"#;
        let put = json!({"op":"put","name":"Chat","sink":"webhook","url":"https://hooks.example.com/send?token=s3cret",
            "body": t, "confirm": true});
        let r = v(&save("", &put.to_string()));
        assert_eq!(r["ok"], true, "{r}");
        let it = &items(r["json"].as_str().unwrap())[0];
        assert_eq!(
            (it["body"].as_str(), it["confirm"].as_bool()),
            (Some(t), Some(true))
        );
        // An edit without `confirm` keeps it; a blank body is not saved.
        let id = r["id"].as_str().unwrap();
        let r2 = v(&save(
            r["json"].as_str().unwrap(),
            &json!({"op":"put","id":id,"name":"Chat","sink":"webhook","url":"https://hooks.example.com/send","body":" "}).to_string(),
        ));
        let it = &items(r2["json"].as_str().unwrap())[0];
        assert_eq!(
            (it["body"].as_str(), it["confirm"].as_bool()),
            (Some(""), Some(true))
        );
        assert!(!r2["json"].as_str().unwrap().contains("\"body\""));
        // A template that isn't JSON is refused, without the URL's query.
        let mut bad = put.clone();
        bad["body"] = r#"{"text":{{text}}}"#.into();
        let r3 = v(&save("", &bad.to_string()));
        assert_eq!(r3["ok"], false);
        assert!(r3["error"].as_str().unwrap().contains("valid JSON"), "{r3}");
        assert!(!r3.to_string().contains("s3cret"));
        // A plugin saved before has neither.
        let old = &items(WINDOWS)[0];
        assert_eq!(
            (old["body"].as_str(), old["confirm"].as_bool()),
            (Some(""), Some(false))
        );
    }

    #[test]
    fn auto_routes_among_the_plugins_offered_here() {
        let block = |items: Value| json!({"v": 1, "items": items}).to_string();
        let hook = |id: &str, name: &str, on: bool| {
            json!({"id": id, "name": name, "enabled": on, "use_when": format!("{name} things"),
                "trigger": {"kind": "hold", "chord": ""}, "entry": ["ai"],
                "steps": [{"id": "ai", "kind": "interpret", "prompt": "P", "fields": [{"name": "title"}], "next": ["send"]},
                          {"id": "send", "kind": "webhook", "url": "https://hooks.example.com/x", "next": []}]})
        };
        let json = block(json!([
            hook("va_a", "Tasks", true),
            hook("va_off", "Off", false),
            hook("va_b", "Notes", true)
        ]));
        let today = LocalDate::from_ymd(2026, 12, 1);
        let r = v(&route(
            &json,
            "note this down",
            today,
            Box::new(|p, f, _, t| {
                // The plugin that is off is never offered.
                assert!(p.contains("1. Tasks (use when: Tasks things)") && p.contains("2. Notes"));
                assert!(!p.contains("Off"));
                assert_eq!(t, "note this down");
                assert_eq!(f.len(), 3);
                Ok(v(r#"{"plugin":"2","2.title":"This"}"#)
                    .as_object()
                    .unwrap()
                    .clone())
            }),
        ));
        assert_eq!(
            r,
            json!({"ok": true, "id": "va_b", "fields": {"title": "This"}})
        );
        let none = v(&route(
            &json,
            "hi",
            today,
            Box::new(|_, _, _, _| Ok(Map::new())),
        ));
        assert_eq!(none, json!({"ok": true, "id": null, "fields": null}));
        let failed = v(&route(
            &json,
            "hi",
            today,
            Box::new(|_, _, _, _| Err(InterpretError::NotJson { raw: "x".into() })),
        ));
        assert_eq!(failed["ok"], false);
        // No plugin offered: no AI call, a normal dictation.
        let empty = v(&route(
            "",
            "hi",
            today,
            Box::new(|_, _, _, _| unreachable!()),
        ));
        assert_eq!(empty["id"], Value::Null);
        // The editor's "Use when…" line is saved and listed.
        let r = v(&save(
            "",
            &json!({"op":"put","name":"N","sink":"paste","use_when":" when I say note "})
                .to_string(),
        ));
        assert_eq!(
            items(r["json"].as_str().unwrap())[0]["use_when"],
            "when I say note"
        );
    }

    #[test]
    fn an_icon_saves_lists_and_an_edit_without_it_keeps_it() {
        let r = v(&save(
            "",
            &json!({"op":"put","name":"Timer","sink":"paste","icon":"timer"}).to_string(),
        ));
        let json = r["json"].as_str().unwrap().to_string();
        let row = &items(&json)[0];
        assert_eq!(row["icon"], "timer");
        let id = row["id"].as_str().unwrap();
        // An edit that doesn't send `icon` keeps it; "" clears it (the field is left out again).
        let kept = v(&save(
            &json,
            &json!({"op":"put","id":id,"name":"T","sink":"paste"}).to_string(),
        ));
        let kept = kept["json"].as_str().unwrap().to_string();
        assert_eq!(items(&kept)[0]["icon"], "timer");
        let none = v(&save(
            &kept,
            &json!({"op":"put","id":id,"name":"T","sink":"paste","icon":""}).to_string(),
        ));
        assert!(!none["json"].as_str().unwrap().contains("icon"));
        let bad = v(&save(
            "",
            &json!({"op":"put","name":"N","sink":"paste","icon":"<svg>"}).to_string(),
        ));
        assert_eq!(bad["error"], "choose an icon");
    }

    #[test]
    fn an_older_selected_text_plugin_lists_runs_and_is_in_auto() {
        // D190: "runs_on" is no longer a choice: a put ignores it, an edit
        // keeps an older build's value, and Auto offers every plugin.
        let made = v(&save(
            "",
            &json!({"op":"put","name":"N","sink":"paste","runs_on":"selection"}).to_string(),
        ));
        assert!(!made["json"].as_str().unwrap().contains("runs_on"));
        let json = r#"{"v":1,"items":[{"id":"va_s1","name":"Shorter","enabled":true,"runs_on":"selection","trigger":{"kind":"hold","chord":""},"entry":["send"],"steps":[{"id":"send","kind":"paste","next":[]}]}]}"#;
        let row = &items(json)[0];
        assert_eq!(row["runnable_here"], true);
        let edited = v(&save(
            json,
            &json!({"op":"put","id":"va_s1","name":"Shorter","sink":"paste"}).to_string(),
        ));
        assert!(edited["json"]
            .as_str()
            .unwrap()
            .contains(r#""runs_on":"selection""#));
        // Auto asks the AI about it (this engine fails, so it was asked).
        let picked = v(&route(
            json,
            "hi",
            LocalDate::from_ymd(2026, 12, 1),
            Box::new(|_, _, _, _| Err(InterpretError::NotJson { raw: "x".into() })),
        ));
        assert_eq!(picked["ok"], false);
        // No AI step: the text passes through as the text to paste.
        let ran = v(&run(
            row["json"].as_str().unwrap(),
            "Sample text.",
            "Sample text.",
            "",
            0,
            "",
            "",
        ));
        assert_eq!(ran, json!({"outcome":"paste","text":"Sample text."}));
    }

    #[test]
    fn a_long_text_that_fails_says_too_long() {
        let ai = r#"{"prompt":"Shorter.","fields":[{"name":"text"}]}"#;
        let today = LocalDate::from_ymd(2026, 12, 1);
        let slow = || {
            Box::new(|_: &str, _: &[Field], _: LocalDate, _: &str| {
                Err(InterpretError::NotJson { raw: "{".into() })
            }) as Box<Interpreter>
        };
        let long = v(&interpret(ai, &"word ".repeat(1000), today, slow()));
        assert_eq!(long["too_long"], true);
        assert_eq!(
            long["error"],
            "Too long for the AI engine: select less text"
        );
        let short = v(&interpret(ai, "a few words", today, slow()));
        assert_eq!(short.get("too_long"), None);
        assert_eq!(
            short["error"],
            "AI couldn't read fields: its answer wasn't JSON"
        );
    }
}
