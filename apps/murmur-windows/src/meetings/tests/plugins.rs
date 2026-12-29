//! D217: plugins that start when a meeting ends, on the real job queue and
//! the real step runner; the webhook, the AI and the meetings are made up.

use super::*;
use crate::action_run::{Dictated, Runner, Sending};
use crate::core_api::{CoreApi, StubCore};
use crate::credentials::MemoryStore;
use crate::meetings::plugins::{
    dictated, sample, AppPlugins, Loading, PluginRun, Plugins, MAX_TRIES, NOT_ON, STOPPED,
    TRANSCRIPT,
};
use crate::prefs::Prefs;
use crate::webhook::Failure;
use murmur_core::actions::{render_body, Action};
use serde_json::Value;
use std::sync::RwLock;

/// Every POST: URL and body.
type Sent = Arc<Mutex<Vec<(String, String)>>>;

struct Hooked {
    r: Rig,
    prefs: Arc<RwLock<Prefs>>,
    llm: Arc<FakeLlm>,
    sent: Sent,
    /// What the plugins' AI step runs on.
    core: Arc<StubCore>,
    /// The app's flag: a dictation is running.
    dictating: Arc<AtomicBool>,
    /// This PC's AI model is loading.
    loading: Arc<AtomicBool>,
}

fn hook(id: &str, path: &str) -> Action {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "enabled": true, "trigger": {"kind": "meeting_end"},
        "entry": ["send"],
        "steps": [{"id": "send", "kind": "webhook", "url": format!("https://hooks.example.com/{path}")}],
    }))
    .unwrap()
}

/// [`hook`] with an AI step before the webhook.
fn ai_hook(id: &str, path: &str) -> Action {
    let mut a = hook(id, path);
    a.steps.push(
        serde_json::from_str(
            r#"{"id":"ai","kind":"interpret","prompt":"","fields":[{"name":"channel"}],"next":["send"]}"#,
        )
        .unwrap(),
    );
    a.entry = vec!["ai".into()];
    a
}

/// `/fail` answers 500 quoting what it got, `/panic` panics, others 200.
fn send(sent: Sent) -> crate::controller::WebhookSend {
    Arc::new(move |url: &str, body: &str, _: Option<(&str, &str)>| {
        sent.lock().unwrap().push((url.into(), body.into()));
        match url.rsplit('/').next() {
            Some("fail") => Err(Failure::Other(format!("could not take {body}"))),
            Some("panic") => panic!("a broken sender"),
            Some("hold") => {
                std::thread::sleep(Duration::from_millis(500));
                Ok(200)
            }
            _ => Ok(200),
        }
    })
}

