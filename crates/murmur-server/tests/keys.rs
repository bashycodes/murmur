//! Named keys (D38): migration from the single token, revoke on the next
//! connection, hot reload of CLI changes, usage stats across a restart,
//! and the `murmur-server keys` CLI.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};

use common::*;
use murmur_core::config::SessionConfig;
use murmur_protocol::{ClientMsg, ServerMsg};
use murmur_server::keys::{KeyError, KeyStore, KEYS_FILE, OWNER, USAGE_FILE};
use murmur_server::Config;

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

async fn dictate(ws: &mut Ws, sid: u64, ms: usize) {
    send(
        ws,
        &ClientMsg::Start {
            sid,
            config: SessionConfig::default(),
        },
    )
    .await;
    assert!(matches!(recv(ws).await, Some(ServerMsg::Started { .. })));
    send_audio(ws, &speech(ms)).await;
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
async fn cli_added_key_works_without_restart_and_revoke_hits_the_next_connection() {
    let d = tempfile::tempdir().unwrap();
    let s = start(file_cfg(d.path())).await;
    let (_, secret) = cli(d.path()).add("phone", false).unwrap();
    // Hot reload: the running server knows the new key at once.
    let mut open = connect(s.addr(), Some(&secret)).await.unwrap();
    hello(&mut open).await;
    assert_eq!(http_get(s.addr(), "/v1/health", Some(&secret)).await.0, 200);

    cli(d.path()).revoke("phone", false).unwrap();
    // Next connection and health: 401.
    assert!(connect(s.addr(), Some(&secret)).await.is_err());
    assert_eq!(http_get(s.addr(), "/v1/health", Some(&secret)).await.0, 401);
    // The open session is not killed: it still dictates.
    dictate(&mut open, 1, 300).await;
    // Other keys are untouched.
    assert!(connect(s.addr(), Some(TOKEN)).await.is_ok());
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
    let mut open = connect(s.addr(), Some(&signed_in[0])).await.unwrap();
    hello(&mut open).await;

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
    for k in &signed_in {
        assert!(connect(s.addr(), Some(k)).await.is_err());
        assert_eq!(http_get(s.addr(), "/v1/health", Some(k)).await.0, 401);
    }
    for k in [&named, &admin, TOKEN] {
        assert_eq!(http_get(s.addr(), "/v1/health", Some(k)).await.0, 200);
    }
    // As with one key: a connection that is already open goes on.
    dictate(&mut open, 1, 300).await;
    dictate(&mut open, 2, 300).await;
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
