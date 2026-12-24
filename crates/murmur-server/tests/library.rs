//! Model library (D40) over HTTP: auth, listing, downloads with Range,
//! traversal refused, per-key download counters, rescan without restart,
//! and the `murmur-server library list` CLI.

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use common::*;
use murmur_protocol::library::{file_path, ModelKind, ModelList, PATH_MODELS};
use murmur_server::{Config, ServerHandle};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const WEIGHTS: &[u8] = b"0123456789abcdefghij";

fn put(p: &Path, body: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn lib_cfg(d: &Path) -> Config {
    let mut c = mock_cfg("hello");
    c.state_dir = Some(d.join("state"));
    c.library.dir = Some(d.join("lib"));
    c.library.rescan_s = 1;
    c
}

fn tag_whisper(d: &Path) {
    put(
        &d.join("lib/whisper-base/model.toml"),
        b"kind = \"stt\"\ntitle = \"Whisper base\"\ncatalogue_id = \"whisper-base\"\nengine = \"whisper\"\n",
    );
    put(&d.join("lib/whisper-base/ggml-base.bin"), WEIGHTS);
}

struct Resp {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Resp {
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim())
        })
    }
}

async fn get(addr: SocketAddr, path: &str, token: Option<&str>, extra: &str) -> Resp {
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth = token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
    s.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: x\r\n{auth}{extra}Connection: close\r\n\r\n")
            .as_bytes(),
    )
    .await
    .unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).await.unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&out[..split]).into_owned();
    Resp {
        status: head[9..12].parse().unwrap(),
        head,
        body: out[split + 4..].to_vec(),
    }
}

async fn list(addr: SocketAddr) -> ModelList {
    let r = get(addr, PATH_MODELS, Some(TOKEN), "").await;
    assert_eq!(r.status, 200);
    serde_json::from_slice(&r.body).unwrap()
}

