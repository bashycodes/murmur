//! Notetaker (D45): record a meeting on this PC, then transcribe it into
//! "Me" / "Others" turns.
//!
//! * [`record`]: the microphone and the system audio (WASAPI loopback) as
//!   two aligned 16 kHz WAVs, written while recording.
//! * [`transcript`]: after the meeting ends, both files go through the
//!   long-recording engine (D44) and are merged by time.
//! * [`speakers`]: tells the Others apart as Speaker 1, 2, 3 (D223).
//! * [`store`]: the meetings folder next to the history; only the last
//!   [`store::KEEP_AUDIO`] meetings keep their audio.
//! * Summaries (D53): after a transcript is done, a summary job on the
//!   same queue asks the user's AI cleanup order for a summary and action
//!   items (`murmur_core::summary`), stored with the meeting; Regenerate
//!   ([`Meetings::summarise`]) runs it again.
//! * Questions (D229): [`Meetings::ask`] answers one from the transcript on
//!   the summaries' engine, and keeps both with the meeting.
//! * [`plugins`]: plugins that start when a meeting ends (D217), each once
//!   per meeting, on its first summary that works.
//!
//! [`Meetings`] is the service the shell drives (tray item, shortcut,
//! Meetings page). It is platform independent: the OS captures come in
//! through [`AudioSources`], and the transcription engine through an
//! [`EngineFactory`] that the shell points at **its own** router and
//! on-device engine, built per job on the job's worker thread. A router
//! holds one session at a time (D44), so sharing the dictation router
//! would cancel a dictation at every chunk; with its own engine, dictation
//! keeps working while a meeting records or transcribes.

/// The Notetaker switch (D51; on since D136, shipped as Beta). `false` = hidden: the shell builds no
/// [`Meetings`] service and no call detector at launch (no recorder, no
/// resumed transcription, nothing touches the microphone or system
/// audio), the tray has no meeting line, the meeting shortcut is not
/// installed, the meeting commands answer [`NOTETAKER_OFF_MSG`], and the
/// app window shows the static "coming later" Notetaker page. Meetings
/// already on disk are left as they are. This module and its tests are
/// unaffected. Re-enable with `true` here **and** `NOTETAKER_ENABLED` in
/// `ui/src/pages/notetaker.ts` (`notetaker_switch_matches_the_ui` keeps
/// the two equal).
pub const NOTETAKER_ENABLED: bool = true;

/// What a meeting command answers while the Notetaker is hidden.
pub const NOTETAKER_OFF_MSG: &str = "The Notetaker is not available in this version";

/// Regenerate without summaries configured (D53).
pub const SUMMARIES_OFF_MSG: &str = "Meeting summaries are off";

pub mod detect;
pub mod leak;
pub mod plugins;
pub mod record;
pub mod speakers;
pub mod store;
pub mod transcript;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use murmur_core::cleanup::Cleaner;
use murmur_core::config::{primary_language, SessionConfig};
use murmur_core::engines::{Engine, Function};
use murmur_core::summary::question;
use murmur_router::meeting::{ChunkTranscriber, MeetingParams};
use serde::Serialize;

use crate::action_run::Sending;
use plugins::PluginRun;
use record::{Clock, Recorder, Sink, Source};
use store::{Meeting, MeetingMeta, MeetingStore, MeetingSummary, Question, Status, SummaryStatus};
use transcript::{CancelSlot, FindSpeakers, AUTO, CANCELLED, MIXED};

/// Reports a capture that failed mid-recording (device unplugged).
pub type OnError = Arc<dyn Fn(String) + Send + Sync>;

/// The OS side of a recording.
pub trait AudioSources: Send + Sync {
    /// Start capturing the microphone into `mic` and what the PC plays
    /// into `system`, both as 16 kHz mono. Dropping the returned value
    /// stops both. An error = nothing is recorded.
    fn start(&self, mic: Sink, system: Sink, on_error: OnError) -> Result<Box<dyn Send>, String>;
}

/// Builds the engine one transcription job runs on (its own router).
pub type EngineFactory =
    Arc<dyn Fn() -> Result<Arc<dyn ChunkTranscriber + Send + Sync>, String> + Send + Sync>;
/// The session settings a job's chunks run with (languages, dictionary).
pub type SessionSource = Arc<dyn Fn() -> SessionConfig + Send + Sync>;
/// The language of a meeting nobody picked one for ([`default_language`]).
pub type LanguageSource = Arc<dyn Fn() -> String + Send + Sync>;
/// Wall clock, ms since the Unix epoch.
pub type WallClock = Arc<dyn Fn() -> u64 + Send + Sync>;
/// The cleaner a summary runs on: the user's AI cleanup order at that
/// moment (D53); `None` = no AI engine is on.
pub type SummaryEngine = Arc<dyn Fn() -> Option<Arc<dyn Cleaner>> + Send + Sync>;

/// The user's summary prompt at that moment (D216); `None` = Murmur's.
pub type SummaryPrompt = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Meeting summaries (D53): where they run and how.
#[derive(Clone)]
pub struct Summaries {
    pub engine: SummaryEngine,
    pub prompt: SummaryPrompt,
    /// The same for every job: the call timeout, the dictation flag to yield to
    /// and for how long. Each job sets the rest.
    pub options: murmur_core::summary::Options,
}

/// The transcript as the summary reads it: one `Me: …` / `Others: …` /
/// `Speaker 1: …` / `Dana: …` line per turn, without times or untranscribed
/// pieces. And whether a line's speaker is one told apart (D223): a name in
/// place of the number (D226) doesn't show it.
pub fn summary_input(m: &Meeting) -> (String, bool) {
    let said = |t: &&transcript::Turn| t.error.is_none() && !t.text.trim().is_empty();
    let turns: Vec<_> = m.turns.iter().filter(said).collect();
    let line = |t: &&transcript::Turn| format!("{}: {}", t.who(&m.speaker_names), t.text.trim());
    let lines: Vec<String> = turns.iter().map(line).collect();
    (lines.join("\n"), turns.iter().any(|t| t.voice.is_some()))
}

