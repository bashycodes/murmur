//! D141: an engine with a live stream (`AsrEngine::live_stream`) is fed
//! while the user speaks, with no D22 pieces; commit only finishes the
//! stream. `StreamingEchoAsr` (text = `BurstEchoAsr::words` of what it was
//! fed, 0.1 s chunks), no model needed.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use murmur_core::asr::StreamingEchoAsr;
use murmur_core::config::SessionConfig;
use murmur_core::{CommitStatus, MurmurCore};

const S: usize = 16_000;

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

fn core_on(asr: StreamingEchoAsr) -> (MurmurCore, Arc<murmur_core::asr::StreamingCounts>) {
    let c = asr.counts.clone();
    (MurmurCore::from_engines(Arc::new(asr), None), c)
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
    let (core, c) = core_on(StreamingEchoAsr::with_rtf(0.2));
    let (pcm, words) = dictation(4);
    core.start_session(cfg()).unwrap();
    let mut previews: Vec<String> = Vec::new();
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

/// History Retry, the D58 re-run and Notetaker chunks push a recording at
/// once: the stream takes it on one tick, decodes one chunk per tick, and
/// a commit right after waits for one chunk, not the backlog.
#[test]
fn bulk_push_then_commit_waits_for_one_chunk_not_the_backlog() {
    let (core, c) = core_on(StreamingEchoAsr::with_rtf(0.2));
    let (pcm, words) = dictation(6);
    core.start_session(cfg()).unwrap();
    for ch in pcm.chunks(S) {
        assert!(core.push_audio(ch));
    }
    assert!(wait_until(5, || c.decoded_live.load(Ordering::SeqCst) > 0));
    let r = core.commit();
    assert_eq!(r.asr_text, words);
    assert_eq!(r.timings.segments, 0);
    assert!(r.timings.wait_ms < 150, "waited {} ms", r.timings.wait_ms);
    // The backlog was decoded inside the commit, and asr_ms says so.
    assert!(r.timings.asr_ms > 1000, "asr {} ms", r.timings.asr_ms);
    assert_eq!(c.finishes.load(Ordering::SeqCst), 1);
    assert_eq!(c.whole_decodes.load(Ordering::SeqCst), 0);
}

#[test]
fn cancel_with_a_backlog_stops_within_one_chunk() {
    // Decoding slower than real time: a backlog builds up.
    let (core, c) = core_on(StreamingEchoAsr::with_rtf(1.0));
    let (pcm, _) = dictation(3);
    core.start_session(cfg()).unwrap();
    for ch in pcm.chunks(S) {
        assert!(core.push_audio(ch));
    }
    assert!(wait_until(5, || c.decoded_live.load(Ordering::SeqCst) > 0));
    core.cancel();
    std::thread::sleep(Duration::from_millis(150));
    let after = c.decoded_live.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        c.decoded_live.load(Ordering::SeqCst),
        after,
        "still decoding"
    );
    assert_eq!(c.finishes.load(Ordering::SeqCst), 0);

    // The next session gets a fresh stream.
    let (pcm, words) = dictation(1);
    core.start_session(cfg()).unwrap();
    for ch in pcm.chunks(640) {
        assert!(core.push_audio(ch));
    }
    assert_eq!(core.commit().asr_text, words);
}

/// A stream that returns nothing on speech, or fails: the whole buffer is
/// decoded instead, the commit does not fail.
#[test]
fn a_blank_or_failed_stream_falls_back_to_a_whole_decode() {
    for (blank, fail) in [(true, false), (false, true)] {
        let (core, c) = core_on(StreamingEchoAsr {
            blank,
            fail,
            ..Default::default()
        });
        let (pcm, words) = dictation(2);
        core.start_session(cfg()).unwrap();
        push_paced(&core, &pcm, 8.0);
        assert!(wait_until(5, || c.decoded_live.load(Ordering::SeqCst) > 0));
        let r = core.commit();
        assert_eq!(r.asr_text, words, "blank {blank} fail {fail}");
        assert_eq!(c.whole_decodes.load(Ordering::SeqCst), 1);
    }
}

/// Speech quieter than `vad::ASR_LEVEL_BELOW`: the whole decode raises it,
/// the stream got it unlevelled, so commit decodes the whole buffer.
#[test]
fn quiet_speech_decodes_the_levelled_whole_buffer() {
    let (core, c) = core_on(StreamingEchoAsr::default());
    let mut pcm = vec![0i16; S / 4];
    pcm.extend((0..2 * S).map(|i| ((i as f32 * 0.05).sin() * 250.0) as i16));
    pcm.extend(vec![0i16; S / 2]);
    core.start_session(cfg()).unwrap();
    push_paced(&core, &pcm, 8.0);
    assert!(wait_until(5, || c.decoded_live.load(Ordering::SeqCst) > 0));
    let r = core.commit();
    assert_eq!(c.whole_decodes.load(Ordering::SeqCst), 1, "{r:?}");
    assert_eq!(c.finishes.load(Ordering::SeqCst), 0);
    assert!(!r.asr_text.is_empty(), "{r:?}");
}
