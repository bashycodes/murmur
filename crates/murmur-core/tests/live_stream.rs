//! D141: an engine with a live stream (`AsrEngine::live_stream`) is fed
//! while the user speaks, with no D22 pieces; commit only finishes the
//! stream. A fake streaming engine (text = `BurstEchoAsr::words` of what it
//! was fed), no model needed.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use murmur_core::asr::{
    AbortFlag, AsrEngine, AsrError, AsrOutput, AsrRequest, BurstEchoAsr, LiveStream,
};
use murmur_core::config::SessionConfig;
use murmur_core::{CommitStatus, MurmurCore};

const S: usize = 16_000;

#[derive(Default)]
struct Counters {
    /// Samples the streams decoded before `finish`.
    decoded_live: AtomicUsize,
    finishes: AtomicUsize,
    whole_decodes: AtomicUsize,
    /// A `decode_ready` saw the abort flag.
    aborted: AtomicBool,
}

struct FakeStreaming {
    c: Arc<Counters>,
    /// Seconds of decode per second of audio, spent in `decode_ready`.
    rtf: f32,
    /// `finish` returns no text (a stream that missed quiet speech).
    blank: bool,
}

impl FakeStreaming {
    fn new(rtf: f32) -> (Arc<Self>, Arc<Counters>) {
        let c = Arc::new(Counters::default());
        let e = Arc::new(Self {
            c: c.clone(),
            rtf,
            blank: false,
        });
        (e, c)
    }
}

impl AsrEngine for FakeStreaming {
    fn transcribe(&self, pcm: &[f32], _req: &AsrRequest) -> Result<AsrOutput, AsrError> {
        self.c.whole_decodes.fetch_add(1, Ordering::SeqCst);
        Ok(AsrOutput {
            text: BurstEchoAsr::words(pcm),
            ..Default::default()
        })
    }
    fn segmentable(&self) -> bool {
        false
    }
    fn live_stream(&self, _req: &AsrRequest) -> Option<Box<dyn LiveStream>> {
        Some(Box::new(FakeStream {
            c: self.c.clone(),
            rtf: self.rtf,
            blank: self.blank,
            pcm: Vec::new(),
            decoded: Mutex::new(0),
        }))
    }
}

struct FakeStream {
    c: Arc<Counters>,
    rtf: f32,
    blank: bool,
    pcm: Vec<f32>,
    decoded: Mutex<usize>,
}