/// The session settings of a meeting's chunks: the user's dictation
/// settings (languages, dictionary, spoken cleanup and formatting) without
/// the AI cleanup pass (`raw_mode`): an LLM call per 30 s chunk would
/// multiply the time on a CPU-only PC, and a summary comes later from the
/// whole transcript.
pub fn session_config(prefs: &crate::prefs::Prefs) -> SessionConfig {
    let mut c = prefs.session_config();
    c.raw_mode = true;
    crate::core_adapter::to_core_session(&c)
}

/// The language of a meeting nobody picked one for (D215): OpenRouter's own
/// Language setting when it transcribes the meetings, else the one language
/// dictation is set to, else Automatic. The meeting's router never sees that
/// setting (`router_adapter::meeting_plan`): there it would win over the
/// page's pick and over a redo.
pub fn default_language(prefs: &crate::prefs::Prefs) -> String {
    let dev = &prefs.developer;
    let openrouter = dev.functions.get(Function::Meetings) == Some(Engine::OpenRouter);
    let theirs = &dev.cloud.openrouter.stt.language;
    primary_language(theirs)
        .filter(|_| openrouter)
        .or_else(|| {
            let c = session_config(prefs);
            c.forced_language().and_then(primary_language)
        })
        .unwrap_or_else(|| AUTO.into())
}

/// The app a meeting is recorded in, for the list: the exe in front
/// (`exe_name` form) unless that is nothing, the desktop/taskbar or
/// Murmur itself (the shortcut pressed from Settings).
pub fn front_app(exe: &str, own_exe: &str) -> Option<String> {
    let exe = exe.trim();
    (!exe.is_empty() && exe != "explorer.exe" && !exe.eq_ignore_ascii_case(own_exe))
        .then(|| exe.to_string())
}

/// Runs a meeting's chunks only while no dictation is running: before
/// each chunk it waits (up to `max_wait`) for `busy` to clear, so a long
/// transcription never competes with a dictation for the CPU. A chunk
/// already running finishes (at most 30 s of audio).
pub struct YieldToDictation {
    inner: Arc<dyn ChunkTranscriber + Send + Sync>,
    busy: Arc<AtomicBool>,
    max_wait: Duration,
    aborted: AtomicBool,
}

impl YieldToDictation {
    pub fn new(
        inner: Arc<dyn ChunkTranscriber + Send + Sync>,
        busy: Arc<AtomicBool>,
        max_wait: Duration,
    ) -> Self {
        YieldToDictation {
            inner,
            busy,
            max_wait,
            aborted: AtomicBool::new(false),
        }
    }
}

impl ChunkTranscriber for YieldToDictation {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> murmur_core::CommitResult {
        let t0 = Instant::now();
        while self.busy.load(Ordering::SeqCst)
            && !self.aborted.load(Ordering::SeqCst)
            && t0.elapsed() < self.max_wait
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.inner.transcribe_chunk(pcm, cfg)
    }

    fn abort(&self) {
        self.aborted.store(true, Ordering::SeqCst);
        self.inner.abort()
    }
}

/// Notes which route served each chunk of a job: a debug-log line per
/// chunk (route and engine, never the text) and a count per route.
pub struct RouteTally {
    inner: Arc<dyn ChunkTranscriber + Send + Sync>,
    counts: Mutex<std::collections::BTreeMap<String, u32>>,
    log: Box<dyn Fn(&str) + Send + Sync>,
}

impl RouteTally {
    pub fn new(
        inner: Arc<dyn ChunkTranscriber + Send + Sync>,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        RouteTally {
            inner,
            counts: Mutex::new(Default::default()),
            log: Box::new(log),
        }
    }

    /// Chunks per route so far.
    pub fn counts(&self) -> std::collections::BTreeMap<String, u32> {
        self.counts.lock().unwrap().clone()
    }
}

/// One chunk's route for the debug log: `route local`, `route remote
/// (server x, core y)`, `route cloud (openrouter-1, model z)`, plus the
/// fallback reason when the first route was not used.
pub fn route_line(r: &murmur_core::CommitResult) -> (String, String) {
    let Some(ri) = r.route.as_ref() else {
        return ("none".into(), "route none".into());
    };
    let route = if ri.engine.is_empty() {
        "none".to_string()
    } else {
        ri.engine.clone()
    };
    let mut engine: Vec<String> = Vec::new();
    for (k, v) in [
        ("provider", &ri.provider),
        ("model", &ri.model),
        ("server", &ri.server),
        ("core", &ri.server_core),
        ("fallback", &ri.fallback),
    ] {
        if let Some(v) = v {
            engine.push(format!("{k} {v}"));
        }
    }
    let line = if engine.is_empty() {
        format!("route {route}")
    } else {
        format!("route {route} ({})", engine.join(", "))
    };
    (route, line)
}

impl ChunkTranscriber for RouteTally {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> murmur_core::CommitResult {
        let r = self.inner.transcribe_chunk(pcm, cfg);
        let (route, line) = route_line(&r);
        let n = {
            let mut c = self.counts.lock().unwrap();
            *c.entry(route).or_default() += 1;
            c.values().sum::<u32>()
        };
        (self.log)(&format!(
            "chunk {n}: {} ms audio, {line}, {:?}",
            pcm.len() as u64 * 1000 / 16_000,
            r.status
        ));
        r
    }

    fn abort(&self) {
        self.inner.abort()
    }
}

fn log_line(what: &str) {
    eprintln!("[meetings] {what}");
    crate::debug_log::event("meetings", what);
}

/// What the tray, the indicator and the Meetings page show.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct View {
    /// The meeting being recorded now.
    pub recording: Option<Recording>,
    /// The meeting being transcribed now.
    pub transcribing: Option<Progress>,
    /// Meetings waiting for transcription after the current one.
    pub queued: usize,
    /// The meeting whose summary is being made now (D53).
    pub summarising: Option<String>,
    /// The meeting a question is being answered about (D229).
    pub asking: Option<String>,
    /// The last capture problem of this recording ("" = none).
    pub warning: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Recording {
    pub id: String,
    /// Wall clock (the page counts the elapsed time from it).
    pub started_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Progress {
    pub id: String,
    /// 0-100.
    pub percent: f32,
}

pub type Listener = Box<dyn Fn(&View) + Send + Sync>;

/// A queued piece of work: a meeting's transcription, its summary, or only
/// the plugins an earlier run of the app left waiting (D217; they follow
/// the other two too).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Job {
    Transcribe(String),
    Summarise(String),
    Plugins(String),
}

