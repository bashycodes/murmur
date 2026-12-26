//! Model library client (D40 server side, D41 client side): list the
//! models a murmur-server serves and download their files, resumable and
//! verified. Shared by the Windows app and (through murmur-ffi) Android.
//!
//! Interface: [`LibraryClient::new`] with the same [`ServerConfig`] as
//! dictation (host, port, TLS + pin or Mozilla roots, bearer key), then
//! * [`LibraryClient::list`]: `GET /v1/models`, entries with an unsafe id or
//!   file name dropped (they could not be saved safely anyway);
//! * [`LibraryClient::download`]: one file into `dest`, through `part`.
//!
//! A download is checked against the [`LibraryFile`] the caller passes: its
//! `size` and `sha256` are the expected ones. Callers pass the server's
//! listing for a custom model, or the same file with their built-in pin
//! for a catalogue model (and refuse first when the two differ).
//!
//! Resume: `part` keeps what arrived when a download is cut off (network
//! error, server gone, stall). The next call hashes that prefix and asks
//! for the rest (`Range: bytes=<len>-`, `If-Range: "<sha256>"`); a server
//! that answers with the whole file (`200`) starts it over. A cancel
//! deletes `part` (nothing is kept, as the apps promise); a fingerprint
//! mismatch deletes it too. `dest` appears only once size and hash match.
//!
//! The same download brings the apps' own pinned models from Hugging Face to a
//! phone without a Murmur server (D238): [`LibraryClient::hugging_face`] and
//! [`LibraryClient::download_pinned`].
//!
//! Blocking: each call runs on the client's own small tokio runtime, so
//! call it from a worker thread, never from inside another runtime.
//! Progress and cancel are plain callbacks (JNI- and Tauri-friendly).

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

use http_body_util::{BodyExt, Empty};
use hyper::body::{Bytes, Incoming};
use hyper::header::{
    AUTHORIZATION, CONTENT_RANGE, ETAG, HOST, IF_RANGE, LOCATION, RANGE, RETRY_AFTER, USER_AGENT,
};
use hyper::{Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use murmur_core::catalogue::{check_download_url, redirect_host_ok, ModelFile, HUGGING_FACE};
use murmur_protocol::library::{
    file_path, is_safe_name, LibraryFile, LibraryModel, ModelKind, ModelList, PATH_MODELS,
};
use murmur_router::{BackendError, Failure, ServerConfig};
use sha2::{Digest, Sha256};

/// A body frame must arrive within this (a stalled download fails and
/// keeps its `.part` for the next try).
pub const STALL: Duration = Duration::from_secs(60);
/// The response head must arrive within this after the request.
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);
/// Largest `GET /v1/models` body accepted.
const MAX_LIST_BYTES: usize = 8 << 20;
/// How often `progress` is called while bytes arrive (at most).
const TICK: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// No server host set.
    NotConfigured,
    /// DNS, TCP, TLS (incl. a pin mismatch), timeouts,
    /// a connection cut mid-file (the `.part` is kept: retry resumes).
    Network,
    /// The key was refused (`401`/`403`).
    Auth,
    /// No such model or file on the server (`404`).
    NotFound,
    /// The server is rescanning a changed file (`503`); retry later.
    Unavailable,
    /// Any other HTTP answer, or a malformed one.
    Protocol,
    /// The bytes are not the expected ones (size or SHA-256, or the
    /// server's `ETag` names another hash). Nothing is kept.
    Mismatch,
    /// Reading or writing the local files failed.
    Io,
    /// `cancel` returned true. Nothing is kept.
    Cancelled,
    /// The server locked this address out after too many wrong keys
    /// (`429`, D112); [`LibraryError::retry_after_s`] says for how long.
    Throttled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryError {
    pub kind: ErrorKind,
    pub message: String,
    /// [`ErrorKind::Throttled`]: the server's `Retry-After`, in seconds.
    pub retry_after_s: Option<u64>,
}

