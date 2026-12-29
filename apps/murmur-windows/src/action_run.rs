//! A voice action's steps on one dictation: the AI step first, then its
//! one sink (D133) on the envelope. A held shortcut runs them (controller
//! `run_action`), and so does the editor's Test run (`Input::ActionTest`),
//! which may stop before the sinks (a dry run) or retry one step. Either
//! way each step leaves a [`StepResult`] for that tab.

use crate::controller::{ScriptRun, WebhookSend, ACTION_FAILED, PASTE_CANCELLED};
use crate::core_api::CoreApi;
use crate::debug_log::DebugLog;
use crate::voice_actions::{Outcome, Report, Sink, StepResult};
use murmur_core::actions::{Action, Field, InterpretError, Routed, Step, StepKind};
use murmur_core::command::CommandError;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Opens the pop-up sink's window with its text (`Platform::show_popup`).
pub type PopupShow = Arc<dyn Fn(&str) + Send + Sync>;

/// A paste sink's work (the controller's `paste_job`), given what an AI
/// step made for it to paste instead (`actions::paste_field`, D164).
pub type PasteJob = Box<dyn FnOnce(Option<String>) -> Result<(), String> + Send>;

/// See [`Runner::sending`].
pub type Sending = Arc<dyn Fn() -> bool + Send + Sync>;

/// The AI step's fields, or why it could not read them.
type Fields = Result<Map<String, Value>, String>;

/// Why an AI step failed: reading fields, or a selection's rewrite (D189).
enum AiError {
    Read(InterpretError),
    /// Already the bar's text.
    Rewrite(String),
}

/// Core's refusal of a rewrite with no AI engine on.
const NO_LLM_TRANSFORM: murmur_core::transform::TransformError =
    murmur_core::transform::TransformError::Command(CommandError::NoLlm);

/// D189: on a selection ([`Runner::selection`]), `a`'s AI step rewrites
/// it with D32's transform prompt (its examples and script lock, Hebrew's
/// included) instead of reading fields: an AI step with one field, `text`.
pub fn rewrites(a: &Action) -> bool {
    a.interpret()
        .is_some_and(|(_, f)| matches!(f, [only] if only.name.trim().eq_ignore_ascii_case("text")))
}

/// How often an action waiting for its AI step looks for an Esc.
const AI_POLL: Duration = Duration::from_millis(25);
/// How often dictations stop one AI step before it is left to finish
/// (as a summary's call, `murmur_core::summary`).
const MAX_PREEMPTIONS: u32 = 5;

/// A dry run's sink: what it would get, never sent.
pub const DRY_RUN: &str = "Dry run: not sent";
/// A paste sink in an editor Test run: it would paste into Settings.
pub const NOT_PASTED: &str = "Not pasted in a test";
/// A sink dropped by Esc before it started.
pub const NOT_RUN: &str = "Not run";
/// The routing step of an Auto run (D170), as debug and step reports name it.
pub const AUTO_STEP: &str = "auto";
/// An AI step that timed out or was cut on a long selection (D187).
pub const TOO_LONG: &str = "Too long for the Commands & plugins engine: select less text";
/// "Retry this step" on a step the saved action no longer has.
pub const STEP_GONE: &str = "That step is no longer in the saved action";

/// D197: a script step's `env` (the editor's folder / file fields):
/// `MURMUR_*` names (not `MURMUR_ACTION_*`) with a non-empty text value;
/// anything else is ignored. Also what Import shows a plugin targets.
pub fn step_env(s: &Step) -> Vec<(String, String)> {
    let named = |k: &str| {
        k.strip_prefix("MURMUR_").is_some_and(|r| {
            !r.is_empty()
                && !r.starts_with("ACTION_")
                && r.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
    };
    s.extra
        .get("env")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k, v.as_str()?.trim())))
        .filter(|(k, v)| named(k) && !v.is_empty() && !v.contains('\0'))
        .map(|(k, v)| (k.clone(), v.to_string()))
        .collect()
}

