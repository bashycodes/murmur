//! Streaming (online) transducer through sherpa-onnx's `OnlineRecognizer`,
//! for icefall zipformer2 models such as `ivrit-ai/zipformer2-66m-streaming-he`
//! (docs/proposals/hebrew-stt.md decision 3), and NeMo cache-aware streaming
//! transducers such as Nemotron-speech-streaming-en-0.6b (greedy only, D140).
//!
//! [`OnlineEngine::transcribe`] decodes a whole utterance: the buffer is fed
//! in one go, followed by [`DEFAULT_TAIL_PADDING_S`] of silence (the streaming
//! encoder holds back its right context until it sees more frames) and
//! `input_finished()`, then decoded while ready. Measured RTF ≈ 0.05 on the
//! i7-6700 (docs/findings/2026-10-28-hebrew-stt-models.md).
//! [`OnlineEngine::live`] opens the same stream for audio fed while the user
//! speaks (D141): release then only decodes the tail.
//!
//! The model type comes from the encoder's ONNX metadata
//! ([`crate::onnx_model_type`]) and is passed to sherpa: left empty, sherpa
//! creates a whole extra encoder session just to read that metadata, which
//! was half of the zipformer-he load (2026-11-05,
//! docs/findings/2026-11-05-phone-model-load-time.md).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sherpa_onnx::{
    OnlineRecognizer, OnlineRecognizerConfig, OnlineStream, OnlineTransducerModelConfig,
};

use crate::{
    create_pair, hotwords_arg, is_silent, onnx_model_type, timed, vocab_path, AsHotword, Hotword,
    LoadPhase, MakeRecognizer, ModelFiles, Search, SherpaError, SherpaTranscriber, DEFAULT_BEAM,
    DEFAULT_HOTWORDS_SCORE, SAMPLE_RATE,
};

/// Silence appended after the utterance before `input_finished()`. The
/// model card's sherpa example and the 2026-10-28 probe use 0.8-1.5 s; the
/// last word is lost without it. 1.5 s costs ≈ 75 ms at RTF 0.05.
pub const DEFAULT_TAIL_PADDING_S: f32 = 1.5;

/// The tail cap for a NeMo model ([`is_nemo_type`]): at its RTF ≈ 0.3 the
/// default tail alone cost ≈ 0.2 s after release, and 0.6 s (about one
/// 560 ms chunk) gave the same words on D141's clips
/// (docs/findings/2026-12-05-nemotron-live-stream.md).
pub const NEMO_TAIL_PADDING_S: f32 = 0.6;

/// Online transducer types sherpa-onnx 1.13 takes as `model_type` (the
/// encoder metadata's own values). Anything else is left to sherpa's
/// detection, as before.
const KNOWN_MODEL_TYPES: [&str; 4] = ["conformer", "lstm", "zipformer", "zipformer2"];

/// A NeMo transducer, from the encoder's `model_type` metadata: NeMo exports
/// write their model class, which is always `EncDec…` (Nemotron streaming:
/// `EncDecHybridRNNTCTCBPEModel`). sherpa 1.13.8 runs a NeMo online
/// transducer with greedy search only; any other decoding method makes it
/// call exit(-1), killing the app. So any `EncDec` class counts, in any case
/// (fail closed). Absent or unreadable metadata keeps the icefall behaviour
/// (beam + hotwords), as before D140.
pub fn is_nemo_type(model_type: Option<&str>) -> bool {
    model_type.is_some_and(|t| t.trim().to_ascii_lowercase().starts_with("encdec"))
}

/// Whether [`OnlineEngine::load`] builds the beam (hotword) recognizer.
fn beam_wanted(hotwords: bool, model_type: Option<&str>) -> bool {
    hotwords && !is_nemo_type(model_type)
}

