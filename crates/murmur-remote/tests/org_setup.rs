//! The organization setup client against a real in-process murmur-server: no
//! file, a file and an edit; and a server older than the feature.

use murmur_core::config::{AsrBackend, CleanupLevel, ModelConfig};
use murmur_protocol::admin::code;
use murmur_remote::admin::AdminClient;
use murmur_remote::org_connect::NO_SETUP;
use murmur_remote::org_setup::fetch;
use murmur_router::ServerConfig;

const TOKEN: &str = "test-token-0123456789abcdef";

fn client(port: u16, token: &str) -> AdminClient {
    let cfg = ServerConfig {
        host: "127.0.0.1".into(),
        port,
        token: token.into(),
        ..Default::default()
    };
    AdminClient::new(cfg, "test")
}

#[test]
fn a_setup_is_read_as_it_is_now() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("org-setup.toml");
    let mut cfg = murmur_server::Config {
        bind: vec!["127.0.0.1:0".into()],
        token: Some(TOKEN.into()),
        model: ModelConfig {
            asr_backend: AsrBackend::Mock { text: "x".into() },
            ..Default::default()
        },
        org_setup: Some(file.clone()),
        ..Default::default()
    };
    // The default is this machine's own library, and the server reads every byte of it.
    cfg.library.dir = Some(d.path().join("models"));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let handle = rt.block_on(async {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        murmur_server::serve(cfg, vec![l]).await.unwrap()
    });
    let port = handle.addr().port();
    let created = client(port, TOKEN).create_key("phone", false).unwrap();
    let user = client(port, &created.secret);
    assert_eq!(fetch(&user).unwrap_err().code, NO_SETUP, "no file");
    std::fs::write(&file, "cleanup_level = \"light\"\n").unwrap();
    let setup = fetch(&user).unwrap();
    assert_eq!(setup.cleanup_level, Some(CleanupLevel::Light));
    std::fs::write(&file, "name = \"Example Org\"\n").unwrap();
    assert_eq!(fetch(&user).unwrap().name.as_deref(), Some("Example Org"));
    // A refused key says nothing about the setup.
    let refused = fetch(&client(port, "wrong-token-0123456789abcdef"));
    assert_eq!(refused.unwrap_err().code, code::UNAUTHORIZED);
}

/// A server older than the feature has no such route: a 404 without a body.
#[test]
fn an_old_server_offers_none() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let _ = s.read(&mut [0u8; 4096]);
        let _ = s
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    assert_eq!(fetch(&client(port, TOKEN)).unwrap_err().code, NO_SETUP);
}
