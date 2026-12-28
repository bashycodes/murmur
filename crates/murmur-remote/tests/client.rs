//! RemoteBackend against a minimal in-test WebSocket server (no murmur-server):
//! cancel during commit (review C4, client side), plain `ws://` to any
//! address (D111) and the probe's model names (D98).
#![allow(clippy::result_large_err)] // tungstenite's handshake callback signature

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use murmur_core::config::SessionConfig;
use murmur_protocol::{
    code, ClientMsg, ErrorMsg, HelloOk, ServerModel, ServerModels, ServerMsg, SUBPROTOCOL,
};
use murmur_remote::RemoteBackend;
use murmur_router::{Backend, Failure, ServerConfig};
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

/// Says hello_ok, started and pong, never answers a commit, records what it
/// got. A `context` makes it refuse the key and close, like a revoke (D227).
struct SilentServer {
    port: u16,
    /// Pings are not answered: the connection looks open, nobody is there.
    mute: Arc<AtomicBool>,
    got: Arc<Mutex<Vec<String>>>,
    _rt: tokio::runtime::Runtime,
}

impl SilentServer {
    fn start() -> Self {
        Self::start_speaking(SUBPROTOCOL)
    }

    /// A server that answers the upgrade with `subprotocol`.
    fn start_speaking(subprotocol: &'static str) -> Self {
        Self::start_with(subprotocol, ServerModels::default())
    }

    /// A server whose hello names `models` (empty: an older server).
    fn start_with(subprotocol: &'static str, models: ServerModels) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let got = Arc::new(Mutex::new(Vec::new()));
        let l = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let port = l.local_addr().unwrap().port();
        let g2 = got.clone();
        let mute = Arc::new(AtomicBool::new(false));
        let m2 = mute.clone();
        rt.spawn(async move {
            while let Ok((tcp, _)) = l.accept().await {
                let g3 = g2.clone();
                let mute = m2.clone();
                let models = models.clone();
                tokio::spawn(async move {
                    let cb = |_: &Request, mut resp: Response| {
                        resp.headers_mut().insert(
                            "sec-websocket-protocol",
                            HeaderValue::from_static(subprotocol),
                        );
                        Ok(resp)
                    };
                    let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(tcp, cb).await else {
                        return;
                    };
                    while let Some(Ok(m)) = ws.next().await {
                        let Message::Text(t) = m else { continue };
                        let Ok(msg) = serde_json::from_str::<ClientMsg>(&t) else {
                            continue;
                        };
                        let reply = match &msg {
                            ClientMsg::Hello(_) => Some(ServerMsg::HelloOk(HelloOk {
                                proto: 1,
                                workers: 1,
                                models: Box::new(models.clone()),
                                ..Default::default()
                            })),
                            ClientMsg::Ping { .. } if mute.load(Ordering::SeqCst) => None,
                            ClientMsg::Ping { n } => Some(ServerMsg::Pong { n: *n, busy: 0 }),
                            ClientMsg::Start { sid, .. } => Some(ServerMsg::Started {
                                sid: *sid,
                                queued: false,
                            }),
                            _ => None,
                        };
                        g3.lock().unwrap().push(t.to_string());
                        if let Some(r) = reply {
                            let _ = ws.send(Message::Text(r.to_json().into())).await;
                        }
                        if let ClientMsg::Context { .. } = msg {
                            let e = ServerMsg::Error(ErrorMsg {
                                code: code::UNAUTHORIZED.into(),
                                fatal: true,
                                ..Default::default()
                            });
                            let _ = ws.send(Message::Text(e.to_json().into())).await;
                            let _ = ws.close(None).await;
                        }
                    }
                });
            }
        });
        Self {
            port,
            got,
            mute,
            _rt: rt,
        }
    }

    fn count(&self, kind: &str) -> usize {
        let tag = format!("\"t\":\"{kind}\"");
        self.got
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.contains(&tag))
            .count()
    }

    fn got(&self, kind: &str) -> bool {
        let tag = format!("\"t\":\"{kind}\"");
        self.got.lock().unwrap().iter().any(|m| m.contains(&tag))
    }
}

fn server_cfg(host: &str, port: u16) -> ServerConfig {
    ServerConfig {
        host: host.into(),
        port,
        token: "client-test-token-0123456789".into(),
        // The harness's handshake deadline, not the product default (2500 ms):
        // a loaded box running the workspace tests in parallel misses short ones
        // on a loopback handshake. These tests are about cancel and the
        // address rule, not connect latency.
        connect_timeout_ms: 10_000,
        ..Default::default()
    }
}