impl LiveStream for FakeStream {
    fn accept(&mut self, pcm: &[f32]) {
        self.pcm.extend_from_slice(pcm);
    }
    fn decode_ready(&mut self, abort: &AbortFlag) {
        let mut d = self.decoded.lock().unwrap();
        // 0.1 s "chunks", like a streaming encoder.
        while self.pcm.len() - *d >= S / 10 {
            if abort.is_set() {
                self.c.aborted.store(true, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_secs_f32(self.rtf * 0.1));
            *d += S / 10;
            self.c.decoded_live.fetch_add(S / 10, Ordering::SeqCst);
        }
    }
    fn text(&self) -> String {
        BurstEchoAsr::words(&self.pcm[..*self.decoded.lock().unwrap()])
    }
    fn finish(self: Box<Self>, abort: &AbortFlag) -> Result<AsrOutput, AsrError> {
        if abort.is_set() {
            return Err(AsrError::Transcribe("aborted".into()));
        }
        self.c.finishes.fetch_add(1, Ordering::SeqCst);
        let text = if self.blank {
            String::new()
        } else {
            BurstEchoAsr::words(&self.pcm)
        };
        Ok(AsrOutput {
            text,
            ..Default::default()
        })
    }
}

/// A phrase: sine at amplitude 1000·k (BurstEchoAsr says "w<k>").
fn phrase(k: i16, ms: usize) -> Vec<i16> {
    (0..ms * S / 1000)
        .map(|i| ((i as f32 * 0.05).sin() * 1000.0 * k as f32) as i16)
        .collect()
}

/// `n` phrases of 1.5 s with 1 s pauses (D22 would cut at each).
fn dictation(n: i16) -> (Vec<i16>, String) {
    let mut pcm = vec![0i16; S / 4];
    let mut words = Vec::new();
    for k in 1..=n {
        pcm.extend(phrase(k, 1500));
        pcm.extend(vec![0i16; S]);
        words.push(format!("w{k}"));
    }
    (pcm, words.join(" "))
}

fn cfg() -> SessionConfig {
    SessionConfig {
        segment_pause_ms: Some(800),
        partial_interval_ms: Some(300),
        ring_capacity_samples: S * 60,
        ..Default::default()
    }
}

/// Push at `speed`× real time in 40 ms chunks.
fn push_paced(core: &MurmurCore, pcm: &[i16], speed: f32) {
    let t0 = Instant::now();
    for (i, c) in pcm.chunks(640).enumerate() {
        assert!(core.push_audio(c));
        let due = Duration::from_secs_f32(0.04 * (i + 1) as f32 / speed);
        if let Some(w) = due.checked_sub(t0.elapsed()) {
            std::thread::sleep(w);
        }
    }
}

fn wait_until(secs: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn audio_is_decoded_while_speaking_and_commit_only_finishes() {
    let (asr, c) = FakeStreaming::new(0.2);
    let core = MurmurCore::from_engines(asr, None);
    let (pcm, words) = dictation(4);
    core.start_session(cfg()).unwrap();
    let mut previews = Vec::new();
    let t0 = Instant::now();
    for (i, ch) in pcm.chunks(640).enumerate() {
        assert!(core.push_audio(ch));
        if let Some(p) = core.partial() {
            if previews.last() != Some(&p) {
                previews.push(p);
            }
        }
        let due = Duration::from_secs_f32(0.04 * (i + 1) as f32 / 4.0);
        if let Some(w) = due.checked_sub(t0.elapsed()) {
            std::thread::sleep(w);
        }
    }
    assert!(
        wait_until(10, || c.decoded_live.load(Ordering::SeqCst) + S / 10
            > pcm.len()),
        "the stream did not keep up"
    );
    // The preview is the stream's hypothesis, growing word by word.
    assert!(previews.iter().any(|p| p.starts_with("w1")), "{previews:?}");
    assert_eq!(core.partial().as_deref(), Some(words.as_str()));
    let r = core.commit();
    assert_eq!(r.status, CommitStatus::RawTranscript, "{r:?}");
    assert_eq!(r.asr_text, words);
    assert_eq!(c.finishes.load(Ordering::SeqCst), 1);
    assert_eq!(c.whole_decodes.load(Ordering::SeqCst), 0, "no whole decode");
    assert_eq!(r.timings.segments, 0, "no D22 pieces");
    assert!(r.timings.asr_ms < 200, "tail only: {} ms", r.timings.asr_ms);
}

#[test]
fn cancel_stops_a_decode_in_flight_and_drops_the_stream() {
    // Decoding slower than real time: a backlog builds up.
    let (asr, c) = FakeStreaming::new(3.0);
    let core = MurmurCore::from_engines(asr, None);
    let (pcm, _) = dictation(3);
    core.start_session(cfg()).unwrap();
    for ch in pcm.chunks(640) {
        assert!(core.push_audio(ch));
    }
    assert!(wait_until(5, || c.decoded_live.load(Ordering::SeqCst) > 0));
    let t = Instant::now();
    core.cancel();
    assert!(wait_until(2, || c.aborted.load(Ordering::SeqCst)));
    assert!(
        t.elapsed() < Duration::from_millis(1000),
        "{:?}",
        t.elapsed()
    );
    assert_eq!(c.finishes.load(Ordering::SeqCst), 0);

    // The next session gets a fresh stream.
    let (pcm, words) = dictation(1);
    core.start_session(cfg()).unwrap();
    for ch in pcm.chunks(640) {
        assert!(core.push_audio(ch));
    }
    assert_eq!(core.commit().asr_text, words);
    // Live, or whole when the commit came before the first tick.
    assert_eq!(
        c.finishes.load(Ordering::SeqCst) + c.whole_decodes.load(Ordering::SeqCst),
        1
    );
}

#[test]
fn a_blank_stream_result_falls_back_to_a_whole_decode() {
    let c = Arc::new(Counters::default());
    let asr = Arc::new(FakeStreaming {
        c: c.clone(),
        rtf: 0.0,
        blank: true,
    });
    let core = MurmurCore::from_engines(asr, None);
    let (pcm, words) = dictation(2);
    core.start_session(cfg()).unwrap();
    push_paced(&core, &pcm, 8.0);
    assert!(wait_until(5, || c.decoded_live.load(Ordering::SeqCst) > 0));
    let r = core.commit();
    assert_eq!(r.asr_text, words);
    assert_eq!(c.finishes.load(Ordering::SeqCst), 1);
    assert_eq!(c.whole_decodes.load(Ordering::SeqCst), 1);
}

#[test]
fn audio_pushed_all_at_once_still_decodes_completely() {
    // History retry / D58 re-run push a recording faster than real time.
    let (asr, c) = FakeStreaming::new(0.05);
    let core = MurmurCore::from_engines(asr, None);
    let (pcm, words) = dictation(5);
    for _ in 0..2 {
        core.start_session(cfg()).unwrap();
        for ch in pcm.chunks(16_000) {
            assert!(core.push_audio(ch));
        }
        let r = core.commit();
        assert_eq!(r.asr_text, words);
        assert_eq!(r.timings.segments, 0);
    }
    assert_eq!(
        c.finishes.load(Ordering::SeqCst) + c.whole_decodes.load(Ordering::SeqCst),
        2
    );
}
