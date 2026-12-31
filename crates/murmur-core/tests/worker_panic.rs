//! A panic in the core costs one dictation: its commit is an error, and the
//! next dictation on the same core works.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use murmur_core::asr::{AsrEngine, AsrError, AsrOutput, AsrPurpose, AsrRequest, BurstEchoAsr};
use murmur_core::cleanup::{CleanError, CleanPrompt, Cleaner};
use murmur_core::config::SessionConfig;
use murmur_core::{refinish, CommitResult, CommitStatus, MurmurCore};

/// Stands in for dictated text: the slice panic below quotes it.
const DICTATED: &str = "éclair recipe";

#[derive(Clone, Copy, PartialEq)]
enum At {
    /// The start of the session.
    Start,
    /// A live preview, while recording.
    Preview,
    /// The decode at commit.
    Decode,
    /// The text pipeline after the decode.
    Text,
    /// AI cleanup, on its own thread.
    Clean,
}

/// Echoes the audio as words, and panics on the `nth` call at `at`, once.
struct Faulty {
    at: At,
    nth: usize,
    calls: AtomicUsize,
    /// The panic waits for this.
    go: AtomicBool,
    echo: BurstEchoAsr,
}

impl Faulty {
    fn reach(&self, at: At) {
        if at != self.at || self.calls.fetch_add(1, Ordering::SeqCst) + 1 != self.nth {
            return;
        }
        wait_for(|| self.go.load(Ordering::SeqCst));
        std::hint::black_box(&DICTATED[..std::hint::black_box(1)]);
    }

    fn panicked(&self) -> bool {
        self.calls.load(Ordering::SeqCst) >= self.nth
    }
}

impl AsrEngine for Faulty {
    fn transcribe(&self, pcm: &[f32], req: &AsrRequest) -> Result<AsrOutput, AsrError> {
        self.reach(match req.purpose {
            AsrPurpose::Partial => At::Preview,
            _ => At::Decode,
        });
        self.echo.transcribe(pcm, req)
    }

    fn segmentable(&self) -> bool {
        self.reach(At::Start);
        true
    }
}

impl Cleaner for Faulty {
    fn clean(&self, p: &CleanPrompt, _: Instant) -> Result<String, CleanError> {
        self.reach(At::Clean);
        Ok(p.transcript.clone())
    }

    fn budget_ms(&self, session_ms: u64, _: &str) -> u64 {
        self.reach(At::Text);
        session_ms
    }
}

fn core(at: At, nth: usize) -> (MurmurCore, Arc<Faulty>) {
    let f = Arc::new(Faulty {
        at,
        nth,
        calls: AtomicUsize::new(0),
        go: AtomicBool::new(true),
        echo: BurstEchoAsr::new(),
    });
    (MurmurCore::from_engines(f.clone(), Some(f.clone())), f)
}

