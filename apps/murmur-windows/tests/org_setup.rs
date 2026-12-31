//! "Set up with my organization" (D222) end to end: the setup's three steps,
//! as the app's commands run them, from an empty profile against a real
//! murmur-server with an organization setup, a mock AI server and a small
//! synthetic model. The server runs in this process, or as its own binary:
//! `MURMUR_SERVER_BIN=<path of murmur-server> cargo test --test org_setup`.
#![cfg(all(feature = "remote", feature = "cloud"))]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use murmur_cloud::testing::{MockServer, Reply};
use murmur_core::engines::{Engine, Function};
use murmur_protocol::admin::code;
use murmur_remote::org_connect::{MODEL_GONE, PLAINTEXT};
use murmur_remote::org_setup::OrgState;
use murmur_server::keys::{read_list, KeyStore};
use murmur_windows::core_api::CleanupLevel;
use murmur_windows::credentials::{self, CredentialStore, MemoryStore};
use murmur_windows::dev_settings::{BuildCaps, DevSettings, ServerSnapshot};
use murmur_windows::functions;
use murmur_windows::model_download::{Progress, State};
use murmur_windows::org_setup::{self as org, AiServer, App, Applied, ConnectForm, Failure};
use murmur_windows::prefs::{AsrEngineChoice, Prefs};
use murmur_windows::undo::{AiServerSnapshot, Edit, NotSaved, SetupServers};
use serde_json::{json, Value};

const ADMIN: &str = "test-admin-key-0123456789abcdef";
/// Imported as a key for the AI server too (`keys import --ai`).
const AI_KEY: &str = "sk-LEAKCHECK-good-55d0c1";
/// Imported as a Murmur key only.
const PLAIN_KEY: &str = "sk-LEAKCHECK-plain-55d0c1";
const NOW: u64 = 1_700_000_000_000;
const MODEL: &[u8] = b"synthetic whisper weights";

// ------------------------------------------------------------ the server

/// What every server in this process logs.
static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Log;