#[derive(Debug, Clone)]
pub struct OnlineConfig {
    /// Directory with `encoder*.onnx`, `decoder*.onnx`, `joiner*.onnx` and
    /// `tokens.txt` (int8 preferred), as in [`ModelFiles::find`].
    pub model_dir: PathBuf,
    pub threads: usize,
    /// Language the model writes (BCP-47 base code, e.g. `he`), reported by
    /// [`SherpaTranscriber::language`]. `None` = unknown.
    pub language: Option<String>,
    /// Modified beam search with per-decode hotwords; `false` = greedy only.
    /// sherpa's online beam search adds the hotword bonus after picking the
    /// top `max_active_paths` candidates, so hotwords only re-rank what the
    /// model already considers (fixes spellings and word joins, never
    /// inserts): docs/findings/2026-10-30-hebrew-model-pins.md.
    pub hotwords: bool,
    pub hotwords_score: f32,
    pub max_active_paths: usize,
    /// With `hotwords`, also load a greedy recognizer for decodes without
    /// hotwords (greedy is faster; the zipformer is 72 MB, so the second
    /// set of sessions is cheap in RAM, and [`OnlineConfig::parallel_sessions`]
    /// keeps it off the load time).
    pub greedy_fallback: bool,
    /// Seconds of silence fed after the audio (see [`DEFAULT_TAIL_PADDING_S`];
    /// at most [`NEMO_TAIL_PADDING_S`] for a NeMo model).
    pub tail_padding_s: f32,
    /// Where to write a derived `bpe.vocab` (see `ParakeetConfig`).
    pub scratch_dir: Option<PathBuf>,
    /// Create the beam and greedy recognizers at once (see
    /// `ParakeetConfig::parallel_sessions`). Default true.
    pub parallel_sessions: bool,
}

impl OnlineConfig {
    pub fn new(model_dir: impl Into<PathBuf>, threads: usize, language: Option<&str>) -> Self {
        Self {
            model_dir: model_dir.into(),
            threads,
            language: language.map(str::to_string),
            hotwords: true,
            hotwords_score: DEFAULT_HOTWORDS_SCORE,
            max_active_paths: DEFAULT_BEAM,
            greedy_fallback: true,
            tail_padding_s: DEFAULT_TAIL_PADDING_S,
            scratch_dir: None,
            parallel_sessions: true,
        }
    }
}

/// A recognizer, shared with the [`OnlineLive`] streams opened on it.
type Rec = Arc<Mutex<OnlineRecognizer>>;

pub struct OnlineEngine {
    beam: Option<Rec>,
    greedy: Option<Rec>,
    language: Option<String>,
    tail: Vec<f32>,
    phases: Vec<LoadPhase>,
    nemo: bool,
}

