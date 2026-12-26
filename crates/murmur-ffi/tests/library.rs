//! D41 on Android: murmur-ffi's JSON model-library API against a real
//! in-process murmur-server: list, verified download, resume from `.part`,
//! a pin that differs from the server's copy, cancel, a wrong key.
#![cfg(feature = "library")]

mod support;

use murmur_ffi::library_api::{catalogue, download, list};
use serde_json::{json, Value};
use support::library_server::{sha, weights, LibraryServer, TOKEN};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn never() -> bool {
    false
}

fn file_json(sha256: &str) -> String {
    json!({"name": "ggml-custom.bin", "size": 3_000_000, "sha256": sha256}).to_string()
}

#[test]
fn lists_the_library() {
    let s = LibraryServer::start();
    let r = parse(&list(&s.server_json(TOKEN)));
    assert_eq!(r["ok"], true, "{r}");
    let m = &r["models"][0];
    assert_eq!(m["id"], "my-whisper");
    assert_eq!(m["kind"], "stt");
    assert_eq!(m["engine"], "whisper");
    assert_eq!(m["files"][0]["name"], "ggml-custom.bin");
    assert_eq!(m["files"][0]["size"], 3_000_000);
    assert_eq!(m["files"][0]["sha256"], sha(&weights()));
    assert!(!r.to_string().contains(TOKEN));
}

#[test]
fn downloads_verifies_and_resumes() {
    let s = LibraryServer::start();
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("models/ggml-custom.bin");
    let part = d.path().join("models/ggml-custom.bin.part");
    let (dest_s, part_s) = (dest.to_str().unwrap(), part.to_str().unwrap());
    let w = weights();
    // What an interrupted download left behind.
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, &w[..1_000_000]).unwrap();
    let mut seen = Vec::new();
    let r = parse(&download(
        Some(&s.server_json(TOKEN)),
        "my-whisper",
        &file_json(&sha(&w)),
        dest_s,
        part_s,
        &mut |n| seen.push(n),
        &never,
    ));
    assert_eq!(r, json!({"ok": true}));
    assert_eq!(std::fs::read(&dest).unwrap(), w);
    assert!(!part.exists());
    assert_eq!(seen.first(), Some(&1_000_000), "resumed at the prefix");
    assert_eq!(seen.last(), Some(&3_000_000));
}

#[test]
fn a_pin_the_server_copy_does_not_match_is_refused() {
    let s = LibraryServer::start();
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("x.bin");
    let part = d.path().join("x.bin.part");
    let r = parse(&download(
        Some(&s.server_json(TOKEN)),
        "my-whisper",
        &file_json(&"0".repeat(64)),
        dest.to_str().unwrap(),
        part.to_str().unwrap(),
        &mut |_| {},
        &never,
    ));
    assert_eq!(r["error"], "mismatch", "{r}");
    assert!(!dest.exists() && !part.exists());
}

#[test]
fn cancel_keeps_nothing_and_a_wrong_key_is_auth() {
    let s = LibraryServer::start();
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("x.bin");
    let part = d.path().join("x.bin.part");
    let p2 = part.clone();
    let r = parse(&download(
        Some(&s.server_json(TOKEN)),
        "my-whisper",
        &file_json(&sha(&weights())),
        dest.to_str().unwrap(),
        part.to_str().unwrap(),
        &mut |_| {},
        &move || std::fs::metadata(&p2).is_ok_and(|m| m.len() > 0),
    ));
    assert_eq!(r["error"], "cancelled", "{r}");
    assert!(!dest.exists() && !part.exists());
    let r = parse(&list(&s.server_json("wrong-token-0123456789")));
    assert_eq!(r["error"], "auth", "{r}");
}

#[test]
fn a_server_that_is_gone_is_a_network_error() {
    let port = {
        let s = LibraryServer::start();
        s.port()
    };
    let r = parse(&list(
        &json!({"host": "127.0.0.1", "port": port, "tls": false, "token": TOKEN, "connect_timeout_ms": 1000}).to_string(),
    ));
    assert_eq!(r["error"], "network", "{r}");
}

/// D238, from the internet (32 MB): the smallest model of the phone's list, by the
/// calls the phone makes, stopped once on the way. Run by hand: `-- --ignored`.
#[test]
#[ignore = "downloads 32 MB from Hugging Face"]
fn the_smallest_model_of_the_list_downloads_for_real() {
    let l = parse(&catalogue());
    let size = |m: &Value| -> u64 {
        let files = m["files"].as_array().unwrap();
        files.iter().map(|f| f["size"].as_u64().unwrap()).sum()
    };
    let m = l["models"].as_array().unwrap().iter();
    let m = m.min_by_key(|m| size(m)).unwrap();
    let (id, f) = (m["id"].as_str().unwrap(), &m["files"][0]);
    let d = tempfile::tempdir().unwrap();
    let (dest, part) = (d.path().join("m.bin"), d.path().join("m.bin.part"));
    let seen = std::cell::Cell::new(0);
    let get = |stop_at: u64| {
        parse(&download(
            None,
            id,
            &f.to_string(),
            dest.to_str().unwrap(),
            part.to_str().unwrap(),
            &mut |n| seen.set(n),
            &|| seen.get() >= stop_at,
        ))
    };
    assert_eq!(get(8_000_000)["error"], "cancelled");
    let kept = std::fs::metadata(&part).unwrap().len();
    assert!(kept >= 8_000_000 && !dest.exists(), "{kept}");
    assert_eq!(get(u64::MAX), json!({"ok": true}));
    let b = std::fs::read(&dest).unwrap();
    assert_eq!(
        (b.len() as u64, sha(&b)),
        (size(m), f["sha256"].as_str().unwrap().into())
    );
    println!(
        "{id}: {} bytes, stopped at {kept}, SHA-256 {}",
        b.len(),
        sha(&b)
    );
}
