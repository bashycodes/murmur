//! Voice actions: a shortcut held while speaking sends the dictation
//! somewhere other than (or as well as) the paste. Stored in the shells'
//! settings as `voice_actions`; platform-neutral so every shell, and a
//! future node-graph editor, reads the same JSON.
//!
//! The model is a small graph: `steps` are nodes, each step's `next` lists
//! its out-edges, and `entry` lists the trigger's out-edges (the roots).
//! "Also send to" is a second edge from the same parent: the sinks fan out
//! from one [`Envelope`] and run independently. `layout` is reserved for a
//! graph editor's node positions and is kept as it is.
//!
//! The shells own the shortcut syntax, the URL check and running the
//! sinks; [`VoiceActions::validate`] checks only the graph's shape.

use serde::{Deserialize, Serialize};

/// Most voice actions a user can keep (as many as transforms).
pub const MAX_ACTIONS: usize = 20;

/// Longest action name (the list shows it on one line).
pub const MAX_NAME_CHARS: usize = 40;

/// Version of the stored shape (`voice_actions.v`).
pub const MODEL_VERSION: u32 = 1;

fn model_version() -> u32 {
    MODEL_VERSION
}

/// `voice_actions` in the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceActions {
    #[serde(default = "model_version")]
    pub v: u32,
    #[serde(default)]
    pub items: Vec<Action>,
}

impl Default for VoiceActions {
    fn default() -> Self {
        VoiceActions {
            v: MODEL_VERSION,
            items: Vec::new(),
        }
    }
}

/// One saved action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// Stable id (`va_…`); unique among the actions.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    /// The template the action was made from (`webhook`, …); `""` = none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub template: String,
    pub trigger: Trigger,
    /// The trigger's out-edges: ids of the steps that get the envelope
    /// first.
    #[serde(default)]
    pub entry: Vec<String>,
    /// Reserved for a graph editor (node positions); kept unread.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub layout: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// What starts an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    /// Hold `chord` (the shell's shortcut syntax, `""` = none), speak, let
    /// go.
    Hold {
        #[serde(default)]
        chord: String,
    },
}

impl Trigger {
    /// The hold shortcut (`""` = none).
    pub fn chord(&self) -> &str {
        match self {
            Trigger::Hold { chord } => chord,
        }
    }
}

/// One node of an action's graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    #[serde(flatten)]
    pub kind: StepKind,
    /// Out-edges: ids of the steps that run after this one.
    #[serde(default)]
    pub next: Vec<String>,
}

/// What a step does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepKind {
    /// Paste the envelope's `text` where the dictation started.
    Paste,
    /// POST the envelope as JSON to `url` (the shell checks the URL).
    Webhook {
        #[serde(default)]
        url: String,
    },
    /// A step kind this build does not know (one a newer build saved): the
    /// file still loads, but its action never runs here.
    #[serde(other)]
    Unknown,
}

impl StepKind {
    /// Sinks end a path: they take the envelope and pass nothing on.
    pub fn is_sink(&self) -> bool {
        matches!(self, StepKind::Paste | StepKind::Webhook { .. })
    }
}

impl Action {
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    /// Every step this build can run (no [`StepKind::Unknown`]).
    pub fn runnable(&self) -> bool {
        !self.steps.iter().any(|s| s.kind == StepKind::Unknown)
    }

    /// The sinks reached from `entry`, breadth first, each once: the
    /// primary sink before the "also" one.
    pub fn sinks(&self) -> Vec<&Step> {
        let mut queue: std::collections::VecDeque<&str> =
            self.entry.iter().map(String::as_str).collect();
        let mut seen: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        while let Some(id) = queue.pop_front() {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let Some(s) = self.step(id) else { continue };
            if s.kind.is_sink() {
                out.push(s);
            }
            queue.extend(s.next.iter().map(String::as_str));
        }
        out
    }

    /// The shape problem of this action, if any (see [`VoiceActions::validate`]).
    fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("every voice action needs a name".into());
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(format!(
                "voice action \"{name}\": name is longer than {MAX_NAME_CHARS} characters"
            ));
        }
        let ids: Vec<&str> = self.steps.iter().map(|s| s.id.as_str()).collect();
        if ids.iter().any(|i| i.trim().is_empty()) {
            return Err(format!("voice action \"{name}\": a step has no id"));
        }
        if ids
            .iter()
            .enumerate()
            .any(|(i, a)| ids[i + 1..].contains(a))
        {
            return Err(format!("voice action \"{name}\": two steps share an id"));
        }
        if self.steps.is_empty() || self.entry.is_empty() {
            return Err(format!("voice action \"{name}\": choose where to send it"));
        }
        let edges = self
            .entry
            .iter()
            .chain(self.steps.iter().flat_map(|s| &s.next));
        if let Some(e) = edges.into_iter().find(|e| !ids.contains(&e.as_str())) {
            return Err(format!("voice action \"{name}\": no step \"{e}\""));
        }
        if self
            .steps
            .iter()
            .any(|s| s.kind.is_sink() && !s.next.is_empty())
        {
            return Err(format!(
                "voice action \"{name}\": a paste or webhook step must be the last one"
            ));
        }
        if self.has_cycle() {
            return Err(format!("voice action \"{name}\": its steps form a loop"));
        }
        Ok(())
    }

    /// Depth-first search for a back edge.
    fn has_cycle(&self) -> bool {
        // 0 = unvisited, 1 = on the current path, 2 = done.
        fn visit(a: &Action, i: usize, state: &mut [u8]) -> bool {
            state[i] = 1;
            for n in &a.steps[i].next {
                let Some(j) = a.steps.iter().position(|s| &s.id == n) else {
                    continue;
                };
                if state[j] == 1 || (state[j] == 0 && visit(a, j, state)) {
                    return true;
                }
            }
            state[i] = 2;
            false
        }
        let mut state = vec![0u8; self.steps.len()];
        (0..self.steps.len()).any(|i| state[i] == 0 && visit(self, i, &mut state))
    }
}

