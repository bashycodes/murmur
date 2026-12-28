//! `RemoteBackend`: the `murmur_router::Backend` that streams a session to a
//! self-hosted `murmur-server` over WebSocket (protocol: `docs/protocol.md`).
//!
//! This crate is the only client-side network code. Client-only builds do
//! not link it; hybrid / server-only builds pass [`factory`] to
//! `murmur_router::Router::new`.
//!
//! Threading: each backend owns a small tokio runtime (one worker). The
//! sync `Backend` methods talk to per-connection reader/writer tasks through
//! a bounded channel (writer, 64 frames) and a mutex + condvar (reader
//! state), so `push_audio` never blocks.

pub mod admin;
mod conn;
mod doc_cache;
#[cfg(feature = "library")]
pub mod library;
pub mod org_connect;
pub mod org_setup;
pub mod plugins;
pub mod team_dict;
#[cfg(feature = "tls")]
mod tls;
#[cfg(all(feature = "library", feature = "tls"))]
pub mod updates;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use murmur_core::cleanup::CleanRequest;
use murmur_core::config::{AppCategory, FieldContext, SessionConfig, Style};
use murmur_core::{CommitResult, RouteInfo};
use murmur_protocol::{code, encode_pcm, ClientMsg, MAX_FRAME_BYTES};
use murmur_router::{
    Backend, BackendError, EngineKind, Failure, HealthReport, RemoteFactory, Rtt, ServerConfig,
    StartInfo,
};

use conn::{Conn, Outgoing};

/// Writer queue bound: 64 × 100 ms frames ≈ 6.4 s of backlog.
pub const WRITER_QUEUE: usize = 64;

/// The TLS error of a server that isn't the pinned one.
pub(crate) const PIN_MISMATCH: &str =
    "the certificate does not match the pinned SHA-256 (tls_pin_sha256)";

/// The factory the router needs: one `RemoteBackend` per server config.
/// `client` names this app in `hello` (e.g. `"murmur-windows 0.2.0"`).
pub fn factory(client: &str) -> RemoteFactory {
    let client = client.to_string();
    Box::new(move |cfg: &ServerConfig| {
        Arc::new(RemoteBackend::new(cfg.clone(), &client)) as Arc<dyn Backend>
    })
}

pub struct RemoteBackend {
    inner: Arc<Inner>,
}

struct Session {
    sid: u64,
    conn: Arc<Conn>,
    /// Local failure (writer queue full, send error).
    failed: Option<BackendError>,
}

/// `(sid, connection, cancelled)` of the commit being awaited.
type Committing = (u64, Arc<Conn>, Arc<AtomicBool>);

struct Inner {
    cfg: ServerConfig,
    client: String,
    rt: Option<tokio::runtime::Runtime>,
    conn: Mutex<Option<Arc<Conn>>>,
    session: Mutex<Option<Session>>,
    /// The session whose commit is being awaited (`cancel` reaches it) and
    /// whether it was cancelled.
    committing: Mutex<Option<Committing>>,
    next_sid: AtomicU64,
    /// D36 `clean` request ids.
    next_clean: AtomicU64,
    /// The `hello_ok` of the last connection (D36 feature check).
    hello: Mutex<Option<murmur_protocol::HelloOk>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(c) = self.conn.lock().unwrap().take() {
            c.close();
        }
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

impl RemoteBackend {
    pub fn new(cfg: ServerConfig, client: &str) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("murmur-remote")
            .enable_all()
            .build()
            .expect("tokio runtime");
        Self {
            inner: Arc::new(Inner {
                cfg,
                client: client.into(),
                rt: Some(rt),
                conn: Mutex::new(None),
                session: Mutex::new(None),
                committing: Mutex::new(None),
                next_sid: AtomicU64::new(1),
                next_clean: AtomicU64::new(1),
                hello: Mutex::new(None),
            }),
        }
    }

    fn rt(&self) -> &tokio::runtime::Runtime {
        self.inner.rt.as_ref().expect("runtime alive")
    }

