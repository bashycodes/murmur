//! Jobs that run on finished text: transforms, auto-apply, translation,
//! plugins (voice actions) and their editor's Test run.

use super::*;

impl Controller {
    /// A transform shortcut: wait for its keys to be up, read the
    /// selection, run the transform on it (off-thread); the answer comes
    /// back as `CommandFinished` and is pasted over the selection. Nothing
    /// selected = the "Select text to transform" notice, nothing pasted.
    pub(super) fn run_transform(&self, session: SessionId, index: u8) {
        let item = self
            .prefs
            .read()
            .unwrap()
            .transforms
            .items
            .get(usize::from(index))
            .cloned();
        let Some(item) = item else {
            let _ = self.tx.send(Input::CommandFinished {
                session,
                result: Err("That transform no longer exists".into()),
            });
            return;
        };
        let target = self.platform.focus_target();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.shared.sessions.lock().unwrap().insert(
            session,
            SessionInfo {
                context: target.as_ref().map(|t| FieldContext {
                    app_id: t.exe.clone(),
                    ..FieldContext::default()
                }),
                target,
                cancelled: cancelled.clone(),
                mode: "transform",
                command: Some(CommandInfo {
                    instruction: item.transform.instruction.clone(),
                    transform: Some(item.transform.name.clone()),
                    ..CommandInfo::default()
                }),
                ..SessionInfo::default()
            },
        );
        let platform = self.platform.clone();
        let core = self.core.clone();
        let shared = self.shared.clone();
        let tx = self.tx.clone();
        let debug = self.debug.clone();
        let instruction = item.transform.instruction;
        let spawned = std::thread::Builder::new()
            .name("murmur-transform".into())
            .spawn(move || {
                // A Ctrl+C fallback must not be read as Win+Alt+C.
                platform.wait_shortcut_released();
                let result = platform.capture_selection().and_then(|sel| {
                    let sel = sel
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| crate::dictation::TRANSFORM_NO_SELECTION.to_string())?;
                    if cancelled.load(Ordering::SeqCst) {
                        return Err(PASTE_CANCELLED.to_string());
                    }
                    let set = |f: &dyn Fn(&mut CommandInfo)| {
                        if let Some(c) = shared
                            .sessions
                            .lock()
                            .unwrap()
                            .get_mut(&session)
                            .and_then(|i| i.command.as_mut())
                        {
                            f(c);
                        }
                    };
                    set(&|c| c.original = Some(sel.clone()));
                    let r = core.transform(
                        &instruction,
                        &sel,
                        murmur_core::transform::Source::Selection,
                        murmur_core::transform::SELECTION_TIMEOUT,
                    );
                    if let Ok(text) = &r {
                        set(&|c| c.result = Some(text.clone()));
                    }
                    r
                });
                if let (Err(e), Some(d)) = (&result, &debug) {
                    d.event("transform", e);
                }
                let _ = tx.send(Input::CommandFinished { session, result });
            });
        if let Err(e) = spawned {
            let _ = self.tx.send(Input::CommandFinished {
                session,
                result: Err(e.to_string()),
            });
        }
    }

    /// Auto-apply: run the chosen transform on a dictation's text before
    /// the paste, within [`murmur_core::transform::AUTO_APPLY_TIMEOUT`]. Any
    /// failure sends the untransformed `text` back to be pasted.
    pub(super) fn run_auto_transform(&self, session: SessionId, text: String) {
        let item = self
            .prefs
            .read()
            .unwrap()
            .transforms
            .auto_apply_item()
            .cloned();
        let plain = self
            .shared
            .sessions
            .lock()
            .unwrap()
            .get(&session)
            .and_then(|i| i.result.as_ref().map(|r| r.plain()))
            .unwrap_or_else(|| crate::paste::plain_text(&text));
        let Some(item) = item else {
            let _ = self.tx.send(Input::AutoTransformFinished {
                session,
                original: text,
                result: Err("auto-apply is off".into()),
            });
            return;
        };
        let core = self.core.clone();
        let shared = self.shared.clone();
        let tx = self.tx.clone();
        let debug = self.debug.clone();
        let fallback = text.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-auto-transform".into())
            .spawn(move || {
                let r = core.transform(
                    &item.transform.instruction,
                    &plain,
                    murmur_core::transform::Source::Dictation,
                    murmur_core::transform::AUTO_APPLY_TIMEOUT,
                );
                match &r {
                    Ok(t) => {
                        if let Some(i) = shared.sessions.lock().unwrap().get_mut(&session) {
                            i.applied = Some(AppliedTransform {
                                name: item.transform.name.clone(),
                                original: plain,
                                result: t.clone(),
                            });
                        }
                    }
                    Err(e) => {
                        if let Some(d) = &debug {
                            d.event("transform", &format!("auto-apply skipped: {e}"));
                        }
                    }
                }
                let _ = tx.send(Input::AutoTransformFinished {
                    session,
                    original: text,
                    result: r,
                });
            });
        if let Err(e) = spawned {
            let _ = self.tx.send(Input::AutoTransformFinished {
                session,
                original: fallback,
                result: Err(e.to_string()),
            });
        }
    }

    /// D90: translate a dictation's text (off-thread) into the chosen
    /// language, or the other installed keyboard language; the answer
    /// comes back as `TranslateFinished`. A success is kept like an
    /// auto-apply transform (pasted instead, History shows the original).
    pub(super) fn run_translate(&self, session: SessionId, text: String) {
        let (plain, source) = self
            .shared
            .sessions
            .lock()
            .unwrap()
            .get(&session)
            .map(|i| {
                let r = i.result.as_ref();
                (
                    r.map(|r| r.plain()),
                    r.and_then(|r| r.language.clone())
                        .or_else(|| i.language.clone()),
                )
            })
            .unwrap_or_default();
        let plain = plain.unwrap_or_else(|| crate::paste::plain_text(&text));
        let req = {
            let p = self.prefs.read().unwrap();
            murmur_core::translate::Request {
                text: plain.clone(),
                source,
                // "" = automatic: the other installed keyboard language (D58).
                target: Some(p.translate_to.clone()).filter(|t| !t.is_empty()),
                installed: self.platform.keyboard_languages(),
                dictionary: crate::core_adapter::to_core_dict(&p.dictation_dictionary()),
            }
        };
        let core = self.core.clone();
        let shared = self.shared.clone();
        let tx = self.tx.clone();
        let debug = self.debug.clone();
        let platform = self.platform.clone();
        let fallback = text.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-translate".into())
            .spawn(move || {
                let r = core.translate(&req, murmur_core::translate::DEFAULT_TIMEOUT);
                match &r {
                    Ok(t) => {
                        if let Some(i) = shared.sessions.lock().unwrap().get_mut(&session) {
                            i.applied = Some(AppliedTransform {
                                name: format!(
                                    "Translate to {}",
                                    murmur_core::config::language_name(&t.target)
                                ),
                                original: plain,
                                result: t.text.clone(),
                            });
                        }
                        // No server or cloud could: the on-device model's
                        // translations are weaker, so say so (L badge).
                        if t.on_device {
                            platform.engine_badge(&crate::router_adapter::Badge {
                                letter: "L",
                                fallback: false,
                                title: None,
                                message: Some(TRANSLATED_ON_DEVICE.into()),
                            });
                        }
                    }
                    Err(e) => {
                        if let Some(d) = &debug {
                            d.event("translate", &format!("not translated: {e}"));
                        }
                    }
                }
                // The pill says why (D90): wrong script, timeout, no AI.
                let r = r
                    .map(|t| t.text)
                    .map_err(|e| crate::router_adapter::translate_notice(&e));
                let _ = tx.send(Input::TranslateFinished {
                    session,
                    original: text,
                    result: r,
                });
            });
        if spawned.is_err() {
            let _ = self.tx.send(Input::TranslateFinished {
                session,
                original: fallback,
                result: Err(crate::dictation::TRANSLATE_SKIPPED.into()),
            });
        }
    }

    /// Remember which voice action a hold is for, once its keys are down.
    pub(super) fn note_action(&self) {
        let Phase::Listening(l) = self.machine.phase() else {
            return;
        };
        let crate::dictation::Mode::Action(i) = l.mode else {
            return;
        };
        let mut g = self.shared.sessions.lock().unwrap();
        if let Some(info) = g.get_mut(&l.session) {
            info.action.get_or_insert_with(|| {
                let p = self.prefs.read().unwrap();
                let items = &p.voice_actions.items;
                match items.get(usize::from(i)) {
                    Some(a) => a.id.clone(),
                    // The Auto shortcut follows the actions' (`Prefs::hotkey_bindings`).
                    None if usize::from(i) == items.len() => crate::voice_actions::AUTO_ID.into(),
                    None => String::new(),
                }
            });
        }
    }

    /// Run the session's voice action on a dictation (off-thread) instead of
    /// pasting it: its one sink gets the envelope, and the report comes
    /// back as `ActionFinished`. A webhook gets one attempt
    /// (`webhook::TIMEOUT`), no retry (D105). The sink not started when Esc
    /// comes is dropped (`Outcome::Cancelled`), like a paste not yet
    /// started; a POST already out runs to its real outcome, which is
    /// reported. An AI step runs first and puts its fields in the
    /// envelope; when it fails no sink runs and the bar says why (the text
    /// stays in History).
    pub(super) fn run_action(&self, session: SessionId, text: String, prefs: Prefs) {
        use crate::voice_actions::{Outcome, Report, Sink};
        let (cancelled, snapshot, id) = {
            let mut g = self.shared.sessions.lock().unwrap();
            match g.get_mut(&session) {
                Some(i) => {
                    // Kept until `ActionFinished`, so its History row is
                    // written.
                    i.pasting = true;
                    (
                        i.cancelled.clone(),
                        i.context_done.clone(),
                        i.action.clone(),
                    )
                }
                None => (Arc::default(), None, None),
            }
        };
        // Auto (D170): the plugin is picked after the dictation, among these.
        let auto = id.as_deref() == Some(crate::voice_actions::AUTO_ID);
        let offered: Vec<murmur_core::actions::Action> =
            crate::voice_actions::auto_offered(&prefs.voice_actions)
                .into_iter()
                .filter(|_| auto)
                .cloned()
                .collect();
        let action = id
            .and_then(|id| prefs.voice_actions.items.iter().find(|a| a.id == id))
            .filter(|a| {
                a.runnable()
                    && crate::voice_actions::not_on_pc(a).is_none()
                    && a.sink().is_some_and(|s| Sink::of(&s.kind).is_some())
            })
            .cloned();
        if action.is_none() && !auto {
            // Deleted or changed while it was held: say so, never run
            // another action or nothing in silence.
            let report = Report(vec![(Sink::Action, Outcome::Failed(ACTION_GONE.into()))]);
            let _ = self.tx.send(Input::ActionFinished { session, report });
            return;
        }
        let is_paste = |a: &murmur_core::actions::Action| {
            a.sink()
                .is_some_and(|s| matches!(s.kind, murmur_core::actions::StepKind::Paste))
        };
        // Built here (it reads the session); runs on the paste sink's thread.
        let job = (auto || action.as_ref().is_some_and(is_paste))
            .then(|| self.paste_job(session, &text, prefs.clone()));
        let shared = self.shared.clone();
        let paste_for = move |name: String| -> Option<PasteJob> {
            let job = job?;
            Some(Box::new(move |over: Option<String>| {
                // An AI step's text: History shows it like an auto-apply
                // transform, and no edit is watched against the dictation.
                if let Some(t) = &over {
                    if let Some(i) = shared.sessions.lock().unwrap().get_mut(&session) {
                        let original = i.result.as_ref().map(|r| r.plain()).unwrap_or_default();
                        i.applied = Some(AppliedTransform {
                            name,
                            original,
                            result: t.clone(),
                        });
                    }
                }
                job(over)
            }))
        };
        let shared = self.shared.clone();
        let read = move || {
            // The app comes from the field snapshot, which may still run.
            if let Some(done) = snapshot {
                let _ = done.wait(CONTEXT_WAIT);
            }
            let g = shared.sessions.lock().unwrap();
            let i = g.get(&session);
            let r = i.and_then(|i| i.result.as_ref());
            let cleaned = r.map_or_else(|| crate::paste::plain_text(&text), |r| r.plain());
            let raw = r.map_or("", |r| r.asr_text.as_str());
            // The app the dictation targeted: the field snapshot's, or the
            // foreground window's exe at the start.
            let app = i
                .and_then(|i| {
                    i.context
                        .as_ref()
                        .map(|c| c.app_id.clone())
                        .filter(|a| !a.is_empty())
                        .or_else(|| i.target.as_ref().map(|t| t.exe.to_ascii_lowercase()))
                })
                .unwrap_or_default();
            Dictated {
                text: cleaned,
                raw: raw.to_string(),
                app,
                now_ms: crate::debug_log::now_unix_ms(),
            }
        };
        let runner = self.action_runner(cancelled);
        let (tx, platform) = (self.tx.clone(), self.platform.clone());
        let spawned = std::thread::Builder::new()
            .name("murmur-action".into())
            .spawn(move || {
                let d = read();
                let finish = |report| {
                    let _ = tx.send(Input::ActionFinished { session, report });
                };
                let refs: Vec<_> = offered.iter().collect();
                let picked = match action {
                    Some(a) => Some((a, None)),
                    // No plugin to pick: no AI call, a normal dictation.
                    None if refs.is_empty() => None,
                    None => match runner.route(&refs, &d.text).0 {
                        // Esc: nothing ran, the text stays in History.
                        None => return finish(Report(vec![(Sink::Action, Outcome::Done)])),
                        Some(Err(m)) => {
                            return finish(Report(vec![(Sink::Action, Outcome::Failed(m))]))
                        }
                        Some(Ok(r)) => r.and_then(|r| {
                            Some((offered.iter().find(|a| a.id == r.id)?.clone(), r.fields))
                        }),
                    },
                };
                let Some((action, routed)) = picked else {
                    // No plugin fits: a normal dictation, pasted.
                    let o = match paste_for(String::new()).map(|j| j(None)) {
                        Some(Err(m)) => Outcome::Failed(m),
                        _ => Outcome::Done,
                    };
                    return finish(Report(vec![(Sink::Paste, o)]));
                };
                let paste = is_paste(&action)
                    .then(|| paste_for(action.name.clone()))
                    .flatten();
                let (mut report, steps) = runner.run(&action, &d, paste, false, routed);
                if auto && !report.cancelled() {
                    // The pill says which plugin Auto ran: "→ Tasks · Sent to webhook".
                    let to = Outcome::Replied(format!("→ {}", action.name.trim()));
                    report.0.insert(0, (Sink::Action, to));
                }
                finish(report);
                // An open plugin editor shows how the held shortcut's run went.
                platform.action_steps(&action.id, &steps, false, true);
            });
        if let Err(e) = spawned {
            let report = Report(vec![(Sink::Action, Outcome::Failed(e.to_string()))]);
            let _ = self.tx.send(Input::ActionFinished { session, report });
        }
    }

    pub(super) fn action_runner(&self, cancelled: Arc<AtomicBool>) -> Runner {
        Runner {
            core: self.core.clone(),
            send: self.webhook_send.clone(),
            script: self.script_run.clone(),
            popup: {
                let p = self.platform.clone();
                Arc::new(move |t: &str| p.show_popup(t))
            },
            cancelled,
            debug: self.debug.clone(),
        }
    }

    /// The editor's Test run: run `action`, the editor's draft (saved or
    /// not, D139), on typed `text` (no speech-to-text, no cleanup, never
    /// pasted), or with `step` retry that step alone on `text` (its
    /// input). `dry_run` stops before the sinks. Off-thread;
    /// `Platform::action_steps` reports the steps.
    pub(super) fn test_action(
        &self,
        action: &murmur_core::actions::Action,
        text: &str,
        dry_run: bool,
        step: Option<&str>,
    ) {
        use crate::voice_actions::StepResult;
        let id = action.id.as_str();
        let refuse = |why: &str| {
            let r = StepResult {
                id: String::new(),
                ok: false,
                ms: 0,
                input: text.into(),
                output: String::new(),
                error: Some(why.into()),
            };
            self.platform.action_steps(id, &[r], step.is_some(), false);
        };
        if !action.runnable() {
            return refuse(ACTION_NEWER);
        }
        if let Some(why) = crate::voice_actions::not_on_pc(action) {
            return refuse(why);
        }
        // The draft never went through a save: the save's checks first
        // (core's shape, script path, URL, this build's sinks). Off, so a
        // draft without a shortcut is still testable.
        let one = murmur_core::actions::VoiceActions {
            items: vec![murmur_core::actions::Action {
                enabled: false,
                ..action.clone()
            }],
            ..Default::default()
        };
        if let Err(e) = crate::voice_actions::validate(&one) {
            return refuse(&e);
        }
        let action = action.clone();
        if self.machine.is_active() {
            return refuse(TEST_BUSY);
        }
        // A second click would POST or run the script twice.
        if self.shared.testing.swap(true, Ordering::SeqCst) {
            return refuse(TEST_RUNNING);
        }
        self.shared.test_cancel.store(false, Ordering::SeqCst);
        let runner = self.action_runner(self.shared.test_cancel.clone());
        let (platform, shared) = (self.platform.clone(), self.shared.clone());
        let (text, step) = (text.to_string(), step.map(str::to_string));
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-action-test".into())
            .spawn(move || {
                let steps = match &step {
                    Some(s) => vec![runner.retry(&action, s, &text, dry_run)],
                    None => {
                        let d = Dictated {
                            text: text.clone(),
                            raw: text,
                            app: String::new(),
                            now_ms: crate::debug_log::now_unix_ms(),
                        };
                        let (report, steps) = runner.run(&action, &d, None, dry_run, None);
                        // A real run shows a pop-up output as a dictation would.
                        if let Some(t) = report.bubble() {
                            let _ = tx.send(Input::ShowAnswer { message: t.into() });
                        }
                        steps
                    }
                };
                shared.testing.store(false, Ordering::SeqCst);
                platform.action_steps(&action.id, &steps, step.is_some(), false);
            });
        if let Err(e) = spawned {
            self.shared.testing.store(false, Ordering::SeqCst);
            refuse(&e.to_string());
        }
    }

    /// "View changes": Home with the last transform's row expanded.
    pub(super) fn view_changes(&self) {
        let row = self.history.as_ref().and_then(|h| {
            let retention = self.prefs.read().unwrap().retention;
            h.lock()
                .unwrap()
                .latest_transform(retention, history::now_ms())
                .ok()
                .flatten()
                .map(|e| e.id)
        });
        self.platform.view_changes(row);
    }
}

/// D90: a translation only the on-device model could make (no server or
/// cloud answered): shown with the L badge.
pub const TRANSLATED_ON_DEVICE: &str = "Translated on this PC: lower quality";
/// The "paste" outcome of a dictation a voice action sent elsewhere: its
/// History row has no pasted text and no edit is watched.
pub const ACTION_NOT_PASTED: &str = "Sent by a plugin, not pasted";
/// Bar text when the held action was deleted or changed before release.
pub const ACTION_GONE: &str = "Plugin was removed or changed; nothing sent";
/// A Test run of a draft with a step or trigger of a newer build.
pub const ACTION_NEWER: &str = "This plugin needs a newer version of the app";
/// A voice action's sink that stopped unexpectedly.
pub const ACTION_FAILED: &str = "Plugin failed";

/// An editor Test run refused while a dictation or action runs.
pub const TEST_BUSY: &str = "Finish the dictation first, then test";
/// A second Test run while one runs.
pub const TEST_RUNNING: &str = "A test is already running";
