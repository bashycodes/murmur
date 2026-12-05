//! Streaming-transducer backend (`AsrBackend::SherpaOnline`, feature
//! `parakeet`, crate `murmur-asr-sherpa`): icefall zipformer2 models such as
//! `ivrit-ai/zipformer2-66m-streaming-he`, the default Hebrew model
//! (docs/proposals/hebrew-stt.md decisions 2-3).
//!
//! The whole buffer is fed at commit (plus tail silence) and decoded, RTF ≈
//! 0.05. A streaming encoder has no long-clip problem, so Parakeet's
//! ≤ 20 s piece decoding is not needed. A NeMo model (Nemotron, D140) runs
//! at RTF ≈ 0.3, so it is fed while the user speaks instead (D141,
//! [`AsrEngine::live_stream`]). Dictionary words reach sherpa as
//! hotwords exactly as for Parakeet; on this engine they only re-rank what
//! the model already heard (docs/findings/2026-10-30-hebrew-model-pins.md).

use std::sync::atomic::{AtomicU64, Ordering};

use murmur_asr_sherpa::{Hotword, OnlineConfig, OnlineEngine, OnlineLive, Search};

use crate::asr::{AbortFlag, AsrEngine, AsrError, AsrOutput, AsrRequest, LiveStream};
use crate::parakeet::implausibly_short;

pub struct SherpaOnlineAsr {
    engine: OnlineEngine,
    /// The language the model is configured for (the `languages` map key),
    /// `None` for the default model.
    language: Option<String>,
    /// Beam results re-decoded greedy (tests, logs).
    greedy_retries: AtomicU64,
    /// Hotword score of the screen's name candidates
    /// ([`crate::asr::SCREEN_HOTWORDS_SCORE`] unless overridden).
    screen_score: f32,
}

impl SherpaOnlineAsr {
    /// Load the model directory (`encoder*`, `decoder*`, `joiner*`,
    /// `tokens.txt`). `language`: what the model writes, when known.
    pub fn load(dir: &str, threads: usize, language: Option<&str>) -> Result<Self, AsrError> {
        let engine = OnlineEngine::load(&OnlineConfig::new(dir, threads, language))
            .map_err(|e| AsrError::Load(e.to_string()))?;
        Ok(Self {
            engine,
            language: language.map(str::to_string),
            greedy_retries: AtomicU64::new(0),
            screen_score: crate::asr::screen_hotwords_score(),
        })
    }

    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    /// How long each step of the load took (sherpa sessions etc.).
    pub fn load_phases(&self) -> &[murmur_asr_sherpa::LoadPhase] {
        self.engine.load_phases()
    }

    pub fn greedy_retries(&self) -> u64 {
        self.greedy_retries.load(Ordering::Relaxed)
    }

    /// The configured language (D33); as the default model, the session's
    /// forced language, else unknown.
    fn output_language(&self, req: &AsrRequest) -> Option<String> {
        self.language.clone().or_else(|| {
            req.language
                .as_deref()
                .and_then(crate::config::primary_language)
        })
    }

    fn decode(&self, pcm: &[f32], hotwords: &[Hotword], s: Search) -> Result<String, AsrError> {
        self.engine
            .transcribe_with(pcm, hotwords, s)
            .map_err(|e| AsrError::Transcribe(e.to_string()))
    }
}

impl AsrEngine for SherpaOnlineAsr {
    fn transcribe(&self, pcm: &[f32], req: &AsrRequest) -> Result<AsrOutput, AsrError> {
        // sherpa-onnx decodes cannot be interrupted; honour an abort raised
        // before the decode starts.
        if req.abort.is_set() {
            return Err(AsrError::Transcribe("aborted".into()));
        }
        let hotwords = crate::asr::sherpa_hotwords_scored(req, self.screen_score);
        let search = self.engine.default_search(&hotwords);
        let mut text = self.decode(pcm, &hotwords, search)?;
        // Same guard as Parakeet: a beam result that is empty or
        // implausibly short on speech is re-decoded greedy, longer wins.
        if search == Search::Beam && self.engine.has_greedy() && implausibly_short(&text, pcm) {
            self.greedy_retries.fetch_add(1, Ordering::Relaxed);
            let g = self.decode(pcm, &hotwords, Search::Greedy)?;
            if g.split_whitespace().count() > text.split_whitespace().count() {
                text = g;
            }
        }
        #[allow(clippy::needless_update)]
        Ok(AsrOutput {
            text,
            language: self.output_language(req),
            ..Default::default()
        })
    }

    /// A NeMo model is fed live (D141), so it takes no D22 pieces: with
    /// 4 s pieces its piece and bridge decodes fell behind speech (D140).
    fn segmentable(&self) -> bool {
        !self.engine.is_nemo()
    }

    /// D141: a NeMo model (greedy only, no hotwords) decodes while the user
    /// speaks; release then decodes only the last chunk and the tail. The
    /// zipformer (RTF ≈ 0.05) keeps whole-buffer decodes with hotwords.
    fn live_stream(&self, req: &AsrRequest) -> Option<Box<dyn LiveStream>> {
        if !self.engine.is_nemo() {
            return None;
        }
        Some(Box::new(Live {
            stream: self.engine.live(&[] as &[Hotword], Search::Greedy),
            language: self.output_language(req),
        }))
    }

    fn hotwords_used(&self, req: &AsrRequest) -> usize {
        crate::asr::sherpa_hotwords_used(self.engine.supports_hotwords(), req)
    }
}

/// [`SherpaOnlineAsr::live_stream`]'s stream.
struct Live {
    stream: OnlineLive,
    language: Option<String>,
}

impl LiveStream for Live {
    fn accept(&mut self, pcm: &[f32]) {
        self.stream.accept(pcm);
    }
    fn decode_ready(&mut self, abort: &AbortFlag) {
        self.stream.decode_ready(|| abort.is_set());
    }
    fn text(&self) -> String {
        self.stream.text()
    }
    fn finish(self: Box<Self>, abort: &AbortFlag) -> Result<AsrOutput, AsrError> {
        let text = self
            .stream
            .finish(|| abort.is_set())
            .map_err(|e| AsrError::Transcribe(e.to_string()))?;
        Ok(AsrOutput {
            text,
            language: self.language,
            ..Default::default()
        })
    }
}
