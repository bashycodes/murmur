//! Named keys (D38): migration from the single token, revoke on the next
//! connection and on the open ones (D227), hot reload of CLI changes, usage
//! stats across a restart, and the `murmur-server keys` CLI.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use murmur_core::config::SessionConfig;
use murmur_protocol::{ClientMsg, ServerMsg};
use murmur_server::keys::{KeyError, KeyStore, KEYS_FILE, LOCK_FILE, OWNER, USAGE_FILE};
use murmur_server::Config;
use tokio_tungstenite::tungstenite::Message;

/// A config as an upgraded install has it: `token_file` + a state dir.
fn file_cfg(dir: &Path) -> Config {
    let token = dir.join("token");
    if !token.exists() {
        std::fs::write(&token, format!("{TOKEN}\n")).unwrap();
    }
    let mut c = mock_cfg("hello");
    c.token = None;
    c.token_file = Some(token);
    c.state_dir = Some(dir.join("state"));
    c
}

/// The CLI is another process with its own store on the same directory.
fn cli(dir: &Path) -> KeyStore {
    KeyStore::open(&dir.join("state"), None).unwrap()
}

/// Makes every save of the keys wait, as a slow disk or another process does,
/// until something is sent. Lets go by itself after a while: a server that
/// waits on its async threads stops this test's timers too.
fn stuck_saves(dir: &Path) -> std::sync::mpsc::Sender<()> {
    let lock = std::fs::File::create(dir.join("state").join(LOCK_FILE)).unwrap();
    lock.lock().unwrap();
    let (let_go, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = asked.recv_timeout(murmur_server::keys::RECHECK * 5);
        drop(lock);
    });
    let_go
}

async fn begin(ws: &mut Ws, sid: u64) {
    let config = SessionConfig::default();
    send(ws, &ClientMsg::Start { sid, config }).await;
    assert!(matches!(recv(ws).await, Some(ServerMsg::Started { .. })));
}

async fn dictate(ws: &mut Ws, sid: u64, ms: usize) {
    begin(ws, sid).await;
    send_audio(ws, &speech(ms)).await;
    finish(ws, sid).await;
}

