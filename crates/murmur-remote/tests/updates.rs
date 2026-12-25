//! App updates (D232) end to end against a real in-process murmur-server: the
//! release workflow's own signing step (`tools/update-manifest.py`, with an
//! openssl key made for one run of a test and thrown away), the folder on the
//! server, and the app's check and download.
#![cfg(unix)] // CI signs on Linux

use std::path::{Path, PathBuf};
use std::process::Command;

use murmur_core::config::{AsrBackend, ModelConfig};
use murmur_protocol::library::LibraryFile;
use murmur_protocol::updates::{SignedUpdate, ANDROID_ARM64, WINDOWS_X64};
use murmur_remote::library::{ErrorKind, LibraryClient};
use murmur_remote::updates::{newer, verify, UpdateKey};
use murmur_router::ServerConfig;
use murmur_server::Config;

const TOKEN: &str = "test-token-0123456789abcdef";
const SETUP: &str = "Murmur_9.1.0_x64-setup_hybrid.exe";
const APK: &str = "murmur-android-9.1.0-debug.apk";

/// A release folder, signed by the script with a THROWAWAY TEST KEY.
struct Release {
    dir: tempfile::TempDir,
    key: UpdateKey,
}

fn openssl(args: &[&str]) {
    let o = Command::new("openssl").args(args).output().unwrap();
    assert!(o.status.success(), "{o:?}");
}

fn make_key(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let (key, public) = (dir.join(name), dir.join(format!("{name}.pub")));
    let (k, p) = (key.to_str().unwrap(), public.to_str().unwrap());
    openssl(&["genpkey", "-algorithm", "ed25519", "-out", k]);
    openssl(&["pkey", "-in", k, "-pubout", "-out", p]);
    (key, public)
}

/// The script, as the workflow runs it (with the APK when it is there); its
/// exit status and output.
fn sign(dir: &Path, key: &str, public: &Path) -> (bool, String) {
    let log =
        "# Changelog\n\n## [Unreleased]\n\n- Not yet.\n\n## [9.1.0] - 2030-01-02\n\n### Added\n\n\
               - Windows: a “new” button.\n- Android: a tile.\n\n## [9.0.0] - 2030-01-01\n\n- Old.\n";
    std::fs::write(dir.join("CHANGELOG.md"), log).unwrap();
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/update-manifest.py"
    );
    let o = Command::new("python3")
        .args(["-I", script, "9.1.0"])
        .arg(format!("{WINDOWS_X64}={}", dir.join(SETUP).display()))
        .args(dir.join(APK).exists().then(|| {
            let apk = dir.join(APK);
            format!("{ANDROID_ARM64}={}", apk.display())
        }))
        .arg("--out")
        .arg(dir.join("update.json"))
        .arg("--changelog")
        .arg(dir.join("CHANGELOG.md"))
        .arg("--public-key")
        .arg(public)
        .env("MURMUR_UPDATE_KEY", key)
        .output()
        .unwrap();
    let text = [o.stdout, o.stderr].concat();
    (o.status.success(), String::from_utf8(text).unwrap())
}

fn release(setup: &[u8], apk: Option<&[u8]>) -> Release {
    let dir = tempfile::tempdir().unwrap();
    let keys = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETUP), setup).unwrap();
    if let Some(apk) = apk {
        std::fs::write(dir.path().join(APK), apk).unwrap();
    }
    let (key, public) = make_key(keys.path(), "throwaway-test-key");
    let secret = std::fs::read_to_string(key).unwrap();
    let (ok, said) = sign(dir.path(), &secret, &public);
    assert!(ok, "{said}");
    assert!(!said.contains(secret.lines().nth(1).unwrap()));
    let pem = std::fs::read_to_string(public).unwrap();
    let key = UpdateKey::from_pem(&pem).unwrap();
    Release { dir, key }
}

fn setup() -> Vec<u8> {
    (0..3_000_000u32).map(|i| (i % 251) as u8).collect()
}

struct Server {
    handle: murmur_server::ServerHandle,
    _rt: tokio::runtime::Runtime,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.handle.kill();
    }
}

