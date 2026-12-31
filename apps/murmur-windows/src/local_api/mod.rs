//! Local API (D201, docs/local-api.md): other apps on this PC transcribe an
//! audio file through Murmur with an OpenAI-compatible endpoint on 127.0.0.1.
//!
//! * Off by default; Settings › Apps turns it on ([`ApiPrefs`]).
//! * Manual keys only (`mm_app_` + 32 random characters); `api_keys.json`
//!   keeps their SHA-256, never the key ([`KeyStore`]).
//! * Every request gets what the user's own dictation would ([`transcribe`]):
//!   their Speech to text engine, their cleanup level (Rules only = no AI
//!   call), the Other style group and the personal dictionary.
//! * Audio and text live only for the request: never History, never logs.
//!
//! The HTTP side ([`http`]) is the `local-api` feature (axum); this part is
//! pure and in every build.

pub mod dictate;
#[cfg(feature = "local-api")]
pub mod http;
#[cfg(windows)]
mod media;
#[cfg(windows)]
pub use media::available as media_available;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use murmur_core::meeting::{
    transcribe_stream, ChunkTranscriber, MeetingError, MeetingParams, MeetingTranscriber, Segment,
    Transcript,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::core_api::{CommitResult, CoreApi, DictEntry, FieldContext, SessionConfig};
use crate::meetings::YieldToDictation;
use crate::prefs::Prefs;

pub const DEFAULT_PORT: u16 = 47201;
/// OpenAI's upload limit.
pub const MAX_UPLOAD: usize = 25 * 1024 * 1024;
/// Requests a minute per key.
pub const RATE_PER_MIN: u32 = 60;
pub const KEY_PREFIX: &str = "mm_app_";
/// `api.json`'s `api`: bumped only for a breaking change.
pub const API_VERSION: u32 = 1;

/// Settings › Apps (prefs.json `local_api`). The keys are not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiPrefs {
    pub on: bool,
    pub port: u16,
}

impl Default for ApiPrefs {
    fn default() -> Self {
        ApiPrefs {
            on: false,
            port: DEFAULT_PORT,
        }
    }
}

/// Ports the page accepts (no privileged ports).
pub fn valid_port(p: u16) -> bool {
    p >= 1024
}

/// An OpenAI-shaped error: `{"error":{"message","type","code"}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        ApiError {
            status,
            code,
            message: message.into(),
        }
    }

    pub fn body(&self) -> serde_json::Value {
        let kind = match self.status {
            401 => "authentication_error",
            429 => "rate_limit_error",
            500.. => "server_error",
            _ => "invalid_request_error",
        };
        serde_json::json!({
            "error": { "message": self.message, "type": kind, "code": self.code }
        })
    }
}

// ------------------------------------------------------------------ keys

/// One app's key. `hash` = SHA-256 hex of the key; the key itself is shown
/// once at creation and never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppKey {
    pub id: String,
    pub name: String,
    pub hash: String,
    pub created_ms: i64,
    #[serde(default)]
    pub last_used_ms: Option<i64>,
}

/// What the Apps page shows of a key (no hash).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyView {
    pub id: String,
    pub name: String,
    pub created_ms: i64,
    pub last_used_ms: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
struct KeysFile {
    keys: Vec<AppKey>,
}

/// The keys, in `%APPDATA%\Murmur\api_keys.json` (`path` `None` = memory
/// only, for tests).
#[derive(Clone)]
pub struct KeyStore {
    path: Option<PathBuf>,
    keys: Vec<AppKey>,
}

/// `%APPDATA%\Murmur\api_keys.json`.
pub fn keys_path(appdata: Option<&str>) -> PathBuf {
    crate::notes::app_dir(appdata).join("api_keys.json")
}

/// `%APPDATA%\Murmur\api.json`: how apps find the port (no secret in it).
pub fn discovery_path(appdata: Option<&str>) -> PathBuf {
    crate::notes::app_dir(appdata).join("api.json")
}

pub fn write_discovery(path: &Path, port: u16) -> std::io::Result<()> {
    // Not synced: every start writes it again.
    crate::prefs::write_json_unsynced(
        path,
        &serde_json::json!({ "port": port, "api": API_VERSION }),
    )
}

