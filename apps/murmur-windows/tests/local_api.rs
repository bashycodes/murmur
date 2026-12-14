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
        let builds = Arc::new(AtomicUsize::new(0));
        let b2 = builds.clone();
        let dir =
            std::env::temp_dir().join(format!("murmur-local-api-{tag}-{}", std::process::id()));
        let control = Control::new(
            Arc::new(Shared {
                engine: Arc::new(move || {
                    b2.fetch_add(1, Ordering::SeqCst);
                    Ok(core.clone())
                }),
                prefs: prefs.clone(),
                keys: Arc::new(Mutex::new(keys)),
            }),
            dir.join("api.json"),
        );
        Rig {
            control,
            prefs,
            llm,
            builds,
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
    let body = out
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default();
    (status, body)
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
    let (st, body) = k.post(&tone(16_000), &[]);
    assert_eq!((st, code(&body).as_str()), (503, "busy"));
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
