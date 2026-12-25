//! App updates (D232, D233) for the Android shell: JSON in, JSON out over
//! `murmur_remote::updates` (feature `library`).
//!
//! * [`check`]: what the server's release has for this app, if it is signed,
//!   newer and for this phone. Everything the app shows comes from here.
//! * [`download`]: that file, resumable, checked against its signed size and
//!   SHA-256.
//! * [`copy`]: the downloaded file into Android's install session. The bytes
//!   written are the bytes hashed, so nothing can change in between.
//!
//! Failures are [`crate::library_api`]'s, with a `message` to show as it is and
//! a `detail` for the log.
//! All of them block. The key is the built-in one; tests pass their own.

use std::path::Path;

use murmur_protocol::library::LibraryFile;
use murmur_protocol::updates::{SignedUpdate, ANDROID_ARM64};
use murmur_remote::library::{ErrorKind, LibraryError};
use murmur_remote::updates::{copy_checked, explain, newer, UpdateKey};
use serde_json::{json, Value};

use crate::library_api::{client, error_json, kind_str};

/// `{"ok":true}` = nothing for this app, or with `"update":{"version",
/// "notes":[…],"file":{name,size,sha256}}`. `cache` keeps the server's last
/// answer, for the starts that don't ask (`fetch` false); it is verified each
/// time it is read. When the server gave no answer: `"ok":false` with its
/// `"error"`, and what was offered before still in `"update"`. `"refused"`
/// says why a release isn't taken. Without a `key` nothing is asked.
pub fn check(
    server_json: &str,
    cache: &Path,
    current: &str,
    fetch: bool,
    key: Option<&UpdateKey>,
) -> String {
    let Some(key) = key else {
        return json!({"ok": true}).to_string();
    };
    let mut answer = json!({"ok": true});
    if fetch {
        let c = match client(server_json) {
            Ok(c) => c,
            Err(e) => return e,
        };
        let saved = match c.update(&|| false) {
            Ok(u) => save(cache, &u),
            // None, or a server older than the feature.
            Err(e) if e.kind == ErrorKind::NotFound => {
                let _ = std::fs::remove_file(cache);
                Ok(())
            }
            Err(e) => Err(e),
        };
        if let Err(e) = saved {
            answer = failure(&e);
        }
    }
    let read = std::fs::read(cache).ok();
    let found = read.and_then(|b| serde_json::from_slice::<SignedUpdate>(&b).ok());
    match found.map(|u| newer(&u, key, current, ANDROID_ARM64)) {
        Some(Ok(Some((m, file)))) => {
            answer["update"] =
                json!({"version": m.version, "notes": m.notes_for("Android"), "file": file});
        }
        Some(Err(why)) => {
            let _ = std::fs::remove_file(cache);
            answer["refused"] = why.into();
        }
        _ => {}
    }
    answer.to_string()
}

fn save(cache: &Path, u: &SignedUpdate) -> Result<(), LibraryError> {
    let write = || {
        if let Some(d) = cache.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(cache, serde_json::to_vec(u)?)
    };
    write().map_err(|e: std::io::Error| LibraryError {
        kind: ErrorKind::Io,
        message: format!("could not save the app update: {e}"),
        retry_after_s: None,
    })
}

fn failure(e: &LibraryError) -> Value {
    json!({"ok": false, "error": kind_str(e.kind), "message": explain(e), "detail": e.message})
}

fn done(r: Result<(), LibraryError>) -> String {
    r.map_or_else(|e| failure(&e), |()| json!({"ok": true}))
        .to_string()
}

fn file(json: &str) -> Result<LibraryFile, String> {
    serde_json::from_str(json).map_err(|e| error_json("bad_config", &format!("file: {e}")))
}

/// Download [`check`]'s `file` into `dest` through `part`, as
/// [`crate::library_api::download`] does, but a cancelled one keeps `part`.
pub fn download(
    server_json: &str,
    file_json: &str,
    dest: &Path,
    part: &Path,
    progress: &mut dyn FnMut(u64),
    cancel: &dyn Fn() -> bool,
) -> String {
    match (file(file_json), client(server_json)) {
        (Ok(f), Ok(c)) => done(c.download_update(&f, dest, part, progress, cancel)),
        (Err(e), _) | (_, Err(e)) => e,
    }
}

/// Copy the download at `src` to `out`; anything but `{"ok":true}` = throw
/// away what `out` got.
pub fn copy(file_json: &str, src: &Path, out: &mut dyn std::io::Write) -> String {
    file(file_json).map_or_else(|e| e, |f| done(copy_checked(src, &f, out)))
}