pub fn remove_discovery(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// Held while the keys are saved, so an older list never lands after a newer
/// one. Never the store's own lock: every request waits for that.
static SAVING: Mutex<()> = Mutex::new(());

impl KeyStore {
    /// Make or remove a key ([`Self::create`], [`Self::remove`]) in `keys`. It
    /// is in use once it is saved.
    pub fn change<T>(
        keys: &Mutex<Self>,
        f: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = keys.lock().unwrap().clone();
        let done = f(&mut next)?;
        let mut now = keys.lock().unwrap();
        for k in &mut next.keys {
            // Used meanwhile.
            if let Some(old) = now.keys.iter().find(|o| o.id == k.id) {
                k.last_used_ms = old.last_used_ms;
            }
        }
        *now = next;
        Ok(done)
    }

    /// Wait for a save under way.
    pub fn finish_save() {
        drop(SAVING.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// Save the times [`Self::verify`] set. A failed write refuses no key.
    pub fn save_used(keys: &Mutex<Self>) {
        let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let now = keys.lock().unwrap().clone();
        let _ = now.save();
    }

    pub fn memory() -> Self {
        KeyStore {
            path: None,
            keys: Vec::new(),
        }
    }

    /// An unreadable file is no keys (apps then get 401 until a new key).
    pub fn open(path: PathBuf) -> Self {
        let keys = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<KeysFile>(&t).ok())
            .map(|f| f.keys)
            .unwrap_or_default();
        KeyStore {
            path: Some(path),
            keys,
        }
    }

    pub fn views(&self) -> Vec<KeyView> {
        self.keys
            .iter()
            .map(|k| KeyView {
                id: k.id.clone(),
                name: k.name.clone(),
                created_ms: k.created_ms,
                last_used_ms: k.last_used_ms,
            })
            .collect()
    }

    /// A new key named `name`; returns it with the secret (shown once).
    pub fn create(&mut self, name: &str, now_ms: i64) -> Result<(KeyView, String), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err("Give the key a name (up to 64 characters)".into());
        }
        let secret = format!("{KEY_PREFIX}{}", random_chars(32)?);
        let id = loop {
            let id = format!("k-{}", random_chars(12)?);
            if !self.keys.iter().any(|k| k.id == id) {
                break id;
            }
        };
        self.keys.push(AppKey {
            id,
            name: name.into(),
            hash: sha256_hex(&secret),
            created_ms: now_ms,
            last_used_ms: None,
        });
        if let Err(e) = self.save() {
            self.keys.pop();
            return Err(e);
        }
        Ok((self.views().pop().expect("just pushed"), secret))
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let before = self.keys.clone();
        self.keys.retain(|k| k.id != id);
        self.save().inspect_err(|_| self.keys = before)
    }

    /// Whether the key `id` still exists.
    pub fn contains(&self, id: &str) -> bool {
        self.keys.iter().any(|k| k.id == id)
    }

    /// The id of the key `secret` is, marked used, and whether that is to be
    /// saved ([`Self::save_used`]). Compares every key's hash in constant time.
    pub fn verify(&mut self, secret: &str, now_ms: i64) -> Option<(String, bool)> {
        let h = sha256_hex(secret);
        let mut hit = None;
        for (i, k) in self.keys.iter().enumerate() {
            if ct_eq(h.as_bytes(), k.hash.as_bytes()) && hit.is_none() {
                hit = Some(i);
            }
        }
        let k = &mut self.keys[hit?];
        let id = k.id.clone();
        // Last used is to the minute: at most one write a minute per key.
        let save = k.last_used_ms.is_none_or(|t| now_ms - t >= 60_000);
        if save {
            k.last_used_ms = Some(now_ms);
        }
        Some((id, save))
    }

    fn save(&self) -> Result<(), String> {
        let Some(p) = &self.path else { return Ok(()) };
        crate::prefs::write_json(
            p,
            &KeysFile {
                keys: self.keys.clone(),
            },
        )
        .map_err(|e| format!("Couldn't save the keys: {e}"))
    }
}