impl std::io::Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        LOG.lock().unwrap().extend(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn binary() -> Option<std::ffi::OsString> {
    std::env::var_os("MURMUR_SERVER_BIN")
}

enum Running {
    Here(murmur_server::ServerHandle, tokio::runtime::Runtime),
    Binary(std::process::Child),
}

struct Server {
    dir: PathBuf,
    addr: SocketAddr,
    running: Option<Running>,
}

impl Server {
    /// A server in `dir` that knows [`AI_KEY`] and [`PLAIN_KEY`]; `more` =
    /// lines at the top of its config file.
    fn start(dir: &Path, more: &str) -> Self {
        std::fs::create_dir_all(dir.join("models")).unwrap();
        std::fs::write(dir.join("token"), ADMIN).unwrap();
        static LOGS: std::sync::Once = std::sync::Once::new();
        LOGS.call_once(|| tracing_subscriber::fmt().with_writer(|| Log).init());
        let mut s = Self {
            dir: dir.into(),
            addr: "127.0.0.1:0".parse().unwrap(),
            running: None,
        };
        if binary().is_some() {
            // It can't tell which one it got.
            let free = std::net::TcpListener::bind(s.addr).unwrap();
            s.addr = free.local_addr().unwrap();
        }
        s.configure(more);
        s.import(AI_KEY, true, false);
        s.import(PLAIN_KEY, false, false);
        s.up();
        s
    }

    /// `murmur-server keys import [--ai] [--prune]`, next to the server.
    fn import(&self, key: &str, ai: bool, prune: bool) {
        let store = KeyStore::open(&self.dir.join("state"), Some(ADMIN)).unwrap();
        let list = read_list(&format!("ann,{key}")).unwrap();
        store.import(&list, ai, prune).unwrap();
    }

    fn configure(&self, more: &str) {
        let at = |name: &str| format!("{:?}", self.dir.join(name));
        let conf = format!(
            "bind = [\"{}\"]\ntoken_file = {}\nstate_dir = {}\norg_setup = {}\n{more}\n\
             [model]\nasr_engine = {{ mock = {{ text = \"x\" }} }}\n\
             [library]\ndir = {}\nrescan_s = 1\n",
            self.addr,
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
        while c.list().map_or(true, |l| l.models.len() < want) {
            assert!(t0.elapsed() < Duration::from_secs(20), "{want} models");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn run(&mut self) {
        let conf = self.dir.join("config.toml");
        if let Some(bin) = binary() {
            let mut server = std::process::Command::new(bin)
                .arg("--config")
                .arg(conf)
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut said = server.stderr.take().unwrap();
            std::thread::spawn(move || std::io::copy(&mut said, &mut Log));
            self.running = Some(Running::Binary(server));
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
            Some(Running::Here(h, _rt)) => h.kill(),
            Some(Running::Binary(mut c)) => {
                c.kill().unwrap();
                c.wait().unwrap();
            }
            None => {}
        }
    }

    fn org_setup(&self, toml: &str) {
        std::fs::write(self.dir.join("org-setup.toml"), toml).unwrap();
    }

    /// A default speech model of the library.
    fn model(&self, id: &str, bytes: &[u8]) {
        self.model_of("stt", id, bytes);
    }

    fn model_of(&self, kind: &str, id: &str, bytes: &[u8]) {
        let d = self.dir.join("models").join(id);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("ggml-synthetic.bin"), bytes).unwrap();
        let tag = format!("kind = \"{kind}\"\ntitle = \"Synthetic\"\nengine = \"whisper\"\n");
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

/// An AI server, and `ai_url` for it.
fn ai() -> (MockServer, String) {
    let s = MockServer::fixed(Reply::json(200, json!({"data": []})));
    let conf = format!("ai_url = {:?}", s.url(""));
    (s, conf)
}

// ------------------------------------------------------------ the app

/// The PC's saved keys, and how many more writes work, the settings' included.
struct Vault {
    keys: std::sync::Arc<MemoryStore>,
    left: AtomicUsize,
    /// After the first write that fails, all of them do.
    stays_full: AtomicBool,
    unreadable: AtomicBool,
    /// How many more settings writes work while the keys' still do.
    settings_left: AtomicUsize,
}

impl Vault {
    fn write(&self) -> Result<(), String> {
        let left = self.left.load(Ordering::SeqCst);
        if left > 0 || !self.stays_full.load(Ordering::SeqCst) {
            self.left.store(left.wrapping_sub(1), Ordering::SeqCst);
        }
        (left > 0).then_some(()).ok_or("the disk is full".into())
    }

    fn write_settings(&self) -> Result<(), String> {
        let take = |n: usize| n.checked_sub(1);
        let left = &self.settings_left;
        left.fetch_update(Ordering::SeqCst, Ordering::SeqCst, take)
            .map_err(|_| "the disk is full")?;
        self.write()
    }
}

impl CredentialStore for Vault {
    fn get(&self, id: &str) -> Result<Option<String>, String> {
        if self.unreadable.load(Ordering::SeqCst) {
            return Err("can't be read".into());
        }
        self.keys.get(id)
    }
    fn set(&self, id: &str, key: &str) -> Result<(), String> {
        self.write()?;
        self.keys.set(id, key)
    }
    fn delete(&self, id: &str) -> Result<(), String> {
        self.write()?;
        self.keys.delete(id)
    }
}

/// The app on a PC with its own `%APPDATA%`.
struct Pc {
    appdata: PathBuf,
    prefs: Mutex<Prefs>,
    creds: Vault,
    /// What the router works with.
    router: Mutex<DevSettings>,
    /// It saves as Settings › Engines does (`save_cloud`), not as setup.
    engines: AtomicBool,
    /// Free bytes on its drive.
    free: AtomicU64,
}

impl Pc {
    fn new(appdata: PathBuf) -> Self {
        let pc = Self {
            prefs: Mutex::default(),
            creds: Vault {
                keys: MemoryStore::new(),
                left: AtomicUsize::new(usize::MAX),
                stays_full: AtomicBool::new(false),
                unreadable: AtomicBool::new(false),
                settings_left: AtomicUsize::new(usize::MAX),
            },
            router: Mutex::default(),
            engines: AtomicBool::new(false),
            appdata,
            free: AtomicU64::new(u64::MAX),
        };
        pc.start_app();
        pc
    }

    /// What `app.rs` does with the settings at a start.
    fn start_app(&self) {
        let (mut p, _) = Prefs::load(&self.prefs_path());
        functions::migrate(&mut p, BuildCaps::current(), false);
        *self.router.lock().unwrap() = p.developer.clone();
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
        self.save(&mut |now| *now = p.clone()).unwrap();
    }

    fn engine(&self, f: Function) -> Option<Engine> {
        self.prefs().developer.functions.get(f)
    }

    fn connect(&self, f: &ConnectForm) -> Result<AiServer, Failure> {
        org::connect(self, f, NOW)
    }

    fn apply(&self, again: bool) -> Result<Applied, Failure> {
        org::apply(self, again, NOW)
    }

    /// What it showed, and what it says is still to do.
    fn install(&self, folder: &str) -> Result<(Vec<State>, Option<String>), Failure> {
        let mut seen = Vec::new();
        let never = AtomicBool::new(false);
        let mut see = |p: Progress| seen.push(p.state);
        let done = org::install_model(self, folder, u64::MAX, &never, &mut see)?;
        Ok((seen, done.note))
    }

    /// The library's models after a yes to `bytes`, and all of the progress.
    fn get(&self, bytes: usize) -> (Result<Option<String>, Failure>, Vec<Progress>) {
        let mut seen = Vec::new();
        let never = AtomicBool::new(false);
        let mut see = |p| seen.push(p);
        let r = org::install_model(self, "", bytes as u64, &never, &mut see);
        (r.map(|done| done.note), seen)
    }

    /// The question it stops at.
    fn asks(&self, bytes: usize) -> String {
        let (r, seen) = self.get(bytes);
        let e = r.unwrap_err();
        assert_eq!((e.code.as_str(), seen.len()), (org::SIZE, 0));
        e.text
    }

    /// The default and the Hebrew model that it dictates with.
    fn models(&self) -> [Option<Vec<u8>>; 2] {
        let (p, ad) = (self.prefs(), self.appdata.to_str());
        let hebrew = p.resolved_hebrew_dir(ad).unwrap();
        [p.resolved_model_path(ad), hebrew].map(|f| std::fs::read(f).ok())
    }
}

impl App for Pc {
    fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap().clone()
    }

    fn save(&self, edit: Edit<'_>) -> Result<(), String> {
        let mut prefs = self.prefs();
        edit(&mut prefs);
        if self.engines.load(Ordering::SeqCst) {
            // In the order of the app's `save_cloud`: the router, the file, memory.
            let mut all = self.prefs();
            all.developer = prefs.developer;
            *self.router.lock().unwrap() = all.developer.clone();
            self.creds.write_settings()?;
            all.save(&self.prefs_path()).map_err(|e| e.to_string())?;
            *self.prefs.lock().unwrap() = all;
            return Ok(());
        }
        // In the order of the app's `save_functions`: the file, memory, the
        // router.
        let dev = prefs.developer.clone();
        let mut now = self.prefs();
        now.developer = dev.clone();
        let prefs = prefs.into_saved(&now)?;
        let path = self.prefs_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        self.creds.write_settings()?;
        prefs.save(&path).map_err(|e| e.to_string())?;
        *self.prefs.lock().unwrap() = prefs;
        murmur_windows::router_adapter::router_config(&dev, BuildCaps::current())?;
        *self.router.lock().unwrap() = dev;
        Ok(())
    }

    fn use_unsaved(&self, dev: &DevSettings) {
        self.prefs.lock().unwrap().developer = dev.clone();
        *self.router.lock().unwrap() = dev.clone();
    }

    fn creds(&self) -> &dyn CredentialStore {
        &self.creds
    }

    fn keys_changed(&self) {}

    fn appdata(&self) -> Option<String> {
        self.appdata.to_str().map(String::from)
    }

    fn free_disk(&self, _dir: &Path) -> Option<u64> {
        Some(self.free.load(Ordering::SeqCst))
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
    // Every other path is absolute; see `a_folder_is_shown_before_it_is_opened`.
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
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

const HEBREW: &[u8] = b"synthetic hebrew whisper weights";
const LID: &[u8] = b"synthetic language id";

/// A connected PC and its server, which has both models and the one that tells
/// the languages apart, and a setup file from before D242.
fn with_both_models() -> (Tmp, Server, Pc) {
    let (d, server, pc) = dirs();
    let s = Server::start(&server, "");
    s.org_setup(
        "languages = [\"en\", \"he\"]\n[engines]\nspeech = \"device\"\nhebrew_speech = \"device\"\n\
         [speech_model_source]\nlibrary = \"synthetic\"\n",
    );
    s.model("synthetic", MODEL);
    s.model_of("hebrew", "example-he", HEBREW);
    s.model_of("lid", "example-lid", LID);
    let pc = Pc::new(pc);
    pc.connect(&s.form(ADMIN)).unwrap();
    assert!(pc.apply(false).unwrap().model);
    (d, s, pc)
}

// ------------------------------------------------------------ the tests

/// D242: one question with the size of both, one progress over both.
#[test]
fn one_step_brings_the_hebrew_model_too() {
    let (_d, _s, pc) = with_both_models();
    let all = MODEL.len() + HEBREW.len() + LID.len();
    assert_eq!(pc.asks(0), all.to_string());
    assert_eq!(pc.asks(all - 1), all.to_string());
    let (r, seen) = pc.get(all);
    assert_eq!(r.unwrap(), None);
    assert!(seen.iter().all(|p| p.total == all as u64));
    assert!(seen.windows(2).all(|w| w[0].received <= w[1].received));
    let end = |p: &&Progress| p.state == State::Done;
    let ends: Vec<_> = seen.iter().filter(end).map(|p| &*p.id).collect();
    assert_eq!(
        ends,
        [
            "server:synthetic",
            "server:example-he",
            "server:example-lid"
        ]
    );
    assert_eq!(seen.last().unwrap().received, all as u64);
    pc.start_app();
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), Some(HEBREW.to_vec())]);
    let p = pc.prefs();
    assert!(p.hebrew_model_present(pc.appdata.to_str()));
    assert!(p.lid_model_present(pc.appdata.to_str()));
    assert!(!pc.state().model_pending);
}

/// Only what isn't here is counted and downloaded.
#[test]
fn a_model_that_is_here_is_not_downloaded_again() {
    let (_d, s, pc) = with_both_models();
    let main = pc.appdata.join("Murmur/models/server/synthetic");
    std::fs::create_dir_all(&main).unwrap();
    std::fs::write(main.join("ggml-synthetic.bin"), MODEL).unwrap();
    let rest = HEBREW.len() + LID.len();
    assert_eq!(pc.asks(0), rest.to_string());
    let (r, seen) = pc.get(rest);
    r.unwrap();
    // The progress is of the question's bytes, not of what was here.
    let counts = |p: &Progress| p.total == rest as u64 && p.received <= p.total;
    assert!(seen.iter().all(counts), "{seen:?}");
    let first = |p: &&Progress| p.id == "server:synthetic";
    assert!(seen.iter().filter(first).all(|p| p.received == 0));
    assert_eq!(seen.last().unwrap().received, rest as u64);
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), Some(HEBREW.to_vec())]);

    // A Hebrew model the person has is kept, also when the server has others.
    s.model_of("hebrew", "a-newer-he", b"another");
    let was = pc.prefs();
    pc.apply(true).unwrap();
    assert_eq!(pc.get(0).0.unwrap(), None);
    assert_eq!(pc.prefs(), was);
    // One that isn't the server's either: nothing at all for Hebrew.
    let own = pc.appdata.join("own-he.bin");
    std::fs::write(&own, "own").unwrap();
    pc.edit(|p| p.hebrew_model_dir = own.to_str().map(Into::into));
    pc.apply(true).unwrap();
    let (r, seen) = pc.get(0);
    r.unwrap();
    assert!(seen.iter().all(|p| p.id == "server:synthetic"));
    assert_eq!(pc.models()[1].as_deref(), Some(&b"own"[..]));
}

/// The first stays in use, and a retry downloads only the other.
#[test]
fn a_second_model_that_fails_or_is_stopped_is_tried_again_alone() {
    let (_d, _s, pc) = with_both_models();
    let all = MODEL.len() + HEBREW.len() + LID.len();
    let rest = HEBREW.len() + LID.len();
    let dir = pc.appdata.join("Murmur/models/server/example-he");
    let in_the_way = dir.join("ggml-synthetic.bin.part");
    std::fs::create_dir_all(&in_the_way).unwrap();
    let e = pc.get(all).0.unwrap_err();
    assert!(e.text.starts_with("The speech model isn't installed: "));
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), None]);
    assert!(pc.state().model_pending);
    std::fs::remove_dir(&in_the_way).unwrap();

    // Stopped once the first one is done.
    let stop = AtomicBool::new(false);
    let r = org::install_model(&pc, "", all as u64, &stop, &mut |p| {
        stop.fetch_or(p.state == State::Done, Ordering::SeqCst);
    });
    assert_eq!(r.unwrap_err().code, org::CANCELLED);
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), None]);

    assert_eq!(pc.asks(0), rest.to_string());
    // The yes was to more than what is left: no new question.
    let (r, seen) = pc.get(all);
    r.unwrap();
    let first = |p: &&Progress| p.id == "server:synthetic";
    assert!(
        seen.iter()
            .filter(first)
            .all(|p| p.received == MODEL.len() as u64),
        "the first is only checked, and the progress goes on where it was"
    );
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), Some(HEBREW.to_vec())]);
    assert!(!pc.state().model_pending);
}

