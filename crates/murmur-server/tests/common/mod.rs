//! Raw-protocol test client for murmur-server (mock ASR, in-process server).
#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use murmur_core::config::{AsrBackend, ModelConfig, SessionConfig};
use murmur_protocol::{ClientMsg, Hello, HelloOk, ServerMsg};
use murmur_server::keys::{KeyStore, LOCK_FILE};
use murmur_server::{Config, ServerHandle};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const TOKEN: &str = "test-token-0123456789abcdef";
pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub fn mock_cfg(text: &str) -> Config {
    Config {
        bind: vec!["127.0.0.1:0".into()],
        token: Some(TOKEN.into()),
        model: ModelConfig {
            asr_backend: AsrBackend::Mock { text: text.into() },
            ..Default::default()
        },
        ..Default::default()
    }
}

pub async fn start(cfg: Config) -> ServerHandle {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    murmur_server::serve(cfg, vec![l]).await.unwrap()
}

pub fn speech(ms: usize) -> Vec<i16> {
    (0..ms * 16)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect()
}

pub async fn connect(
    addr: SocketAddr,
    token: Option<&str>,
) -> Result<Ws, tokio_tungstenite::tungstenite::Error> {
    connect_offering(addr, token, murmur_protocol::SUBPROTOCOL)
        .await
        .map(|(ws, _)| ws)
}

/// [`connect`] offering `subprotocols` (a `Sec-WebSocket-Protocol` value);
/// also returns the one the server picked.
pub async fn connect_offering(
    addr: SocketAddr,
    token: Option<&str>,
    subprotocols: &'static str,
) -> Result<(Ws, Option<String>), tokio_tungstenite::tungstenite::Error> {
    let mut req = format!("ws://{addr}/v1/stream")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static(subprotocols),
    );
    if let Some(t) = token {
        req.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {t}")).unwrap(),
        );
    }
    tokio_tungstenite::connect_async(req)
        .await
        .map(|(ws, resp)| {
            let picked = resp
                .headers()
                .get("Sec-WebSocket-Protocol")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            (ws, picked)
        })
}

pub async fn send(ws: &mut Ws, m: &ClientMsg) {
    ws.send(Message::Text(m.to_json().into())).await.unwrap();
}

pub async fn send_audio(ws: &mut Ws, pcm: &[i16]) {
    for c in pcm.chunks(1600) {
        ws.send(Message::Binary(murmur_protocol::encode_pcm(c).into()))
            .await
            .unwrap();
    }
}

/// Next control message (5 s timeout); `None` when the server closed.
pub async fn recv(ws: &mut Ws) -> Option<ServerMsg> {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("server reply within 5 s");
        match m {
            Some(Ok(Message::Text(t))) => return Some(serde_json::from_str(&t).unwrap()),
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return None,
            _ => {}
        }
    }
}

/// Long enough for every open connection to have asked about its key.
pub async fn after_the_check() {
    tokio::time::sleep(murmur_server::keys::RECHECK * 2).await;
}

/// The connection ends because its key was revoked (D227), and soon: the
/// error, close code 4001, and nothing else on the way.
pub async fn closed_as_revoked(ws: &mut Ws) {
    match recv(ws).await {
        Some(ServerMsg::Error(e)) => {
            assert_eq!((e.code.as_str(), e.fatal), ("unauthorized", true), "{e:?}")
        }
        other => panic!("expected the unauthorized error, got {other:?}"),
    }
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("close frame within 5 s");
        match m {
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            Some(Ok(Message::Close(Some(f)))) => {
                break assert_eq!(u16::from(f.code), murmur_protocol::CLOSE_UNAUTHORIZED)
            }
            other => panic!("expected a close frame, got {other:?}"),
        }
    }
}

/// Next message that is not a partial.
pub async fn recv_final(ws: &mut Ws) -> Option<ServerMsg> {
    loop {
        match recv(ws).await {
            Some(ServerMsg::Partial { .. }) => continue,
            other => return other,
        }
    }
}

pub async fn hello(ws: &mut Ws) -> HelloOk {
    send(
        ws,
        &ClientMsg::Hello(Hello {
            client: "test".into(),
            ..Default::default()
        }),
    )
    .await;
    match recv(ws).await {
        Some(ServerMsg::HelloOk(h)) => h,
        other => panic!("expected hello_ok, got {other:?}"),
    }
}

pub async fn session(addr: SocketAddr) -> Ws {
    let mut ws = connect(addr, Some(TOKEN)).await.unwrap();
    hello(&mut ws).await;
    ws
}

/// Makes every save of the keys and of the team dictionary wait, as a slow disk
/// or another process does, until something is sent. Lets go by itself after a
/// while: a server that waits on its async threads stops this test's timers too.
pub fn stuck_saves(dir: &Path) -> std::sync::mpsc::Sender<()> {
    let lock = std::fs::File::create(dir.join("state").join(LOCK_FILE)).unwrap();
    lock.lock().unwrap();
    let (let_go, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = asked.recv_timeout(murmur_server::keys::RECHECK * 5);
        drop(lock);
    });
    let_go
}

