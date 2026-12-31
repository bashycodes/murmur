//! Orchestrator: runs the dictation machine and executes its effects
//! against a [`Platform`] (OS side) and a [`CoreApi`] (murmur-core side).
//!
//! Platform-independent so the whole hotkey → capture → commit → paste
//! loop is integration-tested on Linux with fakes. Slow work (commit, paste,
//! UIA snapshot) runs on short-lived worker threads and reports back through
//! the same input channel, so the loop itself never blocks.

use crate::action_run::{Dictated, PasteJob, Runner};
use crate::audio::LevelMeter;
use crate::context::{build_field_context, RawSnapshot};
use crate::core_api::{to_outcome, CommitResult, CommitStatus, CoreApi, FieldContext, PasteKey};
use crate::debug_log::{outcome, DebugLog, Entry, Insert, SilenceTracker};
use crate::dictation::{
    Dictation, Effect, Input, Mode, OverlayState, Phase, SessionId, Sound, CLEANUP_TIMED_OUT_HINT,
};
use crate::history::{self, History};
use crate::hotkeys::HotkeyAction;
use crate::insights::InsightsStore;
use crate::learn::{self, Anchors, EditWatch, FieldReader, Read};
use crate::prefs::Prefs;
use crate::recent_apps::RecentAppStore;
use crate::suggestions::SuggestionStore;
use murmur_core::command::CommandOutput;
use murmur_core::engines::{Engine, Function};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

mod command;
mod debug_entry;
mod read_aloud;
mod rerun;
mod retry;
#[cfg(test)]
mod tests;
mod text_jobs;
pub use command::*;
pub use debug_entry::*;
use read_aloud::*;
use rerun::*;
pub use retry::*;
pub use text_jobs::*;

pub type AudioSink = Box<dyn FnMut(&[i16]) + Send + 'static>;
/// Reports a capture stream that failed mid-dictation.
pub type CaptureError = Box<dyn Fn(String) + Send + Sync>;
/// D105: POSTs a JSON body to a webhook URL, with a key header when the plugin
/// has one (`webhook::post`; tests fake it):
/// a voice action's webhook sink.
pub type WebhookSend = Arc<
    dyn Fn(&str, &str, Option<(&str, &str)>) -> Result<u16, crate::webhook::Failure> + Send + Sync,
>;
/// Runs a voice action's script with the envelope on stdin and extra env
/// (`action_script::run`; tests fake it).
pub type ScriptRun = Arc<
    dyn Fn(&std::path::Path, &str, &[(&str, &str)]) -> Result<crate::action_script::Run, String>
        + Send
        + Sync,
>;

/// Everything OS-specific the controller needs.
pub trait Platform: Send + Sync + 'static {
    fn play(&self, s: Sound);
    fn duck(&self);
    fn unduck(&self);
    /// Blocking but bounded (UIA with timeout). Called on a worker thread.
    fn snapshot_context(&self) -> Option<RawSnapshot>;
    fn start_capture(&self, device: Option<String>, sink: AudioSink) -> Result<(), String>;
    /// `start_capture` that reports a stream failure mid-capture (mic
    /// unplugged) through `on_error`. Default: errors are not reported.
    fn start_capture_reporting(
        &self,
        device: Option<String>,
        sink: AudioSink,
        on_error: CaptureError,
    ) -> Result<(), String> {
        let _ = on_error;
        self.start_capture(device, sink)
    }
    fn stop_capture(&self);
    /// Blocking (clipboard restore delay). Called on a worker thread.
    fn paste(&self, text: &str, prefs: &Prefs) -> Result<(), String>;
    fn overlay(&self, st: &OverlayState);
    fn level(&self, level: f32);
    fn max_duration_warning(&self, remaining_ms: u64);
    /// Live partial transcript above the pill (`""` = hide).
    fn preview(&self, _text: &str) {}
    /// D205: the app an API dictation's text goes to (the key's name),
    /// shown on the bar while it records.
    fn api_app(&self, _name: &str) {}
    /// "Transcribing via …" while recording/processing (`None` = hide).
    fn live_route(&self, _label: Option<&crate::core_api::LiveRouteLabel>) {}
    /// Press Tab or Enter (paste plan keys; Enter = spoken "press
    /// enter"). Worker thread.
    fn send_key(&self, _key: PasteKey) -> Result<(), String> {
        Ok(())
    }
    /// Plain clipboard copy ("copy last transcript"). Worker thread.
    fn copy_text(&self, _text: &str) -> Result<(), String> {
        Err("clipboard not available".into())
    }
    /// A reader bound to the control focused right now (learn-from-edits),
    /// `None` when it can't be read (no text pattern, password field).
    /// Called and used on the watch thread.
    fn field_reader(&self) -> Option<Box<dyn FieldReader>> {
        None
    }
    /// The foreground window now (S13 paste target). Cheap; any thread.
    fn focus_target(&self) -> Option<crate::paste::FocusTarget> {
        None
    }
    /// Is the focused control a password field? (`None` = unknown.)
    /// Bounded (UIA with a timeout); worker thread.
    fn focused_is_password(&self) -> Option<bool> {
        None
    }
    /// Wait (bounded) until the shortcut's modifiers are physically up
    /// before a shortcut-triggered paste (paste-last, C13).
    fn wait_shortcut_released(&self) {}
    /// A history row was added or changed (the History tab refreshes).
    fn history_changed(&self) {}
    /// The Insights counts changed (the Insights tab refreshes).
    fn insights_changed(&self) {}
    /// Write the shared prefs to disk as they are now (a flag the
    /// controller set). Any thread.
    fn save_prefs(&self) {}
    /// New dictionary suggestions are waiting (`pending` in total).
    fn suggestions_changed(&self, _pending: usize) {}
    /// The Scratchpad shortcut: show (or create) the Scratchpad window.
    fn open_scratchpad(&self) {}
    /// The Meeting shortcut: start or stop recording a meeting (D45). Must
    /// not block (the shell does the work on its own thread); dictation is
    /// untouched either way.
    fn toggle_meeting(&self) {}
    /// The New-note shortcut: create a note and show it in the Scratchpad
    /// window. `true` once that window is in front (so a dictation started
    /// now pastes into it; S13 only pastes into the start window).
    fn open_new_note(&self) -> bool {
        false
    }
    /// Command Mode: the text selected in the focused control right now.
    /// `Ok(None)` = nothing selected (speak-to-generate), `Err` = it could
    /// not be read (the command then fails and touches nothing). Windows:
    /// UI Automation, else a Ctrl+C with the clipboard saved and
    /// restored. Blocking (bounded); worker thread, after the chord is up.
    fn capture_selection(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// D190: text is selected in the focused control now, by UI
    /// Automation alone (a plugin's keys are still down, so no Ctrl+C),
    /// bounded (a few hundred ms). Worker thread.
    fn selection_seen(&self) -> bool {
        false
    }
    /// A history retry ended: `Ok` = row `row` holds a new version, `Err`
    /// = why not (shown on Home). Any thread.
    fn retry_finished(&self, _row: i64, _result: &Result<(), String>) {}
    /// Voice action `action` ran (a held shortcut or an editor Test run): each
    /// step's result for the editor's Test run. `retry` = one step again,
    /// which replaces that step's row; `spoken` = the held shortcut ran it
    /// (else a typed test). Any thread.
    fn action_steps(
        &self,
        _action: &str,
        _steps: &[crate::voice_actions::StepResult],
        _retry: bool,
        _spoken: bool,
    ) {
    }
    /// A plugin's pop-up output (D135): show `text` in its window. Any thread.
    fn show_popup(&self, _text: &str) {}
    /// D37: the language of the foreground window's keyboard layout
    /// (`he`, `en`, …), `None` when unknown. Cheap; any thread.
    fn keyboard_language(&self) -> Option<String> {
        None
    }
    /// D90: the languages of the installed keyboard layouts, in order
    /// (the automatic translation target is the other one). Cheap.
    fn keyboard_languages(&self) -> Vec<String> {
        Vec::new()
    }
    /// D90: show an engine badge (and its notice) on the Murmur bar, as
    /// the router does after a dictation (`dictation:route`).
    fn engine_badge(&self, _badge: &crate::router_adapter::Badge) {}
    /// Read aloud: speak `text` with `voice` (an installed voice's id),
    /// else the system voice for BCP-47 `lang` (`""` or no such voice =
    /// the default one), at speaking rate `rate` (1.0 = normal,
    /// [`crate::tts::speaking_rate`]). Returns at once; `started` runs
    /// when its audio begins to play (after synthesis), `done` when it
    /// ended or failed (maybe also after `stop_speech`).
    fn speak(
        &self,
        _text: &str,
        _lang: &str,
        _voice: &str,
        _rate: f64,
        _started: SpeechStarted,
        done: SpeechDone,
    ) {
        done(Err("Read aloud is not available".into()));
    }
    /// Read aloud: play `audio` (MP3 from the user's own AI server) like
    /// `speak` plays the system voice: Pause / Resume / Stop reach it.
    fn play_audio(&self, _audio: Vec<u8>, _started: SpeechStarted, done: SpeechDone) {
        done(Err("Read aloud is not available".into()));
    }
    /// Read aloud: the installed voices. Blocking (briefly); any thread.
    fn voices(&self) -> Vec<crate::tts::VoiceInfo> {
        Vec::new()
    }
    /// Silence the voice now. Blocking (briefly): the mic opens after it.
    fn stop_speech(&self) {}
    /// Hold the voice where it is (`paused`) or go on from there.
    fn pause_speech(&self, _paused: bool) {}
}

/// Called once when a read-aloud voice ended (`Err` = why it failed).
pub type SpeechDone = Box<dyn FnOnce(Result<(), String>) + Send>;
/// Called once when a read-aloud voice's audio begins to play.
pub type SpeechStarted = Box<dyn FnOnce() + Send>;

/// Longest wait for the selection capture (UIA timeout + Ctrl+C wait).
const SELECTION_WAIT: Duration = Duration::from_secs(3);

/// Command Mode facts of a session (history row: instruction, original,
/// result).
#[derive(Default)]
struct CommandInfo {
    /// The selection read after the chord was released (one value).
    selection: Option<Receiver<Result<Option<String>, String>>>,
    instruction: String,
    original: Option<String>,
    result: Option<String>,
    /// A selected-text plugin's run (D189): the plugin's name (History's
    /// `transform` column, as D32's transforms had).
    transform: Option<String>,
    /// Read aloud: the language of the selection (BCP-47).
    lang: Option<String>,
}