    fn connect_new(&self) -> Result<Arc<Conn>, BackendError> {
        check_address(&self.inner.cfg)?;
        let cfg = self.inner.cfg.clone();
        let client = self.inner.client.clone();
        let timeout = Duration::from_millis(cfg.connect_timeout_ms);
        let rt = self.rt();
        rt.block_on(async move {
            match tokio::time::timeout(timeout, conn::connect(&cfg, &client)).await {
                Ok(r) => r,
                Err(_) => Err(BackendError::new(
                    Failure::ConnectFailed,
                    format!("no handshake within {} ms", cfg.connect_timeout_ms),
                )),
            }
        })
    }

    /// The warm connection if it is still usable, else a new one.
    fn connection(&self) -> Result<Arc<Conn>, BackendError> {
        let mut g = self.inner.conn.lock().unwrap();
        if let Some(c) = g.as_ref() {
            if c.usable() {
                return Ok(c.clone());
            }
            c.close();
        }
        let c = self.connect_new()?;
        *self.inner.hello.lock().unwrap() = Some(c.hello().clone());
        *g = Some(c.clone());
        Ok(c)
    }

    fn send_ctl(conn: &Conn, m: &ClientMsg) -> bool {
        conn.try_send(Outgoing::Text(m.to_json()))
    }

    fn route(&self, conn: &Conn, queue_ms: Option<u32>) -> RouteInfo {
        RouteInfo {
            engine: EngineKind::Remote.as_str().into(),
            server: Some(self.inner.cfg.addr()),
            rtt_ms: Some(conn.rtt_ms()),
            queue_ms,
            server_core: Some(conn.hello().core.clone()),
            ..Default::default()
        }
    }
}

impl Backend for RemoteBackend {
    fn kind(&self) -> EngineKind {
        EngineKind::Remote
    }

    fn ready(&self) -> bool {
        self.inner.cfg.is_configured()
    }

    fn start_session(&self, cfg: &SessionConfig) -> Result<StartInfo, BackendError> {
        self.cancel();
        let start = |conn: &Arc<Conn>, sid: u64| {
            conn.begin_session(sid);
            Self::send_ctl(
                conn,
                &ClientMsg::Start {
                    sid,
                    config: cfg.clone(),
                },
            )
        };
        let sid = self.inner.next_sid.fetch_add(1, Ordering::Relaxed);
        let mut conn = self.connection()?;
        if !start(&conn, sid) {
            // The warm connection died between the check and the send.
            conn.close();
            *self.inner.conn.lock().unwrap() = None;
            conn = self.connection()?;
            if !start(&conn, sid) {
                return Err(BackendError::new(
                    Failure::ConnectFailed,
                    "connection closed at start",
                ));
            }
        }
        *self.inner.session.lock().unwrap() = Some(Session {
            sid,
            conn,
            failed: None,
        });
        // Pipelined: `started` is not awaited (§1.3); a queued/busy answer
        // shows up in `session_failure`.
        Ok(StartInfo::default())
    }

    fn push_audio(&self, pcm: &[i16]) -> bool {
        let mut g = self.inner.session.lock().unwrap();
        let Some(s) = g.as_mut() else { return false };
        if s.failed.is_some() {
            return false;
        }
        for chunk in pcm.chunks(MAX_FRAME_BYTES / 2) {
            if !s.conn.try_send(Outgoing::Audio(encode_pcm(chunk))) {
                // A closed connection says itself why (`session_failure`).
                if !s.conn.is_closed() {
                    let why = "writer queue full";
                    s.failed = Some(BackendError::new(Failure::Disconnected, why));
                }
                return false;
            }
        }
        true
    }

    fn set_context(&self, ctx: &FieldContext) {
        let g = self.inner.session.lock().unwrap();
        if let Some(s) = g.as_ref() {
            let mut ctx = ctx.clone();
            if !has_code(s.conn.hello()) {
                ctx.app_category = without_code(ctx.app_category);
            }
            Self::send_ctl(&s.conn, &ClientMsg::Context { sid: s.sid, ctx });
        }
    }

    fn partial(&self) -> Option<String> {
        let g = self.inner.session.lock().unwrap();
        let s = g.as_ref()?;
        s.conn.partial(s.sid)
    }