/// The app ends between the two: the next start has the first and asks for the rest.
#[test]
fn a_setup_that_ended_between_two_models_goes_on_with_the_second() {
    let (_d, _s, pc) = with_both_models();
    let all = (MODEL.len() + HEBREW.len() + LID.len()) as u64;
    let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        org::install_model(&pc, "", all, &AtomicBool::new(false), &mut |p| {
            assert!(p.state != State::Done, "the app ends here");
        })
    }));
    assert!(end.is_err());
    pc.start_app();
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), None]);
    assert!(pc.state().model_pending);
    let rest = HEBREW.len() + LID.len();
    assert_eq!(pc.asks(0), rest.to_string());
    pc.get(rest).0.unwrap();
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), Some(HEBREW.to_vec())]);
}

/// The second model isn't what the server listed: it is never used, the first is.
#[test]
fn a_second_model_with_a_wrong_checksum_is_not_used() {
    let (_d, _s, pc) = with_both_models();
    let all = MODEL.len() + HEBREW.len() + LID.len();
    // An earlier try's start of another file: the whole doesn't have the checksum.
    let part = pc
        .appdata
        .join("Murmur/models/server/example-he/ggml-synthetic.bin.part");
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, "another").unwrap();
    let e = pc.get(all).0.unwrap_err();
    assert!(e.text.contains("did not match its fingerprint"), "{e:?}");
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), None]);
    assert!(pc.state().model_pending);
    pc.get(all).0.unwrap();
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), Some(HEBREW.to_vec())]);
}

/// Without the model that tells the languages apart all goes to the default one:
/// it is said, and got as soon as the server has it.
#[test]
fn languages_that_cant_be_told_apart_are_said() {
    let (_d, s, pc) = with_both_models();
    std::fs::remove_dir_all(s.dir.join("models/example-lid")).unwrap();
    let two = MODEL.len() + HEBREW.len();
    let t0 = Instant::now();
    while pc.asks(0) != two.to_string() {
        assert!(t0.elapsed() < Duration::from_secs(20), "it left the list");
        std::thread::sleep(Duration::from_millis(100));
    }
    let note = pc.get(two).0.unwrap().expect("a line");
    assert!(note.contains("can't tell Hebrew apart"), "{note}");
    // Said again by a later run too, and not for one language.
    assert_eq!(pc.apply(false).unwrap().notes, [note]);
    pc.edit(|p| p.languages = vec!["he".into()]);
    assert!(pc.apply(false).unwrap().notes.is_empty());

    // Also for a Hebrew model of the person's own.
    let own = pc.appdata.join("own-he.bin");
    std::fs::write(&own, "own").unwrap();
    pc.edit(|p| p.hebrew_model_dir = own.to_str().map(Into::into));
    s.model_of("lid", "example-lid", LID);
    assert!(pc.apply(true).unwrap().model);
    assert_eq!(pc.asks(0), LID.len().to_string());
    assert_eq!(pc.get(LID.len()).0.unwrap(), None);
    assert!(pc.prefs().lid_model_present(pc.appdata.to_str()));
    assert_eq!(pc.models()[1].as_deref(), Some(&b"own"[..]));
}

/// Room for all of it, or nothing is downloaded.
#[test]
fn a_full_disk_is_said_before_the_download() {
    let (_d, _s, pc) = with_both_models();
    let all = MODEL.len() + HEBREW.len() + LID.len();
    pc.free.store(100_000_000, Ordering::SeqCst);
    let (r, seen) = pc.get(all);
    let e = r.unwrap_err();
    assert_eq!(e.code, "");
    assert!(e.text.starts_with("Not enough free space: "), "{e:?}");
    assert!(seen.is_empty());
    pc.free.store(100_000_000 + all as u64, Ordering::SeqCst);
    pc.get(all).0.unwrap();
    // Nothing left to get needs no room.
    pc.apply(true).unwrap();
    pc.free.store(0, Ordering::SeqCst);
    pc.get(0).0.unwrap();
}

/// Files from before D242, and servers without a Hebrew model: as before.
#[test]
fn no_hebrew_model_where_none_is_asked_for_or_there_is_none() {
    let (_d, s, pc) = with_both_models();
    let source = "[speech_model_source]\nlibrary = \"synthetic\"\n";
    let again = |toml: &str| {
        s.org_setup(toml);
        let _ = std::fs::remove_dir_all(pc.appdata.join("Murmur/models"));
        assert!(pc.apply(true).unwrap().model);
        pc.asks(0)
    };
    let one = MODEL.len().to_string();
    assert_eq!(again(source), one);
    assert_eq!(again(&format!("languages = [\"en\"]\n{source}")), one);
    // Hebrew runs where speech to text does on a PC.
    let away = "languages = [\"he\"]\n[engines]\nspeech = \"off\"\nhebrew_speech = \"device\"\n";
    assert_eq!(again(&format!("{away}{source}")), one);
    // The named model is the Hebrew one.
    let hebrew = "languages = [\"he\"]\n[speech_model_source]\nlibrary = \"example-he\"\n";
    assert_eq!(again(hebrew), HEBREW.len().to_string());
    std::fs::remove_dir_all(s.dir.join("models/example-he")).unwrap();
    let t0 = Instant::now();
    let on = "[engines]\nspeech = \"device\"\n";
    while again(&format!("languages = [\"he\"]\n{on}{source}")) != one {
        assert!(t0.elapsed() < Duration::from_secs(20), "it left the list");
        std::thread::sleep(Duration::from_millis(100));
    }
    // It goes on without it, and says so.
    let note = pc.get(MODEL.len()).0.unwrap().expect("a line");
    assert!(note.starts_with("No Hebrew speech model yet."), "{note}");
    assert_eq!(pc.apply(false).unwrap().notes, [note]);
    assert!(!pc.state().model_pending);
    again(&format!("languages = [\"en\"]\n{source}"));
    assert_eq!(pc.get(MODEL.len()).0.unwrap(), None);
}

/// A file with the right size and other bytes is downloaded, so it is asked about.
#[test]
fn a_file_with_other_bytes_is_in_the_question() {
    let (_d, _s, pc) = with_both_models();
    let all = MODEL.len() + HEBREW.len() + LID.len();
    pc.get(all).0.unwrap();
    let file = pc
        .appdata
        .join("Murmur/models/server/synthetic/ggml-synthetic.bin");
    std::fs::write(&file, vec![b'x'; MODEL.len()]).unwrap();
    pc.apply(true).unwrap();
    assert_eq!(pc.asks(0), MODEL.len().to_string());
    let (r, seen) = pc.get(MODEL.len());
    assert_eq!(r.unwrap(), None);
    assert_eq!(seen.last().unwrap().received, MODEL.len() as u64);
    assert_eq!(pc.models(), [Some(MODEL.to_vec()), Some(HEBREW.to_vec())]);
}