/// A dictation a plugin's AI step rewrote before its paste.
struct AppliedTransform {
    name: String,
    /// The dictation's text before it (plain).
    original: String,
    /// What the AI step made of it (pasted instead).
    result: String,
}

/// Longest wait for a session start (model load + server connect are
/// bounded well below this by their own timeouts).
const START_WAIT: Duration = Duration::from_secs(30);
/// How long the history row waits for a field snapshot still running when
/// the paste finished (normally long done by then).
const CONTEXT_WAIT: Duration = Duration::from_secs(2);

/// D248: the longest an exit waits for the dictation in progress to be kept,
/// whatever hangs (disk, microphone, UI Automation).
const EXIT_WAIT: Duration = Duration::from_secs(2);
/// Of it: for a paste or plugin already under way ...
const EXIT_PASTE_WAIT: Duration = Duration::from_secs(1);
/// ... and for a field snapshot.
const EXIT_CONTEXT_WAIT: Duration = Duration::from_millis(300);

/// Outcome of a session's background start, awaited by commit and
/// set_context.
#[derive(Default)]
struct StartGate {
    result: Mutex<Option<Result<(), String>>>,
    cv: std::sync::Condvar,
}

impl StartGate {
    fn open(&self, r: Result<(), String>) {
        *self.result.lock().unwrap() = Some(r);
        self.cv.notify_all();
    }

    fn wait(&self, timeout: Duration) -> Result<(), String> {
        let g = self.result.lock().unwrap();
        let (g, _) = self
            .cv
            .wait_timeout_while(g, timeout, |r| r.is_none())
            .unwrap();
        g.clone()
            .unwrap_or_else(|| Err("dictation start timed out".into()))
    }
}

/// Per-session facts collected for the history row.
#[derive(Default)]
struct SessionInfo {
    context: Option<FieldContext>,
    samples: Arc<AtomicU64>,
    result: Option<CommitResult>,
    gate: Arc<StartGate>,
    /// Esc / processing timeout: a paste not yet started is dropped.
    cancelled: Arc<AtomicBool>,
    /// The processing timeout cancelled it, not the user (D246).
    timed_out: bool,
    /// A paste worker is running: keep the session until `PasteFinished`
    /// (so a paste that did happen still reaches history).
    pasting: bool,
    /// Foreground window at dictation start: the only paste target (S13).
    target: Option<crate::paste::FocusTarget>,
    /// The focused control was a password field at start (UIA snapshot).
    password_at_start: Option<bool>,
    /// The same when the recording ended, `None` also when the dictation's
    /// window was not in front then or nothing was read yet (D248).
    password_at_stop: Option<bool>,
    /// Debug log only (all unset while it is off): `hold` / `tap` /
    /// `handsfree`, the stop time, speech/silence tracker fed by the mic
    /// and its last-speech → stop value, the live route last shown, the
    /// paste plan steps, and the line was already written.
    mode: &'static str,
    released: Option<std::time::Instant>,
    silence: Option<Arc<SilenceTracker>>,
    endpoint_wait_ms: Option<u64>,
    route_seen: Option<crate::core_api::SessionRoute>,
    steps: Vec<String>,
    logged: bool,
    /// D27: the session's styles (debug log `style`, with `context`).
    styles: crate::core_api::Styles,
    /// D131: the cleanup level the session was started with (History details).
    level: Option<crate::core_api::CleanupLevel>,
    /// Command Mode session (`None` = a dictation).
    command: Option<CommandInfo>,
    /// The voice action's id, read when its keys went down (`""` = no
    /// action at that index): the release runs it by id, so an edit that
    /// moves or deletes actions meanwhile can't run another one.
    action: Option<String>,
    /// A plugin's AI step rewrote this dictation.
    applied: Option<AppliedTransform>,
    /// The recording, kept for History "Retry" (`None` = not kept:
    /// `retry_audio_keep` 0 or history off).
    audio: Option<Arc<Mutex<Vec<i16>>>>,
    /// The app's built-in style bucket at the start (before "Style per
    /// app"), kept with the recording for a retry.
    base_bucket: Option<crate::core_api::StyleBucket>,
    /// D37: the session's forced language (`None` = auto) and its source.
    /// D58: the language the transcription used (the stop one).
    language: Option<String>,
    language_source: Option<crate::keyboard_language::Source>,
    /// D58: the language read at the start and at the stop (debug log
    /// `start_language` / `stop_language`; `stop_language` stays `None`
    /// when the keyboard is not followed).
    start_language: Option<String>,
    stop_language: Option<String>,
    /// D58: the start session's config, to transcribe again in the stop
    /// language, and the whole recording for it (`None` = "Keyboard
    /// language" off).
    start_cfg: Option<crate::core_api::SessionConfig>,
    rerun_audio: Option<Arc<Mutex<Vec<i16>>>>,
    /// D190: a plugin hold's speech session waits on this until the look
    /// for a selection found nothing (`Effect::StartSpeech`); a cancel
    /// opens it with an error, so the session never starts.
    hold: Option<Arc<StartGate>>,
    /// Opened by the field snapshot thread once `context` is filled in (or
    /// there is none); `None` = no snapshot was taken.
    context_done: Option<Arc<StartGate>>,
    /// D205: an app's dictation (no screen read, no History, no log).
    api: bool,
    /// D205: the mic failed (the app gets `mic_unavailable`).
    mic_failed: bool,
}

#[derive(Default)]
struct Shared {
    sessions: Mutex<HashMap<SessionId, SessionInfo>>,
    /// The session whose start may still complete (0 = cancelled).
    live: AtomicU64,
    /// Serialises background starts.
    start_lock: Mutex<()>,
    /// Last transcript (pasted or not): "paste last transcript" source when
    /// history is off/unavailable.
    last_text: Mutex<Option<String>>,
    /// A history retry is running (one at a time).
    retrying: AtomicBool,
    /// An editor Test run is running (one at a time).
    testing: AtomicBool,
    /// Esc during an editor Test run: its runner's cancel flag.
    test_cancel: Arc<AtomicBool>,
    /// Saves under way.
    saves: Mutex<Vec<JoinHandle<()>>>,
}

impl Shared {
    /// `f` waits for the disk, so on a thread of its own.
    fn save(&self, f: impl FnOnce() + Send + 'static) {
        let mut saves = self.saves.lock().unwrap_or_else(|e| e.into_inner());
        saves.retain(|s| !s.is_finished());
        saves.push(std::thread::spawn(f));
    }

    fn save_insights(&self, store: &Arc<Mutex<InsightsStore>>) {
        let store = store.clone();
        self.save(move || {
            if let Err(e) = InsightsStore::save_shared(&store) {
                eprintln!("[insights] {e}");
            }
        });
    }
}

pub struct Controller {
    machine: Dictation,
    platform: Arc<dyn Platform>,
    core: Arc<dyn CoreApi>,
    prefs: Arc<RwLock<Prefs>>,
    tx: Sender<Input>,
    dictating: Arc<AtomicBool>,
    clock: Box<dyn Fn() -> u64 + Send>,
    shared: Arc<Shared>,
    history: Option<Arc<Mutex<History>>>,
    insights: Option<Arc<Mutex<InsightsStore>>>,
    suggestions: Option<Arc<Mutex<SuggestionStore>>>,
    /// Exe names dictated into ("Style per app" picker).
    recent_apps: Option<Arc<Mutex<RecentAppStore>>>,
    /// Bumped per dictation: a running edit watch stops when it changes.
    watch_gen: Arc<AtomicU64>,
    /// Our own exe name (lowercase, like `FieldContext::app_id`): its
    /// windows (Scratchpad) are pasted into like any app, as style Other,
    /// but never watched for edits nor listed as a recent app.
    own_exe: Option<String>,
    preview_shown: String,
    /// Hands-free session whose endpoint (D19) already sent `Finish`.
    endpoint_finished: Option<SessionId>,
    /// Route the pill names right now (relabelled on failover).
    route_shown: Option<crate::core_api::SessionRoute>,
    /// Opt-in debug log; written off this thread, never awaited.
    debug: Option<Arc<DebugLog>>,
    /// Debug `insert.outcome` of a `CancelSession` (Esc vs timeout).
    cancel_outcome: &'static str,
    /// D105: a voice action's webhook sink sends with it.
    webhook_send: WebhookSend,
    /// A voice action's script sink runs with it.
    script_run: ScriptRun,
    /// Plugin secrets for script steps (D197); the app passes its own store.
    creds: Arc<dyn crate::credentials::CredentialStore>,
    /// Read aloud on the own AI server: (turn, paused). Stop or a new read
    /// bumps the turn, so audio that arrives after it never plays.
    speech_turn: Arc<Mutex<(u64, bool)>>,
    /// D205: the app waiting on the API dictation `session` (0 until its
    /// session begins).
    api: Option<(SessionId, crate::local_api::dictate::Call)>,
    /// D248: Murmur is closing.
    exiting: bool,
}

/// The controller on its own thread, and the way to end it (D248).
pub struct ControllerHandle {
    tx: Sender<Input>,
    /// Disconnected once the thread is gone.
    gone: Mutex<Option<Receiver<()>>>,
    shared: Arc<Shared>,
}

impl ControllerHandle {
    /// Murmur is closing: keep the dictation in progress, for at most
    /// [`EXIT_WAIT`]. A second call has nothing left to wait for. Not on the
    /// UI thread when that can be avoided: a UI Automation read may need it.
    pub fn stop(&self) {
        let mut gone = self.gone.lock().unwrap();
        if let Some(gone) = gone.take() {
            let _ = self.tx.send(Input::Exit);
            let _ = gone.recv_timeout(EXIT_WAIT);
        }
    }

    /// Wait until the counts of the dictations so far are saved.
    pub fn finish_saves(&self) {
        let saves =
            std::mem::take(&mut *self.shared.saves.lock().unwrap_or_else(|e| e.into_inner()));
        for s in saves {
            let _ = s.join();
        }
    }
}

