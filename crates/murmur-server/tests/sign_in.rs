//! AI key sign-in (D220) against mock AI servers: a good, a bad and a
//! repeated sign-in, and an AI server that accepts any key, redirects, never
//! answers or is down.

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use murmur_cloud::testing::{MockServer, Reply};
use murmur_protocol::admin::{code, AdminError, CreatedKey};
use murmur_server::keys::{sha256_hex, KeyStore};
use murmur_server::{sign_in, Config, ServerHandle};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const GOOD: &str = "sk-LEAKCHECK-good-4f1c9a7e";
const BAD: &str = "sk-LEAKCHECK-bad-0b8d2e6f";

fn reply(ok: bool) -> Reply {
    match ok {
        true => Reply::json(200, serde_json::json!({"object": "list", "data": []})),
        false => Reply::json(401, serde_json::json!({"error": {"message": "bad key"}})),
    }
}

/// An AI server that knows one key, [`GOOD`].
fn ai() -> MockServer {
    MockServer::start(|r, _| {
        assert_eq!(
            (r.method.as_str(), r.target.as_str()),
            ("GET", "/v1/models")
        );
        reply(r.header("authorization") == Some(&format!("Bearer {GOOD}")))
    })
}

fn cfg(ai_url: String) -> Config {
    Config {
        ai_url: Some(ai_url),
        ai_sign_in: Some(true),
        ..mock_cfg("hello")
    }
}

/// The key store in `dir`, as the CLI and the server share it.
fn on_disk(dir: &Path, ai_url: String) -> Config {
    Config {
        state_dir: Some(dir.into()),
        ..cfg(ai_url)
    }
}

fn device(n: usize) -> String {
    format!("synthetic-device-id-{n:08}")
}

fn body(key: &str, device_id: &str, name: &str) -> String {
    serde_json::json!({"ai_key": key, "device_id": device_id, "device_name": name}).to_string()
}

const JSON: &str = "Content-Type: application/json\r\n";

/// (status, the whole answer, its body)
async fn post(addr: SocketAddr, body: &str) -> (u16, String, String) {
    post_as(addr, JSON, body).await
}

async fn post_as(addr: SocketAddr, headers: &str, body: &str) -> (u16, String, String) {
    http_post(addr, "/v1/sign-in", headers, body).await
}