/// One field, with either kind of key. What it is for, the Murmur server says,
/// and the AI server is asked only once a key is saved for it: the test.
#[test]
fn from_an_empty_profile_to_ready_to_dictate() {
    for (key, for_ai) in [(AI_KEY, true), (PLAIN_KEY, false)] {
        let (d, server, pc) = dirs();
        let (ai, conf) = ai();
        let s = Server::start(&server, &conf);
        s.org_setup(FULL);
        s.model("synthetic", MODEL);
        let pc = Pc::new(pc);
        assert!(!pc.prefs().onboarded && !org::view(&pc).applied);

        let was = pc.prefs();
        let wrong = pc.connect(&s.form("sk-LEAKCHECK-wrong")).unwrap_err();
        assert_eq!(wrong.code, code::UNAUTHORIZED);
        assert_eq!((pc.prefs(), pc.creds.keys.targets().len()), (was, 0));
        let said = pc.connect(&s.form(key)).unwrap();
        assert_eq!(said.line, "AI server: 127.0.0.1, unencrypted");
        assert_eq!(said.note, "");
        let done = pc.apply(false).unwrap();
        assert!(done.model && done.ask.is_empty());
        // One line, and only when a key is missing.
        assert_eq!(done.notes.len(), usize::from(!for_ai), "{done:?}");
        assert!(done.notes.iter().all(|n| n.contains("needs a key")));
        let (seen, note) = pc.install("").unwrap();
        assert!(note.unwrap().starts_with("No Hebrew speech model yet."));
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
        assert_eq!(p.developer.token(), key);
        // In Credential Manager too, for the AI server's address alone.
        let ai_key = credentials::custom_key(&pc.creds);
        assert_eq!(ai_key.as_deref(), for_ai.then_some(key));
        assert!(cc.saved_key_allowed_for(&cc.base_url));
        assert_eq!(p.developer.cloud.openrouter.cleanup.consent_host, "");
        let v = org::view(&pc);
        assert_eq!(v.address, s.addr.to_string());
        assert_eq!(v.name, "Example Org");
        assert!(v.key_saved && v.applied);
        let asked = ai.requests();
        assert_eq!(asked.len(), usize::from(for_ai));
        for r in asked {
            let by = format!("Bearer {key}");
            assert_eq!(
                (r.path(), r.header("authorization")),
                ("/v1/models", Some(&*by))
            );
        }

        // The key is in no file, here or on the server, nor in its log.
        for f in files(&d.0) {
            let bytes = std::fs::read(&f).unwrap();
            let found = bytes.windows(9).any(|w| w == b"LEAKCHECK");
            assert!(!found, "{}", f.display());
        }
        let log = String::from_utf8(LOG.lock().unwrap().clone()).unwrap();
        assert!(!log.is_empty());
        assert!(!log.contains("LEAKCHECK"), "{log}");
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
            "[openrouter]\ncleanup_model = \"example/chat:nitro\"",
            vec!["/developer/cloud/openrouter/cleanup/model".into()],
        ),
        // The phone's settings, and the rest of the file as without them.
        (
            "cleanup_level = \"high\"\n[android]\nbubble_size = 125\nshrink_to_dot = false\n\
             theme = \"light\"\nkeep_both_languages = true\nmax_dictation_minutes = 9\n\
             keep_recordings = 5",
            vec!["/cleanup_level".into()],
        ),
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
    pc.apply(false).unwrap();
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
    let code_of = |r: Result<AiServer, Failure>| r.unwrap_err().code;

    // 1. The server is down: nothing is saved.
    s.down();
    assert_eq!(code_of(pc.connect(&s.form(AI_KEY))), code::CONNECT_FAILED);
    assert_eq!(pc.prefs().developer.server.host, "");
    assert_eq!(credentials::custom_key(&pc.creds), None);
    s.up();
    let wrong = pc.connect(&s.form("sk-LEAKCHECK-wrong"));
    assert_eq!(code_of(wrong), code::UNAUTHORIZED);
    // The AI server is down: said, and the rest goes on.
    drop(ai);
    assert_eq!(
        pc.connect(&s.form(AI_KEY)).unwrap().note,
        "AI server test failed: cannot reach the server. Tell your admin."
    );
    assert_eq!(credentials::custom_key(&pc.creds).as_deref(), Some(AI_KEY));

    // 2. A broken setup file, then no server: not applied. The key isn't
    // needed again.
    s.org_setup("languages = 5");
    assert_eq!(pc.apply(false).unwrap_err().code, code::SERVER_ERROR);
    s.down();
    assert_eq!(pc.apply(false).unwrap_err().code, code::CONNECT_FAILED);
    assert_eq!(pc.state().applied, "");
    s.org_setup("languages = [\"en\"]\n[speech_model_source]\nlibrary = \"synthetic\"\n");
    s.up();
    pc.connect(&s.form("")).unwrap();
    assert!(pc.apply(false).unwrap().model);

    // 3. The library lacks the model: the settings stay, and the person's
    // changes to them too.
    assert_eq!(pc.install("").unwrap_err().text, MODEL_GONE);
    pc.edit(|p| p.languages = vec!["he".into()]);
    s.down();
    assert_eq!(pc.install("").unwrap_err().code, code::CONNECT_FAILED);
    s.model("synthetic", MODEL);
    s.up();
    pc.start_app();
    assert!(
        pc.apply(false).unwrap().model,
        "still to do after a restart"
    );
    pc.install("").unwrap();
    assert!(!pc.apply(false).unwrap().model);
    assert_eq!(pc.prefs().languages, ["he"]);
    assert!(pc.prefs().model_path.is_some());
    // Nothing left to do: a no-op, which still says what the server didn't have.
    let (seen, note) = pc.install("").unwrap();
    assert!(seen.is_empty());
    assert!(note.unwrap().starts_with("No Hebrew speech model yet."));
}

/// The admin revokes or prunes the key between two steps: a plain line, and
/// what that step would have saved isn't.
#[test]
fn a_key_that_ends_during_the_setup_changes_nothing_more() {
    let (_d, server, pc) = dirs();
    let (_ai, conf) = ai();
    let s = Server::start(&server, &conf);
    s.org_setup(FULL);
    s.model("synthetic", MODEL);
    let pc = Pc::new(pc);
    let ended = |f: Failure| {
        assert_eq!(f.code, code::UNAUTHORIZED);
        assert_eq!(
            f.text,
            "The server refused this key. Check it and try again."
        );
    };
    pc.connect(&s.form(AI_KEY)).unwrap();
    s.import(PLAIN_KEY, false, true);
    let was = pc.prefs();
    ended(pc.apply(false).unwrap_err());
    ended(pc.connect(&s.form("")).unwrap_err());
    ended(pc.connect(&s.form(AI_KEY)).unwrap_err());
    assert!(pc.prefs() == was && pc.state() == OrgState::default());

    // The new key goes on, and the old one isn't left with the AI server.
    s.import("sk-LEAKCHECK-new-55d0c1", true, false);
    pc.connect(&s.form("sk-LEAKCHECK-new-55d0c1")).unwrap();
    let ai_key = credentials::custom_key(&pc.creds);
    assert_eq!(ai_key.as_deref(), Some("sk-LEAKCHECK-new-55d0c1"));
    pc.apply(false).unwrap();
    s.import(PLAIN_KEY, false, true);
    ended(pc.install("").unwrap_err());
    assert!(pc.prefs().model_path.is_none() && pc.state().model_pending);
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

/// A typo in the address: the key goes to nobody.
#[test]
fn a_server_that_isnt_murmur_changes_nothing_and_never_sees_the_key() {
    let (_d, _, pc) = dirs();
    let other = MockServer::fixed(Reply::raw(404, ""));
    let pc = Pc::new(pc);
    let before = pc.prefs();
    let form = ConnectForm {
        address: other.url(""),
        key: AI_KEY.into(),
        ..ConnectForm::default()
    };
    let e = pc.connect(&form).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(pc.prefs(), before);
    let asked = other.requests();
    assert_eq!(asked.len(), 1);
    assert!(!format!("{:?}{:?}", asked[0].headers, asked[0].body).contains("LEAKCHECK"));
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

/// The folder's name comes first; it is opened only after a yes to that name.
#[test]
fn a_folder_is_shown_before_it_is_opened() {
    let (d, server, pc) = dirs();
    let s = Server::start(&server, "");
    let named = |folder: &str| {
        s.org_setup(&format!("[speech_model_source]\nfolder = '{folder}'\n"));
    };
    named(r"\\files.example.lan\models\parakeet");
    let pc = Pc::new(pc);
    pc.connect(&s.form(ADMIN)).unwrap();
    assert!(pc.apply(false).unwrap().model);
    let e = pc.install("").unwrap_err();
    assert_eq!(e.code, org::FOLDER);
    assert_eq!(e.text, r"\\files.example.lan\models\parakeet");

    // The admin corrects it before the yes: that was to the old one. The
    // server takes only a Windows path; on Linux this names a folder too.
    let tmp = d.0.file_name().unwrap().to_str().unwrap();
    let folder = match cfg!(windows) {
        true => format!("{} handed out", d.0.display()),
        false => format!(r"C:\{tmp} handed out"),
    };
    let _gone = Tmp(folder.clone().into());
    named(&folder);
    let again = pc.install(&e.text).unwrap_err();
    assert_eq!((again.code.as_str(), &again.text), (org::FOLDER, &folder));

    // Opened: it isn't there, then it has no model. Both are still to do.
    let said = || pc.install(&folder).unwrap_err().text;
    assert!(said().starts_with("Can't open this folder."));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(Path::new(&folder).join("readme.txt"), "x").unwrap();
    assert!(said().starts_with("There is no speech model in this folder."));
    assert!(pc.state().model_pending);
}

/// What an admin corrects while the model is missing reaches the next try.
#[test]
fn a_corrected_model_is_used_on_the_next_try() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "");
    s.model("synthetic", MODEL);
    let model = |id: &str| s.org_setup(&format!("[speech_model_source]\nlibrary = {id:?}\n"));
    model("synthetik");
    let pc = Pc::new(pc);
    pc.connect(&s.form(ADMIN)).unwrap();
    pc.apply(false).unwrap();
    assert_eq!(pc.install("").unwrap_err().text, MODEL_GONE);
    model("synthetic");
    assert!(pc.install("").unwrap().0.contains(&State::Downloading));
    assert!(!pc.state().model_pending);

    // Or the setup stops naming one: said, not "ready".
    model("synthetik");
    pc.edit(|p| p.model_path = None);
    pc.apply(true).unwrap();
    s.org_setup("languages = [\"en\"]\n");
    let (_, note) = pc.install("").unwrap();
    assert!(note.unwrap().starts_with("No speech model yet."));
    assert!(!pc.state().model_pending);
}