/// D197: what a script step adds to the user's environment: [`step_env`]
/// (an unset field leaves the user's own variable) and the saved secret
/// of its template. The template id is a label, not a check: any plugin
/// can claim it, and its script runs as the same user who could read
/// Credential Manager anyway; it only keeps a secret out of unrelated
/// scripts by default.
pub fn script_env(
    a: &Action,
    s: &Step,
    store: &dyn crate::credentials::CredentialStore,
) -> Vec<(String, String)> {
    let mut out = step_env(s);
    for name in crate::credentials::template_secrets(&a.template) {
        if let Some(v) = crate::credentials::plugin_secret(store, name) {
            out.push((name.to_string(), v));
        }
    }
    out
}

/// What webhook step `s` works from: the envelope, for a body template also
/// with the capture's id, time zone and source (D256). They stay in the step's
/// input, so "Retry this step" sends the same ones.
fn capture(s: &Step, envelope: String) -> String {
    match &s.kind {
        StepKind::Webhook { body, .. } => {
            let zone = iana_time_zone::get_timezone().unwrap_or_default();
            murmur_core::actions::with_capture(body, envelope, &uuid_v4(), &zone, "windows")
        }
        _ => envelope,
    }
}

/// A random UUID (version 4).
fn uuid_v4() -> String {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).expect("the OS has randomness");
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    [&h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]].join("-")
}

/// The dictation a run starts from (a typed test: its text, both ways), or
/// a meeting (`meetings::plugins::dictated`, D217).
#[derive(Default)]
pub struct Dictated {
    pub text: String,
    pub raw: String,
    pub app: String,
    pub now_ms: u64,
    /// What an AI step reads instead of `text`.
    pub ai_text: Option<String>,
    /// Values every sink gets beside an AI step's fields.
    pub fields: Map<String, Value>,
}

/// What the steps run with: the same for a dictation and a test.
#[derive(Clone)]
pub struct Runner {
    pub core: Arc<dyn CoreApi>,
    pub send: WebhookSend,
    pub script: ScriptRun,
    pub popup: PopupShow,
    /// Esc: the AI wait ends and a sink not started yet is dropped.
    pub cancelled: Arc<AtomicBool>,
    pub debug: Option<Arc<DebugLog>>,
    /// It runs on a selection, not on what was said (D190).
    pub selection: bool,
    /// Where a script step's template secret is read (D197): the app's store.
    pub creds: Arc<dyn crate::credentials::CredentialStore>,
    /// Set while a dictation runs, for a plugin nobody waits for (D217):
    /// its AI step lets the dictation have the engine, waiting at most this
    /// long each time.
    pub yield_to: Option<(Arc<AtomicBool>, Duration)>,
    /// Asked right before a webhook or a script starts; `false` = it doesn't.
    pub sending: Option<Sending>,
}

