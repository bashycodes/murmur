//! D233: what the Android app is offered, downloads and hands to Android,
//! against a real in-process murmur-server. Every release here is signed with
//! a THROWAWAY TEST KEY made for one test; no build knows any of them.
#![cfg(feature = "library")]

mod support;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use murmur_ffi::updates_api::{check, copy, download};
use murmur_protocol::updates::{ANDROID_ARM64, UPDATE_FILE, WINDOWS_X64};
use murmur_remote::updates::{UpdateKey, CHANGED};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};
use support::library_server::{sha, weights, LibraryServer, TOKEN};

const NOW: &str = "2.0.0";
const APK: &str = "murmur-android-9.1.0-debug.apk";

struct World {
    dir: tempfile::TempDir,
    signer: Ed25519KeyPair,
    key: UpdateKey,
    server: LibraryServer,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let release = dir.path().join("release");
    std::fs::create_dir(&release).unwrap();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let signer = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    // RFC 8410: what comes before an Ed25519 key in a PUBLIC KEY file.
    let mut der = vec![48, 42, 48, 5, 6, 3, 43, 101, 112, 3, 33, 0];
    der.extend(signer.public_key().as_ref());
    let pem = STANDARD.encode(der);
    let pem = format!("-----BEGIN PUBLIC KEY-----\n{pem}\n-----END PUBLIC KEY-----\n");
    World {
        key: UpdateKey::from_pem(&pem).unwrap(),
        signer,
        server: LibraryServer::with_updates(Some(&release)),
        dir,
    }
}

impl World {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Offer `version` with [`weights`] as the file for `platform`.
    fn release(&self, version: &str, platform: &str) {
        let apk = weights();
        std::fs::write(self.path("release").join(APK), &apk).unwrap();
        std::fs::write(self.path("release/setup.exe"), b"setup").unwrap();
        let manifest = json!({
            "version": version,
            "notes": "### Added\n\n- Windows: a tray icon.\n- Android: a tile.\n- Both: more.",
            "files": [
                {"platform": WINDOWS_X64, "name": "setup.exe", "size": 5, "sha256": sha(b"setup")},
                {"platform": platform, "name": APK, "size": apk.len(), "sha256": sha(&apk)},
            ],
        })
        .to_string();
        let signature = STANDARD.encode(self.signer.sign(manifest.as_bytes()));
        self.put(&json!({"manifest": manifest, "signature": signature}));
    }

    fn put(&self, u: &Value) {
        std::fs::write(self.path("release").join(UPDATE_FILE), u.to_string()).unwrap();
    }

    fn look(&self, fetch: bool) -> Value {
        self.look_at(&self.server.server_json(TOKEN), fetch, Some(&self.key))
    }

    fn look_at(&self, server: &str, fetch: bool, key: Option<&UpdateKey>) -> Value {
        let cache = self.path("app/update.json");
        parse(&check(server, &cache, NOW, fetch, key))
    }

    fn get(&self, file: &Value, cancel: &dyn Fn() -> bool) -> (Value, Vec<u64>) {
        let mut seen = Vec::new();
        let r = download(
            &self.server.server_json(TOKEN),
            &file.to_string(),
            &self.path("app/new.apk"),
            &self.path("app/new.part"),
            &mut |n| seen.push(n),
            cancel,
        );
        (parse(&r), seen)
    }
}

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn apk_file() -> Value {
    json!({"name": APK, "size": weights().len(), "sha256": sha(&weights())})
}

#[test]
fn a_newer_release_is_offered_downloaded_and_handed_over() {
    let w = world();
    w.release("9.1.0", ANDROID_ARM64);
    let r = w.look(true);
    assert_eq!(r["ok"], true, "{r}");
    let u = &r["update"];
    assert_eq!(u["version"], "9.1.0");
    assert_eq!(u["notes"], json!(["a tile.", "Both: more."]));
    assert_eq!(u["file"], apk_file());

    // What an interrupted download left behind is gone on with.
    std::fs::write(w.path("app/new.part"), &weights()[..1_000_000]).unwrap();
    let (got, seen) = w.get(&u["file"], &|| false);
    assert_eq!(got, json!({"ok": true}));
    assert_eq!(seen.first(), Some(&1_000_000));
    assert_eq!(seen.last(), Some(&3_000_000));
    let mut out = Vec::new();
    let handed = copy(&u["file"].to_string(), &w.path("app/new.apk"), &mut out);
    assert_eq!(parse(&handed), json!({"ok": true}));
    assert_eq!(out, weights());
}