impl VoiceActions {
    /// The graph's shape: at most [`MAX_ACTIONS`], unique action ids, a
    /// name on each, unique step ids, every edge resolves, sinks are
    /// leaves, no loops. Shortcuts and URLs are the shell's to check.
    pub fn validate(&self) -> Result<(), String> {
        if self.items.len() > MAX_ACTIONS {
            return Err(format!("at most {MAX_ACTIONS} voice actions"));
        }
        let ids: Vec<&str> = self.items.iter().map(|a| a.id.as_str()).collect();
        if ids.iter().any(|i| i.trim().is_empty()) {
            return Err("every voice action needs an id".into());
        }
        if ids
            .iter()
            .enumerate()
            .any(|(i, a)| ids[i + 1..].contains(a))
        {
            return Err("two voice actions share an id".into());
        }
        self.items.iter().try_for_each(Action::check)
    }
}

/// What every sink gets: `{text, raw, app, time}`, in this order (the
/// webhook body of D105, byte for byte).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Envelope {
    /// The cleaned text (what would have been pasted).
    pub text: String,
    /// The transcript before cleanup.
    pub raw: String,
    /// The foreground app the dictation targeted (exe name, `""` unknown).
    pub app: String,
    /// When the dictation was sent, ISO 8601 UTC.
    pub time: String,
}

impl Envelope {
    /// The JSON a webhook sink POSTs.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("strings always serialize")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(json: &str) -> Action {
        serde_json::from_str(json).unwrap()
    }

    const TWO_SINKS: &str = r#"{"id":"va_1","name":"Send","enabled":true,
        "trigger":{"kind":"hold","chord":"Ctrl+Alt+W"},"entry":["hook","paste"],
        "steps":[{"id":"hook","kind":"webhook","url":"https://hooks.example.com/in","next":[]},
                 {"id":"paste","kind":"paste"}]}"#;

    #[test]
    fn round_trips_and_lists_sinks_primary_first() {
        let a = action(TWO_SINKS);
        assert_eq!(a.trigger.chord(), "Ctrl+Alt+W");
        let ids: Vec<&str> = a.sinks().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["hook", "paste"]);
        let back: Action = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(back, a);
        let all = VoiceActions {
            items: vec![a],
            ..Default::default()
        };
        assert_eq!(all.validate(), Ok(()));
    }

    #[test]
    fn a_graph_editors_layout_survives_a_round_trip() {
        let mut a = action(TWO_SINKS);
        a.layout
            .insert("hook".into(), serde_json::json!({"x": 10, "y": 20}));
        let s = serde_json::to_string(&a).unwrap();
        assert!(s.contains(r#""layout":{"hook":{"x":10,"y":20}}"#), "{s}");
        assert_eq!(serde_json::from_str::<Action>(&s).unwrap(), a);
    }

    #[test]
    fn an_unknown_step_kind_loads_but_does_not_run() {
        let a = action(
            r#"{"id":"va_1","name":"Later","trigger":{"kind":"hold","chord":""},
                "entry":["x"],"steps":[{"id":"x","kind":"teleport","next":[]}]}"#,
        );
        assert_eq!(a.steps[0].kind, StepKind::Unknown);
        assert!(!a.runnable());
        assert!(a.sinks().is_empty());
    }

    #[test]
    fn bad_shapes_are_refused() {
        let check = |f: &dyn Fn(&mut Action)| {
            let mut a = action(TWO_SINKS);
            f(&mut a);
            VoiceActions {
                items: vec![a],
                ..Default::default()
            }
            .validate()
            .unwrap_err()
        };
        assert!(check(&|a| a.name = " ".into()).contains("name"));
        assert!(check(&|a| a.name = "x".repeat(41)).contains("longer"));
        assert!(check(&|a| a.steps[1].id = "hook".into()).contains("share an id"));
        assert!(check(&|a| a.entry = vec!["nope".into()]).contains("no step \"nope\""));
        assert!(check(&|a| a.entry.clear()).contains("where to send"));
        assert!(check(&|a| a.steps[0].next = vec!["paste".into()]).contains("last one"));
        // A loop needs non-sink steps: two unknowns pointing at each other.
        assert!(check(&|a| {
            a.steps[0].kind = StepKind::Unknown;
            a.steps[1].kind = StepKind::Unknown;
            a.steps[0].next = vec!["paste".into()];
            a.steps[1].next = vec!["hook".into()];
        })
        .contains("loop"));

        let a = action(TWO_SINKS);
        let dup = VoiceActions {
            items: vec![a.clone(), a],
            ..Default::default()
        };
        assert_eq!(dup.validate().unwrap_err(), "two voice actions share an id");
        let many = VoiceActions {
            items: (0..=MAX_ACTIONS)
                .map(|i| Action {
                    id: format!("va_{i}"),
                    ..action(TWO_SINKS)
                })
                .collect(),
            ..Default::default()
        };
        assert!(many.validate().unwrap_err().contains("at most 20"));
    }

    #[test]
    fn the_envelope_is_the_d105_body_byte_for_byte() {
        let e = Envelope {
            text: "Hello there.".into(),
            raw: "hello there".into(),
            app: "notepad.exe".into(),
            time: "2026-09-21T14:13:20.123Z".into(),
        };
        assert_eq!(
            e.to_json(),
            r#"{"text":"Hello there.","raw":"hello there","app":"notepad.exe","time":"2026-09-21T14:13:20.123Z"}"#
        );
    }
}
