//! The plugins file (D155): export the `voice_actions` block on one device
//! and import it on another, phone ⇄ PC. Both shells read and write it only
//! through this module, so the format and the merge are the same code.
//!
//! The file is `{"format":"murmur-plugins","version":1,"voice_actions":{…}}`,
//! the block exactly as the settings hold it (webhook URLs included). An
//! import never deletes: each plugin in the file is new, matches a saved
//! one by id (an update) or by name (keep both, replace or skip). A plugin
//! this device can't run is imported all the same; the shell labels it.
//!
//! A Murmur server's plugins (D224) are such a file too: [`from_server`]
//! readies them for the same [`preview`] and [`merge`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::actions::{Action, Trigger, VoiceActions, MODEL_VERSION};

/// `format` of a plugins file.
pub const FORMAT: &str = "murmur-plugins";

/// The file version this build writes and the newest it reads.
pub const VERSION: u32 = 1;

/// Larger than any real plugins file; a bigger one is refused unread.
pub const MAX_BYTES: usize = 1024 * 1024;

/// The [`Action::extra`] entry of a plugin added from the server (D224): the
/// server's copy as added, which tells a change there from an edit here. It
/// is in no plugins file; the phone's backup of its settings has it, so an
/// update is still told from an edit after a restore.
const SERVER_COPY: &str = "server_copy";

/// Most steps of a plugin in a file; the apps make a handful. Checking them
/// recurses along a chain, so a long one would overflow the stack.
pub const MAX_STEPS: usize = 100;

const NEWER: &str =
    "This plugins file was made by a newer version of Murmur. Update Murmur to import it.";

fn forget_server(mut va: VoiceActions) -> VoiceActions {
    for a in &mut va.items {
        a.extra.remove(SERVER_COPY);
    }
    va
}

/// `voice_actions` as a plugins file (pretty JSON).
pub fn export(va: &VoiceActions) -> String {
    let va = forget_server(va.clone());
    let file = json!({"format": FORMAT, "version": VERSION, "voice_actions": va});
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// The plugins in a file, migrated like a load (D133) and checked; a newer
/// file, or one that isn't a plugins file, is refused with a sentence for
/// the user.
pub fn read(text: &str) -> Result<VoiceActions, String> {
    if text.len() > MAX_BYTES {
        return Err("This file is too large to be a plugins file.".into());
    }
    let not_ours = || "This is not a Murmur plugins file.".to_string();
    let v: Value = serde_json::from_str(text).map_err(|_| not_ours())?;
    if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(not_ours());
    }
    let version = v
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(not_ours)?;
    let block = v.get("voice_actions").ok_or_else(not_ours)?;
    let block_v = block.get("v").and_then(Value::as_u64).unwrap_or(1);
    // A newer block may hold top-level keys this build would drop.
    if version > u64::from(VERSION) || block_v > u64::from(MODEL_VERSION) {
        return Err(NEWER.into());
    }
    let refused = |e: String| format!("The plugins in this file can't be imported: {e}");
    // Saved with the server's copy, or sent to the page, it is a few levels
    // deeper, and JSON that is too deep (128) can't be read back.
    let deeper = format!("[[[[[[[[{text}]]]]]]]]");
    if serde_json::from_str::<Value>(&deeper).is_err() {
        return Err(refused("they are nested too deep".into()));
    }
    let mut va: VoiceActions = serde_json::from_value(block.clone())
        .map_err(|e| format!("The plugins in this file can't be read: {e}"))?;
    if let Some(a) = va.items.iter().find(|a| a.steps.len() > MAX_STEPS) {
        let name = a.name.trim();
        return Err(refused(format!("plugin \"{name}\" has too many steps")));
    }
    // What the apps call Auto's pick (D170).
    if va.items.iter().any(|a| a.id == "auto") {
        return Err(refused("a plugin can't have the id \"auto\"".into()));
    }
    va.split_sinks();
    va.validate().map_err(refused)?;
    Ok(forget_server(va))
}

/// `a` without what is this device's: its switch, shortcut and layout, and
/// the server's copy.
fn content(a: &Action) -> Action {
    let mut a = a.clone();
    a.enabled = false;
    a.layout.clear();
    a.extra.remove(SERVER_COPY);
    if let Trigger::Hold { chord } = &mut a.trigger {
        chord.clear();
    }
    a
}