#[test]
fn the_same_an_older_or_another_platforms_release_is_not_offered() {
    let w = world();
    for (version, platform) in [
        (NOW, ANDROID_ARM64),
        ("1.9.9", ANDROID_ARM64),
        ("9.1.0", "android-arm64-remote"),
        ("9.1.0", "android-x64"),
        ("9.1.0", "Android-arm64"),
    ] {
        w.release(version, platform);
        assert_eq!(w.look(true), json!({"ok": true}), "{version} {platform}");
    }
}

#[test]
fn a_bad_signature_is_refused_and_forgotten() {
    let w = world();
    w.release("9.1.0", ANDROID_ARM64);
    let path = w.path("release").join(UPDATE_FILE);
    let mut u = parse(&std::fs::read_to_string(path).unwrap());
    u["manifest"] = u["manifest"]
        .as_str()
        .unwrap()
        .replace("\"9.1.0\"", "\"9.2.0\"") // the version, not the file's name
        .into();
    w.put(&u);
    let r = w.look(true);
    assert!(r["refused"].as_str().unwrap().contains("signature"), "{r}");
    assert!(r.get("update").is_none(), "{r}");
    assert_eq!(w.look(false), json!({"ok": true}));

    // Somebody else's key, and a kept answer that was changed on the phone.
    w.release("9.1.0", ANDROID_ARM64);
    let server = w.server.server_json(TOKEN);
    let other = world().key;
    let r = w.look_at(&server, true, Some(&other));
    assert!(r["refused"].is_string() && r.get("update").is_none(), "{r}");
    assert_eq!(w.look(true)["update"]["version"], "9.1.0");
    let kept = std::fs::read_to_string(w.path("app/update.json")).unwrap();
    std::fs::write(w.path("app/update.json"), kept.replace("9.1.0", "9.3.0")).unwrap();
    let r = w.look(false);
    assert!(r["refused"].is_string() && r.get("update").is_none(), "{r}");
}

#[test]
fn another_file_than_the_signed_one_never_gets_through() {
    let w = world();
    w.release("9.1.0", ANDROID_ARM64);
    let file = w.look(true)["update"]["file"].clone();
    // The same size on the server, other bytes: nothing is kept.
    std::fs::write(w.path("release").join(APK), vec![0; weights().len()]).unwrap();
    let (r, _) = w.get(&file, &|| false);
    assert_eq!(
        (&r["error"], &r["message"]),
        (&"mismatch".into(), &CHANGED.into())
    );
    assert!(!w.path("app/new.apk").exists() && !w.path("app/new.part").exists());

    // The file on the phone changed after the download.
    let apk = w.path("app/new.apk");
    let mut longer = weights();
    longer.push(0);
    let mut other = weights();
    other[2_999_999] ^= 1;
    for bytes in [&longer[..], &other, &weights()[..2_999_999], b""] {
        std::fs::write(&apk, bytes).unwrap();
        let mut out = Vec::new();
        let r = parse(&copy(&file.to_string(), &apk, &mut out));
        assert_eq!(r["error"], "mismatch", "{} bytes", bytes.len());
    }
    std::fs::remove_file(&apk).unwrap();
    let r = parse(&copy(&file.to_string(), &apk, &mut Vec::new()));
    assert_eq!(r["error"], "io", "{r}");
    // The system's words are for the log only.
    assert!(r["detail"].as_str().unwrap().contains("os error"), "{r}");
    assert!(!r["message"].as_str().unwrap().contains("os error"), "{r}");
}