impl LibraryError {
    pub(crate) fn new(kind: ErrorKind, m: impl Into<String>) -> Self {
        Self {
            kind,
            message: m.into(),
            retry_after_s: None,
        }
    }
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LibraryError {}

impl From<BackendError> for LibraryError {
    fn from(e: BackendError) -> Self {
        let kind = match e.kind {
            Failure::ServerNotConfigured => ErrorKind::NotConfigured,
            Failure::AuthFailed => ErrorKind::Auth,
            Failure::Throttled => ErrorKind::Throttled,
            _ => ErrorKind::Network,
        };
        Self {
            retry_after_s: e.retry_after_s,
            ..Self::new(kind, e.message)
        }
    }
}

/// A file name from the listing is a safe relative path: `/`-separated
/// parts that each pass [`is_safe_name`] (no `..`, no absolute paths, no
/// backslashes), at most 5 parts. Apps join it under their own folder.
pub fn is_safe_file_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    parts.len() <= 5 && parts.iter().all(|p| is_safe_name(p))
}

fn safe_model(m: &LibraryModel) -> bool {
    is_safe_name(&m.id)
        && !m.files.is_empty()
        && m.files.iter().all(|f| {
            is_safe_file_name(&f.name)
                && f.sha256.len() == 64
                && f.sha256
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

pub struct LibraryClient {
    cfg: ServerConfig,
    user_agent: String,
    /// `None` = a Murmur server. Else Hugging Face, and where it may redirect to.
    hugging_face: Option<fn(&ServerConfig) -> bool>,
    pub(crate) rt: tokio::runtime::Runtime,
}

impl LibraryClient {
    /// `client` names the app in `User-Agent` (`"murmur-windows 0.12.0"`).
    pub fn new(cfg: ServerConfig, client: &str) -> Result<Self, LibraryError> {
        crate::check_address(&cfg)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| LibraryError::new(ErrorKind::Io, format!("runtime: {e}")))?;
        Ok(Self {
            cfg,
            user_agent: client.to_string(),
            hugging_face: None,
            rt,
        })
    }

    /// Hugging Face, for [`Self::download_pinned`] only. It is told nothing about
    /// the app: no key, no `User-Agent`.
    pub fn hugging_face() -> Result<Self, LibraryError> {
        if cfg!(not(feature = "tls")) {
            return Err(net("this build has no encrypted connections"));
        }
        let cfg = ServerConfig {
            host: HUGGING_FACE.into(),
            port: 443,
            tls: true,
            connect_timeout_ms: 20_000,
            ..Default::default()
        };
        Ok(Self {
            hugging_face: Some(|to| to.tls && redirect_host_ok(&to.host)),
            ..Self::new(cfg, "")?
        })
    }

    /// The server's model library (`GET /v1/models`).
    pub fn list(&self) -> Result<ModelList, LibraryError> {
        let body = self
            .rt
            .block_on(self.read(PATH_MODELS, "model list", MAX_LIST_BYTES))?;
        let mut list = parse_list(&body)
            .map_err(|e| LibraryError::new(ErrorKind::Protocol, format!("bad model list: {e}")))?;
        list.models.retain(safe_model);
        Ok(list)
    }

    /// The body of `GET path`, at most `max` bytes; `what` names it in errors.
    pub(crate) async fn read(
        &self,
        path: &str,
        what: &str,
        max: usize,
    ) -> Result<Vec<u8>, LibraryError> {
        let resp = self.get(path, &[]).await?;
        check_status(&resp)?;
        let mut body = resp.into_body();
        let mut buf = Vec::new();
        while let Some(frame) = tokio::time::timeout(STALL, body.frame())
            .await
            .map_err(|_| net(format!("the server stopped sending the {what}")))?
        {
            let frame = frame.map_err(|e| net(format!("{what}: {e}")))?;
            if let Some(d) = frame.data_ref() {
                buf.extend_from_slice(d);
                if buf.len() > max {
                    return Err(LibraryError::new(
                        ErrorKind::Protocol,
                        format!("{what} is too large"),
                    ));
                }
            }
        }
        Ok(buf)
    }

    /// Download `file` of model `model_id` into `dest`, through `part`
    /// (see the module docs for resume and verification). `progress` gets
    /// the bytes of this file on disk so far; `cancel` is polled between
    /// chunks. A `dest` that already holds exactly the expected bytes is
    /// kept and nothing is requested.
    pub fn download(
        &self,
        model_id: &str,
        file: &LibraryFile,
        dest: &Path,
        part: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), LibraryError> {
        if !is_safe_name(model_id) || !is_safe_file_name(&file.name) {
            return Err(LibraryError::new(
                ErrorKind::Protocol,
                format!("unsafe model or file name: {model_id}/{}", file.name),
            ));
        }
        let path = file_path(model_id, &file.name);
        let r = self.download_path(&path, file, dest, part, progress, cancel);
        if matches!(&r, Err(e) if e.kind == ErrorKind::Cancelled) {
            let _ = std::fs::remove_file(part);
        }
        r
    }

    /// [`Self::download`] of a file the apps pin (`murmur_core::catalogue`), from
    /// Hugging Face; `part` outlives a cancel.
    pub fn download_pinned(
        &self,
        f: &ModelFile,
        dest: &Path,
        part: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), LibraryError> {
        check_download_url(f.url).map_err(|e| LibraryError::new(ErrorKind::Protocol, e))?;
        let path = &f.url["https://".len() + HUGGING_FACE.len()..];
        let file = LibraryFile {
            name: f.name.into(),
            size: f.size,
            sha256: f.sha256.into(),
        };
        self.download_path(path, &file, dest, part, progress, cancel)
    }

    /// [`Self::download`] from the URL path `path`; `part` outlives a cancel.
    pub(crate) fn download_path(
        &self,
        path: &str,
        file: &LibraryFile,
        dest: &Path,
        part: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), LibraryError> {
        if std::fs::metadata(dest).is_ok_and(|m| m.is_file() && m.len() == file.size)
            && hex(&hash_prefix(dest, file.size, cancel)?.1.finalize()) == file.sha256
        {
            progress(file.size);
            return Ok(());
        }
        if let Some(dir) = part.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io_err("create the folder", e))?;
        }
        let r = self.fetch(path, file, part, progress, cancel);
        match &r {
            Ok(()) => {}
            // Kept for the next try (resume), also after a lockout (D112).
            Err(e)
                if matches!(
                    e.kind,
                    ErrorKind::Network | ErrorKind::Throttled | ErrorKind::Cancelled
                ) =>
            {
                return r
            }
            Err(_) => {
                let _ = std::fs::remove_file(part);
                return r;
            }
        }
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io_err("create the folder", e))?;
        }
        std::fs::rename(part, dest).map_err(|e| {
            let _ = std::fs::remove_file(part);
            io_err("save the file", e)
        })
    }

    /// Bring `part` to the full verified file (not renamed yet).
    fn fetch(
        &self,
        path: &str,
        file: &LibraryFile,
        part: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), LibraryError> {
        let have = std::fs::metadata(part).map_or(0, |m| m.len());
        let (mut have, mut hasher) = if have > 0 && have <= file.size {
            hash_prefix(part, have, cancel)?
        } else {
            (0, Sha256::new())
        };
        // A complete part from an earlier try: no request needed if it
        // verifies; otherwise start over.
        if have == file.size {
            if hex(&hasher.clone().finalize()) == file.sha256 {
                progress(have);
                return Ok(());
            }
            have = 0;
            hasher = Sha256::new();
        }
        progress(have);
        let etag = format!("\"{}\"", file.sha256);
        self.rt.block_on(unless(cancel, async {
            let range;
            let mut headers: Vec<(hyper::header::HeaderName, &str)> = Vec::new();
            if have > 0 {
                range = format!("bytes={have}-");
                headers.push((RANGE, range.as_str()));
                // Hugging Face has ETags of its own; a pinned URL is one file for good.
                if self.hugging_face.is_none() {
                    headers.push((IF_RANGE, etag.as_str()));
                }
            }
            let mut resp = self.get(path, &headers).await?;
            if resp.status() == StatusCode::RANGE_NOT_SATISFIABLE && have > 0 {
                // Our part is not a prefix of the server's file: refetch.
                have = 0;
                hasher = Sha256::new();
                resp = self.get(path, &[]).await?;
            }
            if self.hugging_face.is_none() {
                check_status(&resp)?;
            } else if !resp.status().is_success() {
                // What arrived is still the start of this file, whatever this answer means.
                return Err(net(format!("Hugging Face answered HTTP {}", resp.status().as_u16())));
            }
            if let Some(t) = resp.headers().get(ETAG).and_then(|v| v.to_str().ok()) {
                if t != etag && self.hugging_face.is_none() {
                    return Err(LibraryError::new(
                        ErrorKind::Mismatch,
                        format!(
                            "{}: the server's copy is not the expected file (its fingerprint differs)",
                            file.name
                        ),
                    ));
                }
            }
            let append = resp.status() == StatusCode::PARTIAL_CONTENT;
            if append {
                let start = resp
                    .headers()
                    .get(CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(content_range_start);
                if start != Some(have) {
                    return Err(LibraryError::new(
                        ErrorKind::Protocol,
                        "the server answered another range than asked",
                    ));
                }
            } else {
                have = 0;
                hasher = Sha256::new();
            }
            let mut out = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(part)
                .map_err(|e| io_err("write the file", e))?;
            out.set_len(have).map_err(|e| io_err("write the file", e))?;
            out.seek(SeekFrom::Start(have))
                .map_err(|e| io_err("write the file", e))?;
            progress(have);
            let mut body = resp.into_body();
            let mut last = std::time::Instant::now();
            loop {
                if cancel() {
                    return Err(LibraryError::new(ErrorKind::Cancelled, "cancelled"));
                }
                let frame = match tokio::time::timeout(STALL, body.frame()).await {
                    Err(_) => {
                        let _ = out.sync_all();
                        return Err(net(format!(
                            "{}: no data for {} s",
                            file.name,
                            STALL.as_secs()
                        )));
                    }
                    Ok(None) => break,
                    Ok(Some(Err(e))) => {
                        let _ = out.sync_all();
                        return Err(net(format!("{} stopped: {e}", file.name)));
                    }
                    Ok(Some(Ok(f))) => f,
                };
                let Some(d) = frame.data_ref() else { continue };
                if have + d.len() as u64 > file.size {
                    return Err(LibraryError::new(
                        ErrorKind::Mismatch,
                        format!("{} is larger than expected", file.name),
                    ));
                }
                out.write_all(d).map_err(|e| io_err("write the file", e))?;
                hasher.update(d);
                have += d.len() as u64;
                if last.elapsed() >= TICK {
                    last = std::time::Instant::now();
                    progress(have);
                }
            }
            out.sync_all().map_err(|e| io_err("write the file", e))?;
            if have != file.size {
                return Err(net(format!(
                    "{} ended early ({have} of {} bytes)",
                    file.name, file.size
                )));
            }
            progress(have);
            if hex(&hasher.finalize()) != file.sha256 {
                return Err(LibraryError::new(
                    ErrorKind::Mismatch,
                    format!(
                        "{} did not match its fingerprint, so it was deleted",
                        file.name
                    ),
                ));
            }
            Ok(())
        }))
    }

    /// `GET path`; at Hugging Face to where it redirects, within its own hosts.
    async fn get(
        &self,
        path: &str,
        extra: &[(hyper::header::HeaderName, &str)],
    ) -> Result<Response<Incoming>, LibraryError> {
        let Some(allowed) = self.hugging_face else {
            return self.get_from(&self.cfg, path, extra).await;
        };
        let (mut at, mut path) = (self.cfg.clone(), path.to_string());
        for _ in 0..8 {
            let resp = self.get_from(&at, &path, extra).await?;
            if !resp.status().is_redirection() {
                return Ok(resp);
            }
            let to: Uri = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .ok_or_else(|| net("Hugging Face redirected to no address"))?;
            if let Some(host) = to.host() {
                let tls = to.scheme_str() == Some("https");
                at.host = host.into();
                at.port = to.port_u16().unwrap_or(if tls { 443 } else { 80 });
                at.tls = tls;
                if !allowed(&at) {
                    return Err(net("redirected outside Hugging Face"));
                }
            }
            path = to.path_and_query().map_or("/", |p| p.as_str()).to_string();
        }
        Err(net("too many redirects"))
    }

    /// One `GET` on a fresh HTTP/1.1 connection (the downloads are few and
    /// large; no pooling).
    async fn get_from(
        &self,
        at: &ServerConfig,
        path: &str,
        extra: &[(hyper::header::HeaderName, &str)],
    ) -> Result<Response<Incoming>, LibraryError> {
        let timeout = Duration::from_millis(at.connect_timeout_ms.max(1000));
        let io = tokio::time::timeout(timeout, crate::conn::dial(at))
            .await
            .map_err(|_| {
                net(format!(
                    "{}: no connection within {} ms",
                    at.addr(),
                    timeout.as_millis()
                ))
            })??;
        let (mut send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io))
            .await
            .map_err(|e| net(format!("{}: {e}", at.addr())))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let mut req = Request::get(path);
        req = if self.hugging_face.is_some() && at.port == 443 {
            // A signed CDN address counts the host as a browser writes it.
            req.header(HOST, at.host.as_str())
        } else {
            req.header(HOST, at.addr())
        };
        if !self.user_agent.is_empty() {
            req = req.header(USER_AGENT, self.user_agent.as_str());
        }
        if !at.token.is_empty() {
            req = req.header(AUTHORIZATION, format!("Bearer {}", at.token));
        }
        for (k, v) in extra {
            req = req.header(k, *v);
        }
        let req = req
            .body(Empty::<Bytes>::new())
            .map_err(|_| LibraryError::new(ErrorKind::Auth, "the key has invalid characters"))?;
        tokio::time::timeout(HEAD_TIMEOUT, send.send_request(req))
            .await
            .map_err(|_| net(format!("{}: no answer", at.addr())))?
            .map_err(|e| net(format!("{}: {e}", at.addr())))
    }
}

