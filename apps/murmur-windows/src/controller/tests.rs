use super::*;
use crate::core_api::StubCore;
use crate::dictation::Phase;
use crate::hotkeys::HotkeyAction;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc;
use std::sync::Mutex;

#[derive(Default)]
struct Fake {
    log: Mutex<Vec<String>>,
    sink: Mutex<Option<AudioSink>>,
    levels: Mutex<Vec<f32>>,
    fail_capture: bool,
    /// `paste` blocks until this receives (tests of late cancels).
    paste_gate: Mutex<Option<mpsc::Receiver<()>>>,
    /// Until it sends, prefs.json is being saved.
    save_gate: Mutex<Option<mpsc::Receiver<()>>>,
    /// `snapshot_context` blocks until this receives (a slow UIA).
    snapshot_gate: Mutex<Option<mpsc::Receiver<()>>>,
    /// Foreground window (`focus_target`) and password-field answer.
    focus: Mutex<Option<crate::paste::FocusTarget>>,
    password: Mutex<Option<bool>>,
    on_error: Mutex<Option<CaptureError>>,
    /// Exe of the snapshotted app (default slack.exe).
    exe: Option<&'static str>,
    /// `open_new_note` brings the note window to the front.
    note_opens: bool,
    /// Command Mode: what `capture_selection` answers (`None` = no
    /// selection).
    selection: Mutex<Option<Result<Option<String>, String>>>,
    /// What every read after the first answers (`None` = the same as
    /// `selection`): the selection changed meanwhile.
    reselection: Mutex<Option<Result<Option<String>, String>>>,
    /// `capture_selection` calls so far.
    selection_reads: AtomicU64,
    /// D190: what `selection_seen` answers (a plugin held over a selection).
    seen: AtomicBool,
    /// D37: the foreground window's keyboard language.
    keyboard: Mutex<Option<String>>,
    /// D90: the installed keyboard languages.
    layouts: Vec<String>,
    /// Read aloud: the running voice's `done`.
    speech_done: Mutex<Option<SpeechDone>>,
    /// The last voice's `started`: a test runs it to say audio plays.
    speech_started: Mutex<Option<SpeechStarted>>,
}

impl Fake {
    fn push(&self, s: impl Into<String>) {
        self.log.lock().unwrap().push(s.into());
    }
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    /// What is done on another thread.
    fn wait_for(&self, line: &str) {
        let t0 = std::time::Instant::now();
        while !self.log().iter().any(|l| l == line) {
            assert!(t0.elapsed() < Duration::from_secs(5), "no {line}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn feed_audio(&self, pcm: &[i16]) {
        if let Some(s) = self.sink.lock().unwrap().as_mut() {
            s(pcm);
        }
    }
}

impl Platform for Fake {
    fn play(&self, s: Sound) {
        self.push(format!("play {s:?}"));
    }
    fn keyboard_language(&self) -> Option<String> {
        self.keyboard.lock().unwrap().clone()
    }
    fn keyboard_languages(&self) -> Vec<String> {
        self.layouts.clone()
    }
    fn engine_badge(&self, b: &crate::router_adapter::Badge) {
        self.push(format!(
            "badge {} {}",
            b.letter,
            b.message.as_deref().unwrap_or("-")
        ));
    }
    fn duck(&self) {
        self.push("duck");
    }
    fn unduck(&self) {
        self.push("unduck");
    }
    fn snapshot_context(&self) -> Option<RawSnapshot> {
        let gate = self.snapshot_gate.lock().unwrap().take();
        if let Some(g) = gate {
            let _ = g.recv();
        }
        Some(RawSnapshot {
            exe_path: format!(r"C:\x\{}", self.exe.unwrap_or("slack.exe")),
            ..Default::default()
        })
    }
    fn start_capture(&self, _d: Option<String>, sink: AudioSink) -> Result<(), String> {
        if self.fail_capture {
            return Err("no mic".into());
        }
        *self.sink.lock().unwrap() = Some(sink);
        self.push("capture start");
        Ok(())
    }
    fn stop_capture(&self) {
        *self.sink.lock().unwrap() = None;
        self.push("capture stop");
    }
    fn paste(&self, text: &str, _p: &Prefs) -> Result<(), String> {
        if let Some(rx) = self.paste_gate.lock().unwrap().as_ref() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
        self.push(format!("paste {text}"));
        Ok(())
    }
    fn overlay(&self, st: &OverlayState) {
        self.push(format!("overlay {st:?}"));
    }
    fn save_prefs(&self) {
        if let Some(gate) = self.save_gate.lock().unwrap().as_ref() {
            let _ = gate.recv_timeout(Duration::from_secs(5));
        }
        self.push("save_prefs");
    }
    fn level(&self, l: f32) {
        self.levels.lock().unwrap().push(l);
    }
    fn max_duration_warning(&self, _r: u64) {
        self.push("warn");
    }
    fn api_app(&self, name: &str) {
        self.push(format!("api_app {name}"));
    }
    fn focus_target(&self) -> Option<crate::paste::FocusTarget> {
        self.focus.lock().unwrap().clone()
    }
    fn start_capture_reporting(
        &self,
        d: Option<String>,
        sink: AudioSink,
        on_error: CaptureError,
    ) -> Result<(), String> {
        *self.on_error.lock().unwrap() = Some(on_error);
        self.start_capture(d, sink)
    }
    fn focused_is_password(&self) -> Option<bool> {
        *self.password.lock().unwrap()
    }
    fn copy_text(&self, text: &str) -> Result<(), String> {
        self.push(format!("copy {text}"));
        Ok(())
    }
    fn field_reader(&self) -> Option<Box<dyn FieldReader>> {
        self.push("field_reader");
        None
    }
    fn open_scratchpad(&self) {
        self.push("open scratchpad");
    }
    fn toggle_meeting(&self) {
        self.push("toggle meeting");
    }
    fn open_new_note(&self) -> bool {
        self.push("open new note");
        self.note_opens
    }
    fn live_route(&self, l: Option<&crate::core_api::LiveRouteLabel>) {
        self.push(format!(
            "route {}",
            l.map(|l| l.text.as_str()).unwrap_or("-")
        ));
    }
    fn selection_seen(&self) -> bool {
        self.seen.load(Ordering::SeqCst)
    }
    fn capture_selection(&self) -> Result<Option<String>, String> {
        self.push("capture selection");
        let later = self.selection_reads.fetch_add(1, Ordering::SeqCst) > 0;
        let again = self.reselection.lock().unwrap().clone();
        match again.filter(|_| later) {
            Some(r) => r,
            None => self.selection.lock().unwrap().clone().unwrap_or(Ok(None)),
        }
    }
    fn retry_finished(&self, row: i64, result: &Result<(), String>) {
        self.push(format!("retry {row} {result:?}"));
    }
    fn action_steps(
        &self,
        action: &str,
        steps: &[crate::voice_actions::StepResult],
        retry: bool,
        spoken: bool,
    ) {
        let steps = serde_json::to_string(steps).unwrap();
        self.push(format!("steps {action} {retry} {spoken} {steps}"));
    }
    fn show_popup(&self, text: &str) {
        self.push(format!("popup {text}"));
    }
    fn speak(
        &self,
        text: &str,
        lang: &str,
        voice: &str,
        rate: f64,
        started: SpeechStarted,
        done: SpeechDone,
    ) {
        self.push(format!("speak {lang} {text}"));
        self.push(format!("voice {voice:?} rate {rate}"));
        *self.speech_started.lock().unwrap() = Some(started);
        *self.speech_done.lock().unwrap() = Some(done);
    }
    fn play_audio(&self, audio: Vec<u8>, started: SpeechStarted, done: SpeechDone) {
        self.push(format!("play audio {}", String::from_utf8_lossy(&audio)));
        *self.speech_started.lock().unwrap() = Some(started);
        *self.speech_done.lock().unwrap() = Some(done);
    }
    fn voices(&self) -> Vec<crate::tts::VoiceInfo> {
        ["en-US", "de-DE"]
            .map(|l| crate::tts::VoiceInfo {
                id: format!("voice-{l}"),
                name: format!("Voice {l}"),
                lang: l.into(),
            })
            .to_vec()
    }
    fn stop_speech(&self) {
        self.push("stop speech");
    }
    fn pause_speech(&self, paused: bool) {
        self.push(format!("pause speech {paused}"));
    }
}

struct Rig {
    c: Controller,
    rx: mpsc::Receiver<Input>,
    fake: Arc<Fake>,
    core: Arc<StubCore>,
    t: Arc<AtomicU64>,
}

fn rig(fake: Fake, prefs: Prefs) -> Rig {
    rig_slow(fake, prefs, Duration::ZERO)
}

/// A core whose `start_session*` blocks (model load / server connect).
struct SlowStart {
    inner: Arc<StubCore>,
    delay: Duration,
}

impl CoreApi for SlowStart {
    fn start_session(&self, cfg: crate::core_api::SessionConfig) -> Result<(), String> {
        std::thread::sleep(self.delay);
        self.inner.start_session(cfg)
    }
    fn start_session_info(
        &self,
        cfg: crate::core_api::SessionConfig,
    ) -> Result<Option<crate::core_api::SessionRoute>, String> {
        std::thread::sleep(self.delay);
        self.inner.start_session_info(cfg)
    }
    fn push_audio(&self, pcm: &[i16]) {
        self.inner.push_audio(pcm)
    }
    fn set_context(&self, ctx: FieldContext) {
        self.inner.set_context(ctx)
    }
    fn partial(&self) -> Option<String> {
        None
    }
    fn poll(&self) -> crate::core_api::Poll {
        self.inner.poll()
    }
    fn commit(&self) -> CommitResult {
        self.inner.commit()
    }
    fn cancel(&self) {
        self.inner.cancel()
    }
    fn learn_edit(&self, p: &str, e: &str) -> Vec<crate::core_api::LearnCandidate> {
        self.inner.learn_edit(p, e)
    }
}

fn rig_slow(fake: Fake, prefs: Prefs, delay: Duration) -> Rig {
    rig_with(fake, prefs, |core| {
        if delay.is_zero() {
            core
        } else {
            Arc::new(SlowStart { inner: core, delay })
        }
    })
}

/// `api` wraps the stub core (scripted commits, slow starts).
fn rig_with(fake: Fake, prefs: Prefs, api: impl FnOnce(Arc<StubCore>) -> Arc<dyn CoreApi>) -> Rig {
    let fake = Arc::new(fake);
    let core = Arc::new(StubCore::new());
    let api = api(core.clone());
    let (tx, rx) = mpsc::channel();
    let t = Arc::new(AtomicU64::new(0));
    let tc = t.clone();
    let c = Controller::new(
        fake.clone(),
        api,
        Arc::new(RwLock::new(prefs)),
        tx,
        Box::new(move || tc.load(Ordering::SeqCst)),
    );
    Rig {
        c,
        rx,
        fake,
        core,
        t,
    }
}

impl Rig {
    fn at(&mut self, ms: u64, i: Input) {
        self.t.store(ms, Ordering::SeqCst);
        self.c.handle(i);
        // D190: a plugin hold's look for a selection answers first.
        while matches!(self.c.machine().phase(), Phase::Listening(l)
            if l.look == crate::dictation::Look::Pending)
        {
            self.pump();
        }
    }
    /// The config of the `n`-th background start.
    fn wait_config(&self, n: usize) -> crate::core_api::SessionConfig {
        for _ in 0..400 {
            if self.core.starts() >= n {
                return self.core.last_config().unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("start {n} never happened");
    }
    /// Feed back the next async completion.
    fn pump(&mut self) {
        let i = self
            .rx
            .recv_timeout(Duration::from_secs(2))
            .expect("completion");
        self.c.handle(i);
    }
    /// Handle whatever comes back until nothing has for a while.
    fn drain(&mut self) {
        while let Ok(i) = self.rx.recv_timeout(Duration::from_millis(300)) {
            self.c.handle(i);
        }
    }
    /// D190: plugin `i`'s shortcut tapped at `ms` (a run on the selection).
    fn tap_plugin(&mut self, ms: u64, i: u8) {
        self.at(ms, Input::Hotkey(HotkeyAction::ActionDown(i)));
        self.at(ms + 50, Input::Hotkey(HotkeyAction::ActionUp(i)));
    }
}

#[test]
fn full_ptt_dictation_pastes_core_text() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    assert!(r.c.dictating_flag().load(Ordering::SeqCst));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump(); // Committed
    r.pump(); // PasteFinished
    assert!(matches!(r.c.machine().phase(), Phase::Pasted { .. }));
    assert!(!r.c.dictating_flag().load(Ordering::SeqCst));
    // The learn watch starts on its own thread after the paste and
    // may or may not have logged yet (learn_watch_started covers it).
    let log: Vec<String> = r
        .fake
        .log()
        .into_iter()
        .filter(|l| l != "field_reader")
        .collect();
    assert_eq!(
        log,
        vec![
            "play Start",
            "duck",
            "capture start",
            "overlay ActivePtt",
            "capture stop",
            "unduck",
            "play Stop",
            "overlay Processing",
            "paste [stub: 1.0 s of audio]",
            "play Paste",
            "overlay Resting",
        ]
    );
    assert_eq!(
        r.fake.levels.lock().unwrap().len(),
        6 + 1,
        "1 s = 6 x 160 ms + reset"
    );
}

/// Command Mode with `selection` selected: chord, 1 s of speech,
/// release; returns the rig after the commit (instruction known).
/// `script` sets the core's answer (and the re-read selection) before
/// the command thread can read them.
fn command_rig(selection: Result<Option<String>, String>, script: impl FnOnce(&Rig)) -> Rig {
    let fake = Fake::default();
    *fake.selection.lock().unwrap() = Some(selection);
    let mut r = rig(fake, Prefs::default());
    script(&r);
    r.c =
        r.c.with_history(Arc::new(Mutex::new(History::open_in_memory().unwrap())));
    r.at(0, Input::Hotkey(HotkeyAction::CommandDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::CommandUp));
    r.pump(); // Committed -> Effect::Command
    r
}

fn history_latest(r: &Rig) -> Option<history::Entry> {
    r.c.history
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .latest(crate::prefs::Retention::Keep, history::now_ms())
        .unwrap()
}

#[test]
fn command_mode_rewrites_the_selection_and_records_it() {
    let mut r = command_rig(Ok(Some("cant come tmrw".into())), |r| {
        r.core
            .set_command_reply(Ok("I won't be able to come tomorrow.".into()))
    });
    r.pump(); // CommandFinished -> Paste
    r.pump(); // PasteFinished
    let log = r.fake.log();
    assert!(
        log.contains(&"overlay ActiveCommand".to_string()),
        "{log:?}"
    );
    assert!(
        log.contains(&"overlay CommandProcessing".to_string()),
        "{log:?}"
    );
    assert!(log.contains(&"capture selection".to_string()));
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste I won't be able to come tomorrow."]);
    assert_eq!(
        r.core.commands(),
        [(
            "[stub: 1.0 s of audio]".to_string(),
            Some("cant come tmrw".to_string())
        )]
    );
    let e = history_latest(&r).expect("history row");
    assert!(e.command);
    assert_eq!(e.raw, "[stub: 1.0 s of audio]", "the instruction");
    assert_eq!(e.original.as_deref(), Some("cant come tmrw"));
    assert_eq!(e.best_text(), "I won't be able to come tomorrow.");
    assert_eq!(
        r.c.shared.last_text.lock().unwrap().as_deref(),
        Some("I won't be able to come tomorrow."),
        "Paste last repeats the result"
    );
}

/// Prefs with one selected-text plugin (D189): an AI step, then `sink`.
fn selection_prefs(sink: &str) -> Prefs {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = vec![serde_json::from_str(&format!(
        r#"{{"id":"va_tf_polish","name":"Polish","enabled":true,"runs_on":"selection",
            "trigger":{{"kind":"hold","chord":"Win+Shift+Q"}},"entry":["ai"],
            "steps":[{{"id":"ai","kind":"interpret","prompt":"Make it clearer.",
                      "fields":[{{"name":"text"}}],"next":["out"]}},
                     {{"id":"out",{sink}}}]}}"#
    ))
    .unwrap()];
    prefs
}

fn selection_rig(selection: Result<Option<String>, String>, prefs: Prefs) -> Rig {
    let fake = Fake::default();
    // D190: UI Automation sees what Command Mode's capture reads.
    let seen = matches!(&selection, Ok(Some(t)) if !t.trim().is_empty());
    fake.seen.store(seen, Ordering::SeqCst);
    *fake.selection.lock().unwrap() = Some(selection);
    let mut r = rig(fake, prefs);
    r.c =
        r.c.with_history(Arc::new(Mutex::new(History::open_in_memory().unwrap())));
    r
}

/// Command Mode and selected-text plugins read the selection.
#[test]
fn the_selection_is_read_for_commands_and_selection_plugins() {
    let prefs = selection_prefs(r#""kind":"paste""#);
    let mut r = selection_rig(Ok(Some("teh draft".into())), prefs.clone());
    r.core.set_transform_reply(Ok("The draft.".into()));
    r.tap_plugin(0, 0);
    r.drain();
    let log = r.fake.log();
    assert!(log.contains(&"capture selection".to_string()), "{log:?}");
    assert!(log.contains(&"paste The draft.".to_string()), "{log:?}");

    let fake = Fake::default();
    *fake.selection.lock().unwrap() = Some(Ok(Some("cant come tmrw".into())));
    let mut r = rig(fake, prefs);
    r.core
        .set_command_reply(Ok("I can't come tomorrow.".into()));
    r.at(0, Input::Hotkey(HotkeyAction::CommandDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::CommandUp));
    r.pump();
    r.pump();
    r.pump();
    assert_eq!(
        r.core.commands(),
        [(
            "[stub: 1.0 s of audio]".to_string(),
            Some("cant come tmrw".to_string())
        )]
    );
}

#[test]
fn a_selection_plugin_rewrites_the_selection_and_records_it() {
    let mut r = selection_rig(
        Ok(Some("teh draft".into())),
        selection_prefs(r#""kind":"paste""#),
    );
    r.core.set_transform_reply(Ok("The draft.".into()));
    r.tap_plugin(0, 0);
    assert!(r.c.dictating_flag().load(Ordering::SeqCst));
    r.drain();
    let log = r.fake.log();
    // D190: the mic only buffered while it looked; dropped unheard.
    let from = log
        .iter()
        .position(|l| l == "overlay CommandProcessing")
        .expect("processing");
    assert_eq!(log[..from], ["capture start", "capture stop"], "{log:?}");
    assert_eq!(
        log[from..]
            .iter()
            .filter(|l| !l.starts_with("steps"))
            .collect::<Vec<_>>(),
        [
            "overlay CommandProcessing",
            "capture selection",
            "paste The draft.",
            "play Paste",
            "overlay Resting",
        ],
        "no sound, no ducking"
    );
    assert_eq!(r.core.starts(), 0, "no speech session");
    // D189: one `text` field = D32's rewrite prompt, on the raw selection.
    assert_eq!(
        r.core.transforms(),
        [(
            "Make it clearer.".to_string(),
            "teh draft".to_string(),
            murmur_core::transform::Source::Selection
        )]
    );
    assert!(r.core.interprets().is_empty(), "not the fields prompt");
    let e = history_latest(&r).expect("history row");
    assert!(e.command);
    assert_eq!(e.transform.as_deref(), Some("Polish"));
    assert_eq!(e.raw, "Make it clearer.");
    assert_eq!(e.original.as_deref(), Some("teh draft"));
    assert_eq!(e.best_text(), "The draft.");
}

#[test]
fn a_selection_plugin_with_another_output_reports_it_and_pastes_nothing() {
    let mut r = selection_rig(
        Ok(Some("teh draft".into())),
        selection_prefs(r#""kind":"popup""#),
    );
    r.core.set_transform_reply(Ok("The draft.".into()));
    r.tap_plugin(0, 0);
    r.drain();
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(
        log.iter().any(|l| l.contains("text: The draft.")),
        "{log:?}"
    );
    assert!(!r.c.machine().is_active());
}

#[test]
fn a_selection_plugin_whose_ai_fails_says_why_and_pastes_nothing() {
    let mut r = selection_rig(
        Ok(Some("teh draft".into())),
        selection_prefs(r#""kind":"paste""#),
    );
    r.core
        .set_interpret_reply(Err(murmur_core::actions::InterpretError::NotJson {
            raw: "no".into(),
        }));
    r.tap_plugin(0, 0);
    r.drain();
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(log.contains(&"play Error".to_string()), "{log:?}");
    assert_eq!(history_latest(&r), None);
}

#[test]
fn a_selection_plugin_with_nothing_selected_says_so_and_pastes_nothing() {
    let mut r = selection_rig(Ok(Some("  ".into())), selection_prefs(r#""kind":"paste""#));
    r.tap_plugin(0, 0);
    r.drain();
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(
        log.iter()
            .any(|l| l.contains("Notice") && l.contains("Select text")),
        "{log:?}"
    );
    assert!(
        !log.contains(&"play Error".to_string()),
        "a notice, not an error"
    );
    assert!(r.core.transforms().is_empty(), "no AI call");
    assert_eq!(history_latest(&r), None);
}

#[test]
fn a_selection_past_the_limit_is_refused_not_cut() {
    let long = "x".repeat(crate::voice_actions::MAX_SELECTION_CHARS + 1);
    let mut r = selection_rig(Ok(Some(long)), selection_prefs(r#""kind":"paste""#));
    r.tap_plugin(0, 0);
    r.drain();
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(
        log.iter().any(|l| l.contains("select less text")),
        "{log:?}"
    );
    assert!(r.core.transforms().is_empty(), "no AI call");
}

#[test]
fn a_plugin_held_over_a_selection_runs_on_it() {
    // D190: the hold records at once; the look finds a selection.
    let mut prefs = selection_prefs(r#""kind":"paste""#);
    prefs.voice_actions.items[0].runs_on.clear();
    let mut r = selection_rig(Ok(Some("teh draft".into())), prefs);
    r.core.set_transform_reply(Ok("The draft.".into()));
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.drain();
    let log = r.fake.log();
    assert!(log.contains(&"paste The draft.".to_string()), "{log:?}");
    assert!(r.core.interprets().is_empty(), "the rewrite prompt");
}

#[test]
fn a_plugin_held_with_nothing_selected_starts_late_and_loses_no_audio() {
    // D190: nothing audible or sent while it looks; then all of it.
    let (mut r, sent) = action_rig(two_actions(), Ok(200));
    r.t.store(0, Ordering::SeqCst);
    r.c.handle(Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.fake.feed_audio(&[1000; 16_000]);
    assert_eq!(r.core.starts(), 0, "held while it looks");
    assert!(!r
        .fake
        .log()
        .iter()
        .any(|l| l == "play Start" || l == "duck"));
    r.pump(); // the look: nothing selected
    assert!(r.fake.log().contains(&"play Start".to_string()));
    r.wait_config(1);
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(0)));
    r.drain();
    let sent = sent.lock().unwrap();
    assert!(sent[0].1.contains("[stub: 2.0 s of audio]"), "{sent:?}");
}

#[test]
fn auto_tapped_runs_nothing_and_never_looks() {
    let mut r = selection_rig(
        Ok(Some("teh draft".into())),
        selection_prefs(r#""kind":"paste""#),
    );
    // Auto's shortcut follows the plugins' (index = their count).
    r.tap_plugin(0, 1);
    r.drain();
    let log = r.fake.log();
    assert!(
        !log.iter()
            .any(|l| l == "overlay CommandProcessing" || l == "capture selection"),
        "{log:?}"
    );
    assert!(
        !log.iter()
            .any(|l| l.contains(ACTION_GONE) || l.starts_with("paste")),
        "{log:?}"
    );
    assert!(!r.c.machine().is_active());
}

#[test]
fn a_selection_plugin_keeps_the_selections_spaces_round_the_answer() {
    let mut r = selection_rig(
        Ok(Some("  teh draft \n".into())),
        selection_prefs(r#""kind":"paste""#),
    );
    r.core.set_transform_reply(Ok(" The draft. ".into()));
    r.tap_plugin(0, 0);
    r.drain();
    let log = r.fake.log();
    assert!(
        log.contains(&"paste   The draft. \n".to_string()),
        "{log:?}"
    );
}

#[test]
fn a_selection_plugin_whose_ai_writes_nothing_keeps_the_selection() {
    let mut r = selection_rig(
        Ok(Some("teh draft".into())),
        selection_prefs(r#""kind":"paste""#),
    );
    r.core.set_transform_reply(Ok("  ".into()));
    r.tap_plugin(0, 0);
    r.drain();
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(log.iter().any(|l| l.contains(AI_EMPTY)), "{log:?}");
    assert_eq!(history_latest(&r), None);
    assert!(!r.c.machine().is_active());
}

#[test]
fn a_selection_plugin_reading_several_fields_uses_the_fields_prompt() {
    let mut prefs = selection_prefs(r#""kind":"paste""#);
    if let murmur_core::actions::StepKind::Interpret { fields, .. } =
        &mut prefs.voice_actions.items[0].steps[0].kind
    {
        fields.push(murmur_core::actions::Field {
            name: "tone".into(),
            ..Default::default()
        });
    }
    let mut r = selection_rig(Ok(Some("teh draft".into())), prefs);
    r.core
        .set_interpret_reply(Ok(r#"{"text":"The draft.","tone":"plain"}"#));
    r.tap_plugin(0, 0);
    r.drain();
    assert_eq!(r.core.interprets(), ["teh draft"]);
    assert!(r.core.transforms().is_empty());
    assert!(r.fake.log().contains(&"paste The draft.".to_string()));
}

// ---- voice actions (D105's webhook) ----

type Sent = Arc<Mutex<Vec<(String, String)>>>;

/// A rig with History whose webhook sender records each POST and
/// answers `answer`. Its one voice action is D105's webhook setting,
/// migrated.
fn webhook_rig(answer: Result<u16, crate::webhook::Failure>) -> (Rig, Sent) {
    let mut prefs = Prefs {
        legacy_webhook_url: "https://hooks.example.com/in?token=abc".into(),
        ..Prefs::default()
    };
    prefs.shortcuts.legacy_webhook = Some("Ctrl+Alt+W".parse().unwrap());
    prefs.take_legacy_webhook();
    assert!(prefs.voice_actions.items[0].enabled);
    action_rig(prefs, answer)
}

fn action_rig(prefs: Prefs, answer: Result<u16, crate::webhook::Failure>) -> (Rig, Sent) {
    let mut r = rig(Fake::default(), prefs);
    let sent: Sent = Arc::default();
    let log = sent.clone();
    r.c =
        r.c.with_history(Arc::new(Mutex::new(History::open_in_memory().unwrap())))
            .with_webhook_sender(Arc::new(
                move |url: &str, body: &str, _: Option<(&str, &str)>| {
                    log.lock().unwrap().push((url.into(), body.into()));
                    answer.clone()
                },
            ));
    (r, sent)
}

fn dictate_to_webhook(r: &mut Rig) {
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(0)));
    r.pump(); // Committed -> RunAction
    r.pump(); // ActionFinished
}

#[test]
fn a_paste_plugin_pastes_and_the_bar_says_so() {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = vec![serde_json::from_str(
        r#"{"id":"va_1","name":"Paste","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+B"},"entry":["paste"],
            "steps":[{"id":"paste","kind":"paste"}]}"#,
    )
    .unwrap()];
    let (mut r, sent) = action_rig(prefs, Ok(200));
    dictate_to_webhook(&mut r);
    assert!(sent.lock().unwrap().is_empty());
    let log = r.fake.log();
    assert!(log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(
        log.iter().any(|l| l.contains(crate::voice_actions::PASTED)),
        "{log:?}"
    );
    let e = history_latest(&r).expect("kept in History");
    assert!(e.pasted.is_some(), "the paste sink pasted it");
}

#[test]
fn a_paste_after_an_ai_step_pastes_its_text_field_and_history_keeps_both() {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = vec![serde_json::from_str(
        r#"{"id":"va_1","name":"Emojis","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+B"},"entry":["ai"],
            "steps":[{"id":"ai","kind":"interpret","prompt":"Add emojis.",
                      "fields":[{"name":"text"}],"next":["paste"]},
                     {"id":"paste","kind":"paste"}]}"#,
    )
    .unwrap()];
    let (mut r, _) = action_rig(prefs, Ok(200));
    r.core
        .set_interpret_reply(Ok(r#"{"text":"Lunch at noon 🍜"}"#));
    dictate_to_webhook(&mut r);
    let log = r.fake.log();
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste Lunch at noon 🍜"], "{log:?}");
    let e = history_latest(&r).expect("kept in History");
    assert_eq!(e.pasted.as_deref(), Some("Lunch at noon 🍜"));
    assert_eq!(e.original.as_deref(), Some("[stub: 1.0 s of audio]"));
    assert_eq!(e.transform.as_deref(), Some("Emojis"));

    // A null field pastes the dictation as usual.
    let mut r2 = r;
    r2.core.set_interpret_reply(Ok(r#"{"text":null}"#));
    dictate_to_webhook(&mut r2);
    let log = r2.fake.log();
    assert_eq!(
        log.iter()
            .rfind(|l| l.starts_with("paste"))
            .map(String::as_str),
        Some("paste [stub: 1.0 s of audio]"),
        "{log:?}"
    );
}

fn two_actions() -> Prefs {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = ["a", "b"]
        .iter()
        .map(|n| {
            serde_json::from_str(&format!(
                r#"{{"id":"va_{n}","name":"{n}","enabled":true,
                    "trigger":{{"kind":"hold","chord":"Ctrl+Alt+{}"}},"entry":["h"],
                    "steps":[{{"id":"h","kind":"webhook","url":"https://hooks.example.com/{n}"}}]}}"#,
                n.to_ascii_uppercase()
            ))
            .unwrap()
        })
        .collect();
    prefs
}

#[test]
fn the_second_actions_keys_post_to_the_second_actions_url() {
    let (mut r, sent) = action_rig(two_actions(), Ok(200));
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(1)));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(1)));
    r.pump(); // Committed -> RunAction
    r.pump(); // ActionFinished
    let sent = sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "https://hooks.example.com/b");
}

/// D170: hold the Auto shortcut (one past the plugins of `prefs`), and the
/// fake AI's `reply` answers every AI call.
fn dictate_auto_with(mut prefs: Prefs, reply: &str) -> (Rig, Sent) {
    prefs.shortcuts.auto = Some("Ctrl+Alt+Q".parse().unwrap());
    let i = prefs.voice_actions.items.len();
    assert_eq!(prefs.hotkey_bindings().actions.len(), i + 1);
    let (mut r, sent) = action_rig(prefs, Ok(200));
    r.core.set_interpret_reply(Ok(reply));
    let i = i as u8;
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(i)));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(i)));
    r.pump(); // Committed -> RunAction
    r.pump(); // ActionFinished
    (r, sent)
}

/// Two paste plugins, "a" and "b": outputs every build runs (a webhook
/// isn't offered in a build that can't send).
fn dictate_auto_plugin(reply: &str) -> (Rig, Sent) {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = ["a", "b"]
        .iter()
        .map(|n| {
            serde_json::from_str(&format!(
                r#"{{"id":"va_{n}","name":"{n}","enabled":true,
                    "trigger":{{"kind":"hold","chord":"Ctrl+Alt+{}"}},"entry":["p"],
                    "steps":[{{"id":"p","kind":"paste"}}]}}"#,
                n.to_ascii_uppercase()
            ))
            .unwrap()
        })
        .collect();
    dictate_auto_with(prefs, reply)
}

/// An AI pop-up plugin with no shortcut of its own (D170: on, Auto only),
/// and a paste plugin with an AI step (D164).
fn ai_plugins() -> Prefs {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = vec![
        serde_json::from_str(
            r#"{"id":"va_t","name":"Tasks","enabled":true,
            "trigger":{"kind":"hold","chord":""},"entry":["ai"],
            "steps":[{"id":"ai","kind":"interpret","prompt":"A task.",
                      "fields":[{"name":"title"}],"next":["h"]},
                     {"id":"h","kind":"popup"}]}"#,
        )
        .unwrap(),
        serde_json::from_str(
            r#"{"id":"va_e","name":"Emojis","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+B"},"entry":["ai"],
            "steps":[{"id":"ai","kind":"interpret","prompt":"Add emojis.",
                      "fields":[{"name":"text"}],"next":["paste"]},
                     {"id":"paste","kind":"paste"}]}"#,
        )
        .unwrap(),
    ];
    crate::voice_actions::validate(&prefs.voice_actions).expect("on without a shortcut saves");
    prefs
}

#[test]
fn auto_injects_its_fields_and_skips_the_plugins_own_ai_step() {
    let (r, _) = dictate_auto_with(
        ai_plugins(),
        r#"{"plugin":"1","1.title":"Water the plants","2.text":null}"#,
    );
    assert_eq!(r.core.interprets().len(), 1, "one AI call, the routing one");
    // The pop-up shows the routed fields (name: value).
    let log = r.fake.log();
    assert!(
        log.iter().any(|l| l.contains("title: Water the plants")),
        "{log:?}"
    );
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
}

#[test]
fn auto_into_a_paste_plugin_with_an_ai_step_pastes_its_field() {
    let (r, sent) = dictate_auto_with(
        ai_plugins(),
        r#"{"plugin":"2","1.title":null,"2.text":"Lunch at noon 🍜"}"#,
    );
    assert_eq!(r.core.interprets().len(), 1);
    assert!(sent.lock().unwrap().is_empty());
    let log = r.fake.log();
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste Lunch at noon 🍜"], "{log:?}");
    let e = history_latest(&r).expect("kept in History");
    assert_eq!(e.transform.as_deref(), Some("Emojis"));
}

#[test]
fn auto_with_no_plugin_on_pastes_without_an_ai_call() {
    let (r, _) = dictate_auto_with(Prefs::default(), r#"{"plugin":"1"}"#);
    assert!(r.core.interprets().is_empty());
    let log = r.fake.log();
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste [stub: 1.0 s of audio]"], "{log:?}");
}

#[test]
fn auto_runs_the_plugin_the_ai_picked_and_the_bar_names_it() {
    let (r, _) = dictate_auto_plugin(r#"{"plugin":"2"}"#);
    assert_eq!(
        r.core.interprets(),
        ["[stub: 1.0 s of audio]"],
        "one AI call"
    );
    let log = r.fake.log();
    assert!(log.iter().any(|l| l.contains("→ b · Pasted")), "{log:?}");
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste [stub: 1.0 s of audio]"], "{log:?}");
}

#[test]
fn auto_with_no_plugin_that_fits_pastes_the_dictation() {
    let (r, sent) = dictate_auto_plugin(r#"{"plugin":null}"#);
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(r.core.interprets().len(), 1);
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.contains('→')), "{log:?}");
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste [stub: 1.0 s of audio]"], "{log:?}");
}

#[test]
fn auto_that_cant_pick_sends_and_pastes_nothing() {
    let (r, sent) = dictate_auto_plugin("no json here");
    assert!(sent.lock().unwrap().is_empty());
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
}

#[test]
fn an_action_deleted_while_held_runs_nothing_and_says_so() {
    let (mut r, sent) = action_rig(two_actions(), Ok(200));
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.fake.feed_audio(&[1000; 16_000]);
    // Settings deletes "a" mid-hold: index 0 is now "b".
    r.c.prefs.write().unwrap().voice_actions.items.remove(0);
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(0)));
    r.pump(); // Committed -> RunAction
    r.pump(); // ActionFinished
    assert!(sent.lock().unwrap().is_empty(), "never b's URL");
    let log = r.fake.log();
    assert!(log.iter().any(|l| l.contains(ACTION_GONE)), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
}

/// D217: a dictation is no meeting.
#[test]
fn a_plugin_turned_into_a_meeting_one_while_held_runs_nothing_and_says_so() {
    let (mut r, sent) = action_rig(two_actions(), Ok(200));
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.fake.feed_audio(&[1000; 16_000]);
    r.c.prefs.write().unwrap().voice_actions.items[0].trigger =
        murmur_core::actions::Trigger::MeetingEnd;
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(0)));
    r.pump(); // Committed -> RunAction
    r.pump(); // ActionFinished
    assert!(sent.lock().unwrap().is_empty());
    let log = r.fake.log();
    assert!(log.iter().any(|l| l.contains(ACTION_GONE)), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
}