impl Job {
    fn id(&self) -> &str {
        match self {
            Job::Transcribe(id) | Job::Summarise(id) | Job::Plugins(id) => id,
        }
    }
}

struct Active {
    id: String,
    started_ms: u64,
    recorder: Recorder,
    capture: Box<dyn Send>,
}

struct Inner {
    store: MeetingStore,
    sources: Arc<dyn AudioSources>,
    engine: EngineFactory,
    session: SessionSource,
    language: LanguageSource,
    wall: WallClock,
    mono: Clock,
    params: MeetingParams,
    keep_audio: usize,
    find_speakers: Option<FindSpeakers>,
    summaries: Option<Summaries>,
    plugins: Option<Arc<dyn plugins::Plugins>>,
    listener: Mutex<Option<Listener>>,
    active: Mutex<Option<Active>>,
    job: Mutex<Option<Progress>>,
    /// The meeting being summarised and its job's cancel flag.
    summary_job: Mutex<Option<(String, Arc<AtomicBool>)>>,
    /// The same for the question being answered (D229).
    question_job: Mutex<Option<(String, Arc<AtomicBool>)>>,
    /// The same for the meeting whose plugins wait or run (D217).
    plugin_job: Mutex<Option<(String, Arc<AtomicBool>)>>,
    queue: Mutex<VecDeque<Job>>,
    /// A job left the queue and isn't over yet, its plugins included.
    working: AtomicBool,
    /// A recording ended and isn't in the queue yet.
    stopping: AtomicBool,
    warning: Mutex<String>,
    cancel: CancelSlot,
    /// Held while a meeting file is checked and written (delete vs. the
    /// job saving its result).
    io: Mutex<()>,
    jobs: Mutex<Sender<()>>,
}

impl Inner {
    fn view(&self) -> View {
        View {
            recording: self.active.lock().unwrap().as_ref().map(|a| Recording {
                id: a.id.clone(),
                started_ms: a.started_ms,
            }),
            transcribing: self.job.lock().unwrap().clone(),
            queued: self
                .queue
                .lock()
                .unwrap()
                .iter()
                .filter(|j| matches!(j, Job::Transcribe(_)))
                .count(),
            summarising: self
                .summary_job
                .lock()
                .unwrap()
                .as_ref()
                .map(|j| j.0.clone()),
            asking: self
                .question_job
                .lock()
                .unwrap()
                .as_ref()
                .map(|j| j.0.clone()),
            warning: self.warning.lock().unwrap().clone(),
        }
    }

    fn notify(&self) {
        let v = self.view();
        if let Some(l) = self.listener.lock().unwrap().as_ref() {
            l(&v);
        }
    }

    fn enqueue(&self, id: String) {
        self.push(Job::Transcribe(id));
    }

    fn push(&self, job: Job) {
        {
            let mut q = self.queue.lock().unwrap();
            if !q.contains(&job) {
                q.push_back(job);
            }
        }
        let _ = self.jobs.lock().unwrap().send(());
    }

    fn log(&self, what: &str) {
        log_line(what);
    }

    fn run_next(self: &Arc<Self>) -> bool {
        let job = {
            let mut q = self.queue.lock().unwrap();
            let job = q.pop_front();
            // The worker asks until there is none, so this ends up false.
            self.working.store(job.is_some(), Ordering::SeqCst);
            job
        };
        let Some(job) = job else {
            return false;
        };
        match &job {
            Job::Transcribe(id) => self.run_job(id),
            Job::Summarise(id) => self.run_summary(id),
            Job::Plugins(_) => {}
        }
        self.run_plugins(job.id());
        true
    }

    /// D217: `m` ends now (the caller saves): the plugins on at this moment
    /// are the only ones that will ever run for it.
    fn note_plugins(&self, m: &mut Meeting) {
        let on = self.plugins.as_ref().map(|p| p.on_now());
        let run = |id| PluginRun {
            id,
            ..PluginRun::default()
        };
        m.plugins = on.unwrap_or_default().into_iter().map(run).collect();
    }

    /// Run the plugins still waiting for meeting `id`, one after another,
    /// once it has a summary.
    fn run_plugins(self: &Arc<Self>, id: &str) {
        let Some(p) = self.plugins.clone() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        *self.plugin_job.lock().unwrap() = Some((id.to_string(), cancel.clone()));
        while self.run_plugin(id, &*p, &cancel) {}
        *self.plugin_job.lock().unwrap() = None;
    }

