//! The Local API's listener (D201): axum on 127.0.0.1 only, on its own
//! thread and tokio runtime. Routes: `GET /v1/models`,
//! `POST /v1/audio/transcriptions` (OpenAI multipart),
//! `POST /v1/murmur/dictate` ([`dictate`], D205), `GET /v1/realtime`
//! (WebSocket, [`realtime`], D204). No CORS headers, and
//! a Host other than `127.0.0.1:<port>` / `localhost:<port>` is refused
//! (DNS rebinding from a web page).

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};

use murmur_core::meeting::{Segment, Transcript};
use tokio::sync::mpsc::UnboundedReceiver;

pub mod realtime;

use super::{
    decode_audio, joined, parse_language, remove_discovery, speech_on, transcribe, verbose_json,
    write_discovery, ApiError, KeyStore, MAX_UPLOAD, RATE_PER_MIN,
};
use crate::core_api::CoreApi;
use crate::prefs::Prefs;

mod dictate;
pub use dictate::Dictate;

/// Builds the engine one job runs on: **its own** router with the
/// dictation's settings (as meetings do, D44). A router holds one session,
/// so sharing the dictation's would let a dictation started mid-job swap
/// speech between the user and the calling app.
pub type EngineFactory = Arc<dyn Fn() -> Result<Arc<dyn CoreApi>, String> + Send + Sync>;

/// What the listener serves from: the job engine, prefs and keys.
pub struct Shared {
    pub engine: EngineFactory,
    pub prefs: Arc<RwLock<Prefs>>,
    pub keys: Arc<Mutex<KeyStore>>,
    /// Set while the user dictates: a job waits before each chunk (as
    /// meetings do), so a long file never competes with them for the CPU.
    pub dictating: Arc<AtomicBool>,
    /// `POST /v1/murmur/dictate`: the dictation controller's door.
    pub dictate: Dictate,
    /// How long a realtime socket may last.
    pub realtime: realtime::Limits,
}

struct Ctx {
    shared: Arc<Shared>,
    port: u16,
    /// One job at a time across all apps.
    busy: AtomicBool,
    /// Per key id: the current minute's start and its requests.
    rate: Mutex<HashMap<String, (Instant, u32)>>,
}

