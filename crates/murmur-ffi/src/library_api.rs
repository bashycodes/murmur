//! Model library (D40 server, D41 client) for the Android shell: JSON in,
//! JSON out over `murmur_remote::library` (feature `library`, only in the
//! `hybrid` / `remote` flavours; the `local` library has no network code).
//!
//! * [`list`]: `ServerConfig` JSON → `{"ok":true,"models":[…]}`, the
//!   server's `ModelList` with unsafe entries already dropped.
//! * [`download`]: one file of one model into `dest` through `part`,
//!   verified against the `LibraryFile` JSON the shell passes (its built-in
//!   pin for a catalogue copy, the server's listing for a custom model).
//!   Resumable: an interrupted download keeps `part` and the next call asks
//!   for the rest; a cancel or a fingerprint mismatch deletes it.
//! * [`catalogue`]: the speech models of the app's own list for a phone without
//!   a server (D238), in the shape of a server's. [`download`] with no server
//!   gets any file of the shared catalogue from Hugging Face, the AI cleanup
//!   models' too, and nothing else.
//!
//! Failures: `{"ok":false,"error":"<kind>","message":"…"}` with kind one of
//! `bad_config`, `not_configured`, `network`, `auth`, `not_found`,
//! `unavailable`, `protocol`, `mismatch`, `io`, `cancelled`, `throttled`
//! (D112: the server locked this address out after wrong keys; then
//! `"retry_after_s":N` says when to try again, when the server said). Both calls
//! block (call them off the main thread). The key never appears in a
//! result.

use std::path::Path;

use murmur_core::catalogue::{entry, table_model, CATALOG};
use murmur_core::model_fit::Gpu;
use murmur_protocol::library::LibraryFile;
use murmur_remote::library::{ErrorKind, LibraryClient, LibraryError};
use murmur_router::ServerConfig;
use serde_json::json;

/// `User-Agent` of the shell's library requests.
fn client_name() -> String {
    format!("murmur-ffi {}", murmur_build_info::FULL)
}

pub fn kind_str(k: ErrorKind) -> &'static str {
    match k {
        ErrorKind::NotConfigured => "not_configured",
        ErrorKind::Network => "network",
        ErrorKind::Auth => "auth",
        ErrorKind::NotFound => "not_found",
        ErrorKind::Unavailable => "unavailable",
        ErrorKind::Protocol => "protocol",
        ErrorKind::Mismatch => "mismatch",
        ErrorKind::Io => "io",
        ErrorKind::Cancelled => "cancelled",
        ErrorKind::Throttled => "throttled",
    }
}

pub fn error_json(kind: &str, message: &str) -> String {
    json!({"ok": false, "error": kind, "message": message}).to_string()
}

fn lib_error(e: &LibraryError) -> String {
    let mut j = json!({"ok": false, "error": kind_str(e.kind), "message": e.message});
    if let Some(n) = e.retry_after_s {
        j["retry_after_s"] = n.into();
    }
    j.to_string()
}

pub(crate) fn client(server_json: &str) -> Result<LibraryClient, String> {
    let cfg: ServerConfig = serde_json::from_str(server_json)
        .map_err(|e| error_json("bad_config", &format!("server config: {e}")))?;
    LibraryClient::new(cfg, &client_name()).map_err(|e| lib_error(&e))
}

/// `GET /v1/models` on the server `server_json` names.
pub fn list(server_json: &str) -> String {
    let c = match client(server_json) {
        Ok(c) => c,
        Err(e) => return e,
    };
    match c.list() {
        Ok(l) => json!({"ok": true, "models": l.models}).to_string(),
        Err(e) => lib_error(&e),
    }
}

/// The speech models of the shared catalogue that need no graphics chip, which
/// a phone doesn't have for them: a server's listing plus `about` (its
/// languages first) and `fit`, its row in the machine-class table
/// ([`murmur_core::model_fit::Model::key`]). No network.
pub fn catalogue() -> String {
    let models: Vec<_> = CATALOG
        .iter()
        .filter_map(|e| {
            let fit = table_model(e.id).filter(|m| e.is_speech() && m.need().gpu == Gpu::No)?;
            let c = murmur_protocol::library::catalogue(e.id)?;
            let files: Vec<_> = e
                .all_files()
                .map(|(f, _)| json!({"name": f.name, "size": f.size, "sha256": f.sha256}))
                .collect();
            Some(json!({
                "id": e.id, "title": e.title, "kind": c.kind, "language": e.language,
                "catalogue_id": e.id, "engine": c.engine, "files": files,
                // The phone marks the recommended one itself, for the person's language.
                "about": e.desc.replace("recommended, ", ""), "fit": fit.key(),
            }))
        })
        .collect();
    json!({"ok": true, "models": models}).to_string()
}