/// D227: the server refused the key and closed, and nothing was sent since:
/// the commit is the first to notice, and says why.
#[test]
fn commit_on_a_connection_the_server_closed_gives_its_reason() {
    let srv = SilentServer::start();
    let b = RemoteBackend::new(server_cfg("127.0.0.1", srv.port), "test");
    b.start_session(&SessionConfig::default()).unwrap();
    b.set_context(&Default::default());
    let t = Instant::now();
    while b.push_audio(&[0i16; 160]) {
        assert!(t.elapsed() < Duration::from_secs(10), "never closed");
        std::thread::sleep(Duration::from_millis(50));
    }
    let e = b.commit(Instant::now() + Duration::from_secs(10));
    assert_eq!(e.unwrap_err().kind, Failure::AuthFailed);
}

#[test]
fn cancel_during_commit_sends_cancel_and_stops_waiting() {
    let srv = SilentServer::start();
    let b = Arc::new(RemoteBackend::new(
        server_cfg("127.0.0.1", srv.port),
        "test",
    ));
    b.start_session(&SessionConfig::default()).unwrap();
    assert!(b.push_audio(&[100i16; 1600]));
    let done = Arc::new(AtomicBool::new(false));
    let (b2, d2) = (b.clone(), done.clone());
    let h = std::thread::spawn(move || {
        let t = Instant::now();
        let r = b2.commit(Instant::now() + Duration::from_secs(20));
        d2.store(true, Ordering::SeqCst);
        (r, t.elapsed())
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(!done.load(Ordering::SeqCst), "server never answers");
    b.cancel();
    let (r, took) = h.join().unwrap();
    assert!(
        took < Duration::from_secs(3),
        "commit kept waiting {took:?}"
    );
    assert!(r.is_err());
    let t0 = Instant::now();
    while !srv.got("cancel") && t0.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(srv.got("cancel"), "server worker never told to stop");
}

#[test]
fn a_name_is_dialled_by_what_it_resolves_to() {
    let srv = SilentServer::start();
    let ok = RemoteBackend::new(server_cfg("localhost", srv.port), "test");
    ok.start_session(&SessionConfig::default())
        .expect("loopback name");
    ok.cancel();
    // A name that does not resolve: nothing is sent and the reason says so.
    let nx = RemoteBackend::new(server_cfg("murmur-no-such-host-zz9", srv.port), "test");
    let e = nx.start_session(&SessionConfig::default()).unwrap_err();
    assert_eq!(e.kind, Failure::ConnectFailed);
    assert!(e.message.contains("resolve"), "{}", e.message);
}

/// D111: a public-range address (here TEST-NET-3, which goes nowhere) with
/// TLS off is not refused: the app really dials it over `ws://` and fails
/// only for the network's reasons.
#[test]
fn plain_ws_dials_a_public_address() {
    let cfg = ServerConfig {
        connect_timeout_ms: 300,
        ..server_cfg("203.0.113.5", 7313)
    };
    assert!(!cfg.tls);
    assert!(cfg.validate().is_ok());
    let e = RemoteBackend::new(cfg, "test")
        .start_session(&SessionConfig::default())
        .unwrap_err();
    assert_eq!(e.kind, Failure::ConnectFailed);
    assert!(
        !e.message.contains("enable TLS") && !e.message.contains("plaintext"),
        "no cleartext rule: {}",
        e.message
    );
}

#[test]
fn warm_opens_the_connection_the_next_session_reuses() {
    let srv = SilentServer::start();
    let b = RemoteBackend::new(server_cfg("127.0.0.1", srv.port), "test");
    b.warm().expect("warm connects");
    b.warm().expect("second warm reuses");
    b.start_session(&SessionConfig::default()).unwrap();
    let t0 = Instant::now();
    while !srv.got("start") && t0.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        srv.count("hello"),
        1,
        "one handshake for warm + warm + start"
    );
    b.cancel();
    // Unreachable server: warm fails with connect_failed within the timeout.
    let mut c = server_cfg("127.0.0.1", 9);
    c.connect_timeout_ms = 300;
    let e = RemoteBackend::new(c, "test").warm().unwrap_err();
    assert_eq!(e.kind, Failure::ConnectFailed);
}

/// A kept connection nobody answers on is no proof the server is there: the
/// pre-warm connects again.
#[test]
fn warm_replaces_a_connection_that_does_not_answer() {
    let srv = SilentServer::start();
    let mut c = server_cfg("127.0.0.1", srv.port);
    c.connect_timeout_ms = 2000;
    let b = RemoteBackend::new(c, "test");
    b.warm().unwrap();
    srv.mute.store(true, Ordering::SeqCst);
    b.warm().expect("a new connection");
    assert_eq!(srv.count("hello"), 2);
    // Not under a running session.
    b.start_session(&SessionConfig::default()).unwrap();
    assert_eq!(b.warm().unwrap_err().kind, Failure::Error);
    assert!(b.push_audio(&[0i16; 160]), "the session goes on");
    assert_eq!(srv.count("hello"), 2);
}

/// A dictation that starts while the ping waits, also one already over: no
/// answer says nothing about the server, and the connection stays.
#[test]
fn a_ping_under_a_new_dictation_says_nothing() {
    for over in [false, true] {
        let srv = SilentServer::start();
        let mut c = server_cfg("127.0.0.1", srv.port);
        c.connect_timeout_ms = 2000;
        let b = RemoteBackend::new(c, "test");
        b.warm().unwrap();
        srv.mute.store(true, Ordering::SeqCst);
        std::thread::scope(|s| {
            let warm = s.spawn(|| b.warm());
            while srv.count("ping") == 0 {
                std::thread::yield_now();
            }
            b.start_session(&SessionConfig::default()).unwrap();
            if over {
                b.cancel();
            }
            let e = warm.join().unwrap().expect_err("no answer");
            assert_eq!(e.kind, Failure::Error, "over: {over}");
        });
        assert_eq!(srv.count("hello"), 1, "over: {over}");
    }
}

/// D98: the probe's report carries the models the server's hello names; an
/// older server's hello names none, and the report's JSON leaves `models` out.
#[test]
fn probe_carries_the_server_models() {
    let m = |id: &str, title: &str| ServerModel {
        id: id.into(),
        title: title.into(),
    };
    let models = ServerModels {
        speech: Some(m(
            "parakeet-unified-en-0.6b-int8",
            "Parakeet unified 0.6B (English)",
        )),
        languages: [("he".to_string(), m("zipformer-he", ""))].into(),
        ..Default::default()
    };
    let srv = SilentServer::start_with(SUBPROTOCOL, models.clone());
    let h = RemoteBackend::new(server_cfg("127.0.0.1", srv.port), "test").probe();
    assert!(h.ok, "{:?}", h.message);
    assert_eq!(h.models, models);
    assert_eq!(
        h.models.speech.as_ref().and_then(|m| m.name()),
        Some("Parakeet unified 0.6B (English)")
    );
    assert_eq!(h.models.languages["he"].name(), Some("zipformer-he"));

    let old = SilentServer::start();
    let h = RemoteBackend::new(server_cfg("127.0.0.1", old.port), "test").probe();
    assert!(h.ok, "{:?}", h.message);
    assert!(h.models.is_empty());
    let json = serde_json::to_string(&h).unwrap();
    assert!(!json.contains("\"models\""), "{json}");
}

/// A server that answers every request with `head` (then closes).
fn canned_http(head: &'static [u8]) -> u16 {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        while let Ok((mut s, _)) = l.accept() {
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(head);
        }
    });
    port
}

