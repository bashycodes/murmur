//! "Set up with my organization" (D222) end to end: the setup's three steps,
//! as the app's commands run them, from an empty profile against a real
//! murmur-server with an organization setup, a mock AI server and a small
//! synthetic model.
//!
//! With `MURMUR_SERVER_BIN` set the server is that program in a process of
//! its own (`tools/e2e/org-setup/run.sh`), else it runs in this one.
#![cfg(all(feature = "remote", feature = "cloud"))]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use murmur_cloud::testing::{MockServer, Reply};
use murmur_core::engines::{Engine, Function};
use murmur_protocol::admin::code;
use murmur_protocol::org_setup::SpeechModelSource;
use murmur_remote::org_setup::OrgState;
use murmur_windows::core_api::CleanupLevel;
use murmur_windows::credentials::{self, CredentialStore, MemoryStore};
use murmur_windows::dev_settings::BuildCaps;
use murmur_windows::functions;
use murmur_windows::model_download::State;
use murmur_windows::org_setup::{self as org, App, Applied, ConnectForm, Failure};
use murmur_windows::prefs::{AsrEngineChoice, Prefs};
use serde_json::{json, Value};

const ADMIN: &str = "test-admin-key-0123456789abcdef";
const AI_KEY: &str = "sk-LEAKCHECK-good-55d0c1";
const NOW: u64 = 1_700_000_000_000;
const MODEL: &[u8] = b"synthetic whisper weights";

// ------------------------------------------------------------ the server

enum Running {
    Process(std::process::Child),
    Here(murmur_server::ServerHandle, tokio::runtime::Runtime),
}

struct Server {
    dir: PathBuf,
    addr: SocketAddr,
    running: Option<Running>,
}

impl Server {
    /// A server in `dir`; `more` = lines at the top of its config file.
    fn start(dir: &Path, more: &str) -> Self {
        std::fs::create_dir_all(dir.join("models")).unwrap();
        std::fs::write(dir.join("token"), ADMIN).unwrap();
        let mut s = Self {
            dir: dir.into(),
            addr: "127.0.0.1:0".parse().unwrap(),
            running: None,
        };
        s.configure(more);
        s.up();
        s
    }

    fn configure(&self, more: &str) {
        let at = |name: &str| format!("{:?}", self.dir.join(name));
        let conf = format!(
            "token_file = {}\nstate_dir = {}\norg_setup = {}\n{more}\n\
             [model]\nasr_engine = {{ mock = {{ text = \"x\" }} }}\n\
             [library]\ndir = {}\nrescan_s = 1\n",
            at("token"),
            at("state"),
            at("org-setup.toml"),
            at("models"),
        );
        std::fs::write(self.dir.join("config.toml"), conf).unwrap();
    }

    /// Start, on the same port as before.
    fn up(&mut self) {
        self.run();
        self.listed();
    }

