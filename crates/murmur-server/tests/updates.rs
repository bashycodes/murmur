//! `GET /v1/updates` (D232) against a real in-process murmur-server: a
//! release folder is served with the model library's auth and Range, one
//! without a valid manifest is skipped with one log line, and no name gets
//! out of the folder. The signature is the apps' to check
//! (`murmur-remote/tests/updates.rs`).

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Mutex;

use common::*;
use murmur_protocol::updates::{update_file_path, SignedUpdate, PATH_UPDATES, WINDOWS_X64};
use murmur_server::Config;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SETUP: &[u8] = b"0123456789abcdefghij";
const NAME: &str = "Murmur_9.1.0_x64-setup.exe";

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn update_json(name: &str, size: usize) -> String {
    let manifest = json!({"version": "9.1.0", "notes": "- New.", "files": [
        {"platform": WINDOWS_X64, "name": name, "size": size, "sha256": sha(SETUP)}]});
    json!({"manifest": manifest.to_string(), "signature": "bm90IGNoZWNrZWQ="}).to_string()
}

fn release(d: &Path) {
    std::fs::create_dir_all(d).unwrap();
    std::fs::write(d.join(NAME), SETUP).unwrap();
    std::fs::write(d.join("update.json"), update_json(NAME, SETUP.len())).unwrap();
}

fn cfg(d: &Path) -> Config {
    Config {
        updates: Some(d.to_path_buf()),
        ..mock_cfg("hello")
    }
}