impl Controller {
    pub fn new(
        platform: Arc<dyn Platform>,
        core: Arc<dyn CoreApi>,
        prefs: Arc<RwLock<Prefs>>,
        tx: Sender<Input>,
        clock: Box<dyn Fn() -> u64 + Send>,
    ) -> Self {
        let policy = prefs.read().unwrap().policy();
        Controller {
            machine: Dictation::new(policy),
            platform,
            core,
            prefs,
            tx,
            dictating: Arc::new(AtomicBool::new(false)),
            clock,
            shared: Arc::default(),
            history: None,
            insights: None,
            suggestions: None,
            recent_apps: None,
            watch_gen: Arc::default(),
            own_exe: None,
            preview_shown: String::new(),
            endpoint_finished: None,
            route_shown: None,
            debug: None,
            cancel_outcome: outcome::CANCELLED,
            webhook_send: Arc::new(crate::webhook::post),
            script_run: Arc::new(crate::action_script::run),
            creds: crate::credentials::MemoryStore::new(),
            speech_turn: Arc::default(),
            api: None,
            exiting: false,
        }
    }

    /// Replace the webhook sender (tests: a fake server).
    pub fn with_webhook_sender(mut self, send: WebhookSend) -> Self {
        self.webhook_send = send;
        self
    }

    /// The credential store plugin secrets come from (the app's).
    pub fn with_credentials(mut self, creds: Arc<dyn crate::credentials::CredentialStore>) -> Self {
        self.creds = creds;
        self
    }

    /// Replace the script runner (tests: a fake that never spawns).
    pub fn with_script_runner(mut self, run: ScriptRun) -> Self {
        self.script_run = run;
        self
    }

    /// One debug line per dictation while `log` is enabled (Developer
    /// toggle). Logging never changes what the dictation does.
    pub fn with_debug_log(mut self, log: Arc<DebugLog>) -> Self {
        self.debug = Some(log);
        self
    }

    fn debug_on(&self) -> bool {
        self.debug.as_ref().is_some_and(|l| l.is_enabled())
    }

    /// Write the session's line (once). `insert` = what happened to the
    /// text, `error` = why it failed (else the commit's error).
    fn debug_emit(&self, session: SessionId, insert: &str, error: Option<String>) {
        let Some(log) = self.debug.as_ref().filter(|l| l.is_enabled()) else {
            return;
        };
        let entry = {
            let mut g = self.shared.sessions.lock().unwrap();
            let Some(i) = g.get_mut(&session) else { return };
            if i.logged {
                return;
            }
            i.logged = true;
            debug_entry(i, insert, error)
        };
        log.log(entry);
    }

    /// Collect learn-from-edits suggestions into `store` (needs
    /// `learn_from_edits` in prefs and a readable field).
    pub fn with_suggestions(mut self, store: Arc<Mutex<SuggestionStore>>) -> Self {
        self.suggestions = Some(store);
        self
    }

    /// Remember the exe of each app dictated into (the "Style per app"
    /// picker offers them).
    pub fn with_recent_apps(mut self, store: Arc<Mutex<RecentAppStore>>) -> Self {
        self.recent_apps = Some(store);
        self
    }

    /// Record transcripts to the local SQLite history (retention from prefs).
    pub fn with_history(mut self, h: Arc<Mutex<History>>) -> Self {
        if let Ok(g) = h.lock() {
            let _ = g.prune(self.prefs.read().unwrap().retention, history::now_ms());
        }
        self.history = Some(h);
        self
    }

    /// Count committed dictations for the Insights page (survives History
    /// deletion and retention).
    pub fn with_insights(mut self, s: Arc<Mutex<InsightsStore>>) -> Self {
        self.insights = Some(s);
        self
    }

    /// Our exe name (see `own_exe`); `"murmur.exe"` form.
    pub fn with_own_exe(mut self, exe: &str) -> Self {
        self.own_exe = Some(crate::context::exe_name(exe)).filter(|e| !e.is_empty());
        self
    }

    /// Shared with the keyboard hook (swallow Esc only while dictating).
    pub fn dictating_flag(&self) -> Arc<AtomicBool> {
        self.dictating.clone()
    }

    pub fn machine(&self) -> &Dictation {
        &self.machine
    }

    pub fn handle(&mut self, mut input: Input) {
        let mut now = (self.clock)();
        if let Input::HotkeyAt { action, at_ms } = input {
            // D92: time the key event when the hook saw it, not when this
            // thread got to it (it may have been busy opening the mic).
            now = now.min(at_ms);
            input = Input::Hotkey(action);
        }
        if input == Input::Hotkey(HotkeyAction::Cancel) {
            // Esc stops an editor Test run like a held one (none: no effect).
            self.shared.test_cancel.store(true, Ordering::SeqCst);
        }
        if input == Input::Hotkey(HotkeyAction::NewNote) {
            // New note, then hands-free into it, unless already dictating
            // (that dictation keeps its own target window).
            let idle = !self.machine.is_active();
            if !self.platform.open_new_note() || !idle {
                return;
            }
            input = Input::Hotkey(HotkeyAction::HandsFreeToggle);
        }
        if let Input::Committed {
            session,
            outcome: crate::dictation::CommitOutcome::Text(_),
        } = &input
        {
            self.hint_cleanup_timeout(*session);
        }
        // D171, D246: a dictation that fails gets a History row, written
        // once the machine is done with it (the recording is whole then).
        let failed = match &input {
            Input::StartFailed { session, message } if matches!(self.machine.phase(), Phase::Listening(l) if l.session == *session) => {
                Some((*session, message.clone()))
            }
            Input::Committed {
                session,
                outcome: crate::dictation::CommitOutcome::Failed(message),
            } if self.current_session() == Some(*session) => Some((*session, message.clone())),
            _ => None,
        };
        match &input {
            Input::Hotkey(HotkeyAction::PasteLast) => {
                self.stop_speaking();
                self.paste_last();
                return;
            }
            Input::Hotkey(HotkeyAction::CopyLast) => {
                self.stop_speaking();
                self.copy_last();
                return;
            }
            Input::Hotkey(HotkeyAction::Scratchpad) => {
                self.platform.open_scratchpad();
                return;
            }
            Input::Hotkey(HotkeyAction::Meeting) => {
                // Hidden Notetaker (D51): the chord is not installed, and a
                // stray one still never reaches the recorder.
                if crate::meetings::NOTETAKER_ENABLED {
                    self.platform.toggle_meeting();
                }
                return;
            }
            Input::Retry { row } => {
                self.retry(*row);
                return;
            }
            // D205: an app's dictation starts only from rest (never over the
            // user's own dictation, a command or read aloud).
            Input::ApiDictate(call) => {
                let resting = matches!(
                    self.machine.phase(),
                    Phase::Idle | Phase::Pasted { .. } | Phase::Error { .. } | Phase::Answer { .. }
                );
                if !resting {
                    call.reply.done(Err(crate::local_api::dictate::busy()));
                    return;
                }
                self.api = Some((0, call.clone()));
            }
            Input::ActionTest {
                action,
                text,
                dry_run,
                step,
                key,
            } => {
                self.test_action(action, text, *dry_run, step.as_deref(), key.as_ref());
                return;
            }
            Input::PasteFinished { session, result } => {
                if self.debug_on() {
                    // The line's style needs the snapshot; record() would
                    // wait for it next anyway (once per session).
                    self.wait_context(*session);
                    let (insert, err) = paste_insert(result);
                    self.debug_emit(*session, insert, err);
                }
                self.record(*session, result)
            }
            Input::ActionFinished { session, report } => {
                use crate::voice_actions::Outcome;
                // What really happened, also after an Esc that came while
                // a POST was in flight (it cannot be called back).
                if self.debug_on() {
                    self.wait_context(*session);
                    let (insert, err) = match report.pill(false) {
                        None => (outcome::CANCELLED, None),
                        Some((m, true)) => (outcome::ACTION_FAILED, Some(m)),
                        Some((_, false)) => (outcome::ACTION_DONE, None),
                    };
                    self.debug_emit(*session, insert, err);
                }
                // Nothing started: like a paste never started. Otherwise
                // the text stays in History, pasted only by a paste sink.
                let paste = match report.paste() {
                    Some(Outcome::Done) => Ok(()),
                    Some(Outcome::Failed(m)) => Err(m.clone()),
                    _ if report.cancelled() => Err(PASTE_CANCELLED.to_string()),
                    _ => Err(ACTION_NOT_PASTED.to_string()),
                };
                self.record(*session, &paste)
            }
            Input::Committed { session, outcome }
                if self.debug_on() && self.current_session() == Some(*session) =>
            {
                use crate::dictation::CommitOutcome;
                match outcome {
                    CommitOutcome::Text(_) => {}
                    CommitOutcome::Empty | CommitOutcome::Notice(_) => {
                        self.debug_emit(*session, outcome::EMPTY, None)
                    }
                    CommitOutcome::Failed(_) => self.debug_emit(*session, outcome::ERROR, None),
                }
            }
            Input::StartFailed { session, message } if failed.is_some() && self.debug_on() => {
                self.debug_emit(*session, outcome::START_FAILED, Some(message.clone()));
            }
            Input::Started { session, route } => {
                if self.current_session() == Some(*session) {
                    self.show_route(route.clone());
                }
                return;
            }
            Input::CommandFinished {
                session,
                result: Err(message),
            } if self.debug_on() && self.current_session() == Some(*session) => {
                self.debug_emit(*session, outcome::ERROR, Some(message.clone()));
            }
            Input::CommandAnswered { session, answer }
                if self.current_session() == Some(*session) =>
            {
                if self.debug_on() {
                    self.wait_context(*session);
                    self.debug_emit(*session, outcome::ANSWERED, None);
                }
                self.record_answer(*session, answer);
            }
            Input::CommandSpeak {
                session,
                text,
                lang,
                ..
            } if self.current_session() == Some(*session) => {
                if self.debug_on() {
                    self.debug_emit(*session, outcome::SPOKEN, None);
                }
                self.record_spoken(*session, text, lang);
            }
            _ => {}
        }
        let tick = input == Input::Tick;
        let ptt_down = input == Input::Hotkey(HotkeyAction::PttDown);
        let command_down = input == Input::Hotkey(HotkeyAction::CommandDown);
        let processing = match self.machine.phase() {
            Phase::Processing { session, .. } => Some(*session),
            _ => None,
        };
        let processing_ms = self.prefs.read().unwrap().policy().processing_timeout_ms;
        self.machine.set_processing_timeout_ms(processing_ms);
        let effects = self.machine.handle(input, now);
        // Ctrl+Win, then Alt: a command from here on, also when it fails.
        // The other modes ignore the command keys and stay what they are.
        match self.machine.phase() {
            Phase::Listening(l) if command_down && l.mode == Mode::Command => {
                if let Some(i) = self.shared.sessions.lock().unwrap().get_mut(&l.session) {
                    i.command.get_or_insert_default();
                }
            }
            _ => {}
        }
        // A Tick that ends processing with an error = the processing timeout.
        let timed_out =
            processing.filter(|_| tick && matches!(self.machine.phase(), Phase::Error { .. }));
        self.cancel_outcome = if timed_out.is_some() {
            outcome::TIMEOUT
        } else {
            outcome::CANCELLED
        };
        self.dictating
            .store(self.machine.is_active(), Ordering::Relaxed);
        for e in effects {
            self.execute(e);
        }
        // D205: the app always gets an answer once its session is over.
        if let Some((s, _)) = &self.api {
            if *s == 0 || self.current_session() != Some(*s) {
                if let Some((_, call)) = self.api.take() {
                    call.reply.done(Err(crate::local_api::dictate::cancelled()));
                }
            }
        }
        if let Some((session, message)) = failed {
            self.record_failed(session, &message);
        }
        if let Some(session) = timed_out {
            self.record_unfinished(session, crate::fail_reason::TIMEOUT);
        }
        let looked = self.note_action();
        if self.debug_on() {
            self.note_mode(ptt_down);
        }
        if tick {
            self.poll_session();
        }
        if !matches!(self.machine.phase(), Phase::Listening(_)) && !self.preview_shown.is_empty() {
            self.preview_shown.clear();
            self.platform.preview("");
        }
        if !self.machine.is_active() && self.route_shown.is_some() {
            self.route_shown = None;
            self.platform.live_route(None);
        }
        self.drop_finished_sessions();
        if let Some(input) = looked {
            self.handle(input);
        }
        // D205: the app hung up (recording or transcribing): cancel its
        // session now, in this turn, so no cleanup is paid for a dead
        // caller and no queued Esc can reach a later dictation. It answers
        // the app, so this runs once per session.
        let hung_up = self
            .api
            .as_ref()
            .is_some_and(|(s, c)| self.current_session() == Some(*s) && c.reply.gone());
        if tick && hung_up {
            self.handle(Input::Hotkey(HotkeyAction::Cancel));
        }
    }