    /// Wait until the server has read its library: it does so on its own.
    fn listed(&self) {
        let cfg = murmur_router::ServerConfig {
            host: self.addr.ip().to_string(),
            port: self.addr.port(),
            token: ADMIN.into(),
            ..Default::default()
        };
        let c = murmur_remote::library::LibraryClient::new(cfg, "test").unwrap();
        let want = std::fs::read_dir(self.dir.join("models")).unwrap().count();
        let t0 = Instant::now();
        while c.list().unwrap().models.len() < want {
            assert!(t0.elapsed() < Duration::from_secs(20), "{want} models");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn run(&mut self) {
        let conf = self.dir.join("config.toml");
        if let Ok(bin) = std::env::var("MURMUR_SERVER_BIN") {
            let text = std::fs::read_to_string(&conf).unwrap();
            let bound = self.dir.join("bound.toml");
            std::fs::write(&bound, format!("bind = [\"{}\"]\n{text}", self.addr)).unwrap();
            let log = self.dir.join("log");
            let child = std::process::Command::new(bin)
                .arg("--config")
                .arg(&bound)
                .stderr(std::fs::File::create(&log).unwrap())
                .spawn()
                .unwrap();
            self.running = Some(Running::Process(child));
            let t0 = Instant::now();
            loop {
                let text = std::fs::read_to_string(&log).unwrap();
                let at = text.split("listening=").nth(1).filter(|a| a.contains('\n'));
                if let Some(a) = at.and_then(|a| a.split_whitespace().next()) {
                    self.addr = a.parse().unwrap();
                    break;
                }
                assert!(t0.elapsed() < Duration::from_secs(20), "{text}");
                std::thread::sleep(Duration::from_millis(20));
            }
            return;
        }
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let cfg = murmur_server::Config::load(&conf).unwrap();
        let handle = rt.block_on(async {
            let l = tokio::net::TcpListener::bind(self.addr).await.unwrap();
            murmur_server::serve(cfg, vec![l]).await.unwrap()
        });
        self.addr = handle.addr();
        self.running = Some(Running::Here(handle, rt));
    }

    fn down(&mut self) {
        match self.running.take() {
            Some(Running::Process(mut c)) => {
                c.kill().unwrap();
                c.wait().unwrap();
            }
            Some(Running::Here(h, _rt)) => h.kill(),
            None => {}
        }
    }

    fn org_setup(&self, toml: &str) {
        std::fs::write(self.dir.join("org-setup.toml"), toml).unwrap();
    }

    /// A model of the library.
    fn model(&self, id: &str, bytes: &[u8]) {
        let d = self.dir.join("models").join(id);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("ggml-synthetic.bin"), bytes).unwrap();
        let tag = "kind = \"stt\"\ntitle = \"Synthetic\"\nengine = \"whisper\"\n";
        std::fs::write(d.join("model.toml"), tag).unwrap();
        if self.running.is_some() {
            self.listed();
        }
    }

    fn form(&self, key: &str) -> ConnectForm {
        ConnectForm {
            address: self.addr.to_string(),
            key: key.into(),
            ..ConnectForm::default()
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.down();
    }
}

/// An AI server that knows [`AI_KEY`], and `ai_url` + sign-in for it.
fn ai() -> (MockServer, String) {
    let s = MockServer::start(|r, _| {
        let ok = r.header("authorization") == Some(&format!("Bearer {AI_KEY}"));
        Reply::json(if ok { 200 } else { 401 }, json!({"data": []}))
    });
    let conf = format!("ai_url = {:?}\nai_sign_in = true", s.url(""));
    (s, conf)
}

// ------------------------------------------------------------ the app

/// The app on a PC with its own `%APPDATA%`.
struct Pc {
    appdata: PathBuf,
    prefs: Mutex<Prefs>,
    creds: Arc<MemoryStore>,
}

impl Pc {
    fn new(appdata: PathBuf) -> Self {
        let pc = Self {
            prefs: Mutex::default(),
            creds: MemoryStore::new(),
            appdata,
        };
        pc.start_app();
        pc
    }

    /// What `app.rs` does with the settings at a start.
    fn start_app(&self) {
        let (mut p, _) = Prefs::load(&self.prefs_path());
        functions::migrate(&mut p, BuildCaps::current(), false);
        *self.prefs.lock().unwrap() = p;
    }

    fn prefs_path(&self) -> PathBuf {
        Prefs::default_path(self.appdata.to_str())
    }

    /// The speech model the settings point at is there.
    fn with_model(self) -> Self {
        let p = self.prefs();
        let ad = self.appdata.to_str();
        let to = match p.asr_engine {
            AsrEngineChoice::Whisper => p.resolved_model_path(ad),
            AsrEngineChoice::Parakeet => p.resolved_parakeet_dir(ad),
        };
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, MODEL).unwrap();
        self
    }

    fn state(&self) -> OrgState {
        OrgState::load(&org::state_path(self.appdata.to_str()))
    }

    fn edit(&self, f: impl FnOnce(&mut Prefs)) {
        let mut p = self.prefs();
        f(&mut p);
        self.save(p).unwrap();
    }

    fn engine(&self, f: Function) -> Option<Engine> {
        self.prefs().developer.functions.get(f)
    }

    fn connect(&self, f: &ConnectForm) -> Result<(), Failure> {
        org::connect(self, f, NOW)
    }

    fn apply(&self, again: bool) -> Result<Applied, Failure> {
        org::apply(self, again, NOW)
    }

    fn install(&self, open_folder: bool) -> Result<Vec<State>, Failure> {
        let mut seen = Vec::new();
        let never = AtomicBool::new(false);
        org::install_model(self, open_folder, &never, &mut |p| seen.push(p.state))?;
        Ok(seen)
    }
}

impl App for Pc {
    fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap().clone()
    }