#[test]
fn a_webhook_dictation_is_posted_as_json_and_never_pasted() {
    let (mut r, sent) = webhook_rig(Ok(204));
    dictate_to_webhook(&mut r);
    let sent = sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "one attempt");
    let (url, body) = &sent[0];
    assert_eq!(url, "https://hooks.example.com/in?token=abc");
    let v: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(v["text"], "[stub: 1.0 s of audio]");
    assert_eq!(v["raw"], "[stub: 1.0 s of audio]");
    assert_eq!(v["app"], "slack.exe", "the app dictated into");
    assert!(v["time"].as_str().unwrap().ends_with('Z'), "{v}");
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(
        log.iter().any(|l| l.contains(crate::webhook::SENT)),
        "{log:?}"
    );
    let e = history_latest(&r).expect("kept in History");
    assert_eq!(e.raw, "[stub: 1.0 s of audio]");
    assert_eq!(e.pasted, None);
}

#[test]
fn a_failed_webhook_says_its_status_and_keeps_the_text_in_history() {
    let (mut r, sent) = webhook_rig(Err(crate::webhook::Failure::Status(500)));
    dictate_to_webhook(&mut r);
    assert_eq!(sent.lock().unwrap().len(), 1, "no retry");
    let log = r.fake.log();
    assert!(
        log.iter()
            .any(|l| l.contains("Error") && l.contains("Webhook failed (HTTP 500)")),
        "{log:?}"
    );
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
    let e = history_latest(&r).expect("the text stays in History");
    assert_eq!(e.raw, "[stub: 1.0 s of audio]");
    assert_eq!(e.pasted, None);
    assert_eq!(r.c.last_text().as_deref(), Some("[stub: 1.0 s of audio]"));
}

/// One action: an AI step asking for `title` and `due`, then a webhook.
fn ai_rig() -> (Rig, Sent) {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = vec![serde_json::from_str(
        r#"{"id":"va_1","name":"Task","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+T"},"entry":["ai"],
            "steps":[{"id":"ai","kind":"interpret","prompt":"A task.",
                      "fields":[{"name":"title"},{"name":"due"}],"next":["hook"]},
                     {"id":"hook","kind":"webhook","url":"https://hooks.example.com/t"}]}"#,
    )
    .unwrap()];
    action_rig(prefs, Ok(200))
}

// ---- the editor's Test run ----

type Spawned = Arc<Mutex<Vec<String>>>;

/// `a` with each script file name made an absolute path on this OS (a
/// test run checks it as a save does).
fn absolute_scripts(mut a: murmur_core::actions::Action) -> murmur_core::actions::Action {
    for s in &mut a.steps {
        if let murmur_core::actions::StepKind::Script { path } = &mut s.kind {
            *path = std::env::temp_dir().join(&*path).display().to_string();
        }
    }
    a
}

