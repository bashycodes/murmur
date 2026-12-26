//! D36: who cleans a dictation is decided by the cleanup order
//! {local, server, cloud}, independent of the STT route. A real `MurmurCore`
//! (MockAsr + fake on-device LLM) is the local route; a fake remote backend
//! is the server (STT sessions and text-only `clean`); a fake OpenRouter
//! cleaner is the cloud.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use murmur_core::asr::{AbortFlag, MockAsr};
use murmur_core::cleanup::{CleanError, CleanPrompt, CleanRequest, CleanTask, Cleaner};
use murmur_core::config::CleanupLevel;
use murmur_core::MurmurCore;
use murmur_protocol::{
    Cleaned, HelloOk, ServerModel, ServerModels, FEATURE_CLEAN, FEATURE_SUMMARY,
    FEATURE_SUMMARY_CONTEXT, FEATURE_SUMMARY_PROMPT, FEATURE_TRANSLATE, FEATURE_TTS,
};
use murmur_router::*;

const KEY: &str = "sk-or-LEAKCHECK-d36-0123456789";
const IN: &str = "the demo is on thursday right";
const LOCAL_OUT: &str = "The demo is on Thursday right?";
const SERVER_OUT: &str = "The demo is on Thursday, right.";
const CLOUD_OUT: &str = "The demo is on Thursday, right?";
/// What the server's own session pipeline returns when it cleaned.
const SESSION_OUT: &str = "server cleaned text";

/// Fake on-device LLM; `fail` makes it error.
struct Local {
    calls: AtomicUsize,
    fail: Mutex<bool>,
    seen: Mutex<Vec<CleanPrompt>>,
}
impl Cleaner for Local {
    fn clean(&self, p: &CleanPrompt, _d: Instant) -> Result<String, CleanError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen.lock().unwrap().push(p.clone());
        if *self.fail.lock().unwrap() {
            return Err(CleanError::Backend("llm_crashed".into()));
        }
        Ok(LOCAL_OUT.into())
    }
}

/// Fake OpenRouter cleaner.
struct Cloud {
    calls: AtomicUsize,
    seen: Mutex<Vec<CleanPrompt>>,
}
impl Cleaner for Cloud {
    fn clean(&self, p: &CleanPrompt, d: Instant) -> Result<String, CleanError> {
        self.clean_metered(p, d, &AbortFlag::default()).0
    }
    fn engine(&self) -> &'static str {
        "cloud"
    }
    fn estimate_cost_usd(&self, _p: &CleanPrompt) -> Option<f64> {
        Some(0.001)
    }
    fn clean_metered(
        &self,
        p: &CleanPrompt,
        _d: Instant,
        _c: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen.lock().unwrap().push(p.clone());
        (Ok(CLOUD_OUT.into()), CleanUsage::default())
    }
}

/// How the fake server answers.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Text,
    Error(&'static str),
    Disconnected,
    /// Locked out, with the server's `Retry-After`.
    Throttled(u64),
}

/// Fake murmur-server: records the session configs it got and the text
/// cleanup requests; its session result is "cleaned" unless the client
/// asked it to skip the LLM (or it has no LLM).
struct Server {
    llm: Mutex<bool>,
    /// Advertises D53's `summary` with `clean` (a newer server).
    summary: Mutex<bool>,
    /// Advertises D216's `summary_prompt` (a newer server).
    summary_prompt: Mutex<bool>,
    /// Advertises D221's `summary_context` (a newer server).
    summary_context: Mutex<bool>,
    /// Advertises D90's `translate` with `clean` (a newer server).
    translate: Mutex<bool>,
    /// D98: the models its hello names (empty: an older server).
    models: Mutex<ServerModels>,
    /// D121: `hello_ok.ai_server`.
    ai_server: Mutex<String>,
    /// D137: advertises `tts` (Read aloud).
    tts: Mutex<bool>,
    hello_known: Mutex<bool>,
    /// `Some(llm)`: the hello of an older connection, still cached until
    /// the next connection (`warm`, `clean`, a session) renews it.
    old_hello: Mutex<Option<bool>>,
    warms: AtomicUsize,
    /// `warm` waits while this is set.
    hold_warm: AtomicBool,
    /// The next hello read lets a held `warm` finish before it returns.
    late_hello: AtomicBool,
    commit_fails: Mutex<bool>,
    answer: Mutex<Answer>,
    starts: Mutex<Vec<CleanupLevel>>,
    /// Each session's `llm_skip_clean`.
    skips: Mutex<Vec<bool>>,
    cleans: Mutex<Vec<CleanRequest>>,
}

impl Server {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            llm: Mutex::new(true),
            summary: Mutex::new(true),
            summary_prompt: Mutex::new(true),
            summary_context: Mutex::new(true),
            translate: Mutex::new(true),
            models: Mutex::new(ServerModels::default()),
            ai_server: Mutex::new(String::new()),
            tts: Mutex::new(false),
            hello_known: Mutex::new(true),
            old_hello: Mutex::new(None),
            warms: AtomicUsize::new(0),
            hold_warm: AtomicBool::new(false),
            late_hello: AtomicBool::new(false),
            commit_fails: Mutex::new(false),
            answer: Mutex::new(Answer::Text),
            starts: Mutex::new(Vec::new()),
            skips: Mutex::new(Vec::new()),
            cleans: Mutex::new(Vec::new()),
        })
    }
    fn cleans(&self) -> usize {
        self.cleans.lock().unwrap().len()
    }
    fn levels(&self) -> Vec<CleanupLevel> {
        self.starts.lock().unwrap().clone()
    }
    fn warms(&self) -> usize {
        self.warms.load(Ordering::SeqCst)
    }
    /// A new connection: its hello is the server's current one.
    fn connected(&self) {
        *self.old_hello.lock().unwrap() = None;
    }
}

fn result(status: &str, final_text: &str, llm: bool) -> CommitResult {
    let mut v = serde_json::json!({
        "status": status, "asr_text": IN, "final_text": final_text, "language": "en",
        "timings": {"audio_ms":300,"asr_ms":10,"llm_ms":0,"postprocess_ms":0,"total_ms":10,"dropped_samples":0},
        "press_enter": false, "fallback_reason": null, "truncated": false, "error": null,
    });
    if llm {
        v["llm"] = serde_json::json!({"engine": "local", "model": "server-llm"});
    }
    serde_json::from_value(v).unwrap()
}