    fn save(&self, prefs: Prefs) -> Result<(), String> {
        // As the app: a page's save checks and tidies, the router must agree.
        let mut now = self.prefs();
        now.developer = prefs.developer.clone();
        let prefs = prefs.into_saved(&now)?;
        murmur_windows::router_adapter::router_config(&prefs.developer, BuildCaps::current())?;
        let path = self.prefs_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        prefs.save(&path).map_err(|e| e.to_string())?;
        *self.prefs.lock().unwrap() = prefs;
        Ok(())
    }

    fn creds(&self) -> &dyn CredentialStore {
        &*self.creds
    }

    fn keys_changed(&self) {}

    fn appdata(&self) -> Option<String> {
        self.appdata.to_str().map(String::from)
    }
}

/// A folder of its own per test, gone after it.
struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The folder, and the server's and the PC's places in it.
fn dirs() -> (Tmp, PathBuf, PathBuf) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("murmur-org-it-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let (server, pc) = (d.join("server"), d.join("pc"));
    (Tmp(d), server, pc)
}

const FULL: &str = r#"
name = "Example Org"
languages = ["en", "he"]
cleanup_level = "light"
summary_prompt = "Decisions first."
[engines]
speech = "device"
hebrew_speech = "device"
meetings = "server"
cleanup = "own_ai"
commands = "own_ai"
translate = "own_ai"
read_aloud = "own_ai"
summaries = "off"
[ai]
chat_model = "example/chat-8b"
speech_model = "example-stt"
voice_model = "example-tts"
timeout_ms = 15000
[speech_model_source]
library = "synthetic"
"#;

// ------------------------------------------------------------ the tests