async fn finish(ws: &mut Ws, sid: u64) {
    send(ws, &ClientMsg::Commit { sid }).await;
    match recv_final(ws).await {
        Some(ServerMsg::Result { sid: got, .. }) => assert_eq!(got, sid),
        other => panic!("expected a result, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn old_token_becomes_admin_owner_and_unchanged_client_connects() {
    let d = tempfile::tempdir().unwrap();
    let s = start(file_cfg(d.path())).await;
    // The client still sends the old token, exactly as before.
    let mut ws = session(s.addr()).await;
    dictate(&mut ws, 1, 500).await;
    assert_eq!(http_get(s.addr(), "/v1/health", Some(TOKEN)).await.0, 200);
    let keys = cli(d.path()).list();
    assert_eq!(keys.len(), 1);
    assert_eq!(
        (keys[0].key.name.as_str(), keys[0].key.admin),
        (OWNER, true)
    );
    let body = std::fs::read_to_string(d.path().join("state").join(KEYS_FILE)).unwrap();
    assert!(!body.contains(TOKEN), "only the hash is stored: {body}");
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn cli_added_key_works_without_restart_and_revoke_ends_every_connection() {
    let d = tempfile::tempdir().unwrap();
    let s = start(file_cfg(d.path())).await;
    let (_, secret) = cli(d.path()).add("phone", false).unwrap();
    // Hot reload: the running server knows the new key at once.
    let mut open = connect(s.addr(), Some(&secret)).await.unwrap();
    hello(&mut open).await;
    assert_eq!(http_get(s.addr(), "/v1/health", Some(&secret)).await.0, 200);
    let mut other = session(s.addr()).await;

    cli(d.path()).revoke("phone", false).unwrap();
    // Next connection and health: 401.
    assert!(connect(s.addr(), Some(&secret)).await.is_err());
    assert_eq!(http_get(s.addr(), "/v1/health", Some(&secret)).await.0, 401);
    closed_as_revoked(&mut open).await;
    // Other keys are untouched, open connections too.
    dictate(&mut other, 1, 300).await;
    assert!(connect(s.addr(), Some(TOKEN)).await.is_ok());
    s.kill();
}

/// D227: a dictation that is running when its key is revoked gets its
/// result, and nothing new starts on that connection.
#[tokio::test(flavor = "multi_thread")]
async fn a_running_dictation_finishes_before_its_revoked_connection_closes() {
    let d = tempfile::tempdir().unwrap();
    let s = start(file_cfg(d.path())).await;
    let (_, secret) = cli(d.path()).add("phone", false).unwrap();
    let mut open = Vec::new();
    for _ in 0..2 {
        let mut ws = connect(s.addr(), Some(&secret)).await.unwrap();
        hello(&mut ws).await;
        open.push(ws);
    }
    let [mut a, mut b] = <[Ws; 2]>::try_from(open).unwrap();
    begin(&mut a, 1).await;
    begin(&mut b, 1).await;
    cli(d.path()).revoke("phone", false).unwrap();
    after_the_check().await;

    send_audio(&mut a, &speech(300)).await;
    // A cleanup is new work: refused at once, the dictation goes on.
    let req = Box::default();
    send(&mut a, &ClientMsg::Clean { id: 7, req }).await;
    match recv(&mut a).await {
        Some(ServerMsg::Cleaned(c)) => {
            assert_eq!((c.id, c.error.as_deref()), (7, Some("unauthorized")))
        }
        other => panic!("expected cleaned, got {other:?}"),
    }
    finish(&mut a, 1).await;
    closed_as_revoked(&mut a).await;

    // Another dictation instead of the running one: neither goes on.
    let config = SessionConfig::default();
    send(&mut b, &ClientMsg::Start { sid: 2, config }).await;
    closed_as_revoked(&mut b).await;
    s.kill();
}

/// A dictation that never ends can't keep a revoked key connected: the
/// server's limit for any dictation ends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_dictation_that_never_ends_stops_at_the_usual_limit() {
    let d = tempfile::tempdir().unwrap();
    let mut c = file_cfg(d.path());
    c.max_session_s = 4;
    let s = start(c).await;
    let (_, secret) = cli(d.path()).add("phone", false).unwrap();
    let mut ws = connect(s.addr(), Some(&secret)).await.unwrap();
    hello(&mut ws).await;
    begin(&mut ws, 1).await;
    cli(d.path()).revoke("phone", false).unwrap();
    after_the_check().await;
    match recv(&mut ws).await {
        Some(ServerMsg::Error(e)) => assert_eq!((e.code.as_str(), e.sid), ("too_large", Some(1))),
        other => panic!("expected the limit's error, got {other:?}"),
    }
    closed_as_revoked(&mut ws).await;
    s.kill();
}

/// A `keys.json` that can't be read says nothing about anybody's key: open
/// connections stay and new ones get in, on the keys read before.
#[tokio::test(flavor = "multi_thread")]
async fn a_broken_keys_file_disconnects_nobody() {
    let d = tempfile::tempdir().unwrap();
    let s = start(file_cfg(d.path())).await;
    let (_, secret) = cli(d.path()).add("phone", false).unwrap();
    let mut open = connect(s.addr(), Some(&secret)).await.unwrap();
    hello(&mut open).await;
    let file = d.path().join("state").join(KEYS_FILE);
    let good = std::fs::read(&file).unwrap();
    for broken in [&good[..good.len() / 2], b""] {
        std::fs::write(&file, broken).unwrap();
        after_the_check().await;
        dictate(&mut open, 1, 300).await;
        assert!(connect(s.addr(), Some(&secret)).await.is_ok());
    }
    // Whole again: the next revoke counts.
    std::fs::write(&file, &good).unwrap();
    cli(d.path()).revoke("phone", false).unwrap();
    closed_as_revoked(&mut open).await;
    s.kill();
}

/// While the key store waits (a slow disk, another process writing), open
/// connections go on being served and stay. As many threads as the server
/// has, and as many connections.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_key_store_holds_up_and_disconnects_nobody() {
    let d = tempfile::tempdir().unwrap();
    let s = start(file_cfg(d.path())).await;
    let mut open = [session(s.addr()).await, session(s.addr()).await];
    let let_go = stuck_saves(d.path());
    let store = s.keys().unwrap().clone();
    let add = std::thread::spawn(move || store.add("laptop", false).unwrap());
    after_the_check().await;
    for ws in &mut open {
        ws.send(Message::Ping(Default::default())).await.unwrap();
        let answer = async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Pong(_))) => break,
                    Some(Ok(Message::Ping(_))) => {}
                    other => panic!("expected a pong, got {other:?}"),
                }
            }
        };
        let limit = Duration::from_secs(5);
        tokio::time::timeout(limit, answer).await.expect("a pong");
    }
    assert!(!add.is_finished(), "the store is still waiting");
    let_go.send(()).expect("answers before the lock let go");
    add.join().unwrap();
    after_the_check().await;
    for ws in &mut open {
        dictate(ws, 1, 300).await;
    }
    s.kill();
}

