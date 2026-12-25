//! App updates (`murmur_protocol::updates`, D232): one release's files in a
//! folder the admin fills. `GET /v1/updates` hands out its signed manifest,
//! `GET /v1/updates/files/{name}` a file it names, both with the model
//! library's auth.
//!
//! The folder (`updates` in the config, else `MURMUR_UPDATES`) is looked at
//! on every request ([`crate::served_file`]). It is served only while the
//! manifest has the right form and every file it names is there with the
//! signed size. The signature is **not** checked here: an app checks it, and
//! the file's SHA-256, with the key built into it, so this server can't vouch
//! for a release.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{ConnectInfo, Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use murmur_protocol::library::LibraryFile;
use murmur_protocol::updates::{SignedUpdate, MAX_UPDATE_BYTES, PATH_UPDATES, UPDATE_FILE};

use crate::library::{resolve, send_file};
use crate::served_file::{self, ServedFile};
use crate::AppState;

/// The release of the folder that `manifest` is in; `None` = no manifest.
pub fn read(manifest: &Path) -> Result<Option<SignedUpdate>, String> {
    let Some(text) = served_file::text(manifest, MAX_UPDATE_BYTES)? else {
        return Ok(None);
    };
    let u: SignedUpdate = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    for f in u.form()?.files {
        find(manifest, &f.file)?;
    }
    Ok(Some(u))
}

/// The real path of `f`, which a manifest of the right form names, next to it.
fn find(manifest: &Path, f: &LibraryFile) -> Result<PathBuf, String> {
    let dir = manifest.parent().unwrap_or(Path::new(""));
    let root = std::fs::canonicalize(dir).map_err(|e| e.to_string())?;
    let (path, md) = resolve(&root, &root.join(&f.name)).map_err(|e| format!("{}: {e}", f.name))?;
    if !md.is_file() || md.len() != f.size {
        return Err(format!("{}: not the size in the manifest", f.name));
    }
    Ok(path)
}

/// The folder `dir` as served.
pub fn open(dir: &Path) -> ServedFile<SignedUpdate> {
    ServedFile::open(dir.join(UPDATE_FILE), "app update", read, |_| None)
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(PATH_UPDATES, get(manifest_handler))
        .route("/v1/updates/files/{name}", get(file_handler))
}

/// The release served now.
async fn current(state: &AppState) -> Option<SignedUpdate> {
    let f = state.updates.clone()?;
    let got = tokio::task::spawn_blocking(move || f.get()).await;
    got.ok()?.ok()?
}

fn none() -> Response {
    (StatusCode::NOT_FOUND, "no app update").into_response()
}

async fn manifest_handler(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Response {
    if let Err(d) = crate::authorize(&state, peer.ip(), &headers).await {
        return d.into_response();
    }
    current(&state)
        .await
        .map_or_else(none, |u| crate::admin::json(StatusCode::OK, &u))
}

async fn file_handler(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    UrlPath(name): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    let key = match crate::authorize(&state, peer.ip(), &headers).await {
        Ok(key) => key,
        Err(d) => return d.into_response(),
    };
    let files = current(&state).await.and_then(|u| u.form().ok());
    let named = files.and_then(|m| m.files.into_iter().find(|f| f.file.name == name));
    let (Some(f), Some(dir)) = (named, state.cfg.updates.clone()) else {
        return none();
    };
    let want = f.file.clone();
    let opened = tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(find(&dir.join(UPDATE_FILE), &want).ok()?).ok()?;
        (file.metadata().ok()?.len() == want.size).then_some(file)
    });
    match opened.await.ok().flatten() {
        Some(file) => send_file(&state, key, file, f.file.size, &f.file.sha256, &headers).await,
        None => none(),
    }
}