    /// Run the next plugin waiting for `id`; `false` = none can start now.
    /// Its start is saved before its first step, and that it sends right
    /// before it does ([`Self::mark_sent`]); one whose mark can't be saved
    /// doesn't go on. So it sends at most once, whatever happens after, and
    /// one the app closed on before that runs again, once.
    fn run_plugin(
        self: &Arc<Self>,
        id: &str,
        p: &dyn plugins::Plugins,
        cancel: &Arc<AtomicBool>,
    ) -> bool {
        let Some(m) = self.store.get(id) else {
            return false;
        };
        let Some(at) = m.plugins.iter().position(PluginRun::due) else {
            return false;
        };
        match summary_ready(&m) {
            // Queued: they run after that job.
            None => return false,
            Some(Err(why)) => {
                self.say_not_run(id, &why);
                return false;
            }
            Some(Ok(())) => {}
        }
        let plugin = m.plugins[at].id.clone();
        p.wait(&plugin, cancel);
        let m = {
            let _io = self.io.lock().unwrap();
            // Deleted, the app quits, or a Regenerate was asked for meanwhile.
            let ready = |m: &Meeting| {
                !cancel.load(Ordering::SeqCst) && summary_ready(m).is_some_and(|r| r.is_ok())
            };
            let Some(mut m) = self.store.get(id).filter(ready) else {
                return false;
            };
            let Some(r) = m.plugins.get_mut(at) else {
                return false;
            };
            r.tries += 1;
            r.at_ms = (self.wall)();
            r.text = plugins::STOPPED.into();
            if let Err(e) = self.store.save(&m) {
                self.log(&format!("save {id}: {e}"));
                return false;
            }
            m
        };
        let (me, meeting, stop) = (self.clone(), id.to_string(), cancel.clone());
        let sending: Sending = Arc::new(move || me.mark_sent(&meeting, at, &stop));
        // Its own thread, so a panic doesn't end the meetings' jobs.
        let ran = std::thread::scope(|s| s.spawn(|| p.run(&plugin, &m, cancel, sending)).join())
            .unwrap_or_else(|_| Some((false, crate::controller::ACTION_FAILED.into())));
        // Never the result's text: it can quote the meeting.
        let how = match &ran {
            Some((true, _)) => "worked",
            Some((false, _)) => "failed",
            None => "stopped before it sent anything",
        };
        let more = ran.is_some() && !cancel.load(Ordering::SeqCst);
        if let Some((ok, text)) = ran {
            let _io = self.io.lock().unwrap();
            if let Some(mut cur) = self.store.get(id) {
                if let Some(r) = cur.plugins.get_mut(at) {
                    (r.ran, r.ok, r.text) = (true, ok, text);
                }
                if let Err(e) = self.store.save(&cur) {
                    self.log(&format!("save {id}: {e}"));
                }
            }
        }
        self.log(&format!("plugin {plugin} for {id} {how}"));
        self.notify();
        more
    }

    /// Save that the plugin at `at` of meeting `id` sends now, so it never
    /// runs again. `false` = it must not: the meeting was deleted, the app
    /// quits, or this can't be saved.
    fn mark_sent(&self, id: &str, at: usize, cancel: &AtomicBool) -> bool {
        let _io = self.io.lock().unwrap();
        let Some(mut m) = self
            .store
            .get(id)
            .filter(|_| !cancel.load(Ordering::SeqCst))
        else {
            return false;
        };
        let Some(r) = m.plugins.get_mut(at) else {
            return false;
        };
        r.ran = true;
        let saved = self.store.save(&m);
        if let Err(e) = &saved {
            self.log(&format!("save {id}: {e}"));
        }
        saved.is_ok()
    }

    /// Say on the plugins still waiting for `id` why they didn't run.
    fn say_not_run(&self, id: &str, why: &str) {
        {
            let _io = self.io.lock().unwrap();
            let Some(mut m) = self.store.get(id) else {
                return;
            };
            for r in m.plugins.iter_mut().filter(|r| r.due()) {
                r.at_ms = (self.wall)();
                r.text = format!("Didn't run: {why}");
            }
            if let Err(e) = self.store.save(&m) {
                return self.log(&format!("save {id}: {e}"));
            }
        }
        self.log(&format!("plugins for {id} not run: no summary"));
        self.notify();
    }

    /// D53: queue a summary of `m` (a done meeting) and mark it pending in
    /// `m` (the caller saves). No-op without summaries.
    fn want_summary(&self, m: &mut Meeting) -> bool {
        if self.summaries.is_none() {
            return false;
        }
        m.summary = Some(MeetingSummary::pending(m.summary.as_ref()));
        true
    }

    /// Queue the summary a transcribed meeting still waits for: the last run
    /// did not finish it, or transcribing it again failed (D215).
    fn resume_summary(&self, m: &Meeting) {
        let pending = |s: &MeetingSummary| s.status == SummaryStatus::Pending;
        if m.status == Status::Done
            && self.summaries.is_some()
            && m.summary.as_ref().is_some_and(pending)
        {
            self.push(Job::Summarise(m.id.clone()));
        }
    }

    /// Make (or remake) a meeting's summary on the AI cleanup order.
    fn run_summary(&self, id: &str) {
        let Some(summaries) = self.summaries.clone() else {
            return;
        };
        let Some(m) = self.store.get(id) else { return };
        // One waiting to be transcribed again still has its transcript.
        if m.status != Status::Done && m.turns.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.summary_job.lock().unwrap() = Some((id.to_string(), cancel.clone()));
        self.notify();
        let t0 = Instant::now();
        let (input, numbered_speakers) = summary_input(&m);
        let opts = murmur_core::summary::Options {
            cancel,
            prompt: (summaries.prompt)(),
            context: m.context.clone(),
            numbered_speakers,
            ..summaries.options.clone()
        };
        let result = murmur_core::summary::summarise((summaries.engine)(), &input, &opts);
        {
            let _io = self.io.lock().unwrap();
            if let Some(mut cur) = self.store.get(id) {
                let mut s = MeetingSummary::pending(cur.summary.as_ref());
                match &result {
                    // Quit: stays pending, made at the next start.
                    Err(murmur_core::summary::SummaryError::Cancelled) => {}
                    Ok(r) => {
                        s = MeetingSummary {
                            v: store::SUMMARY_VERSION,
                            status: SummaryStatus::Done,
                            text: r.text.clone(),
                            action_items: r.action_items.clone(),
                            language: r.language.clone(),
                            engine: Some(r.engine.clone()),
                            model: r.model.clone(),
                            prompt_ignored: r.prompt_ignored,
                            // As sent: the box may have been edited since.
                            context: m.context.clone().filter(|_| !r.context_ignored),
                            context_ignored: r.context_ignored,
                            error: None,
                            made_ms: (self.wall)(),
                        };
                    }
                    Err(e) => {
                        s.status = SummaryStatus::Failed;
                        s.error = Some(e.to_string());
                    }
                }
                cur.summary = Some(s);
                if let Err(e) = self.store.save(&cur) {
                    self.log(&format!("save {id}: {e}"));
                }
            }
        }
        // Sizes, engine and time only, never the text.
        self.log(&match &result {
            Ok(r) => format!(
                "summarised {id}: {} chars in {} calls on {} in {} ms, {} action items",
                input.chars().count(),
                r.calls,
                r.engine,
                t0.elapsed().as_millis(),
                r.action_items.len()
            ),
            Err(e) => format!("summary of {id} stopped: {e}"),
        });
        *self.summary_job.lock().unwrap() = None;
        self.notify();
    }