    /// The pill after the paste of a dictation whose AI cleanup failed:
    /// once, a timeout's advice ("Give up after"); otherwise (D167) which
    /// engine failed, since no other engine stepped in.
    fn hint_cleanup_timeout(&mut self, session: SessionId) {
        let dictation = matches!(
            self.machine.phase(),
            Phase::Processing { session: s, command: false, .. } if *s == session
        );
        let (timed_out, engine) = self
            .shared
            .sessions
            .lock()
            .unwrap()
            .get(&session)
            .and_then(|i| i.result.as_ref())
            .map_or((false, None), |r| {
                (
                    r.fallback_reason.as_deref() == Some("llm_timeout"),
                    r.fallback_engine.clone(),
                )
            });
        if !dictation {
            return;
        }
        if timed_out && !self.prefs.read().unwrap().cleanup_timeout_hinted {
            // Only a queued pill counts as shown.
            if self
                .machine
                .notice_after_paste(session, CLEANUP_TIMED_OUT_HINT)
            {
                self.prefs.write().unwrap().cleanup_timeout_hinted = true;
                self.save_prefs();
            }
        } else if let Some(e) = engine {
            self.machine
                .notice_after_paste(session, &crate::dictation::cleanup_failed_hint(&e));
        }
    }

    /// Debug log `mode`: push-to-talk = `hold`, locked by a double tap of
    /// the push-to-talk chord = `tap`, the hands-free key = `handsfree`.
    fn note_mode(&self, ptt_down: bool) {
        let Phase::Listening(l) = self.machine.phase() else {
            return;
        };
        if let Some(i) = self.shared.sessions.lock().unwrap().get_mut(&l.session) {
            i.mode = match l.mode {
                crate::dictation::Mode::Ptt => "hold",
                crate::dictation::Mode::Locked if i.mode == "tap" || ptt_down => "tap",
                crate::dictation::Mode::Locked => "handsfree",
                crate::dictation::Mode::Command => "command",
                crate::dictation::Mode::Translate => "translate",
                crate::dictation::Mode::Action(_) => "action",
                crate::dictation::Mode::Api => "api",
            };
        }
    }

    fn current_session(&self) -> Option<SessionId> {
        match self.machine.phase() {
            Phase::Listening(l) => Some(l.session),
            Phase::Processing { session, .. } => Some(*session),
            _ => None,
        }
    }

    /// Sessions that are neither listening nor processing are done.
    fn drop_finished_sessions(&self) {
        let live = self.current_session();
        self.shared
            .sessions
            .lock()
            .unwrap()
            .retain(|id, i| Some(*id) == live || i.pasting);
    }

    /// The partial timer (every 100 ms tick while listening): one
    /// `poll()` gives the live preview and the hands-free endpoint (D19).
    fn poll_session(&mut self) {
        let Phase::Listening(l) = self.machine.phase() else {
            return;
        };
        let (session, mode) = (l.session, l.mode);
        let api = self
            .api
            .as_ref()
            .filter(|(s, c)| *s == session && c.stream)
            .map(|(_, c)| c.reply.clone());
        let p = self.core.poll();
        // `None` mid-recording = the session died: keep the last label
        // (the commit reports the error).
        if let Some(r) = p.route.clone() {
            self.show_route(r);
        }
        if let (Some(reply), Some(text)) = (api, p.partial.as_deref()) {
            reply.partial(text.trim());
        }
        if self.prefs.read().unwrap().live_preview {
            let text = p.partial.as_deref().unwrap_or("").trim();
            if text != self.preview_shown {
                self.preview_shown = text.to_string();
                self.platform.preview(text);
            }
        }
        // Silence after speech ends a hands-free dictation exactly like
        // pressing the hands-free key again: stop sound, commit, paste.
        if p.endpoint_reached
            && matches!(
                mode,
                crate::dictation::Mode::Locked | crate::dictation::Mode::Api
            )
            && self.endpoint_finished != Some(session)
        {
            self.endpoint_finished = Some(session);
            let _ = self.tx.send(Input::Finish);
        }
    }

    fn show_route(&mut self, r: crate::core_api::SessionRoute) {
        if self.route_shown.as_ref() != Some(&r) {
            if self.debug_on() {
                if let Some(s) = self.current_session() {
                    if let Some(i) = self.shared.sessions.lock().unwrap().get_mut(&s) {
                        i.route_seen = Some(r.clone());
                    }
                }
            }
            let label = self.core.describe_route(&r);
            self.route_shown = Some(r);
            self.platform.live_route(Some(&label));
        }
    }

    /// Store the history row once the paste outcome is known, then watch
    /// the field for corrections.
    fn record(&self, session: SessionId, paste: &Result<(), String>) {
        let Some(info) = self.take_session(session) else {
            return;
        };
        // Cancelled before anything was inserted: the user dropped it (a
        // dictation the timeout dropped keeps its words, D246).
        if paste.as_ref().err().map(String::as_str) == Some(PASTE_CANCELLED)
            && (!info.timed_out || info.command.is_some())
        {
            return;
        }
        if let Some(cmd) = info.command {
            // A selected-text plugin has no transcript, a command has one.
            if info.result.is_some() || cmd.transform.is_some() {
                self.record_command(
                    cmd,
                    info.context,
                    &info.samples,
                    info.result.as_ref(),
                    paste,
                );
            }
            return;
        }
        self.record_dictation(info, paste);
    }

    /// History row of a question Command Mode answered: the answer as
    /// the result, nothing pasted.
    fn record_answer(&self, session: SessionId, answer: &str) {
        let Some(info) = self.take_session(session) else {
            return;
        };
        let Some(mut cmd) = info.command else { return };
        cmd.result = Some(answer.to_string());
        self.record_command(
            cmd,
            info.context,
            &info.samples,
            info.result.as_ref(),
            &Err(ANSWERED.to_string()),
        );
    }

    /// History row of a selection read aloud: the selection as the
    /// result, nothing pasted.
    fn record_spoken(&self, session: SessionId, text: &str, lang: &str) {
        let Some(info) = self.take_session(session) else {
            return;
        };
        let Some(mut cmd) = info.command else { return };
        cmd.result = Some(text.to_string());
        cmd.lang = Some(lang.to_string()).filter(|l| !l.is_empty());
        self.record_command(
            cmd,
            info.context,
            &info.samples,
            info.result.as_ref(),
            &Err(SPOKEN.to_string()),
        );
    }

    /// Remove a finished session's facts, once its field snapshot is done.
    fn take_session(&self, session: SessionId) -> Option<SessionInfo> {
        // The row needs the app: a field snapshot still running under load
        // would otherwise leave it without one (and a retry with no app).
        self.wait_context(session);
        self.shared.sessions.lock().unwrap().remove(&session)
    }

    /// Wait (bounded) for the session's field snapshot, if one is running.
    /// Once per session: a later call returns at once, even after a timeout.
    fn wait_context(&self, session: SessionId) {
        let snapshot = self
            .shared
            .sessions
            .lock()
            .unwrap()
            .get_mut(&session)
            .and_then(|i| i.context_done.take());
        if let Some(done) = snapshot {
            let _ = done.wait(if self.exiting {
                EXIT_CONTEXT_WAIT
            } else {
                CONTEXT_WAIT
            });
        }
    }

    /// D246, D248: the processing timeout or Murmur's exit (`why`) ended a
    /// dictation: its words when they were there already (a slow translation
    /// or plugin), else a failed row; none when nothing was said.
    fn record_unfinished(&self, session: SessionId, why: &str) {
        use crate::dictation::CommitOutcome;
        let outcome = {
            let mut g = self.shared.sessions.lock().unwrap();
            let Some(i) = g.get_mut(&session) else { return };
            // The paste or plugin still running says how it went.
            i.timed_out = true;
            if i.pasting || i.api {
                return;
            }
            i.result.as_ref().map(to_outcome)
        };
        match outcome {
            Some(CommitOutcome::Text(_)) => self.record(session, &Err(PASTE_CANCELLED.to_string())),
            Some(CommitOutcome::Empty | CommitOutcome::Notice(_)) => {}
            Some(CommitOutcome::Failed(message)) => self.record_failed(session, &message),
            None if self.exiting && self.said_nothing(session) => {}
            None => self.record_failed(session, why),
        }
    }