/// The same with connections that come in meanwhile, more than the server has
/// threads: a running dictation gets its text. Only a key that works, and that
/// the change could end, waits to hear what became of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stuck_save_and_new_connections_leave_a_running_dictation_alone() {
    let d = tempfile::tempdir().unwrap();
    let s = start(file_cfg(d.path())).await;
    let store = s.keys().unwrap().clone();
    let (_, phone) = store.add("phone", false).unwrap();
    let add: fn(&KeyStore) -> bool = |s| s.add("laptop", false).is_ok();
    let refused: fn(&KeyStore) -> bool =
        |s| matches!(s.revoke(OWNER, false), Err(KeyError::LastAdmin(_)));
    let revoke: fn(&KeyStore) -> bool = |s| s.revoke("phone", false).is_ok();
    for (case, change, key, waits, gets_in) in [
        ("add", add, phone.as_str(), false, true),
        ("a revoke that fails", refused, TOKEN, true, true),
        ("revoke", revoke, phone.as_str(), true, false),
    ] {
        let mut running = session(s.addr()).await;
        begin(&mut running, 1).await;
        let let_go = stuck_saves(d.path());
        let store = store.clone();
        let save = std::thread::spawn(move || change(&store));
        tokio::time::sleep(Duration::from_secs(1)).await;
        let new = [(); 4].map(|()| {
            let (addr, key) = (s.addr(), key.to_string());
            tokio::spawn(async move { connect(addr, Some(&key)).await.is_ok() })
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(connect(s.addr(), Some("wrong")).await.is_err(), "{case}");
        send_audio(&mut running, &speech(300)).await;
        finish(&mut running, 1).await;
        assert!(!save.is_finished(), "{case}: the store is still waiting");
        for c in &new {
            assert_eq!(c.is_finished(), !waits, "{case}");
        }
        let sent = let_go.send(());
        sent.expect("the text, and the wrong key's no, before the lock let go");
        assert!(save.join().unwrap(), "{case}");
        for c in new {
            assert_eq!(c.await.unwrap(), gets_in, "{case}");
        }
    }
    s.kill();
}

/// A key that waited for its revoke counts as one wrong key, and a locked-out
/// address hears so at once (D112).
#[tokio::test(flavor = "multi_thread")]
async fn waiting_for_a_revoke_is_no_way_round_the_lockout() {
    let d = tempfile::tempdir().unwrap();
    let mut c = file_cfg(d.path());
    c.auth_throttle.max_failures = 3;
    c.auth_throttle.exempt_loopback = false;
    let s = start(c).await;
    let store = s.keys().unwrap().clone();
    let (_, phone) = store.add("phone", false).unwrap();
    store.add("laptop", false).unwrap();
    let health = |key: &str| {
        let (addr, key) = (s.addr(), key.to_string());
        async move { http_get(addr, "/v1/health", Some(&key)).await.0 }
    };
    let revoke = |name: &'static str| {
        let store = store.clone();
        std::thread::spawn(move || store.revoke(name, false).unwrap())
    };

    let let_go = stuck_saves(d.path());
    let save = revoke("phone");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let waiting = tokio::spawn(health(&phone));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(health("wrong").await, 401);
    assert!(!waiting.is_finished());
    let_go.send(()).expect("a wrong key is refused at once");
    save.join().unwrap();
    assert_eq!(waiting.await.unwrap(), 401);
    assert_eq!(
        health("wrong").await,
        401,
        "the third failure, not the fourth"
    );

    let let_go = stuck_saves(d.path());
    let save = revoke("laptop");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(health(TOKEN).await, 429);
    let_go
        .send(())
        .expect("a locked-out address is refused at once");
    save.join().unwrap();
    s.kill();
}

