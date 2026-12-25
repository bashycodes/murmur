//! A file the admin writes and the apps fetch: the organization setup
//! ([`crate::org_setup`], D214), the plugins ([`crate::plugins`], D224) and
//! an app release's manifest ([`crate::updates`], D232).
//!
//! It is read again on every request, so an edit needs no restart. A broken
//! edit is logged, and the last good version stays served. The server never
//! writes it.
//!
//! An admin may paste a key anywhere in the first two, so no error or log line
//! may hold a value from them. The manifest comes from a release and is
//! public: its errors name the version and the files.
//! shortcut: the last good version is in memory only, so a restart with a
//! broken file serves none (500); keep a copy in the state dir if that bites.

use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use murmur_protocol::admin::code;

use crate::etag::{conditional, etag_of};
use crate::AppState;

/// The file's text, at most `max` bytes; `None` = there is no file.
pub(crate) fn text(path: &Path, max: u64) -> Result<Option<String>, String> {
    let mut b = Vec::new();
    match std::fs::File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        f => f.and_then(|f| f.take(max + 1).read_to_end(&mut b)),
    }
    .map_err(|e| e.to_string())?;
    if b.len() as u64 > max {
        return Err(format!("larger than {} KiB", max / 1024));
    }
    let text = String::from_utf8(b).map_err(|_| "not UTF-8 text")?;
    Ok(Some(text))
}

struct Current<T> {
    /// The last good version.
    good: Option<T>,
    /// The problem last logged.
    logged: Option<String>,
}

/// What a good version asks for that this server lacks.
type Warning<T> = dyn Fn(&T) -> Option<&'static str> + Send + Sync;

/// The file and its last good version.
pub struct ServedFile<T> {
    path: PathBuf,
    /// The document in a log line and an error answer.
    what: &'static str,
    /// Reads and checks the file; `None` = there is none.
    read: fn(&Path) -> Result<Option<T>, String>,
    warning: Box<Warning<T>>,
    inner: Mutex<Current<T>>,
}

impl<T: Clone + PartialEq> ServedFile<T> {
    /// Reads the file once, so a problem is in the log from the start.
    pub fn open(
        path: PathBuf,
        what: &'static str,
        read: fn(&Path) -> Result<Option<T>, String>,
        warning: impl Fn(&T) -> Option<&'static str> + Send + Sync + 'static,
    ) -> Self {
        let s = Self {
            path,
            what,
            read,
            warning: Box::new(warning),
            inner: Mutex::new(Current {
                good: None,
                logged: None,
            }),
        };
        if let Ok(None) = s.get() {
            tracing::warn!("{what}: no file at {}", s.path.display());
        }
        s
    }

    /// What to serve now: the file, else its last good version. `None` =
    /// there is no file; the error = it is broken and never was good.
    pub fn get(&self) -> Result<Option<T>, String> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (what, path) = (self.what, self.path.display());
        match (self.read)(&self.path) {
            Ok(new) => {
                if let Some(s) = new.as_ref().filter(|_| new != g.good) {
                    tracing::info!("{what}: serving {path}");
                    if let Some(w) = (self.warning)(s) {
                        tracing::warn!("{what} {path}: {w}");
                    }
                }
                *g = Current {
                    good: new,
                    logged: None,
                };
                Ok(g.good.clone())
            }
            Err(e) => {
                if g.logged.as_ref() != Some(&e) {
                    let now = match g.good {
                        Some(_) => "still serving the last good version",
                        None => "serving none",
                    };
                    tracing::error!("{what} {path}: {e}; {now}");
                    g.logged = Some(e.clone());
                }
                g.good.clone().map(Some).ok_or(e)
            }
        }
    }
}

/// The answer to a `GET` of `file` (`None` = not configured) with any active
/// key, conditional with its `ETag`. `what` names the document.
pub(crate) async fn answer<T>(
    state: &AppState,
    peer: SocketAddr,
    headers: &HeaderMap,
    file: Option<Arc<ServedFile<T>>>,
    what: &str,
) -> Response
where
    T: Clone + PartialEq + serde::Serialize + Send + 'static,
{
    if let Err(r) = crate::admin::caller(state, peer, headers, false).await {
        return *r;
    }
    let doc = match file {
        Some(f) => tokio::task::spawn_blocking(move || f.get())
            .await
            .unwrap_or_else(|e| Err(e.to_string())),
        None => Ok(None),
    };
    match doc {
        Ok(Some(d)) => conditional(headers, &d, &etag_of(&d)),
        Ok(None) => crate::admin::error(
            StatusCode::NOT_FOUND,
            code::NOT_FOUND,
            format!("this server has no {what}"),
        ),
        Err(_) => crate::admin::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            code::SERVER_ERROR,
            format!("the server's {what} file has an error; its log says where"),
        ),
    }
}
