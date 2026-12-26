//! D222, D237: one field for the Murmur key. `org_connect::connect` against real
//! murmur-servers whose AI server must hear nothing of it, and against servers
//! that must never see the key.

use murmur_cloud::testing::{MockServer, Reply};
use murmur_contract_tests::*;
use murmur_protocol::admin::{code, AdminError};
use murmur_remote::admin::AdminClient;
use murmur_remote::org_connect::{connect, line, Connected, AI_PLAINTEXT, PLAINTEXT};
use murmur_router::ServerConfig;
use murmur_server::keys::read_list;
use sha2::{Digest, Sha256};

/// Imported as a key for the AI server too (`keys import --ai`).
const BOTH: &str = "sk-LEAKCHECK-both-7a31";
/// Imported as a Murmur key only.
const PLAIN: &str = "sk-LEAKCHECK-plain-7a31";

/// A typed key, on a device that has a key for an AI server.
fn go(cfg: &ServerConfig, key: &str) -> Result<Connected, AdminError> {
    connect(cfg, "contract-tests", Some(key), true, false, &[])
}

fn code_of(r: Result<Connected, AdminError>) -> String {
    r.err().map(|e| e.code).unwrap_or_default()
}

fn names_ai(ai_url: String) -> murmur_server::Config {
    murmur_server::Config {
        ai_url: Some(ai_url),
        ..server_cfg(mock_model("x"))
    }
}

/// A server with [`BOTH`] and [`PLAIN`].
fn with_keys(cfg: murmur_server::Config) -> TestServer {
    let s = spawn_server(cfg);
    for (key, ai) in [(BOTH, true), (PLAIN, false)] {
        let list = read_list(&format!("ann,{key}")).unwrap();
        s.keys().import(&list, ai, false).unwrap();
    }
    s
}

#[test]
fn the_server_says_whether_the_key_is_for_its_ai_server_too() {
    let ai = MockServer::fixed(Reply::raw(200, "{}"));
    let s = with_keys(names_ai(ai.url("")));
    let cfg = server_config(s.addr(), "");
    for (key, ai_key) in [(BOTH, Some(BOTH)), (PLAIN, None), (TOKEN, None)] {
        // For a plain key it answers as an older server does for every key.
        let c = go(&cfg, key).ok().unwrap();
        assert!(c.token == key && c.ai_key.as_deref() == ai_key);
        assert_eq!(c.ai_server, Some(Ok(ai.url("/v1"))), "as apps save it");
        // Nothing typed: the saved key is used the same way, but takes no
        // other key's place.
        let saved = server_config(s.addr(), key);
        for (ai_key_saved, ai_key) in [(false, ai_key), (true, None)] {
            let c = connect(&saved, "contract-tests", None, ai_key_saved, false, &[]);
            let c = c.ok().unwrap();
            assert!(c.token == key && c.ai_key.as_deref() == ai_key);
            assert!(c.ai_server.is_some());
        }
    }
    for (bad, why) in [
        ("sk-LEAKCHECK-somebody-elses", code::UNAUTHORIZED),
        ("sk-LEAKCHECK with a space", code::BAD_REQUEST),
        ("sk-short", code::BAD_REQUEST),
    ] {
        assert_eq!(code_of(go(&cfg, bad)), why);
    }
    assert_eq!(ai.count(), 0, "the app tests it, after saving the key");
    s.kill();
    assert_eq!(code_of(go(&cfg, BOTH)), code::CONNECT_FAILED);
}

#[test]
fn a_server_without_an_ai_server_or_without_keys() {
    let s = with_keys(server_cfg(mock_model("x")));
    let c = go(&server_config(s.addr(), ""), BOTH).ok().unwrap();
    assert!(c.ai_server.is_none());

    let open = spawn_server(murmur_server::Config {
        auth: murmur_server::config::AuthMode::None,
        ..server_cfg(mock_model("x"))
    });
    let cfg = server_config(open.addr(), "");
    assert_eq!(code_of(go(&cfg, TOKEN)), code::AUTH_OFF);
}

/// Revoked or pruned after the server's first answer: an error, so the app has
/// nothing to save.
#[test]
fn a_key_that_ends_halfway_is_refused() {
    let s = MockServer::start(|r, _| match (r.path(), r.header("authorization")) {
        ("/v1/whoami", Some(_)) => Reply::json(200, serde_json::json!({"id": "k-1", "name": "a"})),
        _ => Reply::json(401, serde_json::json!({"code": "unauthorized"})),
    });
    let e = go(&stranger(&s), BOTH).err().unwrap();
    assert_eq!(e.code, code::UNAUTHORIZED);
    assert_eq!(s.count(), 3);
}

/// The question without the key isn't one of the server's allowed wrong keys.
#[test]
fn setup_works_where_one_wrong_key_locks_the_address() {
    let mut cfg = server_cfg(mock_model("x"));
    cfg.auth_throttle.max_failures = 1;
    cfg.auth_throttle.exempt_loopback = false;
    let s = with_keys(cfg);
    let at = server_config(s.addr(), "");
    assert!(go(&at, PLAIN).is_ok());
    assert_eq!(
        code_of(go(&at, "sk-LEAKCHECK-mistyped")),
        code::UNAUTHORIZED
    );
    assert_eq!(code_of(go(&at, PLAIN)), code::THROTTLED);
}