impl Runner {
    /// Run `a` on `d`. When the AI step fails no sink runs and the report
    /// says why; after an Esc there it is `(Action, Done)` (nothing sent,
    /// the text stays in History). `dry_run` stops before the sink.
    /// `paste` is the paste sink's job (`None` = a test: not pasted).
    /// `routed`: the fields Auto already read for it (D170), so its own AI
    /// step is skipped.
    pub fn run(
        &self,
        a: &Action,
        d: &Dictated,
        paste: Option<PasteJob>,
        dry_run: bool,
        routed: Option<Map<String, Value>>,
    ) -> (Report, Vec<StepResult>) {
        let mut steps = Vec::new();
        let ai = a.steps.iter().find_map(|s| match &s.kind {
            StepKind::Interpret { prompt, fields } => Some((s.id.as_str(), prompt, fields)),
            _ => None,
        });
        let fields = match ai {
            None => None,
            Some(_) if routed.is_some() => routed,
            Some((id, prompt, fields)) => {
                let text = d.ai_text.as_deref().unwrap_or(&d.text);
                let (r, step) =
                    self.interpret(id, prompt, fields, text, self.selection && rewrites(a));
                steps.push(step);
                match r {
                    Some(Ok(f)) => Some(f),
                    Some(Err(m)) => {
                        return (Report(vec![(Sink::Action, Outcome::Failed(m))]), steps)
                    }
                    None => return (Report(vec![(Sink::Action, Outcome::Done)]), steps),
                }
            }
        };
        let mut app = d.app.as_str();
        let fields = if d.fields.is_empty() {
            fields
        } else {
            let mut all = d.fields.clone();
            // D217: the transcript holds other people's words, so it leaves
            // this PC only when the Body names it. Without a Body a webhook
            // gets what the editor says, no more.
            let bare = matches!(
                a.sink().map(|s| &s.kind),
                Some(StepKind::Webhook { body, .. }) if body.trim().is_empty()
            );
            if bare {
                all.remove(crate::meetings::plugins::TRANSCRIPT);
                app = "";
            }
            all.extend(fields.unwrap_or_default());
            Some(all)
        };
        let body = crate::webhook::body(&d.text, &d.raw, app, d.now_ms, fields);
        let Some((kind, s)) = a.sink().and_then(|s| Some((Sink::of(&s.kind)?, s))) else {
            return (Report::default(), steps);
        };
        let body = capture(s, body);
        if dry_run {
            steps.push(dry(a, s, &body));
            return (Report::default(), steps);
        }
        let job = paste.filter(|_| matches!(s.kind, StepKind::Paste));
        let body = &body;
        // Its own thread, so a panic in it is reported, not lost.
        let (o, r) = std::thread::scope(|sc| {
            sc.spawn(move || self.sink(a, s, body, job))
                .join()
                .unwrap_or_else(|_| {
                    let o = Outcome::Failed(ACTION_FAILED.into());
                    let r = result(&s.id, body, Instant::now(), Sink::Action, &o, None);
                    (o, r)
                })
        });
        steps.push(r);
        (Report(vec![(kind, o)]), steps)
    }

    /// Auto (D170): which of `offered` dictation `text` is for, in one AI
    /// step (its result is the Test run's step `auto`): `Some(Ok(None))` =
    /// none fits, `None` after Esc.
    pub fn route(
        &self,
        offered: &[&Action],
        text: &str,
    ) -> (Option<Result<Option<Routed>, String>>, StepResult) {
        let (prompt, fields) = murmur_core::actions::route_step(offered);
        let (r, step) = self.interpret(AUTO_STEP, &prompt, &fields, text, false);
        let r = r.map(|r| r.map(|got| murmur_core::actions::route_pick(offered, &got)));
        (r, step)
    }

    /// "Retry this step": step `id` of `a` alone on `input` (the text for
    /// the AI step, the envelope for a sink), never pasted.
    pub fn retry(&self, a: &Action, id: &str, input: &str, dry_run: bool) -> StepResult {
        match a.step(id).map(|s| (s, &s.kind)) {
            Some((_, StepKind::Interpret { prompt, fields })) => {
                self.interpret(id, prompt, fields, input, self.selection && rewrites(a))
                    .1
            }
            Some((s, k)) if Sink::of(k).is_some() => {
                let input = capture(s, input.into());
                match dry_run {
                    true => dry(a, s, &input),
                    false => self.sink(a, s, &input, None).1,
                }
            }
            _ => StepResult {
                id: id.into(),
                ok: false,
                ms: 0,
                input: input.into(),
                output: String::new(),
                error: Some(STEP_GONE.into()),
            },
        }
    }

    fn dictating(&self) -> bool {
        let to = self.yield_to.as_ref();
        to.is_some_and(|(busy, _)| busy.load(Ordering::SeqCst))
    }

    /// Wait for a running dictation ([`Runner::yield_to`]) or an Esc.
    fn wait_idle(&self) {
        let t = Instant::now();
        let max = self.yield_to.as_ref().map_or(Duration::ZERO, |y| y.1);
        while self.dictating() && t.elapsed() < max && !self.cancelled.load(Ordering::SeqCst) {
            std::thread::sleep(AI_POLL);
        }
    }