/// Wait for `done`, however slow the machine is.
async fn until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let t0 = Instant::now();
    while !done().await {
        assert!(t0.elapsed() < Duration::from_secs(60), "waited for: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn sign_in(s: &ServerHandle, key: &str, n: usize) -> Result<CreatedKey, (u16, String)> {
    let (status, _, text) = post(s.addr(), &body(key, &device(n), "Test Phone")).await;
    match status {
        201 => Ok(serde_json::from_str(&text).unwrap()),
        _ => Err((
            status,
            serde_json::from_str::<AdminError>(&text).unwrap().code,
        )),
    }
}

fn refused(status: u16, code: &str) -> Option<(u16, String)> {
    Some((status, code.into()))
}

async fn get(s: &ServerHandle, path: &str, token: &str) -> u16 {
    http_get(s.addr(), path, Some(token)).await.0
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_key_gets_a_murmur_key_that_works_everywhere_but_admin() {
    let d = tempfile::tempdir().unwrap();
    let setup = d.path().join("org-setup.toml");
    std::fs::write(&setup, "name = \"Example Org\"\n").unwrap();
    let ai = ai();
    let mut c = on_disk(&d.path().join("state"), ai.url(""));
    c.org_setup = Some(setup);
    let s = start(c).await;
    let k = sign_in(&s, GOOD, 1).await.unwrap();
    assert_eq!(
        (k.key.name.as_str(), k.key.admin),
        ("signin-Test-Phone", false)
    );
    let mut ws = connect(s.addr(), Some(&k.secret)).await.unwrap();
    hello(&mut ws).await;
    for (path, status) in [
        ("/v1/health", 200),
        ("/v1/models", 200),
        ("/v1/org-setup", 200),
        ("/v1/whoami", 200),
        ("/v1/admin/keys", 403),
    ] {
        assert_eq!(get(&s, path, &k.secret).await, status, "{path}");
    }
    // An admin sees it and revokes it like any other key.
    s.keys()
        .unwrap()
        .revoke("signin-Test-Phone", false)
        .unwrap();
    assert_eq!(get(&s, "/v1/whoami", &k.secret).await, 401);

    // The key travelled in the header, never in the address.
    let seen = ai.requests();
    assert_eq!(seen.len(), 3, "the key, a made-up one, the key again");
    let auth: Vec<_> = seen.iter().map(|r| r.header("authorization")).collect();
    let good = format!("Bearer {GOOD}");
    assert_eq!((auth[0], auth[2]), (Some(&*good), Some(&*good)));
    assert!(auth[1].unwrap().starts_with("Bearer sk-") && auth[1] != auth[0]);

    // The AI server's word is asked for a bad key once.
    assert_eq!(
        sign_in(&s, BAD, 2).await.err(),
        refused(401, code::UNAUTHORIZED)
    );
    assert_eq!(ai.count(), 4);
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn off_is_404_and_so_is_a_server_without_an_ai_address() {
    let ai = ai();
    for c in [
        Config {
            ai_sign_in: None,
            ..cfg(ai.url(""))
        },
        Config {
            ai_url: None,
            ..cfg(ai.url(""))
        },
        Config {
            auth: murmur_server::config::AuthMode::None,
            ..cfg(ai.url(""))
        },
    ] {
        let s = start(c).await;
        assert_eq!(
            sign_in(&s, GOOD, 1).await.err(),
            refused(404, code::NOT_FOUND)
        );
        s.kill();
    }
    assert_eq!(ai.count(), 0);
}

/// [`ai`]'s address as one that isn't this machine, the LAN or a VPN to the
/// server, and still arrives here: on Linux 0.0.0.0 is this machine.
#[cfg(target_os = "linux")]
fn not_local(ai: &MockServer) -> String {
    ai.url("").replace("127.0.0.1", "0.0.0.0")
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn a_public_http_ai_server_gets_keys_only_when_the_admin_allows_it() {
    let ai = ai();
    for allowed in [None, Some(false)] {
        let s = start(Config {
            ai_sign_in_plain_http: allowed,
            ..cfg(not_local(&ai))
        })
        .await;
        assert_eq!(
            sign_in(&s, GOOD, 1).await.err(),
            refused(503, code::SIGN_IN_UNAVAILABLE)
        );
        s.kill();
    }
    assert_eq!(ai.count(), 0);
    let s = start(Config {
        ai_sign_in_plain_http: Some(true),
        ..cfg(not_local(&ai))
    })
    .await;
    let k = sign_in(&s, GOOD, 1).await.unwrap();
    assert_eq!(get(&s, "/v1/whoami", &k.secret).await, 200);
    assert_eq!(
        sign_in(&s, BAD, 2).await.err(),
        refused(401, code::UNAUTHORIZED)
    );
    s.kill();
}

/// The binary's start-up log and `check-config`, with the setting from the
/// environment as in a container.
#[cfg(target_os = "linux")]
#[test]
fn it_is_said_that_the_ai_keys_travel_unencrypted() {
    let d = tempfile::tempdir().unwrap();
    let conf = d.path().join("config.toml");
    let (token, state) = (d.path().join("token"), d.path().join("state"));
    std::fs::write(&token, TOKEN).unwrap();
    let ai = ai();
    let said = |url: &str, on: &str| {
        std::fs::write(
            &conf,
            format!(
                "bind = [\"127.0.0.1:0\"]\ntoken_file = {token:?}\nstate_dir = {state:?}\nai_url = {url:?}\nai_sign_in = true\n[model]\nasr_engine = {{ mock = {{ text = \"x\" }} }}\n[library]\ndir = {:?}\n",
                d.path().join("models")
            ),
        )
        .unwrap();
        let env = ("MURMUR_AI_SIGN_IN_PLAIN_HTTP", on);
        let out = run(&conf, &["check-config"])
            .env(env.0, env.1)
            .output()
            .unwrap();
        assert!(out.status.success(), "never a failure: {out:?}");
        let check = String::from_utf8(out.stdout).unwrap();
        let line = |all: &str, what: &str| all.lines().find(|l| l.contains(what)).map(String::from);

        let log = d.path().join("log");
        let mut child = run(&conf, &[])
            .env(env.0, env.1)
            .stderr(std::fs::File::create(&log).unwrap())
            .spawn()
            .unwrap();
        let t0 = Instant::now();
        let start = loop {
            let log = std::fs::read_to_string(&log).unwrap();
            // The whole line is there once the next one or its end is.
            if let Some(l) = line(&log, "AI key sign-in: on").filter(|_| log.ends_with('\n')) {
                break l;
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "{log}");
            std::thread::sleep(Duration::from_millis(20));
        };
        let _ = child.kill();
        let _ = child.wait();
        (line(&check, "AI key sign-in:").unwrap(), start)
    };
    const SAYS: &str = "people's AI keys travel to it unencrypted (ai_sign_in_plain_http)";
    let (check, start) = said(&not_local(&ai), "1");
    assert!(
        check.contains("refused a made-up one (HTTP 401)") && check.contains(SAYS),
        "{check}"
    );
    assert!(start.contains(SAYS) && start.contains("WARN"), "{start}");
    let (check, start) = said(&not_local(&ai), "");
    for l in [&check, &start] {
        assert!(l.contains("it can't work: ai_url is plain http://"), "{l}");
        assert!(
            l.contains("allow it with ai_sign_in_plain_http") && !l.contains(SAYS),
            "{l}"
        );
    }
    // https:// and an address on this machine without the setting: as before.
    for (url, on) in [("https://127.0.0.1:1", "1"), (&*ai.url(""), "")] {
        let (check, start) = said(url, on);
        assert!(
            !check.contains("encrypted") && !start.contains("encrypted"),
            "{check} {start}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_server_that_accepts_any_key_signs_nobody_in() {
    let any = MockServer::fixed(reply(true));
    let s = start(cfg(any.url("/v1"))).await;
    for key in [GOOD, BAD] {
        assert_eq!(
            sign_in(&s, key, 1).await.err(),
            refused(503, code::SIGN_IN_UNAVAILABLE)
        );
    }
    assert_eq!(s.keys().unwrap().active(), 1, "only the owner's");
    s.kill();
}

/// An AI server that accepted any key a moment ago, or starts to: a bad key
/// gets nothing, however the calls fall.
#[tokio::test(flavor = "multi_thread")]
async fn a_moment_of_accepting_any_key_is_not_enough() {
    for answers in [
        [true, false, false],
        [false, true, true],
        [true, true, false],
    ] {
        let ai = MockServer::sequence(answers.map(reply).to_vec());
        let s = start(cfg(ai.url(""))).await;
        assert!(sign_in(&s, BAD, 1).await.is_err(), "{answers:?}");
        assert_eq!(s.keys().unwrap().active(), 1, "{answers:?}");
        s.kill();
    }
}

/// A known limit (docs/security.md), written down so a change shows: copies of
/// the AI server that take turns, one of them accepting any key, can answer
/// yes, no, yes, and that lets a wrong key in.
#[tokio::test(flavor = "multi_thread")]
async fn known_limit_copies_that_take_turns_can_let_a_bad_key_in() {
    let ai = MockServer::start(|_, n| reply(n % 2 == 0));
    let s = start(cfg(ai.url(""))).await;
    assert!(sign_in(&s, BAD, 1).await.is_ok());
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_is_not_followed() {
    let other = MockServer::fixed(reply(true));
    for status in [301, 302, 307, 308] {
        let ai =
            MockServer::fixed(Reply::raw(status, "").header("Location", &other.url("/v1/models")));
        let s = start(cfg(ai.url(""))).await;
        assert_eq!(
            sign_in(&s, GOOD, 1).await.err(),
            refused(502, code::AI_SERVER_ERROR)
        );
        s.kill();
    }
    assert_eq!(other.count(), 0);
}

/// Down, broken or silent is not a wrong key: another answer, and no count
/// towards a lockout.
#[tokio::test(flavor = "multi_thread")]
async fn an_ai_server_that_is_down_is_not_a_failed_sign_in() {
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let broken = MockServer::fixed(Reply::raw(500, ""));
    let missing = MockServer::fixed(Reply::raw(404, ""));
    for url in [closed, broken.url(""), missing.url("")] {
        let mut c = cfg(url);
        c.auth_throttle.max_failures = 1;
        c.auth_throttle.exempt_loopback = false;
        let s = start(c).await;
        for _ in 0..3 {
            assert_eq!(
                sign_in(&s, GOOD, 1).await.err(),
                refused(502, code::AI_SERVER_ERROR)
            );
        }
        assert_eq!(get(&s, "/v1/whoami", TOKEN).await, 200);
        s.kill();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ai_server_that_never_answers_or_never_ends_is_cut_off() {
    let silent = MockServer::fixed(reply(true).delayed(Duration::from_secs(60)));
    // Headers at once, then a body without end: it is never read.
    let mut endless = Reply::raw(200, "");
    endless.chunks = vec![(Duration::from_millis(100), vec![b'x'; 1 << 16]); 600];
    let endless = MockServer::fixed(endless);
    let (a, b) = (
        start(cfg(silent.url(""))).await,
        start(cfg(endless.url(""))).await,
    );
    let t0 = Instant::now();
    let (r, e) = tokio::join!(sign_in(&a, GOOD, 1), sign_in(&b, GOOD, 1));
    assert_eq!(r.err(), refused(502, code::AI_SERVER_ERROR));
    let took = t0.elapsed();
    assert!(
        took < sign_in::TIME_LIMIT + Duration::from_secs(3),
        "{took:?}"
    );
    assert_eq!(e.err(), refused(503, code::SIGN_IN_UNAVAILABLE));
    a.kill();
    b.kill();
}

fn throttled(ai_url: String, max_failures: u32) -> Config {
    let mut c = cfg(ai_url);
    c.auth_throttle.max_failures = max_failures;
    c.auth_throttle.exempt_loopback = false;
    c
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_keys_lock_the_address_out_of_every_route() {
    let ai = ai();
    let s = start(throttled(ai.url(""), 3)).await;
    for n in 0..3 {
        assert_eq!(
            sign_in(&s, BAD, n).await.err(),
            refused(401, code::UNAUTHORIZED)
        );
    }
    let (status, head, text) = post(s.addr(), &body(GOOD, &device(1), "")).await;
    assert_eq!(status, 429, "{text}");
    assert!(
        head.to_ascii_lowercase().contains("retry-after: "),
        "{head}"
    );
    assert_eq!(ai.count(), 3, "a locked out address reaches no AI server");
    assert_eq!(get(&s, "/v1/whoami", TOKEN).await, 429);
    s.kill();
}

/// Someone with a good Murmur key or AI key of their own can't use it to wipe
/// the count between guesses.
#[tokio::test(flavor = "multi_thread")]
async fn a_good_key_between_guesses_does_not_reset_the_count() {
    let ai = ai();
    let s = start(throttled(ai.url(""), 3)).await;
    for _ in 0..2 {
        assert_eq!(sign_in(&s, BAD, 1).await.err().unwrap().0, 401);
        assert_eq!(get(&s, "/v1/whoami", TOKEN).await, 200);
        assert!(sign_in(&s, GOOD, 1).await.is_ok());
    }
    assert_eq!(sign_in(&s, BAD, 1).await.err().unwrap().0, 401);
    assert_eq!(sign_in(&s, GOOD, 1).await.err().unwrap().0, 429);
    // Their dictation goes on: the server's own count was wiped, as ever.
    assert_eq!(get(&s, "/v1/whoami", TOKEN).await, 200);
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn hanging_up_before_the_answer_still_counts() {
    // The AI server answers only once the client that asked is gone.
    let gone = Arc::new(AtomicUsize::new(0));
    let g = gone.clone();
    let ai = MockServer::start(move |_, n| {
        while g.load(Ordering::SeqCst) <= n {
            std::thread::sleep(Duration::from_millis(5));
        }
        reply(false)
    });
    let s = start(throttled(ai.url(""), 2)).await;
    for n in 0..2 {
        let b = body(BAD, &device(n), "");
        let mut c = tokio::net::TcpStream::connect(s.addr()).await.unwrap();
        c.write_all(
            format!(
                "POST /v1/sign-in HTTP/1.1\r\nHost: x\r\n{JSON}Content-Length: {}\r\n\r\n{b}",
                b.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        until("the AI server is asked", async || ai.count() > n).await;
        drop(c);
        // Let the server see it. Too short on a slow machine can only hide a
        // failure, never cause one.
        tokio::time::sleep(Duration::from_millis(100)).await;
        gone.fetch_add(1, Ordering::SeqCst);
    }
    // A malformed request counts nothing, and is refused later than a lockout.
    until("both counted", async || {
        post_as(s.addr(), "", "").await.0 == 429
    })
    .await;
    assert_eq!(ai.count(), 2);
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_signs_in_again_keeps_one_key() {
    let ai = ai();
    let d = tempfile::tempdir().unwrap();
    let s = start(on_disk(d.path(), ai.url(""))).await;
    let first = sign_in(&s, GOOD, 1).await.unwrap();
    let again = sign_in(&s, GOOD, 1).await.unwrap();
    assert_eq!(
        (&first.key.id, &first.key.name),
        (&again.key.id, &again.key.name)
    );
    assert_eq!(get(&s, "/v1/whoami", &first.secret).await, 401);
    assert_eq!(get(&s, "/v1/whoami", &again.secret).await, 200);
    // Another device with the same name is another key.
    let other = sign_in(&s, GOOD, 2).await.unwrap();
    assert_eq!(other.key.name, "signin-Test-Phone-2");
    assert_eq!(get(&s, "/v1/whoami", &again.secret).await, 200);
    // Revoked stays revoked; the device gets a new record.
    let keys = s.keys().unwrap();
    keys.revoke_id(&again.key.id, false).unwrap();
    let new = sign_in(&s, GOOD, 1).await.unwrap();
    assert_ne!(new.key.id, again.key.id);
    assert_eq!(get(&s, "/v1/whoami", &again.secret).await, 401);
    // A name an admin's key could have can't be taken, nor a broken one made.
    for (n, sent, name) in [
        (3, "owner", "signin-owner"),
        (4, " \u{5d8}\u{5dc}\n\u{1b}[31m", "signin-31m"),
        (5, "\u{5d8}\u{5dc}\u{5e4}\u{5d5}\u{5df}", "signin-device"),
        (6, "k-0000000000000000", "signin-k-0000000000000000"),
    ] {
        let (status, _, text) = post(s.addr(), &body(GOOD, &device(n), sent)).await;
        assert_eq!(status, 201, "{text}");
        let k: CreatedKey = serde_json::from_str(&text).unwrap();
        assert_eq!(k.key.name, name);
    }
    s.kill();
}

/// Sign-ins at once, with the CLI adding keys to the same file: every key
/// that was handed out works.
#[tokio::test(flavor = "multi_thread")]
async fn sign_ins_at_once_and_the_cli_lose_no_key() {
    let ai = ai();
    let d = tempfile::tempdir().unwrap();
    let s = Arc::new(start(on_disk(d.path(), ai.url(""))).await);
    let dir = d.path().to_path_buf();
    let cli = std::thread::spawn(move || {
        let store = KeyStore::open(&dir, None).unwrap();
        (0..12)
            .map(|n| store.add(&format!("cli-{n}"), false).unwrap().1)
            .collect::<Vec<_>>()
    });
    let jobs: Vec<_> = (0..12)
        .map(|n| {
            let s = s.clone();
            tokio::spawn(async move { sign_in(&s, GOOD, n).await.unwrap().secret })
        })
        .collect();
    let mut secrets = Vec::new();
    for j in jobs {
        secrets.push(j.await.unwrap());
    }
    secrets.extend(cli.join().unwrap());
    let store = s.keys().unwrap();
    assert_eq!(store.active(), 25);
    for k in &secrets {
        assert!(store.authenticate(k).is_some());
    }
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_ins_that_reach_the_ai_server_are_limited() {
    let ai = MockServer::fixed(Reply::raw(500, ""));
    let s = start(cfg(ai.url(""))).await;
    let mut last = 0;
    for n in 0..=sign_in::MAX_PER_WINDOW as usize {
        last = sign_in(&s, GOOD, n).await.err().unwrap().0;
    }
    assert_eq!(last, 429);
    assert_eq!(ai.count(), sign_in::MAX_PER_WINDOW as usize);
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_or_slow_request_is_refused_without_asking_anyone() {
    let ai = ai();
    let mut c = cfg(ai.url(""));
    c.handshake_timeout_ms = 300;
    let s = start(c).await;
    for b in [
        String::new(),
        format!("\"{GOOD}\""),
        format!("{{\"ai_key\": \"{GOOD}\""),
        format!("{{\"ai_key\": [\"{GOOD}\"]}}"),
        body("", &device(1), ""),
        body(&format!("{GOOD}\r\nX-Evil: 1"), &device(1), ""),
        body(GOOD, "android", ""),
        body(GOOD, &device(1), &"x".repeat(8 * 1024)),
    ] {
        let (status, all, _) = post(s.addr(), &b).await;
        assert_eq!(status, 400, "{all}");
        assert!(!all.contains("LEAKCHECK"), "{all}");
    }
    // What a web page can send without the browser asking this server first,
    // and that question itself.
    for t in ["", "Content-Type: text/plain\r\n"] {
        let (status, _, text) = post_as(s.addr(), t, &body(GOOD, &device(1), "")).await;
        assert_eq!(status, 400, "{text}");
    }
    let mut t = tokio::net::TcpStream::connect(s.addr()).await.unwrap();
    t.write_all(b"OPTIONS /v1/sign-in HTTP/1.1\r\nHost: x\r\nOrigin: http://e.example\r\nAccess-Control-Request-Method: POST\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut out = String::new();
    t.read_to_string(&mut out).await.unwrap();
    assert!(out.starts_with("HTTP/1.1 405"), "{out}");
    assert!(
        !out.to_ascii_lowercase().contains("access-control"),
        "{out}"
    );
    // A body that never comes does not hold the connection.
    let mut t = tokio::net::TcpStream::connect(s.addr()).await.unwrap();
    t.write_all(
        format!("POST /v1/sign-in HTTP/1.1\r\nHost: x\r\n{JSON}Content-Length: 100\r\n\r\n{{")
            .as_bytes(),
    )
    .await
    .unwrap();
    let mut out = [0u8; 12];
    tokio::time::timeout(Duration::from_secs(3), t.read_exact(&mut out))
        .await
        .expect("an answer")
        .unwrap();
    assert_eq!(&out, b"HTTP/1.1 400");
    assert_eq!(ai.count(), 0);
    s.kill();
}

/// The apps have one field for both kinds of key (D222).
#[tokio::test(flavor = "multi_thread")]
async fn a_murmur_key_is_refused_and_never_reaches_the_ai_server() {
    // Down: an active key gets its answer all the same.
    let ai = MockServer::fixed(Reply::raw(500, ""));
    let s = start(throttled(ai.url(""), 2)).await;
    let keys = s.keys().unwrap();
    let (_, mine) = keys.add("phone", false).unwrap();
    let (old, revoked) = keys.add("old-phone", false).unwrap();
    keys.revoke(&old.id, false).unwrap();
    for key in [TOKEN, &mine, TOKEN, &mine] {
        let r = sign_in(&s, key, 1).await;
        assert_eq!(r.err(), refused(401, code::UNAUTHORIZED));
    }
    // Four refusals, but no guess: the address isn't locked out.
    assert_eq!(get(&s, "/v1/whoami", &mine).await, 200);
    // A revoked one counts, as on every other route.
    for _ in 0..2 {
        let r = sign_in(&s, &revoked, 1).await;
        assert_eq!(r.err(), refused(401, code::UNAUTHORIZED));
    }
    assert_eq!(get(&s, "/v1/whoami", &mine).await, 429);
    assert_eq!(ai.count(), 0);
    s.kill();
}

/// With no turn left all keys get one answer: a good Murmur key that still
/// got another one could be guessed at without a lockout.
#[tokio::test(flavor = "multi_thread")]
async fn with_no_turn_left_a_murmur_key_looks_like_any_other() {
    let ai = ai();
    let s = start(throttled(ai.url(""), 2)).await;
    let (_, mine) = s.keys().unwrap().add("phone", false).unwrap();
    for _ in 0..sign_in::MAX_PER_WINDOW {
        let r = sign_in(&s, &mine, 1).await;
        assert_eq!(r.err(), refused(401, code::UNAUTHORIZED));
    }
    for key in [&mine, TOKEN, "sk-LEAKCHECK-guess"] {
        assert_eq!(sign_in(&s, key, 1).await.err().unwrap().0, 429, "{key}");
    }
    assert_eq!(ai.count(), 0);
    s.kill();
}

fn run(conf: &Path, args: &[&str]) -> std::process::Command {
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_murmur-server"));
    c.args(args).arg("--config").arg(conf);
    c
}

/// The real binary at `RUST_LOG=trace`: after good, bad and malformed
/// sign-ins the AI key (or its hash) is in no log line, file or answer.
#[tokio::test(flavor = "multi_thread")]
async fn the_ai_key_is_nowhere_afterwards() {
    let accept_any = Arc::new(AtomicBool::new(false));
    let any = accept_any.clone();
    let ai = MockServer::start(move |r, _| {
        // It repeats the key back, and the server must not.
        let auth = r.header("authorization").unwrap_or("").to_string();
        let mut a = reply(any.load(Ordering::SeqCst) || auth.ends_with(GOOD));
        a.body = auth.clone().into_bytes();
        a.header("X-Echo", &auth)
    });
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    let conf = d.path().join("config.toml");
    let token = d.path().join("token");
    std::fs::write(&token, TOKEN).unwrap();
    std::fs::write(
        &conf,
        format!(
            "bind = [\"127.0.0.1:0\"]\ntoken_file = {token:?}\nstate_dir = {state:?}\nai_url = {:?}\nai_sign_in = true\n[model]\nasr_engine = {{ mock = {{ text = \"x\" }} }}\n",
            ai.url("")
        ),
    )
    .unwrap();
    let log = d.path().join("log");
    let mut child = run(&conf, &[])
        .env("RUST_LOG", "trace,hyper=trace,reqwest=trace,rustls=trace")
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    let read = || std::fs::read_to_string(&log).unwrap();
    let t0 = Instant::now();
    let addr: SocketAddr = loop {
        if let Some(a) = read().split("listening=").nth(1) {
            if let Some(a) = a.split_whitespace().next().filter(|_| a.contains('\n')) {
                break a.parse().unwrap();
            }
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "{}", read());
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let requests = [
        body(GOOD, &device(1), "Test Phone"),
        body(BAD, &device(2), ""),
        format!("{{\"ai_key\": \"{BAD}\", \"device_id\": 7}}"),
        format!("\"{BAD}\""),
    ];
    let mut statuses = Vec::new();
    let mut shown = String::new();
    for b in &requests {
        let (status, all, _) = post(addr, b).await;
        statuses.push(status);
        shown.push_str(&all);
    }
    accept_any.store(true, Ordering::SeqCst);
    let (status, all, _) = post(addr, &body(BAD, &device(3), "")).await;
    statuses.push(status);
    shown.push_str(&all);
    drop(ai);
    let (status, all, _) = post(addr, &body(GOOD, &device(3), "")).await;
    statuses.push(status);
    shown.push_str(&all);
    assert_eq!(statuses, [201, 401, 400, 400, 503, 502]);
    let _ = std::process::Command::new("kill")
        .arg("-TERM")
        .arg(child.id().to_string())
        .status();
    assert!(child.wait().unwrap().success());

    let log = read();
    for line in [
        "will be checked by 127.0.0.1",
        "key issued",
        "refused the key (HTTP 401)",
        "accepts any key",
    ] {
        assert!(log.contains(line), "{line}: {log}");
    }
    let mut places = vec![("log".to_string(), log), ("answers".into(), shown)];
    for e in std::fs::read_dir(&state).unwrap() {
        let p = e.unwrap().path();
        places.push((
            p.display().to_string(),
            std::fs::read_to_string(&p).unwrap(),
        ));
    }
    assert!(places.iter().any(|(_, s)| s.contains("\"device\"")));
    for (place, text) in &places {
        for key in [GOOD, BAD] {
            for needle in [key, &key[13..], &sha256_hex(key)] {
                assert!(!text.contains(needle), "{needle} in {place}: {text}");
            }
        }
    }
}

#[test]
fn check_config_says_whether_sign_in_works() {
    let d = tempfile::tempdir().unwrap();
    let conf = d.path().join("config.toml");
    let token = d.path().join("token");
    std::fs::write(&token, TOKEN).unwrap();
    let (good, any) = (ai(), MockServer::fixed(reply(true)));
    let proxy = MockServer::fixed(Reply::raw(403, ""));
    let on = |url: &str| format!("ai_sign_in = true\nai_url = \"{url}\"\n");
    for (extra, env, says) in [
        (String::new(), None, "off\n"),
        (
            on(&good.url("")),
            None,
            "on, keys checked by 127.0.0.1, which refused a made-up one (HTTP 401)\n",
        ),
        (
            on(&proxy.url("")),
            None,
            "on, keys checked by 127.0.0.1, which refused a made-up one (HTTP 403)\n",
        ),
        (
            on(&any.url("")),
            None,
            "on, but it can't work: the AI server accepts any key",
        ),
        (
            on("http://203.0.113.5"),
            None,
            "on, but it can't work: ai_url is plain http",
        ),
        (
            on("http://127.0.0.1:1"),
            None,
            "on, but it can't work: could not connect",
        ),
        (
            String::new(),
            Some("1"),
            "on, but it can't work: ai_url is not set",
        ),
        ("ai_sign_in = false\n".into(), Some("1"), "off\n"),
    ] {
        std::fs::write(&conf, format!("token_file = {token:?}\n{extra}")).unwrap();
        let mut c = run(&conf, &["check-config"]);
        c.env_remove("MURMUR_AI_SIGN_IN")
            .env_remove("MURMUR_AI_URL");
        if let Some(v) = env {
            c.env("MURMUR_AI_SIGN_IN", v);
        }
        let out = c.output().unwrap();
        assert!(out.status.success(), "never a failure: {out:?}");
        let shown = String::from_utf8(out.stdout).unwrap();
        assert!(
            shown.contains(&format!("AI key sign-in: {says}")),
            "{extra}: {shown}"
        );
    }
}