impl Backend for Server {
    fn kind(&self) -> EngineKind {
        EngineKind::Remote
    }
    fn ready(&self) -> bool {
        true
    }
    fn start_session(&self, c: &SessionConfig) -> Result<StartInfo, BackendError> {
        self.connected();
        self.starts.lock().unwrap().push(c.cleanup_level);
        self.skips.lock().unwrap().push(c.llm_skip_clean);
        Ok(StartInfo::default())
    }
    fn push_audio(&self, _p: &[i16]) -> bool {
        true
    }
    fn set_context(&self, _c: &FieldContext) {}
    fn partial(&self) -> Option<String> {
        None
    }
    fn commit(&self, _d: Instant) -> Result<CommitResult, BackendError> {
        if *self.commit_fails.lock().unwrap() {
            return Err(BackendError::new(Failure::Disconnected, "gone"));
        }
        let level = *self.starts.lock().unwrap().last().unwrap();
        Ok(
            if level == CleanupLevel::None || !*self.llm.lock().unwrap() {
                result("RAW_TRANSCRIPT", "The demo is on thursday right.", false)
            } else {
                result("FORMATTED", SESSION_OUT, true)
            },
        )
    }
    fn cancel(&self) {}
    fn probe(&self) -> HealthReport {
        HealthReport::default()
    }
    fn warm(&self) -> Result<(), BackendError> {
        self.warms.fetch_add(1, Ordering::SeqCst);
        while self.hold_warm.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.connected();
        Ok(())
    }
    fn server_hello(&self) -> Option<HelloOk> {
        let old = *self.old_hello.lock().unwrap();
        let llm = old.unwrap_or(*self.llm.lock().unwrap());
        if self.late_hello.swap(false, Ordering::SeqCst) {
            self.hold_warm.store(false, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(50));
        }
        self.hello_known.lock().unwrap().then(|| HelloOk {
            llm,
            // The build with the AI model is the newer one.
            server: if llm {
                "murmur-server 0.12.0"
            } else {
                "murmur-server 0.11.0"
            }
            .into(),
            features: match (llm, *self.summary.lock().unwrap()) {
                (true, true) => vec![FEATURE_CLEAN.into(), FEATURE_SUMMARY.into()],
                (true, false) => vec![FEATURE_CLEAN.into()],
                _ => Vec::new(),
            }
            .into_iter()
            .chain((llm && *self.translate.lock().unwrap()).then(|| FEATURE_TRANSLATE.into()))
            .chain((*self.summary_prompt.lock().unwrap()).then(|| FEATURE_SUMMARY_PROMPT.into()))
            .chain((*self.summary_context.lock().unwrap()).then(|| FEATURE_SUMMARY_CONTEXT.into()))
            .chain(self.tts.lock().unwrap().then(|| FEATURE_TTS.into()))
            .collect(),
            models: Box::new(self.models.lock().unwrap().clone()),
            ai_server: self.ai_server.lock().unwrap().clone(),
            ..Default::default()
        })
    }
    fn clean_text(&self, req: &CleanRequest, _d: Instant) -> Result<Cleaned, BackendError> {
        self.connected();
        self.cleans.lock().unwrap().push(req.clone());
        if !*self.llm.lock().unwrap() {
            return Ok(Cleaned {
                error: Some("no_llm".into()),
                ..Default::default()
            });
        }
        // murmur-remote's refusal of a translation to an older server.
        if req.task == CleanTask::Translate {
            if !*self.translate.lock().unwrap() {
                return Ok(Cleaned {
                    error: Some("no_translate".into()),
                    ..Default::default()
                });
            }
        }
        // And of a question about a meeting (D229): older than that one here.
        else if req.task.is_question() {
            return Ok(Cleaned {
                error: Some("no_question".into()),
                ..Default::default()
            });
        }
        // murmur-remote's refusal of a meeting task to an older server.
        else if !req.task.is_cleanup() && !*self.summary.lock().unwrap() {
            return Ok(Cleaned {
                error: Some("no_summary".into()),
                ..Default::default()
            });
        }
        match *self.answer.lock().unwrap() {
            Answer::Text => Ok(Cleaned {
                text: Some(SERVER_OUT.into()),
                model: Some("server-llm".into()),
                ..Default::default()
            }),
            Answer::Error(e) => Ok(Cleaned {
                error: Some(e.into()),
                ..Default::default()
            }),
            Answer::Disconnected => Err(BackendError::new(Failure::Disconnected, "gone")),
            Answer::Throttled(s) => Err(BackendError::throttled(Some(s))),
        }
    }
}

fn consented() -> OpenRouterConfig {
    let mut o = OpenRouterConfig::default();
    o.cleanup.consent_host = "openrouter.ai".into();
    o.cleanup.consent_at_ms = 1_792_540_900_000;
    o
}