/// `a` and `b` run the same thing, on the same words, and send it to the same
/// place (D224): they differ only in their icon. The name, "Use when" and the
/// AI prompt count, because Auto picks a plugin by them
/// ([`crate::actions::route_step`]) and a script gets the name and id; so does
/// what this build doesn't know.
pub fn same_reach(a: &Action, b: &Action) -> bool {
    let reach = |a: &Action| {
        let mut a = content(a);
        a.icon.clear();
        a
    };
    reach(a) == reach(b)
}

/// The server's copy `a` was added as; `None` = not from a server.
fn server_copy(a: &Action) -> Option<Action> {
    serde_json::from_value(a.extra.get(SERVER_COPY)?.clone()).ok()
}

/// The server's plugins (D224) ready to [`preview`] and [`merge`] into
/// `saved`: off, whatever the file says, each with the server's copy, and one
/// that is saved here with this device's shortcut and layout.
pub fn from_server(saved: &VoiceActions, catalogue: &VoiceActions) -> VoiceActions {
    let mut va = forget_server(catalogue.clone());
    for a in &mut va.items {
        let copy = serde_json::to_value(&*a).unwrap_or_default();
        a.enabled = false;
        a.extra.insert(SERVER_COPY.into(), copy);
        let Some(s) = saved.items.iter().find(|s| s.id == a.id) else {
            continue;
        };
        if let (Trigger::Hold { .. }, Trigger::Hold { .. }) = (&a.trigger, &s.trigger) {
            a.trigger = s.trigger.clone();
        }
        if !s.layout.is_empty() {
            a.layout.clear();
        }
    }
    va
}

/// How a plugin in the file relates to the saved ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    /// Neither its id nor its name is saved here.
    New,
    /// A saved plugin has its id: an update of it.
    SameId,
    /// A saved plugin with another id has its name.
    SameName,
}

/// What the import does with one plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// Add it after the saved ones (a new one).
    Add,
    /// Put it in the saved one's place.
    Replace,
    /// Add it and keep the saved one of the same name.
    KeepBoth,
    /// Leave it out.
    Skip,
}

/// One plugin of the file in the import preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub id: String,
    pub name: String,
    #[serde(rename = "match")]
    pub matches: Match,
    /// The saved plugin it matches (`""` when new).
    pub existing_id: String,
    pub existing_name: String,
    /// The default; the first of `choices`.
    pub choice: Choice,
    /// Only [`Choice::Skip`] for one from the server that is saved here and
    /// has no update.
    pub choices: Vec<Choice>,
    /// Replace switches off the saved one, which is on.
    pub switches_off: bool,
    /// Replace undoes what was changed here in one from the server.
    pub undoes_edits: bool,
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn matching<'a>(saved: &'a VoiceActions, a: &Action) -> (Match, Option<&'a Action>) {
    if let Some(s) = saved.items.iter().find(|s| s.id == a.id) {
        return (Match::SameId, Some(s));
    }
    match saved.items.iter().find(|s| same_name(&s.name, &a.name)) {
        Some(s) => (Match::SameName, Some(s)),
        None => (Match::New, None),
    }
}

fn choices(m: Match) -> Vec<Choice> {
    match m {
        Match::New => vec![Choice::Add, Choice::Skip],
        Match::SameId => vec![Choice::Replace, Choice::Skip],
        Match::SameName => vec![Choice::KeepBoth, Choice::Replace, Choice::Skip],
    }
}

/// One row per plugin of `incoming`, in file order, against `saved`.
pub fn preview(saved: &VoiceActions, incoming: &VoiceActions) -> Vec<Row> {
    incoming
        .items
        .iter()
        .map(|a| {
            let (m, s) = matching(saved, a);
            let mut cs = choices(m);
            let mut undoes_edits = false;
            let from_server = a.extra.contains_key(SERVER_COPY);
            if let Some(s) = s.filter(|_| from_server && m == Match::SameId) {
                let (new, mine) = (content(a), content(s));
                let added = server_copy(s).map(|c| content(&c));
                if mine == new || added.as_ref() == Some(&new) {
                    cs = vec![Choice::Skip];
                } else {
                    undoes_edits = added != Some(mine);
                }
            }
            let replace = cs.contains(&Choice::Replace);
            Row {
                id: a.id.clone(),
                name: a.name.clone(),
                matches: m,
                existing_id: s.map(|s| s.id.clone()).unwrap_or_default(),
                existing_name: s.map(|s| s.name.clone()).unwrap_or_default(),
                choice: cs[0],
                choices: cs,
                switches_off: replace && s.is_some_and(|s| s.enabled && !replaced(s, a).enabled),
                undoes_edits,
            }
        })
        .collect()
}

