//! `GET /v1/org-setup` against a real in-process murmur-server: any key
//! reads it with an ETag, unchanged is a 304, strangers get 401, no file is
//! a 404, and edits are served without a restart.

mod common;

use common::*;
use murmur_protocol::admin::{code, AdminError};
use murmur_server::Config;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// (status, etag, body)
async fn get(
    s: &murmur_server::ServerHandle,
    token: Option<&str>,
    if_none_match: Option<&str>,
) -> (u16, Option<String>, String) {
    let mut c = tokio::net::TcpStream::connect(s.addr()).await.unwrap();
    let auth = token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
    let inm = if_none_match.map_or(String::new(), |t| format!("If-None-Match: {t}\r\n"));
    let req =
        format!("GET /v1/org-setup HTTP/1.1\r\nHost: x\r\n{auth}{inm}Connection: close\r\n\r\n");
    c.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    c.read_to_string(&mut out).await.unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    let etag = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case("etag").then(|| v.trim().to_string())
    });
    (out[9..12].parse().unwrap(), etag, body.to_string())
}

fn err(body: &str) -> String {
    serde_json::from_str::<AdminError>(body).unwrap().code
}

#[tokio::test(flavor = "multi_thread")]
async fn served_with_an_etag_and_edits_need_no_restart() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("org-setup.toml");
    let s = start(Config {
        org_setup: Some(p.clone()),
        ..mock_cfg("hello")
    })
    .await;
    let user = s.keys().unwrap().add("phone", false).unwrap().1;
    let (status, _, body) = get(&s, Some(&user), None).await;
    assert_eq!((status, err(&body).as_str()), (404, code::NOT_FOUND));

    std::fs::write(
        &p,
        "name = \"Example Org\"\n[engines]\ncleanup = \"own_ai\"\n",
    )
    .unwrap();
    let (status, tag, body) = get(&s, Some(&user), None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"name": "Example Org", "engines": {"cleanup": "own_ai"}})
    );
    let tag = tag.expect("etag");
    let (status, again, body) = get(&s, Some(&user), Some(&tag)).await;
    assert_eq!(
        (status, again.as_ref(), body.as_str()),
        (304, Some(&tag), "")
    );

    // A broken edit: the last good version, unchanged.
    std::fs::write(&p, "name = \"Other Org\"\ntoken = \"x\"\n").unwrap();
    assert_eq!(get(&s, Some(&user), Some(&tag)).await.0, 304);
    // Fixed: the old tag is stale.
    std::fs::write(&p, "name = \"Other Org\"\n").unwrap();
    let (status, new, body) = get(&s, Some(&user), Some(&tag)).await;
    assert_eq!((status, new != Some(tag)), (200, true));
    assert_eq!(body, r#"{"name":"Other Org"}"#);

    // Strangers learn nothing, file or not.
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

    // Broken from the start: dictation runs, the setup says it is broken.
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("org-setup.toml");
    std::fs::write(&p, "ai = \"LEAKCHECK-value\"\n").unwrap();
    let s = start(Config {
        org_setup: Some(p),
        ..mock_cfg("hello")
    })
    .await;
    let (status, _, body) = get(&s, Some(TOKEN), None).await;
    assert_eq!((status, err(&body).as_str()), (500, code::SERVER_ERROR));
    assert!(!body.contains("LEAKCHECK"), "{body}");
    s.kill();
}

/// `check-config` never fails on the setup file, and never prints from it.
#[test]
fn check_config_reports_the_file() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("org-setup.toml");
    let conf = d.path().join("config.toml");
    let quoted = |p: &std::path::Path| format!("{:?}", p.to_str().unwrap());
    std::fs::write(
        &conf,
        format!(
            "auth = \"none\"\norg_setup = {}\n[library]\ndir = {}\n",
            quoted(&file),
            quoted(d.path())
        ),
    )
    .unwrap();
    for (text, says) in [
        ("name = 'Example Org'\n", ": ok\n"),
        (
            "name = 'Example Org'\n[ai]\ntimeout_ms = 'LEAKCHECK-value'\n",
            ": error: line 3: `ai.timeout_ms` must be a number, 800-30000\n",
        ),
        (
            "[speech_model_source]\nlibrary = 'LEAKCHECK-value'\n",
            ": ok, warning: `speech_model_source.library` is not a speech model",
        ),
        ("# only a comment\n", ": error: the file sets nothing\n"),
    ] {
        std::fs::write(&file, text).unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_murmur-server"))
            .args(["check-config", "--config"])
            .arg(&conf)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let shown = String::from_utf8(out.stdout).unwrap();
        assert!(shown.contains(says), "{shown}");
        assert!(!shown.contains("LEAKCHECK"), "{shown}");
    }
}