/// Connections opened together ask at the same moment and find each other in
/// the store: none of them may miss its turn again and again.
#[tokio::test(flavor = "multi_thread")]
async fn connections_opened_together_all_close_in_time() {
    let d = tempfile::tempdir().unwrap();
    let mut c = file_cfg(d.path());
    c.max_connections_per_ip = 32;
    c.max_connections = 32;
    let s = start(c).await;
    let (_, secret) = cli(d.path()).add("phone", false).unwrap();
    let open = (0..32).map(|_| async {
        let mut ws = connect(s.addr(), Some(&secret)).await.unwrap();
        hello(&mut ws).await;
        ws
    });
    let mut open = futures_util::future::join_all(open).await;
    cli(d.path()).revoke("phone", false).unwrap();
    after_the_check().await;
    let mut late = 0;
    for ws in &mut open {
        let told = tokio::time::timeout(Duration::from_millis(50), recv(ws)).await;
        late += usize::from(!matches!(told, Ok(Some(ServerMsg::Error(_)))));
    }
    assert_eq!(late, 0, "connections not told yet");
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_stats_update_per_dictation_and_survive_a_restart() {
    let d = tempfile::tempdir().unwrap();
    let s = start(file_cfg(d.path())).await;
    let mut ws = session(s.addr()).await;
    dictate(&mut ws, 1, 1000).await;
    dictate(&mut ws, 2, 500).await;
    let id = cli(d.path()).list()[0].key.id.clone();
    let live = s.keys().unwrap().list();
    assert_eq!(live[0].usage.dictations, 2);
    drop(ws);
    s.kill(); // flushes
    assert!(d.path().join("state").join(USAGE_FILE).is_file());

    let s = start(file_cfg(d.path())).await;
    let k = &s.keys().unwrap().list()[0];
    assert_eq!(k.key.id, id, "same key after the restart");
    assert_eq!((k.usage.dictations, k.usage.audio_ms), (2, 1500));
    assert_eq!(k.usage.client.as_deref(), Some("test"));
    assert!(k.usage.last_used.is_some());
    assert!(k.usage.last_connected.is_some());
    let mut ws = session(s.addr()).await;
    dictate(&mut ws, 1, 250).await;
    s.flush_usage();
    let k = &cli(d.path()).list()[0];
    assert_eq!((k.usage.dictations, k.usage.audio_ms), (3, 1750));
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_file_without_token_file_is_enough() {
    let d = tempfile::tempdir().unwrap();
    let (_, secret) = cli(d.path()).add("laptop", true).unwrap();
    let mut c = file_cfg(d.path());
    c.token_file = None;
    let s = start(c).await;
    assert!(connect(s.addr(), Some(&secret)).await.is_ok());
    assert!(connect(s.addr(), Some(TOKEN)).await.is_err());
    s.kill();
}

/// `config.toml` for the CLI, on the files of [`file_cfg`].
fn write_config(dir: &Path) {
    let (token, state) = (dir.join("token"), dir.join("state"));
    std::fs::write(&token, format!("{TOKEN}\n")).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        format!("bind = [\"127.0.0.1:0\"]\ntoken_file = {token:?}\nstate_dir = {state:?}\n"),
    )
    .unwrap();
}

fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    run_with(dir, args, Stdio::null())
}

