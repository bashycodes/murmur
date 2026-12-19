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
    /// The transform run on every dictation (dropped by D189).
    auto_apply: Option<String>,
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
            auto_apply: None,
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
/// before D32: none) becomes, in its order, with what the user should be
/// told ([`Migrated::notes`]). Ids are `va_tf_<transform id>`; a transform
/// whose id is in `taken` already has its plugin (a downgraded build saved
/// rev 13 again) and is skipped. `d109`: the file is from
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
) -> Migrated {
    let mut m = Migrated::default();
    let Some(Ok(saved)) = saved.map(Saved::deserialize) else {
        return m;
    };
    let enabled = saved.enabled != Some(false);
    let mut chords: Vec<Chord> = Vec::new();
    for it in saved.items {
        let t = it.transform;
        let id = format!("va_tf_{}", t.id.trim());
        if taken.contains(&id) {
            continue;
        }
        let mut chord = it.shortcut;
        if d109 {
            if let Some((old, new)) = builtin_shortcuts(&t.id) {
                if chord.as_ref() == Some(&old) && free(&new) && !chords.contains(&new) {
                    chord = Some(new);
                }
            }
        }
        let name = t.name.trim().to_string();
        if let Some(c) = chord.as_ref().filter(|c| !free(c) || chords.contains(c)) {
            m.notes
                .push(format!("{name} has no shortcut: {c} is another shortcut's"));
            chord = None;
        }
        chords.extend(chord.clone());
        // An edited built-in is the user's own, not the template.
        let builtin = core::builtins()
            .into_iter()
            .any(|b| b.id == t.id && b.instruction.trim() == t.instruction.trim());
        m.plugins.push(Action {
            id,
            name,
            enabled,
            template: if builtin { template(&t.id) } else { "" }.into(),
            use_when: String::new(),
            runs_on: RUNS_ON_SELECTION.into(),
            confirm: false,
            icon: String::new(),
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
                            ..Default::default()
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
    if saved.auto_apply.is_some_and(|a| !a.trim().is_empty()) && !m.plugins.is_empty() {
        m.notes
            .push("Running a transform on every dictation is gone: plugins can't do that".into());
    }
    m
}

/// What [`to_plugins`] made.
#[derive(Debug, Default)]
pub struct Migrated {
    pub plugins: Vec<Action>,
    /// One line per thing the user should know: a shortcut dropped, auto
    /// apply gone.
    pub notes: Vec<String>,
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

    fn plugins(
        saved: Option<&Value>,
        d109: bool,
        taken: &[String],
        free: &dyn Fn(&Chord) -> bool,
    ) -> Vec<Action> {
        to_plugins(saved, d109, taken, free).plugins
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
        let got = plugins(Some(&saved(None)), false, &[], &any);
        let got: Vec<Value> = got
            .iter()
            .map(|a| serde_json::to_value(a).unwrap())
            .collect();
        assert_eq!(
            got,
            [
                // Its instruction was edited: the user's own, not the template.
                json!({"id": "va_tf_polish", "name": "Tidy up", "enabled": true,
                    "runs_on": "selection",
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
            let got = plugins(Some(&saved(on)), false, &[], &any);
            assert!(got.iter().all(|a| a.enabled == enabled), "{on:?}");
        }
    }

    #[test]
    fn no_items_are_the_builtins_and_no_transforms_none() {
        assert!(plugins(None, false, &[], &any).is_empty());
        let got = plugins(Some(&json!({"enabled": true})), false, &[], &any);
        let names: Vec<_> = got.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Polish", "Prompt Builder"]);
        let keys: Vec<_> = got.iter().map(|a| a.trigger.chord()).collect();
        assert_eq!(keys, ["Win+Shift+Q", "Win+Shift+W"]);
        assert_eq!(got[1].template, "prompt_builder");
        assert!(plugins(Some(&json!({"items": []})), false, &[], &any).is_empty());
        assert!(
            plugins(Some(&json!({"items": "junk"})), false, &[], &any).is_empty(),
            "an unreadable value gives none"
        );
    }

    #[test]
    fn a_taken_chord_is_dropped_and_said() {
        let no_q = |c: &Chord| c.to_string() != "Win+Shift+Q";
        let m = to_plugins(Some(&saved(None)), false, &[], &no_q);
        assert_eq!(m.plugins[0].trigger.chord(), "", "its chord was taken");
        assert_eq!(
            m.notes,
            [
                "Tidy up has no shortcut: Win+Shift+Q is another shortcut's",
                "Running a transform on every dictation is gone: plugins can't do that",
            ]
        );
        let m = to_plugins(Some(&json!({"items": []})), false, &[], &any);
        assert!(m.notes.is_empty(), "nothing migrated, nothing to say");
    }

    #[test]
    fn a_transform_whose_plugin_exists_is_skipped() {
        // A downgraded build saved rev 13 again: no "Tidy up 2".
        let got = plugins(Some(&saved(None)), false, &["va_tf_polish".into()], &any);
        let ids: Vec<_> = got.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["va_tf_bullets"]);
    }

    #[test]
    fn d109_moves_an_untouched_old_default_once() {
        let v = json!({"items": [
            {"transform": {"id": "polish", "name": "Polish", "instruction": "x"}, "shortcut": "Win+Alt+1"},
            {"transform": {"id": "prompt_engineer", "name": "Prompt Builder", "instruction": "y"},
             "shortcut": "Win+Alt+2"}]});
        let chords = |d109, free: &dyn Fn(&Chord) -> bool| -> Vec<String> {
            plugins(Some(&v), d109, &[], free)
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
        let again = plugins(Some(&kept), false, &[], &any);
        assert_eq!(again.len(), 2);
        assert!(again.iter().all(|a| a.trigger.chord().is_empty()));
    }
}