    /// D248: the engine's own check finds no speech in the recording. Without
    /// a recording nobody knows: `false`.
    fn said_nothing(&self, session: SessionId) -> bool {
        let g = self.shared.sessions.lock().unwrap();
        let audio = g.get(&session).and_then(|i| i.rerun_audio.clone());
        drop(g);
        audio.is_some_and(|a| {
            let pcm = a.lock().unwrap();
            let pcm: Vec<f32> = pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
            murmur_core::vad::detect(&pcm).is_none_or(|sp| sp.only_taps())
        })
    }

    /// D246: may the words of a dictation that reached no paste guard belong
    /// to a password field? One focused at the start or now; a field nobody
    /// could read counts as one. Bounded (UIA), a few hundred ms. At an exit
    /// the focus may be on the tray, so the end of the recording counts (D248).
    fn maybe_password(&self, at_start: Option<bool>, at_stop: Option<bool>) -> bool {
        if self.exiting {
            return at_start != Some(false) || at_stop != Some(false);
        }
        at_start != Some(false) || self.platform.focused_is_password() != Some(false)
    }

    /// D171, D246: a dictation that failed is never lost: an error row that
    /// says why, with its recording (when kept) for Retry. Runs after the
    /// capture ended, so the recording is whole.
    fn record_failed(&self, session: SessionId, message: &str) {
        let Some(info) = self.take_session(session) else {
            return;
        };
        let (Some(h), None, false) = (&self.history, &info.command, info.api) else {
            return;
        };
        // No audio (the mic never opened): nothing to keep or retry.
        if info.samples.load(Ordering::Relaxed) == 0 {
            return;
        }
        // Never a password field's recording.
        let audio = info
            .audio
            .filter(|_| !self.maybe_password(info.password_at_start, info.password_at_stop));
        let ctx = info.context.unwrap_or_default();
        let entry = history::Entry {
            ts: history::now_ms(),
            app: ctx.app_id,
            url: ctx.url_host,
            duration_ms: (info.samples.load(Ordering::Relaxed) / 16) as i64,
            details: history::Details {
                level: info
                    .level
                    .and_then(|l| serde_json::to_value(l).ok())
                    .and_then(|v| v.as_str().map(String::from)),
                error: Some(crate::fail_reason::of(message)),
                ..Default::default()
            },
            ..Default::default()
        };
        let (retention, keep) = {
            let p = self.prefs.read().unwrap();
            (p.retention, p.retry_audio_keep)
        };
        let g = h.lock().unwrap();
        let row = match g.record(&entry, retention, entry.ts) {
            Ok(id) => id,
            Err(e) => {
                eprintln!("[history] {e}");
                None
            }
        };
        if let (Some(id), Some(audio)) = (row, audio) {
            let pcm = std::mem::take(&mut *audio.lock().unwrap());
            let bucket = info.base_bucket.map(bucket_name);
            if let Err(e) = g.record_audio(id, &pcm, bucket, keep) {
                eprintln!("[history] audio: {e}");
            }
        }
        drop(g);
        self.platform.history_changed();
    }

    /// D213: +1 use for every personal dictionary entry whose term `text`
    /// holds (`Dictionary::used_in`); `true` when any count changed.
    fn count_dictionary_uses(&self, text: &str) -> bool {
        let mut p = self.prefs.write().unwrap();
        let hits = crate::core_adapter::to_core_dict(&p.dictionary).used_in(text);
        for &i in &hits {
            p.dictionary[i].uses = p.dictionary[i].uses.saturating_add(1);
        }
        !hits.is_empty()
    }

    /// Not on this thread: the next hotkey does not wait. An exit does
    /// ([`ControllerHandle::finish_saves`]).
    fn save_prefs(&self) {
        let platform = self.platform.clone();
        self.shared.save(move || platform.save_prefs());
    }

    /// History row (and insights, learn-from-edits) of a dictation.
    fn record_dictation(&self, info: SessionInfo, paste: &Result<(), String>) {
        let Some(r) = info.result else { return };
        let plain = r.plain();
        // A plugin's AI step: what was pasted is its text.
        let inserted = info
            .applied
            .as_ref()
            .map_or_else(|| plain.clone(), |a| crate::paste::plain_text(&a.result));
        *self.shared.last_text.lock().unwrap() = Some(inserted.clone());
        let duration_ms = (info.samples.load(Ordering::Relaxed) / 16) as i64;
        let words = history::word_count(&plain);
        let mut row = None;
        if let Some(h) = &self.history {
            // Retry: the recording, never a password field's (at the start or
            // the end, or one the paste guard refused; a timeout comes before
            // the guard, and at an exit the guard sees the tray).
            let why = paste.as_ref().err().map(String::as_str);
            let secret = info.password_at_start == Some(true)
                || info.password_at_stop == Some(true)
                || why == Some(crate::paste::GuardFailure::Guarded.message())
                || ((why == Some(PASTE_CANCELLED) || (self.exiting && why.is_some()))
                    && self.maybe_password(info.password_at_start, info.password_at_stop));
            let ctx = info.context.clone().unwrap_or_default();
            let entry = history::Entry {
                id: 0,
                ts: history::now_ms(),
                app: ctx.app_id,
                url: ctx.url_host,
                raw: r.asr_text.clone(),
                formatted: (r.status == CommitStatus::Formatted).then(|| plain.clone()),
                pasted: paste.is_ok().then(|| inserted.clone()),
                edited: None,
                duration_ms,
                words,
                lang: r.language.clone(),
                command: false,
                spoken: false,
                answered: false,
                original: info.applied.as_ref().map(|a| a.original.clone()),
                route: result_route(&r),
                transform: info.applied.as_ref().map(|a| a.name.clone()),
                details: result_details(
                    &r,
                    info.level,
                    Some(crate::context::style_for(
                        &info.styles,
                        info.context.as_ref(),
                    )),
                    speech_model(&r, &*self.core, &self.prefs.read().unwrap()),
                ),
            };
            let (retention, keep) = {
                let p = self.prefs.read().unwrap();
                (p.retention, p.retry_audio_keep)
            };
            let g = h.lock().unwrap();
            match g.record(&entry, retention, entry.ts) {
                Ok(id) => row = id,
                Err(e) => eprintln!("[history] {e}"),
            }
            if let (Some(id), Some(audio), false) = (row, &info.audio, secret) {
                let pcm = std::mem::take(&mut *audio.lock().unwrap());
                let bucket = info.base_bucket.map(bucket_name);
                if let Err(e) = g.record_audio(id, &pcm, bucket, keep) {
                    eprintln!("[history] audio: {e}");
                }
            }
            drop(g);
            self.platform.history_changed();
        }
        if let (Some(store), true) = (&self.insights, words > 0) {
            // Independent of History retention: counts only, kept local.
            let app = info.context.as_ref().map_or("", |c| c.app_id.as_str());
            let now = history::now_ms();
            let fixes = crate::insights::Fixes {
                // The AI cleanup's text was used and differs from the
                // transcript.
                ai: u64::from(
                    r.status == CommitStatus::Formatted && plain.trim() != r.asr_text.trim(),
                ),
                dictionary: crate::insights::dictionary_fixes(
                    &r.asr_text,
                    &plain,
                    &self.prefs.read().unwrap().dictation_dictionary(),
                ),
            };
            let day = crate::insights::local_date(now);
            let mut s = store.lock().unwrap();
            s.record(day, words, duration_ms, app);
            s.record_extras(day, result_route(&r).as_deref(), fixes);
            drop(s);
            self.platform.insights_changed();
            self.shared.save_insights(store);
        }
        if words > 0 && self.count_dictionary_uses(&plain) {
            self.save_prefs();
        }
        // A transformed paste is the AI's wording: nothing to learn from.
        if paste.is_ok() && info.applied.is_none() {
            self.watch_for_edits(info.context, &r, row);
        }
    }

    /// History row of a Command Mode session: `raw` = the instruction,
    /// `original` = the selection it rewrote (none = generated text),
    /// `formatted` / `pasted` = the AI result. No learn-from-edits: the
    /// result is the LLM's wording, not a transcript to correct.
    fn record_command(
        &self,
        cmd: CommandInfo,
        ctx: Option<FieldContext>,
        samples: &AtomicU64,
        r: Option<&CommitResult>,
        paste: &Result<(), String>,
    ) {
        let Some(result) = cmd.result else { return };
        let plain = crate::paste::plain_text(&result);
        // An answer or a reading is not text to paste again ("paste last
        // transcript").
        let spoken = paste.as_ref().err().map(String::as_str) == Some(SPOKEN);
        let answered = paste.as_ref().err().map(String::as_str) == Some(ANSWERED);
        if !spoken && !answered {
            *self.shared.last_text.lock().unwrap() = Some(plain.clone());
        }
        let Some(h) = &self.history else { return };
        let ctx = ctx.unwrap_or_default();
        let entry = history::Entry {
            id: 0,
            ts: history::now_ms(),
            app: ctx.app_id,
            url: ctx.url_host,
            raw: cmd.instruction,
            formatted: Some(plain.clone()),
            pasted: paste.is_ok().then(|| plain.clone()),
            edited: None,
            duration_ms: (samples.load(Ordering::Relaxed) / 16) as i64,
            words: history::word_count(&plain),
            // A reading: the language of the text read, not the instruction.
            lang: cmd.lang.or_else(|| r.and_then(|r| r.language.clone())),
            command: true,
            spoken,
            answered,
            original: cmd.original,
            route: r.and_then(result_route),
            transform: cmd.transform,
            // The instruction's speech model only: its timing would leave out
            // the command's own AI call, so none is kept.
            details: history::Details {
                total_ms: None,
                ..r.map(|r| {
                    let stt = speech_model(r, &*self.core, &self.prefs.read().unwrap());
                    result_details(r, None, None, stt)
                })
                .unwrap_or_default()
            },
        };
        let retention = self.prefs.read().unwrap().retention;
        if let Err(e) = h.lock().unwrap().record(&entry, retention, entry.ts) {
            eprintln!("[history] {e}");
        }
        self.platform.history_changed();
    }