/// A running listener; dropping it stops it (a job in flight finishes).
pub struct Server {
    port: u16,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Server {
    /// Listen on `127.0.0.1:port` (0 = any free port, for tests).
    pub fn start(shared: Arc<Shared>, port: u16) -> Result<Server, String> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        // A listener just stopped (off then on) closes within moments.
        let mut tries = 0;
        let std = loop {
            match TcpListener::bind(addr) {
                Ok(l) => break l,
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && tries < 20 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(format!("Port {port} is not free: {e}")),
            }
        };
        std.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = std.local_addr().map_err(|e| e.to_string())?.port();
        let ctx = Arc::new(Ctx {
            shared,
            port,
            busy: AtomicBool::new(false),
            rate: Mutex::new(HashMap::new()),
        });
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name("murmur-local-api".into())
            .spawn(move || {
                rt.block_on(async move {
                    let Ok(listener) = tokio::net::TcpListener::from_std(std) else {
                        return;
                    };
                    let _ = axum::serve(listener, app(ctx))
                        .with_graceful_shutdown(async {
                            let _ = rx.await;
                        })
                        .await;
                });
            })
            .map_err(|e| e.to_string())?;
        Ok(Server {
            port,
            stop: Some(tx),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
    }
}

/// Keeps the listener in step with `prefs.local_api` and `api.json` with
/// the listener (the Apps page and app start call [`Control::apply`]).
pub struct Control {
    shared: Arc<Shared>,
    discovery: PathBuf,
    server: Mutex<Option<Server>>,
}

impl Control {
    pub fn new(shared: Arc<Shared>, discovery: PathBuf) -> Self {
        Control {
            shared,
            discovery,
            server: Mutex::new(None),
        }
    }

    /// Start, move or stop the listener to match the saved switch and port.
    pub fn apply(&self) -> Result<(), String> {
        let want = self.shared.prefs.read().unwrap().local_api.clone();
        let mut g = self.server.lock().unwrap();
        if !want.on {
            *g = None;
            // Also a file a crash or an older run left behind.
            remove_discovery(&self.discovery);
            return Ok(());
        }
        if g.as_ref().map(Server::port) == Some(want.port) {
            return Ok(());
        }
        // The old listener goes first: the new one may want its port.
        *g = None;
        remove_discovery(&self.discovery);
        let s = Server::start(self.shared.clone(), want.port)?;
        write_discovery(&self.discovery, s.port()).map_err(|e| e.to_string())?;
        *g = Some(s);
        Ok(())
    }

    /// The port it listens on (`None` = off).
    pub fn port(&self) -> Option<u16> {
        self.server.lock().unwrap().as_ref().map(Server::port)
    }
}

fn app(ctx: Arc<Ctx>) -> axum::Router {
    axum::Router::new()
        .route("/v1/models", get(models))
        .route("/v1/audio/transcriptions", post(transcriptions))
        .route("/v1/murmur/dictate", post(dictate::dictate))
        .route("/v1/realtime", get(realtime::socket))
        .fallback(|| async { error(ApiError::new(404, "not_found", "No such endpoint")) })
        .with_state(ctx)
}

/// axum's `Json` needs a crate the lockfile lacks; this is all it would do.
fn json(status: StatusCode, v: serde_json::Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        v.to_string(),
    )
        .into_response()
}

fn error(e: ApiError) -> Response {
    let status = StatusCode::from_u16(e.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut r = json(status, e.body());
    let retry = match e.code {
        "rate_limited" => Some("60"),
        "busy" => Some("2"),
        _ => None,
    };
    if let Some(s) = retry {
        r.headers_mut()
            .insert(header::RETRY_AFTER, header::HeaderValue::from_static(s));
    }
    r
}

/// Host check, the switch, the key and its rate: every route's gate.
/// Returns the key's id.
fn admit(ctx: &Ctx, headers: &HeaderMap) -> Result<String, ApiError> {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let p = ctx.port;
    let host = host.to_ascii_lowercase();
    if host != format!("127.0.0.1:{p}") && host != format!("localhost:{p}") {
        return Err(ApiError::new(
            400,
            "bad_request",
            format!("Host must be 127.0.0.1:{p} or localhost:{p}"),
        ));
    }
    if !ctx.shared.prefs.read().unwrap().local_api.on {
        return Err(ApiError::new(
            503,
            "api_off",
            "The local API is off in Murmur",
        ));
    }
    let key = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .map(str::trim)
        .unwrap_or("");
    let (id, save) = (!key.is_empty())
        .then(|| {
            ctx.shared
                .keys
                .lock()
                .unwrap()
                .verify(key, crate::history::now_ms())
        })
        .flatten()
        .ok_or_else(|| {
            ApiError::new(
                401,
                "invalid_api_key",
                "Missing or wrong key: make one in Murmur › Settings › Apps",
            )
        })?;
    if save {
        let keys = ctx.shared.keys.clone();
        tokio::task::spawn_blocking(move || KeyStore::save_used(&keys));
    }
    let mut rate = ctx.rate.lock().unwrap();
    let now = Instant::now();
    let slot = rate.entry(id.clone()).or_insert((now, 0));
    if now.duration_since(slot.0) >= Duration::from_secs(60) {
        *slot = (now, 0);
    }
    slot.1 += 1;
    if slot.1 > RATE_PER_MIN {
        return Err(ApiError::new(
            429,
            "rate_limited",
            format!("At most {RATE_PER_MIN} requests a minute per key"),
        ));
    }
    Ok(id)
}

async fn models(State(ctx): State<Arc<Ctx>>, headers: HeaderMap) -> Response {
    if let Err(e) = admit(&ctx, &headers) {
        return error(e);
    }
    json(
        StatusCode::OK,
        serde_json::json!({
            "object": "list",
            "data": [{ "id": "murmur", "object": "model", "created": 0, "owned_by": "murmur" }]
        }),
    )
}

/// The one job slot: clears the busy flag when the job ends, however it
/// ends (it travels into the blocking tasks, so a dropped request can't
/// free it while they still run).
struct Busy(Arc<Ctx>);

impl Busy {
    fn take(ctx: &Arc<Ctx>) -> Result<Busy, ApiError> {
        ctx.busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| Busy(ctx.clone()))
            .map_err(|_| ApiError::new(503, "busy", "Murmur is busy; try again in a moment"))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::SeqCst);
    }
}

