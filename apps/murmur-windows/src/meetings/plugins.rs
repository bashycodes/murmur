//! D217: plugins that start when a meeting ends (`Trigger::MeetingEnd`).
//!
//! When a recording stops, the plugins switched on for it are written into
//! the meeting's file ([`Meeting::plugins`]), and nothing ever adds to that
//! list later. That list is both rules at once: a meeting recorded before a
//! plugin existed or was on never has it, and a plugin that ran is marked
//! before it starts, so no regenerate, new transcription or restart runs it
//! again. They run on the meetings' job thread, one after another, once the
//! first summary is there; without one each is marked with the reason.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use murmur_core::actions::Action;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::store::{title_of, Meeting, MeetingSummary, SummaryStatus};
use super::transcript::{to_text, Speaker, Turn};
use crate::action_run::{Dictated, Runner};
use crate::prefs::Prefs;
use crate::voice_actions::after_meeting;

/// One plugin of a meeting: waiting, or how its one run went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginRun {
    /// The plugin's id.
    pub id: String,
    /// Wall clock (ms) of its run; 0 = still waiting for the summary.
    pub at_ms: u64,
    pub ok: bool,
    /// What the Plugins page says: the run's result, or why it didn't run.
    pub text: String,
}

impl PluginRun {
    pub fn due(&self) -> bool {
        self.at_ms == 0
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
    /// Run plugin `id` on `m`: whether it worked, and the line to show.
    fn run(&self, id: &str, m: &Meeting) -> (bool, String);
}

/// The app's plugins (`prefs.voice_actions`) on the shared step runner.
pub struct AppPlugins {
    prefs: Arc<RwLock<Prefs>>,
    runner: Runner,
    /// A dictation is running: a plugin waits for it, at most `max_wait`.
    dictating: Arc<AtomicBool>,
    max_wait: Duration,
}

impl AppPlugins {
    pub fn new(
        prefs: Arc<RwLock<Prefs>>,
        runner: Runner,
        dictating: Arc<AtomicBool>,
        max_wait: Duration,
    ) -> Self {
        AppPlugins {
            prefs,
            // The steps' failures can quote what was sent (a server's or an
            // AI's message): meeting text, so never in the debug log.
            runner: Runner {
                debug: None,
                ..runner
            },
            dictating,
            max_wait,
        }
    }
}

impl Plugins for AppPlugins {
    fn on_now(&self) -> Vec<String> {
        let p = self.prefs.read().unwrap();
        let on = p.voice_actions.items.iter().filter(|a| after_meeting(a));
        on.map(|a| a.id.clone()).collect()
    }

    fn run(&self, id: &str, m: &Meeting) -> (bool, String) {
        // shortcut: a dictation started during the AI step shares the engine
        // with it for up to that step's timeout; abort and redo the call as
        // summaries do when that is felt.
        let t0 = Instant::now();
        while self.dictating.load(Ordering::SeqCst) && t0.elapsed() < self.max_wait {
            std::thread::sleep(Duration::from_millis(50));
        }
        let saved: Option<Action> = {
            let p = self.prefs.read().unwrap();
            let mut all = p.voice_actions.items.iter();
            all.find(|a| a.id == id && after_meeting(a)).cloned()
        };
        let Some(a) = saved else {
            return (false, NOT_ON.into());
        };
        let d = dictated(m, crate::debug_log::now_unix_ms());
        let (report, _) = self.runner.run(&a, &d, None, false, None);
        let (text, failed) = report.pill(false).unwrap_or_default();
        (!failed, text)
    }
}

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
        ("title", title),
        ("summary", s.text.clone()),
        ("action_items", items),
        ("transcript", to_text(&m.turns)),
        ("start", start),
    ];
    Dictated {
        raw: s.text.clone(),
        text: s.text,
        app: m.app.clone().unwrap_or_default(),
        now_ms,
        ai_text: Some(ai_text),
        fields: values
            .into_iter()
            .map(|(k, v)| (format!("meeting.{k}"), Value::String(v)))
            .collect::<Map<_, _>>(),
    }
}

/// The made-up meeting an editor Test run uses. Its quotes, line breaks and
/// Hebrew show that a body template escapes them.
pub fn sample() -> Meeting {
    let turn = |speaker, start_ms, text: &str| Turn {
        speaker,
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
