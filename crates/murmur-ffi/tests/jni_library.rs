//! D41: the model-library JNI exports (`dev.murmur.server.ServerLibraryNative`)
//! in a real JVM against an in-process murmur-server: list, a verified download
//! with progress callbacks, and cancel through the listener (a throwing
//! listener method is cleared, never left pending). Skips without `java`.
#![cfg(all(feature = "jni", feature = "library"))]

mod support;

use std::path::PathBuf;
use std::process::Command;

use support::library_server::{sha, weights, LibraryServer, TOKEN};

/// `class`'s `main` with the library, or `None` without `java`: its lines.
fn run(class: &str, args: &[String]) -> Option<Vec<String>> {
    if Command::new("java").arg("-version").output().is_err() {
        eprintln!("SKIP: no java on PATH");
        return None;
    }
    // Same features as jni_smoke's build of the cdylib, so neither undoes the other.
    let mut features = vec!["jni", "remote", "library"];
    if cfg!(feature = "cloud") {
        features.push("cloud");
    }
    let st = Command::new(env!("CARGO"))
        .args([
            "build",
            "-q",
            "-p",
            "murmur-ffi",
            "--features",
            &features.join(","),
            "--lib",
        ])
        .status()
        .unwrap();
    assert!(st.success());
    let exe = std::env::current_exe().unwrap();
    let lib_dir = exe.parent().unwrap().parent().unwrap().to_path_buf();
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/java/dev/murmur/server/{class}.java"));
    let out = Command::new("java")
        .arg(format!("-Djava.library.path={}", lib_dir.display()))
        .arg("--enable-native-access=ALL-UNNAMED")
        .arg(&src)
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(stdout.lines().map(str::to_owned).collect())
}

#[test]
fn jvm_lists_and_downloads() {
    let s = LibraryServer::start();
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("ggml-custom.bin");
    let part = d.path().join("ggml-custom.bin.part");
    let w = weights();
    let file = serde_json::json!({"name": "ggml-custom.bin", "size": w.len(), "sha256": sha(&w)})
        .to_string();
    let args = [
        s.server_json(TOKEN),
        "my-whisper".into(),
        file,
        dest.display().to_string(),
        part.display().to_string(),
    ];
    let Some(lines) = run("ServerLibraryNative", &args) else {
        return;
    };
    let mut lines = lines.iter();
    let l: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(l["ok"], true, "{l}");
    assert_eq!(l["models"][0]["id"], "my-whisper");
    assert_eq!(lines.next().unwrap(), r#"{"ok":true}"#);
    assert_eq!(*lines.next().unwrap(), format!("PROGRESS {}", w.len()));
    assert_eq!(std::fs::read(&dest).unwrap(), w);
    let c: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(c["error"], "cancelled", "{c}");
    assert!(!d.path().join("ggml-custom.bin.2").exists());
    assert!(!d.path().join("ggml-custom.bin.part.2").exists());
    let own: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(own["models"][0]["id"], "parakeet-tdt-0.6b-v2-int8", "{own}");
    let r: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(r["error"], "bad_config", "{r}");
}

#[test]
fn jvm_downloads_an_app_update_and_hands_it_over() {
    let w = weights();
    let release = tempfile::tempdir().unwrap();
    std::fs::write(release.path().join("new.apk"), &w).unwrap();
    let file = serde_json::json!({"name": "new.apk", "size": w.len(), "sha256": sha(&w)});
    let mut entry = file.clone();
    entry["platform"] = murmur_protocol::updates::ANDROID_ARM64.into();
    let manifest = serde_json::json!({"version": "9.1.0", "notes": "", "files": [entry]});
    let unsigned = serde_json::json!({"manifest": manifest.to_string(), "signature": ""});
    std::fs::write(release.path().join("update.json"), unsigned.to_string()).unwrap();
    let s = LibraryServer::with_updates(Some(release.path()));
    let d = tempfile::tempdir().unwrap();
    let at = |name: &str| d.path().join(name).display().to_string();
    let args = [
        s.server_json(TOKEN),
        at("update.json"),
        file.to_string(),
        at("new.apk"),
        at("new.part"),
    ];
    let Some(lines) = run("AppUpdateNative", &args) else {
        return;
    };
    // Nobody signed it, so this library offers nothing, whatever key it has.
    let check: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(check["ok"], true, "{check}");
    assert!(check.get("update").is_none(), "{check}");
    assert_eq!(lines[1], r#"{"ok":true}"#);
    assert_eq!(lines[2], format!("PROGRESS {}", w.len()));
    assert_eq!(lines[3], r#"{"ok":true}"#);
    assert_eq!(lines[4], "SAME true");
    let full: serde_json::Value = serde_json::from_str(&lines[5]).unwrap();
    assert_eq!(full["error"], "io", "{full}");
}
