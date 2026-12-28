//! One WebSocket connection: handshake, reader task, writer task, and the
//! shared state the sync `Backend` methods wait on.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use murmur_core::CommitResult;
use murmur_protocol::{
    code, Cleaned, ClientMsg, ErrorMsg, Hello, HelloOk, ServerMsg, ServerTimings,
    CLOSE_PROTO_MISMATCH, CLOSE_UNAUTHORIZED, IDLE_KEEPALIVE_S, PATH_STREAM, PROTO_MAX, PROTO_MIN,
    SUBPROTOCOL, WS_DEAD_S, WS_PING_S,
};
use murmur_router::{net, BackendError, Failure, ServerConfig};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{
    HeaderValue, AUTHORIZATION, RETRY_AFTER, SEC_WEBSOCKET_PROTOCOL,
};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::WebSocketStream;

use crate::{failure_for_code, WRITER_QUEUE};

pub enum Outgoing {
    Text(String),
    Audio(Vec<u8>),
    Close,
}

#[derive(Default)]
struct State {
    sid: Option<u64>,
    /// Sessions begun on this connection.
    sessions: u64,
    started_at: Option<Instant>,
    /// `Some(queued)` once `started` arrived.
    started: Option<bool>,
    partial: Option<String>,
    result: Option<(CommitResult, ServerTimings)>,
    error: Option<ErrorMsg>,
    /// The server said this session is over its limits (`too_large`): it may
    /// have ended it, but nothing is wrong with the server.
    refused: Option<String>,
    close_reason: Option<String>,
    pongs: Vec<u64>,
    last_busy: Option<u32>,
    /// D36 `cleaned` answers by request id, until taken.
    cleaned: HashMap<u64, Cleaned>,
}

pub struct Conn {
    tx: mpsc::Sender<Outgoing>,
    st: Mutex<State>,
    cv: Condvar,
    closed: AtomicBool,
    hello: HelloOk,
    rtt_ms: u32,
    last_used: Mutex<Instant>,
    /// `clean` calls waiting for their answer: the connection is in use.
    cleaning: AtomicUsize,
}

fn connect_failed(m: impl std::fmt::Display) -> BackendError {
    BackendError::new(Failure::ConnectFailed, m.to_string())
}

/// A `Retry-After` in delta-seconds (D112 sends only that form); `None`
/// when absent or not a number; capped at `MAX_RETRY_AFTER_S`.
pub(crate) fn retry_after_s(v: Option<&str>) -> Option<u64> {
    v?.trim()
        .parse::<u64>()
        .ok()
        .map(|n| n.min(murmur_router::MAX_RETRY_AFTER_S))
}

/// A connected byte stream to the server: TCP, or TLS over TCP.
pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
pub(crate) type BoxIo = Box<dyn Io>;

/// TCP (+TLS) to the configured server: shared by the WebSocket session
/// ([`connect`]) and the model library's HTTP client (`library`). Plain
/// `ws://` goes to any address (D111). The caller bounds it with
/// `connect_timeout_ms`.
pub(crate) async fn dial(cfg: &ServerConfig) -> Result<BoxIo, BackendError> {
    dial_at(cfg, &lookup(cfg).await?).await
}

/// The server's addresses, at least one.
pub(crate) async fn lookup(cfg: &ServerConfig) -> Result<Vec<SocketAddr>, BackendError> {
    let host = net::bare_host(&cfg.host);
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, cfg.port))
        .await
        .map_err(|e| connect_failed(format!("{}: cannot resolve: {e}", cfg.addr())))?
        .collect();
    if addrs.is_empty() {
        return Err(connect_failed(format!(
            "{}: the server name did not resolve",
            cfg.addr()
        )));
    }
    Ok(addrs)
}

/// [`dial`] with the addresses [`lookup`] found, so a caller that checked
/// them connects to no other.
pub(crate) async fn dial_at(
    cfg: &ServerConfig,
    addrs: &[SocketAddr],
) -> Result<BoxIo, BackendError> {
    let tcp = tokio::net::TcpStream::connect(addrs)
        .await
        .map_err(|e| connect_failed(format!("{}: {e}", cfg.addr())))?;
    let _ = tcp.set_nodelay(true);
    #[cfg(feature = "tls")]
    if cfg.tls {
        let host = net::bare_host(&cfg.host);
        return Ok(Box::new(crate::tls::connect(cfg, host, tcp).await?));
    }
    Ok(Box::new(tcp))
}