/// Wait (≤ 5 s) until the listing has `n` models.
async fn wait_models(s: &ServerHandle, n: usize) -> ModelList {
    for _ in 0..50 {
        let l = list(s.addr()).await;
        if l.models.len() == n {
            return l;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("library never reached {n} models");
}

#[tokio::test(flavor = "multi_thread")]
async fn list_and_download_need_a_key() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    let s = start(lib_cfg(d.path())).await;
    wait_models(&s, 1).await;
    let f = file_path("whisper-base", "ggml-base.bin");
    for path in [PATH_MODELS, f.as_str()] {
        assert_eq!(get(s.addr(), path, None, "").await.status, 401, "{path}");
        assert_eq!(
            get(s.addr(), path, Some("wrong-token-0123456789"), "")
                .await
                .status,
            401
        );
    }
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_tagged_models_with_hashes() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    put(&d.path().join("lib/untagged/x.bin"), b"x");
    let s = start(lib_cfg(d.path())).await;
    let l = wait_models(&s, 1).await;
    let m = &l.models[0];
    assert_eq!(m.id, "whisper-base");
    assert_eq!(m.title, "Whisper base");
    assert_eq!(m.kind, ModelKind::Stt);
    assert_eq!(m.catalogue_id.as_deref(), Some("whisper-base"));
    assert_eq!(m.engine.as_deref(), Some("whisper"));
    assert_eq!(m.files.len(), 1);
    assert_eq!(m.files[0].name, "ggml-base.bin");
    assert_eq!(m.files[0].size, WEIGHTS.len() as u64);
    let want: String = Sha256::digest(WEIGHTS)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(m.files[0].sha256, want);
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn download_full_and_ranges() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    let s = start(lib_cfg(d.path())).await;
    let sha = wait_models(&s, 1).await.models[0].files[0].sha256.clone();
    let f = file_path("whisper-base", "ggml-base.bin");
    let r = get(s.addr(), &f, Some(TOKEN), "").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body, WEIGHTS);
    assert_eq!(r.header("accept-ranges"), Some("bytes"));
    assert_eq!(r.header("etag"), Some(format!("\"{sha}\"").as_str()));

    let r = get(s.addr(), &f, Some(TOKEN), "Range: bytes=5-9\r\n").await;
    assert_eq!(r.status, 206);
    assert_eq!(r.body, &WEIGHTS[5..10]);
    assert_eq!(r.header("content-range"), Some("bytes 5-9/20"));
    assert_eq!(r.header("content-length"), Some("5"));

    // Resume from an offset to the end.
    let r = get(s.addr(), &f, Some(TOKEN), "Range: bytes=15-\r\n").await;
    assert_eq!((r.status, r.body.as_slice()), (206, &WEIGHTS[15..]));
    let r = get(s.addr(), &f, Some(TOKEN), "Range: bytes=-3\r\n").await;
    assert_eq!((r.status, r.body.as_slice()), (206, &WEIGHTS[17..]));

    let r = get(s.addr(), &f, Some(TOKEN), "Range: bytes=20-\r\n").await;
    assert_eq!(r.status, 416);
    assert_eq!(r.header("content-range"), Some("bytes */20"));

    // If-Range with another validator: the whole file.
    let r = get(
        s.addr(),
        &f,
        Some(TOKEN),
        "Range: bytes=5-9\r\nIf-Range: \"other\"\r\n",
    )
    .await;
    assert_eq!((r.status, r.body.len()), (200, WEIGHTS.len()));
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn only_indexed_files_are_served() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    put(&d.path().join("lib/whisper-base/.secret"), b"hidden");
    put(&d.path().join("outside.txt"), b"outside");
    let s = start(lib_cfg(d.path())).await;
    wait_models(&s, 1).await;
    for path in [
        "/v1/models/whisper-base/files/model.toml",
        "/v1/models/whisper-base/files/.secret",
        "/v1/models/whisper-base/files/../../outside.txt",
        "/v1/models/whisper-base/files/%2e%2e/%2e%2e/outside.txt",
        "/v1/models/whisper-base/files/..%2f..%2foutside.txt",
        "/v1/models/..%2f..%2f/files/outside.txt",
        "/v1/models/nope/files/ggml-base.bin",
        "/v1/models/whisper-base/files//etc/passwd",
    ] {
        let r = get(s.addr(), path, Some(TOKEN), "").await;
        assert_ne!(r.status, 200, "{path}");
        assert!(
            !r.body.starts_with(b"outside") && r.body != b"hidden",
            "{path}"
        );
    }
    s.kill();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_file_swapped_for_a_symlink_after_the_scan_is_not_served() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    put(&d.path().join("outside.txt"), b"outside-outside-outs");
    let mut cfg = lib_cfg(d.path());
    cfg.library.rescan_s = 3600;
    let s = start(cfg).await;
    wait_models(&s, 1).await;
    let bin = d.path().join("lib/whisper-base/ggml-base.bin");
    std::fs::remove_file(&bin).unwrap();
    std::os::unix::fs::symlink(d.path().join("outside.txt"), &bin).unwrap();
    let r = get(
        s.addr(),
        &file_path("whisper-base", "ggml-base.bin"),
        Some(TOKEN),
        "",
    )
    .await;
    assert_eq!(r.status, 404);
    s.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_count_toward_the_key() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    let s = start(lib_cfg(d.path())).await;
    wait_models(&s, 1).await;
    let f = file_path("whisper-base", "ggml-base.bin");
    get(s.addr(), &f, Some(TOKEN), "").await;
    get(s.addr(), &f, Some(TOKEN), "Range: bytes=10-\r\n").await;
    // Listing and failed requests are not downloads.
    list(s.addr()).await;
    get(s.addr(), &f, Some(TOKEN), "Range: bytes=99-\r\n").await;
    let mut u = Default::default();
    for _ in 0..50 {
        u = s.keys().unwrap().list()[0].usage.clone();
        if u.downloads == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!((u.downloads, u.download_bytes), (2, 30));
    s.kill();
    let saved = std::fs::read_to_string(d.path().join("state/key-usage.json")).unwrap();
    assert!(saved.contains("\"download_bytes\": 30"), "{saved}");
}

#[tokio::test(flavor = "multi_thread")]
async fn models_added_changed_and_removed_without_restart() {
    let d = tempfile::tempdir().unwrap();
    let s = start(lib_cfg(d.path())).await;
    assert!(list(s.addr()).await.models.is_empty());
    tag_whisper(d.path());
    wait_models(&s, 1).await;
    put(
        &d.path().join("lib/qwen/model.toml"),
        b"kind = \"llm\"\ntitle = \"Qwen\"\nengine = \"gguf\"\n",
    );
    put(&d.path().join("lib/qwen/q.gguf"), b"gguf");
    let l = wait_models(&s, 2).await;
    assert_eq!(l.models[0].id, "qwen");
    std::fs::remove_dir_all(d.path().join("lib/qwen")).unwrap();
    wait_models(&s, 1).await;
    s.kill();
}

/// Editing only a tag (same files, same model set) shows on the next
/// rescan: no restart (docs/server-advanced.md §10).
#[tokio::test(flavor = "multi_thread")]
async fn tag_edits_show_without_restart() {
    let d = tempfile::tempdir().unwrap();
    put(
        &d.path().join("lib/pk/model.toml"),
        b"kind = \"stt\"\ntitle = \"Parakeet\"\n",
    );
    put(&d.path().join("lib/pk/tokens.txt"), b"a b");
    let s = start(lib_cfg(d.path())).await;
    let l = wait_models(&s, 1).await;
    assert_eq!(l.models[0].engine, None);
    put(
        &d.path().join("lib/pk/model.toml"),
        b"kind = \"stt\"\ntitle = \"Parakeet (English)\"\nlanguage = \"en\"\nengine = \"parakeet\"\n",
    );
    for _ in 0..50 {
        let m = list(s.addr()).await.models.remove(0);
        if m.engine.is_some() {
            assert_eq!(m.title, "Parakeet (English)");
            assert_eq!(m.language.as_deref(), Some("en"));
            assert_eq!(m.engine.as_deref(), Some("parakeet"));
            s.kill();
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the edited tag never showed");
}

#[test]
fn cli_library_list_shows_served_and_skipped() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    put(&d.path().join("lib/untagged/x.bin"), b"x");
    let conf = d.path().join("config.toml");
    std::fs::write(
        &conf,
        format!(
            "[library]\ndir = {:?}\n",
            d.path().join("lib").to_str().unwrap()
        ),
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_murmur-server"))
        .args(["library", "list", "--config"])
        .arg(&conf)
        .arg("--state-dir")
        .arg(d.path().join("state"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let t = String::from_utf8(out.stdout).unwrap();
    assert!(t.contains("whisper-base") && t.contains("stt"), "{t}");
    assert!(
        t.contains("skipped untagged: untagged: no model.toml"),
        "{t}"
    );
    assert!(d.path().join("state/library-hashes.json").is_file());
}

/// Every file under `d` with its content.
fn files(d: &Path) -> std::collections::BTreeMap<std::path::PathBuf, String> {
    let mut all = std::collections::BTreeMap::new();
    for e in std::fs::read_dir(d).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            all.extend(files(&p));
        } else {
            all.insert(p.clone(), std::fs::read_to_string(&p).unwrap());
        }
    }
    all
}

/// The default state folder may be a real server's: one started in the
/// process, as every test does, lists nothing from it and writes nothing
/// there. The folder comes from the environment, which tests running in
/// parallel share, so the check runs in a child process.
#[test]
fn an_in_process_server_leaves_the_default_state_folder_alone() {
    const CHILD: &str = "MURMUR_TEST_DEFAULT_STATE";
    if std::env::var_os(CHILD).is_some() {
        return in_process_servers_on_the_default_state();
    }
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    std::fs::create_dir(d.path().join("murmur-server")).unwrap();
    std::fs::rename(d.path().join("lib"), d.path().join("murmur-server/library")).unwrap();
    let before = files(d.path());
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "an_in_process_server_leaves_the_default_state_folder_alone",
        ])
        .env(CHILD, "1")
        .env("XDG_STATE_HOME", d.path())
        .env_remove("STATE_DIRECTORY")
        .output()
        .unwrap();
    assert_eq!(files(d.path()), before, "{out:?}");
    assert!(out.status.success(), "{out:?}");
    // A renamed test would match nothing and still succeed.
    let ran = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(ran.contains("1 passed"), "{ran}");
}

#[tokio::main]
async fn in_process_servers_on_the_default_state() {
    let auth_off = Config {
        auth: murmur_server::config::AuthMode::None,
        ..mock_cfg("hello")
    };
    for c in [mock_cfg("hello"), auth_off] {
        let s = start(c).await;
        // Not the server's own first scan, which this would race with.
        let found = s.library().map(|l| l.rescan().list().models);
        assert_eq!(found.unwrap_or_default(), [], "a real server's models");
        assert_eq!(list(s.addr()).await.models, []);
        s.kill();
    }
    let mut c = mock_cfg("hello");
    c.debug.capture = true;
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let e = murmur_server::serve(c, vec![l]).await.err();
    assert!(e.is_some_and(|e| e.contains("set [debug] dir")));
}

/// However a real server gets its key, it keeps the default folder.
#[test]
fn a_real_server_finds_its_library_in_the_default_state_folder() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    let state = d.path().join("murmur-server");
    std::fs::create_dir(&state).unwrap();
    std::fs::rename(d.path().join("lib"), state.join("library")).unwrap();
    let (conf, token) = (d.path().join("config.toml"), d.path().join("token"));
    std::fs::write(&token, TOKEN).unwrap();
    let run = |text: &str, more: &[&std::ffi::OsStr]| {
        std::fs::write(&conf, text).unwrap();
        let _ = std::fs::remove_file(state.join("library-hashes.json"));
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_murmur-server"))
            .args(["library", "list", "--config"])
            .arg(&conf)
            .args(more)
            .env("XDG_STATE_HOME", d.path())
            .env_remove("STATE_DIRECTORY")
            .output()
            .unwrap();
        let shown = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(shown.contains("whisper-base"), "{text}: {out:?}");
        assert!(state.join("library-hashes.json").is_file(), "{text}");
    };
    run(&format!("token_file = {token:?}\n"), &[]);
    run("", &["--token-file".as_ref(), token.as_os_str()]);
    run("", &[]); // no key set up yet
    run("auth = \"none\"\n", &[]);
}