pub fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Constant-time equality (hashes are fixed-size, so length is not secret).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// `n` characters of A-Z a-z 0-9 from the OS generator (unbiased).
fn random_chars(n: usize) -> Result<String, String> {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::with_capacity(n);
    while out.len() < n {
        let mut b = [0u8; 64];
        getrandom::getrandom(&mut b).map_err(|e| format!("No randomness: {e}"))?;
        // 248 = 4 × 62: bytes above it would favour the first letters.
        for x in b.into_iter().filter(|&x| x < 248) {
            if out.len() < n {
                out.push(ABC[(x % 62) as usize] as char);
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------ the job

/// The user's dictation session config for an upload of `samples` 16 kHz
/// samples: their languages (or the request's `language`), cleanup level
/// and dictionary, plus the request's `prompt` as extra vocabulary words.
pub fn session_config(
    prefs: &Prefs,
    language: Option<&str>,
    prompt: Option<&str>,
    samples: usize,
) -> SessionConfig {
    let mut cfg = prefs.session_config();
    if let Some(l) = language {
        cfg.languages = vec![l.to_string()];
    }
    if let Some(p) = prompt {
        cfg.dictionary
            .extend(prompt_words(p).into_iter().map(|w| DictEntry {
                word: w,
                replacement: None,
                is_snippet: false,
                uses: 0,
            }));
    }
    cfg.max_samples = samples.max(1) as u64;
    // A file has nothing to preview.
    cfg.partial_interval_ms = None;
    cfg
}

/// `prompt` as vocabulary: comma or line separated terms, each up to 6
/// words; at most 50.
fn prompt_words(p: &str) -> Vec<String> {
    p.split([',', '\n', ';'])
        .map(|t| t.trim().trim_end_matches('.').trim())
        .filter(|t| !t.is_empty() && t.split_whitespace().count() <= 6 && t.len() <= 64)
        .take(50)
        .map(str::to_string)
        .collect()
}

/// The request's `language`: an ISO 639-1/3 code, or none (the user's).
pub fn parse_language(l: &str) -> Result<Option<String>, ApiError> {
    let l = l.trim().to_ascii_lowercase();
    if l.is_empty() || l == "auto" {
        return Ok(None);
    }
    if (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase()) {
        Ok(Some(l))
    } else {
        Err(ApiError::new(
            400,
            "bad_request",
            "language must be an ISO 639-1 code like en",
        ))
    }
}

/// Longest upload, in seconds of audio.
pub const MAX_AUDIO_S: u32 = 2 * 60 * 60;

/// The upload formats, told apart by their first bytes (never the name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Wav,
    Mp3,
    /// MP4 audio (AAC).
    M4a,
    /// Matroska/WebM (Opus).
    WebM,
    /// Ogg (Opus or Vorbis).
    Ogg,
}

pub fn sniff(b: &[u8]) -> Option<Format> {
    let at = |i: usize, m: &[u8]| b.get(i..i + m.len()) == Some(m);
    if at(0, b"RIFF") && at(8, b"WAVE") {
        Some(Format::Wav)
    } else if at(0, b"ID3")
        || (b.len() >= 2 && b[0] == 0xFF && b[1] & 0xE0 == 0xE0 && b[1] & 0x06 != 0)
    {
        // An ID3 tag, or an MPEG audio frame (layer bits 00 = ADTS AAC, not MP3).
        Some(Format::Mp3)
    } else if at(4, b"ftyp") {
        Some(Format::M4a)
    } else if at(0, &[0x1A, 0x45, 0xDF, 0xA3]) {
        Some(Format::WebM)
    } else if at(0, b"OggS") {
        Some(Format::Ogg)
    } else {
        None
    }
}

const FORMATS: &str = "Send WAV, MP3, M4A, WebM or Ogg audio";

fn unsupported(m: &str) -> ApiError {
    ApiError::new(400, "unsupported_format", m)
}

/// The limits every format shares: a lying header must not make the
/// resampler allocate far more than the upload.
fn check_format(rate: u32, channels: u32) -> Result<(), ApiError> {
    if !(8_000..=192_000).contains(&rate) || !(1..=8).contains(&channels) {
        return Err(unsupported("Audio must be 8-192 kHz with 1-8 channels"));
    }
    Ok(())
}

/// An upload (WAV, MP3, M4A, WebM or Ogg; 8-192 kHz, 1-8 channels, up to
/// 2 h) as 16 kHz mono PCM16. Blocking: run it off the async thread.
pub fn decode_audio(bytes: &[u8]) -> Result<Vec<i16>, ApiError> {
    match sniff(bytes) {
        None => Err(unsupported(FORMATS)),
        Some(Format::Wav) => decode_wav(bytes),
        #[cfg(windows)]
        Some(f) => media::decode(bytes, f),
        #[cfg(not(windows))]
        Some(_) => Err(unsupported("Only WAV decodes outside Windows")),
    }
}

/// An uploaded WAV as 16 kHz mono PCM16. The header is checked before
/// decoding.
pub fn decode_wav(bytes: &[u8]) -> Result<Vec<i16>, ApiError> {
    let r = hound::WavReader::new(std::io::Cursor::new(bytes))
        .map_err(|_| unsupported("This WAV can't be read"))?;
    let spec = r.spec();
    check_format(spec.sample_rate, spec.channels.into())?;
    if r.duration() / spec.sample_rate > MAX_AUDIO_S {
        return Err(ApiError::new(400, "too_large", "Audio over 2 hours"));
    }
    let pcm = murmur_core::audio::decode_wav_16k_mono(bytes)
        .map_err(|_| unsupported("This WAV can't be read"))?;
    if pcm.is_empty() {
        return Err(ApiError::new(400, "empty_audio", "The audio file is empty"));
    }
    Ok(pcm)
}

/// `no_engine` when Speech to text is off (checked before building an engine).
pub fn speech_on(prefs: &Prefs) -> Result<(), ApiError> {
    use murmur_core::engines::Function;
    if crate::functions::is_off(&prefs.developer, Function::Speech) {
        return Err(ApiError::new(
            503,
            "no_engine",
            murmur_core::engines::no_engine(Function::Speech),
        ));
    }
    Ok(())
}

/// Longest wait for a running dictation before each chunk (as meetings
/// yield): a dictation is seconds long, and the caller's request is open.
pub const MAX_YIELD: Duration = Duration::from_secs(30);

/// A chunk's session holds at most this (the chunker cuts at 30 s).
const CHUNK_CAP: usize = 32 * 16_000;

/// One chunk of an upload as one dictation on the job's router.
struct Chunks {
    core: Arc<dyn CoreApi>,
    cfg: SessionConfig,
}

impl ChunkTranscriber for Chunks {
    fn transcribe_chunk(
        &self,
        pcm: &[i16],
        _: &murmur_core::config::SessionConfig,
    ) -> murmur_core::CommitResult {
        let r = match self.core.start_session(self.cfg.clone()) {
            Err(e) => CommitResult::failed(e),
            Ok(()) => {
                // The default context is the Other style group, with no app or screen text.
                self.core.set_context(FieldContext::default());
                for c in pcm.chunks(1600) {
                    self.core.push_audio(c);
                }
                self.core.commit()
            }
        };
        core_result(&r)
    }

    fn abort(&self) {
        self.core.cancel()
    }
}

/// What the chunker reads of the app's result, as the core's type.
fn core_result(r: &CommitResult) -> murmur_core::CommitResult {
    let zero = serde_json::json!({"audio_ms":0,"asr_ms":0,"llm_ms":0,"postprocess_ms":0,"total_ms":0,"dropped_samples":0});
    serde_json::from_value(serde_json::json!({
        "status": r.status, "asr_text": "", "final_text": r.plain(), "language": r.language,
        "timings": zero, "press_enter": false, "fallback_reason": null, "truncated": false,
        "error": r.error, "route": r.route,
    }))
    .expect("the core's CommitResult shape")
}

/// One upload through the user's dictation pipeline. `core` is a router
/// built for this job with the dictation settings, never the dictation's
/// own. The audio is cut at pauses into chunks of up to 30 s (the meeting
/// chunker, D44), each one dictation with the user's config and cleanup
/// level, waiting while the user dictates (`dictating`, as meetings do).
/// `on_event` sees each chunk's segment as it is ready, and `None` after
/// every second of audio read; it answers whether the caller is still
/// there (`false` = stop after the chunk in flight). A chunk that fails
/// fails the job. Blocking.
pub fn transcribe(
    core: Arc<dyn CoreApi>,
    dictating: Arc<AtomicBool>,
    prefs: &Prefs,
    pcm: &[i16],
    language: Option<&str>,
    prompt: Option<&str>,
    on_event: impl FnMut(Option<&Segment>) -> bool,
) -> Result<Transcript, ApiError> {
    speech_on(prefs)?;
    let cfg = session_config(prefs, language, prompt, pcm.len().min(CHUNK_CAP));
    let engine = YieldToDictation::new(Arc::new(Chunks { core, cfg }), dictating, MAX_YIELD);
    let params = MeetingParams {
        max_consecutive_errors: 1,
        ..Default::default()
    };
    // `Chunks` runs the app's config; the core one only carries the limits.
    let mut job = MeetingTranscriber::new(Arc::new(engine), &Default::default(), params);
    let cancel = job.cancel_handle();
    // Both callbacks ask; they never run at the same time.
    let on_event = std::cell::RefCell::new(on_event);
    let ask = |s: Option<&Segment>| {
        if !(on_event.borrow_mut())(s) {
            cancel.cancel();
        }
    };
    // 1 s blocks: each chunk is sent as soon as the chunker closes it.
    let blocks = pcm.chunks(16_000);
    transcribe_stream(
        &mut job,
        blocks,
        Some(pcm.len()),
        |s| ask(Some(s)),
        |_| ask(None),
    )
    .map_err(|e| match e {
        MeetingError::Failed(m) => ApiError::new(502, "engine_failed", m),
        MeetingError::Cancelled => ApiError::new(500, "server_error", "The job stopped"),
    })
}

/// The whole text: the chunks' texts, in order.
pub fn joined(t: &Transcript) -> String {
    t.segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// OpenAI's `verbose_json`: the text plus a segment per chunk (seconds).
pub fn verbose_json(t: &Transcript, language: Option<&str>) -> serde_json::Value {
    let s = |ms: u64| ms as f64 / 1000.0;
    let language = language.or_else(|| t.segments.iter().find_map(|s| s.language.as_deref()));
    let segments: Vec<_> = t
        .segments
        .iter()
        .enumerate()
        .map(|(i, g)| {
            serde_json::json!({
                "id": i, "seek": 0, "start": s(g.start_ms), "end": s(g.end_ms), "text": g.text,
                "tokens": [], "temperature": 0.0, "avg_logprob": 0.0,
                "compression_ratio": 0.0, "no_speech_prob": 0.0,
            })
        })
        .collect();
    serde_json::json!({
        "task": "transcribe",
        "language": language.unwrap_or(""),
        "duration": s(t.duration_ms),
        "text": joined(t),
        "segments": segments,
    })
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use crate::core_api::CleanupLevel;

    #[test]
    fn off_by_default_on_the_default_port() {
        assert_eq!(
            Prefs::default().local_api,
            ApiPrefs {
                on: false,
                port: 47201
            }
        );
        // An older prefs.json without the field loads it off.
        let p: Prefs = serde_json::from_str("{}").unwrap();
        assert!(!p.local_api.on);
    }

    #[test]
    fn a_key_is_shown_once_and_only_its_hash_is_kept() {
        let dir = std::env::temp_dir().join(format!("murmur-api-keys-{}", std::process::id()));
        let path = dir.join("api_keys.json");
        let mut s = KeyStore::open(path.clone());
        let (v, secret) = s.create(" Notes helper ", 5).unwrap();
        assert_eq!(v.name, "Notes helper");
        assert!(secret.starts_with("mm_app_"), "{secret}");
        assert_eq!(secret.len(), 7 + 32);
        assert!(secret[7..].chars().all(|c| c.is_ascii_alphanumeric()));
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(!file.contains(&secret));
        assert!(file.contains(&sha256_hex(&secret)));
        // Reopened, it still verifies and records the use.
        let s = Mutex::new(KeyStore::open(path.clone()));
        let used = |ms| s.lock().unwrap().verify(&secret, ms);
        assert_eq!(used(9), Some((v.id.clone(), true)));
        KeyStore::save_used(&s);
        assert_eq!(
            KeyStore::open(path.clone()).views()[0].last_used_ms,
            Some(9)
        );
        // Within the minute the stored time stays as it is.
        assert_eq!(used(50_000), Some((v.id.clone(), false)));
        assert_eq!(s.lock().unwrap().views()[0].last_used_ms, Some(9));
        assert_eq!(used(70_000), Some((v.id.clone(), true)));
        KeyStore::save_used(&s);
        let mut s = s.into_inner().unwrap();
        assert_eq!(
            KeyStore::open(path.clone()).views()[0].last_used_ms,
            Some(70_000)
        );
        assert_eq!(s.verify("mm_app_wrong", 9), None);
        s.remove(&v.id).unwrap();
        assert_eq!(s.verify(&secret, 10), None);
        assert!(s.create("  ", 1).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A request comes in while the disk still writes a new key.
    #[test]
    fn a_request_does_not_wait_for_a_key_being_saved() {
        let keys = Mutex::new(KeyStore::memory());
        let (a, secret) = KeyStore::change(&keys, |k| k.create("a", 0)).unwrap();
        KeyStore::change(&keys, |k| {
            assert!(keys.lock().unwrap().verify(&secret, 9).is_some());
            k.create("b", 1)
        })
        .unwrap();
        let views = keys.lock().unwrap().views();
        assert_eq!((views.len(), views[0].last_used_ms), (2, Some(9)));
        KeyStore::change(&keys, |k| k.remove(&a.id)).unwrap();
        assert!(!keys.lock().unwrap().contains(&a.id));
    }

    #[test]
    fn two_keys_differ() {
        let mut s = KeyStore::memory();
        let (_, a) = s.create("a", 0).unwrap();
        let (_, b) = s.create("b", 0).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn the_session_is_the_users_dictation_plus_the_prompt_words() {
        let mut p = Prefs::default();
        p.cleanup_level = CleanupLevel::High;
        p.languages = vec!["he".into()];
        p.dictionary = vec![DictEntry {
            word: "Quillon".into(),
            replacement: None,
            is_snippet: false,
            uses: 0,
        }];
        let c = session_config(
            &p,
            None,
            Some("Zephyrine, Orbitek.\nnot a term because it is far too long here"),
            16_000,
        );
        assert_eq!(c.cleanup_level, CleanupLevel::High);
        assert_eq!(c.languages, vec!["he".to_string()]);
        let words: Vec<_> = c.dictionary.iter().map(|e| e.word.as_str()).collect();
        assert_eq!(words, ["Quillon", "Zephyrine", "Orbitek"]);
        assert_eq!(c.max_samples, 16_000);
        assert_eq!(c.partial_interval_ms, None);
        let c = session_config(&p, Some("en"), None, 0);
        assert_eq!(c.languages, vec!["en".to_string()]);
    }

    #[test]
    fn language_codes() {
        assert_eq!(parse_language("EN").unwrap().as_deref(), Some("en"));
        assert_eq!(parse_language("").unwrap(), None);
        assert_eq!(parse_language("auto").unwrap(), None);
        assert_eq!(parse_language("english").unwrap_err().code, "bad_request");
    }

    #[test]
    fn formats_are_sniffed_from_their_bytes() {
        let fixture = |n: &str| {
            std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/audio")
                    .join(n),
            )
            .unwrap()
        };
        let wav = murmur_core::audio::wav_pcm16(&[1; 10], 16_000);
        assert_eq!(sniff(&wav), Some(Format::Wav));
        assert_eq!(sniff(&fixture("tone.mp3")), Some(Format::Mp3));
        assert_eq!(sniff(&[0xFF, 0xFB, 0x90, 0x00]), Some(Format::Mp3));
        assert_eq!(sniff(&fixture("tone.m4a")), Some(Format::M4a));
        assert_eq!(sniff(&fixture("tone.webm")), Some(Format::WebM));
        assert_eq!(sniff(&fixture("tone.ogg")), Some(Format::Ogg));
        assert_eq!(sniff(&fixture("tone-vorbis.ogg")), Some(Format::Ogg));
        // ADTS AAC, text, nothing.
        assert_eq!(sniff(&[0xFF, 0xF1, 0x50, 0x80]), None);
        assert_eq!(sniff(b"hello there"), None);
        assert_eq!(sniff(b""), None);
        assert_eq!(
            decode_audio(b"hello").unwrap_err().code,
            "unsupported_format"
        );
        assert_eq!(decode_audio(&wav).unwrap().len(), 10);
    }

    /// Real decoding needs Media Foundation: Windows (CI) only.
    #[cfg(windows)]
    #[test]
    fn compressed_uploads_decode_on_windows() {
        if !media::available() {
            eprintln!("skipped: no Media Foundation on this PC");
            return;
        }
        let fixture = |n: &str| {
            std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/audio")
                    .join(n),
            )
            .unwrap()
        };
        // MP3 and AAC are in every Windows Media Foundation: 1 s of tone,
        // give or take the codec's padding.
        for n in ["tone.mp3", "tone.m4a"] {
            let pcm = decode_audio(&fixture(n)).unwrap_or_else(|e| panic!("{n}: {e:?}"));
            assert!((15_000..=17_500).contains(&pcm.len()), "{n}: {}", pcm.len());
            assert!(pcm.iter().any(|&s| s.unsigned_abs() > 1000), "{n}: silent");
        }
        // Opus/Vorbis depend on the edition's codecs: decoded, or refused
        // cleanly.
        for n in ["tone.webm", "tone.ogg", "tone-vorbis.ogg"] {
            match decode_audio(&fixture(n)) {
                Ok(pcm) => assert!((15_000..=17_500).contains(&pcm.len()), "{n}"),
                Err(e) => assert_eq!(e.code, "unsupported_format", "{n}"),
            }
        }
        // A truncated or corrupt file is refused, not a panic.
        let mut cut = fixture("tone.mp3");
        cut.truncate(40);
        assert_eq!(decode_audio(&cut).unwrap_err().code, "unsupported_format");
        assert_eq!(
            decode_audio(b"ID3\x03 not really").unwrap_err().code,
            "unsupported_format"
        );
    }

    #[test]
    fn only_wav_decodes() {
        let wav = murmur_core::audio::wav_pcm16(&[100; 4800], 48_000);
        assert_eq!(decode_wav(&wav).unwrap().len(), 1600);
        assert_eq!(
            decode_wav(b"OggS....").unwrap_err().code,
            "unsupported_format"
        );
        let empty = murmur_core::audio::wav_pcm16(&[], 16_000);
        assert_eq!(decode_wav(&empty).unwrap_err().code, "empty_audio");
    }

    #[test]
    fn a_lying_wav_header_is_refused_before_decoding() {
        // 1 Hz would make the resampler allocate 16000 samples per byte.
        let slow = murmur_core::audio::wav_pcm16(&[1; 1000], 1);
        assert_eq!(decode_wav(&slow).unwrap_err().code, "unsupported_format");
        let mut many = murmur_core::audio::wav_pcm16(&[1; 1000], 16_000);
        many[22] = 9; // channels
        assert_eq!(decode_wav(&many).unwrap_err().code, "unsupported_format");
        // 8 kHz, a data chunk that claims more than 2 h.
        let mut long = murmur_core::audio::wav_pcm16(&[1; 10], 8_000);
        let claim = (8_000u32 * 2 * (MAX_AUDIO_S + 1)).to_le_bytes();
        long[40..44].copy_from_slice(&claim);
        assert_eq!(decode_wav(&long).unwrap_err().code, "too_large");
    }

    #[test]
    fn speech_off_is_no_engine() {
        let mut p = Prefs::default();
        p.developer = crate::functions::all_off();
        let core = Arc::new(crate::core_api::StubCore::new());
        let e = transcribe(
            core.clone(),
            Default::default(),
            &p,
            &[0; 1600],
            None,
            None,
            |_| true,
        )
        .unwrap_err();
        assert_eq!((e.status, e.code), (503, "no_engine"));
        assert_eq!(core.starts(), 0);
    }
}