fn run_with(dir: &Path, args: &[&str], stdin: Stdio) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_murmur-server"))
        .args(["--config"])
        .arg(dir.join("config.toml"))
        .args(args)
        .env_remove("STATE_DIRECTORY")
        .stdin(stdin)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn keys_cli_add_list_revoke() {
    let d = tempfile::tempdir().unwrap();
    write_config(d.path());
    let state = d.path().join("state");

    let (ok, secret, err) = run(d.path(), &["keys", "add", "phone"]);
    assert!(ok, "{err}");
    let secret = secret.trim();
    assert_eq!(secret.len(), 43, "stdout is just the secret");
    assert!(!err.contains(secret), "printed once: {err}");
    let (ok, _, err) = run(d.path(), &["keys", "add", "phone"]);
    assert!(!ok && err.contains("already exists"), "{err}");
    let (ok, _, _) = run(d.path(), &["keys", "add", "desk", "--admin"]);
    assert!(ok);

    let (ok, table, _) = run(d.path(), &["keys", "list"]);
    assert!(ok);
    assert_eq!(
        table.lines().count(),
        4,
        "header + owner + phone + desk: {table}"
    );
    assert!(table.contains(OWNER) && table.contains("phone") && table.contains("desk"));
    assert!(!table.contains(secret));
    let body = std::fs::read_to_string(state.join(KEYS_FILE)).unwrap();
    assert!(!body.contains(secret) && !body.contains(TOKEN), "{body}");

    let (ok, _, err) = run(d.path(), &["keys", "revoke", "phone"]);
    assert!(ok, "{err}");
    assert!(
        err.contains("open ones close within a few seconds"),
        "{err}"
    );
    let (_, table, _) = run(d.path(), &["keys", "list"]);
    let phone = table.lines().find(|l| l.starts_with("phone")).unwrap();
    assert!(phone.contains("revoked"), "{table}");
    let (ok, _, err) = run(d.path(), &["keys", "revoke", "phone"]);
    assert!(!ok && err.contains("no active key"), "{err}");
    // Last-admin guard: desk goes (owner remains), then owner is the
    // last admin and needs --force.
    let (ok, _, err) = run(d.path(), &["keys", "revoke", "desk"]);
    assert!(ok, "{err}");
    let (ok, _, err) = run(d.path(), &["keys", "revoke", OWNER]);
    assert!(
        !ok && err.contains("last admin") && err.contains("--force"),
        "{err}"
    );
    let (ok, _, err) = run(d.path(), &["keys", "revoke", OWNER, "--force"]);
    assert!(ok, "{err}");
    let (ok, _, _) = run(d.path(), &["keys", "frobnicate"]);
    assert!(!ok);
    // gen-token still works (it writes a token file; the owner key follows it).
    let (ok, _, err) = run(
        d.path(),
        &["gen-token", "--out", d.path().join("t2").to_str().unwrap()],
    );
    assert!(ok, "{err}");
}

fn sign_in(dir: &Path, n: usize) -> String {
    let device = format!("synthetic-device-id-{n:08}");
    cli(dir).sign_in(&device, "phone").unwrap().1
}

const REVOKE_SIGNED_IN: [&str; 3] = ["keys", "revoke", "--sign-in-keys"];

#[tokio::test(flavor = "multi_thread")]
async fn revoking_the_sign_in_keys_leaves_every_other_key() {
    let d = tempfile::tempdir().unwrap();
    write_config(d.path());
    let s = start(file_cfg(d.path())).await;
    let yes = [&REVOKE_SIGNED_IN[..], &["--yes"]].concat();
    let (ok, _, err) = run(d.path(), &yes);
    assert!(ok && err.contains("nothing to revoke"), "{err}");
    let file = d.path().join("state").join(KEYS_FILE);
    assert!(err.contains(file.to_str().unwrap()), "which file: {err}");

    let (_, named) = cli(d.path()).add("signin-x", false).unwrap();
    let (_, admin) = cli(d.path()).add("signin-admin", true).unwrap();
    let signed_in = [1, 2, 3].map(|n| sign_in(d.path(), n));
    cli(d.path()).revoke("signin-phone-3", false).unwrap();
    let mut open = Vec::new();
    for k in [&signed_in[0], &signed_in[1], &named, &admin] {
        let mut ws = connect(s.addr(), Some(k)).await.unwrap();
        hello(&mut ws).await;
        open.push(ws);
    }

    // Not both a name and all of them.
    let (ok, _, err) = run(d.path(), &[&yes[..], &["signin-x"]].concat());
    assert!(!ok && err.contains("expected"), "{err}");
    // No terminal and no --yes: no stdin at all, and one that says yes.
    let y = d.path().join("y");
    std::fs::write(&y, "y\n").unwrap();
    for stdin in [Stdio::null(), std::fs::File::open(&y).unwrap().into()] {
        let (ok, _, err) = run_with(d.path(), &REVOKE_SIGNED_IN, stdin);
        assert!(!ok && err.contains("--yes"), "{err}");
    }
    assert_eq!(cli(d.path()).active(), 5);

    let (ok, _, err) = run(d.path(), &yes);
    assert!(ok && err.contains("active sign-in keys: 2 "), "{err}");
    assert!(err.contains("revoked sign-in keys: 2 "), "{err}");
    assert!(
        err.contains("open ones close within a few seconds"),
        "{err}"
    );
    for k in &signed_in {
        assert!(connect(s.addr(), Some(k)).await.is_err());
        assert_eq!(http_get(s.addr(), "/v1/health", Some(k)).await.0, 401);
    }
    for k in [&named, &admin, TOKEN] {
        assert_eq!(http_get(s.addr(), "/v1/health", Some(k)).await.0, 200);
    }
    // As with one key: open connections close, the other keys' stay.
    for ws in &mut open[..2] {
        closed_as_revoked(ws).await;
    }
    for ws in &mut open[2..] {
        dictate(ws, 1, 300).await;
    }
    s.kill();
}