/// `work`, or [`ErrorKind::Cancelled`] soon after `cancel` returns true, also
/// while the server says nothing. Already true: nothing is asked of it.
pub(crate) async fn unless<T>(
    cancel: &dyn Fn() -> bool,
    work: impl std::future::Future<Output = Result<T, LibraryError>>,
) -> Result<T, LibraryError> {
    let mut work = std::pin::pin!(work);
    loop {
        if cancel() {
            return Err(LibraryError::new(ErrorKind::Cancelled, "cancelled"));
        }
        if let Ok(done) = tokio::time::timeout(TICK, work.as_mut()).await {
            return done;
        }
    }
}

pub(crate) fn net(m: impl Into<String>) -> LibraryError {
    LibraryError::new(ErrorKind::Network, m)
}

pub(crate) fn io_err(what: &str, e: std::io::Error) -> LibraryError {
    LibraryError::new(ErrorKind::Io, format!("could not {what}: {e}"))
}

fn check_status(r: &Response<Incoming>) -> Result<(), LibraryError> {
    let s = r.status();
    match s.as_u16() {
        200 | 206 => Ok(()),
        401 | 403 => Err(LibraryError::new(
            ErrorKind::Auth,
            format!("the server refused the key (HTTP {})", s.as_u16()),
        )),
        404 => Err(LibraryError::new(
            ErrorKind::NotFound,
            "not on the server (any more): refresh the list",
        )),
        429 => {
            let v = r.headers().get(RETRY_AFTER).and_then(|v| v.to_str().ok());
            Err(BackendError::throttled(crate::conn::retry_after_s(v)).into())
        }
        503 => {
            let after = r
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("60");
            Err(LibraryError::new(
                ErrorKind::Unavailable,
                format!("the server is rechecking this file; try again in {after} s"),
            ))
        }
        _ => Err(LibraryError::new(
            ErrorKind::Protocol,
            format!("the server answered HTTP {}", s.as_u16()),
        )),
    }
}