/// An AI step and a script; the script runs in a fake that records
/// each envelope and prints two lines.
fn test_tab_rig() -> (Rig, Sent, Spawned) {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = vec![serde_json::from_str(
        r#"{"id":"va_t","name":"Task","enabled":true,
            "trigger":{"kind":"hold","chord":"Ctrl+Alt+T"},"entry":["ai"],
            "steps":[{"id":"ai","kind":"interpret","prompt":"A task.",
                      "fields":[{"name":"title"}],"next":["run"]},
                     {"id":"run","kind":"script","path":"add.py"}]}"#,
    )
    .map(absolute_scripts)
    .unwrap()];
    let (mut r, sent) = action_rig(prefs, Ok(200));
    let spawned: Spawned = Arc::default();
    let log = spawned.clone();
    r.c = r.c.with_script_runner(Arc::new(
        move |_: &std::path::Path, body: &str, _: &[(&str, &str)]| {
            #[cfg(unix)]
            use std::os::unix::process::ExitStatusExt;
            #[cfg(windows)]
            use std::os::windows::process::ExitStatusExt;
            log.lock().unwrap().push(body.into());
            Ok::<_, String>(crate::action_script::Run {
                status: Some(std::process::ExitStatus::from_raw(0)),
                stdout: "Added\nid 7\n".into(),
                stderr: String::new(),
            })
        },
    ));
    r.core
        .set_interpret_reply(Ok(r#"{"title":"Water the plants"}"#));
    (r, sent, spawned)
}

/// The Test run's `n`-th report (1-based): (retry, steps).
fn wait_steps(r: &Rig, n: usize) -> (bool, Vec<serde_json::Value>) {
    let (retry, _, steps) = wait_report(r, n);
    (retry, steps)
}

/// The `n`-th report (1-based): (retry, spoken, steps).
fn wait_report(r: &Rig, n: usize) -> (bool, bool, Vec<serde_json::Value>) {
    for _ in 0..400 {
        let got: Vec<String> = r
            .fake
            .log()
            .into_iter()
            .filter(|l| l.starts_with("steps "))
            .collect();
        if let Some(l) = got.get(n - 1) {
            let mut parts = l.splitn(5, ' ').skip(1);
            assert_eq!(parts.next(), Some("va_t"));
            let retry = parts.next() == Some("true");
            let spoken = parts.next() == Some("true");
            let steps = serde_json::from_str(parts.next().unwrap()).unwrap();
            return (retry, spoken, steps);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no steps report {n}");
}

/// Test saved plugin `va_t` (the editor's draft equals it).
fn test_run(r: &mut Rig, dry_run: bool, step: Option<&str>, text: &str) {
    let saved =
        r.c.prefs
            .read()
            .unwrap()
            .voice_actions
            .items
            .iter()
            .find(|a| a.id == "va_t")
            .cloned();
    test_draft(r, saved.expect("plugin va_t"), dry_run, step, text);
}

fn test_draft(
    r: &mut Rig,
    action: murmur_core::actions::Action,
    dry_run: bool,
    step: Option<&str>,
    text: &str,
) {
    r.c.handle(Input::ActionTest {
        action: Box::new(action),
        text: text.into(),
        dry_run,
        step: step.map(Into::into),
        key: None,
    });
}

/// D256: the typed key is the one sent, and is saved nowhere.
#[cfg(feature = "webhook")]
#[test]
fn a_test_run_sends_the_typed_key_without_saving_it() {
    use crate::credentials::{set_webhook_key, webhook_key, MemoryStore, TypedKey};
    let url = "https://hooks.example.com/in";
    let (mut r, _) = action_rig(Prefs::default(), Ok(200));
    let keys: Arc<Mutex<Vec<String>>> = Arc::default();
    let got = keys.clone();
    r.c = r.c.with_webhook_sender(Arc::new(
        move |_: &str, _: &str, key: Option<(&str, &str)>| {
            got.lock().unwrap().push(key.unwrap().1.into());
            Ok(200)
        },
    ));
    let creds = MemoryStore::new();
    set_webhook_key(&*creds, "va_t", "https://hooks.example.com/old", "old-key").unwrap();
    r.c = r.c.with_credentials(creds.clone());
    let action: murmur_core::actions::Action = serde_json::from_value(serde_json::json!({
        "id": "va_t", "name": "Notes", "trigger": {"kind": "hold", "chord": ""}, "entry": ["s"],
        "steps": [{"id": "s", "kind": "webhook", "url": url, "key_header": "X-Api-Key"}],
    }))
    .unwrap();
    let input = Input::ActionTest {
        action: Box::new(action),
        text: "water the plants".into(),
        dry_run: false,
        step: None,
        key: Some(TypedKey("typed-key".into())),
    };
    assert!(!format!("{input:?}").contains("typed-key"));
    r.c.handle(input);
    let (_, steps) = wait_steps(&r, 1);
    assert_eq!(steps[0]["ok"], true, "{steps:?}");
    assert_eq!(*keys.lock().unwrap(), ["typed-key"]);
    assert_eq!(webhook_key(&*creds, "va_t").unwrap().0, "old-key");
}

#[test]
fn a_typed_test_runs_every_step_and_reports_each() {
    let (mut r, sent, spawned) = test_tab_rig();
    test_run(&mut r, false, None, "water the plants");
    let (retry, spoken, steps) = wait_report(&r, 1);
    assert!(!retry);
    assert!(!spoken, "a typed test says so");
    let ids: Vec<_> = steps.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["ai", "run"]);
    assert!(
        steps
            .iter()
            .all(|s| s["ok"] == true && s["error"].is_null()),
        "{steps:?}"
    );
    // Typed text skips speech-to-text and cleanup: the AI gets it as is.
    assert_eq!(r.core.interprets(), ["water the plants"]);
    assert_eq!(steps[0]["input"], "water the plants");
    assert_eq!(steps[0]["output"], r#"{"title":"Water the plants"}"#);
    let body: serde_json::Value =
        serde_json::from_str(steps[1]["input"].as_str().unwrap()).unwrap();
    assert_eq!(body["text"], "water the plants");
    assert_eq!(body["fields"]["title"], "Water the plants");
    assert_eq!(
        steps[1]["output"], "Added\nid 7",
        "the script's whole output"
    );
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(spawned.lock().unwrap().len(), 1);
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(history_latest(&r).is_none(), "a test is not a dictation");
}

#[test]
fn a_dry_run_stops_before_the_sinks() {
    let (mut r, sent, spawned) = test_tab_rig();
    test_run(&mut r, true, None, "water the plants");
    let (_, steps) = wait_steps(&r, 1);
    assert_eq!(steps.len(), 2);
    assert_eq!(
        steps[0]["output"], r#"{"title":"Water the plants"}"#,
        "the AI step runs"
    );
    for s in &steps[1..] {
        assert_eq!(s["output"], crate::action_run::DRY_RUN);
        assert!(
            s["input"].as_str().unwrap().contains("Water the plants"),
            "{s:?}"
        );
    }
    assert!(sent.lock().unwrap().is_empty(), "no POST");
    assert!(spawned.lock().unwrap().is_empty(), "no spawn");
    // A retried sink in a dry run is not sent either.
    test_run(&mut r, true, Some("run"), r#"{"text":"x"}"#);
    let (retry, steps) = wait_steps(&r, 2);
    assert!(retry);
    assert_eq!(steps[0]["output"], crate::action_run::DRY_RUN);
    assert!(sent.lock().unwrap().is_empty() && spawned.lock().unwrap().is_empty());
}

#[test]
fn a_meeting_plugins_test_uses_the_made_up_meeting() {
    let (mut r, sent, _) = test_tab_rig();
    let mut a = r.c.prefs.read().unwrap().voice_actions.items[0].clone();
    a.id = "va_t".into();
    a.trigger = murmur_core::actions::Trigger::MeetingEnd;
    test_draft(&mut r, a, true, None, "");
    let (_, steps) = wait_steps(&r, 1);
    assert!(steps.iter().all(|s| s["ok"] == true), "{steps:?}");
    let m = crate::meetings::plugins::sample();
    let last = steps.last().unwrap()["input"].as_str().unwrap();
    let body: serde_json::Value = serde_json::from_str(last).unwrap();
    assert_eq!(body["text"], m.summary.unwrap().text);
    assert_eq!(body["fields"]["meeting.title"], m.title.unwrap());
    assert!(sent.lock().unwrap().is_empty());
}

/// `steps` (JSON) as plugin `va_t`, with the AI answering a title.
fn popup_rig(steps: &str, entry: &str) -> Rig {
    let mut prefs = Prefs::default();
    prefs.voice_actions.items = vec![serde_json::from_str(&format!(
        r#"{{"id":"va_t","name":"Show","enabled":true,
            "trigger":{{"kind":"hold","chord":"Ctrl+Alt+V"}},"entry":["{entry}"],
            "steps":{steps}}}"#
    ))
    .unwrap()];
    let (r, _) = action_rig(prefs, Ok(200));
    r.core
        .set_interpret_reply(Ok(r#"{"title":"Water the plants","due":null}"#));
    r
}

/// What the pop-up output showed: the old window (D135, shelved) and
/// the answer bubble (D139).
fn popups(r: &Rig) -> (Vec<String>, Vec<String>) {
    let log = r.fake.log();
    let window = log
        .iter()
        .filter_map(|l| l.strip_prefix("popup ").map(Into::into))
        .collect();
    let bubble = log
        .iter()
        .filter(|l| l.starts_with("overlay Answer"))
        .cloned()
        .collect();
    (window, bubble)
}

fn answer_line(text: &str) -> String {
    format!(
        "overlay {:?}",
        OverlayState::Answer {
            message: text.into()
        }
    )
}

#[test]
fn a_popup_output_shows_the_fields_in_the_answer_bubble_and_a_dry_run_shows_nothing() {
    // POPUP_WINDOW_ENABLED is off (D139): the bubble, never the window.
    let mut r = popup_rig(
        r#"[{"id":"ai","kind":"interpret","prompt":"A task.",
             "fields":[{"name":"title"},{"name":"due"}],"next":["show"]},
            {"id":"show","kind":"popup"}]"#,
        "ai",
    );
    test_run(&mut r, true, None, "water the plants");
    let (_, steps) = wait_steps(&r, 1);
    assert_eq!(steps[1]["output"], "title: Water the plants\ndue: ");
    // ShowAnswer would be sent before the steps report.
    assert!(r.rx.try_recv().is_err(), "a dry run shows nothing");
    assert_eq!(popups(&r), (vec![], vec![]));
    test_run(&mut r, false, None, "water the plants");
    let (_, steps) = wait_steps(&r, 2);
    assert_eq!(steps[1]["ok"], true);
    assert_eq!(steps[1]["output"], "title: Water the plants\ndue: ");
    r.pump(); // ShowAnswer
    let want = answer_line("title: Water the plants\ndue: ");
    assert_eq!(popups(&r), (vec![], vec![want]), "the bubble, no window");
    assert!(matches!(r.c.machine().phase(), Phase::Answer { .. }));
    assert!(!r.fake.log().iter().any(|l| l.starts_with("paste")));
}

#[test]
fn a_held_popup_plugin_shows_the_text_in_the_answer_bubble_and_esc_closes_it() {
    let mut r = popup_rig(r#"[{"id":"show","kind":"popup"}]"#, "show");
    dictate_to_webhook(&mut r);
    let log = r.fake.log();
    let (window, bubble) = popups(&r);
    assert!(window.is_empty(), "{log:?}");
    let [line] = &bubble[..] else {
        panic!("{log:?}")
    };
    assert!(line.starts_with("overlay Answer"), "{line}");
    // Not the "Shown in a card" notice: the bubble is the outcome.
    assert!(
        !log.iter().any(|l| l.contains(crate::voice_actions::SHOWN)),
        "{log:?}"
    );
    assert!(matches!(r.c.machine().phase(), Phase::Answer { .. }));
    r.at(5000, Input::Hotkey(HotkeyAction::Cancel));
    assert!(matches!(r.c.machine().phase(), Phase::Idle));
    assert!(history_latest(&r).is_some(), "History keeps the text");
}

#[test]
fn a_popup_output_without_an_ai_step_shows_the_text() {
    let mut r = popup_rig(r#"[{"id":"show","kind":"popup"}]"#, "show");
    test_run(&mut r, false, None, "water the plants");
    wait_steps(&r, 1);
    r.pump();
    assert_eq!(popups(&r).1, [answer_line("water the plants")]);
}

#[test]
fn retry_runs_one_step_on_its_input() {
    let (mut r, sent, spawned) = test_tab_rig();
    test_run(&mut r, false, Some("run"), r#"{"text":"again"}"#);
    let (retry, steps) = wait_steps(&r, 1);
    assert!(retry);
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0]["id"], "run");
    assert_eq!(spawned.lock().unwrap().as_slice(), [r#"{"text":"again"}"#]);
    assert!(sent.lock().unwrap().is_empty(), "only that step");
    test_run(&mut r, false, Some("ai"), "call the vet");
    let (_, steps) = wait_steps(&r, 2);
    assert_eq!(steps[0]["id"], "ai");
    assert_eq!(r.core.interprets(), ["call the vet"]);
    test_run(&mut r, false, Some("nope"), "x");
    let (_, steps) = wait_steps(&r, 3);
    assert_eq!(steps[0]["error"], crate::action_run::STEP_GONE);
}

#[test]
fn a_second_test_is_refused_while_one_runs_and_esc_stops_it() {
    let (mut r, sent, spawned) = test_tab_rig();
    r.core.set_interpret_delay(Duration::from_millis(300));
    test_run(&mut r, false, None, "water the plants");
    test_run(&mut r, false, Some("run"), r#"{"text":"x"}"#);
    let (_, steps) = wait_steps(&r, 1);
    assert_eq!(steps[0]["error"], TEST_RUNNING);
    r.at(10, Input::Hotkey(HotkeyAction::Cancel));
    let (_, steps) = wait_steps(&r, 2);
    assert_eq!(steps.len(), 1, "no sink after Esc: {steps:?}");
    assert_eq!(steps[0]["output"], crate::action_run::NOT_RUN);
    assert!(sent.lock().unwrap().is_empty() && spawned.lock().unwrap().is_empty());
    // Done: the next test runs.
    r.core.set_interpret_delay(Duration::ZERO);
    test_run(&mut r, true, None, "water the plants");
    let (_, steps) = wait_steps(&r, 3);
    assert_eq!(steps.len(), 2);
}

#[test]
fn a_test_is_refused_while_dictating() {
    let (mut r, sent, _) = test_tab_rig();
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    test_run(&mut r, false, None, "water the plants");
    let (_, steps) = wait_steps(&r, 1);
    assert_eq!(steps[0]["error"], TEST_BUSY);
    assert!(r.core.interprets().is_empty() && sent.lock().unwrap().is_empty());
}

#[test]
fn a_test_runs_the_unsaved_draft_not_the_saved_plugin() {
    // D139: the editor's draft, off and without a shortcut, with no AI
    // step and another script than the saved one.
    let (mut r, sent, spawned) = test_tab_rig();
    let draft = serde_json::from_str(
        r#"{"id":"va_t","name":"Task draft","enabled":false,
            "trigger":{"kind":"hold","chord":""},"entry":["run2"],
            "steps":[{"id":"run2","kind":"script","path":"other.py"}]}"#,
    )
    .map(absolute_scripts)
    .unwrap();
    test_draft(&mut r, draft, false, None, "water the plants");
    let (_, steps) = wait_steps(&r, 1);
    let ids: Vec<_> = steps.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["run2"]);
    assert!(
        r.core.interprets().is_empty(),
        "the saved AI step is not run"
    );
    assert_eq!(spawned.lock().unwrap().len(), 1);
    assert!(sent.lock().unwrap().is_empty());
    // A draft core refuses is not run.
    let broken = serde_json::from_str(
        r#"{"id":"va_t","name":"Two","enabled":false,
            "trigger":{"kind":"hold","chord":""},"entry":["a","b"],
            "steps":[{"id":"a","kind":"paste"},{"id":"b","kind":"popup"}]}"#,
    )
    .unwrap();
    test_draft(&mut r, broken, false, None, "water the plants");
    let (_, steps) = wait_steps(&r, 2);
    assert_eq!(steps.len(), 1);
    assert!(
        steps[0]["error"].as_str().unwrap().contains("one place"),
        "{steps:?}"
    );
    assert_eq!(spawned.lock().unwrap().len(), 1);
}

/// A draft with `step` (JSON) as its one output; the report's error.
fn refused_draft(step: &str) -> String {
    let (mut r, sent, spawned) = test_tab_rig();
    let draft = serde_json::from_str(&format!(
        r#"{{"id":"va_t","name":"Draft","enabled":true,
            "trigger":{{"kind":"hold","chord":""}},"entry":["out"],
            "steps":[{step}]}}"#
    ))
    .unwrap();
    test_draft(&mut r, draft, false, None, "water the plants");
    let (_, steps) = wait_steps(&r, 1);
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert!(sent.lock().unwrap().is_empty() && spawned.lock().unwrap().is_empty());
    steps[0]["error"].as_str().expect("refused").to_string()
}

#[test]
fn a_test_refuses_a_draft_with_a_relative_script_path() {
    let e = refused_draft(r#"{"id":"out","kind":"script","path":"add.py"}"#);
    assert!(e.contains("full path"), "{e}");
}

#[test]
fn a_test_runs_a_selected_text_plugin_on_the_sample() {
    // D189: the sample stands in for the selection; a test never pastes.
    let (mut r, sent, spawned) = test_tab_rig();
    let mut draft: murmur_core::actions::Action = serde_json::from_str(
        r#"{"id":"va_t","name":"Draft","enabled":true,"trigger":{"kind":"hold","chord":""},
            "entry":["out"],"steps":[{"id":"out","kind":"paste"}]}"#,
    )
    .unwrap();
    draft.runs_on = murmur_core::actions::RUNS_ON_SELECTION.into();
    test_draft(&mut r, draft, false, None, "sample text");
    let (_, steps) = wait_steps(&r, 1);
    assert_eq!(steps[0]["id"], "out", "{steps:?}");
    assert_eq!(steps[0]["error"], serde_json::Value::Null, "{steps:?}");
    assert!(sent.lock().unwrap().is_empty() && spawned.lock().unwrap().is_empty());
    assert!(!r.fake.log().iter().any(|l| l.starts_with("paste")));
}

#[test]
fn an_older_selected_text_plugin_held_runs_on_what_is_said() {
    // D190: runs_on no longer matters; nothing selected = a dictation.
    let (mut r, sent) = action_rig(two_actions(), Ok(200));
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.fake.feed_audio(&[1000; 16_000]);
    r.c.prefs.write().unwrap().voice_actions.items[0].runs_on =
        murmur_core::actions::RUNS_ON_SELECTION.into();
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(0)));
    r.drain();
    assert_eq!(sent.lock().unwrap().len(), 1);
    assert!(!r.fake.log().iter().any(|l| l.contains(ACTION_GONE)));
}

#[test]
fn a_test_refuses_a_draft_with_a_bad_url() {
    let e = refused_draft(r#"{"id":"out","kind":"webhook","url":"ftp://hooks.example.com"}"#);
    // The save's check: the URL's own, or this build has no webhooks.
    assert!(e.starts_with("plugin \"Draft\": "), "{e}");
}

#[test]
fn holding_the_actions_keys_reports_its_steps_to_the_test_tab() {
    let (mut r, _, _) = test_tab_rig();
    dictate_to_webhook(&mut r);
    let (retry, spoken, steps) = wait_report(&r, 1);
    assert!(!retry);
    assert!(spoken, "a held shortcut's run says it was spoken");
    let ids: Vec<_> = steps.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["ai", "run"]);
    assert_eq!(steps[0]["input"], "[stub: 1.0 s of audio]");
    assert_eq!(steps[1]["output"], "Added\nid 7");
}

#[test]
fn an_ai_steps_fields_reach_the_webhook() {
    let (mut r, sent) = ai_rig();
    r.core
        .set_interpret_reply(Ok("```json\n{\"title\": \"Buy milk\"}\n```"));
    dictate_to_webhook(&mut r);
    assert_eq!(r.core.interprets(), ["[stub: 1.0 s of audio]"]);
    let sent = sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    let v: serde_json::Value = serde_json::from_str(&sent[0].1).unwrap();
    assert_eq!(
        v["fields"],
        serde_json::json!({"title": "Buy milk", "due": null})
    );
    assert_eq!(v["text"], "[stub: 1.0 s of audio]");
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
}

#[test]
fn a_failed_ai_step_runs_no_sink_says_why_and_keeps_the_text() {
    use murmur_core::actions::InterpretError;
    use murmur_core::command::CommandError;
    for reply in [
        Ok("Sorry, I can't help with that."),
        Err(InterpretError::Command(CommandError::NoLlm)),
        Err(InterpretError::Command(CommandError::Timeout { secs: 8 })),
    ] {
        let (mut r, sent) = ai_rig();
        r.core.set_interpret_reply(reply.clone());
        dictate_to_webhook(&mut r);
        assert!(sent.lock().unwrap().is_empty(), "{reply:?}");
        let log = r.fake.log();
        assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
        assert!(
            log.iter()
                .any(|l| l.contains("Error") && l.contains("AI couldn't read fields: ")),
            "{log:?}"
        );
        assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
        let e = history_latest(&r).expect("the text stays in History");
        assert_eq!(e.raw, "[stub: 1.0 s of audio]");
        assert_eq!(e.pasted, None);
    }
}

#[test]
fn esc_while_the_ai_reads_stops_at_once_and_keeps_the_text() {
    let (mut r, sent) = ai_rig();
    r.core.set_interpret_reply(Ok(r#"{"title":"Buy milk"}"#));
    r.core.set_interpret_delay(Duration::from_secs(5));
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(0)));
    r.pump(); // Committed -> RunAction: the AI step is out
    let start = std::time::Instant::now();
    while r.core.interprets().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2), "never asked");
        std::thread::yield_now();
    }
    r.at(1100, Input::Hotkey(HotkeyAction::Cancel));
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    let start = std::time::Instant::now();
    r.pump(); // ActionFinished, well before the AI answers
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    assert!(sent.lock().unwrap().is_empty(), "nothing sent");
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(!log.iter().any(|l| l.contains("Error")), "{log:?}");
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    let e = history_latest(&r).expect("the text stays in History");
    assert_eq!(e.raw, "[stub: 1.0 s of audio]");
    assert_eq!(e.pasted, None);
}

#[test]
fn esc_while_the_post_is_out_reports_what_really_happened() {
    let (mut r, _) = webhook_rig(Ok(200));
    // The sender blocks until the test lets it answer.
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let posts: Sent = Arc::default();
    let log = posts.clone();
    r.c = r.c.with_webhook_sender(Arc::new(
        move |url: &str, body: &str, _: Option<(&str, &str)>| {
            log.lock().unwrap().push((url.into(), body.into()));
            wait.lock().unwrap().recv().unwrap();
            Ok(200)
        },
    ));
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(0)));
    r.pump(); // Committed -> RunAction: the POST is out
    let start = std::time::Instant::now();
    while posts.lock().unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2), "never sent");
        std::thread::yield_now();
    }
    r.at(1100, Input::Hotkey(HotkeyAction::Cancel));
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    go.send(()).unwrap();
    r.pump(); // ActionFinished(Done), after the Esc
    let log = r.fake.log();
    assert!(
        log.iter().any(|l| l.contains(crate::webhook::ALREADY_SENT)),
        "{log:?}"
    );
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    // It was sent, so History keeps it like any sent dictation.
    let e = history_latest(&r).expect("sent, so kept in History");
    assert_eq!(e.raw, "[stub: 1.0 s of audio]");
    assert_eq!(e.pasted, None);
}

#[test]
fn a_webhook_dropped_before_it_went_out_leaves_no_history() {
    let (mut r, sent) = webhook_rig(Ok(200));
    r.at(0, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::ActionUp(0)));
    // Esc lands before the Commit is handled: nothing goes out.
    r.at(1001, Input::Hotkey(HotkeyAction::Cancel));
    r.pump(); // the stale Committed
    assert!(sent.lock().unwrap().is_empty());
    assert!(history_latest(&r).is_none());
}

// ---- D90: translation ----

fn translate_rig(prefs: Prefs) -> Rig {
    let fake = Fake {
        layouts: vec!["he".into(), "en".into()],
        ..Fake::default()
    };
    let mut r = rig(fake, prefs);
    r.c =
        r.c.with_history(Arc::new(Mutex::new(History::open_in_memory().unwrap())));
    r
}

fn dictate_translated(r: &mut Rig) {
    r.at(0, Input::Hotkey(HotkeyAction::TranslateDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::TranslateUp));
    r.pump(); // Committed -> Translate
    r.pump(); // TranslateFinished -> Paste
    r.pump(); // PasteFinished
}

#[test]
fn translate_pastes_the_translation_into_the_other_keyboard_language() {
    let mut r = translate_rig(Prefs::default());
    r.core.set_translate_reply(Ok(("translated words", false)));
    dictate_translated(&mut r);
    assert!(r.core.last_config().unwrap().raw_mode, "one LLM call");
    let req = &r.core.translations()[0];
    assert_eq!(req.text, "[stub: 1.0 s of audio]");
    assert_eq!(
        (req.target.as_deref(), req.installed.as_slice()),
        (None, ["he".to_string(), "en".to_string()].as_slice()),
        "automatic: the core picks the other installed language"
    );
    let log = r.fake.log();
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste translated words"]);
    assert!(
        log.contains(&"overlay ActiveCommand".to_string()),
        "{log:?}"
    );
    let e = history_latest(&r).unwrap();
    assert!(!e.command);
    assert_eq!(e.transform.as_deref(), Some("Translate to Hebrew"));
    assert_eq!(e.original.as_deref(), Some("[stub: 1.0 s of audio]"));
    assert_eq!(e.pasted.as_deref(), Some("translated words"));
}

#[test]
fn translate_uses_the_chosen_target_language() {
    let mut r = translate_rig(Prefs {
        translate_to: "fr".into(),
        ..Prefs::default()
    });
    r.core.set_translate_reply(Ok(("des mots", false)));
    dictate_translated(&mut r);
    assert_eq!(r.core.translations()[0].target.as_deref(), Some("fr"));
    let e = history_latest(&r).unwrap();
    assert_eq!(e.transform.as_deref(), Some("Translate to French"));
    assert!(!r.fake.log().iter().any(|l| l.starts_with("badge")));
}

#[test]
fn an_on_device_translation_shows_the_l_badge_and_says_so() {
    let mut r = translate_rig(Prefs::default());
    r.core.set_translate_reply(Ok(("translated words", true)));
    dictate_translated(&mut r);
    let log = r.fake.log();
    assert!(
        log.contains(&format!("badge L {TRANSLATED_ON_DEVICE}")),
        "{log:?}"
    );
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste translated words"], "still pasted");
}

#[test]
fn a_failed_translation_pastes_the_dictation_with_a_notice() {
    let mut r = translate_rig(Prefs::default());
    dictate_translated(&mut r); // the stub has no LLM
    let log = r.fake.log();
    let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
    assert_eq!(pastes, ["paste [stub: 1.0 s of audio]"]);
    let notice = log
        .iter()
        .position(|l| l.contains(murmur_core::translate::NO_LLM_NOTICE));
    let paste = log.iter().position(|l| l.starts_with("paste"));
    assert!(notice > paste, "{log:?}");
    let e = history_latest(&r).unwrap();
    assert_eq!(e.transform, None);
}

#[test]
fn the_notice_says_why_a_translation_failed() {
    use murmur_core::translate::TranslateError;
    for (err, want) in [
        (
            TranslateError::NotTranslated {
                target: "he".into(),
            },
            "Couldn't translate to Hebrew. Typed as said.",
        ),
        (
            TranslateError::Timeout { secs: 25 },
            "Translation timed out. Typed as said.",
        ),
        (
            TranslateError::Backend("connect_failed".into()),
            "Not translated. Typed as said.",
        ),
        (
            TranslateError::Backend(crate::router_adapter::LLM_LOADING_MSG.into()),
            "AI still loading. Typed as said.",
        ),
    ] {
        let mut r = translate_rig(Prefs::default());
        r.core.set_translate_reply(Err(err));
        dictate_translated(&mut r);
        let log = r.fake.log();
        let pastes: Vec<_> = log.iter().filter(|l| l.starts_with("paste")).collect();
        assert_eq!(pastes, ["paste [stub: 1.0 s of audio]"], "typed as said");
        assert!(log.iter().any(|l| l.contains(want)), "{want}: {log:?}");
    }
}

#[test]
fn command_mode_reads_the_selection_again_before_replacing_it() {
    let mut r = command_rig(Ok(Some("cant come tmrw".into())), |r| {
        r.core
            .set_command_reply(Ok("I can't come tomorrow.".into()))
    });
    r.pump(); // CommandFinished -> Paste
    r.pump();
    let log = r.fake.log();
    let reads = log.iter().filter(|l| *l == "capture selection").count();
    assert_eq!(reads, 2, "once for the command, once before the paste");
    assert!(log.contains(&"paste I can't come tomorrow.".to_string()));
}

#[test]
fn command_mode_pastes_nothing_when_the_selection_changed() {
    for now in [
        Ok(Some("another sentence".to_string())),
        Ok(None),
        Err("no access".to_string()),
    ] {
        let mut r = command_rig(Ok(Some("cant come tmrw".into())), |r| {
            *r.fake.reselection.lock().unwrap() = Some(now.clone());
            r.core
                .set_command_reply(Ok("I can't come tomorrow.".into()))
        });
        r.pump(); // CommandFinished(Err)
        let log = r.fake.log();
        assert!(
            !log.iter().any(|l| l.starts_with("paste")),
            "{now:?} {log:?}"
        );
        assert!(
            log.iter().any(|l| l.contains(SELECTION_CHANGED)),
            "{now:?} {log:?}"
        );
        assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
    }
}

#[test]
fn a_question_about_the_selection_shows_the_answer_card_and_pastes_nothing() {
    let mut r = command_rig(Ok(Some("cant come tmrw".into())), |r| {
        r.core
            .set_command_answer("It says they cannot come tomorrow.")
    });
    r.pump(); // CommandAnswered
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(
        log.contains(
            &"overlay Answer { message: \"It says they cannot come tomorrow.\" }".to_string()
        ),
        "{log:?}"
    );
    let reads = log.iter().filter(|l| *l == "capture selection").count();
    assert_eq!(reads, 1, "nothing is replaced, so nothing is re-read");
    assert!(matches!(r.c.machine().phase(), Phase::Answer { .. }));
    assert!(!log.contains(&"play Error".to_string()));
    let e = history_latest(&r).expect("history row of the answer");
    assert!(e.command);
    assert_eq!(e.raw, "[stub: 1.0 s of audio]", "the instruction");
    assert_eq!(e.original.as_deref(), Some("cant come tmrw"));
    assert_eq!(
        e.formatted.as_deref(),
        Some("It says they cannot come tomorrow.")
    );
    assert_eq!(e.pasted, None, "nothing was written");
    assert_eq!(
        *r.c.shared.last_text.lock().unwrap(),
        None,
        "an answer is not pasted again"
    );
    // Esc closes the card.
    r.at(2000, Input::Hotkey(HotkeyAction::Cancel));
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    assert_eq!(
        r.fake.log().last().map(String::as_str),
        Some("overlay Resting")
    );
}

const READ_ME: &str = "The meeting moved to Friday.";

/// Command Mode asked to read `READ_ME` aloud; the voice is speaking.
fn speaking_rig() -> Rig {
    let mut r = command_rig(Ok(Some(READ_ME.into())), |r| r.core.set_command_speak("en"));
    r.pump(); // CommandSpeak
    assert!(matches!(r.c.machine().phase(), Phase::Speaking { .. }));
    start_audio(&mut r);
    r
}

