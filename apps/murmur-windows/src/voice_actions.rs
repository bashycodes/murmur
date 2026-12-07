//! Voice actions on Windows: the shared model (`murmur_core::actions`)
//! with this shell's shortcuts, URL check and run report. Stored in
//! `prefs.json` as `voice_actions`. They replace the single webhook setting
//! of D105, which the settings migration turns into one action
//! ([`from_legacy_webhook`]).
//!
//! A held action shortcut records and cleans up like push-to-talk; on
//! release the action's sink gets the dictation (`Effect::RunAction`,
//! controller `run_action`) and the bar reports it ([`Report`]).

use crate::hotkeys::Chord;
use murmur_core::actions::{Action, StepKind, Trigger, VoiceActions};

/// The parsed hold shortcut of `a` (`None` = none or unreadable).
pub fn chord(a: &Action) -> Option<Chord> {
    let c = a.trigger.chord().trim();
    (!c.is_empty()).then(|| c.parse().ok()).flatten()
}

/// `a`'s shortcut is installed: on, with a shortcut, and its sink runs in
/// this build.
pub fn installed(a: &Action) -> bool {
    let webhook = a
        .steps
        .iter()
        .any(|s| matches!(s.kind, StepKind::Webhook { .. }));
    a.enabled
        && a.runnable()
        && a.sink().is_some()
        && (crate::webhook::CAN_WEBHOOK || !webhook)
        && chord(a).is_some()
}

/// The chords to register: one per action, in order (`None` = not installed).
pub fn chords(v: &VoiceActions) -> Vec<Option<Chord>> {
    v.items
        .iter()
        .map(|a| installed(a).then(|| chord(a)).flatten())
        .collect()
}

/// Every action's shortcut, on or off, for the clash check across all
/// shortcuts.
pub fn all_chords(v: &VoiceActions) -> Vec<Chord> {
    v.items.iter().filter_map(chord).collect()
}

/// The shape (`murmur_core`), then what this shell checks: each shortcut and
/// URL that is set; an action that is on needs a shortcut and a URL on each
/// webhook step, in a build that can send. Clashes with other shortcuts
/// are `Prefs::validate`'s.
pub fn validate(v: &VoiceActions) -> Result<(), String> {
    v.validate()?;
    // A newer build's action never runs here: kept as saved, not checked.
    for a in v.items.iter().filter(|a| a.runnable()) {
        let name = a.name.trim();
        let c = a.trigger.chord().trim();
        if !c.is_empty() {
            Chord::parse_validated(c).map_err(|e| format!("plugin \"{name}\" shortcut: {e}"))?;
        } else if a.enabled {
            return Err(format!("plugin \"{name}\" needs a shortcut"));
        }
        for s in &a.steps {
            if let StepKind::Interpret { fields, .. } = &s.kind {
                if fields.is_empty() && a.enabled {
                    return Err(format!(
                        "plugin \"{name}\": list the fields its AI step reads"
                    ));
                }
                continue;
            }
            if let StepKind::Script { path } = &s.kind {
                if path.trim().is_empty() {
                    if a.enabled {
                        return Err(format!("plugin \"{name}\" needs a script"));
                    }
                } else if !std::path::Path::new(path.trim()).is_absolute() {
                    return Err(format!(
                        "plugin \"{name}\": choose the script with Browse (it needs its full path)"
                    ));
                }
                continue;
            }
            let StepKind::Webhook { url } = &s.kind else {
                continue;
            };
            if url.trim().is_empty() {
                if a.enabled {
                    return Err(format!("plugin \"{name}\" needs a webhook URL"));
                }
                continue;
            }
            if !crate::webhook::CAN_WEBHOOK {
                return Err(format!(
                    "plugin \"{name}\": this build cannot send to a webhook"
                ));
            }
            crate::webhook::check_url(url).map_err(|e| format!("plugin \"{name}\": {e}"))?;
        }
    }
    Ok(())
}