fn wait_for(done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Starts a dictation of 1 s of sound that [`BurstEchoAsr`] hears as `w<word>`.
fn start(core: &MurmurCore, word: usize) {
    core.start_session(SessionConfig {
        partial_interval_ms: Some(100),
        segment_pause_ms: Some(800),
        llm_skip_clean: false,
        ..Default::default()
    })
    .expect("the worker is there");
    speak(core, word);
}

fn speak(core: &MurmurCore, word: usize) {
    let pcm: Vec<i16> = (0..16_000)
        .map(|i| ((i as f32 * 0.05).sin() * word as f32 * 1000.0) as i16)
        .collect();
    assert!(core.push_audio(&pcm));
}

fn assert_failed(r: &CommitResult) {
    assert_eq!(r.status, CommitStatus::Error, "{r:?}");
    let e = r.error.as_deref().unwrap();
    assert!(e.contains("worker_panic.rs"), "no place in: {e}");
    assert!(!format!("{r:?}").contains("clair"), "quotes the text: {e}");
}

/// The next dictation holds its own audio and text, and nothing older.
fn assert_next_works(core: &MurmurCore) {
    start(core, 12);
    assert_own(&core.commit());
}

fn assert_own(r: &CommitResult) {
    assert_eq!(r.status, CommitStatus::Formatted, "{r:?}");
    assert_eq!(r.asr_text, "w12");
    assert_eq!((r.timings.audio_ms, r.truncated), (1000, false));
    assert_eq!(r.timings.dropped_samples, 0);
}

#[test]
fn a_panic_in_the_decode_costs_one_dictation() {
    let (core, _) = core(At::Decode, 1);
    start(&core, 8);
    assert_failed(&core.commit());
    assert_next_works(&core);
}

#[test]
fn a_panic_after_the_decode_costs_one_dictation() {
    let (core, _) = core(At::Text, 1);
    start(&core, 8);
    assert_failed(&core.commit());
    assert_next_works(&core);
}

/// The text step again on the client, on the caller's thread.
#[test]
fn a_panic_in_refinish_is_an_error_with_the_servers_timings() {
    let (core, f) = core(At::Text, 2);
    start(&core, 8);
    let server = core.commit();
    assert_eq!(server.status, CommitStatus::Formatted, "{server:?}");
    let cfg = SessionConfig {
        llm_skip_clean: false,
        ..Default::default()
    };
    let r = refinish(&cfg, &Default::default(), Some(f), server.clone());
    assert_failed(&r);
    assert_eq!(r.timings, server.timings);
}

/// AI cleanup is optional: without its answer the text is still there.
#[test]
fn a_panic_in_ai_cleanup_costs_only_the_cleanup() {
    let (core, _) = core(At::Clean, 1);
    start(&core, 12);
    let r = core.commit();
    assert_eq!(r.status, CommitStatus::RawTranscript, "{r:?}");
    assert_eq!(r.asr_text, "w12");
    assert_next_works(&core);
}

#[test]
fn a_panic_at_the_start_fails_that_dictations_commit() {
    let (core, _) = core(At::Start, 1);
    start(&core, 8);
    assert_failed(&core.commit());
    assert_next_works(&core);
}

/// While recording there is nobody to answer: the preview goes, audio is
/// still taken, and the commit says what happened.
#[test]
fn a_panic_in_a_preview_fails_that_dictations_commit() {
    let (core, f) = core(At::Preview, 2);
    start(&core, 8);
    wait_for(|| core.partial().is_some());
    speak(&core, 8);
    wait_for(|| f.panicked() && core.partial().is_none());
    speak(&core, 8);
    assert_failed(&core.commit());
    assert_next_works(&core);
}

#[test]
fn a_cancelled_dictation_that_panicked_leaves_nothing_behind() {
    let (core, f) = core(At::Preview, 1);
    start(&core, 8);
    wait_for(|| f.panicked());
    core.cancel();
    assert_next_works(&core);
}

/// Back-to-back dictations: the next one is already recording when the
/// commit of the one before panics.
#[test]
fn a_dictation_already_recording_survives_the_panic() {
    let (core, f) = core(At::Decode, 1);
    f.go.store(false, Ordering::SeqCst);
    start(&core, 8);
    std::thread::scope(|s| {
        let first = s.spawn(|| core.commit());
        wait_for(|| f.panicked());
        start(&core, 12);
        f.go.store(true, Ordering::SeqCst);
        assert_failed(&first.join().unwrap());
    });
    assert_own(&core.commit());
}

/// Runs itself in a process of its own to read all that reaches stderr
/// (the server's log).
#[test]
fn the_log_names_the_place_and_not_the_text() {
    const CHILD: &str = "MURMUR_WORKER_PANIC_CHILD";
    if std::env::var_os(CHILD).is_some() {
        for at in [At::Decode, At::Clean] {
            let (core, f) = core(at, 1);
            start(&core, 8);
            core.commit();
            assert!(f.panicked());
        }
        let _ = std::thread::spawn(|| panic!("on another thread")).join();
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "the_log_names_the_place_and_not_the_text",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{log}");
    let places = log.matches("a dictation panicked at crates").count();
    assert_eq!(places, 2, "{log}");
    assert!(!log.contains("clair"), "quotes the text: {log}");
    assert!(log.contains("on another thread"), "{log}");
}