/// The fake voice's audio begins to play (≤ 2 s for it to be handed one).
fn start_audio(r: &mut Rig) {
    let end = std::time::Instant::now() + Duration::from_secs(2);
    let started = loop {
        if let Some(s) = r.fake.speech_started.lock().unwrap().take() {
            break s;
        }
        assert!(std::time::Instant::now() < end, "no voice");
        std::thread::sleep(Duration::from_millis(5));
    };
    started();
    r.pump(); // SpeechStarted
}

fn card(message: &str, generating: bool) -> String {
    format!("overlay Speaking {{ message: {message:?}, paused: false, notice: None, generating: {generating} }}")
}

#[test]
fn read_aloud_speaks_the_selection_and_writes_nothing() {
    let mut r = speaking_rig();
    let log = r.fake.log();
    assert!(log.contains(&format!("speak en {READ_ME}")), "{log:?}");
    // "Generating…" until the voice's audio plays (this PC's voice
    // synthesises the whole text first).
    let at = |l: String| log.iter().position(|x| *x == l);
    let (gen, play) = (at(card(READ_ME, true)), at(card(READ_ME, false)));
    assert!(gen.is_some() && gen < play, "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    let reads = log.iter().filter(|l| *l == "capture selection").count();
    assert_eq!(reads, 1, "nothing is replaced, so nothing is re-read");
    let e = history_latest(&r).expect("history row of the reading");
    assert!(e.command && e.spoken && !e.answered);
    assert_eq!(e.lang.as_deref(), Some("en"), "the language read");
    assert_eq!(e.original.as_deref(), Some(READ_ME));
    assert_eq!(e.formatted.as_deref(), Some(READ_ME), "what was read");
    assert_eq!(e.pasted, None, "nothing was written");
    assert_eq!(*r.c.shared.last_text.lock().unwrap(), None);
    // The voice ends on its own: back to rest.
    let done = r.fake.speech_done.lock().unwrap().take().unwrap();
    done(Ok(()));
    r.pump(); // SpeechFinished
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    assert_eq!(
        r.fake.log().last().map(String::as_str),
        Some("overlay Resting")
    );
    assert!(!r.fake.log().iter().any(|l| l.starts_with("paste")));
}

#[test]
fn read_aloud_off_reads_nothing_and_says_so() {
    let mut r = command_rig(Ok(Some(READ_ME.into())), |r| {
        r.core.set_command_speak("en");
        r.c.prefs.write().unwrap().developer.functions.0.insert(
            murmur_core::engines::Function::ReadAloud,
            murmur_core::engines::Engine::Off,
        );
    });
    r.pump(); // CommandSpeak
    ends_with(
        &mut r,
        "Read aloud has no engine chosen. Pick one in Settings › Functions.",
    );
    assert!(r.core.speech_texts().is_empty() && r.core.server_speech_calls().is_empty());
}

#[test]
fn read_aloud_uses_the_saved_speed_and_voice() {
    let mut r = command_rig(Ok(Some(READ_ME.into())), |r| {
        r.core.set_command_speak("en");
        let mut p = r.c.prefs.write().unwrap();
        p.read_aloud_speed = 2.0;
        p.read_aloud_voice = "voice-de-DE".into();
    });
    r.pump(); // CommandSpeak
    let log = r.fake.log();
    assert!(
        log.contains(&"voice \"voice-de-DE\" rate 2".to_string()),
        "{log:?}"
    );
}

/// Read aloud with the own AI server's voice set: its reply (after
/// `after`) is what the fake core answers.
fn own_voice_rig(reply: Result<Vec<u8>, String>, after: Duration) -> Rig {
    let mut r = command_rig(Ok(Some(READ_ME.into())), |r| {
        r.core.set_command_speak("en");
        r.core.set_speech_reply(reply, after);
        r.c.prefs.write().unwrap().read_aloud_server_model = "tts-1".into();
    });
    r.pump(); // CommandSpeak
    r
}

/// Wait (≤ `within`) until the fake logged `line`.
fn logged_within(r: &Rig, line: &str, within: Duration) -> bool {
    let end = std::time::Instant::now() + within;
    while std::time::Instant::now() < end {
        if r.fake.log().iter().any(|l| l == line) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn the_own_server_voice_plays_its_audio() {
    let r = own_voice_rig(Ok(b"synthetic-mp3".to_vec()), Duration::ZERO);
    assert!(logged_within(
        &r,
        "play audio synthetic-mp3",
        Duration::from_secs(2)
    ));
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("speak ")), "{log:?}");
}

/// D173: the reading ends with `msg` (an error pill); this PC's voice
/// never takes over.
fn ends_with(r: &mut Rig, msg: &str) {
    let line = format!("overlay Error {{ message: {msg:?} }}");
    for _ in 0..3 {
        if r.fake.log().contains(&line) {
            break;
        }
        r.pump();
    }
    let log = r.fake.log();
    assert!(log.contains(&line), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("speak ")), "{log:?}");
}

#[test]
fn the_own_server_failing_ends_the_reading_naming_it() {
    let mut r = own_voice_rig(Err("cannot reach the server".into()), Duration::ZERO);
    ends_with(
        &mut r,
        "Read aloud is set to the AI server, which failed (cannot reach the server).",
    );
    assert!(!r.fake.log().iter().any(|l| l.starts_with("play audio")));
}

#[test]
fn audio_that_cannot_play_ends_the_reading_naming_the_engine() {
    let mut r = own_voice_rig(Ok(b"not-mp3".to_vec()), Duration::ZERO);
    assert!(logged_within(
        &r,
        "play audio not-mp3",
        Duration::from_secs(2)
    ));
    std::thread::sleep(Duration::from_millis(20)); // the worker lets go
    let done = r.fake.speech_done.lock().unwrap().take().unwrap();
    done(Err("Couldn't read aloud".into()));
    ends_with(
        &mut r,
        "Read aloud is set to the AI server, which sent audio that won't play (Couldn't read aloud).",
    );
}

const SENTENCES: &str = "The first synthetic line. Is this the second? Yes, the third!";

/// Wait (≤ 2 s) for the fake player's done, then hand it `r`.
fn end_audio(r: &Rig, result: Result<(), String>) {
    let end = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(done) = r.fake.speech_done.lock().unwrap().take() {
            return done(result);
        }
        assert!(std::time::Instant::now() < end, "nothing played");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Read `SENTENCES` with the own server answering `replies` in turn.
fn chunked_rig(replies: Vec<Result<Vec<u8>, String>>) -> Rig {
    let mut r = command_rig(Ok(Some(SENTENCES.into())), |r| {
        r.core.set_command_speak("en");
        r.core.queue_speech_replies(replies);
        r.c.prefs.write().unwrap().read_aloud_server_model = "tts-1".into();
    });
    r.pump(); // CommandSpeak
    r
}

#[test]
fn the_own_server_reads_sentence_by_sentence_one_ahead_in_order() {
    let replies = ["one", "two", "three"].map(|a| Ok(a.as_bytes().to_vec()));
    let mut r = chunked_rig(replies.to_vec());
    assert!(logged_within(&r, "play audio one", Duration::from_secs(2)));
    assert!(r.fake.log().contains(&card(SENTENCES, true)));
    start_audio(&mut r);
    assert_eq!(r.fake.log().last(), Some(&card(SENTENCES, false)));
    // The second chunk is asked for while the first plays, not the third.
    let end = std::time::Instant::now() + Duration::from_secs(2);
    while r.core.speech_texts().len() < 2 && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        r.core.speech_texts(),
        ["The first synthetic line.", "Is this the second?"]
    );
    end_audio(&r, Ok(()));
    assert!(logged_within(&r, "play audio two", Duration::from_secs(2)));
    end_audio(&r, Ok(()));
    assert!(logged_within(
        &r,
        "play audio three",
        Duration::from_secs(2)
    ));
    assert_eq!(r.core.speech_texts().len(), 3);
    end_audio(&r, Ok(()));
    r.pump(); // SpeechFinished
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    let plays: Vec<_> = r
        .fake
        .log()
        .into_iter()
        .filter(|l| l.starts_with("play audio") || l.starts_with("speak "))
        .collect();
    assert_eq!(
        plays,
        ["play audio one", "play audio two", "play audio three"]
    );
}

#[test]
fn a_later_chunk_failing_ends_the_reading_naming_the_engine() {
    let replies = vec![Ok(b"one".to_vec()), Err("the server timed out".into())];
    let mut r = chunked_rig(replies);
    assert!(logged_within(&r, "play audio one", Duration::from_secs(2)));
    end_audio(&r, Ok(()));
    ends_with(
        &mut r,
        "Read aloud is set to the AI server, which failed (the server timed out).",
    );
    assert_eq!(
        r.core.speech_texts().len(),
        2,
        "nothing asked after the failure"
    );
}

#[test]
fn a_later_chunk_that_will_not_play_ends_the_reading() {
    let replies = ["one", "two", "three"].map(|a| Ok(a.as_bytes().to_vec()));
    let mut r = chunked_rig(replies.to_vec());
    assert!(logged_within(&r, "play audio one", Duration::from_secs(2)));
    end_audio(&r, Ok(()));
    assert!(logged_within(&r, "play audio two", Duration::from_secs(2)));
    end_audio(&r, Err("no audio device".into()));
    ends_with(
        &mut r,
        "Read aloud is set to the AI server, which sent audio that won't play (no audio device).",
    );
    assert!(!r.fake.log().iter().any(|l| l == "play audio three"));
}

#[test]
fn stop_while_a_chunk_plays_asks_for_nothing_more() {
    let replies = ["one", "two", "three"].map(|a| Ok(a.as_bytes().to_vec()));
    let mut r = chunked_rig(replies.to_vec());
    assert!(logged_within(&r, "play audio one", Duration::from_secs(2)));
    r.at(2000, Input::Hotkey(HotkeyAction::Cancel));
    std::thread::sleep(Duration::from_millis(300));
    assert!(r.core.speech_texts().len() <= 2);
    assert!(!r.fake.log().iter().any(|l| l == "play audio two"));
}

/// D137: read `SENTENCES` with murmur-server offering F1 and M1, the
/// Voice setting `voice`, and its answers `replies` in turn.
fn server_voice_rig(voice: &str, replies: Vec<Result<Vec<u8>, String>>) -> Rig {
    let mut r = command_rig(Ok(Some(SENTENCES.into())), |r| {
        r.core.set_command_speak("en");
        r.core.set_server_voices(&["F1", "M1"], &["en", "de"]);
        r.core.queue_speech_replies(replies);
        r.c.prefs.write().unwrap().read_aloud_voice = voice.into();
    });
    r.pump(); // CommandSpeak
    r
}

#[test]
fn a_server_voice_plays_the_first_sentence_while_the_next_is_made() {
    let replies = ["one", "two", "three"].map(|a| Ok(a.as_bytes().to_vec()));
    let r = server_voice_rig("server:M1", replies.to_vec());
    assert!(logged_within(&r, "play audio one", Duration::from_secs(2)));
    let end = std::time::Instant::now() + Duration::from_secs(2);
    while r.core.speech_texts().len() < 2 && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        r.core.speech_texts(),
        ["The first synthetic line.", "Is this the second?"]
    );
    assert_eq!(r.core.server_speech_calls(), ["M1 en", "M1 en"]);
    assert!(!r.fake.log().iter().any(|l| l.starts_with("speak ")));
}

#[test]
fn the_server_voice_failing_ends_the_reading_naming_it() {
    let mut r = server_voice_rig("", vec![Err("HTTP 503".into())]);
    ends_with(
        &mut r,
        "Read aloud is set to the Murmur server, which failed (HTTP 503).",
    );
    assert_eq!(
        r.core.server_speech_calls(),
        ["F1 en"],
        "automatic = its default"
    );
    assert!(!r.fake.log().iter().any(|l| l.starts_with("play audio")));
}

#[test]
fn a_language_the_server_voice_lacks_is_read_here_without_asking() {
    let mut r = command_rig(Ok(Some(READ_ME.into())), |r| {
        r.core.set_command_speak("he");
        r.core.set_server_voices(&["F1"], &["en"]);
    });
    r.pump(); // CommandSpeak
    let speak = format!("speak he {READ_ME}");
    assert!(logged_within(&r, &speak, Duration::from_secs(1)));
    assert!(r.core.server_speech_calls().is_empty());
}

#[test]
fn a_hebrew_sentence_in_an_english_selection_is_read_here() {
    let text = "The first synthetic line. \u{05e9}\u{05dc}\u{05d5}\u{05dd} \u{05e2}\u{05d5}\u{05dc}\u{05dd}. The last line.";
    let mut r = command_rig(Ok(Some(text.into())), |r| {
        r.core.set_command_speak("en");
        r.core.set_server_voices(&["F1"], &["en"]);
        r.core
            .queue_speech_replies(vec![Ok(b"one".to_vec()), Ok(b"three".to_vec())]);
    });
    r.pump(); // CommandSpeak
    assert!(logged_within(&r, "play audio one", Duration::from_secs(2)));
    end_audio(&r, Ok(()));
    let he = "speak he \u{05e9}\u{05dc}\u{05d5}\u{05dd} \u{05e2}\u{05d5}\u{05dc}\u{05dd}.";
    assert!(logged_within(&r, he, Duration::from_secs(2)));
    end_audio(&r, Ok(()));
    assert!(logged_within(
        &r,
        "play audio three",
        Duration::from_secs(2)
    ));
    assert_eq!(r.core.server_speech_calls(), ["F1 en", "F1 en"]);
}

#[test]
fn a_voice_of_this_pc_reads_here_even_with_a_server_voice() {
    let r = server_voice_rig("voice-en-US", Vec::new());
    let speak = format!("speak en {SENTENCES}");
    assert!(logged_within(&r, &speak, Duration::from_secs(1)));
    assert!(r.core.server_speech_calls().is_empty());
}

#[test]
fn stop_before_the_own_server_answers_plays_nothing() {
    let mut r = own_voice_rig(Ok(b"late".to_vec()), Duration::from_millis(150));
    r.at(2000, Input::Hotkey(HotkeyAction::Cancel));
    std::thread::sleep(Duration::from_millis(400));
    let log = r.fake.log();
    assert!(log.contains(&"stop speech".to_string()), "{log:?}");
    assert!(
        !log.iter()
            .any(|l| l.starts_with("play audio") || l.starts_with("speak ")),
        "{log:?}"
    );
}

#[test]
fn pause_before_the_own_server_answers_holds_its_audio() {
    let mut r = own_voice_rig(Ok(b"held".to_vec()), Duration::from_millis(150));
    r.at(2000, Input::PauseSpeech { paused: true });
    assert!(logged_within(&r, "play audio held", Duration::from_secs(2)));
    std::thread::sleep(Duration::from_millis(50));
    let log = r.fake.log();
    assert_eq!(
        log[log.len() - 2..],
        ["play audio held", "pause speech true"],
        "{log:?}"
    );
}

#[test]
fn read_aloud_without_a_voice_for_the_language_says_so_and_still_reads() {
    let mut r = command_rig(Ok(Some(READ_ME.into())), |r| r.core.set_command_speak("he"));
    r.pump(); // CommandSpeak
    let log = r.fake.log();
    assert!(log.contains(&format!("speak he {READ_ME}")), "{log:?}");
    assert!(
        log.contains(&format!(
            "overlay Speaking {{ message: {READ_ME:?}, paused: false, notice: Some(\"No Hebrew voice installed\"), generating: true }}"
        )),
        "{log:?}"
    );
}

#[test]
fn a_long_selection_is_spoken_whole_and_pause_reaches_the_voice() {
    let long = "Ein kurzer Satz zum Vorlesen. ".repeat(140)[..4000].to_string();
    let mut r = command_rig(Ok(Some(long.clone())), |r| r.core.set_command_speak("de"));
    r.pump(); // CommandSpeak
    assert!(r.fake.log().contains(&format!("speak de {long}")));
    r.at(2000, Input::PauseSpeech { paused: true });
    r.at(2100, Input::PauseSpeech { paused: false });
    let log = r.fake.log();
    let card = |paused| {
        format!("overlay Speaking {{ message: {long:?}, paused: {paused}, notice: None, generating: true }}")
    };
    assert_eq!(
        log[log.len() - 4..],
        [
            "pause speech true".to_string(),
            card(true),
            "pause speech false".to_string(),
            card(false)
        ]
    );
    assert!(matches!(r.c.machine().phase(), Phase::Speaking { .. }));
}

#[test]
fn esc_or_the_stop_button_silences_the_voice() {
    // The card's Stop button sends the same Cancel as Esc
    // (`overlay_action` cancel).
    let mut r = speaking_rig();
    r.at(2000, Input::Hotkey(HotkeyAction::Cancel));
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    let log = r.fake.log();
    assert_eq!(log[log.len() - 2..], ["stop speech", "overlay Resting"]);
}

#[test]
fn a_new_dictation_stops_the_voice_before_the_mic_opens() {
    for key in [
        HotkeyAction::PttDown,
        HotkeyAction::HandsFreeToggle,
        HotkeyAction::CommandDown,
    ] {
        let mut r = speaking_rig();
        let before = r.fake.log().len();
        r.at(2000, Input::Hotkey(key));
        r.wait_config(2); // the new session started
        let log = r.fake.log()[before..].to_vec();
        assert_eq!(
            log.first().map(String::as_str),
            Some("stop speech"),
            "{key:?} {log:?}"
        );
        assert!(
            log.contains(&"capture start".to_string()),
            "{key:?} {log:?}"
        );
    }
}

#[test]
fn a_voice_action_shortcut_stops_the_voice_before_the_mic_opens() {
    let mut r = speaking_rig();
    let before = r.fake.log().len();
    r.at(2000, Input::Hotkey(HotkeyAction::ActionDown(0)));
    r.wait_config(2); // the action's recording started
    let log = r.fake.log()[before..].to_vec();
    assert_eq!(
        log.first().map(String::as_str),
        Some("stop speech"),
        "{log:?}"
    );
    assert!(log.contains(&"capture start".to_string()), "{log:?}");
}

#[test]
fn a_selection_plugin_shortcut_stops_the_voice_before_it_reads_the_selection() {
    let mut r = speaking_rig();
    r.c.prefs.write().unwrap().voice_actions = selection_prefs(r#""kind":"paste""#).voice_actions;
    let before = r.fake.log().len();
    r.tap_plugin(2000, 0);
    for _ in 0..400 {
        if r.fake.log()[before..]
            .iter()
            .any(|l| l == "capture selection")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let log = r.fake.log()[before..].to_vec();
    assert_eq!(
        log.first().map(String::as_str),
        Some("stop speech"),
        "{log:?}"
    );
    assert!(log.contains(&"capture selection".to_string()), "{log:?}");
}

#[test]
fn a_second_reading_replaces_the_first_and_its_late_end_is_ignored() {
    let mut r = speaking_rig();
    let first_done = r.fake.speech_done.lock().unwrap().take().unwrap();
    r.at(3000, Input::Hotkey(HotkeyAction::CommandDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(4000, Input::Hotkey(HotkeyAction::CommandUp));
    r.pump(); // Committed -> Effect::Command (still scripted to speak)
    r.pump(); // CommandSpeak
    let Phase::Speaking { session, .. } = *r.c.machine().phase() else {
        panic!("{:?}", r.c.machine().phase());
    };
    let log = r.fake.log();
    assert_eq!(log.iter().filter(|l| l.starts_with("speak ")).count(), 2);
    assert!(log.contains(&"stop speech".to_string()), "{log:?}");
    // The first voice's end arrives late: the second keeps speaking.
    first_done(Ok(()));
    r.pump(); // SpeechFinished of the first
    assert!(matches!(r.c.machine().phase(), Phase::Speaking { session: s, .. } if *s == session));
    let done = r.fake.speech_done.lock().unwrap().take().unwrap();
    done(Ok(()));
    r.pump();
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
}

/// An older dictation in History, then `r`'s newest row.
fn add_older_dictation(r: &Rig, text: &str) {
    let ts = history::now_ms() - 60_000;
    let e = history::Entry {
        ts,
        raw: text.into(),
        pasted: Some(text.into()),
        ..Default::default()
    };
    let h = r.c.history.as_ref().unwrap().lock().unwrap();
    h.record(&e, crate::prefs::Retention::Keep, ts).unwrap();
}

fn wait_paste(r: &Rig) -> Vec<String> {
    for _ in 0..400 {
        let pastes: Vec<String> = r
            .fake
            .log()
            .into_iter()
            .filter(|l| l.starts_with("paste"))
            .collect();
        if !pastes.is_empty() {
            return pastes;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no paste: {:?}", r.fake.log());
}

#[test]
fn paste_last_stops_the_voice_and_skips_the_reading() {
    let mut r = speaking_rig();
    add_older_dictation(&r, "Lunch at noon.");
    let before = r.fake.log().len();
    r.at(2000, Input::Hotkey(HotkeyAction::PasteLast));
    assert_eq!(r.fake.log()[before], "stop speech");
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    assert_eq!(wait_paste(&r), ["paste Lunch at noon."]);
}

#[test]
fn copy_last_stops_the_voice() {
    let mut r = speaking_rig();
    let before = r.fake.log().len();
    r.at(2000, Input::Hotkey(HotkeyAction::CopyLast));
    assert_eq!(r.fake.log()[before], "stop speech");
}

#[test]
fn paste_last_skips_an_answer() {
    let mut r = command_rig(Ok(Some("cant come tmrw".into())), |r| {
        r.core
            .set_command_answer("It says they cannot come tomorrow.")
    });
    r.pump(); // CommandAnswered
    assert!(history_latest(&r).unwrap().answered);
    add_older_dictation(&r, "Lunch at noon.");
    r.at(2000, Input::Hotkey(HotkeyAction::PasteLast));
    assert_eq!(wait_paste(&r), ["paste Lunch at noon."]);
}

#[test]
fn read_aloud_with_nothing_selected_is_a_notice() {
    let mut r = command_rig(Ok(None), |r| r.core.set_command_speak("en"));
    r.pump(); // CommandFinished(Err)
    let log = r.fake.log();
    assert!(!log
        .iter()
        .any(|l| l.starts_with("speak") || l.starts_with("paste")));
    assert!(
        log.contains(&format!(
            "overlay Notice {{ message: {:?} }}",
            crate::dictation::READ_ALOUD_NO_SELECTION
        )),
        "{log:?}"
    );
    assert!(!log.contains(&"play Error".to_string()));
}

#[test]
fn selection_unchanged_compares_the_text_read_again() {
    let same = || Ok(Some("abc".to_string()));
    assert_eq!(selection_unchanged(Some("abc"), same), Ok(()));
    for now in [Ok(Some("abd".to_string())), Ok(None), Err("x".to_string())] {
        assert_eq!(
            selection_unchanged(Some("abc"), || now.clone()),
            Err(SELECTION_CHANGED.to_string())
        );
    }
    // Generated at the cursor: nothing to compare, nothing read.
    for original in [None, Some(""), Some("  ")] {
        assert_eq!(selection_unchanged(original, || panic!("read")), Ok(()));
    }
}

#[test]
fn command_mode_without_a_selection_generates_at_the_cursor() {
    let mut r = command_rig(Ok(None), |r| {
        r.core.set_command_reply(Ok("Dear team,".into()))
    });
    r.pump();
    r.pump();
    assert_eq!(r.core.commands()[0].1, None);
    assert!(r.fake.log().contains(&"paste Dear team,".to_string()));
    assert_eq!(history_latest(&r).unwrap().original, None);
}

#[test]
fn command_mode_without_an_llm_pastes_nothing_and_errors() {
    let mut r = command_rig(Ok(Some("keep me".into())), |_| {});
    r.pump(); // CommandFinished(Err)
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(log.contains(&"play Error".to_string()));
    assert!(
        log.iter().any(|l| l.contains("Command Mode needs AI")),
        "{log:?}"
    );
    assert!(history_latest(&r).is_none(), "nothing happened");
}

#[test]
fn command_mode_selection_failure_touches_nothing() {
    let mut r = command_rig(Err("no access".into()), |r| {
        r.core.set_command_reply(Ok("never".into()))
    });
    r.pump();
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
    assert!(!r.fake.log().iter().any(|l| l.starts_with("paste")));
    assert!(
        r.core.commands().is_empty(),
        "no LLM call without a selection read"
    );
}

#[test]
fn esc_while_a_command_runs_pastes_nothing() {
    let fake = Fake::default();
    *fake.selection.lock().unwrap() = Some(Ok(Some("x".into())));
    let mut r = rig(fake, Prefs::default());
    r.core.set_command_reply(Ok("rewritten".into()));
    r.at(0, Input::Hotkey(HotkeyAction::CommandDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::CommandUp));
    r.pump(); // Committed -> the command starts
    r.at(1100, Input::Hotkey(HotkeyAction::Cancel));
    while let Ok(i) = r.rx.recv_timeout(Duration::from_millis(300)) {
        r.c.handle(i);
    }
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    assert!(!r.fake.log().iter().any(|l| l.starts_with("paste")));
}

#[test]
fn context_snapshot_reaches_core() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    for _ in 0..100 {
        if r.core.last_context().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let ctx = r.core.last_context().expect("set_context called");
    assert_eq!(ctx.app_id, "slack.exe");
}

#[test]
fn dictating_records_the_target_exe_in_recent_apps() {
    let store = Arc::new(Mutex::new(RecentAppStore::in_memory()));
    let mut r = rig(Fake::default(), Prefs::default());
    r.c = r.c.with_recent_apps(store.clone());
    // Its file is slow: the dictation still gets its context.
    let saving = store.lock().unwrap();
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    for _ in 0..200 {
        if r.core.last_context().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(r.core.last_context().is_some());
    drop(saving);
    for _ in 0..200 {
        if !store.lock().unwrap().data.apps.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(store.lock().unwrap().data.apps, ["slack.exe"]);
}

#[test]
fn scratchpad_hotkey_opens_the_window_without_touching_dictation() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::Scratchpad));
    assert_eq!(r.fake.log(), ["open scratchpad"]);
    assert!(matches!(r.c.machine().phase(), Phase::Idle));
}

#[test]
fn meeting_hotkey_toggles_the_recording_and_leaves_a_dictation_alone() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::Meeting));
    let toggled: &[&str] = if crate::meetings::NOTETAKER_ENABLED {
        &["toggle meeting"]
    } else {
        &[] // D51: hidden, nothing starts
    };
    assert_eq!(r.fake.log(), toggled);
    assert!(matches!(r.c.machine().phase(), Phase::Idle));
    r.at(10, Input::Hotkey(HotkeyAction::PttDown));
    let before = r.c.machine().phase().clone();
    r.at(100, Input::Hotkey(HotkeyAction::Meeting));
    assert_eq!(r.c.machine().phase(), &before, "still dictating");
}

#[test]
fn new_note_hotkey_opens_a_note_then_dictates_hands_free_into_it() {
    let fake = Fake {
        note_opens: true,
        ..Fake::default()
    };
    let mut r = rig(fake, Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::NewNote));
    assert_eq!(
        r.fake.log().first().map(String::as_str),
        Some("open new note")
    );
    assert!(
        matches!(r.c.machine().phase(), Phase::Listening(l) if l.mode == crate::dictation::Mode::Locked),
        "{:?}",
        r.c.machine().phase()
    );
}

#[test]
fn new_note_does_not_dictate_when_its_window_is_not_in_front() {
    // Pasting needs the start window (S13): no window, no dictation.
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::NewNote));
    assert_eq!(r.fake.log(), ["open new note"]);
    assert!(matches!(r.c.machine().phase(), Phase::Idle));
}

