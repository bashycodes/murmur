//! D217: plugins that start when a meeting ends (`Trigger::MeetingEnd`).
//!
//! When a recording stops, the plugins switched on for it are written into
//! the meeting's file ([`Meeting::plugins`]), and nothing ever adds to that
//! list later. That list is both rules at once: a meeting recorded before a
//! plugin existed or was on never has it, and a plugin is marked in it right
//! before it sends, so no regenerate, new transcription or restart runs it
//! again. Its start is marked too: one the app closed on before it sent
//! anything runs again, once. They run on the meetings' job thread, one after
//! another, once the meeting has its first summary. A failed transcription or
//! summary only leaves its reason: they still run on the first one that works.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use murmur_core::actions::Action;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::store::{title_of, Meeting, MeetingSummary, SummaryStatus};
use super::transcript::{to_text, Speaker, Turn};
use crate::action_run::{Dictated, Runner, Sending};
use crate::prefs::Prefs;
use crate::voice_actions::{after_meeting, Outcome, Sink};

/// One plugin of a meeting: waiting, or how its one run went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginRun {
    /// The plugin's id.
    pub id: String,
    /// It sent, failed, or was off when its turn came: never again.
    pub ran: bool,
    /// How often it started.
    pub tries: u32,
    /// Wall clock (ms) of `text`; 0 = nothing to say yet.
    pub at_ms: u64,
    pub ok: bool,
    /// What the Plugins page says: the run's result, or why it didn't run.
    pub text: String,
}

/// A second start is for one the app closed on before it sent anything. No
/// third: the AI step may be what closes the app.
pub const MAX_TRIES: u32 = 2;

impl PluginRun {
    pub fn due(&self) -> bool {
        !self.ran && self.tries < MAX_TRIES
    }
}

/// Said until the run reports: the app closed or crashed in the middle.
pub const STOPPED: &str = "Murmur closed while it ran";
/// Switched off, deleted or changed between the meeting and its summary.
pub const NOT_ON: &str = "Didn't run: it was off when the summary was ready";

/// What the Notetaker needs of the app's plugins.
pub trait Plugins: Send + Sync {
    /// Ids of the plugins to run after a meeting that ends now, in order.
    fn on_now(&self) -> Vec<String>;
    /// Wait until plugin `id` may start, or `cancel` (the meeting was
    /// deleted, the app quits).
    fn wait(&self, id: &str, cancel: &AtomicBool);
    /// Run plugin `id` on `m`, asking `sending` right before its webhook or
    /// script starts: whether it worked, and the line to show. `None` =
    /// `cancel` or `sending` stopped it before it sent anything.
    fn run(
        &self,
        id: &str,
        m: &Meeting,
        cancel: &Arc<AtomicBool>,
        sending: Sending,
    ) -> Option<(bool, String)>;
}

/// This PC's AI model is still loading (the app just started).
pub type Loading = Arc<dyn Fn() -> bool + Send + Sync>;

/// The app's plugins (`prefs.voice_actions`) on the shared step runner.
pub struct AppPlugins {
    prefs: Arc<RwLock<Prefs>>,
    runner: Runner,
    /// A dictation is running: a plugin waits for it, at most this long.
    dictating: (Arc<AtomicBool>, Duration),
    /// One with an AI step waits for the model too, at most this long.
    loading: (Loading, Duration),
}

impl AppPlugins {
    pub fn new(
        prefs: Arc<RwLock<Prefs>>,
        runner: Runner,
        dictating: (Arc<AtomicBool>, Duration),
        loading: (Loading, Duration),
    ) -> Self {
        AppPlugins {
            prefs,
            // The steps' failures can quote what was sent (a server's or an
            // AI's message): meeting text, so never in the debug log.
            runner: Runner {
                debug: None,
                yield_to: Some(dictating.clone()),
                ..runner
            },
            dictating,
            loading,
        }
    }

    /// Plugin `id` as saved now, if it still runs after a meeting.
    fn saved(&self, id: &str) -> Option<Action> {
        let p = self.prefs.read().unwrap();
        let mut all = p.voice_actions.items.iter();
        all.find(|a| a.id == id && after_meeting(a)).cloned()
    }
}