    /// Save a finished answer (D229), unless it was cancelled meanwhile or the
    /// meeting is gone (`None`). One that can't be saved is in the error: it
    /// may have cost money.
    fn keep_answer(
        &self,
        id: &str,
        question: &str,
        answer: String,
        cancel: &AtomicBool,
    ) -> Result<Option<Question>, String> {
        let _io = self.io.lock().unwrap();
        let running = |_: &Meeting| !cancel.load(Ordering::SeqCst);
        let Some(mut m) = self.store.get(id).filter(running) else {
            return Ok(None);
        };
        let last = m.questions.last().map_or(0, |q| q.at_ms);
        let q = Question {
            at_ms: (self.wall)().max(last + 1),
            question: question.to_string(),
            answer,
        };
        m.questions.push(q.clone());
        match self.store.save(&m) {
            Ok(()) => Ok(Some(q)),
            Err(e) => {
                self.log(&format!("save {id}: {e}"));
                Err(format!("Not saved ({e}). The answer: {}", q.answer))
            }
        }
    }

    fn run_job(&self, id: &str) {
        let m = {
            // Read under the lock too: the page may be saving the context.
            let _io = self.io.lock().unwrap();
            let Some(mut m) = self.store.get(id).filter(|m| m.status != Status::Done) else {
                return;
            };
            m.status = Status::Transcribing;
            m.error = None;
            if let Err(e) = self.store.save(&m) {
                self.log(&format!("save {id}: {e}"));
            }
            m
        };
        *self.job.lock().unwrap() = Some(Progress {
            id: id.to_string(),
            percent: 0.0,
        });
        self.notify();
        let t0 = std::time::Instant::now();
        let paths = self.store.audio_paths(id);
        let mut last = -1i64;
        let mut tally: Option<Arc<RouteTally>> = None;
        let mut cfg = (self.session)();
        let language = m.language.clone().unwrap_or_else(|| (self.language)());
        let redo_others = transcript::use_language(&mut cfg, &language);
        let result = (self.engine)().and_then(|engine| {
            let jid = id.to_string();
            let t = Arc::new(RouteTally::new(engine, move |l| {
                log_line(&format!("{jid} {l}"))
            }));
            tally = Some(t.clone());
            transcript::transcribe_meeting(
                t,
                &cfg,
                [&paths[0], &paths[1]],
                self.params,
                &self.cancel,
                redo_others,
                self.find_speakers.as_ref(),
                |p| {
                    if p as i64 != last {
                        last = p as i64;
                        if let Some(j) = self.job.lock().unwrap().as_mut() {
                            j.percent = p;
                        }
                        self.notify();
                    }
                },
            )
        });
        *self.cancel.lock().unwrap() = None;
        let result = result.and_then(|(new, mut routes)| {
            // Nothing recognised leaves no piece to count: the ones tried.
            if routes.is_empty() {
                routes = tally.as_ref().map(|t| t.counts()).unwrap_or_default();
            }
            Ok((transcript::replacing(&m.turns, new)?, routes))
        });
        {
            let _io = self.io.lock().unwrap();
            match (&result, self.store.get(id)) {
                // Deleted while it ran.
                (_, None) => {}
                // Quit (or deleted): stays "transcribing", resumes next start.
                (Err(e), Some(_)) if e == CANCELLED => {}
                (Ok((turns, routes)), Some(mut cur)) => {
                    cur.turns = turns.clone();
                    // D226: their numbers are given anew.
                    cur.speaker_names.clear();
                    cur.language = Some(language);
                    cur.routes = routes.clone();
                    cur.status = Status::Done;
                    cur.error = None;
                    // D53: a new transcript gets a new summary.
                    let summarise = self.want_summary(&mut cur);
                    match self.store.save(&cur) {
                        Ok(()) if summarise => self.push(Job::Summarise(id.to_string())),
                        Ok(()) => {}
                        Err(e) => self.log(&format!("save {id}: {e}")),
                    }
                }
                (Err(e), Some(mut cur)) => {
                    cur.fail(e.clone());
                    if let Err(e) = self.store.save(&cur) {
                        self.log(&format!("save {id}: {e}"));
                    }
                    self.resume_summary(&cur);
                }
            }
        }
        self.log(&match &result {
            Ok((t, _)) => format!(
                "transcribed {id}: {} turns, {} ms audio in {} ms, chunks by route {:?}",
                t.len(),
                m.duration_ms,
                t0.elapsed().as_millis(),
                tally.as_ref().map(|t| t.counts()).unwrap_or_default()
            ),
            Err(e) => format!("transcription of {id} stopped: {e}"),
        });
        // Prune before the job is cleared, so a meeting seen done (no job
        // running) has had its old audio pruned too.
        self.prune();
        *self.job.lock().unwrap() = None;
        self.notify();
    }

    fn prune(&self) {
        let _io = self.io.lock().unwrap();
        let gone = self.store.prune_audio(self.keep_audio);
        if !gone.is_empty() {
            self.log(&format!("deleted {} old recording files", gone.len()));
        }
    }
}

/// D217: `m`'s plugins can start, as it has a summary, or why it has none.
/// `None` = it is still being made.
fn summary_ready(m: &Meeting) -> Option<Result<(), String>> {
    let why = |e: &Option<String>| Some(Err(e.clone().unwrap_or_default()));
    match (m.status, &m.summary) {
        (Status::Failed, _) => why(&m.error),
        (Status::Done, None) => Some(Err(SUMMARIES_OFF_MSG.into())),
        (Status::Done, Some(s)) => match s.status {
            SummaryStatus::Done => Some(Ok(())),
            SummaryStatus::Failed => why(&s.error),
            SummaryStatus::Pending => None,
        },
        _ => None,
    }
}

/// Run the calling thread below normal priority (Windows; elsewhere a
/// no-op), so the scheduler favours a dictation over a meeting job (D45).
pub fn lower_thread_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

fn worker(inner: Weak<Inner>, rx: Receiver<()>) {
    lower_thread_priority();
    while rx.recv().is_ok() {
        loop {
            let Some(i) = inner.upgrade() else { return };
            if !i.run_next() {
                break;
            }
        }
    }
}

