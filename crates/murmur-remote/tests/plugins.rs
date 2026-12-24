//! The client of the server's plugins (D224) against a real in-process
//! murmur-server: fetch, 304, an edit, a file that breaks, a revoked key, no
//! file, and the last good copy offline; and against a server whose answer
//! can't be used.

use murmur_core::config::{AsrBackend, ModelConfig};
use murmur_protocol::admin::{code, AdminError};
use murmur_remote::admin::AdminClient;
use murmur_remote::plugins::PluginsCache;
use murmur_router::ServerConfig;

const TOKEN: &str = "test-token-0123456789abcdef";

fn file(name: &str) -> String {
    serde_json::json!({"format": "murmur-plugins", "version": 1, "voice_actions": {"v": 1, "items": [
        {"id": "va_1", "name": name, "enabled": true, "trigger": {"kind": "hold", "chord": ""},
         "entry": ["s"], "steps": [{"id": "s", "kind": "popup", "next": []}]}]}})
    .to_string()
}

fn client(port: u16, token: &str) -> AdminClient {
    let cfg = ServerConfig {
        host: "127.0.0.1".into(),
        port,
        token: token.into(),
        connect_timeout_ms: 500,
        ..Default::default()
    };
    AdminClient::new(cfg, "test")
}

/// The names now, and the error's code (`""` = none).
fn ask(c: &PluginsCache, by: &AdminClient) -> (Vec<String>, String) {
    let (va, e): (_, Option<AdminError>) = c.refresh(by);
    let names = va.items.into_iter().map(|a| a.name).collect();
    (names, e.map(|e| e.code).unwrap_or_default())
}

fn kept(c: &PluginsCache, by: &AdminClient) -> Vec<String> {
    c.cached(by).items.into_iter().map(|a| a.name).collect()
}

fn got(name: &str, code: &str) -> (Vec<String>, String) {
    (vec![name.into()], code.into())
}

#[test]
fn fetch_cache_304_and_offline() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("plugins.json");
    let cfg = murmur_server::Config {
        bind: vec!["127.0.0.1:0".into()],
        token: Some(TOKEN.into()),
        model: ModelConfig {
            asr_backend: AsrBackend::Mock { text: "x".into() },
            ..Default::default()
        },
        plugins: Some(path.clone()),
        ..Default::default()
    };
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
    let admin = client(port, TOKEN);
    let created = admin.create_key("phone", false).unwrap();
    let user = client(port, &created.secret);
    let at = d.path().join("app").join("server-plugins.json");
    let cache = PluginsCache::new(&at);

    assert_eq!(ask(&cache, &user), (vec![], code::NOT_FOUND.into()));
    std::fs::write(&path, file("One")).unwrap();
    assert!(kept(&cache, &user).is_empty());
    assert_eq!(ask(&cache, &user), got("One", ""));
    assert_eq!(kept(&cache, &user), ["One"]);
    // Unchanged: a 304, the kept copy.
    let on_disk: serde_json::Value = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
    assert_eq!(user.plugins(on_disk["etag"].as_str()).unwrap(), None);
    assert_eq!(ask(&cache, &user), got("One", ""));
    // Another server's copy is not this one's.
    assert!(kept(&cache, &client(1, TOKEN)).is_empty());

    std::fs::write(&path, file("Two")).unwrap();
    assert_eq!(ask(&cache, &user), got("Two", ""));
    // A broken edit: the server keeps its last good version.
    std::fs::write(&path, "{").unwrap();
    assert_eq!(ask(&cache, &user), got("Two", ""));
    std::fs::write(&path, file("Two")).unwrap();

    // A revoked key loses the copy; the file removed: none.
    admin.revoke_key(&created.key.id).unwrap();
    assert_eq!(ask(&cache, &user), (vec![], code::UNAUTHORIZED.into()));
    assert!(!at.exists());
    assert_eq!(ask(&cache, &admin), got("Two", ""));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(ask(&cache, &admin), (vec![], code::NOT_FOUND.into()));
    std::fs::write(&path, file("Two")).unwrap();
    assert_eq!(ask(&cache, &admin), got("Two", ""));

    handle.kill();
    drop(rt);
    assert_eq!(ask(&cache, &admin), got("Two", code::CONNECT_FAILED));
}

/// Another server's software, a newer file or a tampered answer: what can't
/// be used never takes the last good copy's place.
#[test]
fn an_answer_that_cant_be_used_keeps_the_last_good_copy() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let by = client(l.local_addr().unwrap().port(), TOKEN);
    let answers = [
        file("One"),
        file("One").replace(r#""version":1"#, r#""version":2"#),
        file("O\u{202e}ne"),
        file("One").replace("murmur-plugins", "other"),
        "not json".into(),
    ];
    let n = answers.len();
    std::thread::spawn(move || {
        for body in answers {
            let (mut s, _) = l.accept().unwrap();
            let _ = s.read(&mut [0u8; 4096]);
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let d = tempfile::tempdir().unwrap();
    let cache = PluginsCache::new(d.path().join("c.json"));
    assert_eq!(ask(&cache, &by), got("One", ""));
    for _ in 1..n {
        assert_eq!(ask(&cache, &by), got("One", code::BAD_RESPONSE));
    }
    assert_eq!(kept(&cache, &by), ["One"]);
}