    /// Learn from edits: re-read the field for a while after the
    /// paste; corrections become suggestions, never dictionary entries.
    fn watch_for_edits(&self, ctx: Option<FieldContext>, r: &CommitResult, row: Option<i64>) {
        let prefs = self.prefs.read().unwrap().clone();
        // A sent message (press enter) clears the field: nothing to learn.
        let sent = r.paste_segments().iter().any(|s| {
            matches!(
                s,
                crate::core_api::PasteSegment::Key {
                    key: PasteKey::Enter
                }
            )
        });
        if !prefs.learn_from_edits || sent {
            return;
        }
        // No snapshot = no anchors to find the dictated region by.
        let Some(ctx) = ctx else { return };
        // Our own window (Scratchpad): its edits are the user's notes, not
        // corrections of the recogniser.
        if self.own_exe.as_deref() == Some(ctx.app_id.as_str()) {
            return;
        }
        let pasted = r.plain();
        if pasted.trim().is_empty() {
            return;
        }
        let gen = self.watch_gen.load(Ordering::SeqCst);
        let watch_gen = self.watch_gen.clone();
        let platform = self.platform.clone();
        let core = self.core.clone();
        let history = self.history.clone();
        let suggestions = self.suggestions.clone();
        let live_prefs = self.prefs.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-learn".into())
            .spawn(move || {
                let Some(mut inner) = platform.field_reader() else {
                    return;
                };
                let mut reader = StopOnNewDictation {
                    inner: &mut *inner,
                    gen,
                    watch_gen: &watch_gen,
                };
                let t0 = std::time::Instant::now();
                let mut watch =
                    EditWatch::new(&pasted, Anchors::from_context(&ctx), 0, prefs.watch_opts());
                let outcome = learn::run_watch(
                    &mut reader,
                    &mut watch,
                    &|| t0.elapsed().as_millis() as u64,
                    &|ms| std::thread::sleep(Duration::from_millis(ms)),
                );
                drop(inner);
                let Some(edited) = outcome.edited else { return };
                if let (Some(h), Some(id)) = (&history, row) {
                    let _ = h.lock().unwrap().set_edited(id, &edited);
                    platform.history_changed();
                }
                let bounded = learn::bound_edit(&pasted, &edited);
                let cands = core.learn_edit(&pasted, &bounded);
                let Some(store) = suggestions else { return };
                let dict = live_prefs.read().unwrap().dictation_dictionary();
                let mut s = store.lock().unwrap();
                if s.data.add(&cands, &ctx.app_id, history::now_ms(), &dict) > 0 {
                    if let Err(e) = s.save() {
                        eprintln!("[suggestions] {e}");
                    }
                    platform.suggestions_changed(s.data.pending.len());
                }
            });
        if let Err(e) = spawned {
            eprintln!("[learn] {e}");
        }
    }

    /// Paste-last / copy-last while reading aloud: silence the voice
    /// first (the machine never sees these shortcuts).
    fn stop_speaking(&mut self) {
        if matches!(self.machine.phase(), Phase::Speaking { .. }) {
            let now = (self.clock)();
            for e in self
                .machine
                .handle(Input::Hotkey(HotkeyAction::Cancel), now)
            {
                self.execute(e);
            }
        }
    }

    /// Last transcript: history first (survives restarts), else memory.
    /// Answers and readings were never text to insert: skipped.
    fn last_text(&self) -> Option<String> {
        let retention = self.prefs.read().unwrap().retention;
        let mut text = self.shared.last_text.lock().unwrap().clone();
        if let Some(h) = &self.history {
            if let Ok(Some(e)) = h.lock().unwrap().latest_text(retention, history::now_ms()) {
                text = Some(e.best_text().to_string());
            }
        }
        text.filter(|t| !t.is_empty())
    }