    /// The AI step on `text`: its fields, why not, or `None` after Esc.
    /// On its own thread, so Esc stops the wait at once (the answer, if it
    /// still comes, is dropped). `rewrite` ([`rewrites`]): a selection within
    /// Command Mode's limit goes through D32's transform prompt instead, and
    /// its answer is the field `text`. With [`Runner::yield_to`] a dictation
    /// stops the call, and it is asked again after (D45).
    fn interpret(
        &self,
        id: &str,
        prompt: &str,
        fields: &[Field],
        text: &str,
        rewrite: bool,
    ) -> (Option<Fields>, StepResult) {
        let t = Instant::now();
        // D187: a long selection gets more time, up to Command Mode's.
        let chars = text.chars().count();
        let timeout = murmur_core::actions::interpret_timeout(chars);
        let rewrite = rewrite && chars <= murmur_core::command::MAX_SELECTION_CHARS;
        let mut preempted = 0;
        let r = loop {
            self.wait_idle();
            if self.cancelled.load(Ordering::SeqCst) {
                break None;
            }
            let abort = Arc::<AtomicBool>::default();
            let (done, answer) = mpsc::channel();
            let (core, p, f, x, stop) = (
                self.core.clone(),
                prompt.to_string(),
                fields.to_vec(),
                text.to_string(),
                abort.clone(),
            );
            let _ = std::thread::Builder::new()
                .name("murmur-action-ai".into())
                .spawn(move || {
                    let r = if rewrite {
                        use murmur_core::transform::{Source, SELECTION_TIMEOUT};
                        core.transform(&p, &x, Source::Selection, SELECTION_TIMEOUT)
                            .map(|t| Map::from_iter([("text".to_string(), Value::String(t))]))
                            .map_err(AiError::Rewrite)
                    } else {
                        core.interpret(&p, &f, &x, timeout, &stop)
                            .map_err(AiError::Read)
                    };
                    let _ = done.send(r);
                });
            let mut yielded = false;
            let r = loop {
                if self.cancelled.load(Ordering::SeqCst) {
                    abort.store(true, Ordering::SeqCst);
                    break None;
                }
                match answer.recv_timeout(AI_POLL) {
                    Ok(r) => break Some(r),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(_) => break Some(Err(AiError::Rewrite(ACTION_FAILED.into()))),
                }
                if !yielded && preempted < MAX_PREEMPTIONS && self.dictating() {
                    abort.store(true, Ordering::SeqCst);
                    yielded = true;
                }
            };
            // An answer that came anyway is used.
            if yielded && matches!(r, Some(Err(_))) {
                preempted += 1;
                continue;
            }
            break r;
        };
        let mut step = StepResult {
            id: id.into(),
            ok: true,
            ms: ms(t),
            input: text.into(),
            output: String::new(),
            error: None,
        };
        let r = match r {
            _ if self.cancelled.load(Ordering::SeqCst) => {
                step.output = NOT_RUN.into();
                None
            }
            Some(Ok(f)) => {
                step.output = Value::Object(f.clone()).to_string();
                Some(Ok(f))
            }
            Some(Err(e)) => {
                let m = match &e {
                    AiError::Read(e) if murmur_core::actions::too_long(e, chars) => {
                        TOO_LONG.to_string()
                    }
                    AiError::Read(e) => crate::openrouter::windows_destination_names(e.to_string()),
                    // Core's no-LLM text still says "Transforms".
                    AiError::Rewrite(m) if *m == NO_LLM_TRANSFORM.to_string() => {
                        InterpretError::Command(CommandError::NoLlm).to_string()
                    }
                    AiError::Rewrite(m) => m.clone(),
                };
                if let Some(d) = &self.debug {
                    d.event("action", &m);
                }
                if let AiError::Read(InterpretError::NotJson { raw }) = e {
                    step.output = raw;
                }
                step.ok = false;
                step.error = Some(m.clone());
                Some(Err(m))
            }
            None => None,
        };
        (r, step)
    }

