//! Meeting transcription (D44): a recording of any length (a meeting, a
//! phone call: minutes to hours) turned into timestamped segments.
//!
//! A dictation session is capped by `SessionConfig::max_samples`; a
//! meeting is not one session. [`MeetingTranscriber`] streams the audio
//! through the pause [`Segmenter`] (D22), cuts it into chunks of at most
//! [`MeetingParams::max_ms`] at pauses, and runs each chunk as **one
//! ordinary dictation** through a [`ChunkTranscriber`]: `MurmurCore` here,
//! `murmur_router::Router` (route order + fallbacks) in murmur-router. Only
//! the open chunk is buffered, so memory stays bounded however long the
//! recording is; each finished chunk becomes a [`Segment`] (start, end,
//! text) and is dropped.
//!
//! Chunking rules, all a pure function of the audio (push sizes never
//! move a cut):
//!
//! * a segmenter cut (pause of `pause_ms` once the chunk is `min_ms`
//!   long, or the soft max in the longest recent gap) closes the chunk;
//! * a chunk reaching `max_ms` without a cut is closed at its longest
//!   pause (else its quietest frame) by [`split_long`], never mid-word
//!   when there is any pause;
//! * a cut that would leave only scraps of speech (under 200 ms on end,
//!   which the engines refuse as key taps) is not made: a scrap goes with
//!   the speech after it, when that follows within [`SCRAP_JOIN`];
//! * [`MeetingTranscriber::cut_at`] adds the caller's own cuts (the changes
//!   of speaker, D223), wherever the pauses are. Between two of them one
//!   person speaks, so a pause is cut only when the chunk would pass
//!   `soft_max_ms`, or when it is over [`JOIN_GAP`];
//! * audio with no speech is never transcribed: once `max_ms` is buffered,
//!   all but the last second before the speech is dropped.
//!
//! A segment starts at the first clear speech in its chunk and ends with the
//! last run (whole-chunk VAD), in ms from the start of the recording. A
//! scrap does not move the start: typing looks the same as a quiet word.
//!
//! Push-based so it serves both a file ([`transcribe_pcm`]) and a live
//! recording (Notetaker, call capture): `push` blocks while a chunk is
//! transcribed, so a live shell feeds it from a worker thread.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::config::{SessionConfig, SAMPLE_RATE};
use crate::segment::{split_long, SegmentParams, Segmenter, RECOMMENDED_PAUSE_MS};
use crate::vad::{self, FRAME};
use crate::{CommitResult, CommitStatus, MurmurCore};

/// D219: a scrap of speech is sent with the speech after it when no gap on
/// the way is longer. Measured on a quiet Hebrew sentence that was all
/// scraps: 2.9 s between two of them, 4.1 s from the last to clear speech.
const SCRAP_JOIN: usize = 5 * SAMPLE_RATE;

/// D223: one speaker's sentences are one chunk across pauses up to this. In a
/// longer one someone on another track (the user) may have answered, and the
/// answer must not come after both.
const JOIN_GAP: usize = 2 * SAMPLE_RATE;

/// D223: the shortest chunk that ends at such a pause, the silence before its
/// speech included. The usual 8 s would join two short sentences with the
/// user's answer in between; 3 s would send twice as many pieces under 1 s.
const PAUSE_MIN: usize = 4 * SAMPLE_RATE;

/// Chunking settings. Defaults: 800 ms pauses, chunks of 8-30 s (Whisper's
/// window is 30 s; longer chunks keep more context than dictation's 4 s).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeetingParams {
    pub pause_ms: u32,
    pub min_ms: u32,
    pub soft_max_ms: u32,
    /// Hard cap of one chunk (and of the audio ever buffered).
    pub max_ms: u32,
    /// Abort the job after this many chunks in a row failed on every route
    /// (0 = never). A single failed chunk is kept as a [`Segment`] with
    /// `error` set and the job goes on.
    pub max_consecutive_errors: u32,
}

impl Default for MeetingParams {
    fn default() -> Self {
        Self {
            pause_ms: RECOMMENDED_PAUSE_MS,
            min_ms: 8_000,
            soft_max_ms: 25_000,
            max_ms: 30_000,
            max_consecutive_errors: 3,
        }
    }
}

impl MeetingParams {
    fn max_samples(&self) -> usize {
        (self.max_ms.max(self.min_ms).max(2_000) as usize) * SAMPLE_RATE / 1000
    }
}

/// One timestamped piece of a meeting transcript.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Segment {
    /// Start / end of the speech, ms from the start of the recording.
    pub start_ms: u64,
    pub end_ms: u64,
    /// Start of the audio sent for this chunk, ms (not in the JSON): quiet
    /// words can come ahead of `start_ms`.
    #[serde(skip)]
    pub from_ms: u64,
    /// The chunk's `final_text` (empty only with `error`, or when asked for:
    /// [`MeetingTranscriber::keep_empty`]).
    pub text: String,
    /// Language the engine reported for this chunk.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// `local` / `remote` / `cloud`, when the engine reports a route.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// Every route failed for this chunk (the commit's error message).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// How far a job is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// Audio handled so far (transcribed, or dropped as silence), ms.
    pub done_ms: u64,
    /// Audio received so far, ms.
    pub received_ms: u64,
    /// Length of the whole recording when known (a file), ms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_ms: Option<u64>,
    pub segments: usize,
}