    /// Re-insert the last transcript; ignored while a dictation is running.
    fn paste_last(&self) {
        if self.machine.is_active() {
            return;
        }
        let Some(text) = self.last_text() else { return };
        let prefs = self.prefs.read().unwrap().clone();
        let platform = self.platform.clone();
        let debug = self.debug.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            platform.wait_shortcut_released();
            if let Err(e) = platform.paste(&text, &prefs) {
                if let Some(d) = &debug {
                    d.event("paste", &format!("paste last: {e}"));
                }
                // Through the machine, so it holds, rests and Esc closes it.
                let _ = tx.send(Input::PasteLastFailed { message: e });
            }
        });
    }

    /// Put the last transcript on the clipboard (Shift+Alt+X).
    fn copy_last(&self) {
        let Some(text) = self.last_text() else { return };
        let text = crate::paste::plain_text(&text);
        let platform = self.platform.clone();
        let debug = self.debug.clone();
        std::thread::spawn(move || {
            if let Err(e) = platform.copy_text(&text) {
                eprintln!("[copy-last] {e}");
                if let Some(d) = &debug {
                    d.event("paste", &format!("copy last: {e}"));
                }
            }
        });
    }

    /// [`Controller::run`] on its own thread.
    pub fn spawn(self, rx: Receiver<Input>) -> std::io::Result<ControllerHandle> {
        let tx = self.tx.clone();
        let shared = self.shared.clone();
        let (alive, gone) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("murmur-controller".into())
            .spawn(move || {
                let _alive = alive;
                self.run(rx)
            })?;
        Ok(ControllerHandle {
            tx,
            gone: Mutex::new(Some(gone)),
            shared,
        })
    }

    /// D248: Murmur is closing. A dictation still recording or transcribing
    /// is kept by D246's rules; a paste or plugin under way gets a moment to
    /// say how it went. Nothing is handled after this, so a late result adds
    /// no second row.
    fn exit(&mut self, rx: &Receiver<Input>) {
        self.exiting = true;
        if let Some(session) = self.current_session() {
            let now = (self.clock)();
            let effects = self
                .machine
                .handle(Input::Hotkey(HotkeyAction::Cancel), now);
            for e in effects {
                // The engine isn't told: that could wait for it, and the
                // process is about to end anyway.
                if !matches!(e, Effect::CancelSession(_) | Effect::Overlay(_)) {
                    self.execute(e);
                }
            }
            self.record_unfinished(session, crate::fail_reason::CLOSED);
        }
        // History off: no row can come of it.
        if self.history.is_none()
            || self.prefs.read().unwrap().retention == crate::prefs::Retention::Never
        {
            return;
        }
        // Also for a command or after Esc: a paste that did happen is a row.
        let until = std::time::Instant::now() + EXIT_PASTE_WAIT;
        while !self.pasting().is_empty() {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match rx.recv_timeout(left) {
                Ok(i @ (Input::PasteFinished { .. } | Input::ActionFinished { .. })) => {
                    self.handle(i)
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        // No answer in time: the words stay, as after the timeout.
        for session in self.pasting() {
            if let Some(i) = self.shared.sessions.lock().unwrap().get_mut(&session) {
                // Not what the user cancelled.
                i.timed_out |= !i.cancelled.load(Ordering::SeqCst);
            }
            self.record(session, &Err(PASTE_CANCELLED.to_string()));
        }
    }

    /// Sessions whose paste or plugin is still running.
    fn pasting(&self) -> Vec<SessionId> {
        let g = self.shared.sessions.lock().unwrap();
        g.iter()
            .filter(|(_, i)| i.pasting)
            .map(|(s, _)| *s)
            .collect()
    }

    /// Event loop: ticks every 100 ms when idle of input, until
    /// [`Input::Exit`].
    pub fn run(mut self, rx: Receiver<Input>) {
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Input::Exit) => return self.exit(&rx),
                Ok(i) => self.handle(i),
                Err(RecvTimeoutError::Timeout) => self.handle(Input::Tick),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn execute(&mut self, e: Effect) {
        let prefs = self.prefs.read().unwrap().clone();
        match e {
            Effect::Sound(s) => {
                if prefs.enable_sounds {
                    self.platform.play(s);
                }
            }
            Effect::Duck => {
                if prefs.mute_audio_while_dictating {
                    self.platform.duck();
                }
            }
            Effect::Unduck => {
                if prefs.mute_audio_while_dictating {
                    self.platform.unduck();
                }
            }
            Effect::BeginSession(session) => {
                self.watch_gen.fetch_add(1, Ordering::SeqCst);
                let (mode, looking) = match self.machine.phase() {
                    Phase::Listening(l) => (l.mode, l.look == crate::dictation::Look::Pending),
                    _ => (crate::dictation::Mode::Ptt, false),
                };
                let hold = looking.then(|| Arc::new(StartGate::default()));
                // The start can block (model-load wait, server connect up to
                // its timeout), so it runs on its own thread while the mic
                // is already open; audio is buffered until it returns, so
                // no first word is lost.
                let samples = Arc::new(AtomicU64::new(0));
                let command = mode == crate::dictation::Mode::Command;
                // D205: an app's dictation: its own language, no screen
                // read, no Retry copy, no re-run, never logged.
                let api = match &mut self.api {
                    Some((s, call)) if mode == crate::dictation::Mode::Api => {
                        *s = session;
                        self.platform.api_app(&call.app);
                        Some(call.clone())
                    }
                    _ => None,
                };
                let silence =
                    (self.debug_on() && api.is_none()).then(|| Arc::new(SilenceTracker::default()));
                let gate = Arc::new(StartGate::default());
                let pending: Arc<Mutex<Option<Vec<i16>>>> = Arc::new(Mutex::new(Some(Vec::new())));
                // Retry: a copy of the recording, for the history row.
                // D37: the layout of the window being dictated into, read now.
                let mut cfg = prefs.session_config_for(mode);
                let language_source = match &api {
                    None => apply_keyboard_language(&mut cfg, &prefs, &*self.platform),
                    Some(call) => {
                        if let Some(l) = &call.language {
                            cfg.languages = vec![l.clone()];
                        }
                        if call.stream && cfg.partial_interval_ms.is_none() {
                            cfg.partial_interval_ms = Some(prefs.live_preview_interval_ms.max(250));
                        }
                        crate::keyboard_language::Source::Fixed
                    }
                };
                let keep_audio = (!command
                    && api.is_none()
                    && self.history.is_some()
                    && prefs.retry_audio_keep > 0
                    && prefs.retention != crate::prefs::Retention::Never)
                    .then(|| Arc::new(Mutex::new(Vec::new())));
                // D58: following the keyboard, the recording is kept for a
                // re-run in the stop language (the Retry copy when there is one).
                let follow_keyboard = prefs.keyboard_language && api.is_none();
                let rerun_audio = keep_audio
                    .clone()
                    .or_else(|| follow_keyboard.then(|| Arc::new(Mutex::new(Vec::new()))));
                self.shared.sessions.lock().unwrap().insert(
                    session,
                    SessionInfo {
                        samples: samples.clone(),
                        gate: gate.clone(),
                        target: if api.is_some() {
                            None
                        } else {
                            self.platform.focus_target()
                        },
                        silence: silence.clone(),
                        styles: prefs.styles.clone(),
                        level: Some(cfg.cleanup_level),
                        command: command.then(CommandInfo::default),
                        audio: keep_audio.clone(),
                        language: cfg.languages.first().cloned(),
                        language_source: Some(language_source),
                        start_language: Some(language_wire(&cfg.languages)),
                        start_cfg: follow_keyboard.then(|| cfg.clone()),
                        rerun_audio: rerun_audio.clone(),
                        hold: hold.clone(),
                        // The debug line counts as written: never logged.
                        logged: api.is_some(),
                        api: api.is_some(),
                        ..SessionInfo::default()
                    },
                );
                self.shared.live.store(session, Ordering::SeqCst);
                {
                    let core = self.core.clone();
                    let shared = self.shared.clone();
                    let tx = self.tx.clone();
                    let pending = pending.clone();
                    let start_gate = gate.clone();
                    let spawned = std::thread::Builder::new()
                        .name("murmur-start".into())
                        .spawn(move || {
                            // D190: nothing leaves this PC while a plugin
                            // hold looks for a selection.
                            if let Some(h) = hold {
                                if let Err(e) = h.wait(START_WAIT) {
                                    pending.lock().unwrap().take();
                                    start_gate.open(Err(e));
                                    return;
                                }
                            }
                            // One start at a time: a late start of a
                            // cancelled session never overlaps the next.
                            let _serial = shared.start_lock.lock().unwrap();
                            let res = core.start_session_info(cfg);
                            let live = shared.live.load(Ordering::SeqCst) == session;
                            match res {
                                Ok(_) if !live => {
                                    core.cancel();
                                    start_gate.open(Err("cancelled".into()));
                                }
                                Ok(route) => {
                                    // Flush what the mic captured meanwhile,
                                    // in order, before live pushes resume.
                                    let mut g = pending.lock().unwrap();
                                    if let Some(buf) = g.take() {
                                        for chunk in buf.chunks(1600) {
                                            core.push_audio(chunk);
                                        }
                                    }
                                    drop(g);
                                    start_gate.open(Ok(()));
                                    if let Some(route) = route {
                                        let _ = tx.send(Input::Started { session, route });
                                    }
                                }
                                Err(message) => {
                                    pending.lock().unwrap().take();
                                    start_gate.open(Err(message.clone()));
                                    let _ = tx.send(Input::StartFailed { session, message });
                                }
                            }
                        });
                    if let Err(e) = spawned {
                        gate.open(Err(e.to_string()));
                        let _ = self.tx.send(Input::StartFailed {
                            session,
                            message: e.to_string(),
                        });
                        return;
                    }
                }
                // D138: the text on screen is always read (on this PC only).
                // Never for an app (D205): its session stays in the default
                // context (the Other style group, no app, no screen text).
                if api.is_none() {
                    // set_context may legitimately arrive after audio started.
                    let done = Arc::new(StartGate::default());
                    if let Some(i) = self.shared.sessions.lock().unwrap().get_mut(&session) {
                        i.context_done = Some(done.clone());
                    }
                    let platform = self.platform.clone();
                    let core = self.core.clone();
                    let shared = self.shared.clone();
                    let gate = gate.clone();
                    let buckets = prefs.app_buckets.clone();
                    let recent = self.recent_apps.clone();
                    let persist_recent = prefs.retention != crate::prefs::Retention::Never;
                    let own_exe = self.own_exe.clone();
                    std::thread::spawn(move || {
                        let mut app = None;
                        if let Some(raw) = platform.snapshot_context() {
                            let mut ctx = build_field_context(&raw);
                            let base_bucket = ctx.app_category;
                            if own_exe.as_deref() == Some(ctx.app_id.as_str()) {
                                // Scratchpad: always style Other, not a
                                // "Style per app" choice.
                                ctx.app_kind = crate::core_api::AppKind::Other;
                                ctx.app_category = crate::core_api::StyleBucket::Other;
                            } else {
                                app = Some(ctx.app_id.clone());
                                // "Style per app" (D27) over the built-in lists.
                                crate::context::apply_bucket_override(&mut ctx, &buckets);
                            }
                            if let Some(i) = shared.sessions.lock().unwrap().get_mut(&session) {
                                i.context = Some(ctx.clone());
                                i.password_at_start = Some(raw.is_password);
                                i.base_bucket = Some(base_bucket);
                            }
                            if gate.wait(START_WAIT).is_ok()
                                && shared.live.load(Ordering::SeqCst) == session
                            {
                                core.set_context(ctx);
                            }
                        }
                        // After set_context too: nothing of this session
                        // reaches the core once its row is written.
                        done.open(Ok(()));
                        // Last: it writes a file.
                        if let (Some(r), Some(app)) = (recent, app) {
                            r.lock().unwrap().record(&app, persist_recent);
                        }
                    });
                }
                let core = self.core.clone();
                let platform = self.platform.clone();
                let mut meter = LevelMeter::default();
                let cap = prefs.policy().max_samples() as usize;
                let sink: AudioSink = Box::new(move |pcm: &[i16]| {
                    samples.fetch_add(pcm.len() as u64, Ordering::Relaxed);
                    if let Some(k) = &rerun_audio {
                        let mut k = k.lock().unwrap();
                        let room = cap.saturating_sub(k.len());
                        k.extend_from_slice(&pcm[..pcm.len().min(room)]);
                    }
                    if let Some(t) = &silence {
                        t.update(pcm);
                    }
                    let buffered = {
                        let mut g = pending.lock().unwrap();
                        match g.as_mut() {
                            Some(buf) => {
                                let room = cap.saturating_sub(buf.len());
                                buf.extend_from_slice(&pcm[..pcm.len().min(room)]);
                                true
                            }
                            None => false,
                        }
                    };
                    if !buffered {
                        core.push_audio(pcm);
                    }
                    for l in meter.push(pcm) {
                        platform.level(l);
                    }
                });
                // A stream that dies mid-dictation ends it with an error
                // pill instead of listening to nothing.
                let tx = Mutex::new(self.tx.clone());
                let shared = self.shared.clone();
                let mic_failed = move |shared: &Shared| {
                    if let Some(i) = shared.sessions.lock().unwrap().get_mut(&session) {
                        i.mic_failed = true;
                    }
                };
                let on_error = Box::new(move |message: String| {
                    mic_failed(&shared);
                    if let Ok(tx) = tx.lock() {
                        let _ = tx.send(Input::StartFailed { session, message });
                    }
                });
                if let Err(message) =
                    self.platform
                        .start_capture_reporting(prefs.microphone.clone(), sink, on_error)
                {
                    mic_failed(&self.shared);
                    let _ = self.tx.send(Input::StartFailed { session, message });
                }
            }
            Effect::EndCapture => {
                self.platform.stop_capture();
                self.platform.level(0.0);
            }
            Effect::Commit(session) => {
                if self.debug_on() {
                    if let Some(i) = self.shared.sessions.lock().unwrap().get_mut(&session) {
                        i.released = Some(std::time::Instant::now());
                        i.endpoint_wait_ms =
                            i.silence.as_ref().and_then(|t| t.trailing_silence_ms());
                    }
                }
                if matches!(
                    self.machine.phase(),
                    Phase::Processing { command: true, .. }
                ) {
                    self.begin_selection_capture(session);
                }
                self.note_password_at_stop(session);
                // D58: the keyboard at the stop decides the language.
                let rerun = self.apply_stop_language(session, &prefs);
                if rerun.is_some() {
                    self.machine.rerun(session);
                }
                let core = self.core.clone();
                let tx = self.tx.clone();
                let shared = self.shared.clone();
                let gate = shared
                    .sessions
                    .lock()
                    .unwrap()
                    .get(&session)
                    .map(|i| i.gate.clone());
                std::thread::spawn(move || {
                    // A start still connecting is waited for (its buffered
                    // audio is flushed first); a failed start is the error.
                    let started = gate.map_or(Ok(()), |g| g.wait(START_WAIT));
                    let r = match (started, rerun) {
                        (Ok(()), None) => core.commit(),
                        (Ok(()), Some(rerun)) => {
                            rerun_in_stop_language(&*core, &shared, session, rerun)
                        }
                        (Err(m), _) => CommitResult::failed(m),
                    };
                    let outcome = to_outcome(&r);
                    if let Some(i) = shared.sessions.lock().unwrap().get_mut(&session) {
                        i.result = Some(r);
                    }
                    let _ = tx.send(Input::Committed { session, outcome });
                });
            }
            Effect::StartSpeech(session) => {
                if let Some(h) = self
                    .shared
                    .sessions
                    .lock()
                    .unwrap()
                    .get(&session)
                    .and_then(|i| i.hold.clone())
                {
                    h.open(Ok(()));
                }
            }
            Effect::CancelSession(session) => {
                let pasting = match self.shared.sessions.lock().unwrap().get(&session) {
                    Some(i) => {
                        i.cancelled.store(true, Ordering::SeqCst);
                        if let Some(h) = &i.hold {
                            h.open(Err("cancelled".into()));
                        }
                        i.pasting
                    }
                    None => true,
                };
                // A paste in flight reports its own outcome.
                if !pasting {
                    self.debug_emit(session, self.cancel_outcome, None);
                }
                // A start still in flight sees this and cancels itself.
                let _ = self.shared.live.compare_exchange(
                    session,
                    0,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                );
                self.core.cancel();
            }
            Effect::Command {
                session,
                instruction,
            } => self.run_command(session, instruction),
            Effect::SelectionPlugin { session, index } => {
                self.run_selection_plugin(session, index, prefs)
            }
            Effect::Translate { session, text } => self.run_translate(session, text),
            // The action is the one captured at key-down (`note_action`),
            // by id: the index may point elsewhere after an edit.
            Effect::RunAction { session, text, .. } => self.run_action(session, text, prefs),
            Effect::Paste { session, text } => {
                let job = self.paste_job(session, &text, prefs);
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let result = job(None);
                    let _ = tx.send(Input::PasteFinished { session, result });
                });
            }
            Effect::ApiDone { session, end } => {
                use crate::dictation::ApiEnd;
                use crate::local_api::dictate;
                if let Some((_, call)) = self.api.take_if(|(s, _)| *s == session) {
                    let (mic, engine) = self.shared.sessions.lock().unwrap().get(&session).map_or(
                        (false, None),
                        |i| {
                            let r = i.result.as_ref().and_then(|r| r.route.as_ref());
                            (i.mic_failed, r.map(|r| r.engine.clone()))
                        },
                    );
                    call.reply.done(match end {
                        ApiEnd::Text(t) => Ok(t),
                        ApiEnd::Cancelled => Err(dictate::cancelled()),
                        ApiEnd::Failed if mic => Err(dictate::mic_unavailable()),
                        ApiEnd::Failed => Err(dictate::engine_failed(engine.as_deref())),
                        ApiEnd::TimedOut => Err(dictate::timed_out()),
                    });
                }
            }
            Effect::MaxDurationWarning { remaining_ms } => {
                self.platform.max_duration_warning(remaining_ms)
            }
            Effect::Overlay(st) => self.platform.overlay(&st),
            Effect::Speak {
                session,
                text,
                lang,
                voice,
            } => {
                let tx = self.tx.clone();
                let done: SpeechDone = Box::new(move |r| {
                    let error = r.err();
                    let _ = tx.send(Input::SpeechFinished { session, error });
                });
                let tx = self.tx.clone();
                let started: Started = Arc::new(move || {
                    let _ = tx.send(Input::SpeechStarted { session });
                });
                // The voice came with the command (read once, with its notice).
                let (speed, model, server_voice, chosen) = {
                    let p = self.prefs.read().unwrap();
                    let m = p.read_aloud_server_model.trim().to_string();
                    let e = p.developer.functions.get(Function::ReadAloud);
                    (p.read_aloud_speed, m, p.read_aloud_server_voice.clone(), e)
                };
                // D178: Off reads nothing and says so; no other voice takes over.
                if chosen == Some(Engine::Off) {
                    done(Err(murmur_core::engines::no_engine(Function::ReadAloud)));
                    return;
                }
                let rate = crate::tts::speaking_rate(speed);
                let turn = {
                    let mut t = self.speech_turn.lock().unwrap();
                    *t = (t.0 + 1, false);
                    t.0
                };
                // D137: see `tts::source`.
                let core = self.core.clone();
                let server = self.core.server_voices();
                let source = crate::tts::source(chosen, &voice, &model, &server.names);
                let (engine, fetch): (Engine, Fetch) = match source {
                    crate::tts::Source::Server(v)
                        if crate::tts::server_speaks(&server.languages, &lang) =>
                    {
                        let (lang, langs) = (lang.clone(), server.languages);
                        (
                            Engine::Server,
                            Arc::new(move |part: &str| {
                                // A Hebrew sentence in an English selection: here.
                                let l = crate::tts::chunk_lang(part, &lang);
                                if !crate::tts::server_speaks(&langs, &l) {
                                    return Chunk::Here(l);
                                }
                                let r = core.server_speech_audio(part, &v, &l, rate as f32);
                                read_aloud::chunk(Engine::Server, r)
                            }),
                        )
                    }
                    crate::tts::Source::OwnAiServer => (
                        Engine::OwnAi,
                        Arc::new(move |part: &str| {
                            let r = core.read_aloud_audio(part, &model, &server_voice, rate as f32);
                            read_aloud::chunk(Engine::OwnAi, r)
                        }),
                    ),
                    _ => {
                        let started = boxed(started);
                        self.platform
                            .speak(&text, &lang, &voice, rate, started, done);
                        return;
                    }
                };
                // Sentence chunk by chunk.
                let reading = OwnVoiceReading {
                    platform: self.platform.clone(),
                    turns: self.speech_turn.clone(),
                    turn,
                    fetch,
                    started,
                    engine,
                };
                std::thread::spawn(move || reading.run(text, voice, rate, done));
            }
            Effect::StopSpeech => {
                let mut t = self.speech_turn.lock().unwrap();
                t.0 += 1;
                self.platform.stop_speech();
            }
            Effect::PauseSpeech { paused } => {
                self.speech_turn.lock().unwrap().1 = paused;
                self.platform.pause_speech(paused);
            }
        }
    }

    /// D248: is a password field focused as the recording ends? Read on its
    /// own thread, only for a recording that is kept, and only believed while
    /// the dictation's window is in front (not the tray or another app).
    fn note_password_at_stop(&self, session: SessionId) {
        let g = self.shared.sessions.lock().unwrap();
        let kept = |i: &&SessionInfo| i.audio.is_some() && i.command.is_none();
        let Some(target) = g.get(&session).filter(kept).map(|i| i.target.clone()) else {
            return;
        };
        drop(g);
        let (platform, shared) = (self.platform.clone(), self.shared.clone());
        std::thread::spawn(move || {
            let in_front = || platform.focus_target() == target;
            let before = in_front();
            let password = platform.focused_is_password();
            let password = password.filter(|_| before && in_front());
            if let Some(i) = shared.sessions.lock().unwrap().get_mut(&session) {
                i.password_at_stop = password;
            }
        });
    }

    /// The paste of `text` for `session`, to run on a worker thread (it
    /// blocks): S13's guards, then the paste plan; its result is the
    /// paste's outcome.
    fn paste_job(
        &self,
        session: SessionId,
        text: &str,
        prefs: Prefs,
    ) -> impl FnOnce(Option<String>) -> Result<(), String> + Send + 'static {
        // The core's paste plan (core-p1): text runs, Tab/Break and
        // a trailing Enter. `text` is only the fallback for a result
        // without one, and all there is for a command (its result
        // is the AI answer, not the transcript).
        let segs = self
            .shared
            .sessions
            .lock()
            .unwrap()
            .get(&session)
            .filter(|i| i.command.is_none())
            .and_then(|i| {
                let r = i.result.as_ref()?;
                // A plugin's AI text, with the dictation's spoken
                // "press enter".
                Some(match &i.applied {
                    Some(_) => murmur_core::paste::segments(text, r.press_enter),
                    None => r.paste_segments(),
                })
            })
            .unwrap_or_else(|| murmur_core::paste::segments(text, false));
        let steps = crate::paste::plan(&segs);
        if self.debug_on() {
            let names = step_names(&steps, prefs.paste_method);
            if let Some(i) = self.shared.sessions.lock().unwrap().get_mut(&session) {
                i.steps = names;
            }
        }
        let platform = self.platform.clone();
        let (cancelled, target, password_at_start) = {
            let mut g = self.shared.sessions.lock().unwrap();
            match g.get_mut(&session) {
                Some(i) => {
                    i.pasting = true;
                    (i.cancelled.clone(), i.target.clone(), i.password_at_start)
                }
                None => (Arc::default(), None, None),
            }
        };
        let plain = crate::paste::plain_text(text);
        move |over: Option<String>| {
            // D164: a paste plugin's AI step result replaces the plan.
            let (steps, plain) = match over {
                Some(t) => (
                    crate::paste::plan(&murmur_core::paste::segments(&t, false)),
                    crate::paste::plain_text(&t),
                ),
                None => (steps, plain),
            };
            // S13: only into the window the dictation started in,
            // and never into a password field that appeared since.
            let guard = |password_now: Option<bool>| {
                crate::paste::paste_guard(
                    target.as_ref(),
                    platform.focus_target().as_ref(),
                    password_at_start,
                    password_now,
                )
            };
            let first = if cancelled.load(Ordering::SeqCst) {
                Err(PASTE_CANCELLED.to_string())
            } else {
                let pw = if target.is_some() {
                    platform.focused_is_password()
                } else {
                    None
                };
                guard(pw).map_err(|g| {
                    if g == crate::paste::GuardFailure::Moved {
                        let _ = platform.copy_text(&plain);
                    }
                    g.message().to_string()
                })
            };
            first.and_then(|()| {
                let stop = || {
                    if cancelled.load(Ordering::SeqCst) {
                        return Some(PASTE_CANCELLED.to_string());
                    }
                    guard(None).err().map(|g| g.message().to_string())
                };
                run_paste_plan_until(&*platform, &steps, &prefs, &stop)
            })
        }
    }
}