#[test]
fn from_an_empty_profile_to_ready_to_dictate() {
    let (d, server, pc) = dirs();
    let (ai, conf) = ai();
    let s = Server::start(&server, &conf);
    s.org_setup(FULL);
    s.model("synthetic", MODEL);
    let pc = Pc::new(pc);
    assert!(!pc.prefs().onboarded && !org::view(&pc).applied);

    pc.connect(&s.form(AI_KEY)).unwrap();
    let done = pc.apply(false).unwrap();
    assert_eq!(
        done,
        Applied {
            name: "Example Org".into(),
            model: true,
            ..Applied::default()
        }
    );
    let seen = pc.install(false).unwrap();
    assert!(seen.contains(&State::Downloading) && seen.contains(&State::Verifying));

    // The app starts again: everything is on disk.
    pc.start_app();
    let p = pc.prefs();
    assert_eq!(p.languages, ["en", "he"]);
    assert_eq!(p.cleanup_level, CleanupLevel::Light);
    assert_eq!(p.summary_prompt().as_deref(), Some("Decisions first."));
    assert_eq!(p.read_aloud_server_model, "example-tts");
    let cc = &p.developer.cloud.custom_cleanup;
    assert_eq!(cc.base_url, ai.url("/v1"));
    assert_eq!(
        (cc.model.as_str(), cc.stt_model.as_str(), cc.timeout_ms),
        ("example/chat-8b", "example-stt", 15_000)
    );
    for (f, e) in [
        (Function::Speech, Engine::Device),
        (Function::Meetings, Engine::Server),
        (Function::Cleanup, Engine::OwnAi),
        (Function::Commands, Engine::OwnAi),
        (Function::Translate, Engine::OwnAi),
        (Function::ReadAloud, Engine::OwnAi),
        (Function::Summaries, Engine::Off),
    ] {
        assert_eq!(pc.engine(f), Some(e), "{f:?}");
    }
    assert_eq!(p.asr_engine, AsrEngineChoice::Whisper);
    let model = p.resolved_model_path(pc.appdata.to_str());
    assert!(model.starts_with(&pc.appdata), "{model:?}");
    assert_eq!(std::fs::read(&model).unwrap(), MODEL);
    // The AI key is in Credential Manager, for the AI server's host alone.
    assert_eq!(credentials::custom_key(&*pc.creds).as_deref(), Some(AI_KEY));
    assert!(cc.saved_key_allowed_for(&cc.base_url));
    assert_eq!(p.developer.cloud.openrouter.cleanup.consent_host, "");
    let v = org::view(&pc);
    assert_eq!((v.address, v.name), (s.addr.to_string(), done.name));
    assert!(v.key_saved && v.applied);

    // A second run is the same device: one key on the server.
    let id = pc.state().device_id;
    assert_eq!(id.len(), 32);
    pc.connect(&s.form(AI_KEY)).unwrap();
    assert_eq!(pc.state().device_id, id);
    let keys = std::fs::read_to_string(s.dir.join("state/keys.json")).unwrap();
    assert_eq!(keys.matches("signin-").count(), 1, "{keys}");
    assert!(!keys.contains(&id), "the server keeps a hash");

    // The AI key is in no file, here or on the server.
    for f in files(&d.0) {
        let bytes = std::fs::read(&f).unwrap();
        let found = bytes.windows(9).any(|w| w == b"LEAKCHECK");
        assert!(!found, "{}", f.display());
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        match e.path() {
            p if p.is_dir() => all.extend(files(&p)),
            p => all.push(p),
        }
    }
    all
}

/// Where `a` and `b` differ, by JSON pointer.
fn changed(a: &Value, b: &Value, at: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
            for k in keys {
                let (v, w) = (&a[k.as_str()], &b[k.as_str()]);
                changed(v, w, &format!("{at}/{k}"), out);
            }
        }
        _ if a != b => out.push(at.into()),
        _ => {}
    }
}

