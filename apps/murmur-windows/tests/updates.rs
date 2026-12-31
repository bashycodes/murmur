//! App updates (D232): the app's check and its one click against a real
//! in-process murmur-server. Every release here is signed with a THROWAWAY
//! TEST KEY made for one test; no build of the app knows any of them.
#![cfg(feature = "tls")]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use murmur_protocol::updates::{SignedUpdate, UPDATE_FILE, WINDOWS_X64};
use murmur_remote::updates::UpdateKey;
use murmur_router::ServerConfig;
use murmur_windows::notes::{AutoSave, NoteStore};
use murmur_windows::updates::{start_installer, Busy, Host, Updates, View};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;
use sha2::{Digest, Sha256};

const TOKEN: &str = "test-token-0123456789abcdef";
const NOW: &str = "2.0.0";
const SETUP: &str = "Murmur_x64-setup.exe";
const APK: &str = "murmur-android.apk";

type OnShow = Box<dyn Fn(&View) + Send>;

/// The app around it, as the test wants it.
#[derive(Default)]
struct App {
    server: Mutex<Option<ServerConfig>>,
    /// What `busy` answers next, the last one for good.
    busy: Mutex<Vec<Option<Busy>>>,
    shown: Mutex<Vec<View>>,
    /// The bytes of every installer started.
    ran: Mutex<Vec<Vec<u8>>>,
    /// Called at each view shown, e.g. to change a file at that moment.
    on_show: Mutex<Option<OnShow>>,
    /// Start the file for real, as the app does, and keep it here.
    real: AtomicBool,
    started: Mutex<Option<std::process::Child>>,
    notes: OnceLock<Arc<AutoSave>>,
    /// The installer started with a note not written yet.
    unwritten: AtomicBool,
}

impl Host for App {
    fn server(&self) -> Option<ServerConfig> {
        self.server.lock().unwrap().clone()
    }
    fn busy(&self) -> Option<Busy> {
        let mut b = self.busy.lock().unwrap();
        match b.len() {
            0 => None,
            1 => b[0],
            _ => b.remove(0),
        }
    }
    fn show(&self, v: &View) {
        if let Some(f) = &*self.on_show.lock().unwrap() {
            f(v);
        }
        self.shown.lock().unwrap().push(v.clone());
    }
    fn notes(&self) -> Arc<AutoSave> {
        let none = || Arc::new(AutoSave::new(NoteStore::new("no-notes"), 0));
        self.notes.get_or_init(none).clone()
    }
    fn run(&self, installer: &Path) -> Result<(), String> {
        let unwritten = self.notes().has_pending();
        self.unwritten.store(unwritten, Ordering::SeqCst);
        if self.real.load(Ordering::SeqCst) {
            *self.started.lock().unwrap() = Some(start_installer(installer)?);
        }
        let bytes = std::fs::read(installer).unwrap();
        self.ran.lock().unwrap().push(bytes);
        Ok(())
    }
}

struct Server {
    handle: murmur_server::ServerHandle,
    _rt: tokio::runtime::Runtime,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.handle.kill();
    }
}