#[test]
fn new_note_while_dictating_leaves_that_dictation_alone() {
    let fake = Fake {
        note_opens: true,
        ..Fake::default()
    };
    let mut r = rig(fake, Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    let before = r.c.machine().phase().clone();
    r.at(100, Input::Hotkey(HotkeyAction::NewNote));
    assert_eq!(
        r.c.machine().phase(),
        &before,
        "same session, still push-to-talk"
    );
    assert!(r.fake.log().iter().any(|l| l == "open new note"));
}

/// Wait for the learn thread (it runs after PasteFinished).
fn learn_watch_started(r: &Rig) -> bool {
    for _ in 0..60 {
        if r.fake.log().iter().any(|l| l == "field_reader") {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn dictating_into_another_app_watches_for_edits() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.c = r.c.with_own_exe("murmur.exe");
    dictate_then(&mut r, |_| {});
    assert!(learn_watch_started(&r));
}

#[test]
fn dictating_into_our_own_window_pastes_as_other_without_learning() {
    // The Scratchpad: a normal paste target, but not an app to learn
    // corrections from or to offer in "Style per app".
    let fake = Fake {
        exe: Some("Murmur.exe"),
        ..Fake::default()
    };
    let store = Arc::new(Mutex::new(RecentAppStore::in_memory()));
    let prefs = Prefs {
        app_buckets: [("murmur".to_string(), crate::core_api::StyleBucket::Email)]
            .into_iter()
            .collect(),
        ..Prefs::default()
    };
    let mut r = rig(fake, prefs);
    r.c =
        r.c.with_recent_apps(store.clone())
            .with_own_exe("murmur.exe");
    dictate_then(&mut r, |_| {});
    assert!(r
        .fake
        .log()
        .contains(&"paste [stub: 1.0 s of audio]".to_string()));
    for _ in 0..200 {
        if r.core.last_context().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let ctx = r.core.last_context().expect("context still sent");
    assert_eq!(ctx.app_id, "murmur.exe");
    assert_eq!(ctx.app_category, crate::core_api::StyleBucket::Other);
    assert!(store.lock().unwrap().data.apps.is_empty());
    assert!(!learn_watch_started(&r), "no edit watch on our own window");
}

#[test]
fn prefs_disable_sounds_and_ducking() {
    let prefs = Prefs {
        enable_sounds: false,
        mute_audio_while_dictating: false,
        ..Prefs::default()
    };
    let mut r = rig(Fake::default(), prefs);
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    std::thread::sleep(Duration::from_millis(30));
    let log = r.fake.log();
    assert_eq!(log, vec!["capture start", "overlay ActivePtt"]);
    // D138: the text on screen is always read; no setting turns it off.
    let t0 = std::time::Instant::now();
    while r.core.last_context().is_none() && t0.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(r.core.last_context().is_some());
}

#[test]
fn capture_failure_surfaces_as_error() {
    let mut r = rig(
        Fake {
            fail_capture: true,
            ..Fake::default()
        },
        Prefs::default(),
    );
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.pump(); // StartFailed
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
    assert!(r
        .fake
        .log()
        .iter()
        .any(|l| l.contains("Error") && l.contains("no mic")));
}

#[test]
fn silent_dictation_is_empty_and_pastes_nothing() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump();
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    assert!(!r.fake.log().iter().any(|l| l.starts_with("paste")));
}

#[test]
fn hands_free_sessions_get_the_endpoint_ptt_does_not() {
    // D104: off by default; an install that kept 1.5 s.
    let prefs = Prefs {
        hands_free_silence_ms: murmur_core::endpoint::RECOMMENDED_SILENCE_MS,
        ..Prefs::default()
    };
    let mut r = rig(Fake::default(), prefs);
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    assert_eq!(r.wait_config(1).endpoint_silence_ms, None);
    r.at(10, Input::Hotkey(HotkeyAction::Cancel));
    r.at(2000, Input::Hotkey(HotkeyAction::HandsFreeToggle));
    assert_eq!(r.wait_config(2).endpoint_silence_ms, Some(1500));
}

#[test]
fn endpoint_reached_finishes_a_hands_free_dictation() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::HandsFreeToggle));
    // The start runs on a background thread and the stub reports its
    // poll only once a session is active: on a slow runner the ticks
    // below could otherwise all land before the start.
    r.wait_config(1);
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Tick);
    assert!(r.rx.try_recv().is_err(), "no endpoint yet");
    r.core.set_poll(crate::core_api::Poll {
        endpoint_reached: true,
        ..Default::default()
    });
    r.at(3000, Input::Tick);
    r.at(3100, Input::Tick); // latched: only one Finish
    r.pump(); // Finish -> stop + commit
    assert!(matches!(r.c.machine().phase(), Phase::Processing { .. }));
    r.pump(); // Committed
    r.pump(); // PasteFinished
    assert!(matches!(r.c.machine().phase(), Phase::Pasted { .. }));
    let log = r.fake.log();
    assert!(log.contains(&"play Stop".to_string()), "{log:?}");
    assert!(log.iter().any(|l| l.starts_with("paste [stub: 1.0 s")));
    assert!(r.rx.try_recv().is_err(), "a single Finish");
}

#[test]
fn endpoint_never_ends_push_to_talk() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.core.set_poll(crate::core_api::Poll {
        endpoint_reached: true,
        ..Default::default()
    });
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.at(3000, Input::Tick);
    assert!(r.rx.try_recv().is_err());
    assert!(matches!(r.c.machine().phase(), Phase::Listening(_)));
}

#[test]
fn pill_names_the_live_route_and_follows_a_failover() {
    use crate::core_api::{Poll, SessionRoute};
    use murmur_router::EngineKind;
    let mut r = rig(Fake::default(), Prefs::default());
    let server = SessionRoute {
        engine: EngineKind::Remote,
        server: Some("box:7313".into()),
        ..Default::default()
    };
    r.core.set_start_route(Some(server.clone()));
    r.core.set_poll(Poll {
        route: Some(server),
        ..Default::default()
    });
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.pump(); // Started (route of the background start)
    r.at(100, Input::Tick); // same route: no relabel
    r.core.set_poll(Poll {
        route: Some(SessionRoute {
            fallback: Some("disconnected".into()),
            ..Default::default()
        }),
        ..Default::default()
    });
    r.at(200, Input::Tick);
    r.core.set_poll(Poll::default()); // dead session: keep the label
    r.at(300, Input::Tick);
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump();
    r.pump();
    let routes: Vec<String> = r
        .fake
        .log()
        .into_iter()
        .filter(|l| l.starts_with("route"))
        .collect();
    assert_eq!(
        routes,
        vec![
            "route Transcribing via server…",
            "route Transcribing via this PC… (server unreachable)",
            "route -",
        ]
    );
}

#[test]
fn slow_start_opens_the_mic_at_once_and_loses_no_audio() {
    let mut r = rig_slow(
        Fake::default(),
        Prefs::default(),
        Duration::from_millis(300),
    );
    let t0 = std::time::Instant::now();
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    assert!(
        t0.elapsed() < Duration::from_millis(200),
        "the controller thread must not wait for the start"
    );
    assert!(r.fake.log().contains(&"capture start".to_string()));
    r.fake.feed_audio(&[1000; 8_000]); // spoken while still connecting
    std::thread::sleep(Duration::from_millis(400));
    r.fake.feed_audio(&[1000; 8_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump(); // Committed
    r.pump(); // PasteFinished
    assert!(
        r.fake
            .log()
            .contains(&"paste [stub: 1.0 s of audio]".to_string()),
        "{:?}",
        r.fake.log()
    );
}

#[test]
fn release_before_a_slow_start_finishes_still_commits_everything() {
    let mut r = rig_slow(
        Fake::default(),
        Prefs::default(),
        Duration::from_millis(300),
    );
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(600, Input::Hotkey(HotkeyAction::PttUp)); // start still pending
    r.pump(); // Committed (after the start)
    r.pump(); // PasteFinished
    assert!(r
        .fake
        .log()
        .contains(&"paste [stub: 1.0 s of audio]".to_string()));
}

#[test]
fn cancel_during_a_slow_start_cancels_the_late_session() {
    let mut r = rig_slow(
        Fake::default(),
        Prefs::default(),
        Duration::from_millis(200),
    );
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.at(600, Input::Hotkey(HotkeyAction::Cancel));
    let cancels_before = r.core.cancels();
    for _ in 0..100 {
        if r.core.starts() == 1 && r.core.cancels() > cancels_before {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.core.starts(), 1);
    assert!(
        r.core.cancels() > cancels_before,
        "the session that started after Esc is cancelled"
    );
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
}

#[test]
fn a_cancelled_paste_plan_inserts_nothing() {
    let fake = Fake::default();
    let steps = crate::paste::plan(&murmur_core::paste::segments("hi", true));
    let r = run_paste_plan_until(&fake, &steps, &Prefs::default(), &|| {
        Some(PASTE_CANCELLED.into())
    });
    assert_eq!(r, Err(PASTE_CANCELLED.to_string()));
    assert!(fake.log().is_empty());
}

#[test]
fn esc_after_the_paste_started_keeps_it_in_history() {
    let (gate_tx, gate_rx) = mpsc::channel();
    let fake = Fake {
        paste_gate: Mutex::new(Some(gate_rx)),
        ..Fake::default()
    };
    let mut r = rig(fake, Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump(); // Committed -> Paste dispatched, worker blocked in paste()
    std::thread::sleep(Duration::from_millis(50));
    r.at(1100, Input::Hotkey(HotkeyAction::Cancel));
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    gate_tx.send(()).unwrap();
    r.pump(); // PasteFinished (the paste did happen)
    assert_eq!(
        r.c.shared.last_text.lock().unwrap().as_deref(),
        Some("[stub: 1.0 s of audio]"),
        "a paste that happened is still the last transcript"
    );
}

#[test]
fn processing_timeout_cancels_the_commit() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.wait_config(1);
    let before = r.core.cancels();
    // Hold the machine in processing without a Committed reply.
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    let _ = r.rx.recv_timeout(Duration::from_secs(2)); // drop Committed
    r.at(40_000, Input::Tick);
    assert!(r.core.cancels() > before, "timeout calls cancel()");
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
}

fn window(hwnd: usize) -> Option<crate::paste::FocusTarget> {
    Some(crate::paste::FocusTarget {
        hwnd,
        pid: hwnd as u32,
        exe: "chat.exe".into(),
    })
}

/// Dictate 1 s, switching focus/password state before the paste.
fn dictate_then(r: &mut Rig, before_paste: impl FnOnce(&Fake)) {
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    before_paste(&r.fake);
    r.pump(); // Committed
    r.pump(); // PasteFinished
}

#[test]
fn paste_lands_in_the_window_the_dictation_started_in() {
    let fake = Fake {
        focus: Mutex::new(window(1)),
        ..Fake::default()
    };
    let mut r = rig(fake, Prefs::default());
    dictate_then(&mut r, |_| {});
    assert!(r
        .fake
        .log()
        .contains(&"paste [stub: 1.0 s of audio]".to_string()));
}

#[test]
fn alt_tab_while_processing_copies_instead_of_pasting() {
    let fake = Fake {
        focus: Mutex::new(window(1)),
        ..Fake::default()
    };
    let mut r = rig(fake, Prefs::default());
    dictate_then(&mut r, |f| *f.focus.lock().unwrap() = window(2));
    let log = r.fake.log();
    assert!(!log.iter().any(|l| l.starts_with("paste")), "{log:?}");
    assert!(log.contains(&"copy [stub: 1.0 s of audio]".to_string()));
    assert!(
        log.iter()
            .any(|l| l.contains("Error") && l.contains("focus moved")),
        "{log:?}"
    );
    assert_eq!(
        r.c.shared.last_text.lock().unwrap().as_deref(),
        Some("[stub: 1.0 s of audio]"),
        "still the last transcript (paste-last / history)"
    );
}

fn with_history(mut r: Rig) -> Rig {
    r.c =
        r.c.with_history(Arc::new(Mutex::new(History::open_in_memory().unwrap())));
    r
}

fn kept_audio(r: &Rig, id: i64) -> Option<history::Recording> {
    r.c.history
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .audio(id)
        .unwrap()
}

/// Ask for a retry of `row` and wait for its `retry_finished`.
fn retry_and_wait(r: &mut Rig, row: i64) -> String {
    r.c.handle(Input::Retry { row });
    for _ in 0..400 {
        if let Some(l) = r.fake.log().into_iter().find(|l| l.starts_with("retry ")) {
            return l;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("retry never finished");
}

#[test]
fn a_dictation_keeps_its_recording_for_retry() {
    let mut r = with_history(rig(Fake::default(), Prefs::default()));
    dictate_then(&mut r, |_| {});
    let e = history_latest(&r).unwrap();
    assert_eq!(kept_audio(&r, e.id).unwrap().pcm, vec![1000; 16_000]);
    // Keep none: nothing is stored.
    let p = Prefs {
        retry_audio_keep: 0,
        ..Prefs::default()
    };
    let mut r = with_history(rig(Fake::default(), p));
    dictate_then(&mut r, |_| {});
    assert_eq!(kept_audio(&r, history_latest(&r).unwrap().id), None);
}

/// D171: a dictation whose start failed is never lost: an error row with
/// its recording, which Retry can transcribe again.
#[test]
fn a_failed_start_keeps_an_error_row_with_the_recording() {
    let mut r = with_history(rig(Fake::default(), Prefs::default()));
    *r.fake.password.lock().unwrap() = Some(false);
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    let session = r.c.current_session().unwrap();
    let message = "Speech to text is set to the Murmur server, which can't be reached.".to_string();
    r.c.handle(Input::StartFailed {
        session,
        message: message.clone(),
    });
    let e = history_latest(&r).expect("an error row");
    assert_eq!(e.details.error.as_deref(), Some(message.as_str()));
    assert_eq!((e.raw.as_str(), e.pasted.as_deref()), ("", None));
    assert_eq!(kept_audio(&r, e.id).unwrap().pcm, vec![1000; 16_000]);
    assert_eq!(
        retry_and_wait(&mut r, e.id),
        format!("retry {} Ok(())", e.id)
    );
}

/// Every History row, newest first.
fn rows(r: &Rig) -> Vec<history::Entry> {
    let h = r.c.history.as_ref().unwrap().lock().unwrap();
    h.list("", 10, crate::prefs::Retention::Keep, history::now_ms())
        .unwrap()
}

fn insights_words(r: &Rig) -> u64 {
    let s = r.c.insights.as_ref().unwrap().lock().unwrap();
    s.data.days.values().map(|d| d.words).sum()
}

/// A rig with History and Insights whose commits answer `result`.
fn scripted(result: CommitResult, prefs: Prefs) -> Rig {
    let mut r = with_history(rig_with(Fake::default(), prefs, |inner| {
        Arc::new(Scripted { inner, result })
    }));
    r.c =
        r.c.with_insights(Arc::new(Mutex::new(InsightsStore::in_memory())));
    r
}

/// 1 s of speech, released; the commit's answer is still to come.
fn speak_and_release(r: &mut Rig) {
    r.fake.password.lock().unwrap().get_or_insert(false);
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
}

const TIMED_OUT_AT: u64 = 40_000;

/// D246: a commit that fails leaves a row that says why, with the recording
/// and without the engine's own words; it is no text and counts nothing.
#[test]
fn a_dictation_that_fails_after_the_recording_is_a_row_to_retry() {
    let mut r = scripted(
        CommitResult::failed("asr: http://box.example:7313 said sk-synthetic"),
        Prefs::default(),
    );
    speak_and_release(&mut r);
    r.pump(); // Committed
    r.drain();
    let all = rows(&r);
    assert_eq!(all.len(), 1);
    let e = &all[0];
    assert_eq!(
        e.details.error.as_deref(),
        Some("The speech engine stopped with an error.")
    );
    assert_eq!((e.best_text(), e.words, e.duration_ms), ("", 0, 1000));
    assert_eq!(e.app, "slack.exe");
    assert_eq!(kept_audio(&r, e.id).unwrap().pcm, vec![1000; 16_000]);
    assert_eq!(insights_words(&r), 0);
    assert!(r
        .c
        .insights
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .data
        .days
        .is_empty());
    assert_eq!(r.c.last_text(), None);
}

/// D246: the time ran out, and the answer came after all: one row.
#[test]
fn a_dictation_that_times_out_is_one_row_even_when_its_result_comes_late() {
    let mut r = scripted(
        CommitResult::text(CommitStatus::RawTranscript, "late words", false),
        Prefs::default(),
    );
    speak_and_release(&mut r);
    // The commit's answer waits outside until the time is up.
    let late = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
    {
        // As if the engine had not answered yet.
        let mut g = r.c.shared.sessions.lock().unwrap();
        g.values_mut().for_each(|i| i.result = None);
    }
    r.at(TIMED_OUT_AT, Input::Tick);
    assert_eq!(rows(&r).len(), 1);
    r.c.handle(late);
    r.drain();
    let all = rows(&r);
    assert_eq!(all.len(), 1, "no second row");
    assert_eq!(all[0].details.error.as_deref(), Some("It took too long."));
    assert_eq!(all[0].best_text(), "");
    assert_eq!(insights_words(&r), 0);
    assert!(kept_audio(&r, all[0].id).is_some());
    // Retry works on it, clears the reason and counts the words then.
    let id = all[0].id;
    assert_eq!(retry_and_wait(&mut r, id), format!("retry {id} Ok(())"));
    let e = history_latest(&r).unwrap();
    assert_eq!((e.best_text(), &e.details.error), ("late words", &None));
    assert_eq!(insights_words(&r), 2);
    let s = r.c.insights.as_ref().unwrap().lock().unwrap();
    assert_eq!(s.data.days.values().next().unwrap().ms, 1000);
}

/// D246: the words were there when the time ran out (a slow translation):
/// they are the row, not pasted.
#[test]
fn a_timeout_after_the_transcript_keeps_the_words() {
    let mut r = scripted(
        CommitResult::text(CommitStatus::RawTranscript, "said in time", false),
        Prefs::default(),
    );
    speak_and_release(&mut r);
    let _ = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
    r.at(TIMED_OUT_AT, Input::Tick);
    let all = rows(&r);
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0].best_text(), &all[0].pasted),
        ("said in time", &None)
    );
    assert_eq!(all[0].details.error, None);
}

/// D246: the time ran out before the paste began: the words stay.
#[test]
fn a_paste_dropped_by_the_timeout_keeps_the_words() {
    let mut r = scripted(
        CommitResult::text(CommitStatus::RawTranscript, "said in time", false),
        Prefs::default(),
    );
    speak_and_release(&mut r);
    // The words are there, as whenever a paste runs.
    let _ = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let session = r.c.current_session().unwrap();
    r.c.shared
        .sessions
        .lock()
        .unwrap()
        .get_mut(&session)
        .unwrap()
        .pasting = true;
    r.at(TIMED_OUT_AT, Input::Tick);
    assert!(rows(&r).is_empty(), "the paste says how it went");
    r.c.handle(Input::PasteFinished {
        session,
        result: Err(PASTE_CANCELLED.into()),
    });
    let all = rows(&r);
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0].best_text(), &all[0].pasted),
        ("said in time", &None)
    );
}