/// Client STT route, server configured (cleanup only), cloud cleanup
/// allowed and consented; `order` = the cleanup order.
fn cfg(order: &[CleanupRoute]) -> RouterConfig {
    RouterConfig {
        allow_server: false,
        allow_client: true,
        server: ServerConfig {
            host: "100.64.0.10".into(),
            token: "0123456789abcdef".into(),
            ..Default::default()
        },
        allow_cloud_cleanup: true,
        cleanup_order: order.to_vec(),
        cloud: CloudConfig {
            openrouter: consented(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// `cfg` with the server as the STT route (D171: its one engine).
fn server_stt(order: &[CleanupRoute]) -> RouterConfig {
    let mut c = cfg(order);
    c.allow_server = true;
    c.order = vec![Route::Server, Route::Client];
    c
}

struct Rig {
    router: Router,
    local: Arc<Local>,
    server: Arc<Server>,
    cloud: Arc<Cloud>,
}

impl Rig {
    fn local_calls(&self) -> usize {
        self.local.calls.load(Ordering::SeqCst)
    }
    fn cloud_calls(&self) -> usize {
        self.cloud.calls.load(Ordering::SeqCst)
    }
}

fn rig_with(c: RouterConfig, local_llm: bool) -> Rig {
    rig_heard(c, local_llm, IN)
}

/// `rig_with` whose speech model hears `heard`.
fn rig_heard(c: RouterConfig, local_llm: bool, heard: &str) -> Rig {
    let local = Arc::new(Local {
        calls: AtomicUsize::new(0),
        fail: Mutex::new(false),
        seen: Mutex::default(),
    });
    let core = MurmurCore::from_engines(
        Arc::new(MockAsr::new(heard)),
        local_llm.then(|| local.clone() as Arc<dyn Cleaner>),
    );
    let server = Server::new();
    let cloud = Arc::new(Cloud {
        calls: AtomicUsize::new(0),
        seen: Mutex::new(Vec::new()),
    });
    let (s2, c2) = (server.clone(), cloud.clone());
    let router = Router::new(
        c,
        Some(Arc::new(core) as Arc<dyn Backend>),
        Some(Box::new(move |_s: &ServerConfig| {
            s2.clone() as Arc<dyn Backend>
        })),
    )
    .with_cleanup_factory(Box::new(move |_o, _k| c2.clone() as Arc<dyn Cleaner>));
    router.set_cloud_key("openrouter", Some(SecretString::new(KEY)));
    Rig {
        router,
        local,
        server,
        cloud,
    }
}

fn rig(c: RouterConfig) -> Rig {
    rig_with(c, true)
}

/// A fake clock for the "no clean" expiry.
#[derive(Clone)]
struct FakeClock(Arc<Mutex<Instant>>);
impl FakeClock {
    fn advance(&self, s: u64) {
        *self.0.lock().unwrap() += Duration::from_secs(s);
    }
}

/// `rig_with` on a fake clock; no local LLM.
fn clocked(c: RouterConfig) -> (Rig, FakeClock) {
    let clock = FakeClock(Arc::new(Mutex::new(Instant::now())));
    let k = rig_with(c, false);
    let c2 = clock.clone();
    let router = k.router.with_clock(Arc::new(move || *c2.0.lock().unwrap()));
    (Rig { router, ..k }, clock)
}

/// The status once the background re-probe settled.
fn settled_llm(r: &Router) -> Option<bool> {
    for _ in 0..200 {
        if let Some(v) = r.cleanup_status().server_llm {
            return Some(v);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

fn session() -> SessionConfig {
    SessionConfig {
        llm_skip_clean: false,
        dictionary: serde_json::from_value(serde_json::json!([
            {"word": "zephyr", "replacement": "Zephyr"}
        ]))
        .unwrap(),
        ..Default::default()
    }
}

fn dictate(r: &Router) -> CommitResult {
    r.start_session(session()).unwrap();
    r.set_context(FieldContext {
        before: "Hi team, ".into(),
        ..Default::default()
    });
    let pcm: Vec<i16> = (0..300 * 16)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    assert!(r.push_audio(&pcm));
    r.commit()
}

fn has(r: &CommitResult, s: &str) -> bool {
    r.final_text.to_lowercase().contains(&s.to_lowercase())
}

use CleanupRoute::{Cloud as C, Local as L, Server as S};

// ---- config ----------------------------------------------------------------

#[test]
fn empty_order_means_local_then_server() {
    let k = rig(cfg(&[]));
    assert_eq!(k.router.cleanup_status().order, vec![L, S]);
    let c: RouterConfig = serde_json::from_str(r#"{"cleanup_order":["server","local"]}"#).unwrap();
    assert_eq!(c.cleanup_order, vec![S, L]);
    let mut dup = cfg(&[S, L, S]);
    assert!(dup.validate().is_err());
    dup.cleanup_order = vec![S, L, C];
    assert!(dup.validate().is_ok());
}

#[test]
fn empty_order_keeps_pre_d36_behaviour() {
    // On-device dictation without a local LLM: the server is not asked.
    let k = rig_with(cfg(&[]), false);
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::RawTranscript, "{r:?}");
    assert_eq!((k.server.cleans(), r.fallback_reason), (0, None));
    // Server dictation: the server cleans it, even with a local LLM.
    let k = rig(server_stt(&[]));
    let r = dictate(&k.router);
    assert_eq!(r.final_text, SESSION_OUT, "{r:?}");
    assert_eq!(k.server.levels(), vec![session().cleanup_level]);
    assert_eq!((k.local_calls(), k.server.cleans()), (0, 0));
}

#[test]
fn status_reports_server_llm_and_circuit() {
    let k = rig(cfg(&[L, S, C]));
    let st = k.router.cleanup_status();
    assert_eq!(st.server_llm, Some(true));
    assert!(st.server_circuit.is_some_and(|c| !c.open));
    // Not in the order: no server status.
    let k = rig(cfg(&[L, C]));
    let st = k.router.cleanup_status();
    assert_eq!((st.server_llm, st.server_circuit), (None, None));
}

/// D98: the status names the server's cleanup model by its title, else its
/// id; an older server's hello names none.
#[test]
fn status_names_the_server_cleanup_model() {
    let k = rig(cfg(&[L, S, C]));
    assert_eq!(k.router.cleanup_status().server_llm_model, None);
    let named = |id: &str, title: &str| ServerModels {
        cleanup: Some(ServerModel {
            id: id.into(),
            title: title.into(),
        }),
        ..Default::default()
    };
    *k.server.models.lock().unwrap() = named("qwen-1.5b", "Qwen 2.5 1.5B (cleanup)");
    assert_eq!(
        k.router.cleanup_status().server_llm_model.as_deref(),
        Some("Qwen 2.5 1.5B (cleanup)")
    );
    *k.server.models.lock().unwrap() = named("qwen-1.5b", "");
    assert_eq!(
        k.router.cleanup_status().server_llm_model.as_deref(),
        Some("qwen-1.5b")
    );
}

/// D137: the Read aloud voices come from the server's hello, only when it
/// lists `tts`.
#[test]
fn server_voices_need_the_tts_feature() {
    let k = rig(cfg(&[L, S, C]));
    *k.server.models.lock().unwrap() = ServerModels {
        voices: vec!["F1".into(), "M1".into()],
        voice_languages: vec!["en".into()],
        ..Default::default()
    };
    assert!(
        k.router.server_tts_voices().names.is_empty(),
        "no tts feature"
    );
    *k.server.tts.lock().unwrap() = true;
    let v = k.router.server_tts_voices();
    assert_eq!(
        (v.names, v.languages),
        (vec!["F1".into(), "M1".into()], vec!["en".to_string()])
    );
}

/// D121: the status carries the AI server the server recommends; none
/// when its hello names none.
#[test]
fn status_carries_the_recommended_ai_server() {
    let k = rig(cfg(&[L, S, C]));
    assert_eq!(k.router.cleanup_status().server_ai_url, None);
    *k.server.ai_server.lock().unwrap() = "http://ai.example.lan:4000".into();
    assert_eq!(
        k.router.cleanup_status().server_ai_url.as_deref(),
        Some("http://ai.example.lan:4000")
    );
}

// ---- client STT ------------------------------------------------------------

#[test]
fn local_first_with_a_local_llm_never_asks_the_server() {
    let k = rig(cfg(&[L, S, C]));
    let r = dictate(&k.router);
    assert!(has(&r, LOCAL_OUT), "{r:?}");
    assert_eq!(
        (k.local_calls(), k.server.cleans(), k.cloud_calls()),
        (1, 0, 0)
    );
}

#[test]
fn no_local_llm_falls_to_the_server_with_the_full_request() {
    let k = rig_with(cfg(&[L, S, C]), false);
    let r = dictate(&k.router);
    assert!(has(&r, SERVER_OUT), "{r:?}");
    assert_eq!((k.server.cleans(), k.cloud_calls()), (1, 0));
    let rt = r.route.unwrap();
    assert_eq!(rt.llm_engine.as_deref(), Some("server"));
    let req = k.server.cleans.lock().unwrap()[0].clone();
    // The user's own machine sees what the on-device LLM would.
    assert_eq!(req.ctx.before, "Hi team, ");
    assert_eq!(req.dictionary.entries.len(), 1);
    assert!(req.timeout_ms > 0 && req.timeout_ms <= session().llm_timeout_ms);
    assert!(!req.text.is_empty());
}

#[test]
fn server_first_cleans_before_the_local_llm() {
    let k = rig(cfg(&[S, L, C]));
    let r = dictate(&k.router);
    assert!(has(&r, SERVER_OUT), "{r:?}");
    assert_eq!((k.local_calls(), k.server.cleans()), (0, 1));
}

#[test]
fn local_failure_does_not_fall_back_to_the_server() {
    // D167: one engine per function; its failure is final.
    let k = rig(cfg(&[L, S]));
    *k.local.fail.lock().unwrap() = true;
    let r = dictate(&k.router);
    assert!(!has(&r, SERVER_OUT), "{r:?}");
    assert_eq!(r.fallback_reason.as_deref(), Some("llm_error: llm_crashed"));
    assert_eq!(
        r.fallback_engine.as_deref(),
        Some("local"),
        "names the engine"
    );
    assert_eq!((k.local_calls(), k.server.cleans()), (1, 0));
}

#[test]
fn server_without_llm_is_skipped_without_a_request() {
    let k = rig_with(cfg(&[S, C]), false);
    *k.server.llm.lock().unwrap() = false;
    let r = dictate(&k.router);
    assert!(has(&r, CLOUD_OUT), "{r:?}");
    assert_eq!((k.server.cleans(), k.cloud_calls()), (0, 1));
    assert_eq!(k.router.cleanup_status().server_llm, Some(false));
}

#[test]
fn server_refusal_is_final() {
    for e in ["no_llm", "busy", "llm_timeout", "llm_error: backend"] {
        let k = rig(cfg(&[S, L]));
        *k.server.answer.lock().unwrap() = Answer::Error(e);
        let r = dictate(&k.router);
        assert!(!has(&r, LOCAL_OUT), "{e}: {r:?}");
        assert!(r.fallback_reason.is_some(), "{e}: {r:?}");
        assert_eq!((k.server.cleans(), k.local_calls()), (1, 0), "{e}");
    }
}

#[test]
fn unreachable_server_opens_its_circuit() {
    let k = rig(cfg(&[S, L]));
    *k.server.answer.lock().unwrap() = Answer::Disconnected;
    let r = dictate(&k.router);
    assert!(!has(&r, LOCAL_OUT), "{r:?}");
    assert!(r.fallback_reason.is_some(), "{r:?}");
    let c = k.router.cleanup_status().server_circuit.unwrap();
    assert!(c.open, "{c:?}");
    // Open circuit: the next dictation does not wait for the server, and
    // the on-device model still doesn't step in (D167).
    assert!(!has(&dictate(&k.router), LOCAL_OUT));
    assert_eq!((k.server.cleans(), k.local_calls()), (1, 0));
    k.router.reset_circuit();
    *k.server.answer.lock().unwrap() = Answer::Text;
    assert!(has(&dictate(&k.router), SERVER_OUT));
}

/// The app stopped the call (a dictation needs the engine, Esc). The server
/// is never told, so an error is its own.
#[test]
fn a_server_error_after_a_stop_opens_its_circuit() {
    for (answer, reason, at_least_ms) in [
        (Answer::Disconnected, "disconnected", 1),
        (Answer::Throttled(600), "throttled", 590_000),
    ] {
        let k = rig(cfg(&[S]));
        *k.server.answer.lock().unwrap() = answer;
        let cl = k.router.cleanup_cleaner(None).unwrap();
        let req = CleanRequest {
            text: IN.into(),
            ..Default::default()
        };
        let p = req.prompt_for(cl.prompt_scope());
        let stopped = AbortFlag(Some(Arc::new(true.into())));
        let later = Instant::now() + Duration::from_secs(5);
        assert!(cl.clean_cancellable(&p, later, &stopped).is_err());
        assert_eq!(k.server.cleans(), 1);
        let c = k.router.cleanup_status().server_circuit.unwrap();
        assert_eq!((c.open, c.reason.as_deref()), (true, Some(reason)));
        assert!(c.retry_in_ms.unwrap() >= at_least_ms, "{c:?}");
    }
}

#[test]
fn unreachable_server_is_not_followed_by_the_cloud() {
    // Phone AI off, order local → server → cloud (the default), server
    // unreachable. D167: the server is AI cleanup's engine, so its failure
    // is final (the cloud is never asked). D43: a tidy dictation is still
    // sent to the server, never skipped as "already clean".
    let heard = CLOUD_OUT;
    let k = rig_heard(cfg(&[L, S, C]), false, heard);
    *k.server.answer.lock().unwrap() = Answer::Disconnected;
    let go = |k: &Rig, llm_skip_clean: bool| {
        k.router
            .start_session(SessionConfig {
                llm_skip_clean,
                ..session()
            })
            .unwrap();
        let pcm: Vec<i16> = (0..300 * 16)
            .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
            .collect();
        assert!(k.router.push_audio(&pcm));
        k.router.commit()
    };
    let r = go(&k, true);
    assert_ne!(
        r.fallback_reason.as_deref(),
        Some("llm_skipped_clean"),
        "{r:?}"
    );
    assert_eq!(r.status, CommitStatus::RawTranscript, "{r:?}");
    assert_eq!((k.server.cleans(), k.cloud_calls()), (1, 0), "{r:?}");
    assert!(k.router.cleanup_status().server_circuit.unwrap().open);
    let r = go(&k, true);
    assert!(r.fallback_reason.is_some(), "{r:?}");
    assert_eq!(k.server.cleans(), 1, "open circuit: not asked again");
    assert_eq!(k.cloud_calls(), 0, "{r:?}");
}

#[test]
fn server_not_in_the_order_is_never_asked() {
    let k = rig_with(cfg(&[L, C]), false);
    let r = dictate(&k.router);
    assert!(has(&r, CLOUD_OUT), "{r:?}");
    assert_eq!(k.server.cleans(), 0);
}

#[test]
fn local_left_out_of_the_order_is_never_used() {
    let k = rig(cfg(&[C]));
    assert!(has(&dictate(&k.router), CLOUD_OUT));
    // Nothing enabled at all: deterministic cleanup only.
    let mut c = cfg(&[C]);
    c.allow_cloud_cleanup = false;
    let k = rig(c);
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::RawTranscript, "{r:?}");
    assert_eq!(r.fallback_reason, None, "switched off, not a failure");
    assert_eq!(
        (k.local_calls(), k.cloud_calls(), k.server.cleans()),
        (0, 0, 0)
    );
}

#[test]
fn cloud_as_the_engine_gets_the_raw_transcript() {
    // D30 with D167: the cloud first in the order (phone model loaded, so
    // set up too) cleans the raw transcript, a tidy one included (no
    // "already clean" skip), and alone.
    let heard = CLOUD_OUT;
    let k = rig_heard(cfg(&[C, L, S]), true, heard);
    k.router
        .start_session(SessionConfig {
            llm_skip_clean: true,
            ..session()
        })
        .unwrap();
    let pcm: Vec<i16> = (0..300 * 16)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    assert!(k.router.push_audio(&pcm));
    let r = k.router.commit();
    assert_eq!(r.cleanup_route.as_deref(), Some("cloud"), "{r:?}");
    assert_eq!(
        (k.cloud_calls(), k.local_calls(), k.server.cleans()),
        (1, 0, 0)
    );
    let seen = k.cloud.seen.lock().unwrap().last().unwrap().clone();
    assert_eq!(seen.transcript, heard, "raw transcript in");
}

#[test]
fn cloud_refusal_is_not_followed_by_the_server() {
    let mut c = cfg(&[C, S, L]);
    // No consent: the gate refuses fast, and nothing else is tried (D167).
    c.cloud.openrouter.cleanup.consent_at_ms = 0;
    let k = rig(c);
    let r = dictate(&k.router);
    assert!(!has(&r, SERVER_OUT), "{r:?}");
    assert!(r.fallback_reason.is_some(), "{r:?}");
    assert_eq!(
        (k.cloud_calls(), k.server.cleans(), k.local_calls()),
        (0, 0, 0)
    );
}

#[test]
fn command_mode_never_uses_the_server() {
    let k = rig(cfg(&[S]));
    assert!(k.router.command_cleaner(None).is_none());
}

// ---- server STT ------------------------------------------------------------

#[test]
fn server_first_is_one_pass() {
    let k = rig_with(server_stt(&[S, L, C]), false);
    let r = dictate(&k.router);
    assert_eq!(r.final_text, SESSION_OUT, "{r:?}");
    assert_eq!(k.server.levels(), vec![session().cleanup_level]);
    assert_eq!(k.server.cleans(), 0);
    // D43: the server cleaning its own session never skips tidy text.
    let k2 = rig_with(server_stt(&[S, L, C]), false);
    k2.router
        .start_session(SessionConfig {
            llm_skip_clean: true,
            ..session()
        })
        .unwrap();
    k2.router.cancel();
    assert_eq!(*k2.server.skips.lock().unwrap(), vec![false]);
    let rt = r.route.unwrap();
    assert_eq!(rt.engine, "remote");
    assert_eq!(rt.llm_engine.as_deref(), Some("server"));
}

#[test]
fn server_stt_with_local_first_cleans_on_the_client() {
    let k = rig(server_stt(&[L, S, C]));
    let r = dictate(&k.router);
    assert!(has(&r, LOCAL_OUT), "{r:?}");
    assert_eq!(
        k.server.levels(),
        vec![CleanupLevel::None],
        "server skips its LLM"
    );
    assert_eq!((k.local_calls(), k.server.cleans()), (1, 0));
    let rt = r.route.unwrap();
    assert_eq!(rt.engine, "remote");
    assert_eq!(rt.llm_engine.as_deref(), Some("local"));
}

#[test]
fn server_stt_with_cloud_first_sends_the_cloud_a_narrowed_prompt() {
    let k = rig_with(server_stt(&[C, S]), false);
    let r = dictate(&k.router);
    assert!(has(&r, CLOUD_OUT), "{r:?}");
    assert_eq!(k.server.levels(), vec![CleanupLevel::None]);
    assert_eq!(k.server.cleans(), 0);
    assert_eq!(r.route.unwrap().llm_engine.as_deref(), Some("cloud"));
    // D138: the text around the cursor goes to the cloud (consented).
    let seen = k.cloud.seen.lock().unwrap();
    assert!(seen[0].user.contains("Hi team"), "{:?}", seen[0].user);
}

#[test]
fn server_meant_to_clean_but_without_llm_says_so() {
    let k = rig_with(server_stt(&[S, C]), false);
    // hello not seen yet: the server is assumed able, but has no LLM.
    *k.server.hello_known.lock().unwrap() = false;
    *k.server.llm.lock().unwrap() = false;
    let r = dictate(&k.router);
    assert!(!has(&r, CLOUD_OUT), "{r:?}");
    assert!(
        r.fallback_reason
            .as_deref()
            .unwrap_or("")
            .contains("the Murmur server"),
        "{r:?}"
    );
    assert_eq!(k.server.levels(), vec![session().cleanup_level]);
    assert_eq!(
        (k.server.cleans(), k.cloud_calls()),
        (0, 0),
        "server not asked twice, the cloud not at all (D167)"
    );
}

#[test]
fn level_none_is_never_refinished() {
    let k = rig(server_stt(&[L, S]));
    k.router
        .start_session(SessionConfig {
            cleanup_level: CleanupLevel::None,
            ..session()
        })
        .unwrap();
    assert!(k.router.push_audio(&vec![1000; 4800]));
    let r = k.router.commit();
    assert_eq!(r.status, CommitStatus::RawTranscript);
    assert_eq!(k.local_calls(), 0);
}

#[test]
fn server_known_without_llm_counts_as_no_cleaner() {
    let k = rig_with(cfg(&[L, S]), false);
    *k.server.llm.lock().unwrap() = false;
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::RawTranscript, "{r:?}");
    assert_eq!(r.fallback_reason, None);
    assert_eq!(k.server.cleans(), 0);
}

#[test]
fn switched_off_entries_keep_their_place_but_never_clean() {
    let mut c = cfg(&[S, L, C]);
    c.cleanup_off = vec![S];
    let k = rig(c.clone());
    assert_eq!(k.router.cleanup_status().order, vec![L, C]);
    assert!(has(&dictate(&k.router), LOCAL_OUT));
    assert_eq!(k.server.cleans(), 0);
    // All three off: no AI cleanup at all (not the pre-D36 empty order).
    c.cleanup_off = vec![S, L, C];
    let k = rig(server_stt(&[]));
    k.router.update_config(RouterConfig {
        cleanup_order: vec![S, L, C],
        cleanup_off: vec![S, L, C],
        ..k.router.config()
    });
    let r = dictate(&k.router);
    assert_eq!(r.status, CommitStatus::RawTranscript, "{r:?}");
    assert_eq!(k.server.levels(), vec![CleanupLevel::None]);
    assert_eq!(
        (k.local_calls(), k.cloud_calls(), k.server.cleans()),
        (0, 0, 0)
    );
}

// ---- a cached "no clean" expires --------------------------------------------

/// The server had no AI model, then was upgraded (and restarted): the hello
/// cached from the old connection still says "no".
fn upgraded(k: &Rig) {
    *k.server.llm.lock().unwrap() = true;
    *k.server.old_hello.lock().unwrap() = Some(false);
}

#[test]
fn no_clean_is_rechecked_after_the_health_ttl() {
    let (k, clock) = clocked(cfg(&[S, C]));
    *k.server.llm.lock().unwrap() = false;
    assert_eq!(k.router.cleanup_status().server_llm, Some(false));
    upgraded(&k);
    // Within the TTL (30 s): believed, skipped, no connection.
    clock.advance(10);
    assert_eq!(k.router.cleanup_status().server_llm, Some(false));
    assert!(has(&dictate(&k.router), CLOUD_OUT));
    assert_eq!((k.server.warms(), k.server.cleans()), (0, 0));
    // Past it: one background re-probe renews the hello.
    clock.advance(21);
    assert_eq!(settled_llm(&k.router), Some(true));
    assert_eq!(k.server.warms(), 1);
    assert!(has(&dictate(&k.router), SERVER_OUT));
}

#[test]
fn a_dictation_after_the_ttl_asks_the_server_again() {
    let (k, clock) = clocked(cfg(&[S, C]));
    *k.server.llm.lock().unwrap() = false;
    assert_eq!(k.router.cleanup_status().server_llm, Some(false));
    upgraded(&k);
    clock.advance(31);
    assert!(has(&dictate(&k.router), SERVER_OUT));
    assert_eq!(settled_llm(&k.router), Some(true));
}

/// The re-probe ends between a caller's read of the old hello and its look
/// at the state: that old "no" must not count as a new one.
#[test]
fn an_old_hello_read_during_the_recheck_is_not_believed() {
    let (k, clock) = clocked(cfg(&[S, C]));
    *k.server.llm.lock().unwrap() = false;
    assert_eq!(k.router.cleanup_status().server_llm, Some(false));
    upgraded(&k);
    clock.advance(31);
    k.server.hold_warm.store(true, Ordering::SeqCst);
    assert_eq!(k.router.cleanup_status().server_llm, None);
    k.server.late_hello.store(true, Ordering::SeqCst);
    assert_ne!(k.router.cleanup_status().server_llm, Some(false));
}

#[test]
fn still_no_clean_after_the_recheck_waits_another_ttl() {
    let (k, clock) = clocked(cfg(&[S, C]));
    *k.server.llm.lock().unwrap() = false;
    assert_eq!(k.router.cleanup_status().server_llm, Some(false));
    clock.advance(31);
    assert_eq!(settled_llm(&k.router), Some(false));
    assert_eq!(k.server.warms(), 1);
    clock.advance(20);
    assert_eq!(k.router.cleanup_status().server_llm, Some(false));
    assert!(has(&dictate(&k.router), CLOUD_OUT));
    assert_eq!((k.server.warms(), k.server.cleans()), (1, 0));
}

#[test]
fn the_health_ttl_setting_is_used() {
    let mut c = cfg(&[S, C]);
    c.server.health_ttl_s = 5;
    let (k, clock) = clocked(c);
    *k.server.llm.lock().unwrap() = false;
    assert_eq!(k.router.cleanup_status().server_llm, Some(false));
    upgraded(&k);
    clock.advance(6);
    assert_eq!(settled_llm(&k.router), Some(true));
}

#[test]
fn a_server_with_clean_is_never_rechecked() {
    let (k, clock) = clocked(cfg(&[S, C]));
    for _ in 0..5 {
        clock.advance(3600);
        assert_eq!(k.router.cleanup_status().server_llm, Some(true));
    }
    assert_eq!(k.server.warms(), 0);
}

// ---- D53: meeting summaries on the cleanup order ---------------------------

const SUMMARY_IN: &str = "Me: the review moves to Monday\nOthers: I will send the agenda";

fn summarise(k: &Rig) -> Result<murmur_core::summary::Summary, murmur_core::summary::SummaryError> {
    let base = Some(k.local.clone() as Arc<dyn Cleaner>);
    murmur_core::summary::summarise(
        k.router.cleanup_cleaner(base),
        SUMMARY_IN,
        &murmur_core::summary::Options::default(),
    )
}

#[test]
fn summaries_follow_the_cleanup_order_server_included() {
    let k = rig(cfg(&[S, L, C]));
    let s = summarise(&k).unwrap();
    assert_eq!((s.engine.as_str(), s.text.as_str()), ("server", SERVER_OUT));
    let req = k.server.cleans.lock().unwrap()[0].clone();
    assert_eq!(req.task, murmur_core::cleanup::CleanTask::MeetingSummary);
    assert_eq!(req.text, SUMMARY_IN);
    assert_eq!((k.local_calls(), k.cloud_calls()), (0, 0));
    // Local first: the on-device model writes it.
    let k = rig(cfg(&[L, S, C]));
    assert_eq!(summarise(&k).unwrap().engine, "local");
    assert_eq!(k.server.cleans(), 0);
}

const RISKS: &str = "List only the risks.";
const NOTE: &str = "Budget review. Dana Levi, Omer Katz";

/// A summary of `transcript` by `RISKS` and with `NOTE` as its context, with
/// Summaries set to `engine`; the own AI server answers through its own fake.
/// `server_reads` = whether the Murmur server knows the prompt and the context.
fn summarise_on(
    engine: Engine,
    transcript: &str,
    server_reads: (bool, bool),
) -> (murmur_core::summary::Summary, Rig, Arc<Cloud>) {
    let mut c = cfg(&[L]);
    c.functions = Functions([(Function::Summaries, engine)].into());
    c.cloud.custom_cleanup = CustomCleanupConfig {
        base_url: "http://ai.example:4000".into(),
        model: "example-chat-model".into(),
        consent_host: "ai.example".into(),
        consent_at_ms: 1,
        ..Default::default()
    };
    let mut k = rig(c);
    *k.server.summary_prompt.lock().unwrap() = server_reads.0;
    *k.server.summary_context.lock().unwrap() = server_reads.1;
    let own = Arc::new(Cloud {
        calls: AtomicUsize::new(0),
        seen: Mutex::default(),
    });
    let own2 = own.clone();
    k.router = k
        .router
        .with_custom_cleanup_factory(Box::new(move |_c, _s, _k| own2.clone() as Arc<dyn Cleaner>));
    let base = Some(k.local.clone() as Arc<dyn Cleaner>);
    let s = murmur_core::summary::summarise(
        k.router.function_cleaner(Function::Summaries, base),
        transcript,
        &murmur_core::summary::Options {
            prompt: Some(RISKS.into()),
            context: Some(NOTE.into()),
            ..Default::default()
        },
    )
    .unwrap();
    (s, k, own)
}

/// D216, D221: the user's prompt and the meeting's context reach this PC, the
/// Murmur server, the own AI server and OpenRouter, and only the engine
/// picked: in the one call of a short meeting, and in every call of a long
/// one, the parts and the final one.
#[test]
fn the_users_prompt_and_context_reach_every_engine_in_every_request() {
    let long = format!("{SUMMARY_IN}\n").repeat(500);
    for (engine, want) in [
        (Engine::Device, [1, 0, 0, 0]),
        (Engine::Server, [0, 1, 0, 0]),
        (Engine::OwnAi, [0, 0, 1, 0]),
        (Engine::OpenRouter, [0, 0, 0, 1]),
    ] {
        for transcript in [SUMMARY_IN, &long] {
            let (s, k, own) = summarise_on(engine, transcript, (true, true));
            assert!(!s.prompt_ignored && !s.context_ignored, "{engine:?}");
            let asked = |seen: &Mutex<Vec<CleanPrompt>>| {
                let seen = seen.lock().unwrap();
                for p in seen.iter() {
                    let m = p.messages();
                    assert!(m[0].1.contains(RISKS) && m.last().unwrap().1.contains(NOTE));
                }
                seen.iter()
                    .map(|p| p.source.as_ref().unwrap().task)
                    .collect::<Vec<_>>()
            };
            let server = k.server.cleans.lock().unwrap();
            assert!(server.iter().all(|r| {
                r.summary_prompt.as_deref() == Some(RISKS)
                    && r.summary_context.as_deref() == Some(NOTE)
            }));
            let tasks = [
                asked(&k.local.seen),
                server.iter().map(|r| r.task).collect(),
                asked(&own.seen),
                asked(&k.cloud.seen),
            ];
            for (tasks, want) in tasks.iter().zip(want) {
                use murmur_core::cleanup::CleanTask::{MeetingNotes, MeetingSummary};
                let count = |t| tasks.iter().filter(|x| **x == t).count();
                assert_eq!(count(MeetingSummary), want, "{engine:?}");
                let parts = count(MeetingNotes);
                assert_eq!(parts > 0, want == 1 && transcript == long, "{engine:?}");
            }
        }
    }
}

/// D216, D221: a server from before the setting still writes the summary, and
/// the result says it used its own prompt, or no context.
#[test]
fn an_older_server_says_what_it_ignored() {
    for reads in [(false, false), (true, false), (false, true)] {
        let (s, _, _) = summarise_on(Engine::Server, SUMMARY_IN, reads);
        assert_eq!(s.engine, "server");
        let ignored = (s.prompt_ignored, s.context_ignored);
        assert_eq!(ignored, (!reads.0, !reads.1), "each says so by itself");
    }
    // Murmur's own prompt is no swap: nothing to say.
    let k = rig(cfg(&[S]));
    *k.server.summary_prompt.lock().unwrap() = false;
    *k.server.summary_context.lock().unwrap() = false;
    let s = summarise(&k).unwrap();
    assert!(!s.prompt_ignored && !s.context_ignored);
}

#[test]
fn an_older_server_fails_summaries() {
    let k = rig(cfg(&[S, C]));
    *k.server.summary.lock().unwrap() = false;
    assert!(summarise(&k).is_err());
    assert_eq!(k.cloud_calls(), 0, "D167: no other engine");
    // Still a good server for dictations: no circuit opened.
    assert!(!k.router.cleanup_status().server_circuit.unwrap().open);
}

/// D229: a question runs on the Summaries engine, a server too old for it
/// says so, and no other engine is asked.
#[test]
fn a_question_runs_on_the_summaries_engine_and_an_older_server_says_so() {
    let ask = |e| {
        let mut c = cfg(&[L, C]);
        c.functions = Functions([(Function::Summaries, e)].into());
        let k = rig(c);
        let base = Some(k.local.clone() as Arc<dyn Cleaner>);
        let cleaner = k.router.function_cleaner(Function::Summaries, base);
        let o = murmur_core::summary::Options::default();
        let r = murmur_core::summary::question::ask(cleaner, SUMMARY_IN, "Who sends it?", &o);
        let calls = (k.local_calls(), k.cloud_calls());
        (r.map(|a| a.engine).map_err(|e| e.to_string()), calls)
    };
    assert_eq!(ask(Engine::Device), (Ok("local".into()), (1, 0)));
    assert_eq!(ask(Engine::OpenRouter), (Ok("cloud".into()), (0, 1)));
    let old = "Summaries is set to the Murmur server, which is too old to answer questions.";
    assert_eq!(ask(Engine::Server), (Err(old.into()), (0, 0)));
}

#[test]
fn summaries_keep_the_cloud_consent_gate() {
    let mut c = cfg(&[C]);
    c.cloud.openrouter.cleanup.consent_at_ms = 0;
    let k = rig(c);
    assert!(summarise(&k).is_err());
    assert_eq!(k.cloud_calls(), 0, "nothing sent without consent");
    // Cloud switched off in the order: never asked.
    let mut c = cfg(&[L, C]);
    c.cleanup_off = vec![C];
    let k = rig(c);
    let s = summarise(&k).unwrap();
    assert_eq!((s.engine.as_str(), k.cloud_calls()), ("local", 0));
}

#[test]
fn no_engine_on_means_no_summary() {
    let mut c = cfg(&[L, S, C]);
    c.cleanup_off = vec![L, S, C];
    let k = rig(c);
    assert!(k
        .router
        .cleanup_cleaner(Some(k.local.clone() as Arc<dyn Cleaner>))
        .is_none());
    assert_eq!(
        summarise(&k).unwrap_err(),
        murmur_core::summary::SummaryError::NoEngine
    );
}

// ---- D90: translation on the cleanup order, server and cloud first ---------

/// A made-up Hebrew dictation (the fakes answer in English).
const HE_IN: &str = "תזכיר לי לקנות חלב מחר בבוקר";

fn translate(k: &Rig) -> Result<String, murmur_core::translate::TranslateError> {
    translated(k).map(|t| t.text)
}

fn translated(
    k: &Rig,
) -> Result<murmur_core::translate::Translation, murmur_core::translate::TranslateError> {
    let req = murmur_core::translate::Request {
        text: HE_IN.into(),
        source: Some("he".into()),
        target: Some("en".into()),
        ..Default::default()
    };
    k.router.translate(&req, Duration::from_secs(5))
}

#[test]
fn a_translation_goes_to_the_server_before_the_local_model() {
    let k = rig(cfg(&[L, S, C]));
    // A Hebrew dictation, an English answer from the server: D65's guards
    // (script kept, no foreign words added) would refuse it for a cleanup.
    let t = translated(&k).unwrap();
    assert_eq!(
        (t.text.as_str(), t.target.as_str(), t.on_device),
        (SERVER_OUT, "en", false)
    );
    let req = k.server.cleans.lock().unwrap()[0].clone();
    assert_eq!(req.task, CleanTask::Translate);
    assert_eq!(req.target_language.as_deref(), Some("en"));
    assert_eq!(
        (req.text.as_str(), req.language.as_deref()),
        (HE_IN, Some("he"))
    );
    assert_eq!((k.local_calls(), k.cloud_calls()), (0, 0));
}

#[test]
fn an_older_server_fails_translations() {
    let k = rig(cfg(&[L, S, C]));
    *k.server.translate.lock().unwrap() = false;
    assert!(translate(&k).is_err());
    assert_eq!(
        (k.local_calls(), k.cloud_calls()),
        (0, 0),
        "D167: no other engine"
    );
    // Still a good server for dictations: no circuit opened.
    assert!(!k.router.cleanup_status().server_circuit.unwrap().open);
}

#[test]
fn translations_keep_the_cloud_consent_gate() {
    // No consent: the cloud (translation's engine, the device last, D90)
    // is never asked, and the local model doesn't step in (D167).
    let mut c = cfg(&[C, L]);
    c.cloud.openrouter.cleanup.consent_at_ms = 0;
    let k = rig(c);
    assert!(translate(&k).is_err());
    assert_eq!(
        (k.cloud_calls(), k.local_calls()),
        (0, 0),
        "nothing sent without consent"
    );
}

#[test]
fn no_engine_on_means_no_translation() {
    let mut c = cfg(&[L, S, C]);
    c.cleanup_off = vec![L, S, C];
    let k = rig(c);
    assert_eq!(
        translate(&k).unwrap_err(),
        murmur_core::translate::TranslateError::NoLlm
    );
}

// ---- D171: an explicit choice per text function is authoritative -----------

#[test]
fn an_explicit_translate_or_summaries_engine_wins_over_the_cleanup_order() {
    // AI cleanup on this device; translation chose the server. D178: with
    // any choice made, speech and cleanup are chosen too (no fallback).
    let mut c = cfg(&[L]);
    c.functions = Functions(
        [
            (Function::Translate, Engine::Server),
            (Function::Speech, Engine::Device),
            (Function::Cleanup, Engine::Device),
        ]
        .into(),
    );
    let k = rig(c);
    assert_eq!(translate(&k).unwrap(), SERVER_OUT);
    assert_eq!((k.local_calls(), k.cloud_calls()), (0, 0));
    assert!(has(&dictate(&k.router), LOCAL_OUT), "dictations unchanged");
    // Summaries chose OpenRouter while cleanup is local.
    let mut c = cfg(&[L]);
    c.functions = Functions([(Function::Summaries, Engine::OpenRouter)].into());
    let k = rig(c);
    let base = Some(k.local.clone() as Arc<dyn Cleaner>);
    let cl = k
        .router
        .function_cleaner(Function::Summaries, base)
        .unwrap();
    assert_eq!(cl.engine(), "cloud");
    // D200: any cloud engine, whatever the stored provider; the AI
    // server's settings must then be valid.
    let mut c = cfg(&[L]);
    c.functions = Functions([(Function::Translate, Engine::OwnAi)].into());
    assert!(c.validate().is_ok());
    c.cloud.custom_cleanup.base_url = "not a url".into();
    assert!(c.validate().is_err());
}

#[test]
fn an_explicit_commands_engine_wins_over_command_route() {
    let mut c = cfg(&[L, C]);
    c.command_route = CommandRoute::OpenRouter;
    c.functions = Functions([(Function::Commands, Engine::Device)].into());
    assert_eq!(c.effective_command_route(), CommandRoute::Local);
    assert_eq!(c.engine(Function::Commands, true), Some(Engine::Device));
}