/// Setup closed before Finish and run again: it still says what is missing.
#[test]
fn a_second_run_repeats_what_is_still_to_do() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "");
    s.org_setup("[engines]\ntranslate = \"openrouter\"\nsummaries = \"own_ai\"\n");
    let pc = Pc::new(pc);
    pc.creds.set(credentials::OPENROUTER, "sk-or-x").unwrap();
    pc.connect(&s.form(ADMIN)).unwrap();
    let first = pc.apply(false).unwrap();
    assert_eq!(first.ask, [Function::Translate]);
    assert_eq!(first.notes.len(), 2, "{first:?}");
    assert!(first.notes[1].starts_with("No speech model yet."));
    pc.start_app();
    let before = pc.prefs();
    assert_eq!(pc.apply(false).unwrap(), first);
    assert_eq!(pc.prefs(), before);
    // Gone from the server since: only this PC's own part is left.
    std::fs::remove_file(s.dir.join("org-setup.toml")).unwrap();
    let left = pc.apply(false).unwrap();
    assert_eq!((left.ask, left.notes), (vec![], first.notes[1..].to_vec()));
}

/// Any write may fail, or be the last one before a crash.
#[test]
fn a_write_that_fails_loses_no_key_and_a_retry_completes() {
    let (_d, server, pc) = dirs();
    let (ai, conf) = ai();
    let s = Server::start(&server, &conf);
    let new_at = ai.url("");
    for n in 0.. {
        let pc = set_up_before(pc.join(n.to_string()));
        pc.creds.left.store(n, Ordering::SeqCst);
        let r = pc.connect(&s.form(AI_KEY));
        pc.creds.left.store(usize::MAX, Ordering::SeqCst);
        // As it goes on running, then as it starts again from the disk.
        for _ in 0..2 {
            let cc = pc.prefs().developer.cloud.custom_cleanup;
            let key = credentials::custom_key(&pc.creds).expect("no key is lost");
            let elsewhere = if key == AI_KEY { OLD_AT } else { &new_at };
            assert!(!cc.saved_key_allowed_for(elsewhere), "write {n}: {cc:?}");
            pc.start_app();
        }
        let ready = |pc: &Pc| {
            let cc = pc.prefs().developer.cloud.custom_cleanup;
            cc.base_url == ai.url("/v1") && cc.saved_key_allowed_for(&new_at)
        };
        if r.is_ok() {
            assert!(ready(&pc));
            assert_eq!(n, 3, "settings, key, settings");
            break;
        }
        pc.connect(&s.form(AI_KEY)).unwrap();
        assert!(ready(&pc), "write {n}");
        assert_eq!(credentials::custom_key(&pc.creds).as_deref(), Some(AI_KEY));
    }
}

const OLD_AT: &str = "https://old.example.lan";
const NEW_AT: &str = "http://10.0.0.5:4000";

/// A PC with another Murmur server and another AI server, a key for each.
fn set_up_before(at: PathBuf) -> Pc {
    let pc = Pc::new(at);
    pc.edit(|p| {
        let dev = &mut p.developer;
        murmur_windows::openrouter::bind_custom_key(dev, OLD_AT, NOW).unwrap();
        dev.server.host = "murmur.old.example.lan".into();
        dev.server.tls_pin_sha256 = "ab".repeat(32);
        dev.token_dpapi = murmur_windows::secrets::protect("old-murmur-key-0123").unwrap();
    });
    credentials::store_custom_key(&pc.creds, "sk-LEAKCHECK-old", OLD_AT).unwrap();
    pc
}

/// Whichever write fails: the old servers and both old keys are there, now and
/// after a restart, and the setup page is told so. No key in a failed assert.
#[test]
fn a_connect_that_fails_leaves_everything_as_it_was() {
    let (_d, server, dir) = dirs();
    let (_ai, conf) = ai();
    let s = Server::start(&server, &conf);
    for (key, writes) in [(AI_KEY, 3), (PLAIN_KEY, 1)] {
        for n in 0..writes {
            let pc = set_up_before(dir.join(format!("{writes}-{n}")));
            let ai_key = pc.creds.get(credentials::CUSTOM);
            let (dev, view) = (pc.prefs().developer, org::view(&pc));
            pc.creds.left.store(n, Ordering::SeqCst);
            let e = pc.connect(&s.form(key)).unwrap_err();
            pc.creds.left.store(usize::MAX, Ordering::SeqCst);
            assert_eq!((e.code.as_str(), e.text.as_str()), ("", "the disk is full"));
            for when in ["now", "after a restart"] {
                let at = format!("write {n} of {writes}, {when}");
                assert_eq!(org::view(&pc), view, "{at}");
                let now = pc.prefs().developer;
                assert!(now.token() == dev.token(), "{at}: the Murmur key");
                assert!(now == dev, "{at}: the settings");
                assert!(*pc.router.lock().unwrap() == dev, "{at}: the router");
                let same = pc.creds.get(credentials::CUSTOM) == ai_key;
                assert!(same, "{at}: the AI server key");
                pc.start_app();
            }
        }
    }
}

/// A disk that stays full: what can't be put back is said, and only then.
#[test]
fn a_connect_that_cannot_be_undone_says_so() {
    let (_d, server, dir) = dirs();
    let (ai, conf) = ai();
    let s = Server::start(&server, &conf);
    for (n, code) in [(0, ""), (1, org::HALF_SAVED), (2, org::HALF_SAVED)] {
        let pc = set_up_before(dir.join(n.to_string()));
        let file = std::fs::read(pc.prefs_path()).unwrap();
        let dev = pc.prefs().developer;
        pc.creds.stays_full.store(true, Ordering::SeqCst);
        pc.creds.left.store(n, Ordering::SeqCst);
        let e = pc.connect(&s.form(AI_KEY)).unwrap_err();
        assert_eq!(e.code, code, "write {n}");
        assert!(e.text.starts_with("the disk is full"));
        assert!(!e.text.contains("LEAKCHECK"));
        let same = std::fs::read(pc.prefs_path()).unwrap() == file;
        assert_eq!(same, code.is_empty(), "write {n}");
        // Settings show the old server, so that is the one in use.
        assert!(pc.prefs().developer == dev, "write {n}: the settings");
        assert!(*pc.router.lock().unwrap() == dev, "write {n}: the router");
        for _ in 0..2 {
            let cc = pc.prefs().developer.cloud.custom_cleanup;
            let new = credentials::custom_key(&pc.creds).as_deref() == Some(AI_KEY);
            let elsewhere = if new { OLD_AT.into() } else { ai.url("") };
            let goes = credentials::custom_key_to(&pc.creds, &cc, &elsewhere);
            assert!(goes.is_none(), "write {n}: {cc:?}");
            pc.start_app();
        }
        // With space again, Try again does it.
        pc.creds.left.store(usize::MAX, Ordering::SeqCst);
        pc.connect(&s.form(AI_KEY)).unwrap();
        assert!(pc.prefs().developer.token() == AI_KEY);
    }
}