/// The Notetaker service (module docs).
pub struct Meetings {
    inner: Arc<Inner>,
}

/// Construction options.
pub struct Options {
    pub dir: std::path::PathBuf,
    pub sources: Arc<dyn AudioSources>,
    pub engine: EngineFactory,
    pub session: SessionSource,
    pub language: LanguageSource,
    pub wall: WallClock,
    pub mono: Clock,
    pub params: MeetingParams,
    pub keep_audio: usize,
    /// D223: tells the Others apart; `None` = they stay Others.
    pub find_speakers: Option<FindSpeakers>,
    /// D53: summaries after transcription; `None` = none are made.
    pub summaries: Option<Summaries>,
    /// D217: the plugins to run after a meeting; `None` = none.
    pub plugins: Option<Arc<dyn plugins::Plugins>>,
}

impl Meetings {
    /// Starts the transcription worker. Call [`Meetings::recover`] once at
    /// startup to finish meetings the last run left unfinished.
    pub fn new(o: Options) -> Meetings {
        let (tx, rx) = mpsc::channel();
        let inner = Arc::new(Inner {
            store: MeetingStore::new(o.dir),
            sources: o.sources,
            engine: o.engine,
            session: o.session,
            language: o.language,
            wall: o.wall,
            mono: o.mono,
            params: o.params,
            keep_audio: o.keep_audio,
            find_speakers: o.find_speakers,
            summaries: o.summaries,
            plugins: o.plugins,
            listener: Mutex::new(None),
            active: Mutex::new(None),
            job: Mutex::new(None),
            summary_job: Mutex::new(None),
            question_job: Mutex::new(None),
            plugin_job: Mutex::new(None),
            queue: Mutex::new(VecDeque::new()),
            working: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            warning: Mutex::new(String::new()),
            cancel: Arc::new(Mutex::new(None)),
            io: Mutex::new(()),
            jobs: Mutex::new(tx),
        });
        let weak = Arc::downgrade(&inner);
        let _ = std::thread::Builder::new()
            .name("murmur-meeting-jobs".into())
            .spawn(move || worker(weak, rx));
        Meetings { inner }
    }

    /// Called on every change (recording started / stopped, progress,
    /// transcript done), from any thread.
    pub fn on_change(&self, f: impl Fn(&View) + Send + Sync + 'static) {
        *self.inner.listener.lock().unwrap() = Some(Box::new(f));
    }

    pub fn view(&self) -> View {
        self.inner.view()
    }

    /// Quitting now would interrupt something: a recording, a job that runs
    /// or waits, a question, or a meeting's plugins (which [`View`] leaves
    /// out). Asked in the order the work goes, so none slips through between.
    pub fn busy(&self) -> bool {
        let i = &self.inner;
        i.active.lock().unwrap().is_some()
            || i.stopping.load(Ordering::SeqCst)
            || {
                let q = i.queue.lock().unwrap();
                !q.is_empty() || i.working.load(Ordering::SeqCst)
            }
            || i.question_job.lock().unwrap().is_some()
    }

    pub fn store(&self) -> &MeetingStore {
        &self.inner.store
    }

    pub fn is_recording(&self) -> bool {
        self.inner.active.lock().unwrap().is_some()
    }

    /// Start recording. `app` = the app in front (shown in the list).
    pub fn start(&self, app: Option<String>) -> Result<String, String> {
        let i = &self.inner;
        let mut active = i.active.lock().unwrap();
        if active.is_some() {
            return Err("a meeting is already being recorded".into());
        }
        let started_ms = (i.wall)();
        let id = i.store.new_id(started_ms);
        let m = Meeting {
            id: id.clone(),
            started_ms,
            app,
            status: Status::Recording,
            ..Meeting::default()
        };
        i.store.save(&m)?;
        let started = Recorder::start(i.store.audio_paths(&id), i.mono.clone()).and_then(|rec| {
            let weak = Arc::downgrade(&self.inner);
            let on_error: OnError = Arc::new(move |e: String| {
                if let Some(i) = weak.upgrade() {
                    i.log(&format!("capture: {e}"));
                    *i.warning.lock().unwrap() = e;
                    i.notify();
                }
            });
            let cap = i
                .sources
                .start(rec.sink(Source::Mic), rec.sink(Source::System), on_error)?;
            Ok((rec, cap))
        });
        let (recorder, capture) = match started {
            Ok(x) => x,
            Err(e) => {
                let _ = i.store.delete(&id);
                drop(active);
                i.log(&format!("could not start recording: {e}"));
                *i.warning.lock().unwrap() = format!("Could not start recording: {e}");
                i.notify();
                return Err(e);
            }
        };
        *active = Some(Active {
            id: id.clone(),
            started_ms,
            recorder,
            capture,
        });
        drop(active);
        i.warning.lock().unwrap().clear();
        i.log(&format!("recording {id}"));
        i.notify();
        Ok(id)
    }

    /// Stop recording and queue the transcription. Returns the meeting id.
    pub fn stop(&self) -> Result<String, String> {
        let i = &self.inner;
        let a = {
            let mut active = i.active.lock().unwrap();
            let a = active.take().ok_or("no meeting is being recorded")?;
            i.stopping.store(true, Ordering::SeqCst);
            a
        };
        let stopped = self.stopped(a);
        i.stopping.store(false, Ordering::SeqCst);
        stopped
    }

    /// The rest of [`Self::stop`]: save the recording and queue what follows.
    fn stopped(&self, a: Active) -> Result<String, String> {
        let i = &self.inner;
        drop(a.capture);
        let rec = a.recorder.stop();
        // The page may be saving the context: the click on Stop leaves its box.
        let io = i.io.lock().unwrap();
        let mut m = i.store.get(&a.id).unwrap_or(Meeting {
            id: a.id.clone(),
            started_ms: a.started_ms,
            ..Meeting::default()
        });
        i.note_plugins(&mut m);
        match rec {
            Ok(r) => {
                m.duration_ms = r.duration_ms;
                m.system_silent = r.captured[1] == 0;
                m.status = Status::Transcribing;
                i.log(&format!(
                    "stopped {}: {} ms, mic {} / system {} samples",
                    a.id, r.duration_ms, r.captured[0], r.captured[1]
                ));
            }
            Err(e) => {
                m.status = Status::Failed;
                m.error = Some(e);
            }
        }
        i.store.save(&m)?;
        drop(io);
        if m.status == Status::Transcribing {
            i.enqueue(a.id.clone());
        } else {
            i.push(Job::Plugins(a.id.clone()));
        }
        i.notify();
        Ok(a.id)
    }