/// D246: Tab into a password field, speak, and it fails or times out: the
/// row stays, its recording doesn't. A field nobody could read counts too.
#[test]
fn a_failure_in_a_password_field_keeps_no_recording() {
    for (at_start, now, kept) in [
        (Some(false), Some(false), true),
        (Some(false), Some(true), false),
        (Some(false), None, false),
        (None, Some(false), false),
    ] {
        for timeout in [false, true] {
            let result = if timeout {
                CommitResult::text(CommitStatus::RawTranscript, "said in time", false)
            } else {
                CommitResult::failed("boom")
            };
            let mut r = scripted(result, Prefs::default());
            speak_and_release(&mut r);
            let done = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
            let session = r.c.current_session().unwrap();
            r.c.wait_context(session);
            {
                let mut g = r.c.shared.sessions.lock().unwrap();
                g.get_mut(&session).unwrap().password_at_start = at_start;
            }
            *r.fake.password.lock().unwrap() = now;
            if timeout {
                r.at(TIMED_OUT_AT, Input::Tick);
            } else {
                r.c.handle(done);
            }
            let all = rows(&r);
            assert_eq!(all.len(), 1);
            // The words stay, as after a paste the guard refused.
            let words = if timeout { "said in time" } else { "" };
            assert_eq!(all[0].best_text(), words);
            assert_eq!(
                kept_audio(&r, all[0].id).is_some(),
                kept,
                "{at_start:?} {now:?} timeout {timeout}"
            );
        }
    }
}

/// D246: Ctrl+Win, then Alt is a command as soon as Alt is down: when the
/// microphone dies then, no row and no recording of the instruction.
#[test]
fn a_dictation_turned_command_that_fails_leaves_no_row() {
    let mut r = with_history(rig(Fake::default(), Prefs::default()));
    *r.fake.password.lock().unwrap() = Some(false);
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.at(50, Input::Hotkey(HotkeyAction::CommandDown));
    r.fake.feed_audio(&[1000; 16_000]);
    let session = r.c.current_session().unwrap();
    r.c.handle(Input::StartFailed {
        session,
        message: "Microphone stopped working (unplugged)".into(),
    });
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
    assert!(rows(&r).is_empty());
}

/// D246: the command keys do nothing in a hands-free dictation, so it stays a
/// dictation: its row is there with its recording, whether it fails or works.
#[test]
fn the_command_keys_in_a_hands_free_dictation_leave_it_a_dictation() {
    for fails in [true, false] {
        let result = if fails {
            CommitResult::failed("boom")
        } else {
            CommitResult::text(CommitStatus::RawTranscript, "said hands free", false)
        };
        let mut r = scripted(result, Prefs::default());
        *r.fake.password.lock().unwrap() = Some(false);
        r.at(0, Input::Hotkey(HotkeyAction::HandsFreeToggle));
        r.fake.feed_audio(&[1000; 16_000]);
        r.at(500, Input::Hotkey(HotkeyAction::CommandDown));
        r.at(600, Input::Hotkey(HotkeyAction::CommandUp));
        r.at(1000, Input::Hotkey(HotkeyAction::HandsFreeToggle));
        r.pump(); // Committed
        if !fails {
            r.pump(); // PasteFinished
        }
        let all = rows(&r);
        assert_eq!(all.len(), 1, "fails {fails}");
        assert!(!all[0].command, "fails {fails}");
        assert_eq!(all[0].details.error.is_some(), fails);
        assert!(kept_audio(&r, all[0].id).is_some(), "fails {fails}");
    }
}

/// D246: no row for silence, for Esc, or while History is off.
#[test]
fn silence_esc_and_history_off_leave_no_failed_row() {
    let mut quiet = CommitResult::with_status(CommitStatus::Empty);
    quiet.empty_reason = Some("no_speech".into());
    let mut r = scripted(quiet, Prefs::default());
    speak_and_release(&mut r);
    r.pump(); // Committed
    assert!(rows(&r).is_empty(), "no speech");

    let mut r = scripted(CommitResult::failed("boom"), Prefs::default());
    speak_and_release(&mut r);
    r.at(1100, Input::Hotkey(HotkeyAction::Cancel));
    r.drain();
    assert!(rows(&r).is_empty(), "Esc");

    let off = Prefs {
        retention: crate::prefs::Retention::Never,
        ..Prefs::default()
    };
    let mut r = scripted(CommitResult::failed("boom"), off);
    speak_and_release(&mut r);
    r.pump(); // Committed
    let h = r.c.history.as_ref().unwrap().lock().unwrap();
    assert_eq!(h.count().unwrap(), 0, "History off");
    assert_eq!(h.audio(1).unwrap(), None);
}

const CLOSED: &str = "Murmur was closed before the text was ready.";

/// A dictation in a normal field whose engine has not answered yet; its
/// answer is returned.
fn transcribing(r: &mut Rig) -> Input {
    speak_and_release(r);
    let late = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let mut g = r.c.shared.sessions.lock().unwrap();
    g.values_mut().for_each(|i| i.result = None);
    late
}

fn late_words(prefs: Prefs) -> Rig {
    let words = CommitResult::text(CommitStatus::RawTranscript, "late words", false);
    let r = scripted(words, prefs);
    *r.fake.password.lock().unwrap() = Some(false);
    r
}

/// Quit Murmur as the app does; what History holds then, and how long it took.
fn quit(r: Rig) -> (Arc<Mutex<History>>, Duration) {
    let h = r.c.history.clone().unwrap();
    let running = r.c.spawn(r.rx).unwrap();
    let t = std::time::Instant::now();
    running.stop();
    (h, t.elapsed())
}

/// Every row, newest first, and whether its recording was kept.
fn kept(h: &Mutex<History>) -> Vec<(history::Entry, bool)> {
    let h = h.lock().unwrap();
    let all = h
        .list("", 10, crate::prefs::Retention::Keep, history::now_ms())
        .unwrap();
    all.into_iter()
        .map(|e| {
            let audio = h.has_audio(e.id).unwrap();
            (e, audio)
        })
        .collect()
}

/// Wait until the recording's end was checked for a password field.
fn wait_password_at_stop(r: &Rig) {
    for _ in 0..400 {
        let g = r.c.shared.sessions.lock().unwrap();
        if g.values().all(|i| i.password_at_stop.is_some()) {
            return;
        }
        drop(g);
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never read");
}

/// D248: Murmur is quit while it transcribes: one row that says why, with the
/// recording, also when the result comes after all.
#[test]
fn quitting_while_transcribing_leaves_a_row_to_retry() {
    let mut r = late_words(Prefs::default());
    let late = transcribing(&mut r);
    wait_password_at_stop(&r);
    r.c.tx.send(Input::Exit).unwrap();
    r.c.tx.send(late).unwrap();
    let all = kept(&quit(r).0);
    assert_eq!(all.len(), 1);
    let (e, audio) = &all[0];
    assert_eq!(e.details.error.as_deref(), Some(CLOSED));
    assert_eq!((e.best_text(), e.duration_ms), ("", 1000));
    assert_eq!(e.app, "slack.exe");
    assert!(audio);
}

/// D248: quit while recording: a row, and the muted sound is back on. Which
/// field had the focus nobody knows by then, so the recording isn't kept.
#[test]
fn quitting_while_recording_leaves_a_row_without_the_recording() {
    let mut r = late_words(Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::HandsFreeToggle));
    r.fake.feed_audio(&[1000; 16_000]);
    let fake = r.fake.clone();
    let all = kept(&quit(r).0);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].0.details.error.as_deref(), Some(CLOSED));
    assert!(!all[0].1);
    let log = fake.log();
    assert!(log.contains(&"capture stop".to_string()));
    assert!(log.contains(&"unduck".to_string()));
}

/// D248: D246's exceptions hold at an exit too.
#[test]
fn quitting_keeps_nothing_it_should_not() {
    let off = Prefs {
        retention: crate::prefs::Retention::Never,
        ..Prefs::default()
    };
    let mut r = late_words(off.clone());
    transcribing(&mut r);
    let (h, _) = quit(r);
    assert_eq!(h.lock().unwrap().count().unwrap(), 0, "History off");

    // Nor is a paste waited for then.
    let mut r = late_words(off);
    let (_hang, gate) = mpsc::channel();
    *r.fake.paste_gate.lock().unwrap() = Some(gate);
    speak_and_release(&mut r);
    r.pump(); // Committed
    assert!(quit(r).1 < EXIT_PASTE_WAIT, "History off, pasting");

    // A command, recording and transcribing.
    for released in [false, true] {
        let mut r = late_words(Prefs::default());
        r.at(0, Input::Hotkey(HotkeyAction::CommandDown));
        r.fake.feed_audio(&[1000; 16_000]);
        if released {
            r.at(1000, Input::Hotkey(HotkeyAction::CommandUp));
        }
        assert!(kept(&quit(r).0).is_empty(), "command, released {released}");
    }

    // An app's own dictation.
    let mut r = late_words(Prefs::default());
    transcribing(&mut r);
    let mut g = r.c.shared.sessions.lock().unwrap();
    g.values_mut().for_each(|i| i.api = true);
    drop(g);
    assert!(kept(&quit(r).0).is_empty(), "an app's dictation");

    // Silence whose answer is there but not handled yet.
    let mut quiet = CommitResult::with_status(CommitStatus::Empty);
    quiet.empty_reason = Some("no_speech".into());
    let mut r = scripted(quiet, Prefs::default());
    speak_and_release(&mut r);
    let _ = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(kept(&quit(r).0).is_empty(), "no speech");

    // Silence the engine has not seen yet, recording and transcribing.
    for released in [false, true] {
        let mut r = late_words(Prefs::default());
        r.at(0, Input::Hotkey(HotkeyAction::PttDown));
        r.fake.feed_audio(&[0; 16_000]);
        if released {
            r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
            let _ = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
            let mut g = r.c.shared.sessions.lock().unwrap();
            g.values_mut().for_each(|i| i.result = None);
        }
        assert!(kept(&quit(r).0).is_empty(), "silence, released {released}");
    }
}

/// D248: a password field's recording isn't kept, nor one whose field nobody
/// knows. Quitting moves the focus to the tray, so the field counts as it was
/// when the recording ended, with the dictation's window in front.
#[test]
fn quitting_keeps_no_recording_of_a_password_field() {
    for (at_stop, tray_in_front, audio) in [
        (Some(false), false, true),
        (Some(true), false, false),
        (None, false, false),
        (Some(false), true, false),
    ] {
        for answered in [false, true] {
            let mut r = late_words(Prefs::default());
            *r.fake.focus.lock().unwrap() = window(1);
            r.at(0, Input::Hotkey(HotkeyAction::PttDown));
            r.fake.feed_audio(&[1000; 16_000]);
            r.c.wait_context(r.c.current_session().unwrap());
            *r.fake.password.lock().unwrap() = at_stop;
            if tray_in_front {
                *r.fake.focus.lock().unwrap() = window(2);
            }
            r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
            let done = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
            if at_stop.is_some() && !tray_in_front {
                wait_password_at_stop(&r);
            }
            // The tray: no password field, not the dictation's window.
            *r.fake.focus.lock().unwrap() = window(2);
            *r.fake.password.lock().unwrap() = Some(false);
            if answered {
                // The paste guard refuses it as Murmur is quit: the exit is in
                // the queue before the refusal.
                r.c.tx.send(Input::Exit).unwrap();
                r.c.handle(done);
            } else {
                let mut g = r.c.shared.sessions.lock().unwrap();
                g.values_mut().for_each(|i| i.result = None);
            }
            let all = kept(&quit(r).0);
            assert_eq!(all.len(), 1);
            assert_eq!(
                all[0].1, audio,
                "{at_stop:?} tray {tray_in_front} answered {answered}"
            );
        }
    }
}

/// D248: the words are there, not handled yet, when Murmur is quit: they are
/// the one row, whichever comes first.
#[test]
fn a_result_during_the_exit_is_one_row() {
    for handled_first in [true, false] {
        let result = CommitResult::text(CommitStatus::RawTranscript, "just in time", false);
        let mut r = scripted(result, Prefs::default());
        speak_and_release(&mut r);
        let done = r.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        if handled_first {
            // The paste runs as Murmur is quit.
            r.c.handle(done);
        }
        let all = kept(&quit(r).0);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0.best_text(), "just in time");
        assert_eq!(all[0].0.details.error, None);
        assert_eq!(all[0].0.pasted.is_some(), handled_first);
    }
}

/// D248: a paste that hangs is waited for briefly; its words are one row.
/// What Esc cancelled stays gone.
#[test]
fn an_exit_waits_briefly_for_a_paste_that_hangs() {
    for esc in [false, true] {
        let result = CommitResult::text(CommitStatus::RawTranscript, "said in time", false);
        let mut r = scripted(result, Prefs::default());
        let (_hang, gate) = mpsc::channel();
        *r.fake.paste_gate.lock().unwrap() = Some(gate);
        speak_and_release(&mut r);
        r.pump(); // Committed
        if esc {
            r.at(1100, Input::Hotkey(HotkeyAction::Cancel));
        }
        let (h, took) = quit(r);
        assert!(took < EXIT_WAIT, "{took:?}");
        let all = kept(&h);
        assert_eq!(all.len(), usize::from(!esc), "esc {esc}");
        if !esc {
            assert_eq!(all[0].0.best_text(), "said in time");
        }
    }
}

/// D248: why the exit waits for a paste after Esc too: one that did happen is
/// a row, as without the exit.
#[test]
fn a_paste_that_ends_during_the_exit_is_a_row_also_after_esc() {
    let mut r = late_words(Prefs::default());
    let (end, gate) = mpsc::channel();
    *r.fake.paste_gate.lock().unwrap() = Some(gate);
    speak_and_release(&mut r);
    r.pump(); // Committed
              // The paste holds its gate's lock once it has begun.
    while r.fake.paste_gate.try_lock().is_ok() {
        std::thread::sleep(Duration::from_millis(5));
    }
    r.at(1100, Input::Hotkey(HotkeyAction::Cancel));
    end.send(()).unwrap();
    let all = kept(&quit(r).0);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].0.pasted.as_deref(), Some("late words"));
}

/// D248: nothing in progress ends at once; a disk or a field that hangs holds
/// the exit for `EXIT_WAIT` at most, and a second exit not again.
#[test]
fn the_wait_of_an_exit_is_bounded() {
    let r = late_words(Prefs::default());
    assert!(quit(r).1 < EXIT_PASTE_WAIT, "at rest");

    // The field snapshot never answers: the row is there all the same.
    let mut r = late_words(Prefs::default());
    let (_hang, gate) = mpsc::channel();
    *r.fake.snapshot_gate.lock().unwrap() = Some(gate);
    transcribing(&mut r);
    let (h, took) = quit(r);
    assert!(took < EXIT_WAIT, "{took:?}");
    assert_eq!(kept(&h).len(), 1);

    // The disk hangs: whoever writes to History holds its lock.
    let mut r = late_words(Prefs::default());
    transcribing(&mut r);
    let h = r.c.history.clone().unwrap();
    let _disk = h.lock().unwrap();
    let running = r.c.spawn(r.rx).unwrap();
    let t = std::time::Instant::now();
    running.stop();
    let took = t.elapsed();
    assert!(took >= EXIT_WAIT, "{took:?}");
    assert!(took < EXIT_WAIT + Duration::from_secs(1), "{took:?}");
    let t = std::time::Instant::now();
    running.stop();
    assert!(t.elapsed() < EXIT_PASTE_WAIT, "waited again");
}

/// Quit right after a dictation, while the disk still works on its counts.
#[test]
fn an_exit_waits_for_the_counts_of_the_last_dictation() {
    let mut prefs = Prefs::default();
    prefs.dictionary.push(crate::core_api::DictEntry {
        word: "words".into(),
        replacement: None,
        is_snippet: false,
        uses: 0,
    });
    let words = CommitResult::text(CommitStatus::RawTranscript, "late words", false);
    let mut r = scripted(words, prefs);
    let (disk, gate) = mpsc::channel();
    *r.fake.save_gate.lock().unwrap() = Some(gate);
    dictate_then(&mut r, |_| {});
    let fake = r.fake.clone();
    let running = r.c.spawn(r.rx).unwrap();
    running.stop();
    std::thread::scope(|s| {
        let exit = s.spawn(|| running.finish_saves());
        std::thread::sleep(Duration::from_millis(50));
        assert!(!exit.is_finished(), "it waits");
        disk.send(()).unwrap();
        exit.join().unwrap();
    });
    assert!(fake.log().contains(&"save_prefs".to_string()));
}

/// D246: "Paste last" gives the last words, not a failure's nothing.
#[test]
fn paste_last_skips_a_failed_dictation() {
    let mut r = with_history(rig(Fake::default(), Prefs::default()));
    dictate_then(&mut r, |_| {});
    r.drain();
    r.at(5_000, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 8_000]);
    let session = r.c.current_session().unwrap();
    r.c.handle(Input::StartFailed {
        session,
        message: "Microphone stopped working (unplugged)".into(),
    });
    assert_eq!(
        rows(&r)[0].details.error.as_deref(),
        Some("The microphone stopped working.")
    );
    assert_eq!(r.c.last_text().as_deref(), Some("[stub: 1.0 s of audio]"));
}

#[test]
fn a_password_field_keeps_no_recording() {
    let fake = Fake {
        focus: Mutex::new(window(1)),
        ..Fake::default()
    };
    let mut r = with_history(rig(fake, Prefs::default()));
    dictate_then(&mut r, |f| *f.password.lock().unwrap() = Some(true));
    let e = history_latest(&r).expect("the row is kept, not pasted");
    assert_eq!(kept_audio(&r, e.id), None);
}

#[test]
fn a_slow_field_snapshot_still_names_the_app_in_history() {
    let (tx, rx) = mpsc::channel();
    let fake = Fake {
        snapshot_gate: Mutex::new(Some(rx)),
        ..Fake::default()
    };
    let mut r = with_history(rig(fake, Prefs::default()));
    // The snapshot is let go only once the dictation is committed; the
    // row is written right after the paste and must wait for it.
    dictate_then(&mut r, move |_| tx.send(()).unwrap());
    assert_eq!(history_latest(&r).unwrap().app, "slack.exe");
}

#[test]
fn retry_reruns_the_recording_with_the_settings_active_now() {
    let mut r = with_history(rig(Fake::default(), Prefs::default()));
    dictate_then(&mut r, |_| {});
    let row = history_latest(&r).unwrap().id;
    let pastes = |r: &Rig| {
        r.fake
            .log()
            .iter()
            .filter(|l| l.starts_with("paste"))
            .count()
    };
    assert_eq!(pastes(&r), 1);
    // The user changes settings after the dictation.
    {
        let mut p = r.c.prefs.write().unwrap();
        p.languages = vec!["de".into()];
        p.app_buckets
            .insert("slack".into(), crate::core_api::StyleBucket::Personal);
    }
    assert_eq!(retry_and_wait(&mut r, row), format!("retry {row} Ok(())"));
    let cfg = r.core.last_config().unwrap();
    assert_eq!(cfg.languages, ["de"], "today's language");
    let ctx = r.core.last_context().unwrap();
    assert_eq!(ctx.app_id, "slack.exe", "the original app");
    assert_eq!(
        ctx.app_category,
        crate::core_api::StyleBucket::Personal,
        "today's style per app"
    );
    assert!(ctx.before.is_empty(), "no field text is kept");
    assert_eq!(pastes(&r), 1, "a retry never pastes");
    let h = r.c.history.as_ref().unwrap().lock().unwrap();
    let v = h.versions(row).unwrap();
    assert_eq!(v.len(), 2, "original + retry");
    assert_eq!(
        v[1].text, "[stub: 1.0 s of audio]",
        "the whole recording again"
    );
    assert!(h.has_audio(row).unwrap(), "can be retried again");
}

#[test]
fn retry_waits_its_turn_and_needs_the_recording() {
    let mut r = with_history(rig(Fake::default(), Prefs::default()));
    assert_eq!(
        retry_and_wait(&mut r, 42),
        format!("retry 42 Err({RETRY_GONE:?})")
    );
    r.fake.log.lock().unwrap().clear();
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    assert_eq!(
        retry_and_wait(&mut r, 1),
        format!("retry 1 Err({RETRY_BUSY:?})")
    );
}

#[test]
fn a_password_field_focused_since_the_start_gets_nothing() {
    let fake = Fake {
        focus: Mutex::new(window(1)),
        ..Fake::default()
    };
    let mut r = rig(fake, Prefs::default());
    dictate_then(&mut r, |f| *f.password.lock().unwrap() = Some(true));
    let log = r.fake.log();
    assert!(!log
        .iter()
        .any(|l| l.starts_with("paste") || l.starts_with("copy")));
    assert!(log.iter().any(|l| l.contains("password field")), "{log:?}");
}

#[test]
fn a_mic_that_dies_mid_dictation_ends_it_with_an_error() {
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::HandsFreeToggle));
    (r.fake.on_error.lock().unwrap().as_ref().unwrap())("Microphone stopped working".into());
    r.pump();
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
    assert!(r
        .fake
        .log()
        .iter()
        .any(|l| l.contains("Microphone stopped working")));
}

// ------------------------------------------------------- debug log

use crate::debug_log::tests::{BrokenSink, MemSink};
use crate::debug_log::{DebugLog, FileSink, Sink};

fn logged(prefs: Prefs, fake: Fake, sink: Box<dyn Sink>, on: bool) -> (Rig, Arc<DebugLog>) {
    logged_with(prefs, fake, sink, on, |c| c)
}

fn logged_with(
    prefs: Prefs,
    fake: Fake,
    sink: Box<dyn Sink>,
    on: bool,
    api: impl FnOnce(Arc<StubCore>) -> Arc<dyn CoreApi>,
) -> (Rig, Arc<DebugLog>) {
    let log = Arc::new(DebugLog::new(sink, on, false));
    let mut r = rig_with(fake, prefs, api);
    r.c = r.c.with_debug_log(log.clone());
    (r, log)
}