fn serve(updates: Option<&Path>) -> (Server, LibraryClient) {
    let cfg = Config {
        bind: vec!["127.0.0.1:0".into()],
        token: Some(TOKEN.into()),
        model: ModelConfig {
            asr_backend: AsrBackend::Mock { text: "x".into() },
            ..Default::default()
        },
        updates: updates.map(Path::to_path_buf),
        ..Default::default()
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let handle = rt.block_on(async {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        murmur_server::serve(cfg, vec![l]).await.unwrap()
    });
    let cfg = ServerConfig {
        host: "127.0.0.1".into(),
        port: handle.addr().port(),
        token: TOKEN.into(),
        ..Default::default()
    };
    let client = LibraryClient::new(cfg, "test").unwrap();
    (Server { handle, _rt: rt }, client)
}

fn get(c: &LibraryClient, f: &LibraryFile, dest: &Path) -> Result<(), ErrorKind> {
    let part = dest.with_extension("part");
    c.download_update(f, dest, &part, &mut |_| {}, &|| false)
        .map_err(|e| e.kind)
}

#[test]
fn what_the_workflow_signs_the_app_takes_from_the_server() {
    let r = release(&setup(), None);
    let (_s, c) = serve(Some(r.dir.path()));
    let m = verify(&c.update(&|| false).unwrap(), &r.key).unwrap();
    assert_eq!(m.version, "9.1.0");
    assert_eq!(
        m.notes,
        "### Added\n\n- Windows: a “new” button.\n- Android: a tile."
    );
    let f = &m.files[0];
    assert_eq!(
        (f.platform.as_str(), f.file.name.as_str()),
        (WINDOWS_X64, SETUP)
    );
    let out = tempfile::tempdir().unwrap();
    let dest = out.path().join("setup.exe");
    assert_eq!(get(&c, &f.file, &dest), Ok(()));
    assert_eq!(std::fs::read(&dest).unwrap(), setup());

    // An interrupted download goes on where it stopped.
    let whole = std::fs::read(&dest).unwrap();
    std::fs::remove_file(&dest).unwrap();
    std::fs::write(dest.with_extension("part"), &whole[..1_000_000]).unwrap();
    let mut first = None;
    c.download_update(
        &f.file,
        &dest,
        &dest.with_extension("part"),
        &mut |n| {
            first.get_or_insert(n);
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(first, Some(1_000_000));
    assert_eq!(std::fs::read(&dest).unwrap(), whole);

    // Other bytes of the same size: refused, nothing kept.
    std::fs::remove_file(&dest).unwrap();
    std::fs::write(r.dir.path().join(SETUP), vec![0; whole.len()]).unwrap();
    assert_eq!(get(&c, &f.file, &dest), Err(ErrorKind::Mismatch));
    assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
}

#[test]
fn one_manifest_serves_windows_and_android() {
    let apk = vec![7; 100_000];
    let r = release(&setup(), Some(&apk));
    let (_s, c) = serve(Some(r.dir.path()));
    let u = c.update(&|| false).unwrap();
    for (platform, name, bytes) in [(WINDOWS_X64, SETUP, setup()), (ANDROID_ARM64, APK, apk)] {
        let (m, f) = newer(&u, &r.key, "9.0.0", platform).unwrap().unwrap();
        assert_eq!((m.files.len(), f.name.as_str()), (2, name));
        let out = tempfile::tempdir().unwrap();
        assert_eq!(get(&c, &f, &out.path().join("file")), Ok(()));
        assert_eq!(std::fs::read(out.path().join("file")).unwrap(), bytes);
    }
    let (m, _) = newer(&u, &r.key, "9.0.0", ANDROID_ARM64).unwrap().unwrap();
    assert_eq!(m.notes_for("Android"), ["a tile."]);
    assert_eq!(m.notes_for("Windows"), ["a “new” button."]);
    for current in ["9.1.0", "10.0.0"] {
        assert_eq!(newer(&u, &r.key, current, ANDROID_ARM64), Ok(None));
    }

    // The Android build failed or was late: Windows alone is still offered.
    let r = release(&setup(), None);
    let text = std::fs::read_to_string(r.dir.path().join("update.json")).unwrap();
    let u: SignedUpdate = serde_json::from_str(&text).unwrap();
    assert!(newer(&u, &r.key, "9.0.0", WINDOWS_X64).unwrap().is_some());
    assert_eq!(newer(&u, &r.key, "9.0.0", ANDROID_ARM64), Ok(None));
}

#[test]
fn a_changed_manifest_or_another_key_is_refused() {
    let r = release(b"setup", None);
    let text = std::fs::read_to_string(r.dir.path().join("update.json")).unwrap();
    let good: SignedUpdate = serde_json::from_str(&text).unwrap();
    assert!(verify(&good, &r.key).is_ok());
    let mut newer = good.clone();
    newer.manifest = good.manifest.replace("9.1.0", "9.2.0");
    assert!(newer.form().is_ok());
    let mut no_sig = good.clone();
    no_sig.signature.clear();
    let mut not_base64 = good.clone();
    not_base64.signature = "%".into();
    for bad in [&newer, &no_sig, &not_base64] {
        assert!(verify(bad, &r.key).unwrap_err().contains("signature"));
    }
    let other = release(b"setup", None);
    assert!(verify(&good, &other.key).is_err());
    // What this build ships with never takes a test's signature.
    assert!(UpdateKey::built_in().is_none_or(|k| verify(&good, &k).is_err()));
}

#[test]
fn the_signing_step_without_a_key_or_with_a_wrong_one() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join(SETUP), b"setup").unwrap();
    let (key, public) = make_key(d.path(), "throwaway-test-key");
    for none in ["", "\n"] {
        let (ok, said) = sign(d.path(), none, &public);
        assert!(ok, "{said}");
        assert_eq!(said.lines().count(), 1, "{said}");
        assert!(said.contains("no MURMUR_UPDATE_KEY"), "{said}");
    }
    let secret = std::fs::read_to_string(key).unwrap();
    let (_, other) = make_key(d.path(), "another-test-key");
    let (ok, said) = sign(d.path(), &secret, &other);
    assert!(!ok && said.contains("no app would take"), "{said}");
    assert!(!d.path().join("update.json").exists());
}

#[test]
fn no_update_and_a_refused_key_are_told_apart() {
    let (s, c) = serve(None);
    assert_eq!(c.update(&|| false).unwrap_err().kind, ErrorKind::NotFound);
    let cfg = ServerConfig {
        host: "127.0.0.1".into(),
        port: s.handle.addr().port(),
        token: "wrong-token-0123456789abcdef".into(),
        ..Default::default()
    };
    let wrong = LibraryClient::new(cfg, "test").unwrap();
    assert_eq!(wrong.update(&|| false).unwrap_err().kind, ErrorKind::Auth);
    drop(s);
    assert_eq!(c.update(&|| false).unwrap_err().kind, ErrorKind::Network);
}