/// `bytes <start>-<end>/<size>` → `start`.
fn content_range_start(v: &str) -> Option<u64> {
    v.trim()
        .strip_prefix("bytes ")?
        .split('-')
        .next()?
        .trim()
        .parse()
        .ok()
}

/// The server's list without the models whose `kind` is newer than this
/// app (D223): they can't be used here, and must not cost the others.
fn parse_list(body: &[u8]) -> serde_json::Result<ModelList> {
    #[derive(serde::Deserialize)]
    struct Raw {
        models: Vec<serde_json::Value>,
    }
    let known = |m: &serde_json::Value| {
        !m["kind"].is_string() || serde_json::from_value::<ModelKind>(m["kind"].clone()).is_ok()
    };
    let raw: Raw = serde_json::from_slice(body)?;
    let models = raw.models.into_iter().filter(known);
    Ok(ModelList {
        models: models
            .map(serde_json::from_value)
            .collect::<Result<_, _>>()?,
    })
}

pub(crate) fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// Bytes read (≤ `len`, less when the file is shorter) and the SHA-256
/// state over the first `len` bytes of `p`.
fn hash_prefix(
    p: &Path,
    len: u64,
    cancel: &dyn Fn() -> bool,
) -> Result<(u64, Sha256), LibraryError> {
    let mut f = std::fs::File::open(p).map_err(|e| io_err("read the file", e))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut left = len;
    while left > 0 {
        if cancel() {
            return Err(LibraryError::new(ErrorKind::Cancelled, "cancelled"));
        }
        let want = buf.len().min(left as usize);
        let n = f
            .read(&mut buf[..want])
            .map_err(|e| io_err("read the file", e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        left -= n as u64;
    }
    Ok((len - left, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_relative_and_safe() {
        for ok in ["ggml-base.bin", "sub/tokens.txt", "a/b/c/d/e.onnx"] {
            assert!(is_safe_file_name(ok), "{ok}");
        }
        for bad in [
            "",
            "/abs",
            "../x",
            "a/../b",
            "a//b",
            "a\\b",
            "c:x",
            ".hidden",
            "a/b/c/d/e/f",
        ] {
            assert!(!is_safe_file_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn content_range_parses_the_start() {
        assert_eq!(content_range_start("bytes 10-19/20"), Some(10));
        assert_eq!(content_range_start("bytes */20"), None);
        assert_eq!(content_range_start("items 1-2/3"), None);
    }

    #[test]
    fn a_model_of_an_unknown_kind_is_skipped_not_the_whole_list() {
        let list = |kind: &str| {
            format!(
                r#"{{"models":[{{"id":"a","title":"A","kind":"stt","files":[]}},
                   {{"id":"b","title":"B","kind":{kind},"files":[]}}]}}"#
            )
        };
        let ids = |s: &str| -> Vec<String> {
            let l = parse_list(s.as_bytes()).unwrap();
            l.models.into_iter().map(|m| m.id).collect()
        };
        assert_eq!(ids(&list(r#""from_the_future""#)), ["a"]);
        assert_eq!(ids(&list(r#""vad""#)), ["a", "b"]);
        // Anything else malformed still fails.
        assert!(parse_list(list("7").as_bytes()).is_err());
        assert!(parse_list(b"{}").is_err());
    }

    #[test]
    fn unsafe_models_are_dropped() {
        let f = |name: &str, sha: &str| LibraryFile {
            name: name.into(),
            size: 1,
            sha256: sha.into(),
        };
        let m = |id: &str, files: Vec<LibraryFile>| LibraryModel {
            id: id.into(),
            title: "t".into(),
            kind: murmur_protocol::library::ModelKind::Stt,
            language: None,
            catalogue_id: None,
            engine: None,
            files,
        };
        let good = "a".repeat(64);
        assert!(safe_model(&m("ok", vec![f("x.bin", &good)])));
        assert!(!safe_model(&m("..", vec![f("x.bin", &good)])));
        assert!(!safe_model(&m("ok", vec![f("../x.bin", &good)])));
        assert!(!safe_model(&m("ok", vec![f("x.bin", "AB")])));
        assert!(!safe_model(&m("ok", vec![])));
    }

    #[test]
    fn plaintext_to_a_public_host_is_allowed() {
        // D111: no cleartext rule; only a missing host is refused up front.
        for host in ["example.com", "203.0.113.5"] {
            let cfg = ServerConfig {
                host: host.into(),
                port: 8443,
                tls: false,
                ..Default::default()
            };
            assert!(LibraryClient::new(cfg, "t").is_ok(), "{host}");
        }
        let e = LibraryClient::new(ServerConfig::default(), "t")
            .err()
            .unwrap();
        assert_eq!(e.kind, ErrorKind::NotConfigured);
    }

    // ---- the pinned models from Hugging Face (D238) ----

    use std::sync::{Arc, Mutex};

    type Asked = Arc<Mutex<Vec<String>>>;

    /// Answers each connection's request with `answer(request head)` and closes it.
    fn serve(answer: impl Fn(&str) -> Vec<u8> + Send + 'static) -> (u16, Asked) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let asked = Asked::default();
        let log = asked.clone();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let (mut head, mut b) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") && matches!(c.read(&mut b), Ok(1)) {
                    head.push(b[0]);
                }
                let head = String::from_utf8(head).unwrap().to_ascii_lowercase();
                log.lock().unwrap().push(head.clone());
                let _ = c.write_all(&answer(&head));
            }
        });
        (port, asked)
    }

    fn http(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let mut r = format!("HTTP/1.1 {status}\r\n{headers}\r\n").into_bytes();
        r.extend_from_slice(body);
        r
    }

    /// The client with a stand-in on this machine for huggingface.co. The rest of
    /// its configuration stays, so a key in it would be seen in the requests.
    fn stand_in(port: u16) -> LibraryClient {
        let mut c = LibraryClient::hugging_face().unwrap();
        c.cfg.host = "127.0.0.1".into();
        c.cfg.port = port;
        c.cfg.tls = false;
        c.hugging_face = Some(|to| to.host == "127.0.0.1");
        c
    }

    fn pinned(body: &[u8]) -> ModelFile {
        ModelFile {
            name: "m.bin",
            url: "https://huggingface.co/r/resolve/c0/m.bin",
            size: body.len() as u64,
            sha256: Box::leak(hex(&Sha256::digest(body)).into_boxed_str()),
        }
    }

    fn body() -> Vec<u8> {
        (0..50_000u32).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn a_pinned_file_follows_the_redirect_and_goes_on_after_a_break() {
        let all = body();
        let (cdn, at_cdn) = serve({
            let all = all.clone();
            move |head| {
                let len = all.len();
                match head.split("range: bytes=").nth(1) {
                    None => {
                        // The connection breaks after 20 000 bytes.
                        let h = format!("content-length: {len}\r\netag: \"theirs\"\r\n");
                        http("200 OK", &h, &all[..20_000])
                    }
                    Some(r) => {
                        let from: usize = r.split('-').next().unwrap().parse().unwrap();
                        let h = format!(
                            "content-length: {}\r\ncontent-range: bytes {from}-{}/{len}\r\netag: \"theirs\"\r\n",
                            len - from,
                            len - 1
                        );
                        http("206 Partial Content", &h, &all[from..])
                    }
                }
            }
        });
        let (hub, at_hub) = serve(move |_| {
            let to =
                format!("location: http://127.0.0.1:{cdn}/signed?x=1&y=2\r\ncontent-length: 0\r\n");
            http("302 Found", &to, b"")
        });
        let dir = tempfile::tempdir().unwrap();
        let (dest, part) = (dir.path().join("m.bin"), dir.path().join("m.bin.part"));
        let (c, f) = (stand_in(hub), pinned(&all));
        let e = c
            .download_pinned(&f, &dest, &part, &mut |_| {}, &|| false)
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::Network, "{e}");
        assert!(!dest.exists());
        assert_eq!(std::fs::read(&part).unwrap(), &all[..20_000]);

        let mut seen = vec![];
        c.download_pinned(&f, &dest, &part, &mut |n| seen.push(n), &|| false)
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), all);
        assert!(!part.exists());
        assert_eq!((seen[0], *seen.last().unwrap()), (20_000, all.len() as u64));

        let (hub, cdn) = (at_hub.lock().unwrap(), at_cdn.lock().unwrap());
        assert!(
            hub[0].starts_with("get /r/resolve/c0/m.bin http/1.1"),
            "{}",
            hub[0]
        );
        assert!(
            cdn[1].starts_with("get /signed?x=1&y=2 http/1.1"),
            "{}",
            cdn[1]
        );
        assert!(cdn[1].contains("range: bytes=20000-"), "{}", cdn[1]);
        // Nothing about the app or the person, and no tag Hugging Face doesn't know.
        for r in hub.iter().chain(cdn.iter()) {
            for h in [
                "authorization",
                "user-agent",
                "if-range",
                "cookie",
                "murmur",
            ] {
                assert!(!r.contains(h), "{h}: {r}");
            }
        }
        // It is there: nobody is asked again.
        let n = hub.len();
        drop((hub, cdn));
        c.download_pinned(&f, &dest, &part, &mut |_| {}, &|| false)
            .unwrap();
        assert_eq!(at_hub.lock().unwrap().len(), n);
    }

    #[test]
    fn a_wrong_pinned_file_is_deleted() {
        let mut other = body();
        other[7] ^= 1;
        let (port, _) = serve(move |_| {
            let h = format!("content-length: {}\r\n", other.len());
            http("200 OK", &h, &other)
        });
        let dir = tempfile::tempdir().unwrap();
        let (dest, part) = (dir.path().join("m.bin"), dir.path().join("m.bin.part"));
        let e = stand_in(port)
            .download_pinned(&pinned(&body()), &dest, &part, &mut |_| {}, &|| false)
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::Mismatch, "{e}");
        assert!(!dest.exists() && !part.exists());
    }

    #[test]
    fn an_answer_that_is_not_the_file_leaves_nothing() {
        let long = |head: &str| {
            assert!(!head.contains("range:"));
            let all = [body(), vec![7; 10]].concat();
            http(
                "200 OK",
                &format!("content-length: {}\r\n", all.len()),
                &all,
            )
        };
        // The bytes are the right ones, so only the range can say it.
        let elsewhere = |range: &'static str| {
            move |head: &str| {
                assert!(head.contains("range: bytes=100-"), "{head}");
                let rest = &body()[100..];
                let h = format!("content-length: {}\r\n{range}", rest.len());
                http("206 Partial Content", &h, rest)
            }
        };
        let other = "content-range: bytes 0-49999/50000\r\n";
        for ((port, _), have, kind, why) in [
            (serve(long), 0, ErrorKind::Mismatch, "larger than expected"),
            (
                serve(elsewhere(other)),
                100,
                ErrorKind::Protocol,
                "another range",
            ),
            (
                serve(elsewhere("")),
                100,
                ErrorKind::Protocol,
                "another range",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (dest, part) = (dir.path().join("m.bin"), dir.path().join("m.bin.part"));
            std::fs::write(&part, &body()[..have]).unwrap();
            let e = stand_in(port)
                .download_pinned(&pinned(&body()), &dest, &part, &mut |_| {}, &|| false)
                .unwrap_err();
            assert_eq!(e.kind, kind, "{e}");
            assert!(e.message.contains(why), "{e}");
            assert!(!dest.exists() && !part.exists(), "{why}");
        }
    }

    /// A cancel with the last byte: the file is there whole, or not at all.
    #[test]
    fn a_cancel_as_the_file_completes_never_halves_it() {
        let (port, _) = serve(|_| {
            let all = body();
            http(
                "200 OK",
                &format!("content-length: {}\r\n", all.len()),
                &all,
            )
        });
        let dir = tempfile::tempdir().unwrap();
        let (dest, part) = (dir.path().join("m.bin"), dir.path().join("m.bin.part"));
        let stop = std::cell::Cell::new(false);
        let c = stand_in(port);
        let mut seen = |n| stop.set(n == body().len() as u64);
        let r = c.download_pinned(&pinned(&body()), &dest, &part, &mut seen, &|| stop.get());
        assert!(stop.get());
        assert_eq!(std::fs::read(&dest).ok(), r.is_ok().then(body), "{r:?}");
        // Checked again and cancelled: it stays.
        c.download_pinned(&pinned(&body()), &dest, &part, &mut |_| {}, &|| false)
            .unwrap();
        let r = c.download_pinned(&pinned(&body()), &dest, &part, &mut |_| {}, &|| true);
        assert_eq!(r.unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(std::fs::read(&dest).unwrap(), body());
    }

    #[test]
    fn a_refusal_or_a_stop_keeps_what_arrived() {
        let (busy, _) = serve(|_| http("503 Busy", "content-length: 0\r\n", b""));
        let (away, _) = serve(|_| {
            let to = "location: https://example.com/m.bin\r\ncontent-length: 0\r\n";
            http("302 Found", to, b"")
        });
        let dir = tempfile::tempdir().unwrap();
        let (dest, part) = (dir.path().join("m.bin"), dir.path().join("m.bin.part"));
        std::fs::write(&part, &body()[..100]).unwrap();
        for (port, stop, kind, why) in [
            (busy, false, ErrorKind::Network, "HTTP 503"),
            (away, false, ErrorKind::Network, "outside Hugging Face"),
            (busy, true, ErrorKind::Cancelled, "cancelled"),
        ] {
            let e = stand_in(port)
                .download_pinned(&pinned(&body()), &dest, &part, &mut |_| {}, &|| stop)
                .unwrap_err();
            assert_eq!(e.kind, kind, "{e}");
            assert!(e.message.contains(why), "{e}");
            assert_eq!(std::fs::metadata(&part).unwrap().len(), 100, "{why}");
        }
    }

    #[test]
    fn hugging_face_leads_only_to_its_own_hosts_encrypted() {
        let c = LibraryClient::hugging_face().unwrap();
        assert_eq!(
            (c.cfg.addr().as_str(), c.cfg.tls),
            ("huggingface.co:443", true)
        );
        let may = |host: &str, tls| {
            c.hugging_face.unwrap()(&ServerConfig {
                host: host.into(),
                tls,
                ..Default::default()
            })
        };
        assert!(may("huggingface.co", true) && may("us.aws.cdn.hf.co", true));
        assert!(!may("us.aws.cdn.hf.co", false));
        assert!(!may("hf.co.example.com", true) && !may("example.com", true));
    }
}