/// Import a plugins file (D155): `saved` with `incoming` merged in by
/// `choices` (`murmur_core::plugins_file::merge`). An imported plugin that
/// is on but can't run here yet (a phone plugin has no shortcut) comes in
/// switched off, as a save of it would (D139).
pub fn import(
    saved: &VoiceActions,
    incoming: &VoiceActions,
    choices: &std::collections::BTreeMap<String, murmur_core::plugins_file::Choice>,
) -> Result<VoiceActions, String> {
    let (mut va, ids) = murmur_core::plugins_file::merge(saved, incoming, choices)?;
    for a in va
        .items
        .iter_mut()
        .filter(|a| a.enabled && ids.contains(&a.id))
    {
        let one = VoiceActions {
            items: vec![a.clone()],
            ..Default::default()
        };
        a.enabled = validate(&one).is_ok();
    }
    Ok(va)
}

/// The editor's AI step Preview input: the save check
/// (`actions::check_interpret`), at least one field, and sample text
/// within Command Mode's selection limit.
pub fn check_try(
    prompt: &str,
    fields: &[murmur_core::actions::Field],
    text: &str,
) -> Result<(), String> {
    murmur_core::actions::check_interpret(prompt, fields)?;
    if fields.is_empty() {
        return Err("List at least one field".into());
    }
    if text.trim().is_empty() {
        return Err("Type some sample text".into());
    }
    let max = murmur_core::command::MAX_SELECTION_CHARS;
    if text.chars().count() > max {
        return Err(format!("Sample text is longer than {max} characters"));
    }
    Ok(())
}

/// Id of the action the D105 webhook setting becomes.
pub const MIGRATED_ID: &str = "va_webhook";

/// The D105 webhook setting as one voice action: on only when both the URL
/// and the shortcut were set (D105 installed it only then); `None` when
/// neither was.
pub fn from_legacy_webhook(url: &str, chord: Option<&Chord>) -> Option<Action> {
    let url = url.trim();
    if url.is_empty() && chord.is_none() {
        return None;
    }
    Some(Action {
        id: MIGRATED_ID.into(),
        name: "Send to webhook".into(),
        enabled: !url.is_empty() && chord.is_some(),
        template: "webhook".into(),
        trigger: Trigger::Hold {
            chord: chord.map(Chord::to_string).unwrap_or_default(),
        },
        entry: vec!["webhook".into()],
        layout: Default::default(),
        steps: vec![murmur_core::actions::Step {
            id: "webhook".into(),
            kind: StepKind::Webhook { url: url.into() },
            next: Vec::new(),
            extra: Default::default(),
        }],
        extra: Default::default(),
    })
}

/// A sink of a run, as the report names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sink {
    Paste,
    Webhook,
    Script,
    /// Shown in a pop-up (D135).
    Popup,
    /// The action itself: gone, or it could not start.
    Action,
}

impl Sink {
    /// The sink a step is (`None` = not one this build runs).
    pub fn of(k: &StepKind) -> Option<Sink> {
        match k {
            StepKind::Paste => Some(Sink::Paste),
            StepKind::Webhook { .. } => Some(Sink::Webhook),
            StepKind::Script { .. } => Some(Sink::Script),
            StepKind::Popup => Some(Sink::Popup),
            StepKind::Interpret { .. } | StepKind::Unknown => None,
        }
    }
}

/// What became of one sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Done, with the bar's text (a script's first output line).
    Replied(String),
    /// The bar's text (`Webhook failed (HTTP 500)`, a paste error).
    Failed(String),
    /// Esc came before it started: nothing happened.
    Cancelled,
}

/// One run of an action: each sink's outcome, primary first
/// (`Input::ActionFinished`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report(pub Vec<(Sink, Outcome)>);