    /// One sink on `body`. A webhook gets one attempt (D105); a sink not
    /// started when Esc comes is dropped; a POST already out runs to its
    /// real outcome.
    fn sink(
        &self,
        a: &Action,
        s: &Step,
        body: &str,
        job: Option<PasteJob>,
    ) -> (Outcome, StepResult) {
        let t = Instant::now();
        let mut detail = None;
        let o = match &s.kind {
            StepKind::Paste => match job.map(|j| {
                let env: Value = serde_json::from_str(body).unwrap_or_default();
                j(murmur_core::actions::paste_field(
                    a,
                    env["fields"].as_object(),
                ))
            }) {
                Some(Ok(())) => Outcome::Done,
                Some(Err(m)) if m != PASTE_CANCELLED => Outcome::Failed(m),
                Some(Err(_)) => Outcome::Cancelled,
                None => {
                    detail = Some(NOT_PASTED.to_string());
                    Outcome::Cancelled
                }
            },
            _ if self.cancelled.load(Ordering::SeqCst) => Outcome::Cancelled,
            StepKind::Webhook { .. } | StepKind::Script { .. }
                if self.sending.as_ref().is_some_and(|ask| !ask()) =>
            {
                Outcome::Cancelled
            }
            StepKind::Webhook {
                url,
                body: tmpl,
                key_header,
            } => {
                let body = murmur_core::actions::render_body(tmpl, body);
                let saved = (!key_header.is_empty())
                    .then(|| crate::credentials::webhook_key(&*self.creds, &a.id))
                    .flatten();
                let saved = saved.as_ref().map(|(k, at)| (k.as_str(), at.as_str()));
                let o = match crate::webhook::key_to_send(&a.name, url, key_header, saved) {
                    Ok(key) => crate::webhook::outcome((self.send)(url.trim(), &body, key)),
                    Err(why) => Outcome::Failed(why),
                };
                if let (Some(d), Outcome::Failed(m)) = (&self.debug, &o) {
                    // Never the full URL: its query may hold a token.
                    d.event("webhook", &format!("{m} ({})", crate::webhook::redact(url)));
                }
                o
            }
            StepKind::Script { path } => {
                let owned = script_env(a, s, &*self.creds);
                let mut env: Vec<(&str, &str)> = owned
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                env.push(("MURMUR_ACTION_ID", a.id.as_str()));
                env.push(("MURMUR_ACTION_NAME", a.name.as_str()));
                let r = (self.script)(std::path::Path::new(path.trim()), body, &env);
                if let Ok(run) = &r {
                    // The test shows all of it; the bar only its first line.
                    let all = [run.stdout.trim_end(), run.stderr.trim_end()];
                    let all: Vec<_> = all.into_iter().filter(|x| !x.is_empty()).collect();
                    detail = (!all.is_empty()).then(|| all.join("\n"));
                }
                crate::action_script::outcome(r)
            }
            StepKind::Popup => {
                let text = crate::voice_actions::popup_text(a, body);
                if crate::voice_actions::POPUP_WINDOW_ENABLED {
                    (self.popup)(&text);
                    Outcome::Done
                } else {
                    // The answer bubble shows it (`Report::bubble`, D139).
                    Outcome::Replied(text)
                }
            }
            StepKind::Tasker | StepKind::System { .. } => {
                Outcome::Failed(crate::voice_actions::PHONE_ONLY.into())
            }
            StepKind::Interpret { .. } | StepKind::Unknown => Outcome::Cancelled,
        };
        let sink = Sink::of(&s.kind).unwrap_or(Sink::Action);
        let r = result(&s.id, body, t, sink, &o, detail);
        (o, r)
    }
}