/// D98: `hello_ok.models` names the configured speech model by its library
/// title; no LLM is loaded, so there is no cleanup model.
#[tokio::test(flavor = "multi_thread")]
async fn health_names_the_speech_model_by_its_library_title() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    let mut c = lib_cfg(d.path());
    c.model.asr_path = d
        .path()
        .join("lib/whisper-base")
        .to_string_lossy()
        .into_owned();
    let s = start(c).await;
    let (status, body) = http_get(s.addr(), "/v1/health", Some(TOKEN)).await;
    assert_eq!(status, 200);
    let h: murmur_protocol::HelloOk = serde_json::from_str(&body).unwrap();
    let speech = h.models.speech.expect("speech model named");
    assert_eq!(
        (speech.id.as_str(), speech.title.as_str()),
        ("whisper-base", "Whisper base")
    );
    assert!(h.models.cleanup.is_none() && h.models.languages.is_empty());
}

/// D227: a download that is running stops when its key is revoked, and the
/// app can tell the file isn't whole.
#[tokio::test(flavor = "multi_thread")]
async fn revoking_the_key_stops_a_running_download() {
    let d = tempfile::tempdir().unwrap();
    tag_whisper(d.path());
    // More than the sockets hold, so the server is still sending; hashing
    // much more takes a debug build too long.
    let size = 8 << 20;
    put(
        &d.path().join("lib/whisper-base/ggml-base.bin"),
        &vec![0; size],
    );
    let s = start(lib_cfg(d.path())).await;
    wait_models(&s, 1).await;
    let keys = s.keys().unwrap();
    let (phone, secret) = keys.add("phone", false).unwrap();
    let path = file_path("whisper-base", "ggml-base.bin");
    let mut got = Vec::new();
    for key in [secret.as_str(), TOKEN] {
        let c = tokio::net::TcpSocket::new_v4().unwrap();
        c.set_recv_buffer_size(64 * 1024).unwrap();
        let mut c = c.connect(s.addr()).await.unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {key}\r\nConnection: close\r\n\r\n");
        c.write_all(req.as_bytes()).await.unwrap();
        c.read_exact(&mut [0; 1000]).await.unwrap();
        got.push(c);
    }
    keys.revoke_id(&phone.id, false).unwrap();
    after_the_check().await;
    let mut len = [0; 2];
    for (c, len) in got.iter_mut().zip(&mut len) {
        let mut rest = Vec::new();
        // Cut off: an early end or a reset.
        let _ = c.read_to_end(&mut rest).await;
        *len = rest.len();
    }
    assert!(len[0] < size - 1000, "stopped, not finished: {len:?}");
    assert!(len[1] > size - 1000, "the other key's went on: {len:?}");
    assert_eq!(get(s.addr(), &path, Some(&secret), "").await.status, 401);
    s.kill();
}
