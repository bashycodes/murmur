//! D201: the Local API end to end over loopback HTTP. The engine is the
//! shell's model slot (`MurmurCoreAdapter`: MockAsr + a fake on-device LLM
//! that counts its calls), so a request runs the same commit a dictation
//! does. The contract test calls the endpoint with murmur-cloud's
//! OpenAI-compatible transcription client (the multipart form OpenAI SDKs
//! send).
#![cfg(feature = "local-api")]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use murmur_core::asr::AbortFlag;
use murmur_core::cleanup::{CleanError, CleanPrompt, CleanUsage, Cleaner};
use murmur_windows::core_adapter::{LlmLoaded, LlmSpec, ModelSpec, MurmurCoreAdapter};
use murmur_windows::core_api::{CleanupLevel, CoreApi};
use murmur_windows::local_api::dictate::Call;
use murmur_windows::local_api::http::realtime::Limits;
use murmur_windows::local_api::http::{Control, Shared};
use murmur_windows::local_api::{ApiPrefs, KeyStore};
use murmur_windows::prefs::Prefs;

const HEARD: &str = "the demo is on thursday right";
const AI_OUT: &str = "The demo is on Thursday right?";

/// The on-device LLM: counts calls, answers `AI_OUT`.
#[derive(Default)]
struct Llm {
    calls: AtomicUsize,
}

impl Cleaner for Llm {
    fn clean(&self, p: &CleanPrompt, d: Instant) -> Result<String, CleanError> {
        self.clean_metered(p, d, &AbortFlag::default()).0
    }
    fn engine(&self) -> &'static str {
        "local"
    }
    fn clean_metered(
        &self,
        _p: &CleanPrompt,
        _d: Instant,
        _c: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        (Ok(AI_OUT.into()), CleanUsage::default())
    }
}

struct Rig {
    control: Control,
    prefs: Arc<RwLock<Prefs>>,
    llm: Arc<Llm>,
    /// Engines built (one per job).
    builds: Arc<AtomicUsize>,
    /// The app's "the user is dictating" flag.
    dictating: Arc<AtomicBool>,
    /// Dictate requests handed to the (fake) dictation controller.
    calls: Arc<Mutex<Vec<Call>>>,
    keys: Arc<Mutex<KeyStore>>,
    secret: String,
    dir: std::path::PathBuf,
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

impl Rig {
    fn new(tag: &str, level: CleanupLevel) -> Rig {
        Rig::with_core(tag, level, None)
    }

    fn with_core(tag: &str, level: CleanupLevel, core: Option<Arc<dyn CoreApi>>) -> Rig {
        Rig::with_limits(tag, level, core, Limits::default())
    }

    fn with_limits(
        tag: &str,
        level: CleanupLevel,
        core: Option<Arc<dyn CoreApi>>,
        realtime: Limits,
    ) -> Rig {
        let llm = Arc::new(Llm::default());
        let core = core.unwrap_or_else(|| {
            let l2 = llm.clone();
            let slot = MurmurCoreAdapter::with_llm_loader(Arc::new(move |_s: &LlmSpec| {
                Ok(LlmLoaded {
                    cleaner: l2.clone() as Arc<dyn Cleaner>,
                    plugin: "fake-plugin".into(),
                    backend: None,
                })
            }));
            assert!(slot
                .load_now(&ModelSpec::Mock { text: HEARD.into() })
                .is_ready());
            slot.load_llm_now(Some(LlmSpec {
                model_path: "models/fake.gguf".into(),
                lib_path: None,
                threads: Some(1),
            }));
            slot as Arc<dyn CoreApi>
        });
        let p = Prefs {
            cleanup_level: level,
            local_api: ApiPrefs {
                on: false,
                port: free_port(),
            },
            ..Default::default()
        };
        let prefs = Arc::new(RwLock::new(p));
        let mut keys = KeyStore::memory();
        let (_, secret) = keys.create("tests", 0).unwrap();
        let keys = Arc::new(Mutex::new(keys));
        let builds = Arc::new(AtomicUsize::new(0));
        let b2 = builds.clone();
        let dictating = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let dir =
            std::env::temp_dir().join(format!("murmur-local-api-{tag}-{}", std::process::id()));
        let control = Control::new(
            Arc::new(Shared {
                engine: Arc::new(move || {
                    b2.fetch_add(1, Ordering::SeqCst);
                    Ok(core.clone())
                }),
                prefs: prefs.clone(),
                keys: keys.clone(),
                dictating: dictating.clone(),
                dictate: {
                    let c = calls.clone();
                    Arc::new(move |call| c.lock().unwrap().push(call))
                },
                realtime,
            }),
            dir.join("api.json"),
        );
        Rig {
            control,
            prefs,
            llm,
            builds,
            dictating,
            calls,
            keys,
            secret,
            dir,
        }
    }

    fn on(&self) -> u16 {
        self.prefs.write().unwrap().local_api.on = true;
        self.control.apply().unwrap();
        self.control.port().unwrap()
    }