fn ms(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// A dry run's row for sink `s`: the envelope it would get; a pop-up's
/// row shows its text instead of opening it (D135).
fn dry(a: &Action, s: &Step, body: &str) -> StepResult {
    let output = match s.kind {
        StepKind::Popup => crate::voice_actions::popup_text(a, body),
        _ => DRY_RUN.into(),
    };
    StepResult {
        id: s.id.clone(),
        ok: true,
        ms: 0,
        input: body.into(),
        output,
        error: None,
    }
}

/// A sink's row: `detail` (the full script output, why not pasted), else
/// what the bar would say.
fn result(
    id: &str,
    input: &str,
    t: Instant,
    sink: Sink,
    o: &Outcome,
    detail: Option<String>,
) -> StepResult {
    let (ok, said, error) = match o {
        Outcome::Done => (true, Report(vec![(sink, o.clone())]).pill(false), None),
        Outcome::Replied(m) => (true, Some((m.clone(), false)), None),
        Outcome::Failed(m) => (false, None, Some(m.clone())),
        Outcome::Cancelled => (true, Some((NOT_RUN.into(), false)), None),
    };
    StepResult {
        id: id.into(),
        ok,
        ms: ms(t),
        input: input.into(),
        output: detail.or_else(|| said.map(|(m, _)| m)).unwrap_or_default(),
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{plugin_secret_id, CredentialStore, MemoryStore};

    fn action(template: &str, env: Value) -> Action {
        serde_json::from_value(serde_json::json!({
            "id": "va_t", "name": "T", "template": template,
            "trigger": {"kind": "hold", "chord": ""}, "entry": ["s"],
            "steps": [{"id": "s", "kind": "script", "path": "C:\\x.py", "env": env}],
        }))
        .unwrap()
    }

    #[test]
    fn script_env_takes_murmur_fields_and_the_templates_saved_secret() {
        let store = MemoryStore::new();
        let a = action(
            "notes",
            serde_json::json!({
                "MURMUR_NOTES_FILE": " C:\\notes.md ", "MURMUR_AGENT_DIR": "",
                "PATH": "C:\\evil", "MURMUR_ACTION_ID": "spoof", "MURMUR_X": 3,
            }),
        );
        let env = script_env(&a, &a.steps[0], &*store);
        assert_eq!(env, [("MURMUR_NOTES_FILE".into(), "C:\\notes.md".into())]);

        let t = action("ticktick", serde_json::json!({}));
        assert!(
            script_env(&t, &t.steps[0], &*store).is_empty(),
            "unsaved: user's own var"
        );
        store
            .set(&plugin_secret_id("TICKTICK_TOKEN"), "tok_synthetic")
            .unwrap();
        let env = script_env(&t, &t.steps[0], &*store);
        assert_eq!(env, [("TICKTICK_TOKEN".into(), "tok_synthetic".into())]);
        // Only that template's scripts get it.
        assert!(script_env(&a, &a.steps[0], &*store)
            .iter()
            .all(|(k, _)| k != "TICKTICK_TOKEN"));
    }

    const URL: &str = "https://hooks.example.com/in";
    const KEY: &str = "sk-LEAKCHECK-hook-key";
    const FIVE: &str = r#"{"captureId":"{{id}}","text":"{{text}}","capturedAt":"{{time}}","timezone":"{{timezone}}","source":"{{source}}"}"#;

    fn hook(body: &str) -> Action {
        serde_json::from_value(serde_json::json!({
            "id": "va_h", "name": "Notes", "enabled": true,
            "trigger": {"kind": "hold", "chord": ""}, "entry": ["s"],
            "steps": [{"id": "s", "kind": "webhook", "url": URL, "body": body, "key_header": "X-Api-Key"}],
        }))
        .unwrap()
    }

    /// Every POST: body and key header.
    type Sent = Arc<std::sync::Mutex<Vec<(String, Option<(String, String)>)>>>;

    /// A runner whose sends are kept and answered with HTTP 500.
    fn runner(creds: Arc<MemoryStore>, debug: Option<Arc<DebugLog>>) -> (Runner, Sent) {
        let sent = Sent::default();
        let s = sent.clone();
        let send: WebhookSend = Arc::new(move |_: &str, body: &str, key: Option<(&str, &str)>| {
            let key = key.map(|(h, k)| (h.to_string(), k.to_string()));
            s.lock().unwrap().push((body.into(), key));
            Err(crate::webhook::Failure::Status(500))
        });
        let r = Runner {
            core: Arc::new(crate::core_api::StubCore::new()),
            send,
            script: Arc::new(|_: &std::path::Path, _: &str, _: &[(&str, &str)]| Err("no".into())),
            popup: Arc::new(|_: &str| {}),
            cancelled: Arc::default(),
            debug,
            selection: false,
            creds,
            yield_to: None,
            sending: None,
        };
        (r, sent)
    }

    fn said() -> Dictated {
        Dictated {
            text: "לקנות \"חלב\"\nand bread".into(),
            now_ms: 1_793_096_130_123,
            ..Default::default()
        }
    }

    #[test]
    fn a_webhook_with_a_key_sends_the_five_fields_and_the_header() {
        let creds = MemoryStore::new();
        crate::credentials::set_webhook_key(&*creds, "va_h", URL, KEY).unwrap();
        #[derive(Clone, Default)]
        struct Lines(Arc<std::sync::Mutex<Vec<String>>>);
        impl crate::debug_log::Sink for Lines {
            fn append(&mut self, line: &str) -> std::io::Result<()> {
                self.0.lock().unwrap().push(line.into());
                Ok(())
            }
            fn count(&mut self) -> std::io::Result<usize> {
                Ok(self.0.lock().unwrap().len())
            }
            fn clear(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let lines = Lines::default();
        let log = Arc::new(DebugLog::new(Box::new(lines.clone()), true, false));
        let (r, sent) = runner(creds, Some(log.clone()));
        let a = hook(FIVE);
        let (_, steps) = r.run(&a, &said(), None, false, None);
        // "Retry this step" replays the step's input: the same capture.
        r.retry(&a, "s", &steps[0].input, false);
        // Another run is another capture.
        r.run(&a, &said(), None, false, None);

        let sent = sent.lock().unwrap();
        let v: Value = serde_json::from_str(&sent[0].0).unwrap();
        let id = v["captureId"].as_str().unwrap();
        assert_eq!((id.len(), &id[14..15]), (36, "4"), "{id}");
        assert!("89ab".contains(&id[19..20]), "{id}");
        assert!(!v["timezone"].as_str().unwrap().is_empty());
        assert_eq!(
            v,
            serde_json::json!({
                "captureId": id, "text": said().text, "capturedAt": "2026-10-27T10:15:30.123Z",
                "timezone": v["timezone"], "source": "windows",
            })
        );
        assert_eq!(sent[0].1, Some(("X-Api-Key".into(), KEY.into())));
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[1], sent[0]);
        let again: Value = serde_json::from_str(&sent[2].0).unwrap();
        assert_ne!(again["captureId"], v["captureId"]);
        assert_eq!(again["text"], v["text"]);

        assert!(log.flush(Duration::from_secs(2)));
        let lines = lines.0.lock().unwrap();
        assert!(!lines.is_empty(), "the failure is logged");
        assert!(!lines.iter().any(|l| l.contains(KEY)), "{lines:?}");
        assert!(
            !format!("{steps:?}").contains(KEY),
            "nor in the test's steps"
        );
    }

    #[test]
    fn a_webhook_without_its_key_sends_nothing() {
        let creds = MemoryStore::new();
        let (r, sent) = runner(creds.clone(), None);
        let need = "Add the key for Notes";
        let mut a = hook("");
        let (_, steps) = r.run(&a, &said(), None, false, None);
        assert_eq!(steps[0].error.as_deref(), Some(need));
        // The key of another address is not this one's.
        let other = "https://hooks.example.com/other";
        crate::credentials::set_webhook_key(&*creds, "va_h", other, KEY).unwrap();
        let (_, steps) = r.run(&a, &said(), None, false, None);
        assert_eq!(steps[0].error.as_deref(), Some(need));
        // Nor does a key go over http, saved or not.
        if let StepKind::Webhook { url, .. } = &mut a.steps[0].kind {
            *url = "http://127.0.0.1:9/in".into();
        }
        let (_, steps) = r.run(&a, &said(), None, false, None);
        let e = steps[0].error.clone().unwrap();
        assert!(e.contains("https://"), "{e}");
        assert!(sent.lock().unwrap().is_empty());
    }
}