    /// Start, or stop a running recording. `Ok(true)` = recording now.
    pub fn toggle(&self, app: Option<String>) -> Result<bool, String> {
        if self.is_recording() {
            self.stop().map(|_| false)
        } else {
            self.start(app).map(|_| true)
        }
    }

    pub fn list(&self, query: &str) -> Vec<MeetingMeta> {
        let mut all = self.inner.store.list(query);
        // A plugin's mark says the app closed while it ran: not yet true
        // while it is running.
        if let Some((id, _)) = self.inner.plugin_job.lock().unwrap().as_ref() {
            for m in all.iter_mut().filter(|m| m.id == *id) {
                m.plugins.retain(|r| r.text != plugins::STOPPED);
            }
        }
        all
    }

    pub fn get(&self, id: &str) -> Option<Meeting> {
        self.inner.store.get(id)
    }

    /// Name the meeting (W25); a blank title brings back the default.
    pub fn rename(&self, id: &str, title: &str) -> Result<(), String> {
        let i = &self.inner;
        {
            let _io = i.io.lock().unwrap();
            let mut m = i.store.get(id).ok_or("no such meeting")?;
            let t: String = title.trim().chars().take(store::TITLE_MAX).collect();
            m.title = (!t.is_empty()).then_some(t);
            i.store.save(&m)?;
        }
        i.notify();
        Ok(())
    }

    /// D226: call voice `n` of the meeting `name` from now on, or its number
    /// again when that is blank ([`transcript::name_for`]). The summary there
    /// is stays. Not while it is transcribed again: that gives new numbers.
    pub fn name_speaker(&self, id: &str, n: u8, name: &str) -> Result<(), String> {
        let name = transcript::name_for(n, name)?;
        let i = &self.inner;
        {
            let _io = i.io.lock().unwrap();
            let mut m = i.store.get(id).ok_or("no such meeting")?;
            if m.status != Status::Done {
                return Err("the meeting is being transcribed".into());
            }
            if !m.turns.iter().any(|t| t.voice == Some(n)) {
                return Err("no such speaker".into());
            }
            match name {
                Some(name) => m.speaker_names.insert(n, name),
                None => m.speaker_names.remove(&n),
            };
            i.store.save(&m)?;
        }
        i.notify();
        Ok(())
    }

    /// D221: what the user wrote about the meeting, for its next summary;
    /// blank = nothing. Any time, also while it records or is summarised;
    /// the summary there is stays.
    pub fn set_context(&self, id: &str, text: &str) -> Result<(), String> {
        murmur_core::summary::check_context(text)?;
        let i = &self.inner;
        {
            let _io = i.io.lock().unwrap();
            let mut m = i.store.get(id).ok_or("no such meeting")?;
            m.context = Some(text.trim().to_string()).filter(|t| !t.is_empty());
            i.store.save(&m)?;
        }
        i.notify();
        Ok(())
    }

    /// The transcript as text (`[0:42] Me: …` per line).
    pub fn text(&self, id: &str) -> Result<String, String> {
        let m = self.get(id).ok_or("no such meeting")?;
        Ok(transcript::to_text(&m.turns, &m.speaker_names))
    }