#[test]
fn too_many_wrong_keys_say_how_long_to_wait() {
    // 127.0.0.1 is exempt from the lockout, so the answer is made up.
    let locked = MockServer::fixed(Reply::raw(429, "").header("Retry-After", "30"));
    let e = go(&stranger(&locked), BOTH).err().unwrap();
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
        // An AI server: the likeliest mistake.
        Reply::json(401, serde_json::json!({"error": {"code": "401"}})),
        Reply::json(200, serde_json::json!({"id": "k-1", "admin": true})),
        Reply::raw(302, "").header("Location", "/elsewhere"),
    ] {
        let s = MockServer::fixed(reply);
        assert_eq!(code_of(go(&stranger(&s), BOTH)), code::UNSUPPORTED);
        let seen = s.requests();
        assert_eq!(seen.len(), 1);
        assert!(!format!("{:?}{:?}", seen[0].headers, seen[0].body).contains("LEAKCHECK"));
        assert_eq!(seen[0].header("authorization"), None);
    }
}

/// Typed or saved. D111 allows it, so it is asked, not refused.
#[test]
fn a_public_address_without_tls_asks_first() {
    let public = ServerConfig {
        host: "203.0.113.5".into(),
        token: TOKEN.into(),
        ..Default::default()
    };
    assert_eq!(code_of(go(&public, BOTH)), PLAINTEXT);
    let saved = |plain_ok| {
        code_of(connect(
            &public,
            "contract-tests",
            None,
            false,
            plain_ok,
            &[],
        ))
    };
    assert_eq!(saved(false), PLAINTEXT);
    // After a yes it is tried; TEST-NET-3 goes nowhere.
    assert_eq!(saved(true), code::CONNECT_FAILED);
    // A name that leads nowhere says nothing about being safe.
    let nowhere = ServerConfig {
        host: "murmur.invalid".into(),
        ..Default::default()
    };
    assert_eq!(code_of(go(&nowhere, BOTH)), code::CONNECT_FAILED);
    let tls = ServerConfig {
        tls: true,
        port: 1,
        host: "127.0.0.1".into(),
        ..Default::default()
    };
    assert_eq!(code_of(go(&tls, BOTH)), code::CONNECT_FAILED);
}

/// Both servers public and without TLS: two questions, as the Murmur server
/// says where the AI server is only after it got the key.
/// `org_connect`'s own tests watch what arrives at the AI server.
#[cfg(target_os = "linux")]
#[test]
fn two_public_addresses_are_two_questions() {
    let s = spawn_server(names_ai("http://203.0.113.5:4000".into()));
    // On Linux 0.0.0.0 is this machine, and not one of the private ranges.
    let cfg = ServerConfig {
        host: "0.0.0.0".into(),
        ..server_config(s.addr(), "")
    };
    let go = |plain_ok, ai_ok: &[&str]| {
        connect(&cfg, "contract-tests", Some(TOKEN), false, plain_ok, ai_ok)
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

#[test]
fn an_untrusted_certificate_stops_it_and_the_fingerprint_allows_it() {
    let ck = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let d = tempfile::tempdir().unwrap();
    let (cert, key) = (d.path().join("cert.pem"), d.path().join("key.pem"));
    std::fs::write(&cert, ck.cert.pem()).unwrap();
    std::fs::write(&key, ck.key_pair.serialize_pem()).unwrap();
    let s = with_keys(murmur_server::Config {
        tls: Some(murmur_server::config::TlsConfig { cert, key }),
        ..server_cfg(mock_model("x"))
    });
    let with = |pin: Option<String>| ServerConfig {
        tls: true,
        tls_pin_sha256: pin,
        ..server_config(s.addr(), "")
    };
    assert_eq!(code_of(go(&with(None), BOTH)), code::CERT_UNTRUSTED);
    let wrong = with(Some("00".repeat(32)));
    assert_eq!(code_of(go(&wrong, BOTH)), code::CERT_MISMATCH);
    let pin = Sha256::digest(ck.cert.der().as_ref());
    let pin = pin.iter().map(|b| format!("{b:02x}")).collect();
    assert!(go(&with(Some(pin)), BOTH).is_ok());
}

/// An admin's own PC still manages the keys after its set up with their everyday
/// key.
#[test]
fn a_saved_admin_key_stays_unless_another_admin_key_is_typed() {
    let s = with_keys(names_ai("https://ai.example.lan".into()));
    let admin = AdminClient::new(server_config(s.addr(), TOKEN), "contract-tests");
    let second = admin.create_key("second-admin", true).unwrap().secret;
    let after = |saved: &str, key: &str| {
        let c = go(&server_config(s.addr(), saved), key).ok().unwrap();
        (c.token, c.ai_key.unwrap_or_default())
    };
    assert_eq!(after(TOKEN, BOTH), (TOKEN.into(), BOTH.into()));
    assert_eq!(after(TOKEN, PLAIN), (TOKEN.into(), "".into()));
    assert_eq!(after(TOKEN, &second), (second.clone(), "".into()));
    // Any other saved key makes room, one that stopped working too.
    assert_eq!(after(PLAIN, BOTH), (BOTH.into(), BOTH.into()));
    assert_eq!(
        after("no-longer-a-key-here", PLAIN),
        (PLAIN.into(), "".into())
    );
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