/// One step of a run as the editor's Test run shows it (`action_run`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct StepResult {
    pub id: String,
    pub ok: bool,
    pub ms: u64,
    /// The text (AI step) or the envelope JSON (a sink) it got.
    pub input: String,
    /// The fields, a script's whole output, what the bar would say.
    pub output: String,
    pub error: Option<String>,
}

/// The `voice-action:steps` event: `source` says whether a held shortcut
/// ("spoken") or a typed test ran, so the editor never guesses from order.
pub fn steps_payload(
    action: &str,
    steps: &[StepResult],
    retry: bool,
    spoken: bool,
) -> serde_json::Value {
    serde_json::json!({
        "id": action,
        "steps": steps,
        "retry": retry,
        "source": if spoken { "spoken" } else { "typed" },
    })
}

/// Bar text of a pasted sink.
pub const PASTED: &str = "Pasted";
/// Bar text of a pop-up sink shown in its own window.
pub const SHOWN: &str = "Shown in a pop-up";

/// D139 (amends D135): the pop-up output shows in Command Mode's answer
/// bubble, and the separate `plugin-popup` window is shelved behind this
/// switch, its code, page and capability kept. `true` opens the window
/// again (`Platform::show_popup`); mirrored by `POPUP_WINDOW_ENABLED` in
/// `ui/src/lib/voice-actions.ts` (`popup_window_switch_matches_the_ui`
/// keeps them equal).
pub const POPUP_WINDOW_ENABLED: bool = false;

