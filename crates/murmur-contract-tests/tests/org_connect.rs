//! D222: one key field, two kinds of key. `org_connect::connect` against real
//! murmur-servers with a mock AI server, and against servers that must never
//! see the key.

use murmur_cloud::testing::{MockServer, Reply};
use murmur_contract_tests::*;
use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::sign_in::SignIn;
use murmur_remote::admin::AdminClient;
use murmur_remote::org_connect::{
    connect, line, sign_in, ConnectForm, Connected, Device, Failure, AI_PLAINTEXT, PLAINTEXT,
};
use murmur_router::ServerConfig;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

const AI_KEY: &str = "sk-LEAKCHECK-good-7a31";

fn typed(key: &str) -> SignIn {
    SignIn {
        ai_key: key.into(),
        device_id: "synthetic-device-id-0001".into(),
        device_name: "Test PC".into(),
    }
}

fn go(cfg: &ServerConfig, key: &str) -> Result<Connected, AdminError> {
    connect(cfg, "contract-tests", Some(&typed(key)), false, &[])
}

fn code_of(r: Result<Connected, AdminError>) -> String {
    r.err().map(|e| e.code).unwrap_or_default()
}

/// An AI server that knows [`AI_KEY`].
fn ai() -> MockServer {
    MockServer::start(|r, _| {
        let ok = r.header("authorization") == Some(&format!("Bearer {AI_KEY}"));
        Reply::json(if ok { 200 } else { 401 }, serde_json::json!({"data": []}))
    })
}

fn signs_in(ai_url: String) -> murmur_server::Config {
    murmur_server::Config {
        ai_url: Some(ai_url),
        ai_sign_in: Some(true),
        ..server_cfg(mock_model("x"))
    }
}

#[test]
fn the_servers_answers_tell_the_two_keys_apart() {
    let ai = ai();
    let s = spawn_server(signs_in(ai.url("")));
    let cfg = server_config(s.addr(), "");

    let a = go(&cfg, AI_KEY).ok().unwrap();
    assert!(a.ai_key && a.token != AI_KEY);
    assert_eq!(a.ai_server, Some(Ok(ai.url("/v1"))), "as apps save it");
    // The same device again: one key on the server, the earlier one replaced.
    let b = go(&cfg, AI_KEY).ok().unwrap();
    let saved = |token: &str| {
        let cfg = server_config(s.addr(), token);
        connect(&cfg, "contract-tests", None, false, &[])
    };
    assert_eq!(code_of(saved(&a.token)), code::UNAUTHORIZED);
    let again = saved(&b.token).ok().unwrap();
    assert!(!again.ai_key && again.token == b.token);

    // An admin's Murmur key works on this server too.
    let m = go(&cfg, TOKEN).ok().unwrap();
    assert!(!m.ai_key && m.token == TOKEN);
    assert_eq!(code_of(go(&cfg, "sk-LEAKCHECK-bad")), code::UNAUTHORIZED);
    assert_eq!(code_of(go(&cfg, "sk LEAKCHECK")), code::BAD_REQUEST);
    s.kill();
    assert_eq!(code_of(go(&cfg, AI_KEY)), code::CONNECT_FAILED);
}

#[test]
fn a_server_without_sign_in_takes_a_murmur_key() {
    let s = spawn_mock_server("x");
    let cfg = server_config(s.addr(), "");
    let c = go(&cfg, TOKEN).ok().unwrap();
    assert!(!c.ai_key && c.token == TOKEN && c.ai_server.is_none());
    assert_eq!(code_of(go(&cfg, AI_KEY)), code::UNAUTHORIZED);

    let open = spawn_server(murmur_server::Config {
        auth: murmur_server::config::AuthMode::None,
        ..server_cfg(mock_model("x"))
    });
    let cfg = server_config(open.addr(), "");
    assert_eq!(code_of(go(&cfg, TOKEN)), code::AUTH_OFF);
}