/// TCP (+TLS) + upgrade + hello/hello_ok. The caller bounds it with
/// `connect_timeout_ms`.
pub async fn connect(cfg: &ServerConfig, client: &str) -> Result<Arc<Conn>, BackendError> {
    let io = dial(cfg).await?;
    let scheme = if cfg.tls { "wss" } else { "ws" };
    let mut req = format!("{scheme}://{}{PATH_STREAM}", cfg.addr())
        .into_client_request()
        .map_err(connect_failed)?;
    let h = req.headers_mut();
    h.insert(
        SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_static(SUBPROTOCOL),
    );
    if !cfg.token.is_empty() {
        let v = HeaderValue::from_str(&format!("Bearer {}", cfg.token)).map_err(|_| {
            BackendError::new(Failure::AuthFailed, "the Murmur key has invalid characters")
        })?;
        h.insert(AUTHORIZATION, v);
    }
    handshake(tokio_tungstenite::client_async(req, io).await, client).await
}

type Upgrade<S> = Result<
    (
        WebSocketStream<S>,
        tokio_tungstenite::tungstenite::handshake::client::Response,
    ),
    WsError,
>;

async fn handshake<S>(up: Upgrade<S>, client: &str) -> Result<Arc<Conn>, BackendError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut ws, _resp) = up.map_err(|e| match e {
        WsError::Http(r) if r.status().as_u16() == 401 || r.status().as_u16() == 403 => {
            BackendError::new(
                Failure::AuthFailed,
                format!(
                    "server rejected the Murmur key (HTTP {})",
                    r.status().as_u16()
                ),
            )
        }
        // The server locked this address out after failed sign-ins (D112).
        WsError::Http(r) if r.status().as_u16() == 429 => {
            let v = r.headers().get(RETRY_AFTER).and_then(|v| v.to_str().ok());
            BackendError::throttled(retry_after_s(v))
        }
        e => connect_failed(e),
    })?;
    let hello = ClientMsg::Hello(Hello {
        proto_min: PROTO_MIN,
        proto_max: PROTO_MAX,
        client: client.into(),
        ..Default::default()
    });
    let t0 = Instant::now();
    ws.send(Message::Text(hello.to_json().into()))
        .await
        .map_err(connect_failed)?;
    let hello_ok = loop {
        match ws.next().await {
            Some(Ok(Message::Text(t))) => match serde_json::from_str::<ServerMsg>(&t) {
                Ok(ServerMsg::HelloOk(h)) => break h,
                Ok(ServerMsg::Error(e)) => {
                    return Err(BackendError::new(failure_for_code(&e.code), e.message));
                }
                _ => return Err(connect_failed("unexpected reply to hello")),
            },
            Some(Ok(Message::Close(Some(f)))) => {
                let kind = match f.code {
                    CloseCode::Library(CLOSE_UNAUTHORIZED) => Failure::AuthFailed,
                    CloseCode::Library(CLOSE_PROTO_MISMATCH) => Failure::ProtoMismatch,
                    _ => Failure::ConnectFailed,
                };
                return Err(BackendError::new(kind, format!("closed: {}", f.reason)));
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(_)) => return Err(connect_failed("unexpected frame before hello_ok")),
            Some(Err(e)) => return Err(connect_failed(e)),
            None => return Err(connect_failed("closed during hello")),
        }
    };
    let rtt_ms = t0.elapsed().as_millis() as u32;
    let (tx, rx) = mpsc::channel(WRITER_QUEUE);
    let conn = Arc::new(Conn {
        tx,
        st: Mutex::new(State::default()),
        cv: Condvar::new(),
        closed: AtomicBool::new(false),
        hello: hello_ok,
        rtt_ms,
        last_used: Mutex::new(Instant::now()),
        cleaning: AtomicUsize::new(0),
    });
    let (sink, stream) = ws.split();
    tokio::spawn(reader(conn.clone(), stream));
    tokio::spawn(writer(conn.clone(), sink, rx));
    Ok(conn)
}

async fn reader<S>(
    conn: Arc<Conn>,
    mut stream: futures_util::stream::SplitStream<WebSocketStream<S>>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let reason = loop {
        match tokio::time::timeout(Duration::from_secs(WS_DEAD_S), stream.next()).await {
            Err(_) => break format!("no frame for {WS_DEAD_S} s"),
            Ok(None) => break "connection closed".to_string(),
            Ok(Some(Err(e))) => break format!("connection error: {e}"),
            Ok(Some(Ok(Message::Close(f)))) => {
                break f.map_or("closed by server".into(), |f| {
                    format!("closed by server: {} {}", u16::from(f.code), f.reason)
                })
            }
            Ok(Some(Ok(Message::Text(t)))) => {
                if let Ok(m) = serde_json::from_str::<ServerMsg>(&t) {
                    conn.on_message(m);
                }
            }
            Ok(Some(Ok(_))) => {}
        }
    };
    conn.mark_closed(reason);
}