impl Plugins for AppPlugins {
    fn on_now(&self) -> Vec<String> {
        let p = self.prefs.read().unwrap();
        let on = p.voice_actions.items.iter().filter(|a| after_meeting(a));
        on.map(|a| a.id.clone()).collect()
    }

    fn wait(&self, id: &str, cancel: &AtomicBool) {
        let ai = self.saved(id).is_some_and(|a| a.interpret().is_some());
        let (busy, max) = &self.dictating;
        let (loading, load_max) = &self.loading;
        let t = Instant::now();
        while !cancel.load(Ordering::SeqCst)
            && ((busy.load(Ordering::SeqCst) && t.elapsed() < *max)
                || (ai && t.elapsed() < *load_max && loading()))
        {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn run(
        &self,
        id: &str,
        m: &Meeting,
        cancel: &Arc<AtomicBool>,
        sending: Sending,
    ) -> Option<(bool, String)> {
        let Some(a) = self.saved(id) else {
            return Some((false, NOT_ON.into()));
        };
        let runner = Runner {
            cancelled: cancel.clone(),
            sending: Some(sending),
            ..self.runner.clone()
        };
        let d = dictated(m, crate::debug_log::now_unix_ms());
        let (report, _) = runner.run(&a, &d, None, false, None);
        // Stopped in the AI step (`Runner::run`), or before the output.
        if report.cancelled() || report.0 == [(Sink::Action, Outcome::Done)] {
            return None;
        }
        let (text, failed) = report.pill(false).unwrap_or_default();
        Some((!failed, text))
    }
}

/// The field with the whole transcript: a webhook gets it only when its
/// Body names it (`Runner::run`).
pub const TRANSCRIPT: &str = "meeting.transcript";

/// `m` as a plugin's steps get it: the plain text is the summary, and every
/// value is a field (`{{fields.meeting.title}}` in a webhook's body, as a
/// contact field's `.phone` is, D211), so an app version that doesn't know
/// them still accepts the plugin.
pub fn dictated(m: &Meeting, now_ms: u64) -> Dictated {
    let s = m.summary.clone().unwrap_or_default();
    let start = murmur_core::clock::iso8601_ms(m.started_ms);
    let title = title_of(m);
    let items = s.action_items.join("\n");
    // An AI step reads content only from its text, so it gets everything but
    // the transcript, which is far too long for one call.
    let mut ai_text = format!("Meeting: {title}\nStarted: {start}\n\n{}", s.text);
    if !items.is_empty() {
        ai_text += &format!("\n\nAction items:\n{items}");
    }
    let values = [
        ("meeting.title", title),
        ("meeting.summary", s.text.clone()),
        ("meeting.action_items", items),
        (TRANSCRIPT, to_text(&m.turns, &m.speaker_names)),
        ("meeting.start", start),
    ];
    Dictated {
        raw: s.text.clone(),
        text: s.text,
        app: m.app.clone().unwrap_or_default(),
        now_ms,
        ai_text: Some(ai_text),
        fields: values
            .into_iter()
            .map(|(k, v)| (k.to_string(), Value::String(v)))
            .collect::<Map<_, _>>(),
    }
}

/// The made-up meeting an editor Test run uses. Its quotes, line breaks and
/// Hebrew show that a body template escapes them.
pub fn sample() -> Meeting {
    let turn = |speaker, start_ms, text: &str| Turn {
        speaker,
        voice: None,
        start_ms,
        end_ms: start_ms + 4_000,
        text: text.into(),
        error: None,
    };
    Meeting {
        id: "sample".into(),
        started_ms: 1_790_000_000_000,
        duration_ms: 600_000,
        title: Some("Garden \"open day\" planning".into()),
        turns: vec![
            turn(
                Speaker::Me,
                2_000,
                "Let's call it \"open day\" on the poster.",
            ),
            turn(Speaker::Others, 8_000, "מצוין, אני אזמין כיסאות."),
        ],
        summary: Some(MeetingSummary {
            status: SummaryStatus::Done,
            text: "The garden \"open day\" is on Sunday.\n\nKey points:\n- הכיסאות יוזמנו השבוע"
                .into(),
            action_items: vec![
                "Me: print the poster".into(),
                "Others: להזמין כיסאות".into(),
            ],
            ..MeetingSummary::default()
        }),
        ..Meeting::default()
    }
}