/// Each entry alone: it reaches its own setting and no other. One engine
/// alone too: every other function keeps the engine it had (D178).
#[test]
fn each_entry_sets_its_own_setting_and_nothing_else() {
    let (_d, server, pc) = dirs();
    let (_ai, conf) = ai();
    let s = Server::start(&server, &conf);
    let pc = Pc::new(pc).with_model();
    pc.connect(&s.form(AI_KEY)).unwrap();
    // The AI engines need a model; it is set here so that only the entry
    // under test changes something.
    pc.edit(|p| {
        let cc = &mut p.developer.cloud.custom_cleanup;
        (cc.model, cc.stt_model) = ("before".into(), "before".into());
        p.keyboard_language = true;
        p.languages = vec!["de".into()];
    });
    let start = pc.prefs();
    let cloud = "/developer/cloud/custom_cleanup";
    let engine = |f: &str| format!("/developer/functions/{f}");
    for (toml, want) in [
        ("name = \"Example Org\"", vec![]),
        (
            "languages = [\"en\"]",
            vec!["/keyboard_language".to_string(), "/languages".into()],
        ),
        ("cleanup_level = \"high\"", vec!["/cleanup_level".into()]),
        (
            "summary_prompt = \"Short.\"",
            vec!["/summary_prompt".into()],
        ),
        ("[ai]\nchat_model = \"m\"", vec![format!("{cloud}/model")]),
        (
            "[ai]\nspeech_model = \"m\"",
            vec![format!("{cloud}/stt_model")],
        ),
        (
            "[ai]\nvoice_model = \"m\"",
            vec!["/read_aloud_server_model".into()],
        ),
        (
            "[ai]\ntimeout_ms = 9000",
            vec![format!("{cloud}/timeout_ms")],
        ),
        (
            "[speech_model_source]\nlibrary = \"synthetic\"",
            vec![], // step 3's
        ),
        ("[engines]\nhebrew_speech = \"device\"", vec![]), // Android's
        (
            "[engines]\nspeech = \"own_ai\"",
            vec![
                "/developer/allow_cloud".into(),
                engine("speech"),
                "/developer/route_order".into(),
            ],
        ),
        (
            "[engines]\nmeetings = \"server\"",
            vec![engine("meetings"), "/developer/meeting_routes".into()],
        ),
        (
            "[engines]\ncleanup = \"own_ai\"",
            vec!["/developer/cleanup_engines".into(), engine("cleanup")],
        ),
        (
            "[engines]\ncommands = \"own_ai\"",
            vec!["/developer/command_route".into(), engine("commands")],
        ),
        (
            "[engines]\ntranslate = \"own_ai\"",
            vec![engine("translate")],
        ),
        (
            "[engines]\nread_aloud = \"own_ai\"",
            vec![engine("read_aloud")],
        ),
        (
            "[engines]\nsummaries = \"own_ai\"",
            vec![engine("summaries")],
        ),
        ("[engines]\nspeech = \"off\"", vec![engine("speech")]),
    ] {
        s.org_setup(toml);
        *pc.prefs.lock().unwrap() = start.clone();
        let done = pc.apply(true).unwrap();
        assert!(done.notes.is_empty() && done.ask.is_empty(), "{toml}");
        let (mut diff, json) = (Vec::new(), |p: &Prefs| serde_json::to_value(p).unwrap());
        changed(&json(&start), &json(&pc.prefs()), "", &mut diff);
        assert_eq!(diff, want, "{toml}");
        assert_eq!(pc.prefs().developer.functions.0.len(), 7, "{toml}");
    }
}

/// D178: naming one function switches none of the others off, also in settings
/// that no start of the app has completed.
#[test]
fn a_setup_with_one_engine_leaves_speech_on() {
    let (_d, server, pc) = dirs();
    let (_ai, conf) = ai();
    let s = Server::start(&server, &conf);
    s.org_setup("[engines]\ncleanup = \"own_ai\"\n[ai]\nchat_model = \"m\"\n");
    let pc = Pc::new(pc);
    pc.connect(&s.form(AI_KEY)).unwrap();
    let done = pc.apply(false).unwrap();
    assert_eq!(pc.engine(Function::Cleanup), Some(Engine::OwnAi));
    assert_eq!(pc.engine(Function::Speech), Some(Engine::Device));
    let dev = pc.prefs().developer;
    let r = murmur_windows::router_adapter::router_config(&dev, BuildCaps::current()).unwrap();
    assert!(r.allow_client, "the router dictates on this PC");
    // On this PC, but the setup names no model for it.
    assert_eq!(done.notes.len(), 1);
    assert!(done.notes[0].starts_with("No speech model yet."));

    pc.edit(|p| p.developer.functions = Default::default());
    let mut as_started = pc.prefs();
    functions::migrate(&mut as_started, BuildCaps::current(), false);
    pc.apply(true).unwrap();
    assert_ne!(pc.engine(Function::Speech), Some(Engine::Off));
    assert_eq!(pc.engine(Function::Cleanup), Some(Engine::OwnAi));
    for f in functions::WINDOWS {
        if f != Function::Cleanup {
            assert_eq!(pc.engine(f), as_started.developer.functions.get(f), "{f:?}");
        }
    }
}