/// The old AI server key can't be read, so it can't be put back once the new
/// one is stored: said, and the rest is as it was.
#[test]
fn an_old_key_that_cannot_be_read_is_not_taken_for_unchanged() {
    let (_d, server, dir) = dirs();
    let (_ai, conf) = ai();
    let s = Server::start(&server, &conf);
    for (n, code) in [(0, ""), (1, ""), (2, org::HALF_SAVED)] {
        let pc = set_up_before(dir.join(n.to_string()));
        let dev = pc.prefs().developer;
        pc.creds.unreadable.store(true, Ordering::SeqCst);
        pc.creds.left.store(n, Ordering::SeqCst);
        let e = pc.connect(&s.form(AI_KEY)).unwrap_err();
        assert_eq!(e.code, code, "write {n}");
        pc.start_app();
        assert!(pc.prefs().developer == dev, "write {n}: the settings");
    }
}

/// Settings › Engines: a key typed there, whichever write fails.
#[test]
fn an_engines_key_that_cannot_be_saved_leaves_the_old_one() {
    let (_d, _, dir) = dirs();
    let save = |pc: &Pc| murmur_windows::undo::save_ai_key(pc, NEW_AT, AI_KEY, NOW);
    for (n, stays_full) in [(2, false), (1, false), (0, false), (1, true), (2, true)] {
        let pc = set_up_before(dir.join(format!("{n}-{stays_full}")));
        pc.engines.store(true, Ordering::SeqCst);
        let (dev, ai_key) = (pc.prefs().developer, pc.creds.get(credentials::CUSTOM));
        pc.creds.stays_full.store(stays_full, Ordering::SeqCst);
        pc.creds.left.store(n, Ordering::SeqCst);
        let e = save(&pc).unwrap_err();
        let same = pc.creds.get(credentials::CUSTOM) == ai_key;
        assert_eq!(same, !(stays_full && n == 2), "write {n}: the key");
        assert_eq!(e.half, stays_full, "write {n}");
        let said = e.line.contains("Not everything could be put back");
        assert_eq!(said, stays_full, "write {n}: {}", e.line);
        assert!(pc.prefs().developer == dev, "write {n}: the settings");
        assert!(*pc.router.lock().unwrap() == dev, "write {n}: the router");
        pc.creds.left.store(usize::MAX, Ordering::SeqCst);
        save(&pc).unwrap();
        let cc = pc.prefs().developer.cloud.custom_cleanup;
        assert!(cc.saved_key_allowed_for(NEW_AT));
        assert!(credentials::custom_key(&pc.creds).as_deref() == Some(AI_KEY));
    }
}

/// The developer settings, the router's and the stored AI server key.
fn saved(pc: &Pc) -> (DevSettings, DevSettings, Result<Option<String>, String>) {
    let router = pc.router.lock().unwrap().clone();
    (
        pc.prefs().developer,
        router,
        pc.creds.get(credentials::CUSTOM),
    )
}

/// Settings › Engines: Remove takes the key away first. When the settings
/// can't be saved after it, the key is back, or the line says that it isn't.
#[test]
fn a_key_that_cannot_be_removed_stays() {
    let (_d, _, dir) = dirs();
    let clear = |pc: &Pc| murmur_windows::undo::clear_ai_key(pc, NOW);
    for (n, stays_full) in [(0, false), (1, false), (0, true), (1, true)] {
        let pc = set_up_before(dir.join(format!("{n}-{stays_full}")));
        pc.engines.store(true, Ordering::SeqCst);
        // Another server's address since, so removing the key says yes to it.
        pc.edit(|p| {
            let cc = &mut p.developer.cloud.custom_cleanup;
            cc.move_to(murmur_router::cloud::custom_server_address(NEW_AT).unwrap());
        });
        let was = saved(&pc);
        pc.creds.stays_full.store(stays_full, Ordering::SeqCst);
        pc.creds.left.store(n, Ordering::SeqCst);
        let e = clear(&pc).unwrap_err();
        // Only the key that was gone and can't be written again is lost.
        let half = stays_full && n == 1;
        assert_eq!(e.half, half, "write {n}, stays full: {stays_full}");
        assert_eq!(e.line.contains("Not everything could be put back"), half);
        for when in ["now", "after a restart"] {
            let now = saved(&pc);
            assert!(now.0 == was.0, "write {n}, {when}: the settings");
            assert!(now.1 == was.1, "write {n}, {when}: the router");
            assert_eq!(now.2 == was.2, !half, "write {n}, {when}: the key");
            pc.start_app();
        }
        pc.creds.left.store(usize::MAX, Ordering::SeqCst);
        clear(&pc).unwrap();
        assert!(credentials::custom_key(&pc.creds).is_none());
        assert!(pc.prefs().developer.cloud.custom_cleanup.consent_ok());
    }
}

fn save_ai_server(pc: &Pc, base_url: &str, key: Option<&str>) -> Result<(), NotSaved> {
    let form = murmur_windows::openrouter::CustomCleanupForm {
        base_url: base_url.into(),
        model: "synthetic-chat".into(),
        timeout_ms: 4000,
        ..Default::default()
    };
    murmur_windows::undo::save_ai_server(pc, &form, key, NOW)
}

fn typed_in_setup(pc: &Pc) -> Result<(), NotSaved> {
    save_ai_server(pc, NEW_AT, Some(AI_KEY))
}

/// Settings › Engines: the address and models without a key typed.
#[test]
fn ai_server_fields_that_cannot_be_saved_leave_the_old_ones() {
    let (_d, _, dir) = dirs();
    for has_key in [true, false] {
        for stays_full in [false, true] {
            let at = format!("key: {has_key}, stays full: {stays_full}");
            let pc = set_up_before(dir.join(format!("{has_key}-{stays_full}")));
            pc.engines.store(true, Ordering::SeqCst);
            if !has_key {
                pc.creds.delete(credentials::CUSTOM).unwrap();
            }
            let was = saved(&pc);
            pc.creds.stays_full.store(stays_full, Ordering::SeqCst);
            pc.creds.left.store(0, Ordering::SeqCst);
            let e = save_ai_server(&pc, NEW_AT, None).unwrap_err();
            assert_eq!((e.line.as_str(), e.half), ("the disk is full", false));
            pc.creds.left.store(usize::MAX, Ordering::SeqCst);
            assert!(saved(&pc) == was, "{at}: now");
            pc.start_app();
            assert!(saved(&pc) == was, "{at}: after a restart");

            // Saved: the new address has a yes only without another server's key.
            save_ai_server(&pc, NEW_AT, None).unwrap();
            let (dev, router, key) = saved(&pc);
            let cc = dev.cloud.custom_cleanup.clone();
            assert_eq!(cc.host(), "10.0.0.5", "{at}");
            assert_eq!(cc.model, "synthetic-chat", "{at}");
            assert_eq!(cc.consent_ok(), !has_key, "{at}");
            assert_eq!(cc.stt_consent_ok(), !has_key, "{at}");
            assert!(router == dev && key == was.2, "{at}");
        }
    }
}

/// A form that is refused is no save that failed: nothing is written.
#[test]
fn a_refused_ai_server_form_writes_nothing() {
    let (_d, _, dir) = dirs();
    let pc = set_up_before(dir);
    pc.engines.store(true, Ordering::SeqCst);
    let was = saved(&pc);
    let file = std::fs::read(pc.prefs_path()).unwrap();
    pc.creds.left.store(9, Ordering::SeqCst);
    // Without a key an empty address is fine: not set up yet.
    for (url, key) in [
        ("not a url", None),
        ("not a url", Some(AI_KEY)),
        ("", Some(AI_KEY)),
    ] {
        let e = save_ai_server(&pc, url, key).unwrap_err();
        assert!(e.line.starts_with("Base URL: ") && !e.half, "{}", e.line);
        let left = pc.creds.left.load(Ordering::SeqCst);
        assert_eq!(left, 9, "{url:?}, key: {}: no write", key.is_some());
        assert!(saved(&pc) == was);
        assert!(std::fs::read(pc.prefs_path()).unwrap() == file);
    }
}

/// Setup's AI cleanup step: the key, its address and the model, or none.
#[test]
fn an_ai_server_that_cannot_be_saved_in_setup_changes_nothing() {
    let (_d, _, dir) = dirs();
    // An old key with an address of its own, and one from before D228.
    for bound in [true, false] {
        for stays_full in [false, true] {
            for n in 0.. {
                let at = format!("write {n}, bound: {bound}, stays full: {stays_full}");
                let pc = set_up_before(dir.join(at.replace([',', ':', ' '], "-")));
                pc.engines.store(true, Ordering::SeqCst);
                if !bound {
                    pc.creds
                        .set(credentials::CUSTOM, "sk-LEAKCHECK-old")
                        .unwrap();
                }
                let was = saved(&pc);
                pc.creds.stays_full.store(stays_full, Ordering::SeqCst);
                pc.creds.left.store(n, Ordering::SeqCst);
                let r = typed_in_setup(&pc);
                pc.creds.left.store(usize::MAX, Ordering::SeqCst);
                let Err(e) = r else {
                    assert!(n > 0, "{at}");
                    let cc = pc.prefs().developer.cloud.custom_cleanup;
                    assert_eq!(cc.model, "synthetic-chat");
                    assert!(cc.saved_key_allowed_for(NEW_AT));
                    assert!(credentials::custom_key(&pc.creds).as_deref() == Some(AI_KEY));
                    break;
                };
                assert_eq!(e.half, stays_full && n > 0, "{at}");
                let now = saved(&pc);
                assert!(now.0 == was.0, "{at}: the settings");
                assert!(now.1 == was.1, "{at}: the router");
                if !e.half {
                    assert!(now.2 == was.2, "{at}: the key");
                    pc.start_app();
                    assert!(saved(&pc) == was, "{at}: after a restart");
                }
            }
        }
    }
}