async fn transcriptions(State(ctx): State<Arc<Ctx>>, headers: HeaderMap, body: Body) -> Response {
    let (up, mut rx) = match start_job(ctx, &headers, body).await {
        Ok(j) => j,
        Err(e) => return error(e),
    };
    if up.stream {
        return sse(rx);
    }
    // Dropping `rx` (the caller hung up) stops the job at the next chunk.
    let t = loop {
        match rx.recv().await {
            Some(Msg::Done(r)) => break r,
            Some(Msg::Segment(_)) => {}
            None => break Err(stopped()),
        }
    };
    match (t, up.format) {
        (Err(e), _) => error(e),
        (Ok(t), Reply::Text) => (
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            joined(&t),
        )
            .into_response(),
        (Ok(t), Reply::Json) => json(StatusCode::OK, serde_json::json!({ "text": joined(&t) })),
        (Ok(t), Reply::Verbose) => json(StatusCode::OK, verbose_json(&t, up.language.as_deref())),
    }
}

fn stopped() -> ApiError {
    ApiError::new(500, "server_error", "The job stopped")
}

/// What a job sends while it runs: each chunk's segment, then the end.
enum Msg {
    Segment(Segment),
    Done(Result<Transcript, ApiError>),
}

/// OpenAI's transcription stream: a `transcript.text.delta` per chunk as
/// soon as it is ready, then `transcript.text.done` with the whole text
/// (or an `error` event when the job fails part-way). A `: ping` comment
/// every 10 s keeps idle connections open while a chunk runs.
fn sse(rx: UnboundedReceiver<Msg>) -> Response {
    let events = futures_util::stream::unfold((Some(rx), true), |(rx, first)| async move {
        let mut rx = rx?;
        let (ev, more) = match rx.recv().await {
            Some(Msg::Segment(s)) => {
                let delta = if first {
                    s.text
                } else {
                    format!(" {}", s.text)
                };
                let ev = serde_json::json!({ "type": "transcript.text.delta", "delta": delta });
                (ev, true)
            }
            Some(Msg::Done(Ok(t))) => {
                let ev = serde_json::json!({ "type": "transcript.text.done", "text": joined(&t) });
                (ev, false)
            }
            Some(Msg::Done(Err(e))) => (error_event(e), false),
            // The job ended without a result (it panicked).
            None => (error_event(stopped()), false),
        };
        let next = more.then_some(rx);
        Some((
            Ok::<_, Infallible>(Event::default().data(ev.to_string())),
            (next, false),
        ))
    });
    Sse::new(events)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(10))
                .text("ping"),
        )
        .into_response()
}

fn error_event(e: ApiError) -> serde_json::Value {
    let mut b = e.body();
    b["type"] = "error".into();
    b
}

