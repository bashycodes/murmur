//! I3/I4 build-flavour gate: runs `tools/check-build-matrix.sh` (cargo tree
//! plus the D28 host scan). Strict and cloud-strict mode are the script's
//! defaults, so a SKIP fails the gate.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::OnceLock;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The gate on the clean tree, run once for all the tests that read it.
fn gate() -> &'static Output {
    static GATE: OnceLock<Output> = OnceLock::new();
    GATE.get_or_init(|| {
        Command::new("bash")
            .arg(root().join("tools/check-build-matrix.sh"))
            .output()
            .expect("run check-build-matrix.sh")
    })
}

#[test]
fn build_matrix_gate_passes() {
    let out = gate();
    let text = String::from_utf8_lossy(&out.stdout);
    eprintln!("{text}{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "build matrix gate failed:\n{text}");
    assert!(text.contains("ok    murmur-router has no network deps"));
    assert!(
        text.contains("ok    murmur-ffi jni,whisper (client-only features) has no network deps")
    );
}

/// The gate would see a network crate if one were there.
#[test]
fn gate_detects_network_code_in_murmur_remote() {
    let out = Command::new(env!("CARGO"))
        .current_dir(root())
        .args([
            "tree",
            "-e",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
            "-p",
            "murmur-remote",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.lines().any(|l| l.starts_with("tokio-tungstenite v")),
        "{text}"
    );
}

/// D18 C2: the gate's cloud pattern matches what murmur-cloud really pulls
/// in, and the client-only checks ran (not skipped).
#[test]
fn gate_detects_the_cloud_client_and_checks_client_only_builds() {
    let out = Command::new(env!("CARGO"))
        .current_dir(root())
        .args([
            "tree",
            "-e",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
            "-p",
            "murmur-cloud",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    for c in ["reqwest v", "rustls v", "hyper v"] {
        assert!(text.lines().any(|l| l.starts_with(c)), "{c}: {text}");
    }
    let gate = String::from_utf8_lossy(&gate().stdout);
    for line in [
        "ok    murmur-ffi jni,whisper,llm,parakeet (client-only features) has no cloud client",
        "ok    murmur-windows local,app has no cloud client",
        "ok    murmur-router has no cloud client",
        "ok    murmur-cloud has no ASR/LLM libs",
    ] {
        assert!(gate.contains(line), "missing {line:?}:\n{gate}");
    }
}

/// D28: the cloud build talks to OpenRouter only. The host-string checks
/// ran and passed.
#[test]
fn gate_checks_provider_host_strings() {
    let g = String::from_utf8_lossy(&gate().stdout);
    for line in [
        "ok    cloud-build Rust sources name no provider host but openrouter.ai",
        "ok    murmur-cloud/src URL literals are https://openrouter.ai only",
        "ok    murmur-cloud artefact contains no provider host but openrouter.ai",
        "ok    -p murmur-ffi --features jni,remote,cloud does not enable murmur-cloud/mock-server",
        "ok    shell sources name no provider host but openrouter.ai",
        "build matrix: ok (0 skipped, 0 cloud pending)",
    ] {
        assert!(g.contains(line), "missing {line:?}:\n{g}");
    }
}

/// The host scan fails on a planted provider host in a shipped artefact
/// (MURMUR_CLOUD_ARTIFACTS), and passes a clean one in the same run.
#[test]
fn gate_detects_a_provider_host_in_an_artefact() {
    let dir = std::env::temp_dir().join(format!("murmur-hostscan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bad = dir.join("libbad.so");
    let good = dir.join("libgood.so");
    std::fs::write(&bad, b"\x7fELF....https://api.deepgram.com/v1/listen\0").unwrap();
    std::fs::write(&good, b"\x7fELF....https://openrouter.ai/api/v1\0").unwrap();
    let out = Command::new("bash")
        .arg(root().join("tools/check-build-matrix.sh"))
        .env(
            "MURMUR_CLOUD_ARTIFACTS",
            format!("{} {}", bad.display(), good.display()),
        )
        .env("CHECK_BUILD_MATRIX_NO_BUILD", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{text}");
    // The planted host is the only failure, so the clean file alone passes.
    let failures: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("FAIL") || l.starts_with("ERROR"))
        .collect();
    assert_eq!(
        failures,
        ["FAIL  libbad.so contains a non-OpenRouter provider host"],
        "{text}"
    );
    assert!(
        text.contains("ok    libgood.so contains no provider host but openrouter.ai"),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
