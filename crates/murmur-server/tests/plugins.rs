//! `GET /v1/plugins` (D224) against a real in-process murmur-server: any
//! key reads the plugins file with an ETag, a broken edit keeps the last
//! good one, and nothing from a refused file comes back.

mod common;

use common::*;
use murmur_protocol::admin::code;
use murmur_protocol::plugins::{items, read};
use murmur_server::Config;
use serde_json::{json, Value};

fn file(name: &str) -> Value {
    json!({"format": "murmur-plugins", "version": 1, "voice_actions": {"v": 1, "items": [
        {"id": "va_1", "name": name, "enabled": true, "trigger": {"kind": "hold", "chord": ""},
         "entry": ["s"], "steps": [{"id": "s", "kind": "webhook",
         "url": "https://hooks.example.com/in", "next": []}]}]}})
}

async fn get(s: &murmur_server::ServerHandle, token: Option<&str>, tag: Option<&str>) -> Tagged {
    get_tagged(s.addr(), "/v1/plugins", token, tag).await
}

#[tokio::test(flavor = "multi_thread")]
async fn served_with_an_etag_and_a_broken_edit_changes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("plugins.json");
    let s = start(Config {
        plugins: Some(p.clone()),
        ..mock_cfg("hello")
    })
    .await;
    let user = s.keys().unwrap().add("phone", false).unwrap().1;
    let (status, _, body) = get(&s, Some(&user), None).await;
    assert_eq!((status, err(&body).as_str()), (404, code::NOT_FOUND));

    std::fs::write(&p, file("Add a task").to_string()).unwrap();
    let (status, tag, body) = get(&s, Some(&user), None).await;
    assert_eq!(status, 200, "{body}");
    let doc: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(read(&doc).unwrap().items[0].name, "Add a task");
    let tag = tag.expect("etag");
    assert_eq!(get(&s, Some(&user), Some(&tag)).await.0, 304);

    // Consent and a key: the last good version, unchanged.
    let mut consent = file("Other");
    consent["voice_actions"]["items"][0]["cloud_consent"] = true.into();
    let mut key = file("Other");
    key["voice_actions"]["items"][0]["steps"][0]["body"] = "sk-LEAKCHECK-value-0123".into();
    for bad in [consent, key] {
        std::fs::write(&p, bad.to_string()).unwrap();
        assert_eq!(get(&s, Some(&user), Some(&tag)).await.0, 304);
    }
    // Fixed: the old tag is stale, no restart.
    std::fs::write(&p, file("Other").to_string()).unwrap();
    let (status, new, body) = get(&s, Some(&user), Some(&tag)).await;
    assert_eq!((status, new != Some(tag)), (200, true));
    assert_eq!(
        items(&serde_json::from_str(&body).unwrap())[0]["name"],
        "Other"
    );

    for t in [None, Some("wrong-token-0123456789abcdef")] {
        let (status, tag, body) = get(&s, t, None).await;
        assert_eq!((status, tag), (401, None));
        assert_eq!(err(&body), code::UNAUTHORIZED);
    }
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn not_configured_is_404_and_never_good_is_500() {
    let s = start(mock_cfg("hello")).await;
    let (status, _, body) = get(&s, Some(TOKEN), None).await;
    assert_eq!((status, err(&body).as_str()), (404, code::NOT_FOUND));
    s.kill();

    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("plugins.json");
    std::fs::write(&p, file("sk-LEAKCHECK-value-0123").to_string()).unwrap();
    let s = start(Config {
        plugins: Some(p),
        ..mock_cfg("hello")
    })
    .await;
    let (status, _, body) = get(&s, Some(TOKEN), None).await;
    assert_eq!((status, err(&body).as_str()), (500, code::SERVER_ERROR));
    assert!(!body.contains("LEAKCHECK"), "{body}");
    s.kill();
}

/// `check-config` never fails on the plugins file, and never prints from it.
#[test]
fn check_config_reports_the_file() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("plugins.json");
    let conf = d.path().join("config.toml");
    let quoted = format!("{:?}", p.to_str().unwrap());
    std::fs::write(&conf, format!("auth = \"none\"\nplugins = {quoted}\n")).unwrap();
    let shown = || {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_murmur-server"))
            .args(["check-config", "--config"])
            .arg(&conf)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(shown().contains("plugins.json: no such file\n"));
    std::fs::write(&p, file("Add a task").to_string()).unwrap();
    assert!(shown().contains("plugins.json: ok, 1 plugins\n"));
    std::fs::write(&p, file("sk-LEAKCHECK-value-0123").to_string()).unwrap();
    let s = shown();
    assert!(
        s.contains(": error: plugin 1 holds what looks like an AI key"),
        "{s}"
    );
    assert!(!s.contains("LEAKCHECK"), "{s}");
}