/// Checks the request, takes the one job slot and starts the job; its
/// segments and result come on the receiver.
async fn start_job(
    ctx: Arc<Ctx>,
    headers: &HeaderMap,
    body: Body,
) -> Result<(Upload, UnboundedReceiver<Msg>), ApiError> {
    admit(&ctx, headers)?;
    let too_large = || ApiError::new(400, "too_large", "The file is over 25 MB");
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    // The form's own headers and fields ride on top of the file.
    let limit = MAX_UPLOAD + 64 * 1024;
    if declared.is_some_and(|n| n > limit) {
        return Err(too_large());
    }
    let ctype = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = axum::body::to_bytes(body, limit)
        .await
        .map_err(|_| too_large())?;
    // One job at a time, taken before decoding: parallel uploads must not
    // each decode up to 2 h of audio. A dictation meanwhile runs on its own
    // router.
    let busy = Busy::take(&ctx)?;
    let (up, busy) = tokio::task::spawn_blocking(move || (parse_upload(&ctype, &bytes), busy))
        .await
        .map_err(|_| stopped())?;
    let mut up = up?;
    // Checked before answering, so a stream starts only with an engine.
    let prefs = ctx.shared.prefs.read().unwrap().clone();
    speech_on(&prefs)?;
    let factory = ctx.shared.engine.clone();
    let core = tokio::task::spawn_blocking(move || factory())
        .await
        .map_err(|_| stopped())?
        .map_err(|m| ApiError::new(502, "engine_failed", m))?;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let pcm = std::mem::take(&mut up.pcm);
    let (language, prompt) = (up.language.clone(), up.prompt.clone());
    let dictating = ctx.shared.dictating.clone();
    tokio::task::spawn_blocking(move || {
        let r = {
            // Freed before the result goes out, so the caller's next
            // request is never busy.
            let _busy = busy;
            transcribe(
                core,
                dictating,
                &prefs,
                &pcm,
                language.as_deref(),
                prompt.as_deref(),
                // A caller that hung up dropped `rx`.
                |s| match s {
                    Some(s) => tx.send(Msg::Segment(s.clone())).is_ok(),
                    None => !tx.is_closed(),
                },
            )
        };
        let _ = tx.send(Msg::Done(r));
    });
    Ok((up, rx))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reply {
    Json,
    Text,
    Verbose,
}

struct Upload {
    pcm: Vec<i16>,
    language: Option<String>,
    prompt: Option<String>,
    format: Reply,
    stream: bool,
}

/// The form's fields and its audio, decoded (blocking: up to 25 MB).
fn parse_upload(ctype: &str, bytes: &[u8]) -> Result<Upload, ApiError> {
    let form = multipart(ctype, bytes).ok_or_else(|| {
        ApiError::new(
            400,
            "bad_request",
            "Send multipart/form-data with a file field",
        )
    })?;
    let field = |n: &str| {
        form.iter()
            .find(|(k, _)| k == n)
            .map(|(_, v)| String::from_utf8_lossy(v).trim().to_string())
    };
    let format = match field("response_format").as_deref() {
        None | Some("") | Some("json") => Reply::Json,
        Some("text") => Reply::Text,
        Some("verbose_json") => Reply::Verbose,
        Some(_) => {
            return Err(ApiError::new(
                400,
                "bad_request",
                "response_format must be json, text or verbose_json",
            ))
        }
    };
    let stream = field("stream").is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1");
    if stream && format != Reply::Json {
        return Err(ApiError::new(
            400,
            "bad_request",
            "stream=true needs response_format json",
        ));
    }
    let language = parse_language(&field("language").unwrap_or_default())?;
    let prompt = field("prompt").filter(|p| !p.is_empty());
    let file = form
        .iter()
        .find(|(k, _)| k == "file")
        .map(|(_, v)| v.as_slice())
        .ok_or_else(|| ApiError::new(400, "bad_request", "The file field is missing"))?;
    if file.len() > MAX_UPLOAD {
        return Err(ApiError::new(400, "too_large", "The file is over 25 MB"));
    }
    // `model` and every other OpenAI field are accepted and ignored.
    Ok(Upload {
        pcm: decode_audio(file)?,
        language,
        prompt,
        format,
        stream,
    })
}

/// A `multipart/form-data` body as (field name, bytes) pairs; `None` when
/// it isn't one.
fn multipart(ctype: &str, body: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let (kind, params) = ctype.split_once(';')?;
    if !kind.trim().eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    let boundary = params.split(';').find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim()
            .eq_ignore_ascii_case("boundary")
            .then(|| v.trim().trim_matches('"').to_string())
    })?;
    // RFC 2046: 1-70 characters.
    if boundary.is_empty() || boundary.len() > 70 {
        return None;
    }
    let delim = format!("--{boundary}").into_bytes();
    let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
    let mut rest = &body[find(body, &delim)? + delim.len()..];
    let mut out = Vec::new();
    loop {
        if rest.starts_with(b"--") {
            return Some(out);
        }
        rest = rest.strip_prefix(b"\r\n")?;
        let head_end = find(rest, b"\r\n\r\n")?;
        let head = std::str::from_utf8(&rest[..head_end]).ok()?;
        let content = &rest[head_end + 4..];
        let mut end_delim = b"\r\n".to_vec();
        end_delim.extend_from_slice(&delim);
        let end = find(content, &end_delim)?;
        let name = head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if !k.trim().eq_ignore_ascii_case("content-disposition") {
                return None;
            }
            v.split(';').find_map(|p| {
                let (k, v) = p.trim().split_once('=')?;
                (k == "name").then(|| v.trim_matches('"').to_string())
            })
        })?;
        out.push((name, content[..end].to_vec()));
        rest = &content[end + end_delim.len()..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_reads_fields_and_a_binary_file() {
        let body = b"--XyZ\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-1\r\n--XyZ\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nRI\r\nFF\r\n--XyZ--\r\n";
        let f = multipart("multipart/form-data; boundary=\"XyZ\"", body).unwrap();
        assert_eq!(f[0], ("model".into(), b"whisper-1".to_vec()));
        assert_eq!(f[1], ("file".into(), b"RI\r\nFF".to_vec()));
        assert!(multipart("application/json", body).is_none());
        assert!(multipart("multipart/form-data; boundary=XyZ", b"garbage").is_none());
    }
}
