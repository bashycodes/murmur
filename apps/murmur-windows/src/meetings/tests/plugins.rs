//! D217: plugins that start when a meeting ends, on the real job queue and
//! the real step runner; the webhook, the AI and the meetings are made up.

use super::*;
use crate::action_run::Runner;
use crate::core_api::StubCore;
use crate::credentials::MemoryStore;
use crate::meetings::plugins::{dictated, sample, AppPlugins, PluginRun, Plugins, NOT_ON, STOPPED};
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
}

fn hook(id: &str, path: &str) -> Action {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "enabled": true, "trigger": {"kind": "meeting_end"},
        "entry": ["send"],
        "steps": [{"id": "send", "kind": "webhook", "url": format!("https://hooks.example.com/{path}")}],
    }))
    .unwrap()
}

/// `/fail` answers 500 quoting what it got, `/panic` panics, others 200.
fn send(sent: Sent) -> crate::controller::WebhookSend {
    Arc::new(move |url: &str, body: &str| {
        sent.lock().unwrap().push((url.into(), body.into()));
        match url.rsplit('/').next() {
            Some("fail") => Err(Failure::Other(format!("could not take {body}"))),
            Some("panic") => panic!("a broken sender"),
            _ => Ok(200),
        }
    })
}

fn runner(sent: Sent, debug: Option<Arc<crate::debug_log::DebugLog>>) -> Runner {
    let core = StubCore::new();
    core.set_interpret_reply(Ok(r#"{"channel":"garden"}"#));
    Runner {
        core: Arc::new(core),
        send: send(sent),
        script: Arc::new(|_: &std::path::Path, _: &str, _: &[(&str, &str)]| Err("no".into())),
        popup: Arc::new(|_: &str| {}),
        cancelled: Arc::default(),
        debug,
        selection: false,
        creds: MemoryStore::new(),
    }
}

fn app_plugins(prefs: &Arc<RwLock<Prefs>>, sent: &Sent) -> Arc<dyn Plugins> {
    let r = runner(sent.clone(), None);
    Arc::new(AppPlugins::new(
        prefs.clone(),
        r,
        Arc::default(),
        Duration::ZERO,
    ))
}

fn hooked(name: &str, items: Vec<Action>) -> Hooked {
    let llm = fake_llm(ANSWER);
    hooked_with(name, items, summaries_on(Some(llm.clone())), llm)
}

fn hooked_with(name: &str, items: Vec<Action>, s: Option<Summaries>, llm: Arc<FakeLlm>) -> Hooked {
    let prefs = Arc::new(RwLock::new(Prefs::default()));
    prefs.write().unwrap().voice_actions.items = items;
    let sent = Sent::default();
    let p = app_plugins(&prefs, &sent);
    Hooked {
        r: rig_plugins(name, false, s, Some(p)),
        prefs,
        llm,
        sent,
    }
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
            let waiting = m.summary.as_ref().map(|s| s.status) == Some(SummaryStatus::Pending);
            let running = m.plugins.iter().any(|p| p.due() || p.text == STOPPED);
            let busy = v.transcribing.is_some() || v.summarising.is_some();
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
    let transcript = body["fields"]["meeting.transcript"].as_str().unwrap();
    assert_eq!(transcript, h.r.m.text(&id).unwrap());

    h.regenerate(&id, "Second take.");
    // Transcribed again, which makes a new summary: what the language menu
    // does too, from a file that only had its state set back.
    let mut again = h.r.m.get(&id).unwrap();
    again.status = Status::Failed;
    again.error = Some("made up".into());
    h.r.m.store().save(&again).unwrap();
    let calls = h.r.asr.calls.load(Ordering::SeqCst);
    let summaries = h.llm.seen.lock().unwrap().len();
    h.r.m.retry(&id).unwrap();
    let t0 = Instant::now();
    while h.llm.seen.lock().unwrap().len() == summaries {
        assert!(t0.elapsed() < Duration::from_secs(20), "no new summary");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(h.r.asr.calls.load(Ordering::SeqCst) > calls);
    let m = h.r.settle(&id);
    // A restart: the same folder, a new service.
    h.r.m.recover();
    let after = Meetings::new(Options {
        dir: h.r.dir.clone(),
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
        summaries: summaries_on(Some(h.llm.clone())),
        plugins: Some(app_plugins(&h.prefs, &h.sent)),
    });
    after.recover();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(h.posts(), ["a"], "once per meeting");
    assert_eq!(h.r.settle(&id).plugins, m.plugins);
}

#[test]
fn a_failed_summary_runs_nothing_and_says_why_also_after_a_regenerate() {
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
    let id = h.r.record_two_party();
    let m = h.r.settle(&id);
    assert_eq!(m.summary.as_ref().unwrap().status, SummaryStatus::Failed);
    for p in &m.plugins {
        assert!(!p.ok && p.at_ms > 0, "{p:?}");
        let why = "Didn't run: Summaries need AI cleanup";
        assert!(p.text.starts_with(why), "{p:?}");
    }
    works.store(true, Ordering::SeqCst);
    let later = h.regenerate(&id, "Made later.");
    assert_eq!(later.plugins, m.plugins);
    assert!(h.posts().is_empty());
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
    std::thread::sleep(Duration::from_millis(100));
    assert!(h.posts().is_empty());
    // On at the end, off again before the summary: not run either.
    h.r.asr.hold.store(1, Ordering::SeqCst);
    let second = h.r.record_two_party();
    h.prefs.write().unwrap().voice_actions.items[0].enabled = false;
    h.r.asr.hold.store(0, Ordering::SeqCst);
    assert_eq!(texts(&h.r.settle(&second)), [NOT_ON]);
    assert!(h.posts().is_empty());
}

#[test]
fn a_restart_runs_only_what_had_not_started() {
    let items = ["a", "b", "c"].map(|p| hook(&format!("va_{p}"), p));
    let h = hooked("plugrestart", items.to_vec());
    let run = |id: &str, at_ms, text: &str| PluginRun {
        id: id.into(),
        at_ms,
        ok: false,
        text: text.into(),
    };
    // The app closed while the first of the three was sending.
    let mut m = sample();
    m.id = "m5".into();
    m.status = Status::Done;
    m.plugins = vec![
        run("va_a", 4, STOPPED),
        run("va_b", 0, ""),
        run("va_c", 0, ""),
    ];
    h.r.m.store().save(&m).unwrap();
    // One the app closed on while it still recorded: it ends now.
    let live = h.r.m.start(None).unwrap();
    h.r.m.recover();
    let t0 = Instant::now();
    while h.r.m.get("m5").unwrap().plugins.iter().any(PluginRun::due) {
        assert!(t0.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    let got = h.r.m.get("m5").unwrap();
    assert_eq!(got.plugins[0], m.plugins[0], "started before: never again");
    assert_eq!(h.posts()[..2], ["b", "c"]);
    let live: Vec<_> = h.r.m.get(&live).unwrap().plugins;
    assert_eq!(live.len(), 3, "{live:?}");
}

#[test]
fn it_is_marked_in_the_file_before_it_starts() {
    struct Peek(Mutex<Option<Meeting>>, PathBuf);
    impl Plugins for Peek {
        fn on_now(&self) -> Vec<String> {
            vec!["va_a".into()]
        }
        fn run(&self, _: &str, m: &Meeting) -> (bool, String) {
            *self.0.lock().unwrap() = MeetingStore::new(self.1.clone()).get(&m.id);
            (true, "fine".into())
        }
    }
    let p = Arc::new(Peek(Mutex::default(), tmp("plugmark")));
    let s = summaries_on(Some(fake_llm(ANSWER)));
    let r = rig_plugins("plugmark", false, s, Some(p.clone()));
    let m = r.settle(&r.record_two_party());
    let during = p.0.lock().unwrap().clone().unwrap().plugins;
    assert!(!during[0].due(), "{during:?}");
    assert_eq!(during[0].text, STOPPED);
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
    assert_eq!(got["transcript"], transcript::to_text(&m.turns));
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

#[test]
fn an_ai_step_reads_the_summary_and_its_fields_join_the_meetings() {
    let mut a = hook("va_t", "t");
    a.steps.push(
        serde_json::from_str(
            r#"{"id":"ai","kind":"interpret","prompt":"","fields":[{"name":"channel"}],"next":["send"]}"#,
        )
        .unwrap(),
    );
    a.entry = vec!["ai".into()];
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
    let p = AppPlugins::new(prefs, r, Arc::default(), Duration::ZERO);
    let (ok, text) = p.run("va_f", &sample());
    assert!(!ok && text.starts_with("Webhook failed"), "{text}");
    assert_eq!(sent.lock().unwrap().len(), 1);
    // The log works, and only this line is in it.
    log.event("check", "written");
    assert!(log.flush(Duration::from_secs(5)));
    let lines = std::fs::read_to_string(&path).unwrap();
    assert_eq!(lines.lines().count(), 1, "{lines}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