    /// Delete a meeting (transcript and audio). Not while it records; a
    /// running transcription of it is cancelled, and its plugins send
    /// nothing more.
    pub fn delete(&self, id: &str) -> Result<bool, String> {
        let i = &self.inner;
        if i.active
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|a| a.id == id)
        {
            return Err("stop the recording first".into());
        }
        i.queue.lock().unwrap().retain(|q| q.id() != id);
        let deleted = {
            let _io = i.io.lock().unwrap();
            let deleted = i.store.delete(id)?;
            cancel_job(&i.plugin_job, Some(id));
            deleted
        };
        if i.job.lock().unwrap().as_ref().is_some_and(|j| j.id == id) {
            if let Some(c) = i.cancel.lock().unwrap().as_ref() {
                c.cancel();
            }
        }
        cancel_job(&i.summary_job, Some(id));
        cancel_job(&i.question_job, Some(id));
        i.notify();
        Ok(deleted)
    }

    /// D53 Regenerate: make the summary of a transcribed meeting again
    /// (or for the first time, for one transcribed before summaries). The
    /// old summary stays until the new one replaces it.
    pub fn summarise(&self, id: &str) -> Result<(), String> {
        let i = &self.inner;
        if i.summaries.is_none() {
            return Err(SUMMARIES_OFF_MSG.into());
        }
        if i.summary_job
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|j| j.0 == id)
            || i.queue
                .lock()
                .unwrap()
                .contains(&Job::Summarise(id.to_string()))
        {
            return Ok(());
        }
        {
            let _io = i.io.lock().unwrap();
            let mut m = i.store.get(id).ok_or("no such meeting")?;
            if m.status != Status::Done {
                return Err("the meeting has no transcript yet".into());
            }
            i.want_summary(&mut m);
            i.store.save(&m)?;
        }
        i.push(Job::Summarise(id.to_string()));
        i.notify();
        Ok(())
    }

    /// D229: answer `question` from the meeting's transcript and Context, on
    /// the summaries' engine, and keep both with the meeting. `None` = it was
    /// cancelled. Blocking, on the caller's thread and not as a queued job:
    /// it would wait there for a long transcription. One at a time.
    pub fn ask(&self, id: &str, question: &str) -> Result<Option<Question>, String> {
        let i = &self.inner;
        let question = question.trim();
        let summaries = i.summaries.clone().ok_or(SUMMARIES_OFF_MSG)?;
        let m = i.store.get(id).ok_or("no such meeting")?;
        if m.status != Status::Done {
            return Err("the meeting has no transcript yet".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut job = i.question_job.lock().unwrap();
            if job.is_some() {
                return Err("Another question is still being answered".into());
            }
            *job = Some((id.to_string(), cancel.clone()));
        }
        i.notify();
        let t0 = Instant::now();
        let (input, numbered_speakers) = summary_input(&m);
        let opts = murmur_core::summary::Options {
            cancel: cancel.clone(),
            context: m.context,
            numbered_speakers,
            ..summaries.options
        };
        let answer = question::ask((summaries.engine)(), &input, question, &opts);
        // Sizes, engine and time only, never the question or the answer.
        i.log(&match &answer {
            Ok(a) => format!(
                "answered a question about {id}: {} chars in {} calls on {} in {} ms",
                input.chars().count(),
                a.calls,
                a.engine,
                t0.elapsed().as_millis()
            ),
            Err(e) => format!("question about {id} stopped: {e}"),
        });
        let kept = match answer {
            Ok(a) => i.keep_answer(id, question, a.text, &cancel),
            Err(_) if cancel.load(Ordering::SeqCst) => Ok(None),
            Err(e) => Err(question::why(&e)),
        };
        // Cancelled, the next question may have its place already.
        i.question_job
            .lock()
            .unwrap()
            .take_if(|j| Arc::ptr_eq(&j.1, &cancel));
        i.notify();
        kept
    }

    /// Stop the question being answered, if there is one: at once for the
    /// page, though its engine may still be loading.
    pub fn cancel_question(&self) {
        if let Some((_, cancel)) = self.inner.question_job.lock().unwrap().take() {
            cancel.store(true, Ordering::SeqCst);
        }
        self.inner.notify();
    }

    /// Delete the question answered at `at_ms`, and its answer.
    pub fn delete_question(&self, id: &str, at_ms: u64) -> Result<(), String> {
        let i = &self.inner;
        {
            let _io = i.io.lock().unwrap();
            let mut m = i.store.get(id).ok_or("no such meeting")?;
            m.questions.retain(|q| q.at_ms != at_ms);
            i.store.save(&m)?;
        }
        i.notify();
        Ok(())
    }

    /// Transcribe a failed meeting again (its audio must still be there).
    pub fn retry(&self, id: &str) -> Result<(), String> {
        self.transcribe_again(id, None)
    }

    /// D215: transcribe a meeting again in `language`: [`AUTO`], [`MIXED`]
    /// or a language code. Its transcript stays until the new one is
    /// complete.
    pub fn set_language(&self, id: &str, language: &str) -> Result<(), String> {
        let l = primary_language(language).unwrap_or_else(|| AUTO.into());
        let code = (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase());
        if !code && l != AUTO && l != MIXED {
            return Err(format!("\"{language}\" is not a language code (he, en, …)"));
        }
        self.transcribe_again(id, Some(l))
    }

    fn transcribe_again(&self, id: &str, language: Option<String>) -> Result<(), String> {
        let i = &self.inner;
        {
            let _io = i.io.lock().unwrap();
            let mut m = i.store.get(id).ok_or("no such meeting")?;
            if matches!(m.status, Status::Recording | Status::Transcribing) {
                return Err("the meeting is still being recorded or transcribed".into());
            }
            if language.is_none() && m.error.is_none() {
                return Err("only a failed meeting can be transcribed again".into());
            }
            if !i.store.has_audio(id) {
                return Err("its recording was deleted".into());
            }
            m.language = language.or(m.language);
            m.status = Status::Transcribing;
            m.error = None;
            i.store.save(&m)?;
        }
        i.enqueue(id.to_string());
        i.notify();
        Ok(())
    }

    /// At startup: meetings the last run left recording or transcribing are
    /// transcribed now (their WAVs hold all but the last seconds); without
    /// audio they are marked failed. Old audio is pruned.
    pub fn recover(&self) {
        let i = &self.inner;
        for mut m in i.store.all().into_iter().rev() {
            // D217: plugins the last run had not started, or not yet said
            // why.
            let ready = summary_ready(&m).is_some_and(|r| r.is_ok());
            let due = |r: &PluginRun| r.due() && (ready || r.at_ms == 0);
            if !matches!(m.status, Status::Recording | Status::Transcribing) {
                i.resume_summary(&m);
                if m.plugins.iter().any(due) {
                    i.push(Job::Plugins(m.id.clone()));
                }
                continue;
            }
            if m.status == Status::Recording {
                // It ended when the app did.
                i.note_plugins(&mut m);
            }
            if !i.store.has_audio(&m.id) {
                m.fail("the recording was interrupted".into());
                let _ = i.store.save(&m);
                i.resume_summary(&m);
                i.push(Job::Plugins(m.id));
                continue;
            }
            if m.status == Status::Recording {
                let p = i.store.audio_path(&m.id, Source::Mic);
                if let Ok(r) = hound::WavReader::open(&p) {
                    m.duration_ms = r.duration() as u64 * 1000 / record::RATE;
                }
                m.status = Status::Transcribing;
                let _ = i.store.save(&m);
            }
            i.log(&format!("resuming {}", m.id));
            i.enqueue(m.id);
        }
        i.prune();
    }

    /// App quit: stop a recording (it is transcribed next start) and
    /// cancel a running transcription (resumed next start).
    pub fn shutdown(&self) {
        let i = &self.inner;
        i.queue.lock().unwrap().clear();
        if self.is_recording() {
            let _ = self.stop();
            i.queue.lock().unwrap().clear();
        }
        if let Some(c) = i.cancel.lock().unwrap().as_ref() {
            c.cancel();
        }
        cancel_job(&i.summary_job, None);
        cancel_job(&i.question_job, None);
        cancel_job(&i.plugin_job, None);
    }

    /// Wait for a change of a meeting that is being saved.
    pub fn finish_save(&self) {
        drop(self.inner.io.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

/// Cancel `job` if it is for meeting `id` (`None` = whichever it is for).
fn cancel_job(job: &Mutex<Option<(String, Arc<AtomicBool>)>>, id: Option<&str>) {
    if let Some((of, c)) = job.lock().unwrap().as_ref() {
        if id.is_none_or(|id| id == of) {
            c.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests;