#[test]
fn applied_once_and_again_only_when_asked() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "");
    s.org_setup("name = \"Example Org\"\nlanguages = [\"en\"]\ncleanup_level = \"light\"\n");
    let pc = Pc::new(pc);
    pc.connect(&s.form(ADMIN)).unwrap();
    pc.apply(false).unwrap();

    // The person and the admin both change things.
    pc.edit(|p| p.languages = vec!["he".into()]);
    s.org_setup("name = \"Example Org\"\nlanguages = [\"de\"]\ncleanup_level = \"high\"\n");
    pc.start_app();
    pc.connect(&s.form("")).unwrap();
    assert_eq!(pc.apply(false).unwrap().name, "Example Org");
    assert_eq!(pc.prefs().languages, ["he"]);
    assert_eq!(pc.prefs().cleanup_level, CleanupLevel::Light);

    // Reset to organization defaults: what the server says now.
    pc.apply(true).unwrap();
    assert_eq!(pc.prefs().languages, ["de"]);
    assert_eq!(pc.prefs().cleanup_level, CleanupLevel::High);
    // What the setup doesn't name stays the person's.
    pc.edit(|p| p.summary_prompt = "Mine.".into());
    pc.apply(true).unwrap();
    assert_eq!(pc.prefs().summary_prompt, "Mine.");
}

#[test]
fn each_failed_step_can_be_tried_again_alone() {
    let (_d, server, pc) = dirs();
    let (ai, conf) = ai();
    let mut s = Server::start(&server, &conf);
    let pc = Pc::new(pc);
    let code_of = |r: Result<(), Failure>| r.unwrap_err().code;

    // 1. The server is down: nothing is saved but the device's id.
    s.down();
    assert_eq!(code_of(pc.connect(&s.form(AI_KEY))), code::CONNECT_FAILED);
    assert_eq!(pc.prefs().developer.server.host, "");
    assert_eq!(credentials::custom_key(&*pc.creds), None);
    let id = pc.state().device_id;
    s.up();
    let wrong = pc.connect(&s.form("sk-LEAKCHECK-wrong"));
    assert_eq!(code_of(wrong), code::UNAUTHORIZED);
    pc.connect(&s.form(AI_KEY)).unwrap();
    assert_eq!(pc.state().device_id, id);

    // 2. A broken setup file, then no server: not applied. The key isn't
    // needed again.
    s.org_setup("languages = 5");
    assert_eq!(pc.apply(false).unwrap_err().code, code::SERVER_ERROR);
    s.down();
    assert_eq!(pc.apply(false).unwrap_err().code, code::CONNECT_FAILED);
    assert_eq!(pc.state().applied, "");
    s.org_setup("languages = [\"en\"]\n[speech_model_source]\nlibrary = \"synthetic\"\n");
    s.up();
    let asked = ai.count();
    pc.connect(&s.form("")).unwrap();
    assert!(pc.apply(false).unwrap().model);
    assert_eq!(ai.count(), asked, "no second sign-in");

    // 3. The library lacks the model: the settings stay, and the person's
    // changes to them too.
    let e = pc.install(false).unwrap_err();
    assert!(e.text.contains("doesn't list the speech model"), "{e:?}");
    pc.edit(|p| p.languages = vec!["he".into()]);
    s.down();
    assert_eq!(pc.install(false).unwrap_err().code, code::CONNECT_FAILED);
    s.model("synthetic", MODEL);
    s.up();
    pc.start_app();
    assert!(
        pc.apply(false).unwrap().model,
        "still to do after a restart"
    );
    pc.install(false).unwrap();
    assert!(!pc.apply(false).unwrap().model);
    assert_eq!(pc.prefs().languages, ["he"]);
    assert!(pc.prefs().model_path.is_some());
    // Nothing left to do: a no-op.
    assert_eq!(pc.install(false).unwrap(), []);
}