/// The settings file can't be written again but the key can: an old key without
/// an address of its own still doesn't go to the new server (D121, D228).
#[test]
fn an_old_key_put_back_never_goes_to_the_new_server() {
    let (_d, _, dir) = dirs();
    for n in 0.. {
        let pc = set_up_before(dir.join(n.to_string()));
        pc.engines.store(true, Ordering::SeqCst);
        let old = "sk-LEAKCHECK-old";
        pc.creds.set(credentials::CUSTOM, old).unwrap();
        pc.creds.settings_left.store(n, Ordering::SeqCst);
        if typed_in_setup(&pc).is_ok() {
            assert_eq!(n, 2, "settings before and after the key");
            break;
        }
        for when in ["now", "after a restart"] {
            let at = format!("write {n}, {when}");
            assert!(
                credentials::custom_key(&pc.creds).as_deref() == Some(old),
                "{at}"
            );
            let cc = pc.prefs().developer.cloud.custom_cleanup;
            let goes = credentials::custom_key_to(&pc.creds, &cc, NEW_AT);
            assert!(goes.is_none(), "{at}");
            pc.start_app();
        }
    }
}

/// Setup's "Keep my old setup" after the AI server was changed (D253): its
/// address, models, consents and key are back, or all still the run's. At no
/// write does a key get an address it isn't for (D228).
#[test]
fn keep_puts_the_ai_server_back_whole_or_not_at_all() {
    let (_d, _, dir) = dirs();
    let old = "sk-LEAKCHECK-old";
    // An old key with an address of its own, one from before D228, and none.
    for had in ["bound", "unbound", "no key"] {
        for stays_full in [false, true] {
            for n in 0.. {
                let at = format!("write {n}, {had}, stays full: {stays_full}");
                let pc = set_up_before(dir.join(at.replace([',', ':', ' '], "-")));
                pc.engines.store(true, Ordering::SeqCst);
                pc.edit(|p| {
                    p.developer
                        .functions
                        .0
                        .insert(Function::Speech, Engine::OwnAi);
                });
                match had {
                    "unbound" => pc.creds.set(credentials::CUSTOM, old).unwrap(),
                    "no key" => pc.creds.delete(credentials::CUSTOM).unwrap(),
                    _ => {}
                }
                let was = saved(&pc);
                let snap = AiServerSnapshot::of(&pc).unwrap();
                typed_in_setup(&pc).unwrap();
                let run = saved(&pc);

                pc.creds.stays_full.store(stays_full, Ordering::SeqCst);
                pc.creds.left.store(n, Ordering::SeqCst);
                let r = snap.restore(&pc);
                pc.creds.left.store(usize::MAX, Ordering::SeqCst);
                for when in ["now", "after a restart"] {
                    let cc = pc.prefs().developer.cloud.custom_cleanup;
                    let goes = |to| credentials::custom_key_to(&pc.creds, &cc, to);
                    assert!(goes(NEW_AT).as_deref() != Some(old), "{at}, {when}");
                    assert!(goes(OLD_AT).as_deref() != Some(AI_KEY), "{at}, {when}");
                    let now = saved(&pc);
                    match &r {
                        Ok(()) => {
                            assert!(now == was, "{at}, {when}");
                            let key = (had != "no key").then_some(old);
                            assert!(goes(OLD_AT).as_deref() == key, "{at}, {when}");
                        }
                        Err(e) if !e.half => assert!(now == run, "{at}, {when}"),
                        Err(_) => assert!(stays_full && n > 0, "{at}, {when}"),
                    }
                    pc.start_app();
                }
                if r.is_ok() {
                    assert_eq!(n, 2, "the settings, then the key");
                    break;
                }
            }
        }
    }
}

/// There was no AI server, and speech is on the run's one when Keep is pressed.
#[test]
fn keep_can_put_back_no_ai_server() {
    let (_d, _, dir) = dirs();
    let pc = Pc::new(dir);
    let was = pc.prefs().developer.cloud.custom_cleanup;
    let snap = AiServerSnapshot::of(&pc).unwrap();
    typed_in_setup(&pc).unwrap();
    pc.edit(|p| {
        p.developer
            .functions
            .0
            .insert(Function::Speech, Engine::OwnAi);
    });
    snap.restore(&pc).unwrap();
    assert!(pc.prefs().developer.cloud.custom_cleanup == was);
    assert!(credentials::custom_key(&pc.creds).is_none());
}

/// The keys stay in memory only while setup is open: without them there is
/// nothing to restore, and a new run that can't read them has no old ones.
#[test]
fn setup_forgets_the_servers_when_it_closes() {
    let (_d, _, dir) = dirs();
    let pc = set_up_before(dir);
    let kept = SetupServers::default();
    assert!(kept.get().is_err());
    kept.remember(&pc).unwrap();
    let (server, _) = kept.get().unwrap();
    assert!(server == ServerSnapshot::of(&pc.prefs().developer));
    kept.forget();
    assert!(kept.get().is_err());

    kept.remember(&pc).unwrap();
    pc.creds.unreadable.store(true, Ordering::SeqCst);
    assert!(kept.remember(&pc).is_err());
    assert!(kept.get().is_err());
}

/// A key that can't be read couldn't be put back: there is no snapshot.
#[test]
fn an_unreadable_ai_key_gives_no_snapshot() {
    let (_d, _, dir) = dirs();
    let pc = set_up_before(dir);
    pc.creds.unreadable.store(true, Ordering::SeqCst);
    assert!(AiServerSnapshot::of(&pc).is_err());
}

/// The server's admin sets up their own PC with their imported key.
#[test]
fn a_saved_admin_key_stays() {
    let (_d, server, pc) = dirs();
    let (_ai, conf) = ai();
    let s = Server::start(&server, &conf);
    let pc = Pc::new(pc);
    pc.connect(&s.form(ADMIN)).unwrap();
    pc.connect(&s.form(AI_KEY)).unwrap();
    assert_eq!(pc.prefs().developer.token(), ADMIN);
    assert_eq!(credentials::custom_key(&pc.creds).as_deref(), Some(AI_KEY));
}

/// Typed with its scheme it is still the saved server.
#[test]
fn a_scheme_in_the_address_drops_no_saved_key() {
    let (_d, server, pc) = dirs();
    let (_ai, conf) = ai();
    let s = Server::start(&server, &conf);
    let pc = Pc::new(pc);
    let typed = |scheme: &str, key: &str| ConnectForm {
        address: format!("{scheme}{}", s.addr),
        ..s.form(key)
    };
    pc.connect(&s.form(ADMIN)).unwrap();
    pc.connect(&typed("http://", AI_KEY)).unwrap();
    assert_eq!(pc.prefs().developer.token(), ADMIN);
    // With https:// the saved key gets as far as the connection, which this
    // server doesn't have. From https:// to http:// it doesn't go along.
    let why = |f| pc.connect(&f).unwrap_err().text;
    assert_ne!(why(typed("https://", "")), "Type your Murmur key.");
    pc.edit(|p| p.developer.server.host = format!("https://{}", s.addr.ip()));
    assert_ne!(why(typed("wss://", "")), "Type your Murmur key.");
    assert_eq!(why(typed("http://", "")), "Type your Murmur key.");
}

/// Connecting again at a plain address keeps the certificate pin saved with
/// it. Another server doesn't get it.
#[test]
fn a_plain_address_keeps_the_saved_pin() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "");
    let pc = Pc::new(pc);
    let pin = "ab".repeat(32);
    pc.connect(&s.form(ADMIN)).unwrap();
    pc.edit(|p| p.developer.server.tls_pin_sha256 = pin.clone());
    pc.connect(&s.form(ADMIN)).unwrap();
    assert_eq!(pc.prefs().developer.server.tls_pin_sha256, pin);
    // Another server's certificate is another one.
    pc.edit(|p| p.developer.server.host = "192.0.2.9".into());
    pc.connect(&s.form(ADMIN)).unwrap();
    assert_eq!(pc.prefs().developer.server.tls_pin_sha256, "");
}