    fn post(&self, wav: &[u8], fields: &[(&str, &str)]) -> (u16, String) {
        let port = self.control.port().unwrap();
        let (ct, body) = form(wav, fields);
        http(
            port,
            &format!("127.0.0.1:{port}"),
            Some(&self.secret),
            "POST",
            "/v1/audio/transcriptions",
            &ct,
            &body,
        )
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// 1 s of a tone (the mock ASR needs voiced audio past the VAD).
fn tone(rate: u32) -> Vec<u8> {
    let pcm: Vec<i16> = (0..rate)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    murmur_core::audio::wav_pcm16(&pcm, rate)
}

fn form(file: &[u8], fields: &[(&str, &str)]) -> (String, Vec<u8>) {
    let b = "murmurTestBoundary7";
    let mut body = Vec::new();
    for (k, v) in fields {
        body.extend_from_slice(
            format!("--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
    body.extend_from_slice(file);
    body.extend_from_slice(format!("\r\n--{b}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={b}"), body)
}

/// One HTTP/1.1 request; `(status, body)`.
fn http(
    port: u16,
    host: &str,
    key: Option<&str>,
    method: &str,
    path: &str,
    ct: &str,
    body: &[u8],
) -> (u16, String) {
    let (status, _, body) = http_full(port, host, key, method, path, ct, body);
    (status, body)
}

/// [`http`] with the response head too.
fn http_full(
    port: u16,
    host: &str,
    key: Option<&str>,
    method: &str,
    path: &str,
    ct: &str,
    body: &[u8],
) -> (u16, String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let auth = key
        .map(|k| format!("Authorization: Bearer {k}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{auth}Content-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let status = out[9..12].parse().unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
    (status, head.to_lowercase(), body.to_string())
}

fn code(body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_else(|_| panic!("{body}"));
    v["error"]["code"].as_str().unwrap_or_default().to_string()
}

#[test]
fn off_by_default_nothing_listens_and_api_json_follows_the_switch() {
    let k = Rig::new("off", CleanupLevel::None);
    let port = k.prefs.read().unwrap().local_api.port;
    k.control.apply().unwrap();
    assert_eq!(k.control.port(), None);
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "nothing listens"
    );
    assert!(!k.dir.join("api.json").exists());
    assert_eq!(k.on(), port);
    let j: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(k.dir.join("api.json")).unwrap()).unwrap();
    assert_eq!(j, serde_json::json!({ "port": port, "api": 1 }));
    k.prefs.write().unwrap().local_api.on = false;
    k.control.apply().unwrap();
    assert!(!k.dir.join("api.json").exists());
    std::thread::sleep(Duration::from_millis(200));
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "stopped");
}

#[test]
fn rules_only_makes_no_ai_call() {
    let k = Rig::new("rules", CleanupLevel::None);
    k.on();
    let (st, body) = k.post(&tone(16_000), &[("model", "whisper-1")]);
    assert_eq!(st, 200, "{body}");
    let text = serde_json::from_str::<serde_json::Value>(&body).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.to_lowercase().contains("thursday"), "{text}");
    assert_ne!(text, AI_OUT);
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_higher_level_is_cleaned_by_the_users_ai_engine() {
    let k = Rig::new("high", CleanupLevel::High);
    k.on();
    // 48 kHz stereo-free WAV, plain text out.
    let (st, body) = k.post(
        &tone(48_000),
        &[("response_format", "text"), ("temperature", "0")],
    );
    assert_eq!(st, 200, "{body}");
    assert_eq!(body.trim(), AI_OUT);
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_bad_key_is_401_and_a_foreign_host_is_refused() {
    let k = Rig::new("auth", CleanupLevel::None);
    let port = k.on();
    let host = format!("127.0.0.1:{port}");
    let (st, body) = http(
        port,
        &host,
        Some("mm_app_nope"),
        "GET",
        "/v1/models",
        "text/plain",
        b"",
    );
    assert_eq!((st, code(&body).as_str()), (401, "invalid_api_key"));
    let (st, body) = http(port, &host, None, "GET", "/v1/models", "text/plain", b"");
    assert_eq!((st, code(&body).as_str()), (401, "invalid_api_key"));
    let (st, body) = http(
        port,
        "evil.example:80",
        Some(&k.secret),
        "GET",
        "/v1/models",
        "text/plain",
        b"",
    );
    assert_eq!((st, code(&body).as_str()), (400, "bad_request"));
    let (st, body) = http(
        port,
        &format!("localhost:{port}"),
        Some(&k.secret),
        "GET",
        "/v1/models",
        "text/plain",
        b"",
    );
    assert_eq!(st, 200, "{body}");
    let upper = format!("LocalHost:{port}");
    assert_eq!(
        http(
            port,
            &upper,
            Some(&k.secret),
            "GET",
            "/v1/models",
            "text/plain",
            b""
        )
        .0,
        200
    );
    assert!(body.contains("\"murmur\"") && !body.to_lowercase().contains("access-control"));
}

#[test]
fn unsupported_format_and_empty_audio() {
    let k = Rig::new("format", CleanupLevel::None);
    k.on();
    let (st, body) = k.post(b"ID3\x03 this is an mp3", &[]);
    assert_eq!((st, code(&body).as_str()), (400, "unsupported_format"));
    let (st, body) = k.post(&murmur_core::audio::wav_pcm16(&[], 16_000), &[]);
    assert_eq!((st, code(&body).as_str()), (400, "empty_audio"));
    let (st, body) = k.post(&tone(16_000), &[("response_format", "srt")]);
    assert_eq!((st, code(&body).as_str()), (400, "bad_request"));
}

/// An MP3 goes through the same job (Media Foundation: Windows only).
#[cfg(windows)]
#[test]
fn an_mp3_upload_is_transcribed() {
    // Server images and N editions can lack it (the app still starts).
    if !murmur_windows::local_api::media_available() {
        eprintln!("skipped: no Media Foundation on this PC");
        return;
    }
    let k = Rig::new("mp3", CleanupLevel::None);
    k.on();
    let mp3 = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/audio/tone.mp3"
    ))
    .unwrap();
    let (st, body) = k.post(&mp3, &[("response_format", "text")]);
    assert_eq!(st, 200, "{body}");
    assert!(body.to_lowercase().contains("thursday"), "{body}");
}

/// The engine slot (mock ASR saying `text`) with no LLM.
fn slot(text: &str) -> Arc<MurmurCoreAdapter> {
    let s = MurmurCoreAdapter::new();
    assert!(s
        .load_now(&ModelSpec::Mock { text: text.into() })
        .is_ready());
    s
}

/// Holds its commit until released.
struct Slow(Arc<AtomicBool>, Arc<dyn CoreApi>);

impl CoreApi for Slow {
    fn start_session(&self, c: murmur_windows::core_api::SessionConfig) -> Result<(), String> {
        self.1.start_session(c)
    }
    fn push_audio(&self, p: &[i16]) {
        self.1.push_audio(p)
    }
    fn set_context(&self, c: murmur_windows::core_api::FieldContext) {
        self.1.set_context(c)
    }
    fn partial(&self) -> Option<String> {
        None
    }
    fn commit(&self) -> murmur_windows::core_api::CommitResult {
        while !self.0.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.1.commit()
    }
    fn cancel(&self) {}
    fn learn_edit(&self, _: &str, _: &str) -> Vec<murmur_windows::core_api::LearnCandidate> {
        Vec::new()
    }
}

/// One job at a time; a dictation during a job runs on the app's own
/// engine, and neither gets the other's speech.
#[test]
fn a_dictation_during_a_job_keeps_both_texts_apart_and_a_second_job_is_busy() {
    let release = Arc::new(AtomicBool::new(false));
    let api_engine: Arc<dyn CoreApi> = Arc::new(Slow(release.clone(), slot("api caller audio")));
    let k = Arc::new(Rig::with_core("busy", CleanupLevel::None, Some(api_engine)));
    k.on();
    let k2 = k.clone();
    let first = std::thread::spawn(move || k2.post(&tone(16_000), &[]));
    std::thread::sleep(Duration::from_millis(300));
    let port = k.control.port().unwrap();
    let (ct, form_body) = form(&tone(16_000), &[]);
    let (st, head, body) = http_full(
        port,
        &format!("127.0.0.1:{port}"),
        Some(&k.secret),
        "POST",
        "/v1/audio/transcriptions",
        &ct,
        &form_body,
    );
    assert_eq!((st, code(&body).as_str()), (503, "busy"));
    assert!(head.contains("\r\nretry-after: 2"), "{head}");
    // The user dictates on the app's engine while the job holds.
    let user = slot("the user dictation");
    user.start_session(murmur_windows::core_api::SessionConfig {
        max_samples: 16_000 * 60,
        ..Default::default()
    })
    .unwrap();
    let pcm: Vec<i16> = (0..16_000)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    user.push_audio(&pcm);
    let mine = user.commit().plain().to_lowercase();
    assert!(
        mine.contains("user dictation") && !mine.contains("api"),
        "{mine}"
    );
    release.store(true, Ordering::SeqCst);
    let (st, body) = first.join().unwrap();
    assert_eq!(st, 200, "{body}");
    let text = body.to_lowercase();
    assert!(
        text.contains("api caller audio") && !text.contains("user"),
        "{body}"
    );
    // Each job built its own engine (the busy one built none).
    assert_eq!(k.builds.load(Ordering::SeqCst), 1);
}

#[test]
fn a_stale_api_json_goes_at_start_and_off_on_rebinds_the_same_port() {
    let k = Rig::new("stale", CleanupLevel::None);
    std::fs::create_dir_all(&k.dir).unwrap();
    std::fs::write(k.dir.join("api.json"), r#"{"port":1,"api":1}"#).unwrap();
    k.control.apply().unwrap();
    assert!(!k.dir.join("api.json").exists());
    let port = k.on();
    k.prefs.write().unwrap().local_api.on = false;
    k.control.apply().unwrap();
    assert_eq!(k.on(), port, "on again at once, same port");
    let (st, _) = k.post(&tone(16_000), &[]);
    assert_eq!(st, 200);
}

#[test]
fn rate_limited_after_60_a_minute() {
    let k = Rig::new("rate", CleanupLevel::None);
    let port = k.on();
    let host = format!("127.0.0.1:{port}");
    for _ in 0..60 {
        assert_eq!(
            http(
                port,
                &host,
                Some(&k.secret),
                "GET",
                "/v1/models",
                "text/plain",
                b""
            )
            .0,
            200
        );
    }
    let (st, body) = http(
        port,
        &host,
        Some(&k.secret),
        "GET",
        "/v1/models",
        "text/plain",
        b"",
    );
    assert_eq!((st, code(&body).as_str()), (429, "rate_limited"));
}

/// Contract: an OpenAI-compatible client (murmur-cloud's, the form the
/// OpenAI SDKs send: file, model, response_format, temperature, language,
/// prompt) gets the text back.
#[test]
fn an_openai_compatible_client_transcribes_through_it() {
    use murmur_cloud::{AudioFormat, CloudAdapter, CloudRequest, EncodedAudio, LiteLlmStt};
    use murmur_router::cloud::CustomCleanupConfig;
    let k = Rig::new("contract", CleanupLevel::High);
    let port = k.on();
    let stt = LiteLlmStt::new(&CustomCleanupConfig {
        base_url: format!("http://127.0.0.1:{port}/v1"),
        stt_model: "whisper-1".into(),
        ..Default::default()
    });
    let audio = EncodedAudio {
        format: AudioFormat::Wav,
        bytes: tone(16_000),
        audio_ms: 1000,
    };
    let t = stt
        .transcribe(
            &murmur_router::SecretString::new(&k.secret),
            &CloudRequest {
                audio: &audio,
                language: Some("en"),
                terms: &["Zephyrine".to_string()],
                deadline: Instant::now() + Duration::from_secs(20),
            },
        )
        .unwrap();
    assert_eq!(t.text, AI_OUT);
}

/// Voiced "speech": a 150 Hz tone with a 4 Hz syllable envelope.
fn voiced(ms: usize) -> Vec<i16> {
    (0..ms * 16)
        .map(|i| {
            let t = i as f32 / 16_000.0;
            let env = 0.6 + 0.4 * (2.0 * std::f32::consts::PI * 4.0 * t).sin();
            (8000.0 * env * (2.0 * std::f32::consts::PI * 150.0 * t).sin()) as i16
        })
        .collect()
}

/// Low room noise (deterministic).
fn quiet(ms: usize) -> Vec<i16> {
    let mut x: u32 = 12345;
    (0..ms * 16)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((x >> 16) % 61) as i16 - 30
        })
        .collect()
}

/// About 40 s: three 12 s utterances 2 s apart (one chunk each).
fn long_wav() -> Vec<u8> {
    let mut pcm = quiet(1000);
    for _ in 0..3 {
        pcm.extend(voiced(12_000));
        pcm.extend(quiet(2000));
    }
    murmur_core::audio::wav_pcm16(&pcm, 16_000)
}

/// A fake engine: chunk n is heard as "Part n.". From chunk `hold_from`
/// on (0 = never) a commit waits until `open` is set.
#[derive(Default)]
struct Parts {
    /// Commits started.
    commits: AtomicUsize,
    hold_from: usize,
    open: AtomicBool,
}

impl CoreApi for Parts {
    fn start_session(&self, _: murmur_windows::core_api::SessionConfig) -> Result<(), String> {
        Ok(())
    }
    fn push_audio(&self, _: &[i16]) {}
    fn set_context(&self, _: murmur_windows::core_api::FieldContext) {}
    fn partial(&self) -> Option<String> {
        None
    }
    fn commit(&self) -> murmur_windows::core_api::CommitResult {
        let n = self.commits.fetch_add(1, Ordering::SeqCst) + 1;
        while self.hold_from > 0 && n >= self.hold_from && !self.open.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        murmur_windows::core_api::CommitResult::text(
            murmur_windows::core_api::CommitStatus::Formatted,
            format!("Part {n}."),
            false,
        )
    }
    fn cancel(&self) {}
    fn learn_edit(&self, _: &str, _: &str) -> Vec<murmur_windows::core_api::LearnCandidate> {
        Vec::new()
    }
}

fn parts_rig(tag: &str) -> (Rig, Arc<Parts>) {
    held_rig(tag, 0)
}

fn held_rig(tag: &str, hold_from: usize) -> (Rig, Arc<Parts>) {
    let parts = Arc::new(Parts {
        hold_from,
        ..Default::default()
    });
    let k = Rig::with_core(tag, CleanupLevel::None, Some(parts.clone()));
    k.on();
    (k, parts)
}

/// A long file is cut at pauses into chunks; `stream=true` sends one delta
/// per chunk, then the whole text.
#[test]
fn stream_sends_a_delta_per_chunk_then_the_whole_text() {
    let (k, parts) = parts_rig("stream");
    let port = k.control.port().unwrap();
    let (ct, body) = form(&long_wav(), &[("stream", "true")]);
    let (st, head, body) = http_full(
        port,
        &format!("127.0.0.1:{port}"),
        Some(&k.secret),
        "POST",
        "/v1/audio/transcriptions",
        &ct,
        &body,
    );
    assert_eq!(st, 200, "{body}");
    assert!(head.contains("content-type: text/event-stream"), "{head}");
    // Chunked transfer: the events are the JSON lines after `data: `.
    let events: Vec<serde_json::Value> = body
        .lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .map(|j| serde_json::from_str(j).unwrap())
        .collect();
    let deltas: Vec<&str> = events
        .iter()
        .filter(|e| e["type"] == "transcript.text.delta")
        .map(|e| e["delta"].as_str().unwrap())
        .collect();
    assert_eq!(deltas, ["Part 1.", " Part 2.", " Part 3."], "{body}");
    let last = events.last().unwrap();
    assert_eq!(last["type"], "transcript.text.done");
    assert_eq!(last["text"], "Part 1. Part 2. Part 3.");
    assert_eq!(parts.commits.load(Ordering::SeqCst), 3);
}

#[test]
fn verbose_json_has_a_segment_per_chunk() {
    let (k, _) = parts_rig("verbose");
    let (st, body) = k.post(
        &long_wav(),
        &[("response_format", "verbose_json"), ("language", "en")],
    );
    assert_eq!(st, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["task"], "transcribe");
    assert_eq!(v["language"], "en");
    assert_eq!(v["text"], "Part 1. Part 2. Part 3.");
    assert!((v["duration"].as_f64().unwrap() - 43.0).abs() < 0.1, "{v}");
    let segs = v["segments"].as_array().unwrap();
    assert_eq!(segs.len(), 3);
    let mut prev_end = 0.0;
    for (i, s) in segs.iter().enumerate() {
        assert_eq!(s["id"], i);
        assert_eq!(s["text"], format!("Part {}.", i + 1));
        let (a, b) = (s["start"].as_f64().unwrap(), s["end"].as_f64().unwrap());
        assert!(prev_end <= a && a < b && b - a <= 30.0, "{s}");
        prev_end = b;
    }
    // Each utterance starts 14 s after the previous one.
    assert!(
        (segs[1]["start"].as_f64().unwrap() - 15.0).abs() < 0.5,
        "{v}"
    );
}

/// While the user dictates, a job waits before its next chunk (as
/// meetings do).
#[test]
fn a_job_waits_while_the_user_dictates() {
    let (k, parts) = parts_rig("yield");
    k.dictating.store(true, Ordering::SeqCst);
    let k = Arc::new(k);
    let k2 = k.clone();
    let job = std::thread::spawn(move || k2.post(&long_wav(), &[]));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(parts.commits.load(Ordering::SeqCst), 0);
    k.dictating.store(false, Ordering::SeqCst);
    let (st, body) = job.join().unwrap();
    assert_eq!(st, 200, "{body}");
    assert_eq!(parts.commits.load(Ordering::SeqCst), 3);
}

/// Sends a transcription request and returns the open connection.
fn send(k: &Rig, wav: &[u8], fields: &[(&str, &str)]) -> TcpStream {
    let port = k.control.port().unwrap();
    let (ct, body) = form(wav, fields);
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let head = format!(
        "POST /v1/audio/transcriptions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        k.secret,
        body.len()
    );
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(&body).unwrap();
    s
}

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(10), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The first delta goes out while later chunks are still running.
#[test]
fn deltas_arrive_while_the_job_still_runs() {
    let (k, parts) = held_rig("live", 3);
    let mut s = send(&k, &long_wav(), &[("stream", "true")]);
    let mut got = Vec::new();
    while !String::from_utf8_lossy(&got).contains("transcript.text.delta") {
        let mut b = [0u8; 4096];
        let n = s.read(&mut b).unwrap();
        assert!(n > 0, "closed early: {}", String::from_utf8_lossy(&got));
        got.extend_from_slice(&b[..n]);
    }
    assert!(
        !String::from_utf8_lossy(&got).contains("text.done"),
        "the last chunk is still held"
    );
    parts.open.store(true, Ordering::SeqCst);
    s.read_to_end(&mut got).unwrap();
    let all = String::from_utf8_lossy(&got);
    assert!(all.contains(r#""text":"Part 1. Part 2. Part 3.""#), "{all}");
}

/// A caller that hangs up frees the job slot once the chunk in flight
/// ends; the rest of its file is never transcribed.
#[test]
fn hanging_up_stops_the_job_and_frees_the_slot() {
    for stream in ["false", "true"] {
        let (k, parts) = held_rig(&format!("hangup-{stream}"), 1);
        let s = send(&k, &long_wav(), &[("stream", stream)]);
        wait_until("first chunk", || parts.commits.load(Ordering::SeqCst) == 1);
        drop(s);
        std::thread::sleep(Duration::from_millis(100));
        parts.open.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        let (st, body) = loop {
            let (st, body) = k.post(&tone(16_000), &[]);
            if st != 503 || t0.elapsed() > Duration::from_secs(10) {
                break (st, body);
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(st, 200, "{stream}: {body}");
        // One chunk of the dropped job, then the 1 s tone's one.
        assert_eq!(parts.commits.load(Ordering::SeqCst), 2, "{stream}");
    }
}

#[test]
fn stream_needs_json_and_a_missing_engine_is_an_http_error() {
    let (k, _) = parts_rig("stream-errors");
    let (st, body) = k.post(
        &tone(16_000),
        &[("stream", "true"), ("response_format", "text")],
    );
    assert_eq!((st, code(&body).as_str()), (400, "bad_request"));
    k.prefs.write().unwrap().developer = murmur_windows::functions::all_off();
    let (st, body) = k.post(&tone(16_000), &[("stream", "true")]);
    assert_eq!((st, code(&body).as_str()), (503, "no_engine"), "{body}");
}

/// Sends a dictate request with `body` and returns the open connection.
fn send_dictate(k: &Rig, body: &str) -> TcpStream {
    let port = k.control.port().unwrap();
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let head = format!(
        "POST /v1/murmur/dictate HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        k.secret,
        body.len()
    );
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body.as_bytes()).unwrap();
    s
}

/// The call the controller got (waits for it).
fn next_call(k: &Rig) -> Call {
    wait_until("dictate call", || !k.calls.lock().unwrap().is_empty());
    k.calls.lock().unwrap().remove(0)
}

fn read_all(mut s: TcpStream) -> String {
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

/// D205: the request reaches the controller with the key's name and the
/// fields; its answer is the response, a cancel is 409 `cancelled`.
#[test]
fn dictate_hands_the_call_to_dictation_and_returns_its_text() {
    let k = Rig::new("dictate", CleanupLevel::None);
    k.on();
    let s = send_dictate(
        &k,
        r#"{"language":"HE","stream":false,"model":"whisper-1"}"#,
    );
    let call = next_call(&k);
    assert_eq!(call.app, "tests");
    assert_eq!(call.language.as_deref(), Some("he"));
    assert!(!call.stream);
    call.reply.partial("not streamed at all");
    call.reply.done(Ok("Ship it on Friday.".into()));
    let out = read_all(s);
    assert!(out.starts_with("HTTP/1.1 200"), "{out}");
    assert!(out.ends_with(r#"{"text":"Ship it on Friday."}"#), "{out}");
    // No body at all: the user's languages, no stream.
    let s = send_dictate(&k, "");
    let call = next_call(&k);
    assert_eq!(call.language, None);
    call.reply
        .done(Err(murmur_windows::local_api::dictate::cancelled()));
    let out = read_all(s);
    assert!(out.starts_with("HTTP/1.1 409"), "{out}");
    let (_, body) = out.split_once("\r\n\r\n").unwrap();
    assert_eq!(code(body), "cancelled");
    // Bad fields never reach the controller.
    for bad in [
        r#"{"language":"english"}"#,
        r#"{"stream":"yes"}"#,
        "[1]",
        "{",
    ] {
        let out = read_all(send_dictate(&k, bad));
        assert!(out.starts_with("HTTP/1.1 400"), "{bad}: {out}");
    }
    assert!(k.calls.lock().unwrap().is_empty());
}

#[test]
fn dictate_streams_whole_words_then_the_cleaned_text() {
    let k = Rig::new("dictate-stream", CleanupLevel::None);
    k.on();
    let s = send_dictate(&k, r#"{"stream":true}"#);
    let call = next_call(&k);
    assert!(call.stream);
    call.reply.partial("ship it");
    call.reply.partial("ship it on fri");
    call.reply.done(Ok("Ship it on Friday.".into()));
    let out = read_all(s);
    let events: Vec<&str> = out
        .lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .collect();
    assert_eq!(
        events,
        [
            r#"{"delta":"ship","type":"transcript.text.delta"}"#,
            r#"{"delta":" it on","type":"transcript.text.delta"}"#,
            r#"{"text":"Ship it on Friday.","type":"transcript.text.done"}"#,
        ],
        "{out}"
    );
}

/// The caller hanging up is seen by the controller (it cancels the
/// recording on its next tick).
#[test]
fn dictate_hang_up_is_seen_as_gone() {
    for stream in [false, true] {
        let k = Rig::new(&format!("dictate-gone-{stream}"), CleanupLevel::None);
        k.on();
        let s = send_dictate(&k, &format!(r#"{{"stream":{stream}}}"#));
        let call = next_call(&k);
        assert!(!call.reply.gone());
        drop(s);
        wait_until("hang-up seen", || call.reply.gone());
    }
}

#[test]
fn dictate_needs_a_key_and_an_engine() {
    let k = Rig::new("dictate-gate", CleanupLevel::None);
    let port = k.on();
    let (st, body) = http(
        port,
        &format!("127.0.0.1:{port}"),
        None,
        "POST",
        "/v1/murmur/dictate",
        "application/json",
        b"{}",
    );
    assert_eq!((st, code(&body).as_str()), (401, "invalid_api_key"));
    k.prefs.write().unwrap().developer = murmur_windows::functions::all_off();
    let (st, body) = http(
        port,
        &format!("127.0.0.1:{port}"),
        Some(&k.secret),
        "POST",
        "/v1/murmur/dictate",
        "application/json",
        b"{}",
    );
    assert_eq!((st, code(&body).as_str()), (503, "no_engine"));
    assert!(k.calls.lock().unwrap().is_empty());
}

/// Busy while the user dictates is a real 503 with `Retry-After`, also
/// for a stream (before any event).
#[test]
fn dictate_is_busy_while_the_user_dictates() {
    let k = Rig::new("dictate-busy", CleanupLevel::None);
    let port = k.on();
    k.dictating.store(true, Ordering::SeqCst);
    for body in [r#"{"stream":true}"#, "{}"] {
        let (st, head, body) = http_full(
            port,
            &format!("127.0.0.1:{port}"),
            Some(&k.secret),
            "POST",
            "/v1/murmur/dictate",
            "application/json",
            body.as_bytes(),
        );
        assert_eq!((st, code(&body).as_str()), (503, "busy"));
        assert!(head.contains("retry-after: 2"), "{head}");
    }
    assert!(k.calls.lock().unwrap().is_empty());
}

// ------------------------------------------------------------- realtime

/// A live engine: its live text is a word per 0.5 s heard ("w1 w2 …"),
/// its commit says how much audio the turn held.
#[derive(Default)]
struct Live {
    samples: AtomicUsize,
    cancels: AtomicUsize,
    /// While set, a commit waits.
    hold: AtomicBool,
}

impl CoreApi for Live {
    fn start_session(&self, _: murmur_windows::core_api::SessionConfig) -> Result<(), String> {
        self.samples.store(0, Ordering::SeqCst);
        Ok(())
    }
    fn push_audio(&self, p: &[i16]) {
        self.samples.fetch_add(p.len(), Ordering::SeqCst);
    }
    fn set_context(&self, _: murmur_windows::core_api::FieldContext) {}
    fn partial(&self) -> Option<String> {
        let n = self.samples.load(Ordering::SeqCst) / 8000;
        (n > 0).then(|| {
            (1..=n)
                .map(|i| format!("w{i}"))
                .collect::<Vec<_>>()
                .join(" ")
        })
    }
    fn commit(&self) -> murmur_windows::core_api::CommitResult {
        while self.hold.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let s = self.samples.swap(0, Ordering::SeqCst) as f64 / 16_000.0;
        murmur_windows::core_api::CommitResult::text(
            murmur_windows::core_api::CommitStatus::Formatted,
            format!("Heard {s:.1} s."),
            false,
        )
    }
    fn cancel(&self) {
        self.samples.store(0, Ordering::SeqCst);
        self.cancels.fetch_add(1, Ordering::SeqCst);
    }
    fn learn_edit(&self, _: &str, _: &str) -> Vec<murmur_windows::core_api::LearnCandidate> {
        Vec::new()
    }
}

fn live_rig(tag: &str) -> (Rig, Arc<Live>) {
    limited_rig(tag, Limits::default())
}

fn limited_rig(tag: &str, limits: Limits) -> (Rig, Arc<Live>) {
    let live = Arc::new(Live::default());
    let k = Rig::with_limits(tag, CleanupLevel::None, Some(live.clone()), limits);
    k.on();
    (k, live)
}

type Ws = tungstenite::WebSocket<TcpStream>;

/// Opens `/v1/realtime`; `Err(status)` when the upgrade is refused.
fn connect(k: &Rig, key: &str) -> Result<Ws, u16> {
    use tungstenite::client::IntoClientRequest;
    let port = k.control.port().unwrap();
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut req = format!("ws://127.0.0.1:{port}/v1/realtime?intent=transcription")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("authorization", format!("Bearer {key}").parse().unwrap());
    match tungstenite::client(req, s) {
        Ok((ws, _)) => Ok(ws),
        Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r))) => {
            Err(r.status().as_u16())
        }
        Err(e) => panic!("{e}"),
    }
}

/// The next server event (`Null` once the socket closed).
fn next(ws: &mut Ws) -> serde_json::Value {
    loop {
        match ws.read() {
            Ok(tungstenite::Message::Text(t)) => return serde_json::from_str(&t).unwrap(),
            Ok(tungstenite::Message::Close(_)) | Err(_) => return serde_json::Value::Null,
            Ok(_) => {}
        }
    }
}

/// Events up to and including the first of type `ty`.
fn until(ws: &mut Ws, ty: &str) -> Vec<serde_json::Value> {
    let mut seen = Vec::new();
    loop {
        let e = next(ws);
        assert!(!e.is_null(), "closed before {ty}: {seen:?}");
        let done = e["type"] == ty;
        seen.push(e);
        if done {
            return seen;
        }
    }
}

fn event(ws: &mut Ws, v: serde_json::Value) {
    ws.send(tungstenite::Message::text(v.to_string())).unwrap();
}

fn append(ws: &mut Ws, pcm: &[i16]) {
    use base64::Engine as _;
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let audio = base64::engine::general_purpose::STANDARD.encode(bytes);
    event(
        ws,
        serde_json::json!({ "type": "input_audio_buffer.append", "audio": audio }),
    );
}

fn commit(ws: &mut Ws) {
    event(
        ws,
        serde_json::json!({ "type": "input_audio_buffer.commit" }),
    );
}

fn deltas(evs: &[serde_json::Value]) -> String {
    evs.iter()
        .filter(|e| e["type"] == "conversation.item.input_audio_transcription.delta")
        .map(|e| e["delta"].as_str().unwrap())
        .collect()
}

/// PCM16 at 24 kHz (OpenAI's rate) streams live deltas, then the commit's
/// final text; a second turn at 16 kHz follows it.
#[test]
fn realtime_streams_deltas_then_the_completed_text() {
    let (k, _) = live_rig("rt-stream");
    let mut ws = connect(&k, &k.secret).unwrap();
    let created = next(&mut ws);
    assert_eq!(created["type"], "session.created", "{created}");
    assert_eq!(
        created["session"]["audio"]["input"]["format"]["rate"],
        24_000
    );
    assert!(created["event_id"].is_string());
    // 1.5 s at 24 kHz in quarter seconds.
    for _ in 0..6 {
        append(&mut ws, &[500; 6000]);
    }
    let mut evs = Vec::new();
    while deltas(&evs) != "w1 w2 w3" {
        let e = next(&mut ws);
        assert!(!e.is_null(), "{evs:?}");
        evs.push(e);
    }
    let item = evs[0]["item_id"].as_str().unwrap().to_string();
    commit(&mut ws);
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    let committed = evs
        .iter()
        .find(|e| e["type"] == "input_audio_buffer.committed")
        .unwrap();
    assert_eq!(committed["item_id"], item.as_str());
    assert!(committed["previous_item_id"].is_null());
    let done = evs.last().unwrap();
    assert_eq!(
        (done["item_id"].as_str(), done["content_index"].as_u64()),
        (Some(item.as_str()), Some(0))
    );
    assert_eq!(done["transcript"], "Heard 1.5 s.");
    // Turn two: 16 kHz, a language.
    event(
        &mut ws,
        serde_json::json!({ "type": "session.update", "session": { "type": "transcription",
            "audio": { "input": { "format": { "type": "audio/pcm", "rate": 16000 },
                "transcription": { "model": "gpt-4o-transcribe", "language": "en" } } } } }),
    );
    let up = until(&mut ws, "session.updated").pop().unwrap();
    assert_eq!(up["session"]["audio"]["input"]["format"]["rate"], 16_000);
    append(&mut ws, &[500; 16_000]);
    commit(&mut ws);
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    let done = evs.last().unwrap();
    assert_eq!(done["transcript"], "Heard 1.0 s.");
    assert_ne!(done["item_id"], item.as_str());
    let committed = evs
        .iter()
        .find(|e| e["type"] == "input_audio_buffer.committed")
        .unwrap();
    assert_eq!(committed["previous_item_id"], item.as_str());
}

/// The completed text is the user's dictation output: cleaned by their AI
/// engine at a higher level.
#[test]
fn realtime_completed_text_follows_the_cleanup_level() {
    let k = Rig::new("rt-high", CleanupLevel::High);
    k.on();
    let mut ws = connect(&k, &k.secret).unwrap();
    event(
        &mut ws,
        serde_json::json!({ "type": "session.update", "session": {
            "audio": { "input": { "format": { "type": "audio/pcm", "rate": 16000 } } } } }),
    );
    let pcm: Vec<i16> = (0..16_000)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    append(&mut ws, &pcm);
    commit(&mut ws);
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    assert_eq!(evs.last().unwrap()["transcript"], AI_OUT, "{evs:?}");
    assert_eq!(k.llm.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn realtime_refuses_a_bad_key_before_the_upgrade() {
    let (k, _) = live_rig("rt-auth");
    assert_eq!(connect(&k, "mm_app_nope").err(), Some(401));
    assert_eq!(connect(&k, "").err(), Some(401));
}

#[test]
fn realtime_clear_drops_the_turn() {
    let (k, _) = live_rig("rt-clear");
    let mut ws = connect(&k, &k.secret).unwrap();
    append(&mut ws, &[500; 24_000]);
    event(
        &mut ws,
        serde_json::json!({ "type": "input_audio_buffer.clear" }),
    );
    until(&mut ws, "input_audio_buffer.cleared");
    commit(&mut ws);
    let e = until(&mut ws, "error").pop().unwrap();
    assert_eq!(e["error"]["code"], "input_audio_buffer_commit_empty");
    append(&mut ws, &[500; 12_000]);
    commit(&mut ws);
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    assert_eq!(evs.last().unwrap()["transcript"], "Heard 0.5 s.");
}

/// The user starting a dictation ends the socket with `preempted`, and
/// frees the slot.
#[test]
fn realtime_is_preempted_by_the_users_dictation() {
    let (k, live) = live_rig("rt-preempt");
    let mut ws = connect(&k, &k.secret).unwrap();
    append(&mut ws, &[500; 24_000]);
    until(&mut ws, "conversation.item.input_audio_transcription.delta");
    k.dictating.store(true, Ordering::SeqCst);
    let e = until(&mut ws, "error").pop().unwrap();
    assert_eq!(e["error"]["code"], "preempted", "{e}");
    assert!(next(&mut ws).is_null(), "closed");
    assert!(live.cancels.load(Ordering::SeqCst) >= 1);
    // While the user dictates a new socket is refused.
    assert_eq!(connect(&k, &k.secret).err(), Some(409));
    k.dictating.store(false, Ordering::SeqCst);
    let (st, body) = k.post(&tone(16_000), &[]);
    assert_eq!(st, 200, "{body}");
}

/// A socket holds the one job slot until it closes.
#[test]
fn realtime_holds_the_slot_until_the_socket_closes() {
    let (k, _) = live_rig("rt-slot");
    let mut ws = connect(&k, &k.secret).unwrap();
    assert_eq!(next(&mut ws)["type"], "session.created");
    let (st, body) = k.post(&tone(16_000), &[]);
    assert_eq!((st, code(&body).as_str()), (503, "busy"));
    assert_eq!(connect(&k, &k.secret).err(), Some(503));
    ws.close(None).unwrap();
    let _ = next(&mut ws);
    let t0 = Instant::now();
    let st = loop {
        let (st, _) = k.post(&tone(16_000), &[]);
        if st != 503 || t0.elapsed() > Duration::from_secs(10) {
            break st;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(st, 200);
}

/// Raw bytes as one append (`append` with an odd byte count allowed).
fn append_bytes(ws: &mut Ws, bytes: &[u8]) {
    use base64::Engine as _;
    let audio = base64::engine::general_purpose::STANDARD.encode(bytes);
    event(
        ws,
        serde_json::json!({ "type": "input_audio_buffer.append", "audio": audio }),
    );
}

/// An odd byte waits for the next append; a new rate starts with the next
/// turn.
#[test]
fn realtime_carries_an_odd_byte_and_changes_rate_between_turns() {
    let (k, _) = live_rig("rt-odd");
    let mut ws = connect(&k, &k.secret).unwrap();
    event(
        &mut ws,
        serde_json::json!({ "type": "session.update", "session": {
            "audio": { "input": { "format": { "type": "audio/pcm", "rate": 16000 } } } } }),
    );
    until(&mut ws, "session.updated");
    // 16000 samples as 16001 + 15999 bytes.
    let bytes: Vec<u8> = [500i16; 16_000]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    append_bytes(&mut ws, &bytes[..16_001]);
    // Mid-turn: this rate is for the next turn.
    event(
        &mut ws,
        serde_json::json!({ "type": "session.update", "session": {
            "audio": { "input": { "format": { "type": "audio/pcm", "rate": 24000 } } } } }),
    );
    append_bytes(&mut ws, &bytes[16_001..]);
    commit(&mut ws);
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    assert_eq!(evs.last().unwrap()["transcript"], "Heard 1.0 s.");
    append(&mut ws, &[500; 24_000]);
    commit(&mut ws);
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    assert_eq!(evs.last().unwrap()["transcript"], "Heard 1.0 s.");
}

/// While the engine is busy the socket stops being read: a caller that
/// keeps sending is pushed back by TCP instead of filling memory, and
/// nothing it sent is lost.
#[test]
fn realtime_pushes_back_while_the_engine_is_busy() {
    let (k, live) = live_rig("rt-queue");
    let mut ws = connect(&k, &k.secret).unwrap();
    event(
        &mut ws,
        serde_json::json!({ "type": "session.update", "session": {
            "audio": { "input": { "format": { "type": "audio/pcm", "rate": 16000 } } } } }),
    );
    append(&mut ws, &[500; 16_000]);
    live.hold.store(true, Ordering::SeqCst);
    commit(&mut ws);
    until(&mut ws, "input_audio_buffer.committed");
    // 100 appends of 9.4 s each (500 KB of base64): far over the queue and
    // the socket buffers.
    const N: usize = 100;
    const S: usize = 150_000;
    let sent = Arc::new(AtomicUsize::new(0));
    let s2 = sent.clone();
    let writer = std::thread::spawn(move || {
        for _ in 0..N {
            append(&mut ws, &[500; S]);
            s2.fetch_add(1, Ordering::SeqCst);
        }
        ws
    });
    std::thread::sleep(Duration::from_millis(1500));
    let stalled = sent.load(Ordering::SeqCst);
    assert!(stalled < N, "the caller was never pushed back");
    live.hold.store(false, Ordering::SeqCst);
    let mut ws = writer.join().unwrap();
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    assert_eq!(evs.last().unwrap()["transcript"], "Heard 1.0 s.");
    commit(&mut ws);
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    let want = format!("Heard {:.1} s.", (N * S) as f64 / 16_000.0);
    assert_eq!(evs.last().unwrap()["transcript"], want.as_str());
}

/// Pings don't keep a socket open, a long commit isn't idleness, and every
/// socket ends at the session limit. Every send happens well before the
/// limit that closes the socket: a send after the close fails on Windows.
#[test]
fn realtime_idle_and_session_limits() {
    let limits = Limits {
        idle: Duration::from_millis(800),
        session: Duration::from_millis(2500),
    };
    let (k, live) = limited_rig("rt-limits", limits);
    let opened = Instant::now();
    let mut ws = connect(&k, &k.secret).unwrap();
    for _ in 0..5 {
        ws.send(tungstenite::Message::Ping(vec![1].into())).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    let e = until(&mut ws, "error").pop().unwrap();
    assert_eq!(e["error"]["code"], "idle_timeout", "{e}");
    // 800 ms after opening; pings resetting it would make it 1200+.
    assert!(
        opened.elapsed() < Duration::from_millis(1150),
        "{:?}",
        opened.elapsed()
    );
    assert!(next(&mut ws).is_null(), "closed");
    // The slot frees once the socket's worker ends.
    let t0 = Instant::now();
    let mut ws = loop {
        match connect(&k, &k.secret) {
            Ok(ws) => break ws,
            Err(503) if t0.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(st) => panic!("{st}"),
        }
    };
    let opened = Instant::now();
    append(&mut ws, &[500; 24_000]);
    live.hold.store(true, Ordering::SeqCst);
    commit(&mut ws);
    let l2 = live.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1000));
        l2.hold.store(false, Ordering::SeqCst);
    });
    let evs = until(
        &mut ws,
        "conversation.item.input_audio_transcription.completed",
    );
    assert_eq!(evs.last().unwrap()["transcript"], "Heard 1.0 s.");
    // Audio keeps it from idling past 800 ms, not past the session limit:
    // the last append at 1.9 s would idle out at 2.7 s, the session ends
    // at 2.5 s.
    while opened.elapsed() < Duration::from_millis(1900) {
        append(&mut ws, &[500; 2400]);
        std::thread::sleep(Duration::from_millis(100));
    }
    let e = until(&mut ws, "error").pop().unwrap();
    assert_eq!(e["error"]["code"], "session_expired", "{e}");
    assert!(next(&mut ws).is_null(), "closed");
    assert!(opened.elapsed() >= Duration::from_millis(2400));
}

/// Turning the API off or removing the socket's key ends it.
#[test]
fn realtime_ends_when_the_api_goes_off_or_its_key_is_removed() {
    let (k, _) = live_rig("rt-revoke");
    let mut ws = connect(&k, &k.secret).unwrap();
    assert_eq!(next(&mut ws)["type"], "session.created");
    k.prefs.write().unwrap().local_api.on = false;
    let e = until(&mut ws, "error").pop().unwrap();
    assert_eq!(e["error"]["code"], "api_off");
    assert!(next(&mut ws).is_null(), "closed");
    k.prefs.write().unwrap().local_api.on = true;
    let t0 = Instant::now();
    let mut ws = loop {
        match connect(&k, &k.secret) {
            Ok(ws) => break ws,
            Err(503) if t0.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(st) => panic!("{st}"),
        }
    };
    assert_eq!(next(&mut ws)["type"], "session.created");
    let id = k.keys.lock().unwrap().views()[0].id.clone();
    k.keys.lock().unwrap().remove(&id).unwrap();
    let e = until(&mut ws, "error").pop().unwrap();
    assert_eq!(e["error"]["code"], "invalid_api_key");
    assert!(next(&mut ws).is_null(), "closed");
}