/// What a pop-up sink shows for envelope `body` (D135): with an AI step,
/// its fields as `name: value` lines in the step's order (null = blank);
/// else the cleaned text.
pub fn popup_text(a: &Action, body: &str) -> String {
    let env: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let text = env["text"].as_str().unwrap_or(body).to_string();
    let (Some((_, fields)), Some(got)) = (a.interpret(), env["fields"].as_object()) else {
        return text;
    };
    fields
        .iter()
        .map(|f| {
            let v = match got.get(&f.name) {
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(serde_json::Value::Null) | None => String::new(),
                Some(v) => v.to_string(),
            };
            format!("{}: {v}", f.name)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl Report {
    /// The bar's text, every sink in order (`Sent to webhook · Pasted`),
    /// and whether any failed; `None` when nothing ran. `late` = the
    /// dictation already ended (Esc, the timeout) when the report came.
    pub fn pill(&self, late: bool) -> Option<(String, bool)> {
        let parts: Vec<String> = self
            .0
            .iter()
            .filter_map(|(sink, o)| match (sink, o) {
                (_, Outcome::Cancelled) => None,
                (_, Outcome::Failed(m) | Outcome::Replied(m)) => Some(m.clone()),
                (Sink::Paste, Outcome::Done) => Some(PASTED.into()),
                (Sink::Webhook, Outcome::Done) if late => Some(crate::webhook::ALREADY_SENT.into()),
                (Sink::Webhook, Outcome::Done) => Some(crate::webhook::SENT.into()),
                (Sink::Script, Outcome::Done) => Some(crate::action_script::RAN.into()),
                (Sink::Popup, Outcome::Done) => Some(SHOWN.into()),
                (Sink::Action, Outcome::Done) => None,
            })
            .collect();
        let failed = self.0.iter().any(|(_, o)| matches!(o, Outcome::Failed(_)));
        (!parts.is_empty()).then(|| (parts.join(" · "), failed))
    }

    /// Nothing ran: every sink was dropped before it started (an empty
    /// report is not a cancel).
    pub fn cancelled(&self) -> bool {
        !self.0.is_empty() && self.0.iter().all(|(_, o)| *o == Outcome::Cancelled)
    }

    /// What a pop-up output left for the answer bubble (D139), if any.
    pub fn bubble(&self) -> Option<&str> {
        self.0.iter().find_map(|(s, o)| match (s, o) {
            (Sink::Popup, Outcome::Replied(t)) => Some(t.as_str()),
            _ => None,
        })
    }

    /// The paste sink's outcome, if the action has one.
    pub fn paste(&self) -> Option<&Outcome> {
        self.0
            .iter()
            .find(|(s, _)| *s == Sink::Paste)
            .map(|(_, o)| o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_event_carries_its_source() {
        let s = StepResult {
            id: "ai".into(),
            ok: true,
            ms: 3,
            input: "hi".into(),
            output: String::new(),
            error: None,
        };
        let p = steps_payload("va_1", std::slice::from_ref(&s), false, true);
        assert_eq!(p["id"], "va_1");
        assert_eq!(p["retry"], false);
        assert_eq!(p["source"], "spoken");
        assert_eq!(p["steps"][0]["id"], "ai");
        assert_eq!(steps_payload("va_1", &[], true, false)["source"], "typed");
    }

    #[test]
    fn an_imported_plugin_without_a_shortcut_comes_in_off() {
        let file = |chord: &str| {
            murmur_core::plugins_file::read(&format!(
                r#"{{"format":"murmur-plugins","version":1,"voice_actions":{{"v":1,"items":[
                {{"id":"va_ph01","name":"From the phone","enabled":true,"trigger":{{"kind":"hold","chord":"{chord}"}},
                  "entry":["send"],"steps":[{{"id":"send","kind":"paste","next":[]}}]}}]}}}}"#
            ))
            .unwrap()
        };
        let none = Default::default();
        let off = import(&VoiceActions::default(), &file(""), &none).unwrap();
        assert!(!off.items[0].enabled);
        let on = import(&VoiceActions::default(), &file("Ctrl+Alt+N"), &none).unwrap();
        assert!(on.items[0].enabled);
        // A saved plugin the import doesn't touch keeps its switch.
        let kept = import(
            &off,
            &file("Ctrl+Alt+N"),
            &[(
                "va_ph01".to_string(),
                murmur_core::plugins_file::Choice::Skip,
            )]
            .into(),
        )
        .unwrap();
        assert_eq!(kept, off);
    }

    #[test]
    fn popup_window_switch_matches_the_ui() {
        let ui = include_str!("../ui/src/lib/voice-actions.ts");
        let line = format!("export const POPUP_WINDOW_ENABLED = {POPUP_WINDOW_ENABLED};");
        assert!(
            ui.contains(&line),
            "ui/src/lib/voice-actions.ts must say `{line}`"
        );
    }

    #[test]
    fn a_popup_output_left_for_the_bubble_is_not_a_notice() {
        let r = Report(vec![(Sink::Popup, Outcome::Replied("title: Tea".into()))]);
        assert_eq!(r.bubble(), Some("title: Tea"));
        let shown = Report(vec![(Sink::Popup, Outcome::Done)]);
        assert_eq!(shown.bubble(), None, "the shelved window's outcome");
        let script = Report(vec![(Sink::Script, Outcome::Replied("ok".into()))]);
        assert_eq!(script.bubble(), None);
    }

    #[test]
    fn no_user_facing_message_says_the_old_name() {
        // D132: the UI calls them plugins; code names keep the old words.
        let old = concat!("voice", " action");
        for (file, src) in [
            ("voice_actions.rs", include_str!("voice_actions.rs")),
            ("controller.rs", include_str!("controller.rs")),
            ("dictation.rs", include_str!("dictation.rs")),
            ("app.rs", include_str!("app.rs")),
            ("action_run.rs", include_str!("action_run.rs")),
            ("action_script.rs", include_str!("action_script.rs")),
            ("action_templates.rs", include_str!("action_templates.rs")),
            ("webhook.rs", include_str!("webhook.rs")),
            (
                "murmur-router webhook.rs",
                include_str!("../../../crates/murmur-router/src/webhook.rs"),
            ),
            (
                "murmur-cloud webhook.rs",
                include_str!("../../../crates/murmur-cloud/src/webhook.rs"),
            ),
            (
                "murmur-core actions.rs",
                include_str!("../../../crates/murmur-core/src/actions.rs"),
            ),
        ] {
            for (n, line) in src.lines().enumerate() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                assert!(
                    !code.to_lowercase().contains(old),
                    "{file}:{}: {line}",
                    n + 1
                );
            }
        }
        for m in [
            crate::controller::ACTION_NOT_PASTED,
            crate::controller::ACTION_GONE,
            crate::controller::ACTION_FAILED,
            crate::dictation::ACTION_TIMED_OUT,
        ] {
            assert!(!m.to_lowercase().contains(old), "{m}");
        }
    }

    fn linear(id: &str, chord: &str, sinks: &[StepKind]) -> Action {
        let steps: Vec<_> = sinks
            .iter()
            .enumerate()
            .map(|(i, k)| murmur_core::actions::Step {
                id: format!("s{i}"),
                kind: k.clone(),
                next: Vec::new(),
                extra: Default::default(),
            })
            .collect();
        Action {
            id: id.into(),
            name: id.into(),
            enabled: true,
            template: String::new(),
            trigger: Trigger::Hold {
                chord: chord.into(),
            },
            entry: steps.iter().map(|s| s.id.clone()).collect(),
            layout: Default::default(),
            steps,
            extra: Default::default(),
        }
    }

    fn hook() -> StepKind {
        StepKind::Webhook {
            url: "https://hooks.example.com/in".into(),
        }
    }

    #[test]
    fn only_complete_actions_are_installed() {
        let mut v = VoiceActions::default();
        v.items.push(linear("a", "Ctrl+Alt+P", &[StepKind::Paste]));
        v.items.push(linear("b", "", &[StepKind::Paste]));
        let mut off = linear("c", "Ctrl+Alt+C", &[StepKind::Paste]);
        off.enabled = false;
        v.items.push(off);
        v.items.push(linear("d", "Ctrl+Alt+W", &[hook()]));
        let c = chords(&v);
        assert_eq!(c[0].as_ref().unwrap().to_string(), "Ctrl+Alt+P");
        assert!(c[1].is_none() && c[2].is_none());
        assert_eq!(c[3].is_some(), crate::webhook::CAN_WEBHOOK);
        assert_eq!(
            all_chords(&v).len(),
            3,
            "an action that is off still holds its keys"
        );
    }

    #[test]
    fn an_action_that_is_on_needs_a_shortcut_and_a_url() {
        let check = |a: Action| {
            validate(&VoiceActions {
                items: vec![a],
                ..Default::default()
            })
        };
        assert!(check(linear("a", "", &[StepKind::Paste]))
            .unwrap_err()
            .contains("needs a shortcut"));
        let empty = StepKind::Webhook { url: " ".into() };
        assert!(
            check(linear("a", "Ctrl+Alt+W", std::slice::from_ref(&empty)))
                .unwrap_err()
                .contains("needs a webhook URL")
        );
        let mut off = linear("a", "", &[empty]);
        off.enabled = false;
        assert_eq!(check(off), Ok(()), "an incomplete action may be saved off");
        assert!(check(linear("a", "Q", &[StepKind::Paste]))
            .unwrap_err()
            .contains("shortcut"));
        let bad = StepKind::Webhook {
            url: "ftp://hooks.example.com/in?token=s3cret".into(),
        };
        let e = check(linear("a", "Ctrl+Alt+W", &[bad])).unwrap_err();
        assert!(!e.contains("s3cret"), "{e}");
        assert_eq!(
            check(linear("a", "Ctrl+Alt+W", &[hook()])).is_ok(),
            crate::webhook::CAN_WEBHOOK
        );
        // D133: one output per plugin.
        assert!(check(linear("a", "Ctrl+Alt+W", &[hook(), StepKind::Paste]))
            .unwrap_err()
            .contains("one place"));
    }

    #[test]
    fn an_ai_step_needs_fields_when_on() {
        let check = |fields: &str, enabled: bool| {
            let mut a: Action = serde_json::from_str(&format!(
                r#"{{"id":"a","name":"a","enabled":{enabled},
                    "trigger":{{"kind":"hold","chord":"Ctrl+Alt+T"}},"entry":["ai"],
                    "steps":[{{"id":"ai","kind":"interpret","fields":{fields},"next":["p"]}},
                             {{"id":"p","kind":"paste"}}]}}"#
            ))
            .unwrap();
            a.enabled = enabled;
            validate(&VoiceActions {
                items: vec![a],
                ..Default::default()
            })
        };
        assert!(check("[]", true).unwrap_err().contains("list the fields"));
        assert_eq!(check("[]", false), Ok(()));
        assert_eq!(check(r#"[{"name":"title"}]"#, true), Ok(()));
        assert!(check(r#"[{"name":"a"},{"name":"a"}]"#, false)
            .unwrap_err()
            .contains("share a name"));
    }

    #[test]
    fn a_preview_is_checked_like_a_save() {
        use murmur_core::actions::Field;
        let f = |n: &str| Field {
            name: n.into(),
            hint: String::new(),
        };
        assert_eq!(check_try("A task.", &[f("title")], "buy milk"), Ok(()));
        assert!(check_try("", &[], "buy milk")
            .unwrap_err()
            .contains("at least one"));
        assert!(check_try("", &[f(" ")], "buy milk")
            .unwrap_err()
            .contains("no name"));
        assert!(check_try("", &[f("a"), f("a")], "buy milk")
            .unwrap_err()
            .contains("share a name"));
        assert!(check_try(&"x".repeat(2001), &[f("a")], "buy milk")
            .unwrap_err()
            .contains("longer"));
        assert!(check_try("", &[f("a")], " ")
            .unwrap_err()
            .contains("sample"));
        assert!(check_try("", &[f("a")], &"x".repeat(4001))
            .unwrap_err()
            .contains("longer"));
    }

    #[test]
    fn a_script_step_needs_a_full_path_when_on() {
        let check = |path: &str, enabled: bool| {
            let mut a = linear("a", "Ctrl+Alt+S", &[StepKind::Script { path: path.into() }]);
            a.enabled = enabled;
            validate(&VoiceActions {
                items: vec![a],
                ..Default::default()
            })
        };
        assert!(check("", true).unwrap_err().contains("needs a script"));
        assert_eq!(check("", false), Ok(()));
        assert!(check("note.py", true).unwrap_err().contains("full path"));
        let full = std::env::temp_dir().join("note.py");
        assert_eq!(check(&full.to_string_lossy(), true), Ok(()));
        let r = Report(vec![
            (Sink::Script, Outcome::Replied("Saved 3 words".into())),
            (Sink::Paste, Outcome::Done),
        ]);
        assert_eq!(
            r.pill(false),
            Some(("Saved 3 words · Pasted".into(), false))
        );
    }

    #[test]
    fn the_report_names_every_sink() {
        let r = Report(vec![
            (Sink::Webhook, Outcome::Done),
            (Sink::Paste, Outcome::Done),
        ]);
        assert_eq!(
            r.pill(false),
            Some(("Sent to webhook · Pasted".into(), false))
        );
        assert_eq!(
            r.pill(true),
            Some(("Already sent to webhook · Pasted".into(), false))
        );
        let r = Report(vec![
            (
                Sink::Webhook,
                Outcome::Failed("Webhook failed (HTTP 500)".into()),
            ),
            (Sink::Paste, Outcome::Done),
        ]);
        assert_eq!(
            r.pill(false),
            Some(("Webhook failed (HTTP 500) · Pasted".into(), true))
        );
        let r = Report(vec![(Sink::Webhook, Outcome::Cancelled)]);
        assert!(r.cancelled() && r.pill(false).is_none() && r.paste().is_none());
        assert!(!Report::default().cancelled());
    }
}