/// "No setup yet", never "applied": and once there is one, it applies.
#[test]
fn a_server_without_a_setup_leaves_the_settings_alone() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "");
    let pc = Pc::new(pc);
    pc.connect(&s.form(ADMIN)).unwrap();
    let before = pc.prefs();
    let e = pc.apply(false).unwrap_err();
    assert_eq!(e.code, org::NO_SETUP);
    assert_eq!(e.text, "This server has no organization setup yet.");
    assert_eq!(pc.prefs(), before);
    assert_eq!(pc.state().applied, "");
    assert!(!org::view(&pc).applied);
    s.org_setup("languages = [\"en\"]\n");
    pc.apply(false).unwrap();
    assert_eq!(pc.prefs().languages, ["en"]);
}

/// A server from before AI key sign-in (D220), and one that isn't Murmur.
#[test]
fn an_old_server_changes_nothing_and_never_sees_the_key() {
    let (_d, _, pc) = dirs();
    let old = MockServer::fixed(Reply::raw(404, ""));
    let pc = Pc::new(pc);
    let before = pc.prefs();
    let form = ConnectForm {
        address: old.url(""),
        key: AI_KEY.into(),
        ..ConnectForm::default()
    };
    let e = pc.connect(&form).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(pc.prefs(), before);
    assert_eq!(old.count(), 1);
    assert_eq!(old.requests()[0].body, b"{}");
}

/// A setup never says yes to OpenRouter for the person.
#[test]
fn openrouter_waits_for_a_yes() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "");
    s.org_setup("[engines]\nspeech = \"openrouter\"\ntranslate = \"openrouter\"\n");
    let pc = Pc::new(pc).with_model();
    pc.connect(&s.form(ADMIN)).unwrap();
    let untouched = |pc: &Pc| {
        let p = pc.prefs().developer;
        assert_eq!(p.functions.get(Function::Speech), Some(Engine::Device));
        assert_ne!(
            p.functions.get(Function::Translate),
            Some(Engine::OpenRouter)
        );
        assert_eq!(p.cloud.openrouter.stt.consent_host, "");
        assert_eq!(p.cloud.openrouter.cleanup.consent_host, "");
    };
    // No key: a line says where one goes.
    let done = pc.apply(false).unwrap();
    assert!(done.ask.is_empty());
    assert_eq!(done.notes.len(), 1);
    assert!(
        done.notes[0].contains("Speech to text, Translate"),
        "{done:?}"
    );
    untouched(&pc);
    // With a key each function is asked about.
    pc.creds
        .set(credentials::OPENROUTER, "sk-or-LEAKCHECK")
        .unwrap();
    let done = pc.apply(true).unwrap();
    assert_eq!(done.ask, [Function::Speech, Function::Translate]);
    untouched(&pc);
}

/// The folder's name comes first; it is opened only after a yes.
#[test]
fn a_folder_is_shown_before_it_is_opened() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "");
    s.org_setup("[speech_model_source]\nfolder = '\\\\files.example.lan\\models\\parakeet'\n");
    let pc = Pc::new(pc);
    pc.connect(&s.form(ADMIN)).unwrap();
    assert!(pc.apply(false).unwrap().model);
    let e = pc.install(false).unwrap_err();
    assert_eq!(e.code, org::FOLDER);
    assert_eq!(e.text, r"\\files.example.lan\models\parakeet");
    // Opened: a folder that isn't there, then one without a model. Both are
    // still to do. (Not the one above: on Windows that asks the network. And
    // not from the server: it takes only a Windows path, this may be Linux.)
    let folder = pc.appdata.join("handed out");
    let mut state = pc.state();
    state.speech_model = Some(SpeechModelSource::Folder(folder.display().to_string()));
    state.save(&org::state_path(pc.appdata.to_str())).unwrap();
    let said = |pc: &Pc| pc.install(true).unwrap_err().text;
    assert!(said(&pc).starts_with("Can't open this folder."));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("readme.txt"), "x").unwrap();
    assert!(said(&pc).starts_with("There is no speech model in this folder."));
    assert!(pc.state().speech_model.is_some());
}