#[test]
fn an_ai_server_that_is_down_is_not_a_wrong_key() {
    let down = MockServer::fixed(Reply::raw(500, ""));
    let s = spawn_server(signs_in(down.url("")));
    let e = go(&server_config(s.addr(), ""), AI_KEY).err().unwrap();
    assert_eq!(e.code, code::AI_SERVER_ERROR);
    // Nor in the way of a Murmur key, which it never sees.
    let asked = down.count();
    let c = go(&server_config(s.addr(), ""), TOKEN).ok().unwrap();
    assert!(!c.ai_key && c.token == TOKEN);
    assert_eq!(down.count(), asked);
}

#[test]
fn too_many_wrong_keys_say_how_long_to_wait() {
    // 127.0.0.1 is exempt from the lockout, so the answer is made up.
    let locked = MockServer::fixed(Reply::raw(429, "").header("Retry-After", "30"));
    let e = go(&stranger(&locked), AI_KEY).err().unwrap();
    assert_eq!(
        (e.code.as_str(), e.retry_after_s),
        (code::THROTTLED, Some(30))
    );
    assert!(line(&e).contains("30 s"));
}

fn stranger(s: &MockServer) -> ServerConfig {
    let at = s.url("").trim_start_matches("http://").to_string();
    server_config(at.parse().unwrap(), "")
}

/// After a typo in the address the key goes to nobody.
#[test]
fn a_server_that_is_not_murmur_never_sees_the_key() {
    for reply in [
        Reply::raw(404, "<h1>Not Found</h1>"),
        Reply::raw(200, "<h1>Welcome</h1>"),
        Reply::raw(401, "log in"),
        Reply::json(201, serde_json::json!({"secret": "x"})),
        Reply::raw(302, "").header("Location", "/elsewhere"),
    ] {
        let s = MockServer::fixed(reply);
        assert_eq!(code_of(go(&stranger(&s), AI_KEY)), code::UNSUPPORTED);
        let seen = s.requests();
        assert_eq!(seen.len(), 1);
        assert!(!format!("{:?}{:?}", seen[0].headers, seen[0].body).contains("LEAKCHECK"));
        assert_eq!(seen[0].header("authorization"), None);
    }
}

/// Either key, typed or saved. D111 allows it, so it is asked, not refused.
#[test]
fn a_public_address_without_tls_asks_first() {
    let public = ServerConfig {
        host: "203.0.113.5".into(),
        token: TOKEN.into(),
        ..Default::default()
    };
    assert_eq!(code_of(go(&public, AI_KEY)), PLAINTEXT);
    let saved = |plain_ok| code_of(connect(&public, "contract-tests", None, plain_ok, &[]));
    assert_eq!(saved(false), PLAINTEXT);
    // After a yes it is tried; TEST-NET-3 goes nowhere.
    assert_eq!(saved(true), code::CONNECT_FAILED);
    // A name that leads nowhere says nothing about being safe.
    let nowhere = ServerConfig {
        host: "murmur.invalid".into(),
        ..Default::default()
    };
    assert_eq!(code_of(go(&nowhere, AI_KEY)), code::CONNECT_FAILED);
    let tls = ServerConfig {
        tls: true,
        port: 1,
        host: "127.0.0.1".into(),
        ..Default::default()
    };
    assert_eq!(code_of(go(&tls, AI_KEY)), code::CONNECT_FAILED);
}

/// Both servers public and without TLS: two questions, as the Murmur server
/// says where the AI server is only after it got the key.
/// `org_connect`'s own tests watch what arrives at the AI server.
#[cfg(target_os = "linux")]
#[test]
fn two_public_addresses_are_two_questions() {
    let s = spawn_server(murmur_server::Config {
        ai_url: Some("http://203.0.113.5:4000".into()),
        ..server_cfg(mock_model("x"))
    });
    // On Linux 0.0.0.0 is this machine, and not one of the private ranges.
    let cfg = ServerConfig {
        host: "0.0.0.0".into(),
        ..server_config(s.addr(), "")
    };
    let go = |plain_ok, ai_ok: &[&str]| {
        connect(&cfg, "contract-tests", Some(&typed(TOKEN)), plain_ok, ai_ok)
    };
    let ai = "http://203.0.113.5:4000/v1";
    // The yes to one is none to the other.
    assert_eq!(code_of(go(false, &[ai])), PLAINTEXT);
    let e = go(true, &[]).err().unwrap();
    assert_eq!((e.code.as_str(), e.message.as_str()), (AI_PLAINTEXT, ai));
    assert_eq!(line(&e), ai, "for the page's question");
    let c = go(true, &[ai]).ok().unwrap();
    assert_eq!(c.ai_line(), "AI server: 203.0.113.5, unencrypted");
    assert_eq!(c.ai_server, Some(Ok(ai.into())));
    s.kill();
}

