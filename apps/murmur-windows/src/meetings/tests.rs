//! The Notetaker service end to end on a synthetic two-source fixture: a
//! fake mic and a fake loopback feed the real recorder (with the loopback's
//! late start and silent gaps), the real long-recording engine chunks the
//! files, and a fake ASR names each chunk by its tone (150 Hz = the user,
//! 300 Hz = the call).

use super::*;
use murmur_core::CommitResult;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

// Its plugins send to webhooks.
#[cfg(feature = "webhook")]
mod plugins;

const S: usize = 16_000;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "murmur-meetings-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// Voiced "speech" at `hz` with a 4 Hz syllable envelope.
fn voiced(hz: f32, ms: usize) -> Vec<i16> {
    (0..ms * S / 1000)
        .map(|i| {
            let t = i as f32 / S as f32;
            let env = 0.6 + 0.4 * (2.0 * std::f32::consts::PI * 4.0 * t).sin();
            (8000.0 * env * (2.0 * std::f32::consts::PI * hz * t).sin()) as i16
        })
        .collect()
}

fn quiet(ms: usize) -> Vec<i16> {
    let mut x: u32 = 777;
    (0..ms * S / 1000)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((x >> 16) % 41) as i16 - 20
        })
        .collect()
}

fn result(text: &str) -> CommitResult {
    let mut r: CommitResult = serde_json::from_str(
        r#"{"status":"RAW_TRANSCRIPT","asr_text":"","final_text":"","language":"en","timings":{"audio_ms":0,"asr_ms":0,"llm_ms":0,"postprocess_ms":0,"total_ms":0,"dropped_samples":0},"press_enter":false,"fallback_reason":null,"truncated":false,"error":null}"#,
    )
    .unwrap();
    r.final_text = text.into();
    r
}

/// Names a chunk by the pitch of its loud part.
#[derive(Default)]
struct ToneAsr {
    calls: AtomicUsize,
    /// Block every chunk from this one on (1 = the first) until this is
    /// set to 0 (tests of a busy engine).
    hold: AtomicUsize,
    /// Answers of the next chunks, in turn, instead of the pitch's.
    script: Mutex<VecDeque<CommitResult>>,
    /// What each chunk ran with: its languages, pitch (Hz) and length (ms).
    heard: Mutex<Vec<(Vec<String>, f32, usize)>>,
}

impl ChunkTranscriber for ToneAsr {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> CommitResult {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let t0 = Instant::now();
        while (1..=n + 1).contains(&self.hold.load(Ordering::SeqCst))
            && t0.elapsed() < Duration::from_secs(10)
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        let loud: Vec<i16> = pcm.iter().copied().filter(|s| s.abs() > 1000).collect();
        let crossings = loud.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        // Crossings per second of loud audio: 2 x the pitch.
        let hz = crossings as f32 * S as f32 / loud.len().max(1) as f32 / 2.0;
        let ms = pcm.len() * 1000 / S;
        self.heard
            .lock()
            .unwrap()
            .push((cfg.languages.clone(), hz, ms));
        if let Some(r) = self.script.lock().unwrap().pop_front() {
            return r;
        }
        // The user's chunks on this PC, the call's on the server (as if
        // this PC failed over): the meeting counts both.
        let (mut r, engine) = if hz < 220.0 {
            (result(&format!("user line {n}")), "local")
        } else {
            (result(&format!("caller sentence {n}")), "remote")
        };
        r.route = Some(murmur_core::RouteInfo {
            engine: engine.into(),
            ..Default::default()
        });
        r
    }
}

type Sinks = Arc<Mutex<Option<(Sink, Sink)>>>;

struct FakeSources {
    sinks: Sinks,
    fail: bool,
}

impl AudioSources for FakeSources {
    fn start(&self, mic: Sink, system: Sink, _e: OnError) -> Result<Box<dyn Send>, String> {
        if self.fail {
            return Err("no microphone".into());
        }
        *self.sinks.lock().unwrap() = Some((mic, system));
        Ok(Box::new(()))
    }
}

struct Rig {
    m: Meetings,
    sinks: Sinks,
    now: Arc<AtomicU64>,
    asr: Arc<ToneAsr>,
    engines_built: Arc<AtomicUsize>,
    /// The language of a meeting nobody picked one for.
    language: Arc<Mutex<String>>,
    /// Stands in for the speaker-label model (`None` = not on this PC).
    find_speakers: Arc<Mutex<Option<FindSpeakers>>>,
    dir: PathBuf,
}

fn rig(name: &str, fail: bool) -> Rig {
    rig_with(name, fail, None)
}

fn rig_with(name: &str, fail: bool, summaries: Option<Summaries>) -> Rig {
    rig_plugins(name, fail, summaries, None)
}

fn rig_plugins(
    name: &str,
    fail: bool,
    summaries: Option<Summaries>,
    plugins: Option<Arc<dyn super::plugins::Plugins>>,
) -> Rig {
    let dir = tmp(name);
    let sinks: Sinks = Arc::new(Mutex::new(None));
    let now = Arc::new(AtomicU64::new(50_000));
    let asr = Arc::new(ToneAsr::default());
    let engines_built = Arc::new(AtomicUsize::new(0));
    let n = now.clone();
    let wall_n = now.clone();
    let a = asr.clone();
    let built = engines_built.clone();
    let language = Arc::new(Mutex::new(AUTO.to_string()));
    let l = language.clone();
    let find_speakers = Arc::new(Mutex::new(None::<FindSpeakers>));
    let f = find_speakers.clone();
    let m = Meetings::new(Options {
        dir: dir.clone(),
        sources: Arc::new(FakeSources {
            sinks: sinks.clone(),
            fail,
        }),
        engine: Arc::new(move || {
            built.fetch_add(1, Ordering::SeqCst);
            Ok(a.clone() as Arc<dyn ChunkTranscriber + Send + Sync>)
        }),
        session: Arc::new(SessionConfig::default),
        language: Arc::new(move || l.lock().unwrap().clone()),
        wall: Arc::new(move || 1_700_000_000_000 + wall_n.load(Ordering::SeqCst)),
        mono: Arc::new(move || n.load(Ordering::SeqCst)),
        params: MeetingParams {
            min_ms: 2_000,
            soft_max_ms: 10_000,
            max_ms: 15_000,
            ..MeetingParams::default()
        },
        keep_audio: store::KEEP_AUDIO,
        find_speakers: Some(Arc::new(move |wav, stop, on_progress| {
            let find = f.lock().unwrap().clone();
            find.map_or(Ok(None), |find| find(wav, stop, on_progress))
        })),
        summaries,
        plugins,
    });
    Rig {
        m,
        sinks,
        now,
        asr,
        engines_built,
        language,
        find_speakers,
        dir,
    }
}

impl Rig {
    /// Play a meeting into the fake devices in 10 ms callbacks: `mic` and
    /// `sys` are the full 16 kHz tracks; `sys_on(ms)` says whether the
    /// loopback delivers a block at that time (it sends nothing while
    /// nothing plays).
    fn play(&self, mic: &[i16], sys: &[i16], sys_on: impl Fn(usize) -> bool) {
        let t0 = self.now.load(Ordering::SeqCst);
        let mut g = self.sinks.lock().unwrap();
        let (ms, ss) = g.as_mut().unwrap();
        let blocks = mic.len().max(sys.len()) / 160;
        for b in 0..blocks {
            let r = b * 160..(b + 1) * 160;
            self.now.store(t0 + (b as u64 + 1) * 10, Ordering::SeqCst);
            if let Some(x) = mic.get(r.clone()) {
                ms(x);
            }
            if sys_on(b * 10) {
                if let Some(x) = sys.get(r) {
                    ss(x);
                }
            }
        }
    }

