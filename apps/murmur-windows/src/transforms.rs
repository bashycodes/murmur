//! D189: the retired Transforms (D32) of an older `prefs.json`. Each saved
//! transform becomes a selected-text plugin once ([`to_plugins`], run by
//! `Prefs::migrate` at rev 14): an AI step whose prompt is the
//! transform's instruction, then Paste here, under the same name and
//! shortcut. The saved value itself is kept with its shortcuts cleared
//! ([`without_shortcuts`]), so an older build still reads its transforms
//! after a downgrade and none of their chords clashes with the plugins'.
//! Auto apply and "view changes" have no plugin equivalent and are
//! dropped.

use crate::hotkeys::{Chord, Key};
use murmur_core::actions::{Action, Field, Step, StepKind, Trigger, RUNS_ON_SELECTION};
use murmur_core::transform::{self as core, Transform};
use serde::Deserialize;
use serde_json::Value;

/// One saved transform and its shortcut (D32's `transforms::Item`).
#[derive(Deserialize)]
struct Item {
    transform: Transform,
    #[serde(default, deserialize_with = "crate::hotkeys::chord::optional_chord")]
    shortcut: Option<Chord>,
}

/// `prefs.transforms` as D32 / D120 saved it; what migration reads of it.
#[derive(Deserialize)]
#[serde(default)]
struct Saved {
    items: Vec<Item>,
    /// D32's opt-in, retired by D120 but still in files saved before it.
    enabled: Option<bool>,
}

impl Default for Saved {
    /// D32 read `transforms` without `items` as the built-ins, on their
    /// D109 shortcuts.
    fn default() -> Self {
        Saved {
            items: core::builtins()
                .into_iter()
                .map(|transform| Item {
                    shortcut: builtin_shortcuts(&transform.id).map(|(_, new)| new),
                    transform,
                })
                .collect(),
            enabled: None,
        }
    }
}

/// A built-in's (D32 default, D109 default) shortcut: Win+Alt+1 / 2, then
/// Win+Shift+Q / W.
fn builtin_shortcuts(id: &str) -> Option<(Chord, Chord)> {
    let (old, new) = match id {
        core::POLISH => ('1', 'Q'),
        core::PROMPT_ENGINEER => ('2', 'W'),
        _ => return None,
    };
    Some((
        Chord::new([Key::Win, Key::Alt, Key::Vk(old as u16)]),
        Chord::new([Key::Win, Key::Shift, Key::Vk(new as u16)]),
    ))
}

/// The New plugin template a built-in becomes (`ui/src/lib/voice-action-templates.ts`).
fn template(id: &str) -> &'static str {
    match id {
        core::POLISH => "polish",
        core::PROMPT_ENGINEER => "prompt_builder",
        _ => "",
    }
}

/// The plugins `saved` (the file's `transforms`; `None` = a file from
/// before D32: none) becomes, in its order. Ids are
/// `va_tf_<transform id>`, never one in `taken`. `d109`: the file is from
/// before D109 (rev < 6), so a built-in still on Win+Alt+1 / 2 moves to
/// Win+Shift+Q / W. `free` says whether a chord is free; one that is not
/// is dropped (the plugin keeps no shortcut). With the opt-in saved off
/// every plugin is off. A value that doesn't read as transforms gives
/// none.
pub fn to_plugins(
    saved: Option<&Value>,
    d109: bool,
    taken: &[String],
    free: &dyn Fn(&Chord) -> bool,
) -> Vec<Action> {
    let Some(Ok(saved)) = saved.map(Saved::deserialize) else {
        return Vec::new();
    };
    let enabled = saved.enabled != Some(false);
    let mut ids: Vec<String> = taken.to_vec();
    let mut chords: Vec<Chord> = Vec::new();
    let mut out = Vec::new();
    for it in saved.items {
        let t = it.transform;
        let mut chord = it.shortcut;
        if d109 {
            if let Some((old, new)) = builtin_shortcuts(&t.id) {
                if chord.as_ref() == Some(&old) && free(&new) && !chords.contains(&new) {
                    chord = Some(new);
                }
            }
        }
        let chord = chord.filter(|c| free(c) && !chords.contains(c));
        chords.extend(chord.clone());
        let base = format!("va_tf_{}", t.id.trim());
        let mut id = base.clone();
        let mut k = 2;
        while ids.contains(&id) {
            id = format!("{base}_{k}");
            k += 1;
        }
        ids.push(id.clone());
        out.push(Action {
            id,
            name: t.name.trim().to_string(),
            enabled,
            template: template(&t.id).into(),
            use_when: String::new(),
            runs_on: RUNS_ON_SELECTION.into(),
            trigger: Trigger::Hold {
                chord: chord.map(|c| c.to_string()).unwrap_or_default(),
            },
            entry: vec!["ai".into()],
            layout: Default::default(),
            steps: vec![
                Step {
                    id: "ai".into(),
                    kind: StepKind::Interpret {
                        prompt: t.instruction.trim().to_string(),
                        fields: vec![Field {
                            name: "text".into(),
                            hint: "the rewritten text".into(),
                        }],
                    },
                    next: vec!["paste".into()],
                    extra: Default::default(),
                },
                Step {
                    id: "paste".into(),
                    kind: StepKind::Paste,
                    next: Vec::new(),
                    extra: Default::default(),
                },
            ],
            extra: Default::default(),
        });
    }
    out
}