/// Download `file_json` (a `LibraryFile`: name, size, sha256) of model
/// `model_id` into `dest` through `part`. `progress` gets the bytes on disk
/// so far; `cancel` is polled between chunks. Without a server it is a file of
/// [`catalogue`]'s from Hugging Face, and a cancel keeps `part`.
pub fn download(
    server_json: Option<&str>,
    model_id: &str,
    file_json: &str,
    dest: &str,
    part: &str,
    progress: &mut dyn FnMut(u64),
    cancel: &dyn Fn() -> bool,
) -> String {
    let file: LibraryFile = match serde_json::from_str(file_json) {
        Ok(f) => f,
        Err(e) => return error_json("bad_config", &format!("file: {e}")),
    };
    if dest.is_empty() || part.is_empty() || dest == part {
        return error_json("bad_config", "dest and part must be two paths");
    }
    let (dest, part) = (Path::new(dest), Path::new(part));
    let r = match server_json {
        Some(s) => match client(s) {
            Ok(c) => c.download(model_id, &file, dest, part, progress, cancel),
            Err(e) => return e,
        },
        None => {
            let pin = entry(model_id).and_then(|e| {
                e.all_files()
                    .map(|(f, _)| f)
                    .find(|f| (f.name, f.size, f.sha256) == (&file.name, file.size, &file.sha256))
            });
            let Some(pin) = pin else {
                return error_json("bad_config", "not a file of the app's own list");
            };
            LibraryClient::hugging_face()
                .and_then(|c| c.download_pinned(pin, dest, part, progress, cancel))
        }
    };
    match r {
        Ok(()) => json!({"ok": true}).to_string(),
        Err(e) => lib_error(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> serde_json::Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn bad_server_config_is_bad_config() {
        let r = parse(&list("not json"));
        assert_eq!(r["ok"], false);
        assert_eq!(r["error"], "bad_config");
    }

    #[test]
    fn no_host_is_not_configured() {
        let r = parse(&list("{}"));
        assert_eq!(r["error"], "not_configured", "{r}");
    }

    #[test]
    fn cleartext_to_a_public_host_is_dialled() {
        // D111: no cleartext rule; TEST-NET-3 goes nowhere, so only the
        // network fails.
        let r = parse(&list(
            r#"{"host":"203.0.113.5","port":7313,"tls":false,"connect_timeout_ms":300}"#,
        ));
        assert_eq!(r["error"], "network", "{r}");
        assert!(!r.to_string().contains("plaintext"), "{r}");
    }

    #[test]
    fn download_checks_its_arguments_first() {
        let never = || false;
        let r = parse(&download(
            Some("{}"),
            "m",
            "{",
            "/a",
            "/a.part",
            &mut |_| {},
            &never,
        ));
        assert_eq!(r["error"], "bad_config");
        let f = r#"{"name":"x.bin","size":1,"sha256":"aa"}"#;
        let r = parse(&download(
            Some("{}"),
            "m",
            f,
            "/a",
            "/a",
            &mut |_| {},
            &never,
        ));
        assert_eq!(r["error"], "bad_config");
        let r = parse(&download(
            Some("{}"),
            "m",
            f,
            "/a",
            "/a.part",
            &mut |_| {},
            &never,
        ));
        assert_eq!(r["error"], "not_configured");
    }

    /// The Android app's PhoneModelsUiTest reads the same file. After a change of the list:
    /// `MURMUR_REGEN_FIXTURES=1 cargo test -p murmur-ffi --features library the_phones_list`.
    #[test]
    fn the_phones_list_is_the_fixture() {
        let got = parse(&catalogue());
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../murmur-core/fixtures/phone-models.json"
        );
        if std::env::var_os("MURMUR_REGEN_FIXTURES").is_some() {
            std::fs::write(path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
        }
        assert_eq!(got, parse(&std::fs::read_to_string(path).unwrap()));
        let of = |k: &str| -> Vec<&str> {
            let all = got["models"].as_array().unwrap();
            all.iter().map(|m| m[k].as_str().unwrap()).collect()
        };
        assert_eq!(of("id").len(), 10);
        assert!(of("kind").iter().all(|k| matches!(*k, "stt" | "hebrew")));
        assert!(!of("fit").iter().any(|f| f.contains("turbo")));
        // The phone marks one model itself, for the person's language.
        assert!(!of("about").iter().any(|a| a.contains("recommended")));
    }

    #[test]
    fn without_a_server_only_the_apps_own_files_are_fetched() {
        let good = parse(&catalogue())["models"][0].clone();
        let id = good["id"].as_str().unwrap();
        let mut f = good["files"][0].clone();
        let ask = |id: &str, f: &serde_json::Value| {
            let f = f.to_string();
            let r = download(
                None,
                id,
                &f,
                "/nonexistent/a",
                "/nonexistent/b",
                &mut |_| {},
                &|| true,
            );
            parse(&r)["error"].as_str().unwrap().to_owned()
        };
        assert_ne!(ask(id, &f), "bad_config");
        assert_eq!(ask("someone/else", &f), "bad_config");
        f["sha256"] = "0".repeat(64).into();
        assert_eq!(ask(id, &f), "bad_config");
    }

    #[test]
    fn a_lockout_is_throttled_with_its_wait() {
        let e = |retry_after_s| LibraryError {
            kind: ErrorKind::Throttled,
            message: "too many wrong keys".into(),
            retry_after_s,
        };
        let r = parse(&lib_error(&e(Some(30))));
        assert_eq!(
            (&r["error"], &r["retry_after_s"]),
            (&"throttled".into(), &30.into())
        );
        let r = parse(&lib_error(&e(None)));
        assert_eq!(r["error"], "throttled");
        assert!(r.get("retry_after_s").is_none(), "{r}");
    }

    #[test]
    fn the_key_never_appears_in_an_error() {
        let token = "secret-token-0123456789";
        let j = format!(r#"{{"host":"203.0.113.5","port":7313,"tls":false,"token":"{token}"}}"#);
        assert!(!list(&j).contains(token));
    }
}