impl Progress {
    /// Percent done (0-100) when the total is known.
    pub fn percent(&self) -> Option<f32> {
        let t = self.total_ms?;
        Some(if t == 0 {
            100.0
        } else {
            (self.done_ms as f32 * 100.0 / t as f32).min(100.0)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeetingError {
    #[error("cancelled")]
    Cancelled,
    /// `max_consecutive_errors` chunks in a row failed; the last error.
    #[error("transcription failed: {0}")]
    Failed(String),
}

/// What runs one chunk: a whole dictation (start, push, commit) on the
/// normal route. Never fails: errors come back as an `ERROR` result, like
/// `MurmurCore::commit` / `Router::commit`.
pub trait ChunkTranscriber {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> CommitResult;
    /// Abort a `transcribe_chunk` running on another thread (best effort).
    fn abort(&self) {}
}

impl<T: ChunkTranscriber + ?Sized> ChunkTranscriber for Arc<T> {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> CommitResult {
        (**self).transcribe_chunk(pcm, cfg)
    }
    fn abort(&self) {
        (**self).abort()
    }
}

impl<T: ChunkTranscriber + ?Sized> ChunkTranscriber for &T {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> CommitResult {
        (**self).transcribe_chunk(pcm, cfg)
    }
    fn abort(&self) {
        (**self).abort()
    }
}

impl ChunkTranscriber for MurmurCore {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> CommitResult {
        if let Err(e) = self.start_session(cfg.clone()) {
            return error_result(e.to_string());
        }
        self.push_audio(pcm);
        self.commit()
    }
    fn abort(&self) {
        self.cancel()
    }
}

fn error_result(msg: String) -> CommitResult {
    let mut r: CommitResult = serde_json::from_str(
        r#"{"status":"ERROR","asr_text":"","final_text":"","language":null,"timings":{"audio_ms":0,"asr_ms":0,"llm_ms":0,"postprocess_ms":0,"total_ms":0,"dropped_samples":0},"press_enter":false,"fallback_reason":null,"truncated":false,"error":null}"#,
    )
    .expect("static CommitResult JSON");
    r.error = Some(msg);
    r
}

/// The session config every chunk runs with: the caller's dictation
/// settings (languages, dictionary, cleanup) with the per-session limits
/// opened up to the chunk and the dictation-only features off (hands-free
/// endpoint, in-session pause segmentation, partials, "press enter").
pub fn chunk_session(base: &SessionConfig, params: &MeetingParams) -> SessionConfig {
    let max = params.max_samples();
    let mut c = SessionConfig {
        max_samples: base.max_samples.max(max),
        endpoint_silence_ms: None,
        segment_pause_ms: None,
        partial_interval_ms: None,
        press_enter_enabled: false,
        ..base.clone()
    };
    c.fit_ring_to(max);
    c
}

/// Cancels a running job from any thread: no new chunk starts, and the
/// chunk in flight is aborted (`ChunkTranscriber::abort`).
#[derive(Clone)]
pub struct CancelHandle {
    flag: Arc<AtomicBool>,
    abort: Arc<dyn Fn() + Send + Sync>,
}

impl CancelHandle {
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        (self.abort)();
    }
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Streaming meeting transcriber (see the module docs).
pub struct MeetingTranscriber<E: ChunkTranscriber> {
    engine: Arc<E>,
    cfg: SessionConfig,
    params: MeetingParams,
    max_samples: usize,
    seg: Segmenter,
    /// Audio of the open chunk, from absolute sample `buf_start`.
    buf: Vec<i16>,
    buf_start: usize,
    /// Segmenter cuts already acted on.
    cuts_seen: usize,
    /// The caller's cuts still ahead ([`Self::cut_at`]).
    own_cuts: VecDeque<usize>,
    /// The caller cuts, so pauses are cut only where they must be.
    joins: bool,
    /// Chunks without text are segments too ([`Self::keep_empty`]).
    keeps_empty: bool,
    /// With `joins`: the last pause that can end the open chunk, should it
    /// get too long.
    held: Option<usize>,
    /// With `joins`: end of the speech before the last pause looked at.
    long_pause: usize,
    total: Option<usize>,
    segments: usize,
    errors_in_row: u32,
    cancel: Arc<AtomicBool>,
}

impl<E: ChunkTranscriber + Send + Sync + 'static> MeetingTranscriber<E> {
    /// `cfg` = the user's dictation settings (`languages` decides Hebrew /
    /// English / auto per chunk); see [`chunk_session`].
    pub fn new(engine: Arc<E>, cfg: &SessionConfig, params: MeetingParams) -> Self {
        let max_samples = params.max_samples();
        Self {
            engine,
            cfg: chunk_session(cfg, &params),
            seg: Segmenter::new(SegmentParams {
                pause_ms: params.pause_ms,
                min_ms: params.min_ms,
                soft_max_ms: params.soft_max_ms.min(params.max_ms),
                scraps_max_ms: None,
            }),
            params,
            max_samples,
            buf: Vec::with_capacity(max_samples + SAMPLE_RATE),
            buf_start: 0,
            cuts_seen: 0,
            own_cuts: VecDeque::new(),
            joins: false,
            keeps_empty: false,
            held: None,
            long_pause: 0,
            total: None,
            segments: 0,
            errors_in_row: 0,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel_handle(&self) -> CancelHandle {
        let e = self.engine.clone();
        CancelHandle {
            flag: self.cancel.clone(),
            abort: Arc::new(move || e.abort()),
        }
    }
}

impl<E: ChunkTranscriber> MeetingTranscriber<E> {
    /// Cut at these samples too (from the start, ascending), and at a pause
    /// only where the module docs say. Like any other cut, one that would
    /// leave only scraps of speech is not made.
    pub fn cut_at(&mut self, samples: Vec<usize>) {
        self.joins = !samples.is_empty();
        self.own_cuts = samples.into();
    }

    /// Hand on the chunks that came back without text too (D247), for a
    /// caller that asks for them again.
    pub fn keep_empty(&mut self) {
        self.keeps_empty = true;
    }

    /// Length of the whole recording, when known, for [`Progress::percent`].
    pub fn set_total_samples(&mut self, n: usize) {
        self.total = Some(n);
    }

    pub fn progress(&self) -> Progress {
        let ms = |s: usize| (s * 1000 / SAMPLE_RATE) as u64;
        Progress {
            done_ms: ms(self.buf_start),
            received_ms: ms(self.seg.fed()),
            total_ms: self.total.map(ms),
            segments: self.segments,
        }
    }

    /// Samples held right now (the open chunk); never above `max_ms` + 1 s.
    pub fn buffered_samples(&self) -> usize {
        self.buf.len()
    }

    /// Feed the next samples (16 kHz mono, in order). Returns the segments
    /// of the chunks this closed (possibly none).
    pub fn push(&mut self, pcm: &[i16]) -> Result<Vec<Segment>, MeetingError> {
        let mut out = Vec::new();
        // Feed in pieces so a cut is acted on before the buffer outgrows
        // the cap, however large the caller's block is.
        for piece in pcm.chunks(FRAME * 10) {
            self.check_cancel()?;
            self.seg.push(&to_f32(piece));
            self.buf.extend_from_slice(piece);
            self.drain(&mut out)?;
        }
        Ok(out)
    }

    /// Transcribe what is left (end of the recording). Pushing after this
    /// starts a new chunk at the current position.
    pub fn finish(&mut self) -> Result<Vec<Segment>, MeetingError> {
        let mut out = Vec::new();
        self.check_cancel()?;
        let end = self.buf_start + self.buf.len();
        self.close_at(end, &mut out)?;
        self.drop_to(end);
        Ok(out)
    }

    fn check_cancel(&self) -> Result<(), MeetingError> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(MeetingError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn speech_in_buffer(&self) -> bool {
        self.seg.speech_end_sample() > self.buf_start
    }

    /// The next cut in the audio received so far, of both kinds.
    fn next_cut(&mut self) -> Option<usize> {
        let end = self.buf_start + self.buf.len();
        loop {
            let pause = self.seg.cuts().get(self.cuts_seen).copied();
            let own = self.own_cuts.front().copied().filter(|&at| at <= end);
            let own_first = own.is_some_and(|at| pause.is_none_or(|p| at <= p));
            if self.joins {
                let next = if own_first { own } else { pause };
                if let Some(at) = self.cut_in_turn(next, end) {
                    return Some(at);
                }
            }
            if own_first {
                return self.own_cuts.pop_front();
            }
            self.cuts_seen += pause.is_some() as usize;
            if !self.joins {
                return pause;
            }
            let min = self.params.min_ms as usize * SAMPLE_RATE / 1000;
            let pause = Some(pause?).filter(|&p| self.long_enough(p, min));
            self.held = pause.or(self.held);
        }
    }

    /// A chunk that ends at `at` has the shortest length, `min`. Sooner after
    /// a change of speaker a pause would leave a scrap.
    fn long_enough(&self, at: usize, min: usize) -> bool {
        at >= self.buf_start + min
    }

    /// Between two changes of speaker: the pause to cut at now. `next` = the
    /// next cut there is, if any.
    fn cut_in_turn(&mut self, next: Option<usize>, end: usize) -> Option<usize> {
        let samples = |ms: u32| ms as usize * SAMPLE_RATE / 1000;
        let change = self.own_cuts.front().copied().unwrap_or(usize::MAX);
        let quiet = self.seg.speech_end_sample();
        // Right before a change of speaker only a word would be left.
        if end >= quiet + JOIN_GAP && change > end + JOIN_GAP && quiet > self.long_pause {
            self.long_pause = quiet;
            let at = quiet + samples(self.params.pause_ms) / 2;
            if self.long_enough(at, PAUSE_MIN) {
                return Some(at);
            }
        }
        let limit = self.buf_start + samples(self.params.soft_max_ms.min(self.params.max_ms));
        // A second later, all pauses up to the limit are known.
        let over = next.map_or(end >= limit + SAMPLE_RATE, |at| at > limit);
        if over && change > self.buf_start + self.max_samples {
            return self.held.take();
        }
        None
    }

    fn drain(&mut self, out: &mut Vec<Segment>) -> Result<(), MeetingError> {
        while let Some(cut) = self.next_cut() {
            // A cut at or before a forced cut is stale.
            if cut > self.buf_start {
                self.close_at(cut, out)?;
            }
        }
        if self.buf.len() < self.max_samples {
            return Ok(());
        }
        let end = self.buf_start + self.buf.len();
        if !self.speech_in_buffer() {
            // Silence: a run starting in the last second is not confirmed yet.
            self.drop_to(end - SAMPLE_RATE.min(self.buf.len()));
            return Ok(());
        }
        let runs = self.runs(end);
        let frames = self.buf.len().div_ceil(FRAME);
        let first = first_speech(&runs, frames) * FRAME;
        let clear = vad::clear_run(&runs).map_or(frames, |r| r.start) * FRAME;
        let excess = if first >= 2 * SAMPLE_RATE {
            // All but a second of what comes before the speech.
            first - SAMPLE_RATE
        } else {
            // Scraps all the way (typing): only the last can be its start.
            clear.saturating_sub(SCRAP_JOIN)
        };
        if excess >= SAMPLE_RATE {
            self.drop_to(self.buf_start + excess);
        } else {
            let f = to_f32(&self.buf);
            let mut at = 0;
            while at < f.len() && vad::clear_run(&self.runs(self.buf_start + at)).is_none() {
                let pieces = split_long(&f[at..], f.len() - at - 1);
                at += pieces.first().map_or(f.len() - at, |r| r.end);
            }
            self.close_at(self.buf_start + at, out)?;
        }
        Ok(())
    }

    /// Speech runs of `buf_start..at`, in frames from `buf_start`.
    fn runs(&self, at: usize) -> Vec<Range<usize>> {
        vad::runs(&to_f32(&self.buf[..at - self.buf_start]))
    }

    fn drop_to(&mut self, at: usize) {
        let n = at - self.buf_start;
        self.buf.drain(..n);
        self.buf_start = at;
        self.seg.start_piece(at);
    }

    /// Transcribe `buf_start..at` as one chunk and drop it. With only scraps
    /// in it (after a forced cut, say), which the engine would refuse
    /// ([`vad::Speech::only_taps`]), it stays open instead.
    fn close_at(&mut self, at: usize, out: &mut Vec<Segment>) -> Result<(), MeetingError> {
        // Scraps a cut was skipped for, too far from the speech after all.
        let runs = self.runs(at);
        let near = first_speech(&runs, (at - self.buf_start).div_ceil(FRAME));
        let skipped = self.seg.skipped_cut();
        let far = |r: &&Range<usize>| r.end <= near && self.buf_start + r.end * FRAME <= skipped;
        if let Some(r) = runs.iter().rfind(far) {
            self.drop_to(self.buf_start + r.end * FRAME);
        }
        let runs = self.runs(at);
        let Some(first) = vad::clear_run(&runs) else {
            return Ok(());
        };
        let last = runs.last().unwrap_or(first).end;
        let start = self.buf_start;
        let n = at - start;
        let r = self.engine.transcribe_chunk(&self.buf[..n], &self.cfg);
        self.check_cancel()?;
        let ms = |s: usize| (s * 1000 / SAMPLE_RATE) as u64;
        let seg = Segment {
            start_ms: ms(start + first.start * FRAME),
            end_ms: ms(start + (last * FRAME).min(n)),
            from_ms: ms(start),
            text: r.final_text.trim().to_string(),
            language: r.language.clone(),
            engine: r.route.as_ref().map(|x| x.engine.clone()),
            error: None,
        };
        self.drop_to(at);
        match r.status {
            CommitStatus::Error => {
                let msg = r.error.unwrap_or_else(|| "error".into());
                if msg == "cancelled" && self.cancel.load(Ordering::SeqCst) {
                    return Err(MeetingError::Cancelled);
                }
                self.errors_in_row += 1;
                let cap = self.params.max_consecutive_errors;
                if cap > 0 && self.errors_in_row >= cap {
                    return Err(MeetingError::Failed(msg));
                }
                self.segments += 1;
                out.push(Segment {
                    text: String::new(),
                    error: Some(msg),
                    ..seg
                });
            }
            _ => {
                self.errors_in_row = 0;
                if self.keeps_empty || !seg.text.is_empty() {
                    self.segments += 1;
                    out.push(seg);
                }
            }
        }
        Ok(())
    }
}

fn to_f32(pcm: &[i16]) -> Vec<f32> {
    pcm.iter().map(|&s| s as f32 / 32768.0).collect()
}

/// Where the first clear speech of a chunk starts (`end` = none yet),
/// counting the scraps before it with no gap over [`SCRAP_JOIN`].
fn first_speech(runs: &[Range<usize>], end: usize) -> usize {
    let clear = vad::clear_run(runs).map_or(end, |r| r.start);
    let mut start = clear;
    for r in runs.iter().rev().filter(|r| r.start < clear) {
        if (start - r.end) * FRAME > SCRAP_JOIN {
            break;
        }
        start = r.start;
    }
    start
}

/// The whole transcript of a job.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcript {
    pub segments: Vec<Segment>,
    /// Length of the recording, ms.
    pub duration_ms: u64,
}

impl Transcript {
    /// `[hh:mm:ss.mmm --> hh:mm:ss.mmm] text`, one segment per line.
    pub fn to_text(&self) -> String {
        self.segments
            .iter()
            .map(|s| {
                let t = s
                    .error
                    .as_deref()
                    .map_or(s.text.clone(), |e| format!("[error: {e}]"));
                format!("[{} --> {}] {t}", clock(s.start_ms), clock(s.end_ms))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// `hh:mm:ss.mmm`.
pub fn clock(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// Run a whole recording from `source` (blocks of 16 kHz mono PCM, e.g. a
/// WAV read block by block): `on_segment` sees each segment as it is
/// made, `on_progress` the progress after every block. `total_samples`
/// (when known) gives `Progress::percent`.
pub fn transcribe_stream<E, I, B>(
    t: &mut MeetingTranscriber<E>,
    source: I,
    total_samples: Option<usize>,
    mut on_segment: impl FnMut(&Segment),
    mut on_progress: impl FnMut(Progress),
) -> Result<Transcript, MeetingError>
where
    E: ChunkTranscriber,
    I: IntoIterator<Item = B>,
    B: AsRef<[i16]>,
{
    if let Some(n) = total_samples {
        t.set_total_samples(n);
    }
    let mut segments = Vec::new();
    for block in source {
        for s in t.push(block.as_ref())? {
            on_segment(&s);
            segments.push(s);
        }
        on_progress(t.progress());
    }
    for s in t.finish()? {
        on_segment(&s);
        segments.push(s);
    }
    let p = t.progress();
    on_progress(p);
    let ms = p.received_ms;
    Ok(Transcript {
        segments,
        duration_ms: ms,
    })
}

/// [`transcribe_stream`] over PCM already in memory (tests, short files).
pub fn transcribe_pcm<E: ChunkTranscriber + Send + Sync + 'static>(
    engine: Arc<E>,
    pcm: &[i16],
    cfg: &SessionConfig,
    params: MeetingParams,
) -> Result<Transcript, MeetingError> {
    let mut t = MeetingTranscriber::new(engine, cfg, params);
    transcribe_stream(
        &mut t,
        pcm.chunks(SAMPLE_RATE),
        Some(pcm.len()),
        |_| {},
        |_| {},
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const S: usize = SAMPLE_RATE;

    /// Voiced "speech": a 150 Hz tone with a 4 Hz syllable envelope.
    fn voiced(ms: usize) -> Vec<i16> {
        (0..ms * S / 1000)
            .map(|i| {
                let t = i as f32 / S as f32;
                let env = 0.6 + 0.4 * (2.0 * std::f32::consts::PI * 4.0 * t).sin();
                (8000.0 * env * (2.0 * std::f32::consts::PI * 150.0 * t).sin()) as i16
            })
            .collect()
    }

    /// Low room noise (deterministic).
    fn quiet(ms: usize) -> Vec<i16> {
        let mut x: u32 = 12345;
        (0..ms * S / 1000)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                ((x >> 16) % 61) as i16 - 30
            })
            .collect()
    }

    /// `(gap_ms, speech_ms)` pairs → speech spans in ms + the recording.
    fn recording(bursts: &[(usize, usize)]) -> (Vec<(u64, u64)>, Vec<i16>) {
        let mut pcm = Vec::new();
        let mut spans = Vec::new();
        for &(gap, len) in bursts {
            pcm.extend(quiet(gap));
            let a = (pcm.len() * 1000 / S) as u64;
            pcm.extend(voiced(len));
            spans.push((a, (pcm.len() * 1000 / S) as u64));
        }
        pcm.extend(quiet(1500));
        (spans, pcm)
    }

    #[derive(Default)]
    struct Mock {
        /// (chunk samples, languages) per call.
        calls: Mutex<Vec<(usize, Vec<String>)>>,
        /// Calls (1-based) that fail.
        fail: Vec<usize>,
        /// Calls (1-based) that give no text.
        blank: Vec<usize>,
        aborts: Mutex<usize>,
    }

    impl ChunkTranscriber for Mock {
        fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> CommitResult {
            let mut calls = self.calls.lock().unwrap();
            calls.push((pcm.len(), cfg.languages.clone()));
            let n = calls.len();
            let mut r = error_result("server down".into());
            if !self.fail.contains(&n) {
                r.status = CommitStatus::RawTranscript;
                r.error = None;
                r.final_text = format!("chunk {n}");
                r.language = cfg.languages.first().cloned();
            }
            if self.blank.contains(&n) {
                r.status = CommitStatus::Empty;
                r.final_text.clear();
            }
            r
        }
        fn abort(&self) {
            *self.aborts.lock().unwrap() += 1;
        }
    }

    fn run_with(
        m: Arc<Mock>,
        pcm: &[i16],
        block: usize,
        cfg: &SessionConfig,
    ) -> Result<Transcript, MeetingError> {
        let mut t = MeetingTranscriber::new(m, cfg, MeetingParams::default());
        transcribe_stream(&mut t, pcm.chunks(block), Some(pcm.len()), |_| {}, |_| {})
    }

    fn run(pcm: &[i16], block: usize) -> (Arc<Mock>, Transcript) {
        let m = Arc::new(Mock::default());
        let t = run_with(m.clone(), pcm, block, &SessionConfig::default()).unwrap();
        (m, t)
    }

    #[test]
    fn segments_line_up_with_the_speech() {
        // 10-14 s utterances, 1.5-3 s apart: one chunk each (min 8 s).
        let (spans, pcm) = recording(&[
            (2000, 12_000),
            (1500, 10_000),
            (3000, 14_000),
            (2000, 11_000),
        ]);
        let (m, tr) = run(&pcm, 640);
        assert_eq!(tr.segments.len(), spans.len(), "{tr:?}");
        for (s, &(a, b)) in tr.segments.iter().zip(&spans) {
            assert!(s.start_ms.abs_diff(a) <= 60, "start {} vs {a}", s.start_ms);
            assert!(s.end_ms.abs_diff(b) <= 60, "end {} vs {b}", s.end_ms);
        }
        assert_eq!(tr.segments[2].text, "chunk 3");
        assert_eq!(m.calls.lock().unwrap().len(), 4);
        assert_eq!(tr.duration_ms, (pcm.len() * 1000 / S) as u64);
        assert!(tr.to_text().starts_with("[00:00:02.0"), "{}", tr.to_text());
    }

    #[test]
    fn short_utterances_merge_up_to_the_minimum() {
        let (spans, pcm) = recording(&[(1000, 3000), (1000, 3000), (1000, 3000), (1000, 3000)]);
        let (_, tr) = run(&pcm, 4000);
        assert_eq!(tr.segments.len(), 2, "{tr:?}");
        assert!(tr.segments[0].start_ms.abs_diff(spans[0].0) <= 60);
        assert!(tr.segments[1].start_ms.abs_diff(spans[2].0) <= 60);
        assert!(tr.segments[1].end_ms.abs_diff(spans[3].1) <= 60);
    }

    /// D219: silence, two 60 ms scraps of a quiet first word, a pause, then
    /// the rest of the sentence. A cut at that pause would leave a piece the
    /// engine refuses as key taps.
    #[test]
    fn a_scrap_too_short_to_transcribe_goes_with_the_speech_after_it() {
        let (spans, pcm) = recording(&[(20_000, 60), (100, 60), (1500, 12_000)]);
        let (m, tr) = run(&pcm, 640);
        assert_eq!(tr.segments.len(), 1, "{tr:?}");
        // Sent from a second before the scrap to the pause after the rest.
        let sent = m.calls.lock().unwrap()[0].0;
        assert!((13_720 * S / 1000..=16 * S).contains(&sent), "{sent}");
        // It can be a key tap too: it does not move the start.
        let s = &tr.segments[0];
        assert!(s.start_ms.abs_diff(spans[2].0) <= 60, "{s:?}");
        assert!(s.end_ms.abs_diff(spans[2].1) <= 60, "{s:?}");
        assert_eq!(tr, run(&pcm, 160_000).1);
    }

    #[test]
    fn a_tap_long_before_speech_does_not_go_with_it() {
        for (gap, silence) in [(20_000, 10_000), (12_000, 6_000)] {
            let (spans, pcm) = recording(&[(gap, 60), (silence, 8_000)]);
            let (m, tr) = run(&pcm, 640);
            assert_eq!(tr.segments.len(), 1, "{tr:?}");
            let start = tr.segments[0].start_ms;
            assert!(start.abs_diff(spans[1].0) <= 60, "{start} vs {spans:?}");
            let sent = m.calls.lock().unwrap()[0].0;
            assert!(sent <= (silence + 8_500) * S / 1000, "{sent}");
        }
    }

    /// Typing up to the first word: neither the start time nor the cuts move.
    #[test]
    fn typing_before_speech_does_not_move_its_start_or_split_it() {
        let mut bursts = vec![(1000, 60)];
        bursts.extend([(270, 60)].repeat(60));
        bursts.extend([(500, 5_000), (400, 5_000), (5000, 9_000)]);
        let (spans, pcm) = recording(&bursts);
        let (_, tr) = run(&pcm, 640);
        assert_eq!(tr.segments.len(), 2, "{tr:?}");
        for (s, k) in tr.segments.iter().zip([61, 63]) {
            assert!(s.start_ms.abs_diff(spans[k].0) <= 60, "{s:?} vs {spans:?}");
        }
    }

    #[test]
    fn a_quiet_start_at_the_end_of_a_full_buffer_is_kept() {
        let (spans, pcm) = recording(&[(28_500, 60), (140, 60), (540, 60), (640, 10_000)]);
        let (m, tr) = run(&pcm, 640);
        assert_eq!(tr.segments.len(), 1, "{tr:?}");
        let start = tr.segments[0].start_ms;
        assert!(start.abs_diff(spans[3].0) <= 60, "{start} vs {spans:?}");
        assert!(m.calls.lock().unwrap()[0].0 >= 11_500 * S / 1000);
    }

    #[test]
    fn a_forced_cut_never_leaves_only_a_scrap() {
        // The longest pause of the first 30 s comes right after a scrap.
        let (spans, pcm) = recording(&[(1000, 60), (2000, 14_000), (150, 30_000)]);
        let (m, tr) = run(&pcm, 640);
        let first = &tr.segments[0];
        assert!(first.start_ms.abs_diff(spans[1].0) <= 60, "{first:?}");
        let sent = m.calls.lock().unwrap()[0].0;
        assert!(sent.abs_diff(17_135 * S / 1000) <= 2 * FRAME, "{sent}");
    }

    /// The pieces of `pcm` with the caller's `cuts` (ms), as `(from, to)` ms.
    fn pieces(pcm: &[i16], cuts: &[u64], block: usize) -> Vec<(u64, u64)> {
        let m = Arc::new(Mock::default());
        let cfg = SessionConfig::default();
        let mut t = MeetingTranscriber::new(m.clone(), &cfg, MeetingParams::default());
        t.cut_at(cuts.iter().map(|ms| *ms as usize * S / 1000).collect());
        let tr = transcribe_stream(&mut t, pcm.chunks(block), None, |_| {}, |_| {}).unwrap();
        let calls = m.calls.lock().unwrap();
        assert_eq!(calls.len(), tr.segments.len());
        let sent = tr.segments.iter().zip(calls.iter());
        sent.map(|(s, c)| (s.from_ms, s.from_ms + (c.0 * 1000 / S) as u64))
            .collect()
    }

    #[test]
    fn the_callers_cuts_are_made_wherever_the_pauses_are() {
        // 12 s, a pause, 12 s, cut in the middle of each.
        let (spans, pcm) = recording(&[(1000, 12_000), (1500, 12_000)]);
        let (a, b) = (spans[0].0 + 3_010, spans[1].0 + 5_000);
        let end = (pcm.len() * 1000 / S) as u64;
        let got = pieces(&pcm, &[a, b], 640);
        assert_eq!(got, [(0, a), (a, b), (b, end)]);
        assert_eq!(got, pieces(&pcm, &[a, b], 160_000), "push sizes");
        // None in the silence before the speech or inside its first 60 ms.
        let starts = |cuts: &[u64]| -> Vec<u64> {
            let all = pieces(&pcm, cuts, 640);
            all.into_iter().map(|p| p.0).collect()
        };
        let odd = starts(&[500, spans[0].0 + 60]);
        assert_eq!(odd, starts(&[]), "no scrap alone");
    }

    /// D223: a pause's 8 s count from the change of speaker, not from the
    /// pause cut before it.
    #[test]
    fn a_pause_right_after_a_change_of_speaker_is_not_cut() {
        // Another speaks for 1 s at 15 s; then one goes on for a minute.
        let (spans, pcm) = recording(&[(500, 14_500), (0, 1_000), (900, 9_000), (900, 50_000)]);
        let change = spans[1].0;
        let got = pieces(&pcm, &[change], 640);
        assert_eq!(got[0], (0, change));
        assert!(got.iter().all(|p| p.1 - p.0 >= 8_000), "{got:?}");
    }

    #[test]
    fn one_speakers_sentences_are_joined_up_to_the_soft_max() {
        // Two people, 9 s sentences 1 s apart: 5 of the first, 2 of the other.
        let (spans, pcm) = recording(&[(1000, 9_000)].repeat(7));
        let middle = |k: usize| spans[k].1 + 400;
        let change = spans[4].1 + 300;
        let end = (pcm.len() * 1000 / S) as u64;
        let got = pieces(&pcm, &[change], 640);
        let near = |a: u64, b: u64| a.abs_diff(b) <= 60;
        // 2 sentences are 20 s, a third would pass 25 s. The last one stays
        // with its two: the change of speaker comes within the 30 s.
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(near(got[0].1, middle(1)), "{got:?} {spans:?}");
        assert_eq!((got[1].1, got[2]), (change, (change, end)));
        assert_eq!(got, pieces(&pcm, &[change], 160_000), "push sizes");
    }

    #[test]
    fn a_long_pause_ends_a_speakers_piece() {
        // The user may have spoken in the 5 s.
        let (spans, pcm) = recording(&[(500, 9_000), (5000, 9_000), (500, 9_000)]);
        let got = pieces(&pcm, &[spans[1].1 + 250], 640);
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(got[0].1.abs_diff(spans[0].1 + 400) <= 60, "{got:?}");
        // Short sentences too: an answer goes in between.
        let (spans, pcm) = recording(&[(500, 3_500), (4000, 3_500), (500, 9_000)]);
        let got = pieces(&pcm, &[spans[1].1 + 250], 640);
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(got[0].1.abs_diff(spans[0].1 + 400) <= 60, "{got:?}");
        // Not when only a word is left before the change of speaker.
        let (spans, pcm) = recording(&[(500, 9_000), (3000, 500), (500, 9_000)]);
        let change = spans[1].1 + 250;
        assert_eq!(pieces(&pcm, &[change], 640)[0], (0, change));
    }

    #[test]
    fn a_long_turn_is_capped_at_max_ms_and_nothing_is_lost() {
        let mut pcm = quiet(500);
        pcm.extend(voiced(100_000));
        pcm.extend(quiet(1000));
        let changes = [40_000, 41_500, 75_000];
        let got = pieces(&pcm, &changes, S);
        assert!(got.iter().all(|p| p.1 - p.0 <= 30_000), "{got:?}");
        for c in changes {
            assert!(got.iter().any(|p| p.0 == c), "{c}: {got:?}");
        }
        assert!(
            got.windows(2).all(|w| w[0].1.abs_diff(w[1].0) <= 1),
            "{got:?}"
        );
        // The silence at the end holds nothing to lose.
        assert!(got[0].0 == 0 && got.last().unwrap().1 >= 100_500, "{got:?}");
    }

    #[test]
    fn typing_through_a_silent_meeting_is_not_transcribed() {
        let mut bursts = vec![(1000, 40)];
        bursts.extend([(300, 60), (300, 60), (1200, 60)].repeat(40));
        let (_, pcm) = recording(&bursts);
        let (m, _) = run(&pcm, S);
        assert_eq!(m.calls.lock().unwrap().len(), 0);
    }

    #[test]
    fn a_pause_that_goes_on_after_finish_is_no_new_piece() {
        // The pause's cut falls before the end `finish` already sent.
        let (m, mut t) = (Arc::new(Mock::default()), Vec::new());
        let mut job = MeetingTranscriber::new(
            m.clone(),
            &SessionConfig::default(),
            MeetingParams::default(),
        );
        t.extend(job.push(&[voiced(10_000), quiet(500)].concat()).unwrap());
        t.extend(job.finish().unwrap());
        t.extend(job.push(&quiet(1_000)).unwrap());
        t.extend(job.finish().unwrap());
        assert_eq!((t.len(), m.calls.lock().unwrap().len()), (1, 1));
    }

    #[test]
    fn cuts_do_not_depend_on_push_sizes() {
        let (_, pcm) = recording(&[(2000, 12_000), (900, 9_000), (3000, 40_000), (2000, 6_000)]);
        let a = run(&pcm, 640).1;
        assert_eq!(a, run(&pcm, 160_000).1);
        assert_eq!(a, run(&pcm, 7).1);
    }

    #[test]
    fn nonstop_speech_is_capped_at_max_ms() {
        let mut pcm = quiet(500);
        pcm.extend(voiced(100_000));
        pcm.extend(quiet(1000));
        let m = Arc::new(Mock::default());
        let mut t = MeetingTranscriber::new(
            m.clone(),
            &SessionConfig::default(),
            MeetingParams::default(),
        );
        let mut peak = 0;
        for b in pcm.chunks(S / 2) {
            t.push(b).unwrap();
            peak = peak.max(t.buffered_samples());
        }
        t.finish().unwrap();
        let calls = m.calls.lock().unwrap();
        assert!(calls.len() >= 4, "{}", calls.len());
        assert!(calls.iter().all(|c| c.0 <= 30 * S), "{calls:?}");
        assert!(peak <= 30 * S, "peak {peak}");
        // No speech is lost or sent twice.
        let sent: usize = calls.iter().map(|c| c.0).sum();
        assert!(sent >= 100 * S && sent <= pcm.len(), "{sent}");
    }

    #[test]
    fn silence_is_dropped_untranscribed_and_memory_stays_bounded() {
        // 10 min of room noise between two utterances.
        let (spans, pcm) = recording(&[(1000, 10_000), (600_000, 10_000)]);
        let m = Arc::new(Mock::default());
        let mut t = MeetingTranscriber::new(
            m.clone(),
            &SessionConfig::default(),
            MeetingParams::default(),
        );
        t.set_total_samples(pcm.len());
        let mut peak = 0;
        let mut segs = Vec::new();
        for b in pcm.chunks(S) {
            segs.extend(t.push(b).unwrap());
            peak = peak.max(t.buffered_samples());
        }
        segs.extend(t.finish().unwrap());
        assert_eq!(segs.len(), 2, "{segs:?}");
        assert!(segs[1].start_ms.abs_diff(spans[1].0) <= 60);
        assert_eq!(m.calls.lock().unwrap().len(), 2);
        assert!(peak <= 31 * S, "peak {peak}");
        assert_eq!(t.progress().percent(), Some(100.0));
    }

    #[test]
    fn progress_rises_to_100_percent() {
        let (_, pcm) = recording(&[(1000, 12_000), (1000, 12_000), (1000, 12_000)]);
        let m = Arc::new(Mock::default());
        let mut t = MeetingTranscriber::new(m, &SessionConfig::default(), MeetingParams::default());
        let mut seen = Vec::new();
        transcribe_stream(
            &mut t,
            pcm.chunks(S),
            Some(pcm.len()),
            |_| {},
            |p| seen.push(p.percent().unwrap()),
        )
        .unwrap();
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
        assert!(seen[0] < 50.0);
        assert_eq!(*seen.last().unwrap(), 100.0);
        assert_eq!(Progress::default().percent(), None);
    }

    #[test]
    fn cancel_stops_the_job_and_aborts_the_chunk_in_flight() {
        let (_, pcm) = recording(&[(1000, 12_000), (1000, 12_000), (1000, 12_000)]);
        let m = Arc::new(Mock::default());
        let mut t = MeetingTranscriber::new(
            m.clone(),
            &SessionConfig::default(),
            MeetingParams::default(),
        );
        let h = t.cancel_handle();
        let mut segs = 0;
        let r = transcribe_stream(
            &mut t,
            pcm.chunks(S),
            None,
            |_| {
                segs += 1;
                h.cancel();
            },
            |_| {},
        );
        assert_eq!(r, Err(MeetingError::Cancelled));
        assert_eq!(segs, 1);
        assert_eq!(m.calls.lock().unwrap().len(), 1);
        assert_eq!(*m.aborts.lock().unwrap(), 1);
        assert!(t.cancel_handle().is_cancelled());
    }

    #[test]
    fn a_failed_chunk_is_kept_and_the_job_goes_on() {
        let (_, pcm) = recording(&[(1000, 12_000), (1000, 12_000), (1000, 12_000)]);
        let m = Arc::new(Mock {
            fail: vec![2],
            ..Default::default()
        });
        let tr = run_with(m, &pcm, S, &SessionConfig::default()).unwrap();
        assert_eq!(tr.segments.len(), 3);
        assert_eq!(tr.segments[1].error.as_deref(), Some("server down"));
        assert_eq!(tr.segments[1].text, "");
        assert_eq!(tr.segments[2].text, "chunk 3");
        assert!(tr.to_text().contains("[error: server down]"));
    }

    /// D247.
    #[test]
    fn a_chunk_without_text_is_handed_on_only_when_asked_for() {
        let (_, pcm) = recording(&[(1000, 12_000), (1000, 12_000), (1000, 12_000)]);
        let texts = |keep: bool| {
            let m = Arc::new(Mock {
                blank: vec![2],
                ..Default::default()
            });
            let (cfg, params) = Default::default();
            let mut t = MeetingTranscriber::new(m, &cfg, params);
            if keep {
                t.keep_empty();
            }
            let tr = transcribe_stream(&mut t, pcm.chunks(S), None, |_| {}, |_| {}).unwrap();
            assert!(tr.segments.iter().all(|s| s.error.is_none()));
            tr.segments.into_iter().map(|s| s.text).collect::<Vec<_>>()
        };
        assert_eq!(texts(false), ["chunk 1", "chunk 3"]);
        assert_eq!(texts(true), ["chunk 1", "", "chunk 3"]);
    }

    #[test]
    fn three_failed_chunks_in_a_row_end_the_job() {
        let (_, pcm) = recording(&[(1000, 12_000); 5]);
        let m = Arc::new(Mock {
            fail: vec![2, 3, 4],
            ..Default::default()
        });
        let r = run_with(m.clone(), &pcm, S, &SessionConfig::default());
        assert_eq!(r, Err(MeetingError::Failed("server down".into())));
        assert_eq!(m.calls.lock().unwrap().len(), 4);
    }

    #[test]
    fn chunks_use_the_dictation_language_and_open_session_limits() {
        let (_, pcm) = recording(&[(1000, 12_000), (1000, 12_000)]);
        let m = Arc::new(Mock::default());
        let cfg = SessionConfig {
            languages: vec!["he".into()],
            max_samples: 5 * 60 * S,
            endpoint_silence_ms: Some(2000),
            segment_pause_ms: Some(800),
            ..Default::default()
        };
        let tr = run_with(m.clone(), &pcm, S, &cfg).unwrap();
        assert!(m.calls.lock().unwrap().iter().all(|c| c.1 == ["he"]));
        assert_eq!(tr.segments[0].language.as_deref(), Some("he"));
        let c = chunk_session(&cfg, &MeetingParams::default());
        assert_eq!(c.languages, ["he"]);
        assert_eq!(c.endpoint_silence_ms, None);
        assert_eq!(c.segment_pause_ms, None);
        assert!(!c.press_enter_enabled);
        assert!(c.ring_capacity_samples > 30 * S);
        assert_eq!(c.max_samples, 5 * 60 * S);
    }

    #[test]
    fn a_silent_recording_has_no_segments() {
        let pcm = quiet(90_000);
        let (m, tr) = run(&pcm, S);
        assert!(tr.segments.is_empty());
        assert!(m.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn clock_formats_hours() {
        assert_eq!(clock(3_723_004), "01:02:03.004");
    }
}
