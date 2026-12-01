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

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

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
    /// Shape version, for a future migration of this block; this build
    /// writes [`MODEL_VERSION`].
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
    /// The template the action was made from (`webhook`, …; read by the
    /// template picker of a later ticket); `""` = none.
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
    /// Fields a newer build added: kept so a save here doesn't drop them.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What starts an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    /// Hold `chord` (the shell's shortcut syntax, `""` = none), speak, let
    /// go.
    Hold { chord: String },
    /// A trigger this build does not know (a newer build's), kept as saved:
    /// the action loads but never runs here, and the other settings load.
    Unknown(Map<String, Value>),
}

impl Trigger {
    /// The hold shortcut (`""` = none, or a trigger this build can't run).
    pub fn chord(&self) -> &str {
        match self {
            Trigger::Hold { chord } => chord,
            Trigger::Unknown(_) => "",
        }
    }
}

impl Serialize for Trigger {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Trigger::Hold { chord } => {
                serde_json::json!({"kind": "hold", "chord": chord}).serialize(s)
            }
            Trigger::Unknown(raw) => raw.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Trigger {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Map::deserialize(d)?;
        let is_hold = raw.get("kind").and_then(Value::as_str) == Some("hold");
        Ok(match raw.get("chord") {
            Some(Value::String(c)) if is_hold => Trigger::Hold { chord: c.clone() },
            None if is_hold => Trigger::Hold {
                chord: String::new(),
            },
            _ => Trigger::Unknown(raw),
        })
    }
}

/// One node of an action's graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub id: String,
    pub kind: StepKind,
    /// Out-edges: ids of the steps that run after this one.
    pub next: Vec<String>,
    /// Fields this build does not know, kept as saved (for a
    /// [`StepKind::Unknown`] step: all of them, its `kind` included).
    pub extra: Map<String, Value>,
}

/// What a step does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepKind {
    /// Paste the envelope's `text` where the dictation started.
    Paste,
    /// POST the envelope as JSON to `url` (the shell checks the URL).
    /// shortcut: the timeout is the shell's fixed one (10 s on Windows);
    /// add a `timeout_s` field when a user needs another.
    Webhook { url: String },
    /// Run the program or script at `path` (absolute) with the envelope as
    /// JSON on stdin; the shell picks the interpreter and the timeout.
    Script { path: String },
    /// A step kind this build does not know (a newer build's): the file
    /// still loads and the step is saved back unchanged (`extra`), but its
    /// action never runs here.
    Unknown,
}