const UP: u8 = 0;
/// Goes down with the next sign-in: its answer is the last good one.
const LAST_ANSWER: u8 = 1;
const DOWN: u8 = 2;

/// Another address of the server at `to`, as a name is beside an IP address:
/// it passes everything on, but names the AI server `ai`.
fn other_address(to: std::net::SocketAddr, ai: &'static str) -> (MockServer, Arc<AtomicU8>) {
    use std::io::{Read, Write};
    let state = Arc::new(AtomicU8::new(UP));
    let now = state.clone();
    let s = MockServer::start(move |r, _| {
        if now.load(Ordering::SeqCst) == DOWN {
            return Reply::raw(500, "");
        }
        let mut c = std::net::TcpStream::connect(to).unwrap();
        let auth = r.header("authorization").unwrap_or("none");
        let head = format!(
            "{} {} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nAuthorization: {auth}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            r.method,
            r.target,
            r.body.len()
        );
        c.write_all(&[head.as_bytes(), &r.body].concat()).unwrap();
        let mut answer = String::new();
        c.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        if status == 201 && now.load(Ordering::SeqCst) == LAST_ANSWER {
            now.store(DOWN, Ordering::SeqCst);
        }
        match serde_json::from_str::<serde_json::Value>(body) {
            Ok(mut v) if v.get("ai_server").is_some() => {
                v["ai_server"] = ai.into();
                Reply::json(status, v)
            }
            _ => Reply::raw(status, body),
        }
    });
    (s, state)
}

/// D234: until the app saves the new key it goes on with the saved one, so
/// that one works after a Cancel, or when the server goes away halfway.
#[test]
fn a_sign_in_that_is_not_finished_ends_no_saved_key() {
    const AI: &str = "http://203.0.113.5:4000/v1";
    let ai = ai();
    let s = spawn_server(signs_in(ai.url("")));
    let (other, state) = other_address(s.addr(), AI);
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("organization.json");
    let go = |to: &ServerConfig, saved: &ServerConfig, yes: &str| -> Result<Connected, Failure> {
        let form = ConnectForm {
            address: "x".into(),
            key: AI_KEY.into(),
            ai_plain_ok: yes.into(),
            ..Default::default()
        };
        let me = Device {
            state: &file,
            new_id: "synthetic-device-id-0001".into(),
            name: "Test PC".into(),
            client: "contract-tests",
        };
        sign_in(&form, &mut to.clone(), saved, "", me)
    };
    let admin = AdminClient::new(server_config(s.addr(), TOKEN), "contract-tests");
    let works = |token: &str| {
        let c = AdminClient::new(server_config(s.addr(), token), "contract-tests");
        c.whoami().is_ok()
    };
    let signed_in = || {
        let keys = admin.list_keys().unwrap().keys;
        keys.iter()
            .filter(|k| k.name.starts_with("signin-"))
            .count()
    };

    let here = server_config(s.addr(), "");
    let old = go(&here, &here, "").ok().unwrap().token;
    let saved = server_config(s.addr(), &old);
    let there = stranger(&other);

    // Cancel at the question, twice: the device has one more key, not two.
    for _ in 0..2 {
        let e = go(&there, &saved, "").err().unwrap();
        assert_eq!((e.code.as_str(), e.text.as_str()), (AI_PLAINTEXT, AI));
        assert!(works(&old), "after a Cancel");
        assert_eq!(signed_in(), 2);
    }
    // The server goes away right after the sign-in.
    state.store(LAST_ANSWER, Ordering::SeqCst);
    let e = go(&there, &saved, AI).err().unwrap();
    assert_ne!(e.code, AI_PLAINTEXT);
    assert!(works(&old), "after an error");
    state.store(UP, Ordering::SeqCst);
    let new = go(&there, &saved, AI).ok().unwrap().token;
    assert!(works(&new) && signed_in() == 2);

    // Again at the address the saved key is for: that one ends, so nothing
    // after it may fail.
    let saved = ServerConfig {
        token: new.clone(),
        ..there.clone()
    };
    state.store(LAST_ANSWER, Ordering::SeqCst);
    let newer = go(&there, &saved, AI).ok().unwrap().token;
    assert!(works(&newer) && !works(&new) && works(&old));
    assert_eq!(signed_in(), 2);
    s.kill();
}