/// `keys revoke --sign-in-keys` on a terminal, which `script` makes. Types
/// `reply` once the question is there and `meanwhile` is done.
#[cfg(target_os = "linux")]
fn on_a_terminal(dir: &Path, reply: &str, meanwhile: impl FnOnce()) -> (bool, String) {
    use std::io::{Read, Write};
    let bin = env!("CARGO_BIN_EXE_murmur-server");
    let config = dir.join("config.toml");
    let line = format!("{bin:?} --config {config:?} {}", REVOKE_SIGNED_IN.join(" "));
    let mut child = Command::new("timeout")
        .args(["30", "script", "-qec", &line, "/dev/null"])
        .env("SHELL", "/bin/sh")
        .env_remove("STATE_DIRECTORY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut seen = String::new();
    while !seen.contains("[y/N]") {
        let mut b = [0; 256];
        let n = out.read(&mut b).unwrap();
        assert!(n > 0, "it never asked: {seen}");
        seen += &String::from_utf8_lossy(&b[..n]);
    }
    meanwhile();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(reply.as_bytes()).unwrap();
    out.read_to_string(&mut seen).unwrap();
    (child.wait().unwrap().success(), seen)
}

#[cfg(target_os = "linux")]
#[test]
fn on_a_terminal_it_asks_first_and_counts_at_the_write() {
    let d = tempfile::tempdir().unwrap();
    write_config(d.path());
    let first = sign_in(d.path(), 1);
    for no in ["\n", "n\n", "yep\n"] {
        let (ok, out) = on_a_terminal(d.path(), no, || {});
        assert!(!ok && out.contains("nothing revoked"), "{out}");
    }
    assert!(cli(d.path()).authenticate(&first).is_some());
    let mut late = String::new();
    let (ok, out) = on_a_terminal(d.path(), "y\n", || late = sign_in(d.path(), 2));
    assert!(ok && out.contains("active sign-in keys: 1 "), "{out}");
    assert!(out.contains("revoked sign-in keys: 2 "), "{out}");
    let keys = cli(d.path());
    assert!(keys.authenticate(&first).is_none() && keys.authenticate(&late).is_none());
    assert!(keys.authenticate(TOKEN).is_some());
}

/// A full or read-only disk: the change fails, and the server goes on with
/// what `keys.json` still says.
#[cfg(unix)]
#[test]
fn a_change_that_cannot_be_saved_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let store = KeyStore::open(d.path(), Some("owner-token-0123456789")).unwrap();
    let device = "synthetic-device-id-0001";
    let (key, secret) = store.sign_in(device, "phone").unwrap();
    let writable = |yes: bool| {
        let mode = if yes { 0o700 } else { 0o500 };
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    writable(false);
    if std::fs::write(d.path().join("probe"), "").is_ok() {
        eprintln!("skipped: root may write anywhere");
        return;
    }
    let before = store.list();
    assert!(matches!(
        store.sign_in(device, "phone"),
        Err(KeyError::Io(_))
    ));
    assert!(matches!(store.add("laptop", false), Err(KeyError::Io(_))));
    assert!(matches!(
        store.revoke(&key.name, false),
        Err(KeyError::Io(_))
    ));
    assert_eq!(store.list(), before);
    assert!(store.authenticate(&secret).is_some(), "still in keys.json");
    writable(true);
    let (again, new) = store.sign_in(device, "phone").unwrap();
    assert_eq!(again.id, key.id);
    assert!(store.authenticate(&secret).is_none());
    assert!(store.authenticate(&new).is_some());
}