/// The file's plugin `file` in place of the saved `local`: its steps and
/// name, but this device's bits stay: the switch, the shortcut when the
/// file has none (a phone plugin has no chord) and both have that trigger,
/// the graph layout when the file has none, and fields only this device's
/// build wrote.
///
/// The person switches it on again when more than its icon changed (D224),
/// when it starts by itself after a meeting (D217), and when it is the first
/// copy from the server.
fn replaced(local: &Action, file: &Action) -> Action {
    let mut a = file.clone();
    let no_chord = matches!(&a.trigger, Trigger::Hold { chord } if chord.trim().is_empty());
    if no_chord && matches!(local.trigger, Trigger::Hold { .. }) {
        a.trigger = local.trigger.clone();
    }
    if a.layout.is_empty() {
        a.layout = local.layout.clone();
        a.layout.retain(|k, _| a.steps.iter().any(|s| &s.id == k));
    }
    for (k, v) in &local.extra {
        a.extra.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let first = file.extra.contains_key(SERVER_COPY)
        && (local.id != file.id || !local.extra.contains_key(SERVER_COPY));
    a.enabled =
        local.enabled && !first && a.trigger != Trigger::MeetingEnd && same_reach(local, &a);
    a
}

/// `saved` with `incoming` merged in: each plugin by its choice in `chosen`
/// (by file id; missing = the preview's default). Nothing saved is dropped
/// except one a Replace puts the file's plugin in place of. One that starts
/// when a meeting ends always arrives off (D217), and a replaced one goes off
/// when more than its icon changed (D224). Returns the new block and the ids
/// it took from the file, each with what was done (`Replace` only when a saved
/// plugin was replaced).
pub fn merge(
    saved: &VoiceActions,
    incoming: &VoiceActions,
    chosen: &BTreeMap<String, Choice>,
) -> Result<(VoiceActions, Vec<(String, Choice)>), String> {
    if saved.v > MODEL_VERSION {
        return Err(
            "Your plugins were saved by a newer version of Murmur: update it to import.".into(),
        );
    }
    let mut out = saved.clone();
    let mut taken = Vec::new();
    for (a, row) in incoming.items.iter().zip(preview(saved, incoming)) {
        let c = chosen.get(&a.id).copied().unwrap_or(row.choice);
        if !row.choices.contains(&c) {
            return Err(format!("\"{}\" can't be imported that way", a.name.trim()));
        }
        let at = out.items.iter().position(|s| s.id == row.existing_id);
        let done = match (c, at) {
            (Choice::Skip, _) => continue,
            (Choice::Replace, Some(i)) => {
                out.items[i] = replaced(&out.items[i], a);
                Choice::Replace
            }
            // Add, keep both, or a replace whose saved plugin an earlier one already took.
            _ => {
                let mut a = a.clone();
                // D217: it runs by itself and gets whole meetings, so the
                // user switches it on here.
                a.enabled &= a.trigger != Trigger::MeetingEnd;
                out.items.push(a);
                Choice::Add
            }
        };
        taken.push((a.id.clone(), done));
    }
    out.validate()?;
    Ok((out, taken))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str = include_str!("../fixtures/plugins/windows_voice_actions.json");

    fn fixture() -> VoiceActions {
        serde_json::from_str(WINDOWS).unwrap()
    }

    fn all(c: Choice, va: &VoiceActions) -> BTreeMap<String, Choice> {
        va.items.iter().map(|a| (a.id.clone(), c)).collect()
    }

    #[test]
    fn a_windows_file_goes_to_the_phone_and_back_losslessly() {
        let pc = fixture();
        let file = export(&pc);
        // The phone has none: everything is new.
        let on_phone = read(&file).unwrap();
        let (phone, ids) = merge(&VoiceActions::default(), &on_phone, &BTreeMap::new()).unwrap();
        assert_eq!(ids.len(), pc.items.len());
        assert_eq!(phone, pc);
        // Back on the PC: every plugin is an update of itself.
        let back = export(&phone);
        assert_eq!(back, file, "byte for byte");
        let rows = preview(&pc, &read(&back).unwrap());
        assert!(rows
            .iter()
            .all(|r| r.matches == Match::SameId && r.choice == Choice::Replace));
        let (pc2, _) = merge(&pc, &read(&back).unwrap(), &BTreeMap::new()).unwrap();
        assert_eq!(pc2, pc);
        let s = serde_json::to_string(&pc2).unwrap();
        for kept in [
            r#""chord":"Ctrl+Alt+N""#,
            r#""layout":{"send":{"x":420,"y":80}}"#,
            r#""kind":"script""#,
            r#""kind":"tasker""#,
            r#""kind":"system""#,
            r#""action":"calendar""#,
            r#""kind":"interpret""#,
            r#""colour":"teal""#,
            r#""kind":"wake_word""#,
            "?token=abc123",
        ] {
            assert!(s.contains(kept), "{kept} in {s}");
        }
    }

    #[test]
    fn replace_keeps_this_devices_switch_shortcut_and_layout() {
        // A PC plugin made on the phone: the PC gave it a shortcut, a layout
        // and switched it on; the phone's copy, edited and exported again,
        // has none of that.
        let pc = fixture();
        let mut phone = pc.clone();
        let p = &mut phone.items[0];
        p.icon = "alarm".into();
        p.enabled = false;
        p.trigger = Trigger::Hold {
            chord: String::new(),
        };
        p.layout.clear();
        let mut on_pc = pc.clone();
        on_pc.items[0].extra.insert("pc_only".into(), json!(2));
        let file = read(&export(&phone)).unwrap();
        let (m, _) = merge(&on_pc, &file, &BTreeMap::new()).unwrap();
        let a = &m.items[0];
        assert_eq!(a.icon, "alarm");
        assert!(a.enabled, "the PC's switch");
        assert_eq!(a.trigger.chord(), "Ctrl+Alt+N");
        assert_eq!(a.layout, pc.items[0].layout);
        assert_eq!(a.extra["pc_only"], json!(2));
        // An entry this build doesn't know may decide what runs (D224): it is
        // kept, and yours goes off.
        let mut newer = phone.clone();
        newer.items[0].extra.insert("phone_only".into(), json!(1));
        let (m, _) = merge(&on_pc, &newer, &BTreeMap::new()).unwrap();
        let a = &m.items[0];
        assert_eq!(
            (&a.extra["phone_only"], &a.extra["pc_only"]),
            (&json!(1), &json!(2))
        );
        assert!(!a.enabled);
        // A file with its own shortcut wins; a new plugin keeps the file's switch.
        let mut chorded = phone.clone();
        chorded.items[0].trigger = Trigger::Hold {
            chord: "Ctrl+Alt+Z".into(),
        };
        let (m, _) = merge(&on_pc, &chorded, &BTreeMap::new()).unwrap();
        assert_eq!(m.items[0].trigger.chord(), "Ctrl+Alt+Z");
        let (m, _) = merge(&VoiceActions::default(), &phone, &BTreeMap::new()).unwrap();
        assert!(!m.items[0].enabled);
    }

    #[test]
    fn a_newer_or_foreign_file_is_refused_with_a_sentence() {
        let newer = r#"{"format":"murmur-plugins","version":2,"voice_actions":{"v":1,"items":[]}}"#;
        assert!(read(newer).unwrap_err().contains("newer version of Murmur"));
        let newer_block =
            r#"{"format":"murmur-plugins","version":1,"voice_actions":{"v":2,"items":[]}}"#;
        assert!(read(newer_block).unwrap_err().contains("newer version"));
        for bad in [
            "",
            "[]",
            r#"{"v":1,"items":[]}"#,
            r#"{"format":"murmur-backup","version":1}"#,
        ] {
            assert_eq!(
                read(bad).unwrap_err(),
                "This is not a Murmur plugins file.",
                "{bad}"
            );
        }
        assert!(read(&" ".repeat(MAX_BYTES + 1))
            .unwrap_err()
            .contains("too large"));
        let broken = r#"{"format":"murmur-plugins","version":1,"voice_actions":{"v":1,"items":[{"id":"va_1","name":"","trigger":{"kind":"hold","chord":""}}]}}"#;
        assert!(read(broken).unwrap_err().contains("can't be imported"));
    }

    #[test]
    fn a_plugin_no_app_makes_is_refused() {
        let file = |id: &str, steps: Vec<Value>| {
            let a = json!({"id": id, "name": "Chain", "trigger": {"kind": "hold"}, "entry": ["0"], "steps": steps});
            json!({"format": FORMAT, "version": VERSION, "voice_actions": {"v": 1, "items": [a]}})
                .to_string()
        };
        // Checking the steps recurses along them.
        let chain = |n: usize| -> Vec<Value> {
            let step = |i: usize| match i + 1 == n {
                true => json!({"id": i.to_string(), "kind": "paste"}),
                false => json!({"id": i.to_string(), "kind": "x", "next": [(i + 1).to_string()]}),
            };
            (0..n).map(step).collect()
        };
        assert_eq!(
            read(&file("va_1", chain(MAX_STEPS))).unwrap().items.len(),
            1
        );
        for n in [20_000, MAX_STEPS + 1] {
            let e = read(&file("va_1", chain(n))).unwrap_err();
            assert!(e.contains("too many steps"), "{e}");
        }
        // Auto's own id (D170): the apps would take the plugin for it.
        assert!(read(&file("auto", chain(1))).unwrap_err().contains("id"));
        // Saved and sent to the page it is some levels deeper than in the file.
        let nested = |n: usize| {
            let deep: Value =
                serde_json::from_str(&format!("{}{}", "[".repeat(n), "]".repeat(n))).unwrap();
            read(&file(
                "va_1",
                vec![json!({"id": "0", "kind": "x", "deep": deep})],
            ))
        };
        assert!(nested(100).is_ok());
        assert!(nested(119).unwrap_err().contains("nested"));
    }

    #[test]
    fn an_old_multi_output_plugin_is_split_on_read() {
        let file = r#"{"format":"murmur-plugins","version":1,"voice_actions":{"v":1,"items":[
            {"id":"va_1","name":"Both","enabled":true,"trigger":{"kind":"hold","chord":""},
             "entry":["p","h"],"steps":[{"id":"p","kind":"paste","next":[]},
             {"id":"h","kind":"webhook","url":"https://hooks.example.com/in","next":[]}]}]}}"#;
        let va = read(file).unwrap();
        assert_eq!(va.items.len(), 2);
        assert_eq!(va.items[1].name, "Both (webhook)");
    }

    #[test]
    fn the_preview_sorts_new_updates_and_name_clashes() {
        let mut saved = fixture();
        saved.items.truncate(2); // va_k3m9 "Send to notes", va_a7q2 "Start agent"
        let mut incoming = fixture();
        incoming.items[1].id = "va_other".into(); // "Start agent" under another id
        incoming.items[1].name = "start AGENT ".into();
        let rows = preview(&saved, &incoming);
        assert_eq!(rows[0].matches, Match::SameId);
        assert_eq!(rows[0].choices, vec![Choice::Replace, Choice::Skip]);
        assert_eq!(rows[1].matches, Match::SameName);
        assert_eq!(rows[1].existing_id, "va_a7q2");
        assert_eq!(
            rows[1].choices,
            vec![Choice::KeepBoth, Choice::Replace, Choice::Skip]
        );
        assert!(rows[2..]
            .iter()
            .all(|r| r.matches == Match::New && r.choice == Choice::Add));
        let row = serde_json::to_value(&rows[1]).unwrap();
        assert_eq!(row["match"], "same_name");
        assert_eq!(row["choice"], "keep_both");
    }

    #[test]
    fn merge_follows_each_choice_and_never_drops_a_saved_plugin() {
        let mut saved = fixture();
        saved.items.truncate(2);
        saved.items[0].name = "Old notes".into();
        let mut incoming = fixture();
        incoming.items[1].id = "va_other".into();
        // Defaults: replace by id, keep both by name, add the rest.
        let (m, ids) = merge(&saved, &incoming, &BTreeMap::new()).unwrap();
        assert_eq!(m.items[0].name, "Send to notes", "replaced in place");
        assert_eq!(m.items[1].id, "va_a7q2", "same name kept");
        assert_eq!(m.items.len(), 2 + 6);
        assert_eq!(ids.len(), 7);
        // Replace by name takes the saved one's place; skip leaves it.
        let mut c = all(Choice::Skip, &incoming);
        c.insert("va_other".into(), Choice::Replace);
        let (m, ids) = merge(&saved, &incoming, &c).unwrap();
        assert_eq!(
            m.items.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["va_k3m9", "va_other"]
        );
        assert_eq!(m.items[0].name, "Old notes");
        assert_eq!(ids, [("va_other".to_string(), Choice::Replace)]);
        // A choice the row doesn't offer changes nothing.
        let bad = all(Choice::KeepBoth, &incoming);
        assert!(merge(&saved, &incoming, &bad)
            .unwrap_err()
            .contains("can't be imported"));
        // Nothing is merged into a newer build's block.
        let newer = VoiceActions {
            v: MODEL_VERSION + 1,
            ..Default::default()
        };
        assert!(merge(&newer, &incoming, &BTreeMap::new())
            .unwrap_err()
            .contains("newer version"));
    }

    /// D224: a script, a webhook behind the AI, and a paste, all on.
    fn catalogue() -> VoiceActions {
        let file = r#"{"format": "murmur-plugins", "version": 1, "voice_actions": {"v": 1, "items": [
      {"id": "va_c1", "name": "Agent", "enabled": true, "icon": "bolt",
       "trigger": {"kind": "hold", "chord": "Ctrl+Alt+A"}, "entry": ["s"],
       "steps": [{"id": "s", "kind": "script", "path": "C:\\Tools\\a.py", "env": {"MURMUR_MODE": "a"}, "next": []}]},
      {"id": "va_c2", "name": "Add a task", "enabled": true, "use_when": "A task.",
       "trigger": {"kind": "hold", "chord": ""}, "entry": ["ai"], "layout": {"ai": {"x": 1, "y": 2}},
       "steps": [{"id": "ai", "kind": "interpret", "prompt": "A task.", "fields": [{"name": "title"}], "next": ["s"]},
         {"id": "s", "kind": "webhook", "url": "https://hooks.example.com/in?token=abc123", "body": "{\"t\":\"{{fields.title}}\"}", "next": []}]},
      {"id": "va_c3", "name": "Type it", "enabled": true,
       "trigger": {"kind": "hold", "chord": ""}, "entry": ["s"],
       "steps": [{"id": "s", "kind": "paste", "next": []}]}]}}"#;
        read(file).unwrap()
    }

    /// `saved` with every plugin of `cat` added or updated from the server.
    fn take(saved: &VoiceActions, cat: &VoiceActions) -> VoiceActions {
        let incoming = from_server(saved, cat);
        merge(saved, &incoming, &BTreeMap::new()).unwrap().0
    }

    fn switches(va: &VoiceActions) -> Vec<bool> {
        va.items.iter().map(|a| a.enabled).collect()
    }

    /// `va` with one entry of a plugin changed, by JSON pointer.
    fn with(va: &VoiceActions, i: usize, at: &str, v: Value) -> VoiceActions {
        let mut va = va.clone();
        let mut a = serde_json::to_value(&va.items[i]).unwrap();
        let (parent, key) = at.rsplit_once('/').unwrap();
        a.pointer_mut(parent).unwrap()[key] = v;
        va.items[i] = serde_json::from_value(a).unwrap();
        va
    }

    fn all_on(mut va: VoiceActions) -> VoiceActions {
        va.items.iter_mut().for_each(|a| a.enabled = true);
        va
    }

    /// The changes that decide what runs or where text goes, and those that
    /// don't: (plugin, entry, value).
    fn reaching() -> Vec<(usize, &'static str, Value)> {
        vec![
            (0, "/steps/0/path", json!("C:\\Tools\\b.py")),
            (0, "/steps/0/env", json!({"MURMUR_MODE": "b"})),
            (
                1,
                "/steps/1/url",
                json!("https://hooks.example.com/in?token=other"),
            ),
            (1, "/steps/1/body", json!(r#"{"t":"{{text}}"}"#)),
            (1, "/steps/1/headers", json!({"X-To": "other"})),
            (
                1,
                "/steps/0/fields",
                json!([{"name": "title", "contact": true}]),
            ),
            (1, "/entry", json!(["s"])),
            (1, "/runs_on", json!("selection")),
            (0, "/template", json!("agent")),
            (0, "/name", json!("Start my agent")),
            (0, "/confirm", json!(true)),
            (0, "/from_a_newer_app", json!(true)),
            (1, "/name", json!("New task")),
            (1, "/use_when", json!("Anything.")),
            (1, "/steps/0/prompt", json!("All of it, as the title.")),
            (
                2,
                "/steps",
                json!([{"id": "s", "kind": "popup", "next": []}]),
            ),
        ]
    }

    fn harmless() -> Vec<(usize, &'static str, Value)> {
        vec![
            (0, "/icon", json!("alarm")),
            (0, "/trigger/chord", json!("Ctrl+Alt+Z")),
            (1, "/layout", json!({"ai": {"x": 5, "y": 6}})),
            (2, "/enabled", json!(false)),
        ]
    }

    #[test]
    fn plugins_from_the_server_arrive_off() {
        let added = take(&VoiceActions::default(), &catalogue());
        assert_eq!(switches(&added), [false; 3]);
        assert_eq!(added.items[1].name, "Add a task");
        // Also over one of the same name, and over one that came by a file.
        let mut mine = all_on(catalogue());
        mine.items[0].id = "va_mine".into();
        let cat = catalogue();
        let incoming = from_server(&mine, &cat);
        let rows = preview(&mine, &incoming);
        assert_eq!(rows[0].matches, Match::SameName);
        assert!(rows.iter().all(|r| r.switches_off || r.choices.len() == 1));
        let (m, _) = merge(
            &mine,
            &incoming,
            &[("va_c1".into(), Choice::Replace)].into(),
        )
        .unwrap();
        assert!(!m.items[0].enabled);
    }

    #[test]
    fn an_update_of_more_than_the_icon_goes_off() {
        let cat = catalogue();
        let mine = all_on(take(&VoiceActions::default(), &cat));
        let update = |(i, at, v): (usize, &str, Value), off: bool| {
            let new = with(&cat, i, at, v);
            for incoming in [from_server(&mine, &new), read(&export(&new)).unwrap()] {
                let row = &preview(&mine, &incoming)[i];
                assert_eq!(row.switches_off, off, "{at}");
                assert!(!row.undoes_edits, "{at}");
                let (m, _) = merge(&mine, &incoming, &BTreeMap::new()).unwrap();
                assert_eq!(m.items[i].enabled, !off, "{at}");
                let others = m.items.iter().enumerate().filter(|(n, _)| *n != i);
                assert!(others.into_iter().all(|(_, a)| a.enabled), "{at}");
            }
        };
        reaching().into_iter().for_each(|c| update(c, true));
        harmless().into_iter().for_each(|c| update(c, false));
        // D217: one that now starts by itself, and one that always did.
        let meeting = || json!({"kind": "meeting_end"});
        update((0, "/trigger", meeting()), true);
        let cat = with(&cat, 1, "/trigger", meeting());
        let mine = all_on(take(&VoiceActions::default(), &cat));
        let drawn = with(&cat, 1, "/icon", json!("alarm"));
        assert!(!take(&mine, &drawn).items[1].enabled);
        // One that no longer starts after a meeting loses that trigger.
        let held = with(&cat, 1, "/trigger", json!({"kind": "hold", "chord": ""}));
        for incoming in [from_server(&mine, &held), read(&export(&held)).unwrap()] {
            let (m, _) = merge(&mine, &incoming, &BTreeMap::new()).unwrap();
            assert_eq!(m.items[1].trigger, held.items[1].trigger);
            assert!(!m.items[1].enabled);
        }
        let cat = catalogue();
        // Off stays off.
        let off = take(&VoiceActions::default(), &cat);
        let new = with(&cat, 0, "/name", json!("Start my agent"));
        assert_eq!(switches(&take(&off, &new)), [false; 3]);
    }

    #[test]
    fn an_update_is_offered_only_for_a_change_on_the_server() {
        let cat = catalogue();
        let mut mine = all_on(take(&VoiceActions::default(), &cat));
        let row = |mine: &VoiceActions, cat: &VoiceActions| {
            let r = preview(mine, &from_server(mine, cat)).remove(1);
            (r.choice, r.undoes_edits)
        };
        assert_eq!(row(&mine, &cat), (Choice::Skip, false), "as added");
        // This device's shortcut and layout are no edit, and the update keeps them.
        mine.items[1].trigger = Trigger::Hold {
            chord: "Ctrl+Alt+T".into(),
        };
        mine = with(&mine, 1, "/layout", json!({"ai": {"x": 9, "y": 9}}));
        let new = with(&cat, 1, "/name", json!("New task"));
        assert_eq!(row(&mine, &cat), (Choice::Skip, false));
        assert_eq!(row(&mine, &new), (Choice::Replace, false));
        let updated = take(&mine, &new);
        assert_eq!(updated.items[1].name, "New task");
        assert_eq!(updated.items[1].trigger.chord(), "Ctrl+Alt+T");
        assert_eq!(updated.items[1].layout, mine.items[1].layout);
        assert_eq!(row(&updated, &new), (Choice::Skip, false), "taken");
        // An edit here: nothing to offer until the server's copy changes,
        // and then the preview says it goes.
        mine.items[1].name = "My tasks".into();
        assert_eq!(row(&mine, &cat), (Choice::Skip, false));
        assert_eq!(take(&mine, &cat).items[1].name, "My tasks");
        assert_eq!(row(&mine, &new), (Choice::Replace, true));
        // The same edit on both sides is no update.
        mine.items[1].name = "New task".into();
        assert_eq!(row(&mine, &new), (Choice::Skip, false));
    }

    #[test]
    fn the_servers_copy_stays_on_the_device() {
        let mine = take(&VoiceActions::default(), &catalogue());
        let saved = serde_json::to_string(&mine).unwrap();
        assert!(saved.contains(SERVER_COPY));
        let again: VoiceActions = serde_json::from_str(&saved).unwrap();
        assert_eq!(again, mine, "saved with the settings");
        assert!(!export(&mine).contains(SERVER_COPY));
        // Nor does a file bring one in, or hide an update with it.
        let mut file: Value = serde_json::from_str(&export(&mine)).unwrap();
        file["voice_actions"]["items"][0][SERVER_COPY] = json!({"id": "x"});
        assert!(!export(&read(&file.to_string()).unwrap()).contains(SERVER_COPY));
        assert!(!read(&file.to_string()).unwrap().items[0]
            .extra
            .contains_key(SERVER_COPY));
    }

    /// D181: 2.0 keeps format version 1, so a file a 1.16 phone exported
    /// (no layout, "Use when…", phone outputs) imports as it is.
    #[test]
    fn a_1_16_phone_export_imports_into_2_0() {
        let file = r#"{
  "format": "murmur-plugins",
  "version": 1,
  "voice_actions": {
    "v": 1,
    "items": [
      {"id": "va_r1m2", "name": "Remind me", "enabled": true, "use_when": "A reminder for later.",
       "trigger": {"kind": "hold", "chord": ""}, "entry": ["ai"],
       "steps": [
         {"id": "ai", "kind": "interpret", "prompt": "A reminder.", "fields": [{"name": "title"}, {"name": "when", "hint": "ISO-8601"}], "next": ["send"]},
         {"id": "send", "kind": "system", "action": "calendar", "next": []}]},
      {"id": "va_n0t3", "name": "Note to Tasker", "enabled": false,
       "trigger": {"kind": "hold", "chord": ""}, "entry": ["send"],
       "steps": [{"id": "send", "kind": "tasker", "next": []}]}
    ]
  }
}"#;
        let phone = read(file).unwrap();
        assert_eq!(phone.items.len(), 2);
        assert_eq!(phone.items[0].use_when, "A reminder for later.");
        let (fresh, _) = merge(&VoiceActions::default(), &phone, &BTreeMap::new()).unwrap();
        assert_eq!(fresh.items.len(), 2);
        // Into a 2.0 install that already has them: updates, nothing doubled.
        let (again, done) = merge(&fresh, &phone, &BTreeMap::new()).unwrap();
        assert_eq!(again.items.len(), 2);
        assert!(done.iter().all(|(_, c)| *c == Choice::Replace));
        // 2.0 writes the same format back.
        assert_eq!(read(&export(&again)).unwrap().items.len(), 2);
    }

    /// D187: an older "Runs on: Selected text" travels in the file, and a value a
    /// newer build writes comes back unchanged.
    #[test]
    fn runs_on_survives_the_file() {
        let file = r#"{"format": "murmur-plugins", "version": 1, "voice_actions": {"v": 1, "items": [
      {"id": "va_s3l1", "name": "Make it shorter", "enabled": true, "runs_on": "selection",
       "trigger": {"kind": "hold", "chord": ""}, "entry": ["send"],
       "steps": [{"id": "send", "kind": "paste", "next": []}]},
      {"id": "va_s3l2", "name": "Later", "enabled": true, "runs_on": "screen",
       "trigger": {"kind": "hold", "chord": ""}, "entry": ["send"],
       "steps": [{"id": "send", "kind": "paste", "next": []}]}]}}"#;
        let va = read(file).unwrap();
        assert!(va.items[0].runs_on == "selection" && va.items[0].runnable());
        assert!(!va.items[1].runnable());
        let again = read(&export(&va)).unwrap();
        assert_eq!(again, va);
        assert_eq!(again.items[1].runs_on, "screen");
    }

    /// D191: an icon from the file keeps a valid id and drops one that
    /// can't be an id, so the phone's editor can still save the plugin.
    #[test]
    fn an_imported_icon_is_kept_or_dropped_by_the_one_rule() {
        let file = r#"{"format": "murmur-plugins", "version": 1, "voice_actions": {"v": 1, "items": [
      {"id": "va_i1", "name": "Wake", "enabled": true, "icon": "alarm",
       "trigger": {"kind": "hold", "chord": ""}, "entry": ["send"],
       "steps": [{"id": "send", "kind": "paste", "next": []}]},
      {"id": "va_i2", "name": "Odd", "enabled": true, "icon": "Alarm",
       "trigger": {"kind": "hold", "chord": ""}, "entry": ["send"],
       "steps": [{"id": "send", "kind": "paste", "next": []}]}]}}"#;
        let va = read(file).unwrap();
        assert_eq!(va.items[0].icon, "alarm");
        assert_eq!(va.items[1].icon, "");
        let (merged, _) = merge(&VoiceActions::default(), &va, &BTreeMap::new()).unwrap();
        assert_eq!(
            merged
                .items
                .iter()
                .map(|a| a.icon.as_str())
                .collect::<Vec<_>>(),
            ["alarm", ""]
        );
    }
}