/// `saved` with every shortcut cleared (items' and "view changes"), for an
/// older build to read after a downgrade.
pub fn without_shortcuts(mut saved: Value) -> Value {
    if let Some(items) = saved.get_mut("items").and_then(Value::as_array_mut) {
        for it in items.iter_mut().filter_map(Value::as_object_mut) {
            it.insert("shortcut".into(), Value::Null);
        }
    }
    if let Some(o) = saved.as_object_mut() {
        o.insert("view_changes".into(), "".into());
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn any(_: &Chord) -> bool {
        true
    }

    /// A rev-13 `transforms` with a renamed built-in, a custom one and the
    /// opt-in as `on` (synthetic text).
    fn saved(on: Option<bool>) -> Value {
        let mut v = json!({
            "auto_apply": "polish",
            "view_changes": "Win+Alt+O",
            "items": [
                {"transform": {"id": "polish", "name": " Tidy up ", "description": "Clearer",
                               "instruction": " Make this clearer. "}, "shortcut": "Win+Shift+Q"},
                {"transform": {"id": "bullets", "name": "Bullets", "description": "",
                               "instruction": "Turn this into a bulleted list."}, "shortcut": null}
            ]
        });
        if let Some(on) = on {
            v["enabled"] = on.into();
        }
        v
    }

    #[test]
    fn each_transform_becomes_a_selected_text_plugin_golden() {
        let got = to_plugins(Some(&saved(None)), false, &[], &any);
        let got: Vec<Value> = got
            .iter()
            .map(|a| serde_json::to_value(a).unwrap())
            .collect();
        assert_eq!(
            got,
            [
                json!({"id": "va_tf_polish", "name": "Tidy up", "enabled": true,
                    "template": "polish", "runs_on": "selection",
                    "trigger": {"kind": "hold", "chord": "Win+Shift+Q"}, "entry": ["ai"],
                    "steps": [
                        {"id": "ai", "kind": "interpret", "prompt": "Make this clearer.",
                         "fields": [{"name": "text", "hint": "the rewritten text"}], "next": ["paste"]},
                        {"id": "paste", "kind": "paste", "next": []}]}),
                json!({"id": "va_tf_bullets", "name": "Bullets", "enabled": true,
                    "runs_on": "selection",
                    "trigger": {"kind": "hold", "chord": ""}, "entry": ["ai"],
                    "steps": [
                        {"id": "ai", "kind": "interpret", "prompt": "Turn this into a bulleted list.",
                         "fields": [{"name": "text", "hint": "the rewritten text"}], "next": ["paste"]},
                        {"id": "paste", "kind": "paste", "next": []}]}),
            ]
        );
    }

    #[test]
    fn the_opt_in_saved_off_leaves_them_off() {
        for (on, enabled) in [(Some(false), false), (Some(true), true), (None, true)] {
            let got = to_plugins(Some(&saved(on)), false, &[], &any);
            assert!(got.iter().all(|a| a.enabled == enabled), "{on:?}");
        }
    }

    #[test]
    fn no_items_are_the_builtins_and_no_transforms_none() {
        assert!(to_plugins(None, false, &[], &any).is_empty());
        let got = to_plugins(Some(&json!({"enabled": true})), false, &[], &any);
        let names: Vec<_> = got.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Polish", "Prompt Builder"]);
        let keys: Vec<_> = got.iter().map(|a| a.trigger.chord()).collect();
        assert_eq!(keys, ["Win+Shift+Q", "Win+Shift+W"]);
        assert_eq!(got[1].template, "prompt_builder");
        assert!(to_plugins(Some(&json!({"items": []})), false, &[], &any).is_empty());
        assert!(
            to_plugins(Some(&json!({"items": "junk"})), false, &[], &any).is_empty(),
            "an unreadable value gives none"
        );
    }

    #[test]
    fn a_taken_chord_or_id_is_never_reused() {
        let qw = |c: &Chord| c.to_string() != "Win+Shift+Q";
        let got = to_plugins(Some(&saved(None)), false, &["va_tf_polish".into()], &qw);
        assert_eq!(got[0].id, "va_tf_polish_2");
        assert_eq!(got[0].trigger.chord(), "", "its chord was taken");
    }

    #[test]
    fn d109_moves_an_untouched_old_default_once() {
        let v = json!({"items": [
            {"transform": {"id": "polish", "name": "Polish", "instruction": "x"}, "shortcut": "Win+Alt+1"},
            {"transform": {"id": "prompt_engineer", "name": "Prompt Builder", "instruction": "y"},
             "shortcut": "Win+Alt+2"}]});
        let chords = |d109, free: &dyn Fn(&Chord) -> bool| -> Vec<String> {
            to_plugins(Some(&v), d109, &[], free)
                .iter()
                .map(|a| a.trigger.chord().to_string())
                .collect()
        };
        assert_eq!(chords(true, &any), ["Win+Shift+Q", "Win+Shift+W"]);
        assert_eq!(chords(false, &any), ["Win+Alt+1", "Win+Alt+2"]);
        let no_w = |c: &Chord| c.to_string() != "Win+Shift+W";
        assert_eq!(chords(true, &no_w), ["Win+Shift+Q", "Win+Alt+2"]);
    }

    #[test]
    fn the_builtins_are_the_new_plugin_templates_word_for_word() {
        let ui = include_str!("../ui/src/lib/voice-action-templates.ts");
        for t in core::builtins() {
            assert!(ui.contains(&t.instruction), "{}", t.name);
            assert!(
                ui.contains(&format!("id: \"{}\"", template(&t.id))),
                "{}",
                t.name
            );
        }
    }

    #[test]
    fn the_kept_value_has_no_shortcuts_and_still_reads() {
        let kept = without_shortcuts(saved(Some(true)));
        assert_eq!(kept["items"][0]["shortcut"], Value::Null);
        assert_eq!(kept["view_changes"], "");
        assert_eq!(kept["auto_apply"], "polish");
        let again = to_plugins(Some(&kept), false, &[], &any);
        assert_eq!(again.len(), 2);
        assert!(again.iter().all(|a| a.trigger.chord().is_empty()));
    }
}