fn stub_core() -> Arc<StubCore> {
    let core = StubCore::new();
    core.set_interpret_reply(Ok(r#"{"channel":"garden"}"#));
    Arc::new(core)
}

fn runner(sent: Sent, debug: Option<Arc<crate::debug_log::DebugLog>>) -> Runner {
    Runner {
        core: stub_core(),
        send: send(sent),
        script: Arc::new(|_: &std::path::Path, _: &str, _: &[(&str, &str)]| Err("no".into())),
        popup: Arc::new(|_: &str| {}),
        cancelled: Arc::default(),
        debug,
        selection: false,
        creds: MemoryStore::new(),
        yield_to: None,
        sending: None,
    }
}

/// Longer than any test runs: a wait ends by its flag, or the test fails.
const LONG: Duration = Duration::from_secs(60);

fn hooked(name: &str, items: Vec<Action>) -> Hooked {
    let llm = fake_llm(ANSWER);
    hooked_with(name, items, summaries_on(Some(llm.clone())), llm)
}

fn hooked_with(name: &str, items: Vec<Action>, s: Option<Summaries>, llm: Arc<FakeLlm>) -> Hooked {
    let prefs = Arc::new(RwLock::new(Prefs::default()));
    prefs.write().unwrap().voice_actions.items = items;
    let (sent, core) = (Sent::default(), stub_core());
    let (dictating, loading) = <(Arc<AtomicBool>, Arc<AtomicBool>)>::default();
    let p = app_plugins(&prefs, &sent, core.clone(), &dictating, &loading);
    Hooked {
        r: rig_plugins(name, false, s, Some(p)),
        prefs,
        llm,
        sent,
        core,
        dictating,
        loading,
    }
}

fn app_plugins(
    prefs: &Arc<RwLock<Prefs>>,
    sent: &Sent,
    core: Arc<dyn CoreApi>,
    dictating: &Arc<AtomicBool>,
    loading: &Arc<AtomicBool>,
) -> Arc<dyn Plugins> {
    let r = Runner {
        core,
        ..runner(sent.clone(), None)
    };
    let l = loading.clone();
    let loading: Loading = Arc::new(move || l.load(Ordering::SeqCst));
    let dictating = (dictating.clone(), LONG);
    Arc::new(AppPlugins::new(
        prefs.clone(),
        r,
        dictating,
        (loading, LONG),
    ))
}

/// Wait until `ok`.
fn until(what: &str, ok: impl Fn() -> bool) {
    let t0 = Instant::now();
    while !ok() {
        assert!(t0.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Long enough for a run that should not have started to show.
fn a_while() {
    std::thread::sleep(Duration::from_millis(200));
}

impl Rig {
    /// The meeting once nothing is queued or running for it.
    fn settle(&self, id: &str) -> Meeting {
        let t0 = Instant::now();
        loop {
            // A second job right behind the first shows in the queue.
            let idle = self.m.inner.queue.lock().unwrap().is_empty();
            let v = self.m.view();
            let m = self.m.get(id).unwrap();
            let summary = m.summary.as_ref().map(|s| s.status);
            let waiting = summary == Some(SummaryStatus::Pending);
            // One without a summary to run on is done once it says why.
            let ready = m.status == Status::Done && summary == Some(SummaryStatus::Done);
            let due = |p: &PluginRun| p.due() && (ready || p.at_ms == 0);
            let running = m.plugins.iter().any(|p| due(p) || p.text == STOPPED);
            let busy = v.transcribing.is_some()
                || v.summarising.is_some()
                || self.m.inner.plugin_job.lock().unwrap().is_some();
            let ended = matches!(m.status, Status::Done | Status::Failed);
            if idle && ended && !waiting && !running && !busy {
                return m;
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "stuck: {m:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Hooked {
    fn posts(&self) -> Vec<String> {
        let sent = self.sent.lock().unwrap();
        let last = |u: &str| u.rsplit('/').next().unwrap().to_string();
        sent.iter().map(|(u, _)| last(u)).collect()
    }

    /// Regenerate with another answer, and wait for it.
    fn regenerate(&self, id: &str, gist: &str) -> Meeting {
        *self.llm.answer.lock().unwrap() = format!("SUMMARY:\n{gist}\nACTION ITEMS:\n- None");
        self.r.m.summarise(id).unwrap();
        let m = self.r.settle(id);
        assert_eq!(m.summary.as_ref().unwrap().text, gist);
        m
    }

    /// Record a meeting and wait until its plugin waits (nothing sent yet).
    fn record_until_it_waits(&self) -> String {
        let id = self.r.record_two_party();
        until("the plugin's turn", || {
            self.r.m.inner.plugin_job.lock().unwrap().is_some()
                && self.r.m.get(&id).unwrap().summary.unwrap().status == SummaryStatus::Done
        });
        a_while();
        id
    }

    fn set(flag: &Arc<AtomicBool>, on: bool) {
        flag.store(on, Ordering::SeqCst);
    }

    /// The app started again on the same folder.
    fn restarted(&self) -> Meetings {
        let idle = Arc::default();
        let p = app_plugins(
            &self.prefs,
            &self.sent,
            self.core.clone(),
            &idle,
            &self.loading,
        );
        let m = Meetings::new(Options {
            dir: self.r.dir.clone(),
            sources: Arc::new(FakeSources {
                sinks: Sinks::default(),
                fail: true,
            }),
            engine: Arc::new(|| Err("not needed".into())),
            session: Arc::new(SessionConfig::default),
            language: Arc::new(|| AUTO.into()),
            wall: Arc::new(|| 9),
            mono: Arc::new(|| 9),
            params: MeetingParams::default(),
            keep_audio: store::KEEP_AUDIO,
            find_speakers: None,
            summaries: summaries_on(Some(self.llm.clone())),
            plugins: Some(p),
        });
        m.recover();
        m
    }
}

/// `m` as a file left by a transcription that failed.
fn failed_transcription(r: &Rig, id: &str) {
    let mut m = r.m.get(id).unwrap();
    m.status = Status::Failed;
    m.error = Some("made up".into());
    r.m.store().save(&m).unwrap();
}

/// Noted when the meeting ended, nothing done or said yet.
fn waiting(id: &str) -> PluginRun {
    PluginRun {
        id: id.into(),
        ..PluginRun::default()
    }
}

fn texts(m: &Meeting) -> Vec<&str> {
    m.plugins.iter().map(|p| p.text.as_str()).collect()
}

#[test]
fn it_runs_once_and_never_again_on_regenerate_retranscribe_or_restart() {
    let h = hooked("plugonce", vec![hook("va_a", "a")]);
    let id = h.r.record_two_party();
    let m = h.r.settle(&id);
    assert_eq!(h.posts(), ["a"]);
    assert!(m.plugins[0].ok && m.plugins[0].at_ms > 0, "{m:?}");
    assert_eq!(texts(&m), ["Sent to webhook"]);
    let body: Value = serde_json::from_str(&h.sent.lock().unwrap()[0].1).unwrap();
    assert_eq!(body["text"], "A made-up planning call.");
    assert_eq!(body["fields"]["meeting.action_items"], "Me: send the plan");

    h.regenerate(&id, "Second take.");
    // Transcribed again, which makes a new summary: what the language menu
    // does too, from a file that only had its state set back.
    failed_transcription(&h.r, &id);
    let calls = h.r.asr.calls.load(Ordering::SeqCst);
    let summaries = h.llm.seen.lock().unwrap().len();
    h.r.m.retry(&id).unwrap();
    until("a new summary", || {
        h.llm.seen.lock().unwrap().len() > summaries
    });
    assert!(h.r.asr.calls.load(Ordering::SeqCst) > calls);
    let m = h.r.settle(&id);
    // A restart: the same folder, a new service.
    h.r.m.recover();
    let _after = h.restarted();
    a_while();
    assert_eq!(h.posts(), ["a"], "once per meeting");
    assert_eq!(h.r.settle(&id).plugins, m.plugins);
}

/// A failed summary doesn't use up the run: the first one that works does.
#[test]
fn a_failed_summary_says_why_and_the_first_good_one_runs_them_once() {
    let works = Arc::new(AtomicBool::new(false));
    let (llm, on) = (fake_llm(ANSWER), works.clone());
    let l = llm.clone();
    let s = Summaries {
        engine: Arc::new(move || {
            on.load(Ordering::SeqCst)
                .then(|| l.clone() as Arc<dyn Cleaner>)
        }),
        // D216: a summary by the user's own prompt starts them like any other.
        prompt: Arc::new(|| Some("Only the risks.".into())),
        options: murmur_core::summary::Options::default(),
    };
    let h = hooked_with(
        "plugfail",
        vec![hook("va_a", "a"), hook("va_b", "b")],
        Some(s),
        llm,
    );
    let (id, again) = (h.r.record_two_party(), h.r.record_two_party());
    for id in [&id, &again] {
        let m = h.r.settle(id);
        assert_eq!(m.summary.as_ref().unwrap().status, SummaryStatus::Failed);
        for p in &m.plugins {
            assert!(p.due() && !p.ok && p.at_ms > 0, "{p:?}");
            let why = "Didn't run: Summaries need AI cleanup";
            assert!(p.text.starts_with(why), "{p:?}");
        }
    }
    assert!(h.posts().is_empty());
    works.store(true, Ordering::SeqCst);
    // Regenerate.
    let m = h.regenerate(&id, "Made later.");
    assert_eq!(h.posts(), ["a", "b"]);
    assert!(m.plugins.iter().all(|p| p.ran && p.ok), "{m:?}");
    let body: Value = serde_json::from_str(&h.sent.lock().unwrap()[0].1).unwrap();
    assert_eq!(body["text"], "Made later.");
    h.regenerate(&id, "Once more.");
    assert_eq!(h.posts().len(), 2, "once per meeting");
    // Transcribing it again (the language menu, D215).
    h.r.m.set_language(&again, "en").unwrap();
    until("the second meeting's", || h.posts().len() == 4);
    h.r.settle(&again);
    h.regenerate(&again, "Once more.");
    assert_eq!(h.posts(), ["a", "b", "a", "b"]);
}

/// What an app update waits for (D232): from the recording to the end of the
/// last plugin there is no moment that looks free.
#[test]
fn a_meeting_is_busy_until_its_last_plugin_is_done() {
    let h = hooked("plugbusy", vec![hook("va_a", "hold"), hook("va_b", "b")]);
    assert!(!h.r.m.busy());
    std::thread::scope(|s| {
        let watch = s.spawn(|| {
            until("the recording", || h.r.m.busy());
            loop {
                let busy = h.r.m.busy();
                if h.posts().len() == 2 {
                    return;
                }
                assert!(busy, "free before {:?}", h.posts());
            }
        });
        h.r.record_two_party();
        until("the first POST", || h.posts() == ["hold"]);
        // Nothing the page shows says so.
        let v = h.r.m.view();
        assert_eq!((v.queued, v.transcribing, v.summarising), (0, None, None));
        watch.join().unwrap();
    });
    until("free again", || !h.r.m.busy());
}

#[test]
fn a_failed_transcription_says_why_and_a_retry_runs_it() {
    let h = hooked("plugasr", vec![hook("va_a", "a")]);
    // Its engine can't load: the job fails, as when a model is missing.
    let live = h.r.m.start(None).unwrap();
    let (mic, sys) = two_party();
    h.r.play(&mic, &sys, |_| true);
    let audio = h.r.m.store().audio_paths(&live);
    h.r.m
        .inner
        .active
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .recorder
        .stop()
        .unwrap();
    let kept = audio.clone().map(|p| std::fs::read(p).unwrap());
    for p in &audio {
        std::fs::write(p, b"not a recording").unwrap();
    }
    h.r.m.recover();
    let m = h.r.settle(&live);
    assert_eq!(m.status, Status::Failed);
    let why = format!("Didn't run: {}", m.error.as_deref().unwrap());
    assert_eq!(texts(&m), [why]);
    assert!(m.plugins[0].due() && m.plugins[0].at_ms > 0);
    assert!(h.posts().is_empty());
    for (p, b) in audio.iter().zip(kept) {
        std::fs::write(p, b).unwrap();
    }
    h.r.m.retry(&live).unwrap();
    until("the run", || h.posts() == ["a"]);
    assert_eq!(texts(&h.r.settle(&live)), ["Sent to webhook"]);
    // The recording itself is gone: the reason is there after a restart.
    let lost = Meeting {
        id: "m1".into(),
        status: Status::Recording,
        ..Meeting::default()
    };
    h.r.m.store().save(&lost).unwrap();
    h.r.m.recover();
    let m = h.r.settle("m1");
    assert_eq!(texts(&m), ["Didn't run: the recording was interrupted"]);
}

#[test]
fn with_summaries_off_it_says_so() {
    let h = hooked_with("plugoff", vec![hook("va_a", "a")], None, fake_llm(ANSWER));
    let id = h.r.record_two_party();
    let m = h.r.settle(&id);
    assert_eq!(texts(&m), [format!("Didn't run: {SUMMARIES_OFF_MSG}")]);
    assert!(h.posts().is_empty());
}

#[test]
fn a_failing_plugin_does_not_stop_the_next_ones() {
    let items = ["fail", "panic", "ok"].map(|p| hook(&format!("va_{p}"), p));
    let h = hooked("plugtwo", items.to_vec());
    let id = h.r.record_two_party();
    let m = h.r.settle(&id);
    assert_eq!(h.posts(), ["fail", "panic", "ok"], "in the list's order");
    let ok: Vec<bool> = m.plugins.iter().map(|p| p.ok).collect();
    assert_eq!(ok, [false, false, true], "{:?}", m.plugins);
    assert!(texts(&m)[0].starts_with("Webhook failed"), "{m:?}");
    assert_eq!(texts(&m)[2], "Sent to webhook");
    // The queue lives: the next meeting runs them too.
    let next = h.r.record_two_party();
    h.r.settle(&next);
    assert_eq!(h.posts().len(), 6);
}

#[test]
fn a_meeting_recorded_before_the_plugin_was_on_never_starts_it() {
    let mut off = hook("va_a", "a");
    off.enabled = false;
    let h = hooked("plugold", vec![off]);
    let id = h.r.record_two_party();
    assert!(h.r.settle(&id).plugins.is_empty());
    h.prefs.write().unwrap().voice_actions.items[0].enabled = true;
    h.regenerate(&id, "Made after the switch.");
    h.r.m.recover();
    a_while();
    assert!(h.posts().is_empty());
    // On at the end, off again before the summary: not run either.
    h.r.asr.hold.store(1, Ordering::SeqCst);
    let second = h.r.record_two_party();
    h.prefs.write().unwrap().voice_actions.items[0].enabled = false;
    h.r.asr.hold.store(0, Ordering::SeqCst);
    assert_eq!(texts(&h.r.settle(&second)), [NOT_ON]);
    // That was its turn: on again, it still never runs for this one.
    h.prefs.write().unwrap().voice_actions.items[0].enabled = true;
    h.regenerate(&second, "Made with it on.");
    assert!(h.posts().is_empty());
}

#[test]
fn it_waits_for_a_dictation_and_isnt_marked_while_it_does() {
    let h = hooked("plugwait", vec![hook("va_a", "a")]);
    Hooked::set(&h.dictating, true);
    let id = h.record_until_it_waits();
    assert!(h.posts().is_empty());
    let m = h.r.m.get(&id).unwrap();
    assert_eq!(m.plugins, [waiting("va_a")], "nothing to say yet");
    Hooked::set(&h.dictating, false);
    assert_eq!(texts(&h.r.settle(&id)), ["Sent to webhook"]);
    assert_eq!(h.posts(), ["a"]);
}

#[test]
fn a_dictation_stops_the_ai_step_and_it_is_asked_again_after() {
    let h = hooked("plugyield", vec![ai_hook("va_a", "a")]);
    h.core.set_interpret_delay(LONG);
    let id = h.r.record_two_party();
    until("the AI call", || h.core.interprets().len() == 1);
    // The card doesn't say it was cut off while it runs.
    assert_eq!(h.r.m.get(&id).unwrap().plugins[0].text, STOPPED);
    assert!(h.r.m.list("")[0].plugins.is_empty());
    // A dictation starts: the call ends now, not after its minute, and no
    // other starts while the dictation runs.
    Hooked::set(&h.dictating, true);
    until("the call stopped", || h.core.interprets_aborted() == 1);
    a_while();
    assert_eq!(h.core.interprets().len(), 1);
    assert!(h.posts().is_empty());
    h.core.set_interpret_delay(Duration::ZERO);
    Hooked::set(&h.dictating, false);
    let m = h.r.settle(&id);
    assert_eq!(texts(&m), ["Sent to webhook"]);
    assert_eq!(h.core.interprets().len(), 2);
    assert_eq!(h.posts(), ["a"]);
    let body: Value = serde_json::from_str(&h.sent.lock().unwrap()[0].1).unwrap();
    assert_eq!(body["fields"]["channel"], "garden");
}

#[test]
fn deleting_the_meeting_stops_its_plugins_before_anything_is_sent() {
    // During the wait for a dictation.
    let h = hooked("plugdel", vec![hook("va_a", "a"), hook("va_b", "b")]);
    Hooked::set(&h.dictating, true);
    let id = h.record_until_it_waits();
    assert!(h.r.m.delete(&id).unwrap());
    let idle = |h: &Hooked| h.r.m.inner.plugin_job.lock().unwrap().is_none();
    // It ends without waiting for the dictation.
    until("the end of the wait", || idle(&h));
    Hooked::set(&h.dictating, false);
    a_while();
    assert!(h.posts().is_empty() && h.r.m.get(&id).is_none());

    // Between the steps: the AI has read the meeting, nothing is sent yet.
    let h = hooked("plugdelai", vec![ai_hook("va_a", "a"), hook("va_b", "b")]);
    h.core.set_interpret_delay(LONG);
    let id = h.r.record_two_party();
    until("the AI call", || h.core.interprets().len() == 1);
    assert!(h.r.m.delete(&id).unwrap());
    until("the end of the run", || idle(&h));
    until("the call stopped", || h.core.interprets_aborted() == 1);
    a_while();
    assert!(h.posts().is_empty() && h.r.m.get(&id).is_none());

    // Between two plugins: the first one's POST is out, the second's never.
    let h = hooked("plugdeltwo", vec![hook("va_a", "hold"), hook("va_b", "b")]);
    let id = h.r.record_two_party();
    until("the first POST", || h.posts() == ["hold"]);
    assert!(h.r.m.delete(&id).unwrap());
    until("the end of the run", || idle(&h));
    assert_eq!(h.posts(), ["hold"]);
    assert!(h.r.m.get(&id).is_none(), "its result doesn't bring it back");
}

#[test]
fn quitting_before_anything_is_sent_keeps_the_run_for_the_next_start() {
    // During the wait, and during the AI step.
    for ai in [false, true] {
        let item = if ai {
            ai_hook("va_a", "a")
        } else {
            hook("va_a", "a")
        };
        let h = hooked(if ai { "plugquitai" } else { "plugquit" }, vec![item]);
        Hooked::set(&h.dictating, !ai);
        let id = if ai {
            h.core.set_interpret_delay(LONG);
            let id = h.r.record_two_party();
            until("the AI call", || h.core.interprets().len() == 1);
            id
        } else {
            h.record_until_it_waits()
        };
        h.r.m.shutdown();
        until("the end", || {
            h.r.m.inner.plugin_job.lock().unwrap().is_none()
        });
        let left = h.r.m.get(&id).unwrap().plugins.remove(0);
        assert!(left.due() && left.tries == u32::from(ai), "{left:?}");
        assert!(h.posts().is_empty());
        h.core.set_interpret_delay(Duration::ZERO);
        let _next = h.restarted();
        until("the run", || h.posts() == ["a"]);
        assert_eq!(texts(&h.r.settle(&id)), ["Sent to webhook"]);
    }
}

#[test]
fn an_ai_step_waits_for_this_pcs_model_to_load() {
    let h = hooked("plugload", vec![hook("va_a", "a"), ai_hook("va_b", "b")]);
    Hooked::set(&h.loading, true);
    let mut m = sample();
    m.id = "m5".into();
    m.status = Status::Done;
    m.plugins = vec![waiting("va_a"), waiting("va_b")];
    h.r.m.store().save(&m).unwrap();
    h.r.m.recover();
    until("the one without an AI step", || h.posts() == ["a"]);
    a_while();
    assert!(h.core.interprets().is_empty());
    assert_eq!(h.r.m.get("m5").unwrap().plugins[1], waiting("va_b"));
    Hooked::set(&h.loading, false);
    let m = h.r.settle("m5");
    assert_eq!(texts(&m), ["Sent to webhook", "Sent to webhook"]);
}

#[test]
fn a_restart_runs_only_what_had_not_started() {
    let items = ["a", "b", "c"].map(|p| hook(&format!("va_{p}"), p));
    let h = hooked("plugrestart", items.to_vec());
    // The app closed while the first of the three was sending.
    let mut m = sample();
    m.id = "m5".into();
    m.status = Status::Done;
    let cut_off = PluginRun {
        id: "va_a".into(),
        ran: true,
        tries: 1,
        at_ms: 4,
        ok: false,
        text: STOPPED.into(),
    };
    m.plugins = vec![cut_off, waiting("va_b"), waiting("va_c")];
    h.r.m.store().save(&m).unwrap();
    // One the app closed on while it still recorded: it ends now.
    let live = h.r.m.start(None).unwrap();
    h.r.m.recover();
    until("both runs", || {
        !h.r.m.get("m5").unwrap().plugins.iter().any(PluginRun::due)
    });
    // A run is saved as started before it is sent.
    until("both posts", || h.posts().len() >= 2);
    a_while();
    let got = h.r.m.get("m5").unwrap();
    assert_eq!(got.plugins[0], m.plugins[0], "started before: never again");
    assert_eq!(h.posts()[..2], ["b", "c"]);
    let live: Vec<_> = h.r.m.get(&live).unwrap().plugins;
    assert_eq!(live.len(), 3, "{live:?}");
}

/// D240: a backup made while the meeting was recorded, transcribed or
/// summarised, restored where it has ended and was sent since.
#[test]
fn a_restored_meeting_is_not_sent_again() {
    let h = hooked("plugrestored", vec![hook("va_a", "a")]);
    let id = h.r.record_two_party();
    let ended = h.r.settle(&id);
    assert!(h.r.m.store().has_audio(&id));
    let (calls, asked) = (
        h.r.asr.calls.load(Ordering::SeqCst),
        h.llm.seen.lock().unwrap().len(),
    );
    let pending = store::MeetingSummary::default();
    let recorded = |status| Meeting {
        status,
        turns: Vec::new(),
        summary: None,
        plugins: Vec::new(),
        ..ended.clone()
    };
    for m in [
        recorded(Status::Recording),
        recorded(Status::Transcribing),
        Meeting {
            summary: Some(pending),
            plugins: vec![waiting("va_a")],
            ..ended.clone()
        },
    ] {
        let v = crate::backup::settled(serde_json::to_value(&m).unwrap());
        h.r.m
            .store()
            .save(&serde_json::from_value(v).unwrap())
            .unwrap();
        let after = h.restarted();
        h.r.m.recover();
        a_while();
        let got = after.get(&id).unwrap();
        assert!(matches!(got.status, Status::Done | Status::Failed));
        assert_eq!(got.turns, m.turns);
        assert_eq!(h.posts(), ["a"], "{m:?}");
        assert_eq!(h.r.asr.calls.load(Ordering::SeqCst), calls);
        assert_eq!(h.llm.seen.lock().unwrap().len(), asked);
    }
    // One that wasn't finished can still be, and sends nothing then either.
    let v = crate::backup::settled(serde_json::to_value(recorded(Status::Recording)).unwrap());
    h.r.m
        .store()
        .save(&serde_json::from_value(v).unwrap())
        .unwrap();
    h.r.m.retry(&id).unwrap();
    assert!(!h.r.settle(&id).turns.is_empty());
    a_while();
    assert_eq!(h.posts(), ["a"]);
}

/// The app killed at this moment and started again: it has only the files.
fn killed(h: &Hooked, name: &str) -> Hooked {
    let next = hooked(name, h.prefs.read().unwrap().voice_actions.items.clone());
    std::fs::create_dir_all(&next.r.dir).unwrap();
    for f in std::fs::read_dir(&h.r.dir).unwrap().map(Result::unwrap) {
        std::fs::copy(f.path(), next.r.dir.join(f.file_name())).unwrap();
    }
    next
}

/// An AI step that crashes the app must not do so at every start.
#[test]
fn a_run_killed_before_it_sent_anything_runs_once_more_and_no_third_time() {
    let h = hooked("plugkill", vec![ai_hook("va_a", "a")]);
    h.core.set_interpret_delay(LONG);
    let id = h.r.record_two_party();
    until("the AI call", || h.core.interprets().len() == 1);

    // This time it works: sent, and that was it.
    let works = killed(&h, "plugkillok");
    works.r.m.recover();
    until("the run", || works.posts() == ["a"]);
    assert_eq!(texts(&works.r.settle(&id)), ["Sent to webhook"]);

    // Or it is killed there again.
    let again = killed(&h, "plugkilltwice");
    again.core.set_interpret_delay(LONG);
    again.r.m.recover();
    until("the second call", || again.core.interprets().len() == 1);
    let third = killed(&again, "plugkillend");
    third.r.m.recover();
    third.r.m.summarise(&id).unwrap();
    until("a new summary", || {
        third.llm.seen.lock().unwrap().len() == 1
    });
    a_while();
    assert!(third.core.interprets().is_empty() && third.posts().is_empty());
    let m = third.r.m.get(&id).unwrap();
    assert_eq!((texts(&m), m.plugins[0].tries), (vec![STOPPED], MAX_TRIES));
    for h in [h, again] {
        h.r.m.shutdown();
    }
}

#[test]
fn a_run_killed_once_it_sends_never_runs_again() {
    for item in [hook("va_a", "hold"), ai_hook("va_a", "hold")] {
        let h = hooked("plugkillsent", vec![item]);
        let id = h.r.record_two_party();
        until("the POST", || h.posts() == ["hold"]);
        let next = killed(&h, "plugkillnext");
        next.r.m.recover();
        a_while();
        assert!(next.posts().is_empty());
        let m = next.r.m.get(&id).unwrap();
        assert_eq!((texts(&m), m.plugins[0].ran), (vec![STOPPED], true));
        h.r.settle(&id);
    }
}

/// The app's real router and cloud gate, on a user's own AI server whose
/// first answer takes too long.
#[cfg(feature = "cloud")]
mod own_ai_server {
    use super::*;
    use crate::router_adapter::RouterAdapter;
    use murmur_cloud::testing::{MockServer, Reply};
    use murmur_router::{CleanupRoute, CloudProvider, RouterConfig};

    fn event(text: &str) -> String {
        let v = serde_json::json!({"id": "c", "choices": [{"delta": {"content": text}}]});
        format!("data: {v}\n\n")
    }

    fn server() -> (Arc<RouterAdapter>, MockServer) {
        let srv = MockServer::start(|_, i| match i {
            0 => Reply::sse(&[event("x").as_str(); 600], Duration::from_millis(20)),
            _ => {
                let fields = event(r#"{"channel":"garden"}"#);
                Reply::sse(&[&fields, "data: [DONE]\n\n"], Duration::ZERO)
            }
        });
        let mut c = RouterConfig {
            allow_server: false,
            allow_cloud_cleanup: true,
            cleanup_order: vec![CleanupRoute::Cloud],
            ..Default::default()
        };
        c.cloud.provider = CloudProvider::LiteLlm;
        c.cloud.custom_cleanup.base_url = srv.url("");
        c.cloud.custom_cleanup.model = "example-chat-model".into();
        c.cloud.custom_cleanup.consent_host = "127.0.0.1".into();
        c.cloud.custom_cleanup.consent_at_ms = 1;
        (RouterAdapter::new(c, None, None), srv)
    }

    /// What the AI cleanup of a dictation gets now.
    fn cleanup(core: &RouterAdapter) -> Result<String, String> {
        let cl = core.router().cleanup_cleaner(None).unwrap();
        let p = murmur_core::command::build_prompt("made up", None);
        cl.clean(&p, Instant::now() + Duration::from_secs(5))
            .map_err(|e| e.to_string())
    }

    #[test]
    fn a_dictation_that_stops_a_plugin_gets_its_cleanup_and_the_plugin_ends_after() {
        let (core, srv) = server();
        let prefs = Arc::new(RwLock::new(Prefs::default()));
        prefs.write().unwrap().voice_actions.items = vec![ai_hook("va_a", "a")];
        let (sent, dictating) = <(Sent, Arc<AtomicBool>)>::default();
        let p = app_plugins(&prefs, &sent, core.clone(), &dictating, &Arc::default());
        let s = summaries_on(Some(fake_llm(ANSWER)));
        let r = rig_plugins("plugcloud", false, s, Some(p));
        let id = r.record_two_party();
        until("the AI call", || srv.count() == 1);
        Hooked::set(&dictating, true);
        until("the call stopped", || srv.aborted_streams() == 1);
        assert!(cleanup(&core).is_ok(), "{:?}", cleanup(&core));
        assert!(sent.lock().unwrap().is_empty());
        Hooked::set(&dictating, false);
        assert_eq!(texts(&r.settle(&id)), ["Sent to webhook"]);
        let body: Value = serde_json::from_str(&sent.lock().unwrap()[0].1).unwrap();
        assert_eq!(body["fields"]["channel"], "garden");
    }

    #[test]
    fn esc_on_a_shortcut_plugin_leaves_the_next_cleanup_its_ai() {
        let (core, srv) = server();
        let sent = Sent::default();
        let r = Runner {
            core: core.clone(),
            ..runner(sent.clone(), None)
        };
        let esc = r.cancelled.clone();
        let run = std::thread::spawn(move || {
            let mut a = ai_hook("va_a", "a");
            a.trigger = serde_json::from_str(r#"{"kind": "hold", "chord": "Ctrl+Alt+A"}"#).unwrap();
            let d = crate::action_run::Dictated {
                text: "made up".into(),
                ..Default::default()
            };
            r.run(&a, &d, None, false, None).0
        });
        until("the AI call", || srv.count() == 1);
        Hooked::set(&esc, true);
        run.join().unwrap();
        until("the call stopped", || srv.aborted_streams() == 1);
        assert!(cleanup(&core).is_ok(), "{:?}", cleanup(&core));
        assert!(sent.lock().unwrap().is_empty());
    }
}

#[test]
fn its_start_is_in_the_file_before_it_runs_and_its_sending_before_it_sends() {
    struct Peek(Mutex<Vec<PluginRun>>, PathBuf);
    impl Plugins for Peek {
        fn on_now(&self) -> Vec<String> {
            vec!["va_a".into()]
        }
        fn wait(&self, _: &str, _: &AtomicBool) {}
        fn run(
            &self,
            _: &str,
            m: &Meeting,
            _: &Arc<AtomicBool>,
            sending: Sending,
        ) -> Option<(bool, String)> {
            let look = || {
                let mut m = MeetingStore::new(self.1.clone()).get(&m.id).unwrap();
                self.0.lock().unwrap().push(m.plugins.remove(0));
            };
            look();
            assert!(sending());
            look();
            Some((true, "fine".into()))
        }
    }
    let p = Arc::new(Peek(Mutex::default(), tmp("plugmark")));
    let s = summaries_on(Some(fake_llm(ANSWER)));
    let r = rig_plugins("plugmark", false, s, Some(p.clone()));
    let m = r.settle(&r.record_two_party());
    let during = p.0.lock().unwrap().clone();
    let marks: Vec<_> = during.iter().map(|r| (r.tries, r.ran)).collect();
    assert_eq!(marks, [(1, false), (1, true)]);
    assert!(during.iter().all(|r| r.text == STOPPED), "{during:?}");
    assert_eq!(texts(&m), ["fine"]);
}

#[test]
fn a_body_template_escapes_every_meeting_value() {
    let names = ["title", "summary", "action_items", "transcript", "start"];
    let mut m = sample();
    // Quotes, a backslash, line breaks and Hebrew in each text value.
    let nasty = "He said \"כן\"\\\nשורה שנייה";
    m.title = Some(nasty.into());
    m.turns[0].text = nasty.into();
    let s = m.summary.as_mut().unwrap();
    s.text = nasty.into();
    s.action_items = vec![nasty.into(), "Others: \"מחר\"".into()];
    let template: Vec<String> = names
        .iter()
        .map(|n| format!(r#""{n}": "{{{{fields.meeting.{n}}}}}""#))
        .collect();
    let template = format!(r#"{{"text": "{{{{text}}}}", {}}}"#, template.join(", "));
    assert_eq!(murmur_core::actions::check_body(&template), Ok(()));

    let mut a = hook("va_t", "t");
    a.steps[0].kind = murmur_core::actions::StepKind::Webhook {
        url: "https://hooks.example.com/t".into(),
        body: template.clone(),
        key_header: String::new(),
    };
    let sent = Sent::default();
    let d = dictated(&m, 1_790_000_600_000);
    let (report, _) = runner(sent.clone(), None).run(&a, &d, None, false, None);
    assert_eq!(report.pill(false), Some(("Sent to webhook".into(), false)));
    let raw = sent.lock().unwrap()[0].1.clone();
    let got: Value = serde_json::from_str(&raw).unwrap_or_else(|e| panic!("{e}: {raw}"));
    for n in ["title", "summary"] {
        assert_eq!(got[n], nasty, "{n}");
    }
    assert_eq!(got["text"], nasty);
    assert_eq!(got["action_items"], format!("{nasty}\nOthers: \"מחר\""));
    assert_eq!(
        got["transcript"],
        transcript::to_text(&m.turns, &m.speaker_names)
    );
    assert_eq!(got["start"], "2026-09-21T14:13:20.000Z");
    assert!(raw.contains(r#"\"כן\"\\\nשורה שנייה"#), "{raw}");
    assert!(!raw.contains('\n'), "no bare line break: {raw}");
    // A dictation has no meeting: its values are empty, never an error.
    let plain = crate::webhook::body("hi", "hi", "", 1, None);
    let empty: Value = serde_json::from_str(&render_body(&template, &plain)).unwrap();
    assert_eq!(
        (&empty["title"], &empty["text"]),
        (&"".into(), &"hi".into())
    );
}

/// Other people's words leave the PC only when the Body names them.
#[test]
fn a_webhook_gets_the_transcript_only_when_its_body_names_it_a_script_always() {
    use murmur_core::actions::StepKind;
    let mut m = sample();
    m.app = Some("calls.exe".into());
    let d = dictated(&m, 1);
    let transcript = transcript::to_text(&m.turns, &m.speaker_names);
    let url = "https://hooks.example.com/t".to_string();
    let post = |body: &str, dry: bool| {
        let sent = Sent::default();
        let mut a = hook("va_t", "t");
        a.steps[0].kind = StepKind::Webhook {
            url: url.clone(),
            body: body.into(),
            key_header: String::new(),
        };
        let (_, steps) = runner(sent.clone(), None).run(&a, &d, None, dry, None);
        let sent = sent.lock().unwrap().first().map(|s| s.1.clone());
        (sent, steps[0].input.clone())
    };
    // No Body: title, start time, summary, action items and send time, as the
    // editor says; no transcript, no app. A dry run shows just that.
    let (body, _) = post(" \n", false);
    let body = body.unwrap();
    assert_eq!(post("", true).1, body);
    let v: Value = serde_json::from_str(&body).unwrap();
    let fields: Vec<_> = v["fields"].as_object().unwrap().keys().cloned().collect();
    let mut want = ["title", "start", "summary", "action_items"].map(|n| format!("meeting.{n}"));
    want.sort();
    assert_eq!(fields, want);
    assert_eq!(
        (&v["text"], &v["raw"], &v["app"]),
        (&d.text.clone().into(), &d.raw.clone().into(), &"".into())
    );
    assert_eq!(v["time"], "1970-01-01T00:00:00.001Z");
    for turn in &m.turns {
        assert!(!body.contains(&turn.text.replace('"', "\\\"")), "{body}");
    }
    // A Body sends what it names, the transcript too.
    let (body, _) = post(r#"{"t": "{{fields.meeting.title}}"}"#, false);
    assert_eq!(body.unwrap(), r#"{"t": "Garden \"open day\" planning"}"#);
    let (body, _) = post(r#"{"t": "{{ fields.meeting.transcript }}"}"#, false);
    let v: Value = serde_json::from_str(&body.unwrap()).unwrap();
    assert_eq!(v["t"], transcript);
    // A script runs on this PC and always gets it.
    let got = Arc::new(Mutex::new(String::new()));
    let g = got.clone();
    let r = Runner {
        script: Arc::new(
            move |_: &std::path::Path, stdin: &str, _: &[(&str, &str)]| {
                *g.lock().unwrap() = stdin.into();
                Err("no".into())
            },
        ),
        ..runner(Sent::default(), None)
    };
    let mut a = hook("va_t", "t");
    a.steps[0].kind = StepKind::Script {
        path: "x.py".into(),
    };
    r.run(&a, &d, None, false, None);
    let v: Value = serde_json::from_str(&got.lock().unwrap()).unwrap();
    assert_eq!(v["fields"][TRANSCRIPT], transcript);
    assert_eq!(v["app"], "calls.exe");
}

/// D221: the context is for the summary's engine only: every step works from
/// this value, and it is the same with a context as without.
#[test]
fn no_plugin_gets_the_meetings_context() {
    let all = |d: &Dictated| format!("{:?}", (&d.raw, &d.text, &d.app, &d.ai_text, &d.fields));
    let mut m = sample();
    let without = all(&dictated(&m, 1));
    m.context = Some(NOTE.into());
    m.summary.as_mut().unwrap().context = Some(NOTE.into());
    let d = dictated(&m, 1);
    assert_eq!(all(&d), without);
    // A Body that asks for it anyway gets nothing.
    let mut a = hook("va_t", "t");
    a.steps[0].kind = murmur_core::actions::StepKind::Webhook {
        url: "https://hooks.example.com/t".into(),
        body: r#"{"c": "{{fields.meeting.context}}"}"#.into(),
        key_header: String::new(),
    };
    let sent = Sent::default();
    runner(sent.clone(), None).run(&a, &d, None, false, None);
    assert_eq!(sent.lock().unwrap()[0].1, r#"{"c": ""}"#);
}

#[test]
fn an_ai_step_reads_the_summary_and_its_fields_join_the_meetings() {
    let a = ai_hook("va_t", "t");
    let sent = Sent::default();
    let d = dictated(&sample(), 1);
    let (_, steps) = runner(sent.clone(), None).run(&a, &d, None, false, None);
    let read = &steps[0].input;
    assert!(read.contains(&d.text), "{read}");
    assert!(read.starts_with("Meeting: Garden \"open day\" planning\nStarted: 2026-"));
    assert!(read.ends_with("Action items:\nMe: print the poster\nOthers: להזמין כיסאות"));
    let body: Value = serde_json::from_str(&sent.lock().unwrap()[0].1).unwrap();
    assert_eq!(body["fields"]["channel"], "garden");
    assert_eq!(
        body["fields"]["meeting.title"],
        "Garden \"open day\" planning"
    );
}

#[test]
fn meeting_text_never_reaches_the_debug_log() {
    let path = tmp("pluglog").join("debug.jsonl");
    let sink = crate::debug_log::FileSink::new(path.clone());
    let log = Arc::new(crate::debug_log::DebugLog::new(Box::new(sink), true, false));
    let items = vec![hook("va_f", "fail")];
    let prefs = Arc::new(RwLock::new(Prefs::default()));
    prefs.write().unwrap().voice_actions.items = items;
    let sent = Sent::default();
    let r = runner(sent.clone(), Some(log.clone()));
    let never: Loading = Arc::new(|| false);
    let idle = (Arc::default(), Duration::ZERO);
    let p = AppPlugins::new(prefs, r, idle, (never, Duration::ZERO));
    let (ok, text) = p
        .run("va_f", &sample(), &Arc::default(), Arc::new(|| true))
        .unwrap();
    assert!(!ok && text.starts_with("Webhook failed"), "{text}");
    assert_eq!(sent.lock().unwrap().len(), 1);
    // The log works, and only this line is in it.
    log.event("check", "written");
    assert!(log.flush(Duration::from_secs(5)));
    let lines = std::fs::read_to_string(&path).unwrap();
    assert_eq!(lines.lines().count(), 1, "{lines}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