#[test]
fn a_server_that_sends_another_size_is_refused() {
    let w = world();
    for (size, error) in [(3_000_001, "mismatch"), (2_999_999, "network")] {
        let mut body = weights();
        body.push(0);
        let head = format!("200 OK\r\ncontent-length: {size}");
        let server = answering(&head, &body[..size]);
        let r = parse(&download(
            &server,
            &apk_file().to_string(),
            &w.path("app/new.apk"),
            &w.path("app/new.part"),
            &mut |_| {},
            &|| false,
        ));
        assert_eq!(r["error"], error, "{size}: {r}");
        assert!(!w.path("app/new.apk").exists());
    }
}

/// A server that answers one request.
fn answering(head: &str, body: &[u8]) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let answer = [format!("HTTP/1.1 {head}\r\n\r\n").as_bytes(), body].concat();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let _ = s.read(&mut [0; 4096]);
        let _ = s.write_all(&answer);
    });
    json!({"host": "127.0.0.1", "port": port, "tls": false, "token": TOKEN}).to_string()
}

#[test]
fn a_cancelled_download_goes_on_later() {
    let w = world();
    w.release("9.1.0", ANDROID_ARM64);
    let part = w.path("app/new.part");
    let got = || std::fs::metadata(&part).map_or(0, |m| m.len());
    let (r, _) = w.get(&apk_file(), &|| got() > 0);
    assert_eq!(r["error"], "cancelled", "{r}");
    let kept = got();
    assert!(kept > 0 && !w.path("app/new.apk").exists());
    let (r, seen) = w.get(&apk_file(), &|| false);
    assert_eq!((r, seen[0]), (json!({"ok": true}), kept));
}

#[test]
fn a_server_away_too_old_or_refusing_the_key_changes_no_offer() {
    let w = world();
    let old = LibraryServer::start();
    // Never offered anything: quiet.
    assert_eq!(
        w.look_at(&old.server_json(TOKEN), true, Some(&w.key)),
        json!({"ok": true})
    );
    w.release("9.1.0", ANDROID_ARM64);
    assert_eq!(w.look(true)["update"]["version"], "9.1.0");
    let gone = {
        let s = LibraryServer::start();
        s.server_json(TOKEN)
    };
    let wrong = w.server.server_json("wrong-token-0123456789");
    for (server, error) in [(&gone, "network"), (&wrong, "auth")] {
        let r = w.look_at(server, true, Some(&w.key));
        assert_eq!(
            (&r["ok"], &r["error"]),
            (&false.into(), &error.into()),
            "{r}"
        );
        assert_eq!(r["update"]["version"], "9.1.0", "{r}");
        assert!(!r.to_string().contains("token-0123456789"), "{r}");
    }
    // A proxy's error, or its page, says nothing about updates.
    for head in ["500 X", "502 Bad Gateway", "200 OK"] {
        let head = format!("{head}\r\ncontent-length: 6");
        let r = w.look_at(&answering(&head, b"<html>"), true, Some(&w.key));
        assert_eq!(r["error"], "protocol", "{r}");
        assert_eq!(r["update"]["version"], "9.1.0", "{r}");
    }
    // Without asking, and once the server has none any more.
    assert_eq!(w.look(false)["update"]["version"], "9.1.0");
    assert_eq!(
        w.look_at(&old.server_json(TOKEN), true, Some(&w.key)),
        json!({"ok": true})
    );
    assert_eq!(w.look(false), json!({"ok": true}));
}

#[test]
fn a_build_without_a_key_asks_nobody() {
    let w = world();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.set_nonblocking(true).unwrap();
    let port = l.local_addr().unwrap().port();
    let server = json!({"host": "127.0.0.1", "port": port, "tls": false, "token": TOKEN});
    let r = w.look_at(&server.to_string(), true, None);
    assert_eq!(r, json!({"ok": true}));
    assert!(l.accept().is_err(), "it connected");
    assert!(!Path::new(&w.path("app/update.json")).exists());
}