/// A server with a release folder, and an app of version [`NOW`] that uses it.
struct World {
    dir: PathBuf,
    signer: Ed25519KeyPair,
    app: Arc<App>,
    updates: Arc<Updates>,
    server: Option<Server>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn test_key() -> (Ed25519KeyPair, UpdateKey) {
    let mut seed = [0; 32];
    getrandom::getrandom(&mut seed).unwrap();
    let signer = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    // RFC 8410: what comes before an Ed25519 key in a PUBLIC KEY file.
    let mut der = vec![48, 42, 48, 5, 6, 3, 43, 101, 112, 3, 33, 0];
    der.extend(signer.public_key().as_ref());
    let pem = format!(
        "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
        STANDARD.encode(der)
    );
    (signer, UpdateKey::from_pem(&pem).unwrap())
}

fn installer() -> Vec<u8> {
    (0..2_000_000u32).map(|i| (i % 249) as u8).collect()
}

fn sha(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}

fn world() -> World {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("murmur-updates-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("release")).unwrap();
    let (signer, key) = test_key();
    let app = Arc::new(App::default());
    let updates = Updates::new(
        app.clone(),
        Some(key),
        NOW,
        dir.join("updates"),
        Duration::from_millis(5),
    );
    let mut w = World {
        dir,
        signer,
        app,
        updates: Arc::new(updates.unwrap()),
        server: None,
    };
    w.serve(true);
    w
}

impl World {
    fn serve(&mut self, updates: bool) {
        let cfg = murmur_server::Config {
            bind: vec!["127.0.0.1:0".into()],
            token: Some(TOKEN.into()),
            model: murmur_core::config::ModelConfig {
                asr_backend: murmur_core::config::AsrBackend::Mock { text: "x".into() },
                ..Default::default()
            },
            updates: updates.then(|| self.dir.join("release")),
            ..Default::default()
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let handle = rt.block_on(async {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            murmur_server::serve(cfg, vec![l]).await.unwrap()
        });
        self.use_server(handle.addr().port(), TOKEN);
        self.server = Some(Server { handle, _rt: rt });
    }

    fn use_server(&self, port: u16, token: &str) {
        *self.app.server.lock().unwrap() = Some(ServerConfig {
            host: "127.0.0.1".into(),
            port,
            token: token.into(),
            ..Default::default()
        });
    }

    fn write_setup(&self, bytes: &[u8]) {
        std::fs::write(self.dir.join("release").join(SETUP), bytes).unwrap();
    }

    /// Offer `version`, whose installer should be `bytes`.
    fn release(&self, version: &str, bytes: &[u8]) {
        self.write_setup(bytes);
        self.sign(version, WINDOWS_X64, bytes.len(), &sha(bytes));
    }

    fn sign(&self, version: &str, platform: &str, size: usize, sha: &str) {
        std::fs::write(self.dir.join("release").join(APK), b"apk").unwrap();
        let sha_of_apk = self::sha(b"apk");
        let manifest = json!({
            "version": version,
            "notes": "### Added\n\n- Windows: a new button (D1).\n- Android: phone only.\n- Both: more.",
            // Other apps' files and fields from the future are skipped.
            "files": [
                {"platform": "android-arm64", "name": APK, "size": 3, "sha256": sha_of_apk, "x": 1},
                {"platform": platform, "name": SETUP, "size": size, "sha256": sha},
            ],
        })
        .to_string();
        let signature = STANDARD.encode(self.signer.sign(manifest.as_bytes()));
        self.put(&SignedUpdate {
            manifest,
            signature,
        });
    }

    fn put(&self, u: &SignedUpdate) {
        let text = serde_json::to_string(u).unwrap();
        std::fs::write(self.dir.join("release").join(UPDATE_FILE), text).unwrap();
    }

    fn signed(&self) -> SignedUpdate {
        let text = std::fs::read(self.dir.join("release").join(UPDATE_FILE)).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    fn offered(&self, version: &str) -> bool {
        matches!(self.updates.view(), View::Available { version: v, .. } if v == version)
    }

    fn ran(&self) -> usize {
        self.app.ran.lock().unwrap().len()
    }

    /// The files the app keeps for itself.
    fn kept(&self) -> Vec<String> {
        let d = std::fs::read_dir(self.dir.join("updates"));
        d.into_iter()
            .flatten()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

fn failed(v: &View) -> &str {
    match v {
        View::Failed { error, .. } => error,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_newer_version_is_offered_and_one_click_installs_it() {
    let w = world();
    w.release("2.1.0", &installer());
    assert!(w.updates.check());
    let offer = View::Available {
        version: "2.1.0".into(),
        notes: vec!["a new button.".into(), "Both: more.".into()],
    };
    assert_eq!(w.updates.view(), offer);
    assert_eq!(w.ran(), 0, "nothing without the click");
    // Asking again shows nothing new.
    assert!(w.updates.check());
    assert_eq!(*w.app.shown.lock().unwrap(), [offer]);

    w.updates.install();
    assert_eq!(*w.app.ran.lock().unwrap(), [installer()]);
    assert_eq!(w.kept(), ["Murmur-2.1.0-setup.exe"]);
    let version = "2.1.0".to_string();
    assert_eq!(w.updates.view(), View::Installing { version });
    // The app is quitting: another click or a check changes nothing.
    w.updates.install();
    w.updates.check();
    assert_eq!(w.ran(), 1);
    assert!(matches!(w.updates.view(), View::Installing { .. }));
}

/// The installer may end the app before it writes them.
#[test]
fn what_is_typed_in_a_note_is_written_before_the_installer_starts() {
    let w = world();
    let store = NoteStore::new(w.dir.join("notes"));
    // Not due for an hour.
    let notes = Arc::new(AutoSave::new(store.clone(), 3_600_000));
    assert!(w.app.notes.set(notes.clone()).is_ok());
    notes.edit("quick", "just typed", 0).unwrap();
    w.release("2.1.0", &installer());
    w.updates.check();
    w.updates.install();
    assert_eq!(w.ran(), 1);
    assert!(!w.app.unwritten.load(Ordering::SeqCst));
    assert_eq!(store.load("quick").unwrap(), "just typed");
}

#[test]
fn the_same_or_an_older_version_is_not_offered() {
    let w = world();
    std::fs::create_dir_all(w.dir.join("updates")).unwrap();
    std::fs::write(w.dir.join("updates/Murmur-2.0.0-setup.exe"), "old").unwrap();
    for v in ["2.0.0", "1.9.9", "1.10.0"] {
        w.release(v, b"setup");
        assert!(w.updates.check());
        assert_eq!(w.updates.view(), View::None, "{v}");
    }
    assert!(
        w.kept().is_empty(),
        "the installed version's installer goes"
    );
    w.updates.install();
    assert_eq!(w.ran(), 0);
    assert!(w.app.shown.lock().unwrap().is_empty());
    // 10 is more than 9, and a release withdrawn from the folder goes away.
    w.release("2.0.10", b"setup");
    w.updates.check();
    assert!(w.offered("2.0.10"));
    w.release("2.0.0", b"setup");
    w.updates.check();
    assert_eq!(w.updates.view(), View::None);
}

#[test]
fn a_release_for_other_platforms_only_is_not_offered() {
    let w = world();
    w.release("2.1.0", b"setup");
    w.sign("2.1.0", "android", 5, &sha(b"setup"));
    assert!(w.updates.check());
    assert_eq!(w.updates.view(), View::None);
}

#[test]
fn a_bad_signature_shows_and_runs_nothing() {
    let w = world();
    w.release("2.1.0", b"setup");
    let good = w.signed();
    // Another version, another key's signature, none.
    let mut changed = good.clone();
    changed.manifest = good.manifest.replace("2.1.0", "2.2.0");
    let (other, _) = test_key();
    let mut foreign = good.clone();
    foreign.signature = STANDARD.encode(other.sign(good.manifest.as_bytes()));
    let mut none = good.clone();
    none.signature = String::new();
    for bad in [changed, foreign, none] {
        w.put(&bad);
        assert!(w.updates.check());
        assert_eq!(w.updates.view(), View::None);
        w.updates.install();
    }
    assert_eq!(w.ran(), 0);
    w.put(&good);
    w.updates.check();
    assert!(w.offered("2.1.0"));
}

#[test]
fn another_file_than_the_signed_one_is_refused() {
    let w = world();
    // The right size, other bytes.
    w.release("2.1.0", &installer());
    w.updates.check();
    w.write_setup(&vec![7; installer().len()]);
    w.updates.install();
    assert!(failed(&w.updates.view()).contains("isn't the signed one"));
    assert!(w.kept().is_empty());
    // Another size: the server no longer serves the release.
    w.write_setup(b"short");
    w.updates.install();
    assert!(!matches!(w.updates.view(), View::Installing { .. }));
    assert_eq!(w.ran(), 0);
    // Put right, "Try again" installs it.
    w.release("2.1.0", &installer());
    w.updates.check();
    w.updates.install();
    assert_eq!(*w.app.ran.lock().unwrap(), [installer()]);
}

/// Not through the server's own check of the size: one that lies.
#[test]
fn a_server_that_sends_another_size_is_refused() {
    let w = world();
    let setup = installer();
    w.sign("2.1.0", WINDOWS_X64, setup.len(), &sha(&setup));
    let update = serde_json::to_string(&w.signed()).unwrap();
    for body in [setup[..1000].to_vec(), [&setup[..], b"more"].concat()] {
        let update = update.clone();
        let (port, _) = fake_server(move |path| match path {
            "/v1/updates" => (200, update.clone().into_bytes()),
            _ => (200, body.clone()),
        });
        w.use_server(port, TOKEN);
        w.updates.check();
        assert!(w.offered("2.1.0"));
        w.updates.install();
        failed(&w.updates.view());
        assert_eq!(w.ran(), 0);
        assert!(!w.kept().iter().any(|n| n.ends_with(".exe")));
    }
}

#[test]
fn an_interrupted_download_resumes() {
    let w = world();
    let setup = installer();
    w.release("2.1.0", &setup);
    w.updates.check();
    let part = format!("{}.part", sha(&setup));
    std::fs::create_dir_all(w.dir.join("updates")).unwrap();
    std::fs::write(w.dir.join("updates").join(&part), &setup[..1_500_000]).unwrap();
    std::fs::write(w.dir.join("updates/older.part"), "x").unwrap();
    w.updates.install();
    let percents: Vec<u64> = w
        .app
        .shown
        .lock()
        .unwrap()
        .iter()
        .filter_map(percent)
        .collect();
    assert_eq!(percents[..2], [0, 75], "goes on where it stopped");
    assert_eq!(*w.app.ran.lock().unwrap(), [setup]);
    assert_eq!(w.kept(), ["Murmur-2.1.0-setup.exe"]);
}

fn percent(v: &View) -> Option<u64> {
    match v {
        View::Downloading { percent, .. } => Some(*percent),
        _ => None,
    }
}

/// The connection drops halfway: the click says so, the next one goes on.
#[test]
fn a_download_cut_off_by_the_server_goes_on_at_the_next_click() {
    let mut w = world();
    let setup = installer();
    w.release("2.1.0", &setup);
    w.updates.check();
    let port = w.app.server.lock().unwrap().as_ref().unwrap().port;
    // Behind a link that dies after 1 MB of the file.
    w.use_server(cut_off(port, 1_000_000), TOKEN);
    w.updates.install();
    assert!(failed(&w.updates.view()).contains("can't be reached"));
    assert_eq!(w.kept(), [format!("{}.part", sha(&setup))]);
    w.use_server(port, TOKEN);
    w.app.shown.lock().unwrap().clear();
    w.updates.install();
    let first = w
        .app
        .shown
        .lock()
        .unwrap()
        .iter()
        .filter_map(percent)
        .nth(1);
    assert!(first >= Some(25), "{first:?}");
    assert_eq!(*w.app.ran.lock().unwrap(), [setup]);
    w.server = None;
}

#[test]
fn a_click_waits_for_the_dictation_and_the_meeting() {
    for busy in [Busy::Dictation, Busy::Meeting, Busy::Backup] {
        let w = world();
        w.release("2.1.0", &installer());
        w.updates.check();
        *w.app.busy.lock().unwrap() = vec![Some(busy)];
        let u = w.updates.clone();
        let click = std::thread::spawn(move || u.install());
        let version = "2.1.0".to_string();
        let waiting = View::Waiting { version, busy };
        until("waiting", || w.updates.view() == waiting);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(w.ran(), 0, "nothing runs during a {busy:?}");
        // A check meanwhile takes nothing back.
        w.updates.check();
        assert_eq!(w.updates.view(), waiting);
        *w.app.busy.lock().unwrap() = vec![None];
        click.join().unwrap();
        assert_eq!(w.ran(), 1);
    }
}

fn until(what: &str, ok: impl Fn() -> bool) {
    let t0 = std::time::Instant::now();
    while !ok() {
        assert!(t0.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Cancel while it waits: the offer is back, nothing runs when the meeting
/// ends, and another click works.
#[test]
fn a_waiting_install_can_be_cancelled() {
    let w = world();
    w.release("2.1.0", &installer());
    w.updates.check();
    w.updates.cancel();
    assert!(w.offered("2.1.0"), "nothing to cancel yet");
    *w.app.busy.lock().unwrap() = vec![Some(Busy::Meeting)];
    let u = w.updates.clone();
    let click = std::thread::spawn(move || u.install());
    until("waiting", || {
        matches!(w.updates.view(), View::Waiting { .. })
    });
    w.updates.cancel();
    click.join().unwrap();
    assert!(w.offered("2.1.0"));
    *w.app.busy.lock().unwrap() = vec![None];
    w.updates.check();
    assert_eq!(w.ran(), 0);
    w.updates.install();
    assert_eq!(w.ran(), 1);
    // Too late now: the app is quitting.
    w.updates.cancel();
    assert!(matches!(w.updates.view(), View::Installing { .. }));
}

/// Cancel while the server drips the file, or says nothing at all.
#[test]
fn a_download_that_never_ends_can_be_cancelled() {
    for silent in [false, true] {
        let w = world();
        let setup = installer();
        w.release("2.1.0", &setup);
        w.updates.check();
        w.use_server(dripping(setup.len(), silent), TOKEN);
        let u = w.updates.clone();
        let click = std::thread::spawn(move || u.install());
        until("the download", || {
            let started = w.kept().iter().any(|n| n.ends_with(".part"));
            w.app
                .shown
                .lock()
                .unwrap()
                .iter()
                .any(|v| percent(v).is_some())
                && (silent || started)
        });
        let t0 = std::time::Instant::now();
        w.updates.cancel();
        click.join().unwrap();
        assert!(t0.elapsed() < Duration::from_secs(5));
        assert!(w.offered("2.1.0"));
        assert!(w.kept().is_empty());
    }
}

/// Free, then busy again while the file was hashed.
#[test]
fn a_dictation_that_starts_during_the_last_check_is_waited_for() {
    let w = world();
    w.release("2.1.0", &installer());
    w.updates.check();
    *w.app.busy.lock().unwrap() = vec![None, Some(Busy::Dictation), Some(Busy::Dictation), None];
    w.updates.install();
    assert_eq!(w.ran(), 1);
    let shown = w.app.shown.lock().unwrap();
    assert!(shown.iter().any(|v| matches!(v, View::Waiting { .. })));
}

/// Downloaded and checked, then changed while the click waits.
#[test]
fn a_file_changed_after_the_download_is_not_run() {
    let w = world();
    w.release("2.1.0", &installer());
    w.updates.check();
    *w.app.busy.lock().unwrap() = vec![Some(Busy::Meeting), None];
    let exe = w.dir.join("updates/Murmur-2.1.0-setup.exe");
    *w.app.on_show.lock().unwrap() = Some(Box::new(move |v| {
        if matches!(v, View::Waiting { .. }) {
            std::fs::write(&exe, vec![7; installer().len()]).unwrap();
        }
    }));
    w.updates.install();
    assert!(failed(&w.updates.view()).contains("isn't the signed one"));
    assert_eq!(w.ran(), 0);
}

#[test]
fn a_server_that_is_away_too_old_or_refuses_the_key_is_quiet() {
    let mut w = world();
    w.release("2.1.0", b"setup");
    // The key is refused.
    let port = w.app.server.lock().unwrap().as_ref().unwrap().port;
    w.use_server(port, "wrong-token-0123456789abcdef");
    assert!(w.updates.check(), "an answer: no reason to ask again soon");
    // No release folder; a server older than the route says 404 as well.
    w.serve(false);
    assert!(w.updates.check());
    let (old, _) = fake_server(|_| (404, Vec::new()));
    w.use_server(old, TOKEN);
    assert!(w.updates.check());
    // Away, and no server at all.
    w.server = None;
    w.use_server(1, TOKEN);
    assert!(!w.updates.check());
    *w.app.server.lock().unwrap() = None;
    assert!(!w.updates.check());
    assert_eq!(w.updates.view(), View::None);
    assert!(w.app.shown.lock().unwrap().is_empty());
}

/// A proxy's error or its page is no word on updates: the offer and what is
/// downloaded stay, and the server is asked again within the hour.
#[test]
fn a_broken_answer_is_a_server_that_is_away() {
    let w = world();
    let setup = installer();
    w.release("2.1.0", &setup);
    w.updates.check();
    let part = format!("{}.part", sha(&setup));
    std::fs::create_dir_all(w.dir.join("updates")).unwrap();
    std::fs::write(w.dir.join("updates").join(&part), &setup[..10]).unwrap();
    for status in [500, 502, 200] {
        let (port, _) = fake_server(move |_| (status, b"<html>Bad gateway</html>".to_vec()));
        w.use_server(port, TOKEN);
        assert!(!w.updates.check(), "{status}");
        assert!(w.offered("2.1.0"), "{status}");
    }
    assert_eq!(w.kept(), [part]);
    let (none, _) = fake_server(|_| (404, Vec::new()));
    w.use_server(none, TOKEN);
    assert!(w.updates.check());
    assert_eq!(w.updates.view(), View::None);
    assert!(w.kept().is_empty());
}

/// Offered, then the server goes away: the offer stays, the click says why.
#[test]
fn a_click_without_the_server_says_so_and_can_be_repeated() {
    let mut w = world();
    w.release("2.1.0", &installer());
    w.updates.check();
    w.server = None;
    assert!(!w.updates.check());
    assert!(w.offered("2.1.0"));
    w.updates.install();
    assert!(failed(&w.updates.view()).contains("can't be reached"));
    w.serve(true);
    // A newer one came meanwhile: offered, not installed by the old click.
    w.release("2.2.0", &installer());
    w.updates.install();
    assert!(w.offered("2.2.0"));
    assert_eq!(w.ran(), 0);
}

#[test]
fn a_build_without_a_key_has_no_updates() {
    let app = Arc::new(App::default());
    let dir = std::env::temp_dir().join("murmur-updates-none");
    assert!(Updates::new(app, None, NOW, dir, Duration::ZERO).is_none());
}

/// What `ui/src/update-card.ts` reads.
#[test]
fn the_card_gets_these_shapes() {
    let version = || "2.1.0".to_string();
    let busy = Busy::Meeting;
    let notes = vec!["New.".to_string()];
    for (view, want) in [
        (View::None, json!({"state": "none"})),
        (
            View::Available {
                version: version(),
                notes,
            },
            json!({"state": "available", "version": "2.1.0", "notes": ["New."]}),
        ),
        (
            View::Downloading {
                version: version(),
                percent: 42,
            },
            json!({"state": "downloading", "version": "2.1.0", "percent": 42}),
        ),
        (
            View::Waiting {
                version: version(),
                busy,
            },
            json!({"state": "waiting", "version": "2.1.0", "busy": "meeting"}),
        ),
        (
            View::Installing { version: version() },
            json!({"state": "installing", "version": "2.1.0"}),
        ),
        (
            View::Failed {
                version: version(),
                error: "Why.".into(),
            },
            json!({"state": "failed", "version": "2.1.0", "error": "Why."}),
        ),
    ] {
        assert_eq!(serde_json::to_value(view).unwrap(), want);
    }
}

/// No telemetry: the check's request is the model list's, but for the path.
#[test]
fn a_check_sends_what_a_model_list_request_sends() {
    let w = world();
    let (port, asked) = fake_server(|_| (404, Vec::new()));
    w.use_server(port, TOKEN);
    w.updates.check();
    let cfg = w.app.server.lock().unwrap().clone().unwrap();
    let name = murmur_windows::server_admin::client_name();
    let list = murmur_remote::library::LibraryClient::new(cfg, &name).unwrap();
    assert!(list.list().is_err());
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(asked[0].starts_with("GET /v1/updates HTTP/1.1\r\n"));
    assert_eq!(asked[0].replace("/v1/updates", "/v1/models"), asked[1]);
}

/// A server that answers `reply(path)` and keeps every request's head.
fn fake_server(
    reply: impl Fn(&str) -> (u16, Vec<u8>) + Send + 'static,
) -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let head = read_head(&mut s);
            let (status, body) = reply(head.split(' ').nth(1).unwrap());
            log.lock().unwrap().push(head);
            let answer = format!(
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(answer.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    (port, asked)
}

/// A server whose file of `size` bytes comes a byte at a time, or never.
fn dripping(size: usize, silent: bool) -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            read_head(&mut s);
            if !silent {
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {size}\r\n\r\n");
                s.write_all(head.as_bytes()).unwrap();
            }
            while silent || s.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    });
    port
}

fn read_head(s: &mut std::net::TcpStream) -> String {
    let (mut head, mut b) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap() == 1 {
        head.push(b[0]);
    }
    String::from_utf8(head).unwrap()
}

/// A link to the server on `port` that dies after `n` bytes of an answer.
fn cut_off(port: u16, n: u64) -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut to = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            to.write_all(read_head(&mut s).as_bytes()).unwrap();
            let _ = std::io::copy(&mut to.take(n), &mut s);
        }
    });
    at
}

/// The whole way on a real Windows: windows-build.yml runs it with the
/// installer it has just built. A Murmur from that installer runs, one click
/// installs the same file over it with the flags the app uses, and Murmur runs
/// again with its data still there.
#[cfg(windows)]
#[test]
#[ignore = "installs Murmur for this user, so only in CI"]
fn the_real_installer_updates_a_running_murmur() {
    use std::process::Command;
    let setup = std::env::var("MURMUR_TEST_SETUP").expect("MURMUR_TEST_SETUP = the installer");
    let folder = |k: &str| PathBuf::from(std::env::var(k).unwrap()).join("Murmur");
    let exe = folder("LOCALAPPDATA").join("murmur-windows.exe");
    let data = folder("APPDATA");
    assert!(!exe.exists(), "there is a Murmur here already");
    let t0 = std::time::Instant::now();
    let step = |what: &str| println!("{:>4} s  {what}", t0.elapsed().as_secs());

    step("installing silently");
    let first = Command::new(&setup).arg("/S").spawn().unwrap();
    ended("the first install", first);
    let files = || {
        let d = std::fs::read_dir(exe.parent().unwrap());
        let names = d.into_iter().flatten().flatten().map(|e| e.file_name());
        names.collect::<Vec<_>>()
    };
    assert!(exe.exists(), "no {}: {:?}", exe.display(), files());
    let uninstaller = exe.with_file_name("uninstall.exe");
    assert!(uninstaller.exists(), "the app looks for it: {:?}", files());

    step("starting Murmur");
    // Not into this step's output: a Murmur left behind would keep it open.
    let log = std::env::temp_dir().join("murmur-ci.log");
    let mut old = Command::new(&exe)
        .stdout(std::process::Stdio::null())
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(10));
    let ended_early = old.try_wait().unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let marker = data.join("ci-marker.txt");
    std::fs::write(&marker, "kept").unwrap();

    step("the click: download, check, start the installer");
    let w = world();
    w.release("2.1.0", &std::fs::read(&setup).unwrap());
    w.updates.check();
    w.app.real.store(true, Ordering::SeqCst);
    w.updates.install();
    let started = w.app.started.lock().unwrap().take();
    let update = started.unwrap_or_else(|| panic!("not started: {:?}", w.updates.view()));
    ended("the update", update);
    step("installed");
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "kept");
    assert!(exe.exists() && uninstaller.exists(), "{:?}", files());

    if let Some(s) = ended_early {
        println!("::warning::Murmur can't run here ({s}), so not checked: that the installer closes it and starts it again");
        println!("{}", std::fs::read_to_string(&log).unwrap_or_default());
        return;
    }
    let closed = old.try_wait().unwrap();
    assert!(closed.is_some(), "the old Murmur still runs");
    let t1 = std::time::Instant::now();
    while !tasks().contains("murmur-windows.exe") {
        if t1.elapsed() > Duration::from_secs(30) {
            // An elevated installer, as here, starts it through the desktop.
            let running = tasks();
            assert!(
                !running.contains("explorer.exe"),
                "Murmur didn't start again. Running:\n{running}"
            );
            println!("::warning::no desktop here, so not checked: that Murmur starts again");
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    step("Murmur runs again");
    let stop = ["/F", "/IM", "murmur-windows.exe"];
    let _ = Command::new("taskkill").args(stop).status();
}

/// Every running program, with its window's title: a message box shows here.
#[cfg(windows)]
fn tasks() -> String {
    let o = std::process::Command::new("tasklist")
        .args(["/V", "/FO", "CSV"])
        .output();
    String::from_utf8_lossy(&o.unwrap().stdout).into_owned()
}

/// Wait for an installer that should end well.
#[cfg(windows)]
fn ended(what: &str, mut child: std::process::Child) {
    let t0 = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if t0.elapsed() > Duration::from_secs(120) {
            let running = tasks();
            let _ = child.kill();
            panic!("{what} hasn't ended after 2 minutes. Running:\n{running}");
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(status.success(), "{what} ended with {status}");
}