impl OnlineEngine {
    /// Create the onnxruntime sessions (≈ 1-5 s); call once and keep.
    pub fn load(cfg: &OnlineConfig) -> Result<Self, SherpaError> {
        let mut phases = Vec::new();
        let files = timed(&mut phases, "files", || ModelFiles::find(&cfg.model_dir))?;
        let raw_type = timed(&mut phases, "model_type", || {
            onnx_model_type(&files.encoder)
        });
        let nemo = is_nemo_type(raw_type.as_deref());
        let beam = beam_wanted(cfg.hotwords, raw_type.as_deref());
        let model_type = raw_type.filter(|t| KNOWN_MODEL_TYPES.contains(&t.as_str()));
        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        let dir = cfg.model_dir.display().to_string();
        let created = move |c: OnlineRecognizerConfig| {
            OnlineRecognizer::create(&c)
                .map(|r| Arc::new(Mutex::new(r)))
                .ok_or_else(|| {
                    SherpaError::Load(format!(
                        "{dir}: sherpa-onnx could not create the online recognizer (see stderr)"
                    ))
                })
        };
        let mut c = OnlineRecognizerConfig::default();
        c.model_config.transducer = OnlineTransducerModelConfig {
            encoder: s(&files.encoder),
            decoder: s(&files.decoder),
            joiner: s(&files.joiner),
        };
        c.model_config.tokens = s(&files.tokens);
        c.model_config.model_type = model_type;
        c.model_config.num_threads = cfg.threads.max(1) as i32;
        c.model_config.provider = Some("cpu".into());
        // One utterance per stream: no endpointing inside it.
        c.enable_endpoint = false;
        c.decoding_method = Some("greedy_search".into());

        let mut temp_vocab = None;
        let mut beam_cfg = None;
        if beam {
            let vocab = timed(&mut phases, "vocab", || {
                vocab_path(&cfg.model_dir, cfg.scratch_dir.as_deref(), &files.tokens)
            });
            match vocab {
                Ok((path, is_temp)) => {
                    let mut b = c.clone();
                    b.decoding_method = Some("modified_beam_search".into());
                    b.max_active_paths = cfg.max_active_paths.max(1) as i32;
                    b.hotwords_score = cfg.hotwords_score;
                    b.model_config.modeling_unit = Some("bpe".into());
                    b.model_config.bpe_vocab = s(&path);
                    if is_temp {
                        temp_vocab = Some(path);
                    }
                    beam_cfg = Some(b);
                }
                Err(e) => eprintln!("murmur-asr-sherpa: online hotwords disabled: {e}"),
            }
        }
        let want_greedy = beam_cfg.is_none() || cfg.greedy_fallback;
        let created_b = created.clone();
        let made = create_pair(
            &mut phases,
            cfg.parallel_sessions,
            beam_cfg.map(|b| Box::new(move || created_b(b)) as MakeRecognizer<'_, _>),
            want_greedy.then(|| Box::new(move || created(c)) as MakeRecognizer<'_, _>),
        );
        if let Some(p) = temp_vocab {
            let _ = std::fs::remove_file(p);
        }
        let (beam, greedy) = made?;
        let tail_s = if nemo {
            cfg.tail_padding_s.min(NEMO_TAIL_PADDING_S)
        } else {
            cfg.tail_padding_s
        };
        let tail_len = (tail_s.max(0.0) * SAMPLE_RATE as f32) as usize;
        Ok(Self {
            beam,
            greedy,
            language: cfg.language.clone(),
            tail: vec![0.0; tail_len],
            phases,
            nemo,
        })
    }

    /// A NeMo export such as Nemotron streaming ([`is_nemo_type`]): greedy
    /// only, no hotwords; ≈ 7× slower than the zipformer.
    pub fn is_nemo(&self) -> bool {
        self.nemo
    }

    /// How long each step of [`OnlineEngine::load`] took.
    pub fn load_phases(&self) -> &[LoadPhase] {
        &self.phases
    }

    pub fn supports_hotwords(&self) -> bool {
        self.beam.is_some()
    }

    pub fn has_greedy(&self) -> bool {
        self.greedy.is_some()
    }

    /// Beam with hotwords (or when it is the only recognizer), else greedy.
    pub fn default_search<H: AsHotword>(&self, hotwords: &[H]) -> Search {
        if self.beam.is_some() && (self.greedy.is_none() || !hotwords_arg(hotwords).is_empty()) {
            Search::Beam
        } else {
            Search::Greedy
        }
    }

    pub fn transcribe<H: AsHotword>(
        &self,
        pcm: &[f32],
        hotwords: &[H],
    ) -> Result<String, SherpaError> {
        self.transcribe_with(pcm, hotwords, self.default_search(hotwords))
    }

    /// Feed the whole utterance + tail silence, finish the stream, decode
    /// while ready. Falls back to the loaded recognizer when the requested
    /// one is not; hotwords reach only beam search.
    pub fn transcribe_with<H: AsHotword>(
        &self,
        pcm: &[f32],
        hotwords: &[H],
        search: Search,
    ) -> Result<String, SherpaError> {
        if is_silent(pcm) {
            return Ok(String::new());
        }
        let live = self.live(hotwords, search);
        live.accept(pcm);
        live.finish(|| false)
    }

    /// A stream to feed while the user speaks (D141): [`OnlineLive::accept`]
    /// audio as it arrives, [`OnlineLive::decode_ready`] between pushes,
    /// [`OnlineLive::finish`] at the end. Recognizer choice as in
    /// [`OnlineEngine::transcribe_with`].
    pub fn live<H: AsHotword>(&self, hotwords: &[H], search: Search) -> OnlineLive {
        let (rec, is_beam) = match (search, &self.beam, &self.greedy) {
            (Search::Beam, Some(b), _) | (Search::Greedy, Some(b), None) => (b, true),
            (_, _, Some(g)) => (g, false),
            (_, None, None) => unreachable!("load creates at least one recognizer"),
        };
        let hw = if is_beam {
            hotwords_arg(hotwords)
        } else {
            String::new()
        };
        let stream = {
            let r = rec.lock().unwrap_or_else(|p| p.into_inner());
            if hw.is_empty() {
                r.create_stream()
            } else {
                r.create_stream_with_hotwords(&hw)
            }
        };
        OnlineLive {
            stream,
            rec: rec.clone(),
            tail: self.tail.clone(),
        }
    }
}

/// One utterance's stream on an [`OnlineEngine`] recognizer, fed as audio
/// arrives. The recognizer is locked per call only, so a whole-buffer
/// decode on the same engine never waits for the stream's lifetime.
pub struct OnlineLive {
    // Dropped before `rec`.
    stream: OnlineStream,
    rec: Rec,
    tail: Vec<f32>,
}

impl OnlineLive {
    /// Append 16 kHz mono audio.
    pub fn accept(&self, pcm: &[f32]) {
        if !pcm.is_empty() {
            self.stream.accept_waveform(SAMPLE_RATE, pcm);
        }
    }

    /// Decode every chunk that is ready, checking `stop` between chunks
    /// (one chunk is one sherpa call, ≈ 0.1-0.2 s for Nemotron).
    pub fn decode_ready(&self, stop: impl Fn() -> bool) {
        let rec = self.rec.lock().unwrap_or_else(|p| p.into_inner());
        while !stop() && rec.is_ready(&self.stream) {
            rec.decode(&self.stream);
        }
    }

    /// The hypothesis so far, whitespace-normalised.
    pub fn text(&self) -> String {
        let rec = self.rec.lock().unwrap_or_else(|p| p.into_inner());
        rec.get_result(&self.stream)
            .map(|r| r.text.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default()
    }

    /// End of input: tail silence, `input_finished()`, decode the rest.
    /// `stop` aborts between chunks with [`SherpaError::Transcribe`].
    pub fn finish(self, stop: impl Fn() -> bool) -> Result<String, SherpaError> {
        self.accept(&self.tail);
        self.stream.input_finished();
        self.decode_ready(&stop);
        if stop() {
            return Err(SherpaError::Transcribe("aborted".into()));
        }
        let rec = self.rec.lock().unwrap_or_else(|p| p.into_inner());
        let r = rec
            .get_result(&self.stream)
            .ok_or_else(|| SherpaError::Transcribe("sherpa-onnx returned no result".into()))?;
        Ok(r.text.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

impl SherpaTranscriber for OnlineEngine {
    fn supports_hotwords(&self) -> bool {
        OnlineEngine::supports_hotwords(self)
    }
    fn has_greedy(&self) -> bool {
        OnlineEngine::has_greedy(self)
    }
    fn default_search(&self, hotwords: &[Hotword]) -> Search {
        OnlineEngine::default_search(self, hotwords)
    }
    fn transcribe_with(
        &self,
        pcm: &[f32],
        hotwords: &[Hotword],
        search: Search,
    ) -> Result<String, SherpaError> {
        OnlineEngine::transcribe_with(self, pcm, hotwords, search)
    }
    fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults() {
        let c = OnlineConfig::new("/m", 2, Some("he"));
        assert_eq!(c.language.as_deref(), Some("he"));
        assert!(c.hotwords && c.greedy_fallback);
        assert_eq!(c.tail_padding_s, DEFAULT_TAIL_PADDING_S);
        assert_eq!(OnlineConfig::new("/m", 2, None).language, None);
    }

    /// D140, no model file needed: a NeMo encoder type never gets beam
    /// search (sherpa would exit) and is flagged for whole-buffer decoding;
    /// the zipformer keeps hotwords; unknown or unreadable types keep the
    /// behaviour from before D140 (beam + hotwords).
    #[test]
    fn decoding_plan_by_encoder_type() {
        for nemo in [
            "EncDecHybridRNNTCTCBPEModel",
            "EncDecRNNTBPEModel",
            "encdecrnntmodel",
            " EncDecCTCModelBPE",
        ] {
            assert!(is_nemo_type(Some(nemo)), "{nemo}");
            assert!(!beam_wanted(true, Some(nemo)), "{nemo}");
        }
        for other in [
            Some("zipformer2"),
            Some("zipformer"),
            Some("lstm"),
            Some("x"),
            Some(""),
            None,
        ] {
            assert!(!is_nemo_type(other), "{other:?}");
            assert!(beam_wanted(true, other), "{other:?}");
            assert!(!beam_wanted(false, other), "{other:?}");
        }
    }

    #[test]
    fn missing_dir_is_a_load_error() {
        let e = OnlineEngine::load(&OnlineConfig::new("/nonexistent/zipformer", 1, None));
        assert!(matches!(e, Err(SherpaError::Load(_))));
    }
}