/// A server that has locked this address out answers the upgrade with 429
/// (D112): a `throttled` failure carrying the wait, not `connect_failed`.
#[test]
fn locked_out_upgrade_says_when_to_retry() {
    let port = canned_http(
        b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 17\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    let b = RemoteBackend::new(server_cfg("127.0.0.1", port), "test");
    let e = b.start_session(&SessionConfig::default()).unwrap_err();
    assert_eq!(e.kind, Failure::Throttled);
    assert_eq!(e.retry_after_s, Some(17));
    assert!(e.message.contains("17 s"), "{}", e.message);
    // The probe ("Test connection") reports it the same way, in its JSON.
    let h = b.probe();
    assert_eq!(h.error.as_deref(), Some("throttled"));
    assert_eq!(h.retry_after_s, Some(17));
    let json = serde_json::to_value(&h).unwrap();
    assert_eq!(json["retry_after_s"], 17);
}

/// A 429 without `Retry-After` is still `throttled`, with no wait.
#[test]
fn locked_out_upgrade_without_retry_after() {
    let port = canned_http(
        b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    let e = RemoteBackend::new(server_cfg("127.0.0.1", port), "test")
        .warm()
        .unwrap_err();
    assert_eq!(e.kind, Failure::Throttled);
    assert_eq!(e.retry_after_s, None);
    assert!(e.message.contains("Try again later"), "{}", e.message);
}