#[test]
fn an_untrusted_certificate_stops_it_and_the_fingerprint_allows_it() {
    let ck = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let d = tempfile::tempdir().unwrap();
    let (cert, key) = (d.path().join("cert.pem"), d.path().join("key.pem"));
    std::fs::write(&cert, ck.cert.pem()).unwrap();
    std::fs::write(&key, ck.key_pair.serialize_pem()).unwrap();
    let ai = ai();
    let s = spawn_server(murmur_server::Config {
        tls: Some(murmur_server::config::TlsConfig { cert, key }),
        ..signs_in(ai.url(""))
    });
    let with = |pin: Option<String>| ServerConfig {
        tls: true,
        tls_pin_sha256: pin,
        ..server_config(s.addr(), "")
    };
    assert_eq!(code_of(go(&with(None), AI_KEY)), code::CERT_UNTRUSTED);
    let wrong = with(Some("00".repeat(32)));
    assert_eq!(code_of(go(&wrong, AI_KEY)), code::CERT_MISMATCH);
    assert_eq!(ai.count(), 0);
    let pin = Sha256::digest(ck.cert.der().as_ref());
    let pin = pin.iter().map(|b| format!("{b:02x}")).collect();
    assert!(go(&with(Some(pin)), AI_KEY).ok().unwrap().ai_key);
}

/// The keys saved on an admin's own PC survive its set up with an AI key.
#[test]
fn a_saved_admin_key_stays_unless_another_admin_key_is_typed() {
    let ai = ai();
    let s = spawn_server(signs_in(ai.url("")));
    let admin = AdminClient::new(server_config(s.addr(), TOKEN), "contract-tests");
    let second = admin.create_key("second-admin", true).unwrap().secret;
    let phone = admin.create_key("phone", false).unwrap().secret;
    let after = |saved: &str, key: &str| {
        let c = go(&server_config(s.addr(), saved), key).ok().unwrap();
        (c.token, c.ai_key)
    };
    assert_eq!(after(TOKEN, AI_KEY), (TOKEN.into(), true));
    assert_eq!(after(TOKEN, &phone), (TOKEN.into(), false));
    assert_eq!(after(TOKEN, &second), (second.clone(), false));
    // Any other saved key makes room, one that stopped working too.
    let (token, ai_key) = after(&phone, AI_KEY);
    assert!(ai_key && token != phone && token != AI_KEY);
    assert_eq!(after("no-longer-a-key", &phone), (phone.clone(), false));
    s.kill();
}

#[test]
fn every_error_has_one_short_line_without_the_servers_words() {
    for c in [
        code::CONNECT_FAILED,
        code::CERT_UNTRUSTED,
        code::CERT_MISMATCH,
        PLAINTEXT,
        code::UNSUPPORTED,
        code::BAD_REQUEST,
        code::UNAUTHORIZED,
        code::THROTTLED,
        code::AI_SERVER_ERROR,
        code::SIGN_IN_UNAVAILABLE,
        "too_many",
        code::NOT_FOUND,
        code::AUTH_OFF,
        code::SERVER_ERROR,
        "from a newer server",
    ] {
        let l = line(&AdminError::new(c, "LEAKCHECK said by the server"));
        assert!(l.len() <= 90 && l.ends_with('.'), "{c}: {l}");
        assert!(!l.contains("LEAKCHECK"), "{c}: {l}");
    }
}