fn lines(mem: &MemSink, log: &DebugLog) -> Vec<serde_json::Value> {
    assert!(log.flush(Duration::from_secs(5)));
    mem.0
        .lock()
        .unwrap()
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// Commits with a fixed result (router outcomes without a router).
struct Scripted {
    inner: Arc<StubCore>,
    result: CommitResult,
}

impl CoreApi for Scripted {
    fn start_session(&self, cfg: crate::core_api::SessionConfig) -> Result<(), String> {
        self.inner.start_session(cfg)
    }
    fn push_audio(&self, pcm: &[i16]) {
        self.inner.push_audio(pcm)
    }
    fn set_context(&self, ctx: FieldContext) {
        self.inner.set_context(ctx)
    }
    fn partial(&self) -> Option<String> {
        None
    }
    fn poll(&self) -> crate::core_api::Poll {
        self.inner.poll()
    }
    fn commit(&self) -> CommitResult {
        let _ = self.inner.commit();
        self.result.clone()
    }
    fn cancel(&self) {
        self.inner.cancel()
    }
    fn learn_edit(&self, p: &str, e: &str) -> Vec<crate::core_api::LearnCandidate> {
        self.inner.learn_edit(p, e)
    }
}

#[test]
fn debug_log_off_writes_no_file_and_no_line() {
    let dir = std::env::temp_dir().join(format!(
        "murmur-ctl-debug-off-{}-{}",
        std::process::id(),
        crate::debug_log::now_unix_ms()
    ));
    let path = dir.join("dictations.jsonl");
    let mem = MemSink::default();
    for sink in [
        Box::new(FileSink::new(path.clone())) as Box<dyn Sink>,
        Box::new(mem.clone()),
    ] {
        let (mut r, log) = logged(Prefs::default(), Fake::default(), sink, false);
        dictate_then(&mut r, |_| {});
        assert!(matches!(r.c.machine().phase(), Phase::Pasted { .. }));
        assert!(log.flush(Duration::from_secs(2)));
        assert_eq!(log.stats(), crate::debug_log::Stats::default());
    }
    assert!(!path.exists() && !dir.exists(), "no file when off");
    assert!(mem.0.lock().unwrap().is_empty());
}

#[test]
fn debug_log_on_writes_one_line_per_dictation() {
    let fake = Fake {
        focus: Mutex::new(window(1)),
        ..Fake::default()
    };
    let mem = MemSink::default();
    let (mut r, log) = logged(Prefs::default(), fake, Box::new(mem.clone()), true);
    dictate_then(&mut r, |_| {});
    let l = lines(&mem, &log);
    assert_eq!(l.len(), 1, "{l:?}");
    let e = &l[0];
    assert_eq!(e["kind"], "dictation");
    assert_eq!(e["mode"], "hold");
    assert_eq!(e["insert"]["outcome"], "inserted");
    assert_eq!(e["insert"]["steps"], serde_json::json!(["ctrl_v"]));
    assert_eq!(e["stack"], serde_json::Value::Null);
    assert_eq!(e["target"], "chat.exe");
    assert_eq!(e["raw"], "[stub: 1.0 s of audio]");
    assert_eq!(e["text"], "[stub: 1.0 s of audio]");
    assert_eq!(e["error"], serde_json::Value::Null);
    // D27: slack.exe = work bucket = casual by default; the stub has no LLM.
    assert_eq!(e["style"], "casual");
    assert_eq!(e["llm"], serde_json::Value::Null);
    // 1 s of loud audio up to the release: no trailing silence.
    assert_eq!(e["endpoint_wait_ms"], 0);
    assert!(e["perceived_ms"].is_u64(), "{e}");
    assert!(e["total_ms"].is_u64(), "{e}");
    assert!(e["ts"].as_str().unwrap().ends_with('Z'));
}

#[test]
fn esc_with_the_debug_log_on_never_waits_for_a_stuck_snapshot() {
    let (_hold, rx) = mpsc::channel::<()>();
    let fake = Fake {
        snapshot_gate: Mutex::new(Some(rx)),
        ..Fake::default()
    };
    let mem = MemSink::default();
    let (mut r, log) = logged(Prefs::default(), fake, Box::new(mem.clone()), true);
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 8_000]);
    let (cancels, seen) = (r.core.cancels(), r.fake.log().len());
    let t = std::time::Instant::now();
    r.at(500, Input::Hotkey(HotkeyAction::Cancel));
    // CONTEXT_WAIT is 2 s: well under it means no wait at all.
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    assert!(r.core.cancels() > cancels, "core.cancel() reached");
    assert!(
        r.fake.log()[seen..]
            .iter()
            .any(|l| l.starts_with("overlay")),
        "{:?}",
        r.fake.log()
    );
    let l = lines(&mem, &log);
    assert_eq!(l[0]["insert"]["outcome"], "cancelled", "{l:?}");
}

#[test]
fn style_per_app_override_reaches_the_core_and_the_log() {
    let mut prefs = Prefs::default();
    prefs
        .app_buckets
        .insert("slack".into(), crate::core_api::StyleBucket::Email);
    let mem = MemSink::default();
    let (mut r, log) = logged(prefs, Fake::default(), Box::new(mem.clone()), true);
    dictate_then(&mut r, |_| {});
    let l = lines(&mem, &log);
    assert_eq!(l[0]["style"], "formal", "email bucket");
    let ctx = r.core.last_context().expect("set_context called");
    assert_eq!(ctx.app_category, crate::core_api::StyleBucket::Email);
    assert_eq!(ctx.app_kind, crate::core_api::AppKind::Email);
}

#[test]
fn a_debug_sink_failing_every_write_never_affects_the_paste() {
    for panic in [false, true] {
        let (mut r, log) = logged(
            Prefs::default(),
            Fake::default(),
            Box::new(BrokenSink { panic }),
            true,
        );
        dictate_then(&mut r, |_| {});
        assert!(matches!(r.c.machine().phase(), Phase::Pasted { .. }));
        assert!(r
            .fake
            .log()
            .contains(&"paste [stub: 1.0 s of audio]".to_string()));
        assert!(log.flush(Duration::from_secs(2)));
        assert_eq!(log.stats().write_errors, 1, "counted, not raised");
        // And the next dictation still works.
        r.at(5000, Input::Tick);
        r.at(6000, Input::Hotkey(HotkeyAction::PttDown));
        r.fake.feed_audio(&[1000; 8_000]);
        r.at(7000, Input::Hotkey(HotkeyAction::PttUp));
        r.pump();
        r.pump();
        assert!(r
            .fake
            .log()
            .contains(&"paste [stub: 0.5 s of audio]".to_string()));
    }
}

#[test]
fn debug_log_names_hands_free_and_tap_modes() {
    let mem = MemSink::default();
    let (mut r, log) = logged(
        Prefs::default(),
        Fake::default(),
        Box::new(mem.clone()),
        true,
    );
    // Hands-free key, ended by the endpoint.
    r.at(0, Input::Hotkey(HotkeyAction::HandsFreeToggle));
    r.wait_config(1);
    r.fake.feed_audio(&[1000; 16_000]);
    r.fake.feed_audio(&[0; 32_000]); // 2 s of silence after the speech
    r.core.set_poll(crate::core_api::Poll {
        endpoint_reached: true,
        ..Default::default()
    });
    r.at(3000, Input::Tick);
    r.pump(); // Finish
    r.pump(); // Committed
    r.pump(); // PasteFinished
    r.core.set_poll(crate::core_api::Poll::default());
    r.at(10_000, Input::Tick);
    // Double tap Ctrl+Win: tap, release quickly, tap again = locked.
    r.at(20_000, Input::Hotkey(HotkeyAction::PttDown));
    r.at(20_100, Input::Hotkey(HotkeyAction::PttUp));
    r.at(20_200, Input::Hotkey(HotkeyAction::PttDown));
    r.wait_config(2);
    r.fake.feed_audio(&[0; 16_000]); // silence only: no speech heard
    r.at(22_000, Input::Hotkey(HotkeyAction::PttDown)); // stop
    r.pump();
    r.pump();
    let l = lines(&mem, &log);
    assert_eq!(l.len(), 2, "{l:?}");
    assert_eq!(l[0]["mode"], "handsfree");
    assert_eq!(l[0]["endpoint_wait_ms"], 2000);
    assert_eq!(l[1]["mode"], "tap");
    assert_eq!(l[1]["endpoint_wait_ms"], serde_json::Value::Null);
}

/// A key event the hook delivered at `at_ms`.
fn key_at(action: HotkeyAction, at_ms: u64) -> Input {
    Input::HotkeyAt { action, at_ms }
}

#[test]
fn hook_time_not_handling_time_decides_a_fast_double_tap() {
    // D92: the press opened the mic and kept this thread busy for
    // 700 ms; the tap's release (80 ms) and the second press (200 ms)
    // queued meanwhile. Timed on handling, the release looked like a
    // 700 ms hold: it committed and the second press was lost.
    let mut r = rig(Fake::default(), Prefs::default());
    r.at(0, key_at(HotkeyAction::PttDown, 0));
    r.at(700, key_at(HotkeyAction::PttUp, 80));
    r.at(700, key_at(HotkeyAction::PttDown, 200));
    match r.c.machine().phase() {
        Phase::Listening(l) => {
            assert_eq!(l.mode, crate::dictation::Mode::Locked);
            assert_eq!(l.locked_at, Some(200));
        }
        other => panic!("not locked: {other:?}"),
    }
}

#[test]
fn debug_log_records_server_unreachable_failures() {
    // Server-only: the commit fails, no route ran.
    let mem = MemSink::default();
    let (mut r, log) = logged_with(
        Prefs::default(),
        Fake::default(),
        Box::new(mem.clone()),
        true,
        |core| {
            Arc::new(Scripted {
                inner: core,
                result: CommitResult::failed("Server unreachable (circuit_open)"),
            })
        },
    );
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    // Committed (failed: no paste).
    r.pump();
    // Fallback to this PC after a dropped connection.
    let mut ok = CommitResult::text(CommitStatus::RawTranscript, "hi there", false);
    ok.route = Some(crate::core_api::RouteInfo {
        engine: "local".into(),
        fallback: Some("disconnected".into()),
        rtt_ms: Some(12),
        client_ms: Some(1350),
        ..Default::default()
    });
    ok.timings.asr_ms = 300;
    ok.timings.total_ms = 340;
    ok.timings.audio_ms = 1000;
    ok.timings.wait_ms = 120;
    ok.timings.segments = 3;
    ok.timings.pre_asr_ms = 900;
    let mem2 = MemSink::default();
    let (mut r2, log2) = logged_with(
        Prefs::default(),
        Fake::default(),
        Box::new(mem2.clone()),
        true,
        |core| {
            Arc::new(Scripted {
                inner: core,
                result: ok,
            })
        },
    );
    dictate_then(&mut r2, |_| {});

    let a = lines(&mem, &log);
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!(a[0]["insert"]["outcome"], "error");
    assert_eq!(a[0]["fallback"], "circuit_open");
    assert_eq!(a[0]["error"], "Server unreachable (circuit_open)");
    let b = lines(&mem2, &log2);
    assert_eq!(b[0]["route"], "local");
    assert_eq!(b[0]["fallback"], "disconnected");
    assert_eq!(b[0]["rtt_ms"], 12);
    assert_eq!(b[0]["asr_ms"], 300);
    assert_eq!(b[0]["post_ms"], 40);
    assert_eq!(b[0]["audio_ms"], 1000);
    assert_eq!(b[0]["text"], "hi there");
    // D22 (names shared with Android).
    assert_eq!(b[0]["wait_ms"], 120);
    assert_eq!(b[0]["segments"], 3);
    assert_eq!(b[0]["pre_asr_ms"], 900);
    assert_eq!(b[0]["client_ms"], 1350);
    // A result that did not come through the router: client_ms null,
    // the timings 0 (segmentation off).
    assert_eq!(a[0]["client_ms"], serde_json::Value::Null);
    assert_eq!(a[0]["segments"], 0);
    assert_eq!(a[0]["wait_ms"], 0);
}

#[test]
fn history_rows_record_where_the_speech_ran() {
    let mut ok = CommitResult::text(CommitStatus::RawTranscript, "hi there", false);
    ok.route = Some(crate::core_api::RouteInfo {
        engine: "remote".into(),
        ..Default::default()
    });
    let mut r = rig_with(Fake::default(), Prefs::default(), |core| {
        Arc::new(Scripted {
            inner: core,
            result: ok,
        })
    });
    r.c =
        r.c.with_history(Arc::new(Mutex::new(History::open_in_memory().unwrap())));
    dictate_then(&mut r, |_| {});
    assert_eq!(history_latest(&r).unwrap().route.as_deref(), Some("server"));
    // A bare core reports no route: unknown.
    let mut r = rig(Fake::default(), Prefs::default());
    r.c =
        r.c.with_history(Arc::new(Mutex::new(History::open_in_memory().unwrap())));
    dictate_then(&mut r, |_| {});
    assert_eq!(history_latest(&r).unwrap().route, None);
}

#[test]
fn insights_count_route_and_fixes() {
    let mut ok = CommitResult::text(CommitStatus::Formatted, "Push to GitHub.", false);
    ok.asr_text = "um push to gh".into();
    ok.route = Some(crate::core_api::RouteInfo {
        engine: "cloud".into(),
        ..Default::default()
    });
    let mut prefs = Prefs::default();
    prefs.dictionary.push(crate::core_api::DictEntry {
        word: "gh".into(),
        replacement: Some("GitHub".into()),
        is_snippet: false,
        uses: 0,
    });
    let mut r = rig_with(Fake::default(), prefs, |core| {
        Arc::new(Scripted {
            inner: core,
            result: ok,
        })
    });
    let store = Arc::new(Mutex::new(InsightsStore::in_memory()));
    r.c = r.c.with_insights(store.clone());
    // The disk is slow: the next hotkey doesn't wait for it.
    let (disk, gate) = std::sync::mpsc::channel();
    *r.fake.save_gate.lock().unwrap() = Some(gate);
    dictate_then(&mut r, |_| {});
    assert!(!r.fake.log().contains(&"save_prefs".to_string()));
    disk.send(()).unwrap();
    let today = crate::insights::local_date(history::now_ms());
    let v = store.lock().unwrap().view(today, None);
    assert_eq!(v.routes_7d.cloud, 1);
    assert_eq!(v.routes_7d.unknown, 0);
    assert_eq!((v.fixes.ai, v.fixes.dictionary), (1, 1));
    // D213: the entry's term is in the text: one use, saved.
    assert_eq!(r.c.prefs.read().unwrap().dictionary[0].uses, 1);
    r.fake.wait_for("save_prefs");
}

#[test]
fn history_details_name_the_models_and_a_failed_cleanup() {
    // Speech on this PC, the server's cleanup timed out: the rules' text
    // was used, and the row says so instead of "no AI cleanup".
    let mut r = CommitResult::text(CommitStatus::RawTranscript, "Send it.", false);
    r.fallback_reason = Some("llm_timeout".into());
    r.route = Some(crate::core_api::RouteInfo {
        engine: "local".into(),
        ..Default::default()
    });
    r.llm = Some(murmur_core::cleanup::CleanUsage {
        engine: Some("server".into()),
        model: Some("Example 1.5B".into()),
        ..Default::default()
    });
    let d = result_details(&r, None, None, Some("example-speech".into()));
    assert_eq!(d.stt_model.as_deref(), Some("example-speech"));
    assert_eq!(d.llm_model.as_deref(), Some("Example 1.5B"));
    assert_eq!(d.cleanup.as_deref(), Some("server:llm_timeout"));
    // How long it waited, when the result says.
    r.timings.llm_ms = 4520;
    assert_eq!(
        result_details(&r, None, None, None).cleanup.as_deref(),
        Some("server:llm_timeout:4520")
    );
    r.status = CommitStatus::Formatted;
    assert_eq!(
        result_details(&r, None, None, None).cleanup.as_deref(),
        Some("server:formatted")
    );
    // No AI cleanup step: nothing to record.
    r.status = CommitStatus::RawTranscript;
    r.fallback_reason = None;
    r.llm = None;
    let d = result_details(&r, None, None, None);
    assert_eq!((d.llm_model, d.cleanup), (None, None));
}

#[test]
fn debug_log_records_the_openrouter_fields() {
    // D28: cloud STT + cloud cleanup; and a skipped-clean result is a
    // normal line (llm = llm_skipped_clean, no llm_engine).
    let mut ok = CommitResult::text(CommitStatus::Formatted, "Meet on Wednesday.", false);
    ok.route = Some(crate::core_api::RouteInfo {
        engine: "cloud".into(),
        provider: Some("openrouter".into()),
        model: Some("openai/whisper-large-v3-turbo".into()),
        cost_usd: Some(murmur_core::Usd(0.0001)),
        llm_engine: Some("cloud".into()),
        llm_model: Some("meta-llama/llama-3.3-70b-instruct".into()),
        llm_cost_usd: Some(murmur_core::Usd(0.0007)),
        ..Default::default()
    });
    ok.llm = Some(murmur_core::cleanup::CleanUsage {
        engine: Some("cloud".into()),
        model: Some("meta-llama/llama-3.3-70b-instruct".into()),
        cost_usd: Some(murmur_core::Usd(0.0007)),
        generation_id: Some("gen-1".into()),
        ttft_ms: Some(310),
        ..Default::default()
    });
    let mut skipped = CommitResult::text(CommitStatus::RawTranscript, "Hi there.", false);
    skipped.fallback_reason = Some("llm_skipped_clean".into());
    skipped.route = Some(crate::core_api::RouteInfo {
        engine: "local".into(),
        ..Default::default()
    });
    let mut out = Vec::new();
    for result in [ok, skipped] {
        let mem = MemSink::default();
        let (mut r, log) = logged_with(
            Prefs::default(),
            Fake::default(),
            Box::new(mem.clone()),
            true,
            |core| {
                Arc::new(Scripted {
                    inner: core,
                    result,
                })
            },
        );
        dictate_then(&mut r, |_| {});
        out.push(lines(&mem, &log).remove(0));
    }
    let (c, s) = (&out[0], &out[1]);
    assert_eq!(c["route"], "cloud");
    assert_eq!(c["stt_model"], "openai/whisper-large-v3-turbo");
    assert_eq!(c["stt_cost_usd"], 0.0001);
    assert_eq!(c["llm"], "formatted");
    assert_eq!(c["llm_engine"], "cloud");
    assert_eq!(c["llm_model"], "meta-llama/llama-3.3-70b-instruct");
    assert_eq!(c["llm_cost_usd"], 0.0007);
    assert_eq!(c["llm_ttft_ms"], 310);
    assert_eq!(c["llm_generation_id"], "gen-1");
    assert_eq!(s["llm"], "llm_skipped_clean");
    assert_eq!(s["insert"]["outcome"], "inserted", "a normal result");
    for k in ["llm_engine", "llm_cost_usd", "stt_model", "stt_cost_usd"] {
        assert_eq!(s[k], serde_json::Value::Null, "{k}");
    }
}

/// Keyboard language picked (D37; not the default, D113).
fn kb_prefs() -> Prefs {
    Prefs {
        keyboard_language: true,
        ..Prefs::default()
    }
}

fn keyboard(lang: Option<&str>) -> Fake {
    Fake {
        keyboard: Mutex::new(lang.map(String::from)),
        ..Fake::default()
    }
}

#[test]
fn keyboard_language_forces_the_session_language() {
    // D37: a Hebrew layout in the target window → `he` (the Hebrew route).
    let mut r = rig(keyboard(Some("he")), kb_prefs());
    dictate_then(&mut r, |_| {});
    assert_eq!(r.core.last_config().unwrap().languages, ["he"]);
    // The layout is read at each start.
    *r.fake.keyboard.lock().unwrap() = Some("en".into());
    dictate_then(&mut r, |_| {});
    assert_eq!(r.core.last_config().unwrap().languages, ["en"]);
}

#[test]
fn keyboard_switched_mid_recording_uses_the_stop_language() {
    // D58: the layout at the stop decides; the whole recording is
    // transcribed again in that language and pasted.
    let mem = MemSink::default();
    let (mut r, log) = logged(
        kb_prefs(),
        keyboard(Some("en")),
        Box::new(mem.clone()),
        true,
    );
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    *r.fake.keyboard.lock().unwrap() = Some("he".into());
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump(); // Committed
    r.pump(); // PasteFinished
    assert_eq!(r.core.last_config().unwrap().languages, ["he"]);
    assert_eq!(
        r.core.starts(),
        2,
        "the start session, then the stop-language one"
    );
    assert!(r
        .fake
        .log()
        .contains(&"paste [stub: 1.0 s of audio]".to_string()));
    let line = lines(&mem, &log).remove(0);
    assert_eq!(line["start_language"], "en");
    assert_eq!(line["stop_language"], "he");
    assert_eq!(
        (&line["language"], &line["language_source"]),
        (&"he".into(), &"keyboard".into())
    );
}

#[test]
fn same_keyboard_at_the_stop_transcribes_once() {
    // D58: no change since the start: one session, no re-run.
    let mem = MemSink::default();
    let (mut r, log) = logged(
        kb_prefs(),
        keyboard(Some("he")),
        Box::new(mem.clone()),
        true,
    );
    dictate_then(&mut r, |_| {});
    assert_eq!(r.core.starts(), 1);
    assert_eq!(r.core.last_config().unwrap().languages, ["he"]);
    let line = lines(&mem, &log).remove(0);
    assert_eq!(
        (&line["start_language"], &line["stop_language"]),
        (&"he".into(), &"he".into())
    );
}

#[test]
fn a_hands_free_endpoint_stop_uses_the_stop_language() {
    let prefs = Prefs {
        hands_free_silence_ms: murmur_core::endpoint::RECOMMENDED_SILENCE_MS,
        ..kb_prefs()
    };
    let mut r = rig(keyboard(Some("en")), prefs);
    r.at(0, Input::Hotkey(HotkeyAction::HandsFreeToggle));
    r.wait_config(1);
    r.fake.feed_audio(&[1000; 16_000]);
    *r.fake.keyboard.lock().unwrap() = Some("he".into());
    r.core.set_poll(crate::core_api::Poll {
        endpoint_reached: true,
        ..Default::default()
    });
    r.at(3000, Input::Tick);
    r.pump(); // Finish -> stop + commit
    r.pump(); // Committed
    r.pump(); // PasteFinished
    assert_eq!(r.core.starts(), 2);
    let cfg = r.core.last_config().unwrap();
    assert_eq!(cfg.languages, ["he"]);
    assert_eq!(cfg.endpoint_silence_ms, None, "the replay ends itself");
    assert!(r
        .fake
        .log()
        .iter()
        .any(|l| l.starts_with("paste [stub: 1.0 s")));
}

/// D58: holds the `block_at`-th start until `open`; counts the
/// samples pushed into that session and later ones.
struct GatedStart {
    inner: Arc<StubCore>,
    block_at: usize,
    entered: Arc<AtomicBool>,
    open: Arc<AtomicBool>,
    pushed_after: Arc<AtomicU64>,
}