    fn commit(&self, deadline: Instant) -> Result<CommitResult, BackendError> {
        let Some(s) = self.inner.session.lock().unwrap().take() else {
            return Err(BackendError::new(Failure::Error, "no active session"));
        };
        if let Some(e) = s.failed {
            return Err(e);
        }
        // A closed connection says itself why (`wait_result`).
        if !Self::send_ctl(&s.conn, &ClientMsg::Commit { sid: s.sid }) && !s.conn.is_closed() {
            return Err(BackendError::new(
                Failure::Disconnected,
                "writer queue full at commit",
            ));
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        *self.inner.committing.lock().unwrap() = Some((s.sid, s.conn.clone(), cancelled.clone()));
        let out = s.conn.wait_result(s.sid, deadline);
        *self.inner.committing.lock().unwrap() = None;
        s.conn.end_session();
        if cancelled.load(Ordering::SeqCst) {
            return Err(BackendError::new(Failure::Error, "cancelled"));
        }
        match out {
            Ok((mut r, t)) => {
                r.route = Some(self.route(&s.conn, Some(t.queue_ms.min(u32::MAX as u64) as u32)));
                Ok(r)
            }
            Err(e) => {
                if matches!(e.kind, Failure::Timeout | Failure::Busy) {
                    // Free the server worker (or leave its queue).
                    Self::send_ctl(&s.conn, &ClientMsg::Cancel { sid: s.sid });
                }
                Err(e)
            }
        }
    }

    /// Cancels the open session, or (none open) the commit being awaited:
    /// the server is sent `cancel` (frees its worker) and `commit` stops
    /// waiting at once with an error.
    fn cancel(&self) {
        if let Some(s) = self.inner.session.lock().unwrap().take() {
            Self::send_ctl(&s.conn, &ClientMsg::Cancel { sid: s.sid });
            s.conn.end_session();
        } else if let Some((sid, conn, cancelled)) = self.inner.committing.lock().unwrap().as_ref()
        {
            cancelled.store(true, Ordering::SeqCst);
            Self::send_ctl(conn, &ClientMsg::Cancel { sid: *sid });
            conn.end_session();
        }
    }

    fn probe(&self) -> HealthReport {
        let t0 = Instant::now();
        let conn = match self.connect_new() {
            Ok(c) => c,
            Err(e) => {
                let mut h = HealthReport::failed(EngineKind::Remote, &e);
                h.server = Some(self.inner.cfg.addr());
                return h;
            }
        };
        let deadline = t0 + Duration::from_millis(self.inner.cfg.connect_timeout_ms.max(500) * 3);
        let mut rtts = vec![conn.rtt_ms()];
        for n in 1..=3u64 {
            let sent = Instant::now();
            if !Self::send_ctl(&conn, &ClientMsg::Ping { n }) {
                break;
            }
            match conn.wait_pong(n, deadline) {
                Some(_) => rtts.push(sent.elapsed().as_millis() as u32),
                None => break,
            }
        }
        conn.close();
        let hello = conn.hello().clone();
        *self.inner.hello.lock().unwrap() = Some(hello.clone());
        let mut sorted = rtts.clone();
        sorted.sort_unstable();
        if rtts.len() < 4 {
            let e = BackendError::new(Failure::Timeout, "no pong from the server");
            let mut h = HealthReport::failed(EngineKind::Remote, &e);
            h.server = Some(self.inner.cfg.addr());
            return h;
        }
        let busy = conn.last_busy().unwrap_or(hello.busy);
        HealthReport {
            server: Some(self.inner.cfg.addr()),
            rtt_ms: Some(Rtt {
                min: sorted[0],
                median: sorted[sorted.len() / 2],
                max: *sorted.last().unwrap(),
            }),
            busy: Some(busy),
            ..HealthReport::from_hello(hello)
        }
    }

    /// D24 pre-warm: open (or keep) the warm connection, no session. A kept
    /// one must answer a ping: a server that is gone leaves it looking open.
    /// Under a dictation or a cleanup the ping says nothing (`Error`): they
    /// find out themselves.
    fn warm(&self) -> Result<(), BackendError> {
        let kept = self.inner.conn.lock().unwrap().clone();
        if let Some(c) = kept.filter(|c| c.usable()) {
            let sessions = c.sessions();
            let n = self.inner.next_sid.fetch_add(1, Ordering::Relaxed);
            let wait = Duration::from_millis(self.inner.cfg.connect_timeout_ms);
            let answered = Self::send_ctl(&c, &ClientMsg::Ping { n })
                && c.wait_pong(n, Instant::now() + wait).is_some();
            if answered {
                return Ok(());
            }
            if !c.close_unused(sessions) {
                return Err(BackendError::new(Failure::Error, "connection in use"));
            }
        }
        self.connection().map(|_| ())
    }

    fn server_hello(&self) -> Option<murmur_protocol::HelloOk> {
        self.inner.hello.lock().unwrap().clone()
    }

    /// D36: on the warm connection (independent of a session on it).
    fn clean_text(
        &self,
        req: &murmur_core::cleanup::CleanRequest,
        deadline: Instant,
    ) -> Result<murmur_protocol::Cleaned, BackendError> {
        let conn = self.connection()?;
        if let Some(error) = clean_refusal(conn.hello(), req) {
            return Ok(murmur_protocol::Cleaned {
                error: Some(error.into()),
                ..Default::default()
            });
        }
        let id = self.inner.next_clean.fetch_add(1, Ordering::Relaxed);
        if has_code(conn.hello()) {
            return conn.clean(id, req, deadline);
        }
        conn.clean(id, &for_server_without_code(req), deadline)
    }

    fn session_failure(&self) -> Option<BackendError> {
        let g = self.inner.session.lock().unwrap();
        let s = g.as_ref()?;
        if let Some(e) = &s.failed {
            return Some(e.clone());
        }
        s.conn.session_failure(
            s.sid,
            Duration::from_millis(self.inner.cfg.connect_timeout_ms),
        )
    }
}

/// Why a `clean` request is not sent to a server with this hello:
/// `no_llm` (no `clean` feature), `no_summary` (a meeting task, D53, to a
/// server without the `summary` feature, which would clean the text
/// instead), `no_question` (a question about a meeting, D229, without the
/// `meeting_question` feature), `no_translate` (the same for a translation,
/// D90, without the `translate` feature), or `None` = send it.
pub(crate) fn clean_refusal(
    hello: &murmur_protocol::HelloOk,
    req: &murmur_core::cleanup::CleanRequest,
) -> Option<&'static str> {
    let has = |f: &str| hello.features.iter().any(|x| x == f);
    if !has(murmur_protocol::FEATURE_CLEAN) {
        Some("no_llm")
    } else if req.task == murmur_core::cleanup::CleanTask::Translate {
        (!has(murmur_protocol::FEATURE_TRANSLATE)).then_some("no_translate")
    } else if req.task.is_question() {
        (!has(murmur_protocol::FEATURE_MEETING_QUESTION)).then_some("no_question")
    } else if !req.task.is_cleanup() && !has(murmur_protocol::FEATURE_SUMMARY) {
        Some("no_summary")
    } else {
        None
    }
}