/// The saved AI server key goes out with the audio, so an AI server it isn't for gets
/// no audio either, whatever the setup puts there.
#[test]
fn audio_takes_no_key_to_an_ai_server_it_isnt_for() {
    for f in ["speech", "meetings"] {
        for (mine, named) in [
            ("https://mine.example.lan", "https://ai.example.lan"),
            ("https://10.0.0.5", "http://10.0.0.5:4000"),
        ] {
            let (_d, server, pc) = dirs();
            let s = Server::start(&server, &format!("ai_url = {named:?}"));
            s.org_setup(&format!(
                "[engines]\n{f} = \"own_ai\"\n[ai]\nspeech_model = \"m\"\n"
            ));
            let pc = Pc::new(pc).with_model();
            credentials::store_custom_key(&pc.creds, "sk-LEAKCHECK-mine", mine).unwrap();
            pc.edit(|p| {
                let dev = &mut p.developer;
                murmur_windows::openrouter::bind_custom_key(dev, mine, NOW).unwrap();
                // An older yes to audio there.
                let at = murmur_router::cloud::custom_server_address(named).unwrap();
                dev.cloud.custom_cleanup.stt_consent_host = at.host;
            });
            let allowed = || {
                let cc = pc.prefs().developer.cloud.custom_cleanup;
                assert!(cc.base_url.starts_with(named), "{cc:?}");
                cc.consent_ok() || cc.stt_consent_ok()
            };
            pc.connect(&s.form(ADMIN)).unwrap();
            assert!(!allowed(), "{f} at {named}, connected");
            for again in [false, true] {
                let done = pc.apply(again).unwrap();
                assert!(done.notes[0].contains("needs a key"), "{done:?}");
                assert!(!allowed(), "{f} at {named}, again: {again}");
            }
        }
    }
}

/// A yes to an unencrypted public address is for that address.
#[test]
fn an_unencrypted_public_address_waits_for_its_own_yes() {
    let (_d, _, pc) = dirs();
    let pc = Pc::new(pc);
    // TEST-NET-3: it goes nowhere.
    let to = |plain_ok: &str| {
        let f = ConnectForm {
            address: "http://203.0.113.5".into(),
            key: AI_KEY.into(),
            plain_ok: plain_ok.into(),
            ..ConnectForm::default()
        };
        pc.connect(&f).unwrap_err().code
    };
    assert_eq!(to(""), PLAINTEXT);
    assert_eq!(to("http://203.0.113.6"), PLAINTEXT);
    assert_eq!(to("http://203.0.113.5"), code::CONNECT_FAILED);
}

/// D234: a public `http://` AI server is asked about, and until the yes to
/// this very address the app is as it was.
#[test]
fn a_public_ai_address_without_tls_is_asked_about() {
    let (_d, server, pc) = dirs();
    let mut s = Server::start(&server, "ai_url = \"http://203.0.113.5:4000\"");
    let pc = Pc::new(pc);
    let asks = |f: &ConnectForm, ai: &str| {
        let e = pc.connect(f).unwrap_err();
        assert_eq!((e.code.as_str(), e.text.as_str()), ("ai_plaintext", ai));
    };
    let yes = |ai: &str| ConnectForm {
        ai_plain_ok: ai.into(),
        ..s.form(ADMIN)
    };
    let ai = "http://203.0.113.5:4000/v1";
    let was = serde_json::to_value(pc.prefs()).unwrap();
    asks(&s.form(ADMIN), ai);
    asks(&yes("http://203.0.113.5:4001/v1"), ai);
    assert_eq!(serde_json::to_value(pc.prefs()).unwrap(), was);
    assert_eq!(pc.creds.keys.targets().len(), 0, "no key is saved");

    let said = pc.connect(&yes(ai)).unwrap();
    assert_eq!(said.line, "AI server: 203.0.113.5, unencrypted");
    let saved_ai = |pc: &Pc| pc.prefs().developer.cloud.custom_cleanup;
    assert_eq!(saved_ai(&pc).base_url, ai);
    // The app's own AI server now: no question, until the address changes.
    assert_eq!(pc.connect(&s.form("")).unwrap(), said);
    s.down();
    s.configure("ai_url = \"http://203.0.113.5:4001\"");
    s.up();
    asks(&s.form(""), "http://203.0.113.5:4001/v1");
    assert_eq!(saved_ai(&pc).base_url, ai);
}

#[test]
fn a_key_typed_for_https_does_not_follow_to_http() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "ai_url = \"http://10.0.0.5:4000\"");
    let pc = Pc::new(pc);
    let mine = "https://10.0.0.5";
    pc.edit(|p| murmur_windows::openrouter::bind_custom_key(&mut p.developer, mine, NOW).unwrap());
    credentials::store_custom_key(&pc.creds, "sk-LEAKCHECK-mine", mine).unwrap();
    let said = pc.connect(&s.form(ADMIN)).unwrap();
    assert_eq!(said.line, "AI server: 10.0.0.5, unencrypted");
    let cc = pc.prefs().developer.cloud.custom_cleanup;
    assert_eq!(cc.base_url, "http://10.0.0.5:4000/v1");
    assert!(!cc.saved_key_allowed_for(&cc.base_url));
}

/// A key that is for the Murmur server only: the AI server's address and
/// models are set, and a line says the key may be missing.
#[test]
fn a_plain_murmur_key_sets_the_ai_server_without_a_key() {
    let (_d, server, pc) = dirs();
    let s = Server::start(&server, "ai_url = \"https://ai.example.lan\"");
    s.org_setup("[engines]\ncleanup = \"own_ai\"\n[ai]\nchat_model = \"m\"\n");
    let pc = Pc::new(pc).with_model();
    pc.connect(&s.form(ADMIN)).unwrap();
    let done = pc.apply(false).unwrap();
    assert_eq!(done.notes.len(), 1, "{done:?}");
    assert!(done.notes[0].contains("needs a key"));
    assert_eq!(credentials::custom_key(&pc.creds), None);
    assert_eq!(pc.engine(Function::Cleanup), Some(Engine::OwnAi));

    // A key the person typed for another AI server never goes there.
    let mine = "https://mine.example.lan";
    pc.edit(|p| murmur_windows::openrouter::bind_custom_key(&mut p.developer, mine, NOW).unwrap());
    credentials::store_custom_key(&pc.creds, "sk-LEAKCHECK-mine", mine).unwrap();
    pc.connect(&s.form("")).unwrap();
    let cc = pc.prefs().developer.cloud.custom_cleanup;
    assert_eq!(cc.base_url, "https://ai.example.lan/v1");
    assert!(!cc.saved_key_allowed_for(&cc.base_url));
    assert_eq!(pc.apply(true).unwrap().notes, done.notes);
}

/// Connected before the admin imported that key for the AI server too: it needs
/// no typing again. A key the person has for an AI server stays.
#[test]
fn the_saved_murmur_key_is_used_for_the_ai_server_too() {
    let (_d, server, pc) = dirs();
    let (ai, conf) = ai();
    let s = Server::start(&server, &conf);
    s.org_setup("[engines]\ncleanup = \"own_ai\"\n[ai]\nchat_model = \"m\"\n");
    let pc = Pc::new(pc).with_model();
    pc.connect(&s.form(PLAIN_KEY)).unwrap();
    assert!(pc.apply(false).unwrap().notes[0].contains("needs a key"));
    s.import(PLAIN_KEY, true, false);
    pc.connect(&s.form("")).unwrap();
    let ai_key = || credentials::custom_key(&pc.creds).unwrap();
    assert_eq!(ai_key(), PLAIN_KEY);
    assert_eq!(pc.apply(true).unwrap().notes, [""; 0]);
    assert_eq!(ai.count(), 1, "the test");

    credentials::store_custom_key(&pc.creds, "sk-LEAKCHECK-mine", &ai.url("")).unwrap();
    pc.connect(&s.form("")).unwrap();
    assert_eq!((ai_key().as_str(), ai.count()), ("sk-LEAKCHECK-mine", 1));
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
        done.notes[0].starts_with("The server names no AI server this PC can use."),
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
        assert_eq!(to(good), "Type your Murmur key.", "{good}");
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
            said != "Type your Murmur key." && !said.is_empty(),
            "{bad}: {said}"
        );
    }
}
