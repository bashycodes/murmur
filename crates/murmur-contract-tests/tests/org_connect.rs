//! D222: one key field, two kinds of key. `org_connect::connect` against real
//! murmur-servers with a mock AI server, and against servers that must never
//! see the key.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use murmur_cloud::testing::{MockServer, Reply};
use murmur_contract_tests::*;
use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::sign_in::SignIn;
use murmur_remote::org_connect::{connect, line, Connected, PLAINTEXT};
use murmur_router::ServerConfig;
use sha2::{Digest, Sha256};

const AI_KEY: &str = "sk-LEAKCHECK-good-7a31";

fn typed(key: &str) -> SignIn {
    SignIn {
        ai_key: key.into(),
        device_id: "synthetic-device-id-0001".into(),
        device_name: "Test PC".into(),
    }
}

fn go(cfg: &ServerConfig, key: &str) -> Result<Connected, AdminError> {
    connect(cfg, "contract-tests", Some(&typed(key)), false)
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
    assert_eq!(a.ai_server, Some(ai.url("")));
    // The same device again: one key on the server, the earlier one replaced.
    let b = go(&cfg, AI_KEY).ok().unwrap();
    let saved = |token: &str| {
        let cfg = server_config(s.addr(), token);
        connect(&cfg, "contract-tests", None, false)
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
        token: None,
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

/// D111 allows it, so it is asked, not refused; TEST-NET-3 is never reached.
#[test]
fn a_public_address_without_tls_asks_first() {
    let public = ServerConfig {
        host: "203.0.113.5".into(),
        ..Default::default()
    };
    assert_eq!(code_of(go(&public, AI_KEY)), PLAINTEXT);
    let tls = ServerConfig {
        tls: true,
        port: 1,
        host: "127.0.0.1".into(),
        ..Default::default()
    };
    assert_eq!(code_of(go(&tls, AI_KEY)), code::CONNECT_FAILED);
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

/// `http://localhost` names the server's machine: used here only when that is
/// this machine too.
#[test]
fn an_ai_address_on_the_servers_own_machine_is_no_address() {
    let n = Arc::new(AtomicUsize::new(0));
    let named = n.clone();
    // A Murmur server as far as this flow can see, reached by another name.
    let s = MockServer::start(move |r, _| {
        named.fetch_add(1, Ordering::SeqCst);
        match r.path() {
            "/v1/sign-in" => Reply::json(404, serde_json::json!({"code": code::NOT_FOUND})),
            "/v1/whoami" => Reply::json(200, serde_json::json!({"name": "pc"})),
            _ => Reply::json(
                200,
                serde_json::json!({"ai_server": "http://localhost:4000"}),
            ),
        }
    });
    let cfg = stranger(&s);
    let local = go(&cfg, TOKEN).ok().unwrap();
    assert_eq!(local.ai_server.as_deref(), Some("http://localhost:4000"));
    // 0.0.0.0 reaches this machine without being its loopback address.
    let other = ServerConfig {
        host: "0.0.0.0".into(),
        ..cfg
    };
    let c = connect(&other, "contract-tests", Some(&typed(TOKEN)), true);
    assert_eq!(c.ok().unwrap().ai_server, None);
    assert_eq!(n.load(Ordering::SeqCst), 6);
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