/// D134: the server reads the Code style group's category and style.
fn has_code(hello: &murmur_protocol::HelloOk) -> bool {
    hello
        .features
        .iter()
        .any(|f| f == murmur_protocol::FEATURE_CODE)
}

/// For a server without [`murmur_protocol::FEATURE_CODE`], which rejects
/// `code`: the category as before D134 (Terminal / AiPrompt kept).
fn without_code(c: AppCategory) -> AppCategory {
    match c {
        AppCategory::Code => AppCategory::Other,
        c => c,
    }
}

/// `req` as a server without [`murmur_protocol::FEATURE_CODE`] reads it.
fn for_server_without_code(req: &CleanRequest) -> CleanRequest {
    let mut r = req.clone();
    r.ctx.app_category = without_code(r.ctx.app_category);
    if r.style == Style::Code {
        r.style = Style::Default;
    }
    r
}

/// The checks before any socket exists: a host is set, and TLS is
/// available when asked for. Plain `ws://` goes to any address (D111).
pub(crate) fn check_address(c: &ServerConfig) -> Result<(), BackendError> {
    if !c.is_configured() {
        return Err(BackendError::new(
            Failure::ServerNotConfigured,
            "no server host set",
        ));
    }
    #[cfg(not(feature = "tls"))]
    if c.tls {
        return Err(BackendError::new(
            Failure::ConnectFailed,
            "TLS requested but this build has no TLS support",
        ));
    }
    Ok(())
}