impl CoreApi for GatedStart {
    fn start_session(&self, cfg: crate::core_api::SessionConfig) -> Result<(), String> {
        if self.inner.starts() + 1 == self.block_at {
            self.entered.store(true, Ordering::SeqCst);
            while !self.open.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.inner.start_session(cfg)
    }
    fn push_audio(&self, pcm: &[i16]) {
        if self.inner.starts() >= self.block_at {
            self.pushed_after
                .fetch_add(pcm.len() as u64, Ordering::SeqCst);
        }
        self.inner.push_audio(pcm)
    }
    fn set_context(&self, ctx: FieldContext) {
        self.inner.set_context(ctx)
    }
    fn partial(&self) -> Option<String> {
        None
    }
    fn poll(&self) -> crate::core_api::Poll {
        self.inner.poll()
    }
    fn commit(&self) -> CommitResult {
        self.inner.commit()
    }
    fn cancel(&self) {
        self.inner.cancel()
    }
    fn learn_edit(&self, p: &str, e: &str) -> Vec<crate::core_api::LearnCandidate> {
        self.inner.learn_edit(p, e)
    }
}

#[test]
fn esc_during_the_rerun_stops_it_and_nothing_reaches_the_next_dictation() {
    let entered = Arc::new(AtomicBool::new(false));
    let open = Arc::new(AtomicBool::new(false));
    let pushed_after = Arc::new(AtomicU64::new(0));
    let (e, o, p) = (entered.clone(), open.clone(), pushed_after.clone());
    let mut r = rig_with(keyboard(Some("en")), kb_prefs(), move |inner| {
        Arc::new(GatedStart {
            inner,
            block_at: 2,
            entered: e,
            open: o,
            pushed_after: p,
        })
    });
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    *r.fake.keyboard.lock().unwrap() = Some("he".into());
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    for _ in 0..1000 {
        if entered.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(entered.load(Ordering::SeqCst), "the re-run started");
    r.at(1100, Input::Hotkey(HotkeyAction::Cancel));
    open.store(true, Ordering::SeqCst);
    r.pump(); // the re-run's Committed (cancelled; ignored)
    assert_eq!(pushed_after.load(Ordering::SeqCst), 0, "no replayed audio");
    assert!(!r.fake.log().iter().any(|l| l.starts_with("paste")));
    // The next dictation gets only its own second of audio.
    r.at(5000, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(6000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump(); // Committed
    r.pump(); // PasteFinished
    assert_eq!(pushed_after.load(Ordering::SeqCst), 16_000);
    assert!(r
        .fake
        .log()
        .contains(&"paste [stub: 1.0 s of audio]".to_string()));
}

/// `cancelled` turns true at its `n`-th check (1 = before the start).
fn cancelled_at(n: usize) -> impl Fn() -> bool {
    let calls = std::cell::Cell::new(0);
    move || {
        calls.set(calls.get() + 1);
        calls.get() >= n
    }
}

#[test]
fn a_replay_cancelled_after_its_last_chunk_does_not_commit() {
    // D58: the check before the commit (Android does the same).
    let core = StubCore::new();
    let r = replay_recording(
        &core,
        Default::default(),
        None,
        &[1000; 1600],
        &cancelled_at(3),
    );
    assert_eq!(r.unwrap_err(), "cancelled");
    assert_eq!(core.cancels(), 1);
}

#[test]
fn an_empty_replay_checks_cancel_before_committing() {
    let core = StubCore::new();
    let r = replay_recording(&core, Default::default(), None, &[], &cancelled_at(2));
    assert_eq!(r.unwrap_err(), "cancelled");
    assert_eq!((core.starts(), core.cancels()), (1, 1));
}

#[test]
fn a_rerun_whose_budget_ran_out_before_it_started_fails_as_a_timeout() {
    // D58: the dictation's start holds the re-run back past
    // its budget: the usual timeout, and no re-run session.
    let entered = Arc::new(AtomicBool::new(false));
    let open = Arc::new(AtomicBool::new(false));
    let pushed_after = Arc::new(AtomicU64::new(0));
    let (e, o, p) = (entered.clone(), open.clone(), pushed_after.clone());
    let mut r = rig_with(keyboard(Some("en")), kb_prefs(), move |inner| {
        Arc::new(GatedStart {
            inner,
            block_at: 1,
            entered: e,
            open: o,
            pushed_after: p,
        })
    });
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    *r.fake.keyboard.lock().unwrap() = Some("he".into());
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    let budget = r.c.machine().policy().rerun_timeout_ms;
    r.at(1000 + budget, Input::Tick);
    assert!(r
        .fake
        .log()
        .contains(&r#"overlay Error { message: "Transcription timed out" }"#.to_string()));
    open.store(true, Ordering::SeqCst);
    r.pump(); // the late Committed (ignored)
    assert_eq!(r.core.starts(), 1, "no re-run session");
    assert_eq!(pushed_after.load(Ordering::SeqCst), 0);
    assert!(!r.fake.log().iter().any(|l| l.starts_with("paste")));
}

#[test]
fn keyboard_language_off_never_rereads_at_the_stop() {
    let prefs = Prefs {
        keyboard_language: false,
        languages: vec!["en".into()],
        ..Prefs::default()
    };
    let mut r = rig(keyboard(Some("en")), prefs);
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    *r.fake.keyboard.lock().unwrap() = Some("he".into());
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump();
    r.pump();
    assert_eq!(r.core.starts(), 1);
    assert_eq!(r.core.last_config().unwrap().languages, ["en"]);
}

#[test]
fn a_fresh_install_is_automatic_whatever_the_layout() {
    // D113: no forced language, so language ID (D34) decides, Hebrew included.
    let mut r = rig(keyboard(Some("he")), Prefs::default());
    dictate_then(&mut r, |_| {});
    assert!(r.core.last_config().unwrap().languages.is_empty());
}

#[test]
fn unknown_layout_or_option_off_keeps_todays_languages() {
    let mut r = rig(keyboard(None), kb_prefs());
    dictate_then(&mut r, |_| {});
    assert!(
        r.core.last_config().unwrap().languages.is_empty(),
        "auto-detect"
    );
    let prefs = Prefs {
        keyboard_language: false,
        languages: vec!["de".into()],
        ..Prefs::default()
    };
    let mut r = rig(keyboard(Some("he")), prefs);
    dictate_then(&mut r, |_| {});
    assert_eq!(r.core.last_config().unwrap().languages, ["de"]);
}

#[test]
fn debug_line_names_the_language_and_its_source() {
    let mut out = Vec::new();
    for (kb, on) in [(Some("he"), true), (None, true), (Some("he"), false)] {
        let mem = MemSink::default();
        let prefs = Prefs {
            keyboard_language: on,
            languages: if on { vec![] } else { vec!["en".into()] },
            ..Prefs::default()
        };
        let (mut r, log) = logged(prefs, keyboard(kb), Box::new(mem.clone()), true);
        dictate_then(&mut r, |_| {});
        out.push(lines(&mem, &log).remove(0));
    }
    assert_eq!(
        (&out[0]["language"], &out[0]["language_source"]),
        (&"he".into(), &"keyboard".into())
    );
    assert_eq!(
        (&out[1]["language"], &out[1]["language_source"]),
        (&serde_json::Value::Null, &"auto".into())
    );
    assert_eq!(
        (&out[2]["language"], &out[2]["language_source"]),
        (&"en".into(), &"fixed".into())
    );
}

/// One dictation whose commit returns `result`, `password` set before
/// the paste; the debug line.
fn logged_line(result: CommitResult, password: bool) -> serde_json::Value {
    let mem = MemSink::default();
    let (mut r, log) = logged_with(
        Prefs::default(),
        Fake {
            focus: Mutex::new(window(1)),
            ..Fake::default()
        },
        Box::new(mem.clone()),
        true,
        |core| {
            Arc::new(Scripted {
                inner: core,
                result,
            })
        },
    );
    dictate_then(&mut r, |f| {
        if password {
            *f.password.lock().unwrap() = Some(true)
        }
    });
    lines(&mem, &log).remove(0)
}

fn fallen_back_cloud_cleanup() -> CommitResult {
    let mut r = CommitResult::text(
        CommitStatus::Formatted,
        "The demo is on Thursday at 3.",
        false,
    );
    r.route = Some(crate::core_api::RouteInfo {
        engine: "local".into(),
        cleanup_route: Some("local".into()),
        cloud_fallback: Some("llm_timeout".into()),
        fallback_detail: Some("no answer within 5000 ms".into()),
        ..Default::default()
    });
    r
}

#[test]
fn debug_log_records_why_ai_cleanup_fell_back() {
    // D59: no rejected answer field.
    let l = logged_line(fallen_back_cloud_cleanup(), false);
    assert_eq!(l["cloud_fallback"], "llm_timeout");
    assert_eq!(l["guard_detail"], "no answer within 5000 ms");
    assert!(l.get("rejected_text").is_none(), "{l}");
    // Accepted / no cloud cleanup: null.
    let ok = CommitResult::text(CommitStatus::Formatted, "Hi there.", false);
    let l = logged_line(ok, false);
    assert_eq!(l["guard_detail"], serde_json::Value::Null);
}

#[test]
fn debug_log_redacts_the_fallback_detail_for_password_fields() {
    let l = logged_line(fallen_back_cloud_cleanup(), true);
    assert_eq!(l["insert"]["outcome"], "target_protected");
    assert_eq!(l["guard_detail"], crate::debug_log::REDACTED);
    assert!(!l.to_string().contains("5000"), "{l}");
}

#[test]
fn debug_log_falls_back_to_the_live_route_when_the_commit_has_none() {
    use crate::core_api::SessionRoute;
    use murmur_router::EngineKind;
    let mem = MemSink::default();
    let (mut r, log) = logged_with(
        Prefs::default(),
        Fake::default(),
        Box::new(mem.clone()),
        true,
        |core| {
            Arc::new(Scripted {
                inner: core,
                result: CommitResult::failed("all routes failed"),
            })
        },
    );
    r.core.set_poll(crate::core_api::Poll {
        route: Some(SessionRoute {
            engine: EngineKind::Local,
            fallback: Some("connect_failed".into()),
            ..Default::default()
        }),
        ..Default::default()
    });
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.wait_config(1);
    r.at(100, Input::Tick);
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump();
    let l = lines(&mem, &log);
    assert_eq!(l[0]["route"], "local");
    assert_eq!(l[0]["fallback"], "connect_failed");
}

#[test]
fn debug_log_redacts_password_fields() {
    let fake = Fake {
        focus: Mutex::new(window(1)),
        ..Fake::default()
    };
    let mem = MemSink::default();
    let (mut r, log) = logged(Prefs::default(), fake, Box::new(mem.clone()), true);
    dictate_then(&mut r, |f| *f.password.lock().unwrap() = Some(true));
    let l = lines(&mem, &log);
    assert_eq!(l.len(), 1);
    assert_eq!(l[0]["target"], crate::debug_log::REDACTED);
    assert_eq!(l[0]["raw"], crate::debug_log::REDACTED);
    assert_eq!(l[0]["text"], crate::debug_log::REDACTED);
    assert_eq!(l[0]["insert"]["outcome"], "target_protected");
    assert_eq!(l[0]["insert"]["steps"], serde_json::json!([]));
}

#[test]
fn debug_log_records_cancels_and_start_failures_once() {
    let mem = MemSink::default();
    let (mut r, log) = logged(
        Prefs::default(),
        Fake::default(),
        Box::new(mem.clone()),
        true,
    );
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::Cancel));
    let fake = Fake {
        fail_capture: true,
        ..Fake::default()
    };
    let mem2 = MemSink::default();
    let (mut r2, log2) = logged(Prefs::default(), fake, Box::new(mem2.clone()), true);
    r2.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r2.pump(); // StartFailed
    let a = lines(&mem, &log);
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!(a[0]["insert"]["outcome"], "cancelled");
    let b = lines(&mem2, &log2);
    assert_eq!(b.len(), 1, "{b:?}");
    assert_eq!(b[0]["insert"]["outcome"], "start_failed");
    assert_eq!(b[0]["error"], "no mic");
    // No result: the D22 timing fields are null, not 0.
    for k in ["wait_ms", "segments", "pre_asr_ms", "client_ms"] {
        assert_eq!(b[0][k], serde_json::Value::Null, "{k}");
    }
}

#[test]
fn debug_log_records_a_processing_timeout() {
    struct Hang(Arc<StubCore>);
    impl CoreApi for Hang {
        fn start_session(&self, c: crate::core_api::SessionConfig) -> Result<(), String> {
            self.0.start_session(c)
        }
        fn push_audio(&self, p: &[i16]) {
            self.0.push_audio(p)
        }
        fn set_context(&self, c: FieldContext) {
            self.0.set_context(c)
        }
        fn partial(&self) -> Option<String> {
            None
        }
        fn commit(&self) -> CommitResult {
            std::thread::sleep(Duration::from_millis(300));
            CommitResult::failed(crate::core_api::CANCELLED)
        }
        fn cancel(&self) {}
        fn learn_edit(&self, _: &str, _: &str) -> Vec<crate::core_api::LearnCandidate> {
            Vec::new()
        }
    }
    let mem = MemSink::default();
    let (mut r, log) = logged_with(
        Prefs::default(),
        Fake::default(),
        Box::new(mem.clone()),
        true,
        |c| Arc::new(Hang(c)),
    );
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Hotkey(HotkeyAction::PttUp));
    r.at(100_000, Input::Tick); // past the processing timeout
    r.pump(); // the late Committed: ignored
    let l = lines(&mem, &log);
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0]["insert"]["outcome"], "timeout");
}

#[test]
fn a_cleanup_timeout_shows_its_hint_once_after_the_paste() {
    let mut timed_out = CommitResult::text(CommitStatus::RawTranscript, "Send it.", false);
    timed_out.fallback_reason = Some("llm_timeout".into());
    let scripted = |result: CommitResult| {
        move |core| -> Arc<dyn CoreApi> {
            Arc::new(Scripted {
                inner: core,
                result,
            })
        }
    };
    let mut r = rig_with(
        Fake::default(),
        Prefs::default(),
        scripted(timed_out.clone()),
    );
    dictate_then(&mut r, |_| {});
    let log = r.fake.log();
    let paste = log
        .iter()
        .position(|l| l == "paste Send it.")
        .expect("pasted");
    let hint = log
        .iter()
        .position(|l| l.contains("Notice") && l.contains(CLEANUP_TIMED_OUT_HINT))
        .unwrap_or_else(|| panic!("{log:?}"));
    assert!(paste < hint, "{log:?}");
    r.fake.wait_for("save_prefs");
    assert!(r.c.prefs.read().unwrap().cleanup_timeout_hinted);
    // Once only.
    r.fake.log.lock().unwrap().clear();
    r.at(5000, Input::Hotkey(HotkeyAction::PttDown));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(6000, Input::Hotkey(HotkeyAction::PttUp));
    r.pump();
    r.pump();
    let log = r.fake.log();
    assert!(log.contains(&"paste Send it.".to_string()), "{log:?}");
    assert!(!log.iter().any(|l| l.contains("Notice")), "{log:?}");
    // Any other failure without an engine named: no hint.
    let mut other = timed_out;
    other.fallback_reason = Some("llm_error: provider_error".into());
    let mut r = rig_with(Fake::default(), Prefs::default(), scripted(other.clone()));
    dictate_then(&mut r, |_| {});
    assert!(!r.fake.log().iter().any(|l| l.contains("Notice")));
    assert!(!r.c.prefs.read().unwrap().cleanup_timeout_hinted);
    // D167: the engine that failed is named, every time.
    other.fallback_engine = Some("server".into());
    let mut r = rig_with(Fake::default(), Prefs::default(), scripted(other));
    dictate_then(&mut r, |_| {});
    let want = crate::dictation::cleanup_failed_hint("server");
    assert_eq!(want, "AI cleanup: the Murmur server failed — rules only");
    let log = r.fake.log();
    assert!(
        log.iter()
            .any(|l| l.contains("Notice") && l.contains(&want)),
        "{log:?}"
    );
    assert!(!r.c.prefs.read().unwrap().cleanup_timeout_hinted);
}

#[test]
fn the_processing_limit_follows_give_up_after() {
    let prefs = Prefs {
        llm_timeout_ms: 15_000,
        ..Prefs::default()
    };
    let mut r = rig(Fake::default(), prefs);
    r.at(0, Input::Tick);
    assert_eq!(r.c.machine().policy().processing_timeout_ms, 71_000);
    r.c.prefs.write().unwrap().llm_timeout_ms = 3000;
    r.at(10, Input::Tick);
    assert_eq!(r.c.machine().policy().processing_timeout_ms, 35_000);
}

// ------------------------------------------------------- local API dictate (D205)

#[derive(Default)]
struct ApiReply {
    partials: Mutex<Vec<String>>,
    done: Mutex<Vec<Result<String, crate::local_api::ApiError>>>,
    gone: AtomicBool,
}

impl crate::local_api::dictate::Reply for ApiReply {
    fn partial(&self, text: &str) {
        self.partials.lock().unwrap().push(text.into());
    }
    fn done(&self, r: Result<String, crate::local_api::ApiError>) {
        self.done.lock().unwrap().push(r);
    }
    fn gone(&self) -> bool {
        self.gone.load(Ordering::SeqCst)
    }
}

impl ApiReply {
    fn ended(&self) -> Vec<Result<String, (u16, &'static str)>> {
        self.done
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.clone().map_err(|e| (e.status, e.code)))
            .collect()
    }
}

fn api_call(reply: &Arc<ApiReply>, stream: bool) -> Input {
    Input::ApiDictate(crate::local_api::dictate::Call {
        app: "Notes helper".into(),
        language: Some("en".into()),
        stream,
        reply: reply.clone(),
    })
}

/// An app's dictation, with History, Insights and the learn watch wired.
fn api_rig(prefs: Prefs) -> Rig {
    let mut r = rig(Fake::default(), prefs);
    r.c =
        r.c.with_history(Arc::new(Mutex::new(History::open_in_memory().unwrap())));
    r
}

fn assert_nothing_kept(r: &Rig) {
    let log = r.fake.log();
    assert!(
        !log.iter()
            .any(|l| l.starts_with("paste") || l.starts_with("copy") || l == "field_reader"),
        "{log:?}"
    );
    assert!(history_latest(r).is_none(), "never in History");
    assert!(
        r.c.shared.last_text.lock().unwrap().is_none(),
        "not paste-last's"
    );
}

#[test]
fn an_api_dictation_returns_its_text_and_pastes_and_keeps_nothing() {
    let mut r = api_rig(Prefs::default());
    let reply = Arc::new(ApiReply::default());
    r.at(0, api_call(&reply, false));
    assert!(r.c.dictating_flag().load(Ordering::SeqCst));
    let cfg = r.wait_config(1);
    assert_eq!(cfg.languages, vec!["en".to_string()]);
    assert_eq!(cfg.partial_interval_ms, None, "no stream, no live preview");
    r.fake.feed_audio(&[1000; 16_000]);
    // The user's own dictation key ends it: the text goes to the app.
    r.at(1000, Input::Hotkey(HotkeyAction::PttDown));
    r.pump(); // Committed
    r.at(1100, Input::Hotkey(HotkeyAction::PttUp));
    assert_eq!(
        reply.ended(),
        vec![Ok("[stub: 1.0 s of audio]".to_string())]
    );
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    assert!(!r.c.dictating_flag().load(Ordering::SeqCst));
    r.drain();
    assert_eq!(
        r.fake.log(),
        vec![
            "play Start",
            "duck",
            "api_app Notes helper",
            "capture start",
            "overlay ActiveLocked",
            "capture stop",
            "unduck",
            "play Stop",
            "overlay Processing",
            "overlay Resting",
        ]
    );
    assert_nothing_kept(&r);
    // No screen read: the default context (the Other style group).
    assert_eq!(r.core.last_context(), None);
}

#[test]
fn esc_cancels_an_api_dictation() {
    let mut r = api_rig(Prefs::default());
    let reply = Arc::new(ApiReply::default());
    r.at(0, api_call(&reply, false));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(500, Input::Hotkey(HotkeyAction::Cancel));
    assert_eq!(reply.ended(), vec![Err((409, "cancelled"))]);
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    // Esc while it is being transcribed too.
    let reply = Arc::new(ApiReply::default());
    r.at(1000, api_call(&reply, false));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(2000, Input::Finish);
    r.at(2100, Input::Hotkey(HotkeyAction::Cancel));
    r.drain();
    assert_eq!(reply.ended(), vec![Err((409, "cancelled"))]);
    assert_nothing_kept(&r);
}

#[test]
fn an_app_is_busy_while_the_user_dictates() {
    let mut r = api_rig(Prefs::default());
    r.at(0, Input::Hotkey(HotkeyAction::PttDown));
    let reply = Arc::new(ApiReply::default());
    r.at(100, api_call(&reply, false));
    assert_eq!(reply.ended(), vec![Err((503, "busy"))]);
    assert!(
        matches!(r.c.machine().phase(), Phase::Listening(l) if l.mode == crate::dictation::Mode::Ptt)
    );
}

/// The hang-up is acted on in the same turn (no queued Esc that could
/// reach the user's next dictation), while recording or transcribing.
#[test]
fn hanging_up_cancels_an_api_dictation_once() {
    let mut r = api_rig(Prefs::default());
    let reply = Arc::new(ApiReply::default());
    r.at(0, api_call(&reply, false));
    r.fake.feed_audio(&[1000; 8_000]);
    reply.gone.store(true, Ordering::SeqCst);
    r.at(500, Input::Tick);
    assert_eq!(reply.ended(), vec![Err((409, "cancelled"))]);
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    assert!(r.fake.log().contains(&"capture stop".to_string()));
    assert!(r.rx.try_recv().is_err(), "no Esc queued");
    // The user's own dictation right after is untouched by later ticks.
    r.at(600, Input::Hotkey(HotkeyAction::PttDown));
    r.at(700, Input::Tick);
    r.at(800, Input::Tick);
    assert!(matches!(r.c.machine().phase(), Phase::Listening(_)));
    assert_eq!(reply.ended().len(), 1);
}

#[test]
fn hanging_up_while_transcribing_cancels_the_session() {
    let mut r = api_rig(Prefs::default());
    let reply = Arc::new(ApiReply::default());
    r.at(0, api_call(&reply, false));
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Finish);
    assert!(matches!(r.c.machine().phase(), Phase::Processing { .. }));
    let cancels = r.core.cancels();
    reply.gone.store(true, Ordering::SeqCst);
    r.at(1100, Input::Tick);
    assert_eq!(r.c.machine().phase(), &Phase::Idle);
    assert!(r.core.cancels() > cancels, "the session is cancelled");
    r.drain(); // a late commit is dropped
    assert_eq!(reply.ended(), vec![Err((409, "cancelled"))]);
    assert_nothing_kept(&r);
}

/// The engine's own error (it may name a server) stays on the user's bar.
struct FailingCommit(Arc<StubCore>);

impl CoreApi for FailingCommit {
    fn start_session(&self, cfg: crate::core_api::SessionConfig) -> Result<(), String> {
        self.0.start_session(cfg)
    }
    fn push_audio(&self, pcm: &[i16]) {
        self.0.push_audio(pcm)
    }
    fn set_context(&self, ctx: FieldContext) {
        self.0.set_context(ctx)
    }
    fn partial(&self) -> Option<String> {
        None
    }
    fn poll(&self) -> crate::core_api::Poll {
        self.0.poll()
    }
    fn commit(&self) -> CommitResult {
        CommitResult::failed("server http://box.example:7313 unreachable")
    }
    fn cancel(&self) {
        self.0.cancel()
    }
    fn learn_edit(&self, p: &str, e: &str) -> Vec<crate::core_api::LearnCandidate> {
        self.0.learn_edit(p, e)
    }
}

#[test]
fn an_engine_failure_reaches_the_app_without_its_details() {
    let mut r = rig_with(Fake::default(), Prefs::default(), |c| {
        Arc::new(FailingCommit(c))
    });
    let reply = Arc::new(ApiReply::default());
    r.at(0, api_call(&reply, false));
    r.wait_config(1);
    r.fake.feed_audio(&[1000; 16_000]);
    r.at(1000, Input::Finish);
    r.pump(); // Committed
    let done = reply.done.lock().unwrap().clone();
    let e = done[0].clone().unwrap_err();
    assert_eq!((e.status, e.code), (502, "engine_failed"));
    assert_eq!(e.message, "Speech to text failed");
    assert!(
        r.fake.log().iter().any(|l| l.contains("box.example")),
        "the bar says why"
    );
}

/// Silence (the user's hands-free setting) ends it; with `stream` the live
/// partials go to the app.
#[test]
fn silence_ends_an_api_dictation_and_partials_stream() {
    let p = Prefs {
        hands_free_silence_ms: murmur_core::endpoint::RECOMMENDED_SILENCE_MS,
        ..Prefs::default()
    };
    let mut r = api_rig(p);
    let reply = Arc::new(ApiReply::default());
    r.at(0, api_call(&reply, true));
    let cfg = r.wait_config(1);
    assert_eq!(cfg.endpoint_silence_ms, Some(1500));
    assert!(
        cfg.partial_interval_ms.is_some(),
        "stream asks for partials"
    );
    r.fake.feed_audio(&[1000; 16_000]);
    r.core.set_poll(crate::core_api::Poll {
        partial: Some("ship it on friday ".into()),
        endpoint_reached: true,
        ..Default::default()
    });
    r.at(3000, Input::Tick);
    r.pump(); // Finish
    r.pump(); // Committed
    assert_eq!(*reply.partials.lock().unwrap(), ["ship it on friday"]);
    assert_eq!(
        reply.ended(),
        vec![Ok("[stub: 1.0 s of audio]".to_string())]
    );
    assert_nothing_kept(&r);
}

/// A mic that dies: the app gets the error, and (unlike a dictation, D171)
/// no History row keeps the recording.
#[test]
fn a_failed_api_dictation_says_why_and_keeps_nothing() {
    let mut r = api_rig(Prefs::default());
    let reply = Arc::new(ApiReply::default());
    r.at(0, api_call(&reply, false));
    r.fake.feed_audio(&[1000; 16_000]);
    (r.fake.on_error.lock().unwrap().as_ref().unwrap())("Microphone stopped working".into());
    r.pump();
    assert_eq!(reply.ended(), vec![Err((503, "mic_unavailable"))]);
    assert!(matches!(r.c.machine().phase(), Phase::Error { .. }));
    assert_nothing_kept(&r);
}