/// With a Murmur key nobody typed an AI key: the AI server's address and
/// models are set, and a line says the key may be missing.
#[test]
fn a_murmur_key_sets_the_ai_server_without_a_key() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "ai_url = \"https://ai.example.lan\"");
    s.org_setup("[engines]\ncleanup = \"own_ai\"\n[ai]\nchat_model = \"m\"\n");
    let pc = Pc::new(pc).with_model();
    pc.connect(&s.form(ADMIN)).unwrap();
    let done = pc.apply(false).unwrap();
    assert_eq!(done.notes.len(), 1, "{done:?}");
    assert!(done.notes[0].contains("needs a key"));
    assert_eq!(credentials::custom_key(&*pc.creds), None);
    assert_eq!(pc.engine(Function::Cleanup), Some(Engine::OwnAi));

    // An AI key the person typed for another AI server never goes there.
    let mine = "https://mine.example.lan";
    pc.edit(|p| murmur_windows::openrouter::bind_custom_key(&mut p.developer, mine, NOW).unwrap());
    credentials::store_custom_key(&*pc.creds, "sk-LEAKCHECK-mine").unwrap();
    pc.connect(&s.form("")).unwrap();
    let cc = pc.prefs().developer.cloud.custom_cleanup;
    assert_eq!(cc.base_url, "https://ai.example.lan/v1");
    assert!(!cc.saved_key_allowed_for(&cc.base_url));
    assert_eq!(pc.apply(true).unwrap().notes, done.notes);
}

/// The setup names AI engines but the server no AI server: they stay as they
/// were, and the line says whom to ask.
#[test]
fn ai_engines_without_an_ai_server_stay_as_they_were() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "");
    s.org_setup(
        "[engines]\ncleanup = \"own_ai\"\nsummaries = \"own_ai\"\n[ai]\nchat_model = \"m\"\n",
    );
    let pc = Pc::new(pc).with_model();
    let was = pc.engine(Function::Cleanup);
    pc.connect(&s.form(ADMIN)).unwrap();
    let done = pc.apply(false).unwrap();
    assert_eq!(pc.engine(Function::Cleanup), was);
    assert_eq!(done.notes.len(), 1);
    assert!(
        done.notes[0].starts_with("The server names no AI server."),
        "{done:?}"
    );
}

#[test]
fn one_address_field_holds_the_scheme_and_the_port() {
    let (_d, _, pc) = dirs();
    let pc = Pc::new(pc);
    let to = |address: &str| {
        let f = ConnectForm {
            address: address.into(),
            ..ConnectForm::default()
        };
        pc.connect(&f).unwrap_err().text
    };
    // Every good address gets as far as the empty key.
    for good in [
        "murmur.example.lan",
        "https://murmur.example.lan/",
        "192.0.2.7:8080",
        "wss://murmur.example.lan:443",
        "2001:db8::7",
        "[2001:db8::7]:7313",
    ] {
        assert_eq!(to(good), "Type your key.", "{good}");
    }
    assert_eq!(to(" "), "Type your organization's server address.");
    for bad in [
        "https://",
        "murmur.example.lan/path",
        "a b",
        "host:0",
        "host:70000",
    ] {
        let said = to(bad);
        assert!(
            said != "Type your key." && !said.is_empty(),
            "{bad}: {said}"
        );
    }
    // Shown again as it was typed.
    for (host, port, shown) in [
        (
            "https://murmur.example.lan",
            7313,
            "https://murmur.example.lan",
        ),
        ("192.0.2.7", 8080, "192.0.2.7:8080"),
        ("2001:db8::7", 8080, "[2001:db8::7]:8080"),
    ] {
        pc.edit(|p| (p.developer.server.host, p.developer.server.port) = (host.into(), port));
        assert_eq!(org::view(&pc).address, shown);
    }
}