/// A step as stored: `kind` and its fields sit next to `id` and `next`.
#[derive(Serialize, Deserialize)]
struct StepWire {
    id: String,
    #[serde(default)]
    next: Vec<String>,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

impl Serialize for Step {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut rest = self.extra.clone();
        match &self.kind {
            StepKind::Paste => {
                rest.insert("kind".into(), "paste".into());
            }
            StepKind::Webhook { url } => {
                rest.insert("kind".into(), "webhook".into());
                rest.insert("url".into(), url.as_str().into());
            }
            StepKind::Script { path } => {
                rest.insert("kind".into(), "script".into());
                rest.insert("path".into(), path.as_str().into());
            }
            StepKind::Unknown => {}
        }
        StepWire {
            id: self.id.clone(),
            next: self.next.clone(),
            rest,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Step {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let StepWire { id, next, rest } = StepWire::deserialize(d)?;
        // A kind's text field: "" when missing; `None` (an unknown step)
        // when it is not text.
        let field = |k: &str| match rest.get(k) {
            None => Some(String::new()),
            Some(Value::String(v)) => Some(v.clone()),
            Some(_) => None,
        };
        let (kind, own) = match rest.get("kind").and_then(Value::as_str) {
            Some("paste") => (Some(StepKind::Paste), None),
            Some("webhook") => (
                field("url").map(|url| StepKind::Webhook { url }),
                Some("url"),
            ),
            Some("script") => (
                field("path").map(|path| StepKind::Script { path }),
                Some("path"),
            ),
            _ => (None, None),
        };
        let mut extra = rest;
        let kind = match kind {
            Some(k) => {
                extra.remove("kind");
                if let Some(f) = own {
                    extra.remove(f);
                }
                k
            }
            None => StepKind::Unknown,
        };
        Ok(Step {
            id,
            kind,
            next,
            extra,
        })
    }
}

impl StepKind {
    /// Sinks end a path: they take the envelope and pass nothing on.
    pub fn is_sink(&self) -> bool {
        matches!(
            self,
            StepKind::Paste | StepKind::Webhook { .. } | StepKind::Script { .. }
        )
    }
}

impl Action {
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    /// This build can run it: a known trigger and no [`StepKind::Unknown`].
    pub fn runnable(&self) -> bool {
        !matches!(self.trigger, Trigger::Unknown(_))
            && !self.steps.iter().any(|s| s.kind == StepKind::Unknown)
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
                "voice action \"{name}\": a paste, webhook or script step must be the last one"
            ));
        }
        if self.has_cycle() {
            return Err(format!("voice action \"{name}\": its steps form a loop"));
        }
        // The same paste, webhook or script twice would run it twice.
        let sinks = self.sinks();
        if sinks
            .iter()
            .enumerate()
            .any(|(i, a)| sinks[i + 1..].iter().any(|b| same_sink(&a.kind, &b.kind)))
        {
            return Err(format!(
                "voice action \"{name}\": it sends to the same place twice"
            ));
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

fn same_sink(a: &StepKind, b: &StepKind) -> bool {
    match (a, b) {
        (StepKind::Paste, StepKind::Paste) => true,
        (StepKind::Webhook { url: x }, StepKind::Webhook { url: y }) => x.trim() == y.trim(),
        // Windows paths: case does not matter.
        (StepKind::Script { path: x }, StepKind::Script { path: y }) => {
            x.trim().eq_ignore_ascii_case(y.trim())
        }
        _ => false,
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
    fn a_script_step_round_trips_and_is_a_sink() {
        let saved = r#"{"id":"va_1","name":"Run","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+R"},"entry":["s","p"],
            "steps":[{"id":"s","kind":"script","path":"C:\\tools\\note.py","next":[]},
                     {"id":"p","kind":"paste","next":[]}]}"#;
        let a = action(saved);
        assert!(
            matches!(&a.steps[0].kind, StepKind::Script { path } if path == "C:\\tools\\note.py")
        );
        assert!(a.runnable() && a.steps[0].kind.is_sink() && a.steps[0].extra.is_empty());
        same_json(&serde_json::to_string(&a).unwrap(), saved);
        let mut twice = a.clone();
        twice.steps[1].kind = StepKind::Script {
            path: "c:\\TOOLS\\note.py".into(),
        };
        let v = VoiceActions {
            items: vec![twice],
            ..Default::default()
        };
        assert!(v.validate().unwrap_err().contains("same place twice"));
        // A path that isn't text is a newer build's shape: kept, not run.
        let odd = action(
            r#"{"id":"va_1","name":"Run","trigger":{"kind":"hold","chord":""},
                "entry":["s"],"steps":[{"id":"s","kind":"script","path":{"x":1}}]}"#,
        );
        assert_eq!(odd.steps[0].kind, StepKind::Unknown);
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

    fn same_json(a: &str, b: &str) {
        let v = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        assert_eq!(v(a), v(b));
    }

    #[test]
    fn a_newer_builds_step_kind_and_fields_are_saved_back_unchanged() {
        let saved = r#"{"v":1,"items":[{"id":"va_1","name":"Later","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+L"},"entry":["x","h"],"colour":"teal",
            "steps":[{"id":"x","kind":"teleport","to":{"planet":"mars"},"next":[]},
                     {"id":"h","kind":"webhook","url":"https://hooks.example.com/in",
                      "timeout_s":30,"headers":{"X-Example":"1"},"next":[]}]}]}"#;
        let v: VoiceActions = serde_json::from_str(saved).unwrap();
        let a = &v.items[0];
        assert_eq!(a.steps[0].kind, StepKind::Unknown);
        assert!(matches!(&a.steps[1].kind, StepKind::Webhook { url } if url.ends_with("/in")));
        assert_eq!(a.extra["colour"], "teal");
        assert!(!a.runnable());
        same_json(&serde_json::to_string(&v).unwrap(), saved);
    }

    #[test]
    fn a_newer_builds_trigger_loads_and_is_kept_but_never_runs() {
        let saved = r#"{"id":"va_1","name":"Wake","enabled":true,
            "trigger":{"kind":"wake_word","phrase":"hey there"},"entry":["p"],
            "steps":[{"id":"p","kind":"paste","next":[]}]}"#;
        let a = action(saved);
        assert!(matches!(a.trigger, Trigger::Unknown(_)));
        assert_eq!(a.trigger.chord(), "");
        assert!(!a.runnable());
        same_json(&serde_json::to_string(&a).unwrap(), saved);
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
        assert!(check(&|a| a.steps[0].kind = StepKind::Paste).contains("same place twice"));
        assert!(check(&|a| a.steps[1].kind = StepKind::Webhook {
            url: " https://hooks.example.com/in".into()
        })
        .contains("same place twice"));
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