/// Map a server `error` code to the router's failure kinds.
pub(crate) fn failure_for_code(c: &str) -> Failure {
    match c {
        code::BUSY => Failure::Busy,
        code::UNAUTHORIZED => Failure::AuthFailed,
        code::PROTO_MISMATCH => Failure::ProtoMismatch,
        _ => Failure::Disconnected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use murmur_core::cleanup::CleanRequest;
    use murmur_core::cleanup::CleanTask;

    fn hello(features: &[&str]) -> murmur_protocol::HelloOk {
        murmur_protocol::HelloOk {
            features: features.iter().map(|f| f.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn meeting_tasks_need_the_summary_feature() {
        let clean = CleanRequest::default();
        let notes = CleanRequest {
            task: CleanTask::MeetingNotes,
            ..Default::default()
        };
        let (c, s) = (
            murmur_protocol::FEATURE_CLEAN,
            murmur_protocol::FEATURE_SUMMARY,
        );
        assert_eq!(clean_refusal(&hello(&[]), &clean), Some("no_llm"));
        assert_eq!(clean_refusal(&hello(&[]), &notes), Some("no_llm"));
        // An older server: cleans, but would clean a meeting task too.
        assert_eq!(clean_refusal(&hello(&[c]), &clean), None);
        assert_eq!(clean_refusal(&hello(&[c]), &notes), Some("no_summary"));
        assert_eq!(clean_refusal(&hello(&[c, s]), &notes), None);
    }

    #[test]
    fn a_question_needs_its_own_feature() {
        let (c, s, q) = (
            murmur_protocol::FEATURE_CLEAN,
            murmur_protocol::FEATURE_SUMMARY,
            murmur_protocol::FEATURE_MEETING_QUESTION,
        );
        for task in [CleanTask::QuestionNotes, CleanTask::MeetingQuestion] {
            let ask = CleanRequest {
                task,
                question: Some("When is the review?".into()),
                ..Default::default()
            };
            assert_eq!(clean_refusal(&hello(&[]), &ask), Some("no_llm"));
            // An older server writes summaries, but can't read these tasks.
            assert_eq!(clean_refusal(&hello(&[c, s]), &ask), Some("no_question"));
            assert_eq!(clean_refusal(&hello(&[c, s, q]), &ask), None);
        }
    }

    #[test]
    fn code_is_sent_only_to_a_server_that_reads_it() {
        assert!(has_code(&hello(&[murmur_protocol::FEATURE_CODE])));
        assert!(!has_code(&hello(&[murmur_protocol::FEATURE_CLEAN])));
        let mut req = CleanRequest {
            style: Style::Code,
            ..Default::default()
        };
        req.ctx.app_category = AppCategory::Code;
        let old = for_server_without_code(&req);
        assert_eq!(
            (old.style, old.ctx.app_category),
            (Style::Default, AppCategory::Other)
        );
        req.ctx.app_category = AppCategory::Terminal;
        req.style = Style::Casual;
        let old = for_server_without_code(&req);
        assert_eq!(
            (old.style, old.ctx.app_category),
            (Style::Casual, AppCategory::Terminal)
        );
    }

    #[test]
    fn a_translation_needs_the_translate_feature() {
        let tr = CleanRequest {
            task: CleanTask::Translate,
            target_language: Some("en".into()),
            ..Default::default()
        };
        let (c, s, t) = (
            murmur_protocol::FEATURE_CLEAN,
            murmur_protocol::FEATURE_SUMMARY,
            murmur_protocol::FEATURE_TRANSLATE,
        );
        assert_eq!(clean_refusal(&hello(&[]), &tr), Some("no_llm"));
        // A server that would clean the text instead of translating it.
        assert_eq!(clean_refusal(&hello(&[c, s]), &tr), Some("no_translate"));
        assert_eq!(clean_refusal(&hello(&[c, t]), &tr), None);
    }
}