async fn get(addr: SocketAddr, path: &str, token: &str, extra: &str) -> (u16, String, Vec<u8>) {
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = format!(
        "GET {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\n{extra}Connection: close\r\n\r\n"
    );
    s.write_all(head.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).await.unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&out[..split]).to_lowercase();
    (
        head[9..12].parse().unwrap(),
        head,
        out[split + 4..].to_vec(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_folder_is_served_with_auth_and_range() {
    let d = tempfile::tempdir().unwrap();
    release(d.path());
    // Next to it, but not in the manifest.
    std::fs::write(d.path().join("notes.txt"), "private").unwrap();
    let s = start(cfg(d.path())).await;
    let (id, user) = {
        let (info, secret) = s.keys().unwrap().add("phone", false).unwrap();
        (info.id, secret)
    };
    let file = update_file_path(NAME);

    let (status, _, body) = get(s.addr(), PATH_UPDATES, &user, "").await;
    assert_eq!(status, 200);
    let u: SignedUpdate = serde_json::from_slice(&body).unwrap();
    assert_eq!(u.form().unwrap().files[0].file.name, NAME);
    let (status, head, body) = get(s.addr(), &file, &user, "").await;
    assert_eq!((status, body.as_slice()), (200, SETUP));
    assert!(
        head.contains(&format!("etag: \"{}\"", sha(SETUP))),
        "{head}"
    );
    let (status, head, body) = get(s.addr(), &file, &user, "Range: bytes=15-\r\n").await;
    assert_eq!((status, body.as_slice()), (206, &SETUP[15..]));
    assert!(head.contains("content-range: bytes 15-19/20"), "{head}");

    // Only the manifest's names, whatever the request looks like.
    for name in [
        "notes.txt",
        "update.json",
        "..",
        "../update.json",
        "%2e%2e%2fupdate.json",
        "..%5Cupdate.json",
        "%2Fetc%2Fpasswd",
        "C:%5CWindows%5Cwin.ini",
        "",
    ] {
        let (status, _, _) = get(s.addr(), &update_file_path(name), &user, "").await;
        assert_eq!(status, 404, "{name}");
    }

    // A wrong key and a revoked one get nothing.
    s.keys().unwrap().revoke(&id, false).unwrap();
    for key in ["wrong-token-0123456789abcdef", &user] {
        for path in [PATH_UPDATES, file.as_str()] {
            let (status, _, body) = get(s.addr(), path, key, "").await;
            assert_eq!(status, 401, "{path}");
            assert_eq!(body, b"unauthorized");
        }
    }
    s.kill();
}

/// What the servers of this file log.
static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Log;

impl std::io::Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        LOG.lock().unwrap().extend(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_without_a_valid_manifest_is_skipped_with_one_log_line() {
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(|| Log)
        .init();
    let d = tempfile::tempdir().unwrap();
    let up = |name: &str| d.path().join(name);
    std::fs::create_dir(up("empty")).unwrap();
    for name in ["not-json", "bad-name", "no-file", "half-copied"] {
        release(&up(name));
    }
    std::fs::write(up("not-json/update.json"), "{").unwrap();
    std::fs::write(up("outside.exe"), SETUP).unwrap();
    let out = update_json("../outside.exe", SETUP.len());
    std::fs::write(up("bad-name/update.json"), out).unwrap();
    std::fs::remove_file(up("no-file").join(NAME)).unwrap();
    std::fs::write(up("half-copied").join(NAME), &SETUP[..7]).unwrap();
    for (name, says) in [
        ("empty", "no file at"),
        ("not-json", "EOF"),
        ("bad-name", "is not allowed"),
        ("no-file", NAME),
        ("half-copied", "not the size in the manifest"),
    ] {
        let s = start(cfg(&up(name))).await;
        for path in [PATH_UPDATES, &update_file_path(NAME)] {
            for _ in 0..2 {
                assert_eq!(get(s.addr(), path, TOKEN, "").await.0, 404, "{name}");
            }
        }
        s.kill();
        let log = String::from_utf8(LOG.lock().unwrap().clone()).unwrap();
        let dir = up(name).display().to_string();
        let lines: Vec<&str> = log.lines().filter(|l| l.contains(&dir)).collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains(says), "{lines:?}");
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_link_out_of_the_folder_is_not_followed() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("updates");
    release(&dir);
    std::fs::rename(dir.join(NAME), d.path().join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(d.path().join("elsewhere"), dir.join(NAME)).unwrap();
    let s = start(cfg(&dir)).await;
    assert_eq!(get(s.addr(), PATH_UPDATES, TOKEN, "").await.0, 404);
    s.kill();
}

/// The next release copied over this one: the old one stays on offer until
/// the new files are whole, and no restart is needed.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_release_replaces_the_old_one_once_it_is_whole() {
    let d = tempfile::tempdir().unwrap();
    release(d.path());
    let s = start(cfg(d.path())).await;
    let version = |body: &[u8]| {
        let u: SignedUpdate = serde_json::from_slice(body).unwrap();
        u.form().unwrap().version
    };
    let (_, _, body) = get(s.addr(), PATH_UPDATES, TOKEN, "").await;
    assert_eq!(version(&body), "9.1.0");
    let next = update_json("Murmur_9.2.0_x64-setup.exe", SETUP.len()).replace("9.1.0", "9.2.0");
    std::fs::write(d.path().join("update.json"), next).unwrap();
    let (_, _, body) = get(s.addr(), PATH_UPDATES, TOKEN, "").await;
    assert_eq!(version(&body), "9.1.0");
    std::fs::write(d.path().join("Murmur_9.2.0_x64-setup.exe"), SETUP).unwrap();
    let (_, _, body) = get(s.addr(), PATH_UPDATES, TOKEN, "").await;
    assert_eq!(version(&body), "9.2.0");
    s.kill();
}

#[test]
fn check_config_reports_the_folder() {
    let d = tempfile::tempdir().unwrap();
    let up = d.path().join("updates");
    let conf = d.path().join("config.toml");
    let quoted = format!("{:?}", up.to_str().unwrap());
    std::fs::write(&conf, format!("auth = \"none\"\nupdates = {quoted}\n")).unwrap();
    let shown = || {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_murmur-server"))
            .args(["check-config", "--config"])
            .arg(&conf)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(shown().contains("updates: no update.json\n"));
    release(&up);
    assert!(shown().contains("updates: ok, 9.1.0 for windows-x64 (signature not checked)\n"));
    std::fs::remove_file(up.join(NAME)).unwrap();
    assert!(shown().contains(&format!("updates: error: {NAME}")));
}