    fn wait_done(&self, id: &str) -> Meeting {
        let t0 = Instant::now();
        loop {
            let m = self.m.get(id).unwrap();
            if matches!(m.status, Status::Done | Status::Failed)
                && self.m.view().transcribing.is_none()
            {
                return m;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(20),
                "job did not finish: {m:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// 20 s: the user speaks 1-4 s and 12-15 s, the call 5-10 s; the loopback
/// opens 300 ms late and only sends blocks while the call speaks.
fn two_party() -> (Vec<i16>, Vec<i16>) {
    let mut mic = quiet(1_000);
    mic.extend(voiced(150.0, 3_000));
    mic.extend(quiet(8_000));
    mic.extend(voiced(150.0, 3_000));
    mic.extend(quiet(5_000));
    let mut sys = vec![0; 5 * S];
    sys.extend(voiced(300.0, 5_000));
    sys.extend(vec![0; 10 * S]);
    (mic, sys)
}

#[test]
fn a_recorded_meeting_becomes_me_and_others_turns_in_time_order() {
    let r = rig("e2e", false);
    let id = r.m.start(Some("zoom.exe".into())).unwrap();
    assert_eq!(r.m.view().recording.as_ref().unwrap().id, id);
    assert!(r.m.start(None).is_err(), "one recording at a time");
    let (mic, sys) = two_party();
    r.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
    assert_eq!(r.m.stop().unwrap(), id);
    assert!(r.m.view().recording.is_none());
    let m = r.wait_done(&id);
    assert_eq!(m.status, Status::Done, "{m:?}");
    assert_eq!(m.app.as_deref(), Some("zoom.exe"));
    assert!(
        (19_900..=20_100).contains(&m.duration_ms),
        "{}",
        m.duration_ms
    );
    let got: Vec<(transcript::Speaker, u64)> =
        m.turns.iter().map(|t| (t.speaker, t.start_ms)).collect();
    use transcript::Speaker::{Me, Others};
    assert_eq!(got.len(), 3, "{:?}", m.turns);
    let want = [(Me, 1_000u64), (Others, 5_000), (Me, 12_000)];
    for (g, w) in got.iter().zip(want) {
        assert_eq!(g.0, w.0, "{:?}", m.turns);
        assert!(g.1.abs_diff(w.1) <= 300, "{g:?} vs {w:?}");
    }
    assert!(m.turns[0].text.starts_with("user"), "{:?}", m.turns);
    assert!(m.turns[1].text.starts_with("caller"), "{:?}", m.turns);
    let text = r.m.text(&id).unwrap();
    assert!(text.starts_with("[0:01] Me: user line"), "{text}");
    assert!(text.contains("\n[0:05] Others: caller sentence"), "{text}");
    assert_eq!(
        r.engines_built.load(Ordering::SeqCst),
        1,
        "own engine per job"
    );
    assert!(r.m.store().has_audio(&id), "the last 3 keep audio");
    // Which route transcribed the pieces is kept with the meeting.
    let calls = r.asr.calls.load(Ordering::SeqCst) as u32;
    assert!(
        m.routes["local"] >= 1 && m.routes["remote"] >= 1,
        "{:?}",
        m.routes
    );
    assert_eq!(m.routes.values().sum::<u32>(), calls, "{:?}", m.routes);
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(r.dir.join(format!("{id}.json"))).unwrap())
            .unwrap();
    assert_eq!(json["routes"]["local"], m.routes["local"], "{json}");
}

#[test]
fn route_tally_logs_route_and_engine_but_never_the_text() {
    struct Fixed(Vec<Option<murmur_core::RouteInfo>>, AtomicUsize);
    impl ChunkTranscriber for Fixed {
        fn transcribe_chunk(&self, _: &[i16], _: &SessionConfig) -> CommitResult {
            let n = self.1.fetch_add(1, Ordering::SeqCst);
            let mut r = result("secret words");
            r.route = self.0[n].clone();
            r
        }
    }
    let cloud = murmur_core::RouteInfo {
        engine: "cloud".into(),
        provider: Some("openrouter-1".into()),
        model: Some("some/model".into()),
        fallback: Some("connect_failed".into()),
        ..Default::default()
    };
    let local = murmur_core::RouteInfo {
        engine: "local".into(),
        ..Default::default()
    };
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let l = lines.clone();
    let t = RouteTally::new(
        Arc::new(Fixed(
            vec![Some(local.clone()), Some(cloud), None, Some(local)],
            AtomicUsize::new(0),
        )),
        move |x| l.lock().unwrap().push(x.to_string()),
    );
    for _ in 0..4 {
        t.transcribe_chunk(&[0; 16_000], &SessionConfig::default());
    }
    let got = lines.lock().unwrap().clone();
    assert_eq!(got.len(), 4);
    assert!(
        got[0].starts_with("chunk 1: 1000 ms audio, route local,"),
        "{got:?}"
    );
    assert!(
        got[1].contains(
            "route cloud (provider openrouter-1, model some/model, fallback connect_failed)"
        ),
        "{got:?}"
    );
    assert!(got[2].contains("route none"), "{got:?}");
    assert!(got.iter().all(|x| !x.contains("secret")), "{got:?}");
    let c = t.counts();
    assert_eq!((c["local"], c["cloud"], c["none"]), (2, 1, 1));
}

#[test]
fn both_files_are_the_same_length() {
    let r = rig("len", false);
    let id = r.m.start(None).unwrap();
    let (mic, sys) = two_party();
    r.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
    r.m.stop().unwrap();
    r.wait_done(&id);
    let [a, b] = r.m.store().audio_paths(&id);
    let la = hound::WavReader::open(a).unwrap().duration();
    let lb = hound::WavReader::open(b).unwrap().duration();
    assert_eq!(la, lb);
}

#[test]
fn a_silent_pc_gives_a_me_only_transcript() {
    let r = rig("silent", false);
    let id = r.m.start(None).unwrap();
    let (mic, _) = two_party();
    r.play(&mic, &[], |_| false);
    r.m.stop().unwrap();
    let m = r.wait_done(&id);
    assert!(m.system_silent);
    assert!(m.turns.iter().all(|t| t.speaker == transcript::Speaker::Me));
    assert_eq!(m.turns.len(), 2);
}

#[test]
fn only_the_last_three_meetings_keep_audio() {
    let r = rig("keep", false);
    let mut ids = Vec::new();
    for i in 0..5u64 {
        r.now.fetch_add(60_000 + i, Ordering::SeqCst);
        let id = r.m.start(None).unwrap();
        r.play(&voiced(150.0, 1_000), &[], |_| false);
        r.m.stop().unwrap();
        r.wait_done(&id);
        ids.push(id);
    }
    let kept: Vec<bool> = ids.iter().map(|id| r.m.store().has_audio(id)).collect();
    assert_eq!(kept, [false, false, true, true, true]);
    assert_eq!(r.m.list("").len(), 5, "transcripts stay");
    assert!(r.m.list("").iter().all(|m| m.status == Status::Done));
}

#[test]
fn delete_removes_the_meeting_but_not_while_recording() {
    let r = rig("del", false);
    let id = r.m.start(None).unwrap();
    assert!(r.m.delete(&id).is_err());
    r.play(&voiced(150.0, 1_000), &[], |_| false);
    r.m.stop().unwrap();
    r.wait_done(&id);
    assert_eq!(r.m.delete(&id), Ok(true));
    assert!(r.m.get(&id).is_none());
    assert!(!r.m.store().has_audio(&id));
    assert!(r.m.list("").is_empty());
}

#[test]
fn deleting_a_meeting_mid_transcription_cancels_it_and_it_stays_deleted() {
    let r = rig("delbusy", false);
    r.asr.hold.store(1, Ordering::SeqCst);
    let id = r.m.start(None).unwrap();
    let (mic, sys) = two_party();
    r.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
    r.m.stop().unwrap();
    let t0 = Instant::now();
    while r.asr.calls.load(Ordering::SeqCst) == 0 {
        assert!(t0.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.m.view().transcribing.as_ref().unwrap().id, id);
    // While a meeting transcribes, a new recording starts at once (the
    // job runs on its own thread and engine). No clock bound: the held
    // job is still running when start returns, so start did not wait on it.
    let second = r.m.start(None).unwrap();
    assert_eq!(r.m.view().transcribing.as_ref().unwrap().id, id);
    r.m.stop().unwrap();
    assert_eq!(r.m.delete(&id), Ok(true));
    r.asr.hold.store(0, Ordering::SeqCst);
    r.wait_done(&second);
    assert!(r.m.get(&id).is_none(), "the job did not write it back");
    assert!(!r.m.store().has_audio(&id));
}

#[test]
fn a_failed_capture_leaves_nothing_behind() {
    let r = rig("fail", true);
    assert_eq!(r.m.start(None).unwrap_err(), "no microphone");
    assert!(r.m.list("").is_empty());
    assert!(!r.m.is_recording());
    assert_eq!(
        r.m.view().warning,
        "Could not start recording: no microphone"
    );
}

#[test]
fn the_app_in_front_is_named_unless_it_is_the_desktop_or_us() {
    assert_eq!(
        front_app("zoom.exe", "murmur.exe").as_deref(),
        Some("zoom.exe")
    );
    assert_eq!(front_app("explorer.exe", "murmur.exe"), None);
    assert_eq!(front_app("murmur.exe", "murmur.exe"), None);
    assert_eq!(front_app("", "murmur.exe"), None);
}

#[test]
fn an_engine_that_cannot_load_fails_the_meeting_and_retry_runs_it_again() {
    let dir = tmp("noengine");
    let sinks: Sinks = Arc::new(Mutex::new(None));
    let ok = Arc::new(AtomicUsize::new(0));
    let o = ok.clone();
    let m = Meetings::new(Options {
        dir: dir.clone(),
        sources: Arc::new(FakeSources {
            sinks: sinks.clone(),
            fail: false,
        }),
        engine: Arc::new(move || {
            if o.load(Ordering::SeqCst) == 0 {
                Err("speech model not found".into())
            } else {
                Ok(Arc::new(ToneAsr::default()) as Arc<dyn ChunkTranscriber + Send + Sync>)
            }
        }),
        session: Arc::new(SessionConfig::default),
        language: Arc::new(|| AUTO.into()),
        wall: Arc::new(|| 1),
        mono: Arc::new(|| 0),
        params: MeetingParams::default(),
        keep_audio: 3,
        find_speakers: None,
        summaries: None,
        plugins: None,
    });
    let id = m.start(None).unwrap();
    sinks.lock().unwrap().as_mut().unwrap().0(&voiced(150.0, 2_000));
    m.stop().unwrap();
    let wait = |want: Status| {
        let t0 = Instant::now();
        loop {
            let x = m.get(&id).unwrap();
            if x.status == want && m.view().transcribing.is_none() {
                return x;
            }
            assert!(t0.elapsed() < Duration::from_secs(10), "{x:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let failed = wait(Status::Failed);
    assert_eq!(failed.error.as_deref(), Some("speech model not found"));
    assert!(m.store().has_audio(&id), "kept for a retry");
    ok.store(1, Ordering::SeqCst);
    m.retry(&id).unwrap();
    let done = wait(Status::Done);
    assert_eq!(done.turns.len(), 1);
    assert!(m.retry(&id).is_err(), "only failed meetings");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unfinished_meeting_is_transcribed_at_the_next_start() {
    let r = rig("recover", false);
    // A run that quit mid-recording: the meeting file says "recording".
    let id = r.m.start(None).unwrap();
    r.play(&voiced(150.0, 2_000), &[], |_| false);
    // Simulate the crash: the files are left as written so far.
    {
        let mut a = r.m.inner.active.lock().unwrap().take().unwrap();
        drop(std::mem::replace(&mut a.capture, Box::new(())));
        a.recorder.stop().unwrap();
    }
    assert_eq!(r.m.get(&id).unwrap().status, Status::Recording);
    // An old one without audio.
    let lost = Meeting {
        id: "m1".into(),
        started_ms: 1,
        status: Status::Transcribing,
        ..Meeting::default()
    };
    r.m.store().save(&lost).unwrap();
    r.m.recover();
    let m = r.wait_done(&id);
    assert_eq!(m.status, Status::Done);
    assert_eq!(m.duration_ms, 2_000);
    assert_eq!(m.turns.len(), 1);
    assert_eq!(r.m.get("m1").unwrap().status, Status::Failed);
}

#[test]
fn listener_sees_recording_and_progress() {
    let r = rig("events", false);
    let seen = Arc::new(Mutex::new(Vec::<View>::new()));
    let s = seen.clone();
    r.m.on_change(move |v| s.lock().unwrap().push(v.clone()));
    let id = r.m.start(None).unwrap();
    r.play(&voiced(150.0, 1_000), &[], |_| false);
    r.m.stop().unwrap();
    r.wait_done(&id);
    // The job's last notify (after it clears its progress and prunes) can
    // land after wait_done saw the view settle: wait for that event, the
    // one the listener must end on.
    let t0 = Instant::now();
    let v = loop {
        let v = seen.lock().unwrap().clone();
        let ended = v.iter().any(|v| v.transcribing.is_some())
            && v.last().is_some_and(|v| v.transcribing.is_none());
        if ended || t0.elapsed() > Duration::from_secs(20) {
            break v;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(v.first().unwrap().recording.is_some(), "{v:?}");
    assert!(v.iter().any(|v| v.transcribing.is_some()), "{v:?}");
    assert!(v.last().unwrap().transcribing.is_none(), "{v:?}");
}

#[test]
fn chunks_wait_while_a_dictation_runs() {
    let asr = Arc::new(ToneAsr::default());
    let busy = Arc::new(AtomicBool::new(true));
    let y = Arc::new(YieldToDictation::new(
        asr.clone(),
        busy.clone(),
        Duration::from_secs(10),
    ));
    let y2 = y.clone();
    let t = std::thread::spawn(move || {
        y2.transcribe_chunk(&voiced(150.0, 500), &SessionConfig::default())
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        asr.calls.load(Ordering::SeqCst),
        0,
        "waits for the dictation"
    );
    busy.store(false, Ordering::SeqCst);
    let r = t.join().unwrap();
    assert!(r.final_text.starts_with("user"));
    // Cancelled while waiting: no wait for the dictation to end.
    busy.store(true, Ordering::SeqCst);
    y.abort();
    let t0 = Instant::now();
    y.transcribe_chunk(&voiced(150.0, 500), &SessionConfig::default());
    assert!(t0.elapsed() < Duration::from_secs(1));
}

#[test]
fn meeting_chunks_skip_the_ai_cleanup_but_keep_the_dictation_settings() {
    let mut p = crate::prefs::Prefs::default();
    p.dictionary.push(crate::core_api::DictEntry {
        word: "Kubernetes".into(),
        replacement: None,
        is_snippet: false,
        uses: 0,
    });
    p.languages = vec!["he".into()];
    let c = session_config(&p);
    assert!(c.raw_mode);
    assert_eq!(c.dictionary.entries.len(), 1);
    assert_eq!(c.languages, ["he"]);
}

/// A CPU-heavy engine: every chunk takes `CHUNK` and logs when it ran.
struct SlowAsr {
    tone: ToneAsr,
    ran: Mutex<Vec<(Instant, Instant)>>,
}

const CHUNK: Duration = Duration::from_millis(300);

impl ChunkTranscriber for SlowAsr {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> CommitResult {
        let t0 = Instant::now();
        std::thread::sleep(CHUNK);
        let r = self.tone.transcribe_chunk(pcm, cfg);
        self.ran.lock().unwrap().push((t0, Instant::now()));
        r
    }
}

/// Owner rule (D45): a meeting transcription never blocks a dictation.
/// A dictation started mid-job runs on its own engine and returns at once
/// (at most the one chunk already in flight overlaps it), no new meeting
/// chunk starts while it runs, and the meeting finishes afterwards.
#[test]
fn a_dictation_started_mid_job_is_not_held_up_by_the_meeting() {
    let dir = tmp("yield");
    let sinks: Sinks = Arc::new(Mutex::new(None));
    let now = Arc::new(AtomicU64::new(50_000));
    let slow = Arc::new(SlowAsr {
        tone: ToneAsr::default(),
        ran: Mutex::new(Vec::new()),
    });
    let dictating = Arc::new(AtomicBool::new(false));
    let (s, d, n) = (slow.clone(), dictating.clone(), now.clone());
    let m = Meetings::new(Options {
        dir: dir.clone(),
        sources: Arc::new(FakeSources {
            sinks: sinks.clone(),
            fail: false,
        }),
        engine: Arc::new(move || {
            Ok(Arc::new(YieldToDictation::new(
                s.clone(),
                d.clone(),
                Duration::from_secs(10),
            )) as Arc<dyn ChunkTranscriber + Send + Sync>)
        }),
        session: Arc::new(SessionConfig::default),
        language: Arc::new(|| AUTO.into()),
        wall: Arc::new(|| 1_700_000_000_000),
        mono: Arc::new(move || n.load(Ordering::SeqCst)),
        params: MeetingParams {
            min_ms: 2_000,
            soft_max_ms: 10_000,
            max_ms: 15_000,
            ..MeetingParams::default()
        },
        keep_audio: store::KEEP_AUDIO,
        find_speakers: None,
        summaries: None,
        plugins: None,
    });
    let r = Rig {
        m,
        sinks,
        now,
        asr: Arc::new(ToneAsr::default()),
        engines_built: Arc::new(AtomicUsize::new(0)),
        language: Arc::default(),
        find_speakers: Arc::default(),
        dir,
    };
    let id = r.m.start(None).unwrap();
    let (mic, sys) = two_party();
    r.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
    r.m.stop().unwrap();

    // The first meeting chunk is running: the user starts dictating.
    let t0 = Instant::now();
    while slow.tone.calls.load(Ordering::SeqCst) == 0 && slow.ran.lock().unwrap().is_empty() {
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "the job never started"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // (SlowAsr counts a chunk once it ends; wait for the first to begin.)
    std::thread::sleep(Duration::from_millis(50));
    let dictation_engine = ToneAsr::default();
    let d0 = Instant::now();
    dictating.store(true, Ordering::SeqCst);
    let said = dictation_engine.transcribe_chunk(&voiced(150.0, 1_000), &SessionConfig::default());
    let took = d0.elapsed();
    std::thread::sleep(Duration::from_millis(900)); // the user keeps talking
    let d1 = Instant::now();
    dictating.store(false, Ordering::SeqCst);

    assert!(said.final_text.starts_with("user line"), "{said:?}");
    assert!(took < CHUNK, "dictation waited {took:?}");
    let ran = slow.ran.lock().unwrap().clone();
    let overlapping = ran.iter().filter(|(s, e)| *s < d1 && *e > d0).count();
    assert!(
        overlapping <= 1,
        "{overlapping} meeting chunks ran during the dictation"
    );
    // A chunk whose busy check came just before d0 may begin right after.
    let started_during = ran
        .iter()
        .filter(|(s, _)| *s > d0 + Duration::from_millis(100) && *s < d1)
        .count();
    assert_eq!(started_during, 0, "a new chunk started while dictating");

    let done = r.wait_done(&id);
    assert_eq!(done.status, Status::Done, "{done:?}");
    assert_eq!(done.turns.len(), 3, "{:?}", done.turns);
    assert!(slow.ran.lock().unwrap().len() >= 3);
}

/// One switch, two halves: the shell (this const) and the app window's
/// page (`ui/src/pages/notetaker.ts`) must agree, or the UI would offer a
/// Meetings page whose commands all fail (or hide a working Notetaker).
#[test]
fn notetaker_switch_matches_the_ui() {
    let ui = include_str!("../../ui/src/pages/notetaker.ts");
    let line = format!("export const NOTETAKER_ENABLED = {NOTETAKER_ENABLED};");
    assert!(
        ui.contains(&line),
        "ui/src/pages/notetaker.ts must say `{line}`"
    );
}

// ---- D53: summaries ---------------------------------------------------------

use murmur_core::asr::AbortFlag;
use murmur_core::cleanup::{CleanError, CleanPrompt, CleanUsage};

/// A fake AI engine: answers every summary step with `answer` and keeps
/// what it was given (synthetic transcripts only).
struct FakeLlm {
    answer: Mutex<String>,
    seen: Mutex<Vec<String>>,
    /// The user's prompt each call carried (D216).
    prompts: Mutex<Vec<Option<String>>>,
    /// The meeting's context each call carried (D221).
    contexts: Mutex<Vec<Option<String>>>,
    /// Whether each call was told that the others are told apart (D223).
    numbered: Mutex<Vec<bool>>,
    /// The question each call carried (D229).
    questions: Mutex<Vec<Option<String>>>,
    /// As a server from before D221: it ignores the context.
    no_context: AtomicBool,
    /// While set, a call waits, until it is cancelled.
    hold: AtomicBool,
}

impl Cleaner for FakeLlm {
    fn clean(&self, p: &CleanPrompt, _: Instant) -> Result<String, CleanError> {
        self.seen
            .lock()
            .unwrap()
            .push(p.source.as_ref().unwrap().text.clone());
        self.prompts
            .lock()
            .unwrap()
            .push(p.source.as_ref().unwrap().summary_prompt.clone());
        self.contexts
            .lock()
            .unwrap()
            .push(p.source.as_ref().unwrap().summary_context.clone());
        self.numbered
            .lock()
            .unwrap()
            .push(p.source.as_ref().unwrap().numbered_speakers);
        self.questions
            .lock()
            .unwrap()
            .push(p.source.as_ref().unwrap().question.clone());
        Ok(self.answer.lock().unwrap().clone())
    }
    fn clean_cancellable(
        &self,
        p: &CleanPrompt,
        d: Instant,
        c: &AbortFlag,
    ) -> Result<String, CleanError> {
        let answer = self.clean(p, d);
        while self.hold.load(Ordering::SeqCst) && !c.is_set() {
            std::thread::sleep(Duration::from_millis(5));
        }
        answer
    }
    /// As a server from before D216: it uses its own prompt.
    fn clean_metered(
        &self,
        p: &CleanPrompt,
        d: Instant,
        c: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        let src = p.source.as_ref().unwrap();
        let usage = CleanUsage {
            prompt_ignored: src.summary_prompt.is_some(),
            context_ignored: src.summary_context.is_some()
                && self.no_context.load(Ordering::SeqCst),
            ..Default::default()
        };
        (self.clean_cancellable(p, d, c), usage)
    }
    fn engine(&self) -> &'static str {
        "server"
    }
}

fn fake_llm(answer: &str) -> Arc<FakeLlm> {
    Arc::new(FakeLlm {
        answer: Mutex::new(answer.into()),
        seen: Mutex::default(),
        prompts: Mutex::default(),
        contexts: Mutex::default(),
        numbered: Mutex::default(),
        questions: Mutex::default(),
        no_context: AtomicBool::new(false),
        hold: AtomicBool::new(false),
    })
}

fn summaries_on(llm: Option<Arc<FakeLlm>>) -> Option<Summaries> {
    Some(Summaries {
        engine: Arc::new(move || llm.clone().map(|l| l as Arc<dyn Cleaner>)),
        prompt: Arc::new(|| None),
        options: murmur_core::summary::Options::default(),
    })
}

impl Rig {
    fn wait_summary(&self, id: &str) -> store::MeetingSummary {
        let t0 = Instant::now();
        loop {
            let m = self.m.get(id).unwrap();
            if let Some(s) = m.summary.filter(|s| s.status != SummaryStatus::Pending) {
                if self.m.view().summarising.is_none() {
                    return s;
                }
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "no summary");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn record_two_party(&self) -> String {
        let id = self.m.start(None).unwrap();
        let (mic, sys) = two_party();
        self.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
        self.m.stop().unwrap();
        id
    }
}

const ANSWER: &str = "SUMMARY:\nA made-up planning call.\nACTION ITEMS:\n- Me: send the plan";

#[test]
fn a_transcribed_meeting_gets_a_summary_and_regenerate_remakes_it() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("summary", false, summaries_on(Some(llm.clone())));
    let id = r.record_two_party();
    assert_eq!(r.wait_done(&id).status, Status::Done);
    let s = r.wait_summary(&id);
    assert_eq!(s.status, SummaryStatus::Done, "{s:?}");
    assert_eq!(s.text, "A made-up planning call.");
    assert_eq!(s.action_items, ["Me: send the plan"]);
    assert_eq!(
        (s.engine.as_deref(), s.v),
        (Some("server"), store::SUMMARY_VERSION)
    );
    assert!(s.made_ms > 0);
    // The engine got the turns as "Speaker: text" lines, no times.
    let input = llm.seen.lock().unwrap()[0].clone();
    assert!(input.starts_with("Me: user line"), "{input}");
    assert!(input.contains("\nOthers: caller sentence"), "{input}");
    assert!(!input.contains('['), "{input}");
    // Stored in the meeting's JSON, versioned.
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(r.dir.join(format!("{id}.json"))).unwrap())
            .unwrap();
    assert_eq!(json["summary"]["v"], 1, "{json}");
    assert_eq!(json["summary"]["status"], "done", "{json}");
    // Regenerate.
    *llm.answer.lock().unwrap() = "SUMMARY:\nSecond take.\nACTION ITEMS:\n- None".into();
    r.m.summarise(&id).unwrap();
    let t0 = Instant::now();
    let s = loop {
        let s = r.wait_summary(&id);
        if s.text == "Second take." || t0.elapsed() > Duration::from_secs(20) {
            break s;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!((s.text.as_str(), s.action_items.len()), ("Second take.", 0));
    assert_eq!(llm.seen.lock().unwrap().len(), 2);
}

/// D216: each summary runs on the prompt saved at that moment: an edit
/// reaches the next Regenerate, Reset the one after it.
#[test]
fn regenerate_uses_the_prompt_saved_now() {
    let llm = fake_llm(ANSWER);
    let prefs = Arc::new(Mutex::new(crate::prefs::Prefs::default()));
    let p = prefs.clone();
    let r = rig_with(
        "summary-prompt",
        false,
        summaries_on(Some(llm.clone())).map(|s| Summaries {
            prompt: Arc::new(move || p.lock().unwrap().summary_prompt()),
            ..s
        }),
    );
    let id = r.record_two_party();
    r.wait_done(&id);
    assert!(!r.wait_summary(&id).prompt_ignored);
    for (saved, prompt_ignored) in [("Only the risks.", true), ("", false)] {
        prefs.lock().unwrap().summary_prompt = saved.into();
        r.m.summarise(&id).unwrap();
        // The older server's own prompt is kept with the summary, for the note.
        assert_eq!(
            r.wait_summary(&id).prompt_ignored,
            prompt_ignored,
            "{saved:?}"
        );
    }
    assert_eq!(
        *llm.prompts.lock().unwrap(),
        [None, Some("Only the risks.".into()), None]
    );
}

#[test]
fn without_summaries_no_job_runs() {
    let r = rig("nosummary", false);
    let id = r.record_two_party();
    let m = r.wait_done(&id);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(r.m.get(&id).unwrap().summary, None, "{m:?}");
    assert_eq!(r.m.view().summarising, None);
    assert_eq!(r.m.summarise(&id), Err(SUMMARIES_OFF_MSG.into()));
}

#[test]
fn a_summary_with_no_ai_engine_fails_but_the_transcript_stays() {
    let r = rig_with("noengine", false, summaries_on(None));
    let id = r.record_two_party();
    let s = r.wait_summary(&id);
    assert_eq!(s.status, SummaryStatus::Failed);
    assert!(s.error.unwrap().contains("Summaries need AI cleanup"));
    let m = r.m.get(&id).unwrap();
    assert_eq!((m.status, m.turns.len()), (Status::Done, 3));
    // Only a transcribed meeting can be summarised.
    assert!(r.m.summarise("m404").is_err());
}

#[test]
fn a_summary_left_pending_is_made_at_the_next_start() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("summary-recover", false, summaries_on(Some(llm.clone())));
    let m = Meeting {
        id: "m7".into(),
        started_ms: 7,
        status: Status::Done,
        turns: vec![transcript::Turn {
            speaker: transcript::Speaker::Others,
            voice: None,
            start_ms: 0,
            end_ms: 1_000,
            text: "a made-up update on the schedule".into(),
            error: None,
        }],
        summary: Some(store::MeetingSummary::pending(None)),
        ..Meeting::default()
    };
    r.m.store().save(&m).unwrap();
    r.m.recover();
    let s = r.wait_summary("m7");
    assert_eq!(s.status, SummaryStatus::Done);
    assert_eq!(
        llm.seen.lock().unwrap().as_slice(),
        ["Others: a made-up update on the schedule"]
    );
}

// ---- D221: the meeting's context --------------------------------------------

const NOTE: &str = "Planning the garden fair. Dana Levi, Omer Katz";

/// Wait until the AI engine has been asked `n` times.
fn asked(llm: &FakeLlm, n: usize) {
    let t0 = Instant::now();
    while llm.contexts.lock().unwrap().len() < n {
        assert!(t0.elapsed() < Duration::from_secs(20), "not asked");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Written while the meeting records, it is in the first summary.
#[test]
fn a_context_typed_while_recording_reaches_the_first_summary() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("context-first", false, summaries_on(Some(llm.clone())));
    let id = r.m.start(None).unwrap();
    r.m.set_context(&id, &format!(" {NOTE}\n")).unwrap();
    let (mic, sys) = two_party();
    r.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
    r.m.stop().unwrap();
    let s = r.wait_summary(&id);
    assert_eq!(
        (s.context.as_deref(), s.context_ignored),
        (Some(NOTE), false)
    );
    assert_eq!(*llm.contexts.lock().unwrap(), [Some(NOTE.to_string())]);
    let m = r.m.get(&id).unwrap();
    assert_eq!(m.context.as_deref(), Some(NOTE));
    // Not a turn, so neither in the transcript nor in what the AI summarises.
    assert!(!r.m.text(&id).unwrap().contains("Dana"));
    assert!(!llm.seen.lock().unwrap()[0].contains("Dana"));
}

/// The box's text is saved whatever the meeting is doing, and the page can
/// tell which text the summary it shows was written with.
#[test]
fn an_edit_while_a_summary_is_made_is_kept_and_changes_no_summary() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("context-edit", false, summaries_on(Some(llm.clone())));
    llm.hold.store(true, Ordering::SeqCst);
    let id = r.record_two_party();
    asked(&llm, 1);
    r.m.set_context(&id, NOTE).unwrap();
    llm.hold.store(false, Ordering::SeqCst);
    let first = r.wait_summary(&id);
    assert_eq!(first.text, "A made-up planning call.");
    assert_eq!(first.context, None, "written before the edit");
    assert_eq!(r.m.get(&id).unwrap().context.as_deref(), Some(NOTE));
    assert_eq!(llm.contexts.lock().unwrap().len(), 1, "an edit makes none");

    // Regenerate: the old summary stays with its own text until the new one.
    llm.hold.store(true, Ordering::SeqCst);
    *llm.answer.lock().unwrap() = "SUMMARY:\nSecond take.".into();
    r.m.summarise(&id).unwrap();
    asked(&llm, 2);
    r.m.set_context(&id, "Only Dana").unwrap();
    let m = r.m.get(&id).unwrap();
    let shown = m.summary.unwrap();
    assert_eq!((&shown.text, &shown.context), (&first.text, &None));
    llm.hold.store(false, Ordering::SeqCst);
    let second = r.wait_summary(&id);
    assert_eq!(
        (second.text.as_str(), second.context.as_deref()),
        ("Second take.", Some(NOTE))
    );
    assert_eq!(r.m.get(&id).unwrap().context.as_deref(), Some("Only Dana"));

    // Too long: refused, and nothing changes. Blank: none.
    let e = r.m.set_context(&id, &"x".repeat(1_001)).unwrap_err();
    assert_eq!(
        e,
        "The context is too long: 1001 characters, the limit is 1000"
    );
    let before = r.m.get(&id).unwrap();
    assert_eq!(before.context.as_deref(), Some("Only Dana"));
    r.m.set_context(&id, " \n").unwrap();
    let after = r.m.get(&id).unwrap();
    assert_eq!((after.context, after.summary), (None, before.summary));
    assert!(r.m.set_context("m404", NOTE).is_err());
}

/// A server from before D221 still writes the summary, and it says so.
#[test]
fn a_summary_by_an_older_server_says_it_had_no_context() {
    let llm = fake_llm(ANSWER);
    llm.no_context.store(true, Ordering::SeqCst);
    let r = rig_with("context-older", false, summaries_on(Some(llm.clone())));
    let id = r.record_two_party();
    assert!(!r.wait_summary(&id).context_ignored, "nothing to ignore");
    r.m.set_context(&id, NOTE).unwrap();
    r.m.summarise(&id).unwrap();
    let s = r.wait_summary(&id);
    assert_eq!((s.context, s.context_ignored), (None, true));
}

/// The app dies while the meeting records, then quits while its summary is
/// made: the text is still there, and the summary made after uses it.
#[test]
fn the_context_survives_a_restart_in_the_middle() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("context-restart", false, summaries_on(Some(llm.clone())));
    llm.hold.store(true, Ordering::SeqCst);
    let id = r.m.start(None).unwrap();
    r.m.set_context(&id, NOTE).unwrap();
    let (mic, sys) = two_party();
    r.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
    let mut a = r.m.inner.active.lock().unwrap().take().unwrap();
    drop(std::mem::replace(&mut a.capture, Box::new(())));
    a.recorder.stop().unwrap();
    assert_eq!(r.m.get(&id).unwrap().status, Status::Recording);
    r.m.recover();
    asked(&llm, 1);
    r.m.shutdown();
    let t0 = Instant::now();
    while r.m.view().summarising.is_some() {
        assert!(t0.elapsed() < Duration::from_secs(20), "still running");
        std::thread::sleep(Duration::from_millis(5));
    }
    let m = r.m.get(&id).unwrap();
    assert_eq!(m.context.as_deref(), Some(NOTE));
    assert_eq!(m.summary.unwrap().status, SummaryStatus::Pending);
    llm.hold.store(false, Ordering::SeqCst);
    r.m.recover();
    assert_eq!(r.wait_summary(&id).context.as_deref(), Some(NOTE));
}

/// Stop and a starting job rewrite the meeting's file: each waits for a
/// context being saved, and keeps it.
#[test]
fn stop_and_a_starting_job_keep_a_context_saved_at_that_moment() {
    let r = rig("context-lock", false);
    let inner = &r.m.inner;
    // `set_context`, with `job` started between its read and its write.
    let save_during = |id: &str, note: &str, job: &(dyn Fn() + Sync)| {
        std::thread::scope(|s| {
            let io = inner.io.lock().unwrap();
            let mut m = inner.store.get(id).unwrap();
            s.spawn(job);
            std::thread::sleep(Duration::from_millis(300));
            m.context = Some(note.into());
            inner.store.save(&m).unwrap();
            drop(io);
        });
    };
    let id = r.m.start(None).unwrap();
    let (mic, sys) = two_party();
    r.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
    save_during(&id, "at Stop", &|| {
        r.m.stop().unwrap();
    });
    let mut m = r.wait_done(&id);
    assert_eq!(m.context.as_deref(), Some("at Stop"));
    assert!(m.duration_ms > 0, "what Stop wrote is kept too");

    m.status = Status::Transcribing;
    inner.store.save(&m).unwrap();
    save_during(&id, "at its start", &|| inner.enqueue(id.clone()));
    let m = r.wait_done(&id);
    assert_eq!(m.context.as_deref(), Some("at its start"));
}

// ---- D229: questions about the meeting --------------------------------------

/// The engine gets what the summary gets, and the answers stay with the
/// meeting, also over a new summary, until each is deleted.
#[test]
fn a_question_is_answered_from_the_transcript_and_kept() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("ask", false, summaries_on(Some(llm.clone())));
    let id = r.record_two_party();
    r.wait_summary(&id);
    r.m.set_context(&id, NOTE).unwrap();
    *llm.answer.lock().unwrap() = "On the ninth.\n".into();
    let first = r.m.ask(&id, " When is the fair? ").unwrap().unwrap();
    assert_eq!(
        (first.question.as_str(), first.answer.as_str()),
        ("When is the fair?", "On the ninth.")
    );
    assert_eq!(r.m.view().asking, None);
    let seen = llm.seen.lock().unwrap().clone();
    assert_eq!((seen.len(), &seen[1]), (2, &seen[0]), "the same transcript");
    assert_eq!(
        *llm.questions.lock().unwrap(),
        [None, Some("When is the fair?".into())]
    );
    assert_eq!(llm.contexts.lock().unwrap()[1].as_deref(), Some(NOTE));
    // Within the same millisecond, and still told apart.
    let second = r.m.ask(&id, "When is the fair?").unwrap().unwrap();
    assert!(second.at_ms > first.at_ms);
    assert_eq!(llm.seen.lock().unwrap().len(), 3, "no earlier answer sent");
    r.m.summarise(&id).unwrap();
    r.wait_summary(&id);
    let kept = || r.m.get(&id).unwrap().questions;
    assert_eq!(kept(), [first.clone(), second.clone()]);
    assert!(!r.m.text(&id).unwrap().contains("ninth"), "no transcript");
    r.m.delete_question(&id, first.at_ms).unwrap();
    assert_eq!(kept(), std::slice::from_ref(&second));
    // Transcribed again: the answers are the user's, not the transcript's.
    r.m.set_language(&id, "en").unwrap();
    r.wait_done(&id);
    assert_eq!(kept(), [second]);
}

#[test]
fn a_question_without_an_answer_says_why_and_keeps_nothing() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("ask-fails", false, summaries_on(Some(llm.clone())));
    let recording = r.m.start(None).unwrap();
    let why = r.m.ask(&recording, "Who?").unwrap_err();
    assert_eq!(why, "the meeting has no transcript yet");
    let (mic, sys) = two_party();
    r.play(&mic, &sys, |ms| (4_800..10_200).contains(&ms));
    r.m.stop().unwrap();
    let id = recording;
    r.wait_summary(&id);
    llm.answer.lock().unwrap().clear();
    let why = r.m.ask(&id, "Who?").unwrap_err();
    assert!(why.starts_with("No answer: "), "{why}");
    let why = r.m.ask(&id, &"long ".repeat(200)).unwrap_err();
    assert!(why.contains("question"), "{why}");
    assert_eq!(llm.seen.lock().unwrap().len(), 2, "too long: not sent");
    assert!(r.m.ask("m404", "Who?").is_err());
    assert_eq!(r.m.get(&id).unwrap().questions, []);
    assert_eq!(r.m.view().asking, None, "the next one can be asked");

    // Answered, but the disk refuses: the answer is not lost.
    *llm.answer.lock().unwrap() = "Omer does.".into();
    #[cfg(windows)]
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        let mut o = std::fs::File::options();
        // Others may read it (FILE_SHARE_READ), not replace it.
        o.read(true).share_mode(1);
        o.open(r.dir.join(format!("{id}.json"))).unwrap()
    };
    #[cfg(unix)]
    let held = {
        use std::os::unix::fs::PermissionsExt;
        // Nothing is forbidden to root.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let to = |m| std::fs::set_permissions(&r.dir, PermissionsExt::from_mode(m)).unwrap();
        to(0o500);
        to
    };
    let why = r.m.ask(&id, "Who?").unwrap_err();
    assert!(
        why.starts_with("Not saved") && why.ends_with("Omer does."),
        "{why}"
    );
    #[cfg(windows)]
    drop(held);
    #[cfg(unix)]
    held(0o700);
    assert!(r.m.ask(&id, "Who?").unwrap().is_some());
}

#[test]
fn a_question_needs_the_summaries_engine() {
    let done = |r: &Rig| {
        let id = r.record_two_party();
        r.wait_done(&id);
        id
    };
    let r = rig_with("ask-noengine", false, summaries_on(None));
    let why = r.m.ask(&done(&r), "Who?").unwrap_err();
    assert!(why.contains("the engine for Summaries"), "{why}");
    let r = rig("ask-off", false);
    assert_eq!(r.m.ask(&done(&r), "Who?"), Err(SUMMARIES_OFF_MSG.into()));
}

/// The page's question and the queue's summary share one line to the engine.
#[test]
fn a_question_and_a_running_summary_take_turns() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("ask-turns", false, summaries_on(Some(llm.clone())));
    let id = r.record_two_party();
    r.wait_summary(&id);
    llm.hold.store(true, Ordering::SeqCst);
    r.m.summarise(&id).unwrap();
    asked(&llm, 2);
    std::thread::scope(|s| {
        let answer = s.spawn(|| r.m.ask(&id, "Who?"));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(llm.seen.lock().unwrap().len(), 2, "one call at a time");
        llm.hold.store(false, Ordering::SeqCst);
        assert!(answer.join().unwrap().unwrap().is_some());
    });
    assert_eq!(r.wait_summary(&id).status, SummaryStatus::Done);
}

/// Cancel, deleting the meeting and quitting: no answer, and nothing written.
#[test]
fn a_question_can_be_stopped() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("ask-stop", false, summaries_on(Some(llm.clone())));
    let id = r.record_two_party();
    r.wait_summary(&id);
    llm.hold.store(true, Ordering::SeqCst);
    let stopped_by = |stop: &dyn Fn()| {
        let n = llm.seen.lock().unwrap().len();
        std::thread::scope(|s| {
            let answer = s.spawn(|| r.m.ask(&id, "Who?"));
            asked(&llm, n + 1);
            assert_eq!(r.m.view().asking.as_ref(), Some(&id));
            assert!(r.m.busy());
            let why = r.m.ask(&id, "And who else?").unwrap_err();
            assert_eq!(why, "Another question is still being answered");
            stop();
            assert_eq!(answer.join().unwrap(), Ok(None));
        });
        assert_eq!(r.m.view().asking, None);
    };
    stopped_by(&|| {
        r.m.cancel_question();
        assert_eq!(r.m.view().asking, None, "at once");
    });
    stopped_by(&|| r.m.shutdown());
    assert_eq!(r.m.get(&id).unwrap().questions, []);
    stopped_by(&|| assert_eq!(r.m.delete(&id), Ok(true)));
    assert!(r.m.get(&id).is_none(), "not written back");
}

#[test]
fn a_meeting_is_renamed_and_a_blank_title_brings_the_default_back() {
    let r = rig("rename", false);
    let m = Meeting {
        id: "m3".into(),
        started_ms: 3,
        status: Status::Done,
        ..Meeting::default()
    };
    r.m.store().save(&m).unwrap();
    r.m.rename("m3", "  Weekly sync  ").unwrap();
    assert_eq!(r.m.get("m3").unwrap().title.as_deref(), Some("Weekly sync"));
    assert_eq!(r.m.list("")[0].title, "Weekly sync");
    r.m.rename("m3", " ").unwrap();
    assert_eq!(r.m.get("m3").unwrap().title, None);
    assert!(r.m.rename("m404", "x").is_err());
}

// ---- D215: one language per meeting -----------------------------------------

use transcript::Turn;

fn said(language: Option<&str>, text: &str) -> CommitResult {
    CommitResult {
        language: language.map(Into::into),
        ..result(text)
    }
}

fn on(route: &str, r: CommitResult) -> CommitResult {
    CommitResult {
        route: Some(murmur_core::RouteInfo {
            engine: route.into(),
            ..Default::default()
        }),
        ..r
    }
}

fn broken() -> CommitResult {
    CommitResult {
        status: murmur_core::CommitStatus::Error,
        error: Some("server unreachable".into()),
        ..result("")
    }
}

/// Ten pieces (7 mic, then 3 call), the 3rd and the 9th in English. The
/// engine names the language of only some; the text tells the others.
fn eight_hebrew_two_english() -> Vec<CommitResult> {
    (0..10)
        .map(|n| match n {
            2 => said(Some("en"), "wrong one"),
            8 => said(None, "wrong two"),
            n if n % 2 == 0 => said(None, &format!("משפט {n}")),
            n => said(Some("he"), &format!("משפט {n}")),
        })
        .collect()
}

fn ten_hebrew() -> Vec<CommitResult> {
    (0..10)
        .map(|n| said(Some("he"), &format!("ישן {n}")))
        .collect()
}

fn is_hebrew(t: &Turn) -> bool {
    t.text.chars().any(|c| ('א'..='ת').contains(&c))
}

fn texts(m: &Meeting) -> Vec<&str> {
    m.turns.iter().map(|t| t.text.as_str()).collect()
}

impl Rig {
    fn script(&self, answers: impl IntoIterator<Item = CommitResult>) {
        *self.asr.script.lock().unwrap() = answers.into_iter().collect();
    }

    fn calls(&self) -> usize {
        self.asr.calls.load(Ordering::SeqCst)
    }

    /// Quit while chunk `at` runs (the test holds it): no other one starts.
    fn quit_in_chunk(&self, at: usize) {
        let t0 = Instant::now();
        let wait = |busy: &dyn Fn() -> bool| {
            while busy() {
                assert!(t0.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&|| self.calls() < at);
        self.m.shutdown();
        self.asr.hold.store(0, Ordering::SeqCst);
        wait(&|| self.m.view().transcribing.is_some());
        assert_eq!(self.calls(), at, "no chunk after the stop");
    }

    /// Record 7 pieces on the mic and 3 on the call, 3 s each with 1 s
    /// pauses, answered by `answers`.
    fn ten_pieces(&self, answers: Vec<CommitResult>) -> Meeting {
        let track = |hz: f32, pieces: usize| {
            let mut pcm = Vec::new();
            for _ in 0..pieces {
                pcm.extend(voiced(hz, 3_000));
                pcm.extend(quiet(1_000));
            }
            pcm
        };
        self.script(answers);
        let id = self.m.start(None).unwrap();
        self.play(&track(150.0, 7), &track(300.0, 3), |_| true);
        self.m.stop().unwrap();
        self.wait_done(&id)
    }
}

#[test]
fn pieces_in_another_language_are_redone_in_the_meetings_main_one() {
    let r = rig("mainlang", false);
    let first = eight_hebrew_two_english().into_iter();
    let mut answers: Vec<CommitResult> = first.map(|a| on("remote", a)).collect();
    answers.extend([
        on("local", said(Some("he"), "תיקון ראשון")),
        on("remote", said(None, "תיקון שני")),
    ]);
    let m = r.ten_pieces(answers);
    assert_eq!(m.status, Status::Done, "{m:?}");
    assert_eq!(m.turns.len(), 10, "{:?}", m.turns);
    assert!(m.turns.iter().all(is_hebrew), "{:?}", m.turns);
    assert_eq!(m.language.as_deref(), Some("auto"));
    let heard = r.asr.heard.lock().unwrap().clone();
    assert_eq!(heard.len(), 12, "exactly the two are redone");
    assert!(heard[..10].iter().all(|h| h.0.is_empty()), "{heard:?}");
    // Forced to Hebrew, on the right track's own audio.
    for (h, on_mic) in heard[10..].iter().zip([true, false]) {
        assert_eq!(h.0, ["he"]);
        assert_eq!(h.1 < 220.0, on_mic, "{h:?}");
        // From the piece's own start, 600 ms of the pause before it, to
        // 400 ms after its speech.
        assert!((3_900..=4_100).contains(&h.2), "{h:?}");
    }
    let redone = |text: &str| m.turns.iter().find(|t| t.text == text).unwrap();
    assert!(redone("תיקון ראשון").start_ms.abs_diff(8_000) <= 300);
    assert_eq!(redone("תיקון ראשון").speaker, transcript::Speaker::Me);
    assert!(redone("תיקון שני").start_ms.abs_diff(4_000) <= 300);
    assert_eq!(redone("תיקון שני").speaker, transcript::Speaker::Others);
    // A redone piece counts once, on the route that redid it.
    assert_eq!((m.routes["remote"], m.routes["local"]), (9, 1));
}

#[test]
fn a_meeting_with_nothing_recognised_says_where_it_was_transcribed() {
    let r = rig("allblank", false);
    let blank = |n| on(if n < 7 { "remote" } else { "local" }, said(None, ""));
    let m = r.ten_pieces((0..10).map(blank).collect());
    assert_eq!((m.status, m.turns.len()), (Status::Done, 0), "{m:?}");
    assert_eq!((m.routes["remote"], m.routes["local"]), (7, 3));
}

/// D219: a piece that came back blank (a hum, say) is no part of the piece
/// after it: forced to one language, an engine can write a word for noise.
#[test]
fn a_redo_leaves_out_a_blank_piece_before_it() {
    let r = rig("redoblank", false);
    let mut answers = ten_hebrew();
    answers[1] = said(Some("he"), "");
    answers[2] = said(Some("en"), "wrong one");
    let m = r.ten_pieces(answers);
    assert_eq!(m.turns.len(), 9, "{:?}", m.turns);
    let heard = r.asr.heard.lock().unwrap().clone();
    assert_eq!(heard.len(), 11, "{heard:?}");
    assert!((3_900..=4_100).contains(&heard[10].2), "{:?}", heard[10]);
}

#[test]
fn a_meeting_nobody_picked_for_uses_the_default_language_until_a_pick() {
    let r = rig("defaultlang", false);
    *r.language.lock().unwrap() = "he".into();
    let m = r.ten_pieces(eight_hebrew_two_english());
    assert_eq!(m.language.as_deref(), Some("he"));
    r.script(eight_hebrew_two_english());
    r.m.set_language(&m.id, "mixed").unwrap();
    let m = r.wait_done(&m.id);
    assert_eq!(m.language.as_deref(), Some("mixed"));
    r.script(eight_hebrew_two_english());
    r.m.set_language(&m.id, "auto").unwrap();
    r.wait_done(&m.id);
    let heard = r.asr.heard.lock().unwrap().clone();
    assert!(heard[..10].iter().all(|h| h.0 == ["he"]), "{heard:?}");
    assert!(heard[10..30].iter().all(|h| h.0.is_empty()), "{heard:?}");
    assert_eq!(heard.len(), 32, "Automatic redoes the two");
    assert!(heard[30..].iter().all(|h| h.0 == ["he"]), "{heard:?}");
}

#[test]
fn openrouters_own_language_is_only_the_default_of_meetings_it_transcribes() {
    let mut p = crate::prefs::Prefs {
        languages: vec!["en".into(), "he".into()],
        ..Default::default()
    };
    assert_eq!(default_language(&p), "auto");
    p.languages = vec!["en".into()];
    assert_eq!(default_language(&p), "en");
    p.developer.cloud.openrouter.stt.language = "de".into();
    assert_eq!(default_language(&p), "en", "another engine's meetings");
    let functions = &mut p.developer.functions.0;
    functions.insert(Function::Meetings, Engine::OpenRouter);
    assert_eq!(default_language(&p), "de");
    p.developer.cloud.openrouter.stt.language.clear();
    assert_eq!(default_language(&p), "en");
}

#[test]
fn a_pick_made_while_another_meeting_is_transcribed_waits_and_keeps_its_audio() {
    let r = rig("relangqueue", false);
    let mut ids: Vec<String> = Vec::new();
    for _ in 0..3 {
        let id = r.record_two_party();
        r.wait_done(&id);
        ids.push(id);
    }
    let old = r.m.get(&ids[0]).unwrap();
    // A fourth is being transcribed: the oldest is past the audio kept.
    let before = r.calls();
    r.asr.hold.store(before + 1, Ordering::SeqCst);
    let fourth = r.record_two_party();
    let t0 = Instant::now();
    while r.calls() == before {
        assert!(t0.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    r.m.set_language(&old.id, "mixed").unwrap();
    let view = r.m.view();
    assert_eq!(view.transcribing.unwrap().id, fourth);
    assert_eq!(view.queued, 1);
    let waiting = r.m.get(&old.id).unwrap();
    assert_eq!(waiting.status, Status::Transcribing);
    assert_eq!(waiting.turns, old.turns, "shown while it waits");
    r.asr.hold.store(0, Ordering::SeqCst);
    let m = r.wait_done(&old.id);
    assert_eq!((m.status, m.error), (Status::Done, None));
    assert_eq!(m.language.as_deref(), Some("mixed"));
    assert_eq!(m.turns.len(), 3);
    assert_ne!(m.turns, old.turns);
    assert_eq!(r.m.get(&fourth).unwrap().status, Status::Done);
    // Its audio survived the fourth's pruning, and goes after its own job.
    let kept = [&ids[0], &ids[1], &ids[2], &fourth].map(|id| r.m.store().has_audio(id));
    assert_eq!(kept, [false, true, true, true]);
}

#[test]
fn a_summary_still_owed_is_made_when_transcribing_again_fails() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("relangsummary", false, summaries_on(Some(llm)));
    let old = r.ten_pieces(ten_hebrew());
    r.wait_summary(&old.id);
    for has_audio in [true, false] {
        // As a quit leaves it: a language picked while the summary waited.
        let mut m = r.m.get(&old.id).unwrap();
        m.status = Status::Transcribing;
        m.summary = Some(MeetingSummary::pending(None));
        r.m.store().save(&m).unwrap();
        if !has_audio {
            for p in r.m.store().audio_paths(&old.id) {
                std::fs::remove_file(p).unwrap();
            }
        }
        r.script([broken(), broken(), broken()]);
        r.m.recover();
        let m = r.wait_done(&old.id);
        assert!(m.error.is_some());
        assert_eq!(m.turns, old.turns);
        assert_eq!(r.wait_summary(&old.id).status, SummaryStatus::Done);
    }
}

#[test]
fn one_language_and_mixed_meetings_cost_no_extra_calls() {
    // In Hebrew, like the meeting: an English one is asked for again.
    let llm = fake_llm("SUMMARY:\nשיחת תכנון.\nACTION ITEMS:\n- אני: לשלוח תוכנית");
    let r = rig_with("mixed", false, summaries_on(Some(llm.clone())));
    let m = r.ten_pieces(ten_hebrew());
    assert_eq!((m.turns.len(), r.calls()), (10, 10));
    r.wait_summary(&m.id);
    // Mixed: each piece keeps its own language.
    r.script(eight_hebrew_two_english());
    r.m.set_language(&m.id, "mixed").unwrap();
    let m = r.wait_done(&m.id);
    assert_eq!((m.turns.len(), r.calls()), (10, 20));
    assert_eq!(m.turns.iter().filter(|t| !is_hebrew(t)).count(), 2);
    assert_eq!(m.language.as_deref(), Some("mixed"));
    // A new transcript gets a new summary.
    r.wait_summary(&m.id);
    let seen = llm.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].contains("wrong one"), "{seen:?}");
    // One language: every piece forced to it, whatever the engine reports.
    r.script(eight_hebrew_two_english());
    r.m.set_language(&m.id, "he-IL").unwrap();
    let m = r.wait_done(&m.id);
    assert_eq!(r.calls(), 30);
    assert_eq!(m.language.as_deref(), Some("he"));
    let heard = r.asr.heard.lock().unwrap().clone();
    assert!(heard[20..].iter().all(|h| h.0 == ["he"]), "{heard:?}");
}

#[test]
fn a_redo_that_gives_nothing_keeps_the_first_text() {
    let r = rig("redoempty", false);
    let mut answers = eight_hebrew_two_english();
    answers.extend([said(Some("he"), ""), broken()]);
    let m = r.ten_pieces(answers);
    assert_eq!(m.status, Status::Done, "{m:?}");
    assert_eq!(r.calls(), 12);
    assert_eq!(m.turns.len(), 10);
    assert!(m.turns.iter().all(|t| t.error.is_none()));
    for first in ["wrong one", "wrong two"] {
        assert!(texts(&m).contains(&first), "{:?}", m.turns);
    }
}

#[test]
fn stopping_midway_keeps_the_old_transcript_and_the_next_start_goes_on() {
    let r = rig("relangstop", false);
    let old = r.ten_pieces(ten_hebrew());
    // Once in the first pass (its 5th chunk), once in the redo (its 1st).
    for at in [5, 11] {
        r.script(eight_hebrew_two_english());
        let before = r.calls();
        r.asr.hold.store(before + at, Ordering::SeqCst);
        r.m.set_language(&old.id, "auto").unwrap();
        assert!(r.m.set_language(&old.id, "en").is_err(), "one at a time");
        r.quit_in_chunk(before + at);
        let m = r.m.get(&old.id).unwrap();
        assert_eq!(m.turns, old.turns, "stopped at {at}");
        assert_eq!(m.status, Status::Transcribing);
        r.script(ten_hebrew());
        r.m.recover();
        assert_eq!(r.wait_done(&old.id).turns, old.turns);
    }
}

#[test]
fn failing_midway_keeps_the_old_transcript_and_can_be_retried() {
    let r = rig("relangfail", false);
    let old = r.ten_pieces(ten_hebrew());
    // Three in a row fail the job; a single one leaves a hole the old
    // transcript does not have; nothing at all is not a transcript.
    let dead = || vec![result("new"), broken(), broken(), broken()];
    let hole = || (0..10).map(|n| if n == 4 { broken() } else { result("new") });
    let none = || (0..10).map(|_| result(""));
    let cases: [(Vec<CommitResult>, &str); 3] = [
        (dead(), "transcription failed: server unreachable"),
        (hole().collect(), "server unreachable"),
        (none().collect(), "no speech was recognised"),
    ];
    for (answers, error) in cases {
        r.script(answers);
        r.m.set_language(&old.id, "en").unwrap();
        let m = r.wait_done(&old.id);
        assert_eq!(m.status, Status::Done);
        assert_eq!(m.error.as_deref(), Some(error));
        assert_eq!(m.turns, old.turns);
    }
    r.script((0..10).map(|n| result(&format!("line {n}"))));
    r.m.retry(&old.id).unwrap();
    let m = r.wait_done(&old.id);
    assert_eq!((m.status, m.error.as_deref()), (Status::Done, None));
    assert_eq!(texts(&m)[0], "line 0");
    assert_eq!(
        m.language.as_deref(),
        Some("en"),
        "the retry keeps the pick"
    );
}

#[test]
fn the_language_menu_needs_the_audio_and_a_known_pick() {
    let r = rig("relangno", false);
    let m = r.ten_pieces(ten_hebrew());
    assert!(r.m.set_language(&m.id, "klingon").is_err());
    for p in r.m.store().audio_paths(&m.id) {
        std::fs::remove_file(p).unwrap();
    }
    assert!(r.m.set_language(&m.id, "he").is_err());
    assert_eq!(r.m.get(&m.id).unwrap(), m, "left as it was");
}

// ---- D223: Speaker 1, 2, 3 --------------------------------------------------

/// A speaker model that hears `parts` (voices as bits, ms).
fn hears(parts: &[(u8, usize)]) -> FindSpeakers {
    let frames = parts.iter().flat_map(|&(v, ms)| vec![v; ms / 10]);
    let speakers = speakers::Speakers::new(frames.collect());
    Arc::new(move |wav, _, on_progress| {
        assert!(wav.to_string_lossy().ends_with(".system.wav"), "{wav:?}");
        on_progress(50.0);
        Ok(speakers.clone())
    })
}

impl Rig {
    /// The user for 3 s, then three on the call without a pause between
    /// them, the first of whom speaks again.
    fn three_on_the_call(&self) -> Meeting {
        let mut mic = voiced(150.0, 3_000);
        mic.extend(quiet(17_000));
        let sys = [
            (0.0, 4_000),
            (300.0, 4_000),
            (450.0, 4_000),
            (600.0, 3_000),
            (300.0, 4_000),
        ];
        let mut sys = sys.map(|(hz, ms)| voiced(hz, ms)).concat();
        sys.extend(quiet(1_000));
        let id = self.m.start(None).unwrap();
        self.play(&mic, &sys, |_| true);
        self.m.stop().unwrap();
        self.wait_done(&id)
    }

    fn hear(&self, find: FindSpeakers) {
        *self.find_speakers.lock().unwrap() = Some(find);
    }
}

/// `Asr` counts without the quiet samples, so it hears 1.22 times the pitch.
fn is_only(heard: f32, hz: f32) -> bool {
    (heard / hz - 1.225).abs() < 0.01
}

const THREE_VOICES: [(u8, usize); 5] = [(0, 4_000), (4, 4_000), (1, 4_000), (2, 3_000), (4, 4_000)];

#[test]
fn others_are_told_apart_and_a_returning_speaker_keeps_the_number() {
    let r = rig("speakers", false);
    r.hear(hears(&THREE_VOICES));
    let m = r.three_on_the_call();
    let who: Vec<String> = m.turns.iter().map(|t| t.who(&m.speaker_names)).collect();
    assert_eq!(
        who,
        ["Me", "Speaker 1", "Speaker 2", "Speaker 3", "Speaker 1"]
    );
    // Each piece has one of the voices, whole.
    let heard = r.asr.heard.lock().unwrap().clone();
    for (h, hz) in heard[1..].iter().zip([300.0, 450.0, 600.0, 300.0]) {
        assert!(is_only(h.1, hz), "{heard:?}");
    }
    assert_eq!(heard.len(), 5);
    // In the copied text and in what the summary reads.
    let text = r.m.text(&m.id).unwrap();
    assert!(
        text.contains("\n[0:08] Speaker 2: caller sentence"),
        "{text}"
    );
    assert!(summary_input(&m).0.contains("\nSpeaker 3: caller"));
}

/// Without the model, when it fails, and with one voice on the call, the
/// transcript and the requests are the ones there were before D223.
#[test]
fn no_model_a_failure_or_one_voice_leave_the_others_as_they_were() {
    let seen = |name: &str, find: Option<FindSpeakers>| {
        let r = rig(name, false);
        *r.find_speakers.lock().unwrap() = find;
        let m = r.three_on_the_call();
        assert_eq!((m.status, m.error), (Status::Done, None));
        let turns = serde_json::to_string(&m.turns).unwrap();
        let heard = r.asr.heard.lock().unwrap().clone();
        (turns, heard)
    };
    let before = seen("nomodel", None);
    assert!(before.0.contains("others") && !before.0.contains("voice"));
    assert_eq!(before.1.len(), 3, "{before:?}");
    let fails: FindSpeakers = Arc::new(|_, _, _| Err("it stopped with exit code: 5".into()));
    assert_eq!(seen("nolabels", Some(fails)), before);
    let one = hears(&[(0, 4_000), (4, 11_000), (2, 450), (4, 3_550)]);
    assert_eq!(seen("onevoice", Some(one)), before);
}

/// A noise the model takes for one more voice has no words, so one person
/// is still all there is on the call.
#[test]
fn a_noise_heard_as_a_voice_is_no_speaker() {
    let r = rig("speakernoise", false);
    r.hear(hears(&[(4, 8_000), (2, 4_000), (4, 7_000)]));
    r.script(["me", "first", "", "second"].map(|t| said(Some("en"), t)));
    let m = r.three_on_the_call();
    let who: Vec<String> = m.turns.iter().map(|t| t.who(&m.speaker_names)).collect();
    assert_eq!(who, ["Me", "Others", "Others"], "{:?}", m.turns);
}

/// D215 with D223: a turn redone in the meeting's language keeps its speaker.
#[test]
fn a_redone_turn_keeps_its_speaker() {
    let r = rig("speakerredo", false);
    r.hear(hears(&THREE_VOICES));
    let mut answers = ten_hebrew();
    answers.truncate(5);
    answers[2] = said(Some("en"), "wrong one");
    answers.push(said(Some("he"), "תיקון"));
    r.script(answers);
    let m = r.three_on_the_call();
    assert_eq!(
        (m.turns[2].who(&m.speaker_names), m.turns[2].text.as_str()),
        ("Speaker 2".into(), "תיקון")
    );
    let heard = r.asr.heard.lock().unwrap().clone();
    assert_eq!(heard.len(), 6);
    assert!(is_only(heard[5].1, 450.0), "its own words only: {heard:?}");
}

// ---- D247: quick replies ----------------------------------------------------

/// A Hebrew meeting of five pieces (`three_on_the_call`), the ones in `blank`
/// without text, then `again`.
fn hebrew_but(blank: &[usize], again: Vec<CommitResult>) -> Vec<CommitResult> {
    let mut answers = ten_hebrew();
    answers.truncate(5);
    for &n in blank {
        answers[n] = said(None, "");
    }
    answers.extend(again);
    answers
}

#[test]
fn an_empty_piece_is_asked_for_once_more_in_the_meetings_language() {
    let r = rig("askagain", false);
    r.hear(hears(&THREE_VOICES));
    r.script(hebrew_but(&[2], vec![said(Some("he"), "לא נכון")]));
    let m = r.three_on_the_call();
    assert_eq!(m.turns.len(), 5, "{:?}", m.turns);
    assert_eq!(
        (m.turns[2].who(&m.speaker_names), m.turns[2].text.as_str()),
        ("Speaker 2".into(), "לא נכון")
    );
    let heard = r.asr.heard.lock().unwrap().clone();
    assert_eq!(heard.len(), 6, "{heard:?}");
    assert_eq!(heard[5].0, ["he"]);
    assert!(is_only(heard[5].1, 450.0), "its own words only: {heard:?}");
}

#[test]
fn a_piece_that_stays_empty_leaves_no_line() {
    let r = rig("staysempty", false);
    r.hear(hears(&THREE_VOICES));
    let again = vec![said(Some("he"), ""), broken()];
    r.script(hebrew_but(&[2, 3], again));
    let m = r.three_on_the_call();
    assert_eq!((m.status, m.error.as_ref()), (Status::Done, None));
    assert_eq!(texts(&m), ["ישן 0", "ישן 1", "ישן 4"]);
    assert_eq!(r.calls(), 7, "each is asked for once");
    assert_eq!(m.routes.values().sum::<u32>(), 3);
}

/// Everything else about these meetings is as in
/// `an_empty_piece_is_asked_for_once_more_in_the_meetings_language`.
#[test]
fn an_empty_piece_is_not_asked_for_again_without_a_reason() {
    let calls = |name: &str, language: &str, labels: bool, answers: Vec<CommitResult>| {
        let r = rig(name, false);
        *r.language.lock().unwrap() = language.into();
        if labels {
            r.hear(hears(&THREE_VOICES));
        }
        r.script(answers);
        let m = r.three_on_the_call();
        assert!(m.turns.iter().all(|t| !t.text.is_empty()), "{:?}", m.turns);
        r.calls()
    };
    let blank = || hebrew_but(&[2], vec![]);
    assert_eq!(calls("askauto", AUTO, true, blank()), 6);
    // Another language pick, or no speaker labels (three pieces then).
    assert_eq!(calls("askmixed", MIXED, true, blank()), 5);
    assert_eq!(calls("askhe", "he", true, blank()), 5);
    assert_eq!(calls("asknolabels", AUTO, false, blank()), 3);
    // It was heard in Hebrew already.
    let mut answers = blank();
    answers[2] = said(Some("he"), "");
    assert_eq!(calls("askheard", AUTO, true, answers), 5);
    // An English meeting.
    let english = (0..5).map(|n| said(None, if n == 2 { "" } else { "a line" }));
    assert_eq!(calls("askenglish", AUTO, true, english.collect()), 5);
    // The microphone's piece: the speaker model does not listen to it.
    assert_eq!(calls("askmic", AUTO, true, hebrew_but(&[0], vec![])), 5);
}

/// A noise after a pause, in which the model hears a voice for `ms`.
#[test]
fn an_empty_piece_is_asked_for_again_only_where_somebody_speaks() {
    for (ms, calls) in [(290, 3), (300, 4)] {
        let r = rig("asknoise", false);
        r.hear(hears(&[
            (4, 4_000),
            (1, 4_000),
            (0, 5_000),
            (1, ms),
            (0, 3_000),
        ]));
        let mut answers = ten_hebrew();
        answers.truncate(2);
        answers.push(said(None, ""));
        r.script(answers);
        let id = r.m.start(None).unwrap();
        let sys = [
            voiced(300.0, 4_000),
            voiced(450.0, 4_000),
            quiet(4_000),
            voiced(600.0, 3_000),
            quiet(1_000),
        ];
        r.play(&quiet(16_000), &sys.concat(), |_| true);
        r.m.stop().unwrap();
        r.wait_done(&id);
        assert_eq!(r.calls(), calls, "{ms} ms");
    }
}

#[test]
fn stopping_between_two_empty_pieces_asks_for_no_more() {
    let r = rig("askstop", false);
    r.hear(hears(&THREE_VOICES));
    r.script(hebrew_but(&[2, 3], vec![]));
    r.asr.hold.store(6, Ordering::SeqCst);
    let (mut mic, sys) = (voiced(150.0, 3_000), voiced(300.0, 15_000));
    mic.extend(quiet(17_000));
    let id = r.m.start(None).unwrap();
    r.play(&mic, &[quiet(4_000), sys, quiet(1_000)].concat(), |_| true);
    r.m.stop().unwrap();
    r.quit_in_chunk(6);
    assert_eq!(r.m.get(&id).unwrap().status, Status::Transcribing);
}

// ---- D226: a speaker's name -------------------------------------------------

/// Every line of that speaker and of no other changes, in the copied text and
/// in the next summary, which no rename makes by itself.
#[test]
fn a_speaker_gets_a_name_shares_it_and_gets_the_number_back() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("speakername", false, summaries_on(Some(llm.clone())));
    r.hear(hears(&THREE_VOICES));
    let id = r.three_on_the_call().id;
    let first = r.wait_summary(&id);
    let turns = r.m.get(&id).unwrap().turns;
    let who = || -> Vec<String> {
        let text = r.m.text(&id).unwrap();
        let name = |l: &str| {
            l.split_once("] ")
                .unwrap()
                .1
                .split_once(": ")
                .unwrap()
                .0
                .into()
        };
        text.lines().map(name).collect()
    };
    let name = |n, name: &str| r.m.name_speaker(&id, n, name);

    name(1, " דנה לוי ").unwrap();
    assert_eq!(
        who(),
        ["Me", "דנה לוי", "Speaker 2", "Speaker 3", "דנה לוי"]
    );
    assert_eq!(r.m.list("דנה").len(), 1, "found by the name");
    name(3, "דנה לוי").unwrap();
    assert_eq!(who(), ["Me", "דנה לוי", "Speaker 2", "דנה לוי", "דנה לוי"]);
    // Undone: the numbers were kept.
    name(3, "").unwrap();
    assert_eq!(
        who(),
        ["Me", "דנה לוי", "Speaker 2", "Speaker 3", "דנה לוי"]
    );
    name(2, "Omer").unwrap();
    name(3, &"Very long ".repeat(9)).unwrap();
    assert_eq!(who()[3].len(), 39);

    // Refused, and nothing changes: another's label, nobody's number, Me.
    let before = r.m.get(&id).unwrap();
    for (n, typed) in [(1, "Me"), (1, "speaker 2"), (4, "Dana"), (0, "Dana")] {
        assert!(name(n, typed).is_err(), "{n} {typed}");
    }
    assert!(r.m.name_speaker("m404", 1, "Dana").is_err());
    assert_eq!(r.m.get(&id).unwrap(), before);
    assert_eq!(before.turns, turns, "the numbers stay in the file");

    // The summary waits for Regenerate, which is told of the names, and that
    // they are separate people though no number is left.
    assert_eq!(before.summary, Some(first));
    assert_eq!(llm.seen.lock().unwrap().len(), 1);
    r.m.summarise(&id).unwrap();
    r.wait_summary(&id);
    let seen = llm.seen.lock().unwrap();
    assert!(seen[1].contains("\nדנה לוי: caller"), "{}", seen[1]);
    assert!(seen[1].contains("\nOmer: caller"), "{}", seen[1]);
    assert!(!seen[1].contains("Speaker"), "{}", seen[1]);
    assert_eq!(*llm.numbered.lock().unwrap(), [true, true]);
}

/// Names belong to one set of numbers: they stay while the meeting is
/// transcribed again and when that fails, and go with the old transcript.
#[test]
fn a_new_transcript_starts_with_fresh_labels() {
    let r = rig("speakerfresh", false);
    r.hear(hears(&THREE_VOICES));
    let id = r.three_on_the_call().id;
    r.m.name_speaker(&id, 1, "Dana").unwrap();
    let names = || r.m.get(&id).unwrap().speaker_names;
    let dana = names();
    assert_eq!(dana, transcript::Names::from([(1, "Dana".into())]));

    r.script((0..5).map(|_| broken()));
    r.m.set_language(&id, AUTO).unwrap();
    assert!(r.wait_done(&id).error.is_some());
    assert_eq!(names(), dana, "the old transcript is still there");

    r.script([]); // it gave up before the last two
    r.asr.hold.store(1, Ordering::SeqCst);
    r.m.set_language(&id, AUTO).unwrap();
    assert_eq!(names(), dana);
    let late = r.m.name_speaker(&id, 2, "Omer");
    assert!(late.is_err(), "it would be lost");
    r.asr.hold.store(0, Ordering::SeqCst);
    let m = r.wait_done(&id);
    assert_eq!((m.error, m.turns.len()), (None, 5));
    assert_eq!(m.speaker_names, transcript::Names::new());
}

/// A name given while the summary is written: both are kept. And a file from
/// before names opens, and stays as it was until there is one.
#[test]
fn a_name_and_a_summary_saved_together_are_both_kept() {
    let llm = fake_llm(ANSWER);
    let r = rig_with("speakerboth", false, summaries_on(Some(llm.clone())));
    r.hear(hears(&THREE_VOICES));
    llm.hold.store(true, Ordering::SeqCst);
    let id = r.three_on_the_call().id;
    asked(&llm, 1);
    let file = r.dir.join(format!("{id}.json"));
    assert!(!std::fs::read_to_string(&file)
        .unwrap()
        .contains("speaker_names"));
    r.m.rename(&id, "Fair").unwrap();
    r.m.set_context(&id, NOTE).unwrap();
    r.m.name_speaker(&id, 2, "Dana").unwrap();
    llm.hold.store(false, Ordering::SeqCst);
    assert_eq!(r.wait_summary(&id).text, "A made-up planning call.");
    let m = r.m.get(&id).unwrap();
    assert_eq!(m.speaker_names[&2], "Dana");
    assert_eq!(
        (m.title.as_deref(), m.context.as_deref()),
        (Some("Fair"), Some(NOTE))
    );
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains(r#""2": "Dana""#));
}

#[test]
fn deleting_the_meeting_or_quitting_stops_the_speaker_model() {
    for quit in [false, true] {
        let r = rig("speakerstop", false);
        let (started, stopped) = <(Arc<AtomicBool>, Arc<AtomicBool>)>::default();
        let (a, b) = (started.clone(), stopped.clone());
        r.hear(Arc::new(move |_, stop, _| {
            a.store(true, Ordering::SeqCst);
            let t0 = Instant::now();
            while !stop() && t0.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(5));
            }
            b.store(stop(), Ordering::SeqCst);
            Err("cancelled".into())
        }));
        let (mic, sys) = two_party();
        let id = r.m.start(None).unwrap();
        r.play(&mic, &sys, |_| true);
        r.m.stop().unwrap();
        let wait = |flag: &AtomicBool| {
            let t0 = Instant::now();
            while !flag.load(Ordering::SeqCst) {
                assert!(t0.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&started);
        let calls = r.calls();
        if quit {
            r.m.shutdown();
        } else {
            r.m.delete(&id).unwrap();
        }
        wait(&stopped);
        while r.m.view().transcribing.is_some() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(r.calls(), calls, "the call's track was not transcribed");
        // Quitting leaves it for the next start.
        let left = r.m.get(&id).map(|m| m.status);
        assert_eq!(left, quit.then_some(Status::Transcribing));
    }
}

/// D244: the call, heard by the microphone, is no "Me" turn, also when its
/// words came out differently there. What the user says is, over the call too.
#[test]
fn the_calls_sound_on_the_microphone_is_no_turn() {
    use leak::tests::{leaked, pcm, phrases, voice};
    let dir = tmp("leak");
    std::fs::create_dir_all(&dir).unwrap();
    let [mic, system] = ["mic.wav", "system.wav"].map(|f| dir.join(f));
    // 0-9 s the call alone, 12-22 s the user over it.
    let silence = vec![0.0; 3 * S];
    let call = [phrases(1, 9 * S), silence, voice(2, 10 * S)].concat();
    let mut heard = leaked(&call, 930);
    for (x, user) in heard[12 * S..].iter_mut().zip(voice(3, 10 * S)) {
        *x += 0.06 * user;
    }
    let write = |path: &PathBuf, x: &[f32]| {
        std::fs::write(path, murmur_core::audio::wav_pcm16(&pcm(x), 16_000)).unwrap()
    };
    write(&mic, &heard);
    write(&system, &call);
    let run = |lines: [&str; 4]| {
        let asr = Arc::new(ToneAsr::default());
        asr.script.lock().unwrap().extend(lines.map(result));
        let (turns, routes) = transcript::transcribe_meeting(
            asr,
            &SessionConfig::default(),
            [&mic, &system],
            Default::default(),
            &Default::default(),
            false,
            None,
            |_| {},
        )
        .unwrap();
        let mine = turns
            .iter()
            .filter(|t| t.speaker == transcript::Speaker::Me);
        let mine: Vec<String> = mine.map(|t| t.text.clone()).collect();
        (mine, routes.values().sum::<u32>())
    };
    let (mine, pieces) = run([
        "blue kettle harbour",
        "my own words",
        "glue settled for her",
        "and so on",
    ]);
    assert_eq!(mine, ["my own words"]);
    assert_eq!(pieces, 4, "it was transcribed");
    // Where the call's own words are missing, these are all there is.
    let (mine, _) = run(["blue kettle harbour", "my own words", "", "and so on"]);
    assert_eq!(mine, ["blue kettle harbour", "my own words"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Probe (D215) with a real engine: how many turns of a Hebrew meeting come
/// out in Latin letters with each piece's own language (Mixed) and with the
/// meeting's main one (Automatic). `MURMUR_MEETING_MODELS` = a `ModelConfig`
/// JSON file, `MURMUR_MEETING_WAVS` = `mic.wav,system.wav`. Audio and models
/// are never committed. Run with `cargo test --features parakeet --lib
/// a_hebrew_meeting_on -- --ignored --nocapture`.
#[test]
#[ignore = "probe: needs real models and audio"]
fn a_hebrew_meeting_on_a_real_engine() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
    let models = std::fs::read_to_string(env("MURMUR_MEETING_MODELS")).unwrap();
    let models = serde_json::from_str(&models).unwrap();
    let wavs = env("MURMUR_MEETING_WAVS");
    let (mic, system) = wavs.split_once(',').unwrap();
    let core = murmur_core::MurmurCore::load_models(&models).unwrap();
    let empty = Arc::new(AtomicUsize::new(0));
    let seen = empty.clone();
    let engine = Arc::new(RouteTally::new(Arc::new(core), move |l| {
        eprintln!("{l}");
        seen.fetch_add(l.ends_with("Empty") as usize, Ordering::SeqCst);
    }));
    let latin = |pick: &str| {
        let mut cfg = session_config(&crate::prefs::Prefs::default());
        let redo_others = transcript::use_language(&mut cfg, pick);
        let (turns, _) = transcript::transcribe_meeting(
            engine.clone(),
            &cfg,
            [mic.as_ref(), system.as_ref()],
            MeetingParams::default(),
            &Default::default(),
            redo_others,
            None,
            |_| {},
        )
        .unwrap();
        let n = turns.iter().filter(|t| !is_hebrew(t)).count();
        eprintln!("{pick}: {n} of {} turns in Latin letters", turns.len());
        eprintln!("{}", transcript::to_text(&turns, &Default::default()));
        n
    };
    let (before, after) = (latin(MIXED), latin(AUTO));
    assert!(before > 0, "the audio does not show the problem");
    assert_eq!(after, 0);
    assert_eq!(empty.load(Ordering::SeqCst), 0, "pieces without text");
}