/// Execute paste steps in order; the first failure stops the plan. `stop` is
/// checked before every step (cancel flag, focus guard); `Some(reason)` ends
/// the plan with that error.
pub fn run_paste_plan_until(
    platform: &dyn Platform,
    steps: &[crate::paste::Step],
    prefs: &Prefs,
    stop: &dyn Fn() -> Option<String>,
) -> Result<(), String> {
    use crate::paste::Step;
    let typed_prefs = Prefs {
        paste_method: crate::prefs::PasteMethod::Type,
        ..prefs.clone()
    };
    for step in steps {
        if let Some(why) = stop() {
            return Err(why);
        }
        match step {
            Step::Insert { text, typed: false } => platform.paste(text, prefs)?,
            Step::Insert { text, typed: true } => platform.paste(text, &typed_prefs)?,
            Step::Key(k) => platform.send_key(*k)?,
            Step::Pause(ms) => std::thread::sleep(Duration::from_millis(*ms)),
        }
    }
    Ok(())
}

/// Ends a watch as soon as the next dictation starts: its paste would
/// otherwise look like the user typing into the watched region.
struct StopOnNewDictation<'a> {
    inner: &'a mut dyn FieldReader,
    gen: u64,
    watch_gen: &'a AtomicU64,
}

impl FieldReader for StopOnNewDictation<'_> {
    fn read(&mut self) -> Read {
        if self.watch_gen.load(Ordering::SeqCst) != self.gen {
            return Read::FocusChanged;
        }
        self.inner.read()
    }

    /// No final read once the next dictation started: the field may
    /// already hold its paste.
    fn final_read(&mut self) -> Option<String> {
        if self.watch_gen.load(Ordering::SeqCst) != self.gen {
            return None;
        }
        self.inner.final_read()
    }
}
