//! Read aloud (D137): `POST /v1/audio/speech` in OpenAI's shape (`input`,
//! `voice`, `speed`, `response_format: "wav"`; `model` is ignored), same
//! auth as the stream, answered with a 16-bit mono WAV. Murmur's own
//! addition: `language` (BCP-47); a language the voice model does not speak
//! is a 400, so the app reads that text with its own voice.
//!
//! The model sits behind [`Voice`], so Supertonic 3 can be swapped for
//! another engine without touching the route. Nothing is stored: the text
//! and the audio live only for the request, and the log has sizes and
//! timings only.

#[cfg(feature = "tts")]
mod ort;
// Without `tts` only its pure text and file parsing (tested) is built.
#[cfg_attr(not(feature = "tts"), allow(dead_code))]
pub mod supertonic;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, DefaultBodyLimit, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};
use serde::Deserialize;

use crate::AppState;

/// Longest `input`, in characters (OpenAI's limit).
pub const MAX_INPUT_CHARS: usize = 4096;

/// Syntheses at once: more get a 503, so Read aloud never fills the
/// blocking pool dictation uses (and the model reads one at a time anyway).
pub const MAX_SYNTHESES: usize = 2;

/// A synthesis still running after this is answered with a 503. The
/// blocking task cannot be cancelled: it finishes in the background and
/// keeps its slot until then.
pub const SYNTH_TIMEOUT: Duration = Duration::from_secs(120);

/// Synthesised audio.
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

/// A text-to-speech engine: the seam between the route and the model.
pub trait Voice: Send + Sync {
    /// Voice names, the default first.
    fn voices(&self) -> &[String];
    /// The base languages it reads (`en`, `de`).
    fn languages(&self) -> &[&'static str];
    /// Blocking. `voice` is one of [`Self::voices`]; `speed` 1.0 = normal.
    fn synthesize(&self, text: &str, voice: &str, lang: &str, speed: f32) -> Result<Audio, String>;
}

/// `[tts]` in the server config.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TtsConfig {
    /// The Supertonic 3 folder (`tools/fetch-models.sh --supertonic`).
    /// Unset = no Read aloud.
    pub path: Option<PathBuf>,
    /// CPU threads per synthesis (0 = 2, so dictation keeps the rest).
    pub threads: usize,
    /// Flow-matching steps (0 = 8, D148; sherpa-onnx's default is 5; each
    /// step adds ≈ 1/8 of the synthesis time).
    pub steps: u32,
    /// Tests: a fake voice (a tone as long as the text) instead of a model.
    #[serde(skip)]
    pub mock: bool,
}

/// Flow-matching steps when `[tts] steps` is unset (D148).
pub const DEFAULT_STEPS: u32 = 8;

/// Load the configured voice model (`None` = none configured).
pub fn load(cfg: &TtsConfig) -> Result<Option<Arc<dyn Voice>>, String> {
    if cfg.mock {
        return Ok(Some(Arc::new(Mock::default())));
    }
    let Some(path) = &cfg.path else {
        return Ok(None);
    };
    #[cfg(feature = "tts")]
    {
        let threads = if cfg.threads == 0 { 2 } else { cfg.threads };
        let steps = if cfg.steps == 0 {
            DEFAULT_STEPS
        } else {
            cfg.steps
        };
        let v = supertonic::Supertonic::load(path, threads, steps)
            .map_err(|e| format!("[tts] {}: {e}", path.display()))?;
        Ok(Some(Arc::new(v)))
    }
    #[cfg(not(feature = "tts"))]
    Err(format!(
        "[tts] path = {}: this build has no Read aloud (build with --features tts)",
        path.display()
    ))
}

/// A fake voice for tests: 16 kHz, 10 ms of tone per character.
struct Mock {
    voices: Vec<String>,
}

impl Default for Mock {
    fn default() -> Self {
        Self {
            voices: vec!["F1".into(), "M1".into()],
        }
    }
}

impl Voice for Mock {
    fn voices(&self) -> &[String] {
        &self.voices
    }
    fn languages(&self) -> &[&'static str] {
        &["en"]
    }
    fn synthesize(&self, text: &str, _: &str, _: &str, _: f32) -> Result<Audio, String> {
        if text.starts_with("[slow]") {
            std::thread::sleep(Duration::from_millis(500));
        }
        let n = text.chars().count() * 160;
        Ok(Audio {
            samples: (0..n).map(|i| (i as f32 * 0.1).sin() * 0.5).collect(),
            sample_rate: 16_000,
        })
    }
}