pub async fn begin(ws: &mut Ws, sid: u64) {
    let config = SessionConfig::default();
    send(ws, &ClientMsg::Start { sid, config }).await;
    assert!(matches!(recv(ws).await, Some(ServerMsg::Started { .. })));
}

pub async fn dictate(ws: &mut Ws, sid: u64, ms: usize) {
    begin(ws, sid).await;
    send_audio(ws, &speech(ms)).await;
    finish(ws, sid).await;
}

pub async fn finish(ws: &mut Ws, sid: u64) {
    send(ws, &ClientMsg::Commit { sid }).await;
    match recv_final(ws).await {
        Some(ServerMsg::Result { sid: got, .. }) => assert_eq!(got, sid),
        other => panic!("expected a result, got {other:?}"),
    }
}

/// Plain HTTP GET; returns (status, body).
pub async fn http_get(addr: SocketAddr, path: &str, token: Option<&str>) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = TcpStream::connect(addr).await.unwrap();
    let auth = token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
    s.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: x\r\n{auth}Connection: close\r\n\r\n").as_bytes(),
    )
    .await
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let status = out[9..12].parse().unwrap();
    let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

/// `POST path`: (status, the whole answer, its body). `headers` end in CRLF.
pub async fn http_post(
    addr: SocketAddr,
    path: &str,
    headers: &str,
    body: &str,
) -> (u16, String, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: x\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    c.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    c.read_to_string(&mut out).await.unwrap();
    let text = out.split_once("\r\n\r\n").unwrap().1.to_string();
    (out[9..12].parse().unwrap(), out, text)
}

/// (status, etag, body)
pub type Tagged = (u16, Option<String>, String);

/// A `GET` with `If-None-Match`.
pub async fn get_tagged(
    addr: SocketAddr,
    path: &str,
    token: Option<&str>,
    if_none_match: Option<&str>,
) -> Tagged {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = TcpStream::connect(addr).await.unwrap();
    let auth = token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
    let inm = if_none_match.map_or(String::new(), |t| format!("If-None-Match: {t}\r\n"));
    let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\n{auth}{inm}Connection: close\r\n\r\n");
    c.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    c.read_to_string(&mut out).await.unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    let etag = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case("etag").then(|| v.trim().to_string())
    });
    (out[9..12].parse().unwrap(), etag, body.to_string())
}

/// The error code of an answer.
pub fn err(body: &str) -> String {
    let e: murmur_protocol::admin::AdminError = serde_json::from_str(body).unwrap();
    e.code
}

/// A config as an upgraded install has it: `token_file` + a state dir.
pub fn file_cfg(dir: &Path) -> Config {
    let token = dir.join("token");
    if !token.exists() {
        std::fs::write(&token, format!("{TOKEN}\n")).unwrap();
    }
    let mut c = mock_cfg("hello");
    c.token = None;
    c.token_file = Some(token);
    c.state_dir = Some(dir.join("state"));
    c
}

/// The CLI is another process with its own store on the same directory.
pub fn cli(dir: &Path) -> KeyStore {
    KeyStore::open(&dir.join("state"), None).unwrap()
}

/// `config.toml` for the CLI, on the files of [`file_cfg`].
pub fn write_config(dir: &Path) {
    let (token, state) = (dir.join("token"), dir.join("state"));
    std::fs::write(&token, format!("{TOKEN}\n")).unwrap();
    std::fs::write(
        dir.join("config.toml"),
        format!("bind = [\"127.0.0.1:0\"]\ntoken_file = {token:?}\nstate_dir = {state:?}\n"),
    )
    .unwrap();
}

pub fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    run_with(dir, args, Stdio::null())
}

pub fn run_with(dir: &Path, args: &[&str], stdin: Stdio) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_murmur-server"))
        .args(["--config"])
        .arg(dir.join("config.toml"))
        .args(args)
        .env_remove("STATE_DIRECTORY")
        .stdin(stdin)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The CLI on a terminal, which `script` makes. Types `reply` once the
/// question is there and `meanwhile` is done.
#[cfg(target_os = "linux")]
pub fn on_a_terminal(
    dir: &Path,
    args: &[&str],
    reply: &str,
    meanwhile: impl FnOnce(),
) -> (bool, String) {
    use std::io::{Read, Write};
    let bin = env!("CARGO_BIN_EXE_murmur-server");
    let config = dir.join("config.toml");
    let line = format!("{bin:?} --config {config:?} {}", args.join(" "));
    let mut child = Command::new("timeout")
        .args(["30", "script", "-qec", &line, "/dev/null"])
        .env("SHELL", "/bin/sh")
        .env_remove("STATE_DIRECTORY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut seen = String::new();
    while !seen.contains("[y/N]") {
        let mut b = [0; 256];
        let n = out.read(&mut b).unwrap();
        assert!(n > 0, "it never asked: {seen}");
        seen += &String::from_utf8_lossy(&b[..n]);
    }
    meanwhile();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(reply.as_bytes()).unwrap();
    out.read_to_string(&mut seen).unwrap();
    (child.wait().unwrap().success(), seen)
}