async fn writer<S>(
    conn: Arc<Conn>,
    mut sink: futures_util::stream::SplitSink<WebSocketStream<S>, Message>,
    mut rx: mpsc::Receiver<Outgoing>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut ping = tokio::time::interval(Duration::from_secs(WS_PING_S));
    ping.tick().await;
    loop {
        let r = tokio::select! {
            m = rx.recv() => match m {
                Some(Outgoing::Text(t)) => sink.send(Message::Text(t.into())).await,
                Some(Outgoing::Audio(b)) => sink.send(Message::Binary(b.into())).await,
                Some(Outgoing::Close) | None => {
                    let _ = sink.close().await;
                    break;
                }
            },
            _ = ping.tick() => {
                if conn.idle_expired() {
                    let _ = sink.close().await;
                    conn.mark_closed("idle".into());
                    break;
                }
                sink.send(Message::Ping(Vec::new().into())).await
            }
        };
        if let Err(e) = r {
            conn.mark_closed(format!("send failed: {e}"));
            break;
        }
    }
}

impl Conn {
    pub fn hello(&self) -> &HelloOk {
        &self.hello
    }

    pub fn rtt_ms(&self) -> u32 {
        self.rtt_ms
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn touch(&self) {
        *self.last_used.lock().unwrap() = Instant::now();
    }

    fn idle_expired(&self) -> bool {
        self.st.lock().unwrap().sid.is_none()
            && self.cleaning.load(Ordering::SeqCst) == 0
            && self.last_used.lock().unwrap().elapsed() >= Duration::from_secs(IDLE_KEEPALIVE_S)
    }

    /// Open, idle and inside the keep-alive window.
    pub fn usable(&self) -> bool {
        !self.is_closed() && !self.idle_expired()
    }

    /// Sessions begun on it so far.
    pub fn sessions(&self) -> u64 {
        self.st.lock().unwrap().sessions
    }

    /// Close it, unless a session or a `clean` runs on it or a session began
    /// since `sessions` was read (false: it stays). One step under the lock
    /// [`Self::begin_session`] takes: a session starts before it and keeps
    /// the connection, or after it and finds it closed.
    pub fn close_unused(&self, sessions: u64) -> bool {
        let mut st = self.st.lock().unwrap();
        if st.sid.is_some() || st.sessions != sessions || self.cleaning.load(Ordering::SeqCst) > 0 {
            return false;
        }
        self.closed.store(true, Ordering::SeqCst);
        st.close_reason.get_or_insert("closed by client".into());
        drop(st);
        let _ = self.tx.try_send(Outgoing::Close);
        self.cv.notify_all();
        true
    }

    pub fn try_send(&self, m: Outgoing) -> bool {
        !self.is_closed() && self.tx.try_send(m).is_ok()
    }

    pub fn close(&self) {
        let _ = self.tx.try_send(Outgoing::Close);
        self.mark_closed("closed by client".into());
    }

    fn mark_closed(&self, reason: String) {
        self.closed.store(true, Ordering::SeqCst);
        let mut st = self.st.lock().unwrap();
        st.close_reason.get_or_insert(reason);
        self.cv.notify_all();
    }

    pub fn begin_session(&self, sid: u64) {
        let mut st = self.st.lock().unwrap();
        let pongs = std::mem::take(&mut st.pongs);
        let close_reason = st.close_reason.take();
        let last_busy = st.last_busy;
        let cleaned = std::mem::take(&mut st.cleaned);
        // The server is closing: its reason counts for this session too.
        let error = st.error.take().filter(|e| e.fatal);
        *st = State {
            sid: Some(sid),
            sessions: st.sessions + 1,
            started_at: Some(Instant::now()),
            pongs,
            close_reason,
            last_busy,
            cleaned,
            error,
            ..Default::default()
        };
        drop(st);
        self.touch();
    }

    /// Also wakes a `wait_result` for the old session (it returns).
    pub fn end_session(&self) {
        self.st.lock().unwrap().sid = None;
        self.cv.notify_all();
        self.touch();
    }

    fn on_message(&self, m: ServerMsg) {
        let mut st = self.st.lock().unwrap();
        let cur = st.sid;
        match m {
            ServerMsg::Started { sid, queued } if Some(sid) == cur => st.started = Some(queued),
            ServerMsg::Partial { sid, text } if Some(sid) == cur => st.partial = Some(text),
            ServerMsg::Result {
                sid,
                result,
                server_timings,
            } if Some(sid) == cur => st.result = Some((*result, server_timings)),
            ServerMsg::Error(e) if e.sid.is_none() || e.sid == cur => {
                if e.fatal {
                    st.close_reason
                        .get_or_insert(format!("{}: {}", e.code, e.message));
                } else if e.code == code::TOO_LARGE {
                    st.refused = Some(e.message.clone());
                }
                st.error = Some(e);
            }
            ServerMsg::Cleaned(c) => {
                st.cleaned.insert(c.id, c);
            }
            ServerMsg::Pong { n, busy } => {
                st.pongs.push(n);
                st.last_busy = Some(busy);
            }
            _ => {}
        }
        self.cv.notify_all();
    }

    pub fn partial(&self, sid: u64) -> Option<String> {
        let st = self.st.lock().unwrap();
        (st.sid == Some(sid)).then(|| st.partial.clone()).flatten()
    }

    pub fn last_busy(&self) -> Option<u32> {
        self.st.lock().unwrap().last_busy
    }

    /// Why a closed connection ended: what the server said last (a revoked
    /// key, D227), else a lost connection.
    fn closed_error(st: &State) -> BackendError {
        if let Some(e) = st.error.as_ref().filter(|e| e.fatal) {
            return BackendError::new(failure_for_code(&e.code), e.message.clone());
        }
        let why = st.close_reason.as_deref().unwrap_or("connection closed");
        BackendError::new(Failure::Disconnected, why)
    }

    /// The server is up but over this session's limits ([`State::refused`]):
    /// not a failure of the server.
    fn refused(st: &State) -> Option<BackendError> {
        let why = st.refused.as_deref()?;
        Some(BackendError::new(Failure::Error, why))
    }

    /// Errors that end the current session.
    fn session_error(st: &State) -> Option<BackendError> {
        let e = st.error.as_ref()?;
        match e.code.as_str() {
            code::BUSY => Some(BackendError::new(Failure::Busy, e.message.clone())),
            // It ended the session earlier and said why.
            code::NO_SESSION if st.refused.is_some() => Self::refused(st),
            code::NO_SESSION | code::STALE_SID | code::SERVER_ERROR => Some(BackendError::new(
                Failure::Disconnected,
                format!("{}: {}", e.code, e.message),
            )),
            _ if e.fatal => Some(BackendError::new(
                failure_for_code(&e.code),
                e.message.clone(),
            )),
            _ => None,
        }
    }

    pub fn session_failure(&self, sid: u64, started_within: Duration) -> Option<BackendError> {
        let st = self.st.lock().unwrap();
        if st.sid != Some(sid) {
            return None;
        }
        if st.result.is_some() {
            return None;
        }
        if self.is_closed() {
            return Some(Self::closed_error(&st));
        }
        if let Some(e) = Self::session_error(&st) {
            return Some(e);
        }
        match st.started {
            Some(true) => Some(BackendError::new(
                Failure::Busy,
                "server queued the session",
            )),
            Some(false) => None,
            None => st
                .started_at
                .filter(|t| t.elapsed() > started_within)
                .map(|_| {
                    Self::refused(&st).unwrap_or_else(|| {
                        BackendError::new(Failure::Disconnected, "no `started` from the server")
                    })
                }),
        }
    }

    pub fn wait_result(
        &self,
        sid: u64,
        deadline: Instant,
    ) -> Result<(CommitResult, ServerTimings), BackendError> {
        let mut st = self.st.lock().unwrap();
        loop {
            if st.sid != Some(sid) {
                return Err(BackendError::new(Failure::Error, "session replaced"));
            }
            if let Some(r) = st.result.take() {
                return Ok(r);
            }
            if self.is_closed() {
                return Err(Self::closed_error(&st));
            }
            if let Some(e) = Self::session_error(&st) {
                return Err(e);
            }
            let now = Instant::now();
            if now >= deadline {
                // Still queued: every worker is busy, the server is fine.
                let e = match st.started {
                    Some(true) => BackendError::new(Failure::Busy, "server queued the session"),
                    _ => BackendError::new(Failure::Timeout, "no result before the deadline"),
                };
                return Err(Self::refused(&st).unwrap_or(e));
            }
            st = self.cv.wait_timeout(st, deadline - now).unwrap().0;
        }
    }

    /// Send a D36 `clean` request and wait for its `cleaned` answer.
    pub fn clean(
        &self,
        id: u64,
        req: &murmur_core::cleanup::CleanRequest,
        deadline: Instant,
    ) -> Result<Cleaned, BackendError> {
        self.touch();
        let m = ClientMsg::Clean {
            id,
            req: Box::new(req.clone()),
        };
        if !self.try_send(Outgoing::Text(m.to_json())) {
            return Err(BackendError::new(
                Failure::Disconnected,
                "connection closed at clean",
            ));
        }
        self.cleaning.fetch_add(1, Ordering::SeqCst);
        let mut st = self.st.lock().unwrap();
        let out = loop {
            if let Some(c) = st.cleaned.remove(&id) {
                break Ok(c);
            }
            if self.is_closed() {
                break Err(Self::closed_error(&st));
            }
            let now = Instant::now();
            if now >= deadline {
                break Err(BackendError::new(
                    Failure::Timeout,
                    "no cleaned before the deadline",
                ));
            }
            st = self.cv.wait_timeout(st, deadline - now).unwrap().0;
        };
        drop(st);
        self.touch();
        self.cleaning.fetch_sub(1, Ordering::SeqCst);
        out
    }

    pub fn wait_pong(&self, n: u64, deadline: Instant) -> Option<()> {
        let mut st = self.st.lock().unwrap();
        loop {
            if let Some(i) = st.pongs.iter().position(|p| *p == n) {
                st.pongs.swap_remove(i);
                return Some(());
            }
            let now = Instant::now();
            if self.is_closed() || now >= deadline {
                return None;
            }
            st = self.cv.wait_timeout(st, deadline - now).unwrap().0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_is_whole_seconds_capped_at_an_hour() {
        assert_eq!(retry_after_s(Some(" 17 ")), Some(17));
        assert_eq!(retry_after_s(Some("1000000")), Some(3600));
        assert_eq!(retry_after_s(Some(&u64::MAX.to_string())), Some(3600));
        // Garbage, too big for u64, negative or an HTTP date: no wait known.
        for v in [
            "soon",
            "99999999999999999999999",
            "-5",
            "Wed, 21 Oct 2026 07:28:00 GMT",
            "",
        ] {
            assert_eq!(retry_after_s(Some(v)), None, "{v}");
        }
        assert_eq!(retry_after_s(None), None);
    }

    fn conn() -> (Conn, mpsc::Receiver<Outgoing>) {
        let (tx, rx) = mpsc::channel(1);
        let conn = Conn {
            tx,
            st: Mutex::default(),
            cv: Condvar::new(),
            closed: AtomicBool::new(false),
            hello: HelloOk::default(),
            rtt_ms: 0,
            last_used: Mutex::new(Instant::now()),
            cleaning: AtomicUsize::new(0),
        };
        (conn, rx)
    }

    /// D227: the server refuses the key and closes just as a dictation
    /// starts. That dictation says so too, not only "disconnected".
    #[test]
    fn a_session_begun_on_a_closing_connection_keeps_the_servers_reason() {
        let (conn, _rx) = conn();
        conn.on_message(ServerMsg::Error(ErrorMsg {
            code: code::UNAUTHORIZED.into(),
            fatal: true,
            ..Default::default()
        }));
        conn.begin_session(1);
        conn.mark_closed("closed by server".into());
        let why = conn.session_failure(1, Duration::from_secs(5)).unwrap();
        assert_eq!(why.kind, Failure::AuthFailed);
    }

    /// A long meeting summary: neither the next ping nor a dictation that
    /// starts meanwhile closes the connection as idle.
    #[test]
    fn a_clean_longer_than_the_keep_alive_keeps_its_connection() {
        let (conn, mut rx) = conn();
        let long_ago = || {
            let ago = Duration::from_secs(IDLE_KEEPALIVE_S + 1);
            *conn.last_used.lock().unwrap() = Instant::now() - ago;
        };
        let later = Instant::now() + Duration::from_secs(5);
        std::thread::scope(|s| {
            let call = s.spawn(|| conn.clean(1, &Default::default(), later));
            rx.blocking_recv().unwrap();
            while conn.cleaning.load(Ordering::SeqCst) == 0 {
                std::thread::yield_now();
            }
            long_ago();
            assert!(conn.usable());
            conn.on_message(ServerMsg::Cleaned(Cleaned {
                id: 1,
                ..Default::default()
            }));
            assert!(call.join().unwrap().is_ok());
        });
        assert!(conn.usable());
        long_ago();
        assert!(!conn.usable(), "idle again");
    }
}