/// 16-bit PCM mono WAV.
pub fn wav(a: &Audio) -> Vec<u8> {
    let data = (a.samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes()); // PCM
    b.extend(1u16.to_le_bytes()); // mono
    b.extend(a.sample_rate.to_le_bytes());
    b.extend((a.sample_rate * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for s in &a.samples {
        b.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    b
}

#[derive(Debug, Deserialize)]
struct SpeechRequest {
    input: String,
    #[serde(default)]
    voice: Option<String>,
    #[serde(default)]
    speed: Option<f32>,
    #[serde(default)]
    response_format: Option<String>,
    #[serde(default)]
    language: Option<String>,
    // OpenAI's `model`, `instructions`, `stream_format`: accepted, unused.
}

/// OpenAI's error body.
fn error(status: StatusCode, code: &str, message: &str) -> Response {
    let body = serde_json::json!({
        "error": { "message": message, "type": "invalid_request_error", "code": code }
    });
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(murmur_protocol::PATH_SPEECH, post(handler))
        .layer(DefaultBodyLimit::max(64 * 1024))
}

async fn handler(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Err(d) = crate::authorize(&state, peer.ip(), &headers) {
        return d.into_response();
    }
    let Some(voice) = state.tts.clone() else {
        return error(
            StatusCode::NOT_FOUND,
            "no_voice_model",
            "this server has no Read aloud voice",
        );
    };
    let req: SpeechRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return error(StatusCode::BAD_REQUEST, "bad_json", &e.to_string()),
    };
    let text = req.input.trim().to_string();
    if text.is_empty() {
        return error(StatusCode::BAD_REQUEST, "empty_input", "input is empty");
    }
    if text.chars().count() > MAX_INPUT_CHARS {
        return error(
            StatusCode::BAD_REQUEST,
            "input_too_long",
            "input is over 4096 characters",
        );
    }
    if !matches!(req.response_format.as_deref(), None | Some("wav")) {
        return error(
            StatusCode::BAD_REQUEST,
            "unsupported_format",
            "response_format must be wav",
        );
    }
    let name = match req
        .voice
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        None => voice.voices()[0].clone(),
        Some(v) => match voice.voices().iter().find(|x| x.eq_ignore_ascii_case(v)) {
            Some(x) => x.clone(),
            None => return error(StatusCode::BAD_REQUEST, "unknown_voice", "no such voice"),
        },
    };
    let lang = req
        .language
        .as_deref()
        .and_then(|l| l.split(['-', '_']).next())
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| "en".into());
    if !voice.languages().contains(&lang.as_str()) {
        return error(
            StatusCode::BAD_REQUEST,
            "unsupported_language",
            "the voice does not speak this language",
        );
    }
    let speed = req
        .speed
        .filter(|s| s.is_finite())
        .unwrap_or(1.0)
        .clamp(0.5, 2.0);
    let Ok(slot) = state.tts_slots.clone().try_acquire_owned() else {
        let mut r = error(
            StatusCode::SERVICE_UNAVAILABLE,
            "busy",
            "the voice is busy, try again shortly",
        );
        r.headers_mut()
            .insert(header::RETRY_AFTER, header::HeaderValue::from_static("2"));
        return r;
    };
    let chars = text.chars().count();
    let t0 = Instant::now();
    let job = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        voice.synthesize(&text, &name, &lang, speed)
    });
    let Ok(r) = tokio::time::timeout(SYNTH_TIMEOUT, job).await else {
        tracing::warn!(%peer, chars, "read aloud timed out");
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "synthesis_timeout",
            "the voice took too long",
        );
    };
    match r {
        Ok(Ok(a)) => {
            let secs = a.samples.len() as f32 / a.sample_rate.max(1) as f32;
            tracing::info!(%peer, chars, audio_s = secs, ms = t0.elapsed().as_millis() as u64, "read aloud");
            ([(header::CONTENT_TYPE, "audio/wav")], wav(&a)).into_response()
        }
        Ok(Err(e)) => {
            tracing::warn!(%peer, chars, "read aloud failed: {e}");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "synthesis_failed",
                "the voice model failed",
            )
        }
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "synthesis_failed",
            "the voice model failed",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_says_16_bit_mono_at_the_rate() {
        let b = wav(&Audio {
            samples: vec![0.0, 1.0, -2.0],
            sample_rate: 44_100,
        });
        assert_eq!(&b[..4], b"RIFF");
        assert_eq!(&b[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), 44_100);
        assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 6);
        assert_eq!(&b[44..], &[0, 0, 0xff, 0x7f, 0x01, 0x80]);
    }
}
