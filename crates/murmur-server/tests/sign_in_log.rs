//! One lockout leaves one warning, which says how much is locked (D220). A
//! test binary of its own: it reads everything the process logs.

mod common;

use common::*;
use murmur_cloud::testing::{MockServer, Reply};
use murmur_server::ServerHandle;

async fn refused_sign_in(s: &ServerHandle) {
    let body =
        serde_json::json!({"ai_key": "sk-LEAKCHECK-bad", "device_id": "synthetic-device-id-0001"});
    let json = "Content-Type: application/json\r\n";
    let (status, _, text) = http_post(s.addr(), "/v1/sign-in", json, &body.to_string()).await;
    assert_eq!(status, 401, "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_lockout_is_one_warning() {
    let d = tempfile::tempdir().unwrap();
    let log = d.path().join("log");
    let file = std::fs::File::create(&log).unwrap();
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .init();
    let warnings = || -> Vec<String> {
        let all = std::fs::read_to_string(&log).unwrap();
        let locked = all.lines().filter(|l| l.contains("locked out"));
        locked.map(String::from).collect()
    };
    let ai = MockServer::fixed(Reply::raw(401, ""));
    let mut c = mock_cfg("x");
    c.ai_url = Some(ai.url(""));
    c.ai_sign_in = Some(true);
    c.auth_throttle.max_failures = 2;
    c.auth_throttle.exempt_loopback = false;

    let s = start(c.clone()).await;
    refused_sign_in(&s).await;
    refused_sign_in(&s).await;
    let w = warnings();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("auth: too many failed attempts"), "{w:?}");
    s.kill();

    // A good Murmur key in between wipes the count for every route.
    let s = start(c).await;
    refused_sign_in(&s).await;
    assert_eq!(http_get(s.addr(), "/v1/whoami", Some(TOKEN)).await.0, 200);
    refused_sign_in(&s).await;
    let w = warnings();
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[1].contains("locked out of sign-in only"), "{w:?}");
    s.kill();
}
