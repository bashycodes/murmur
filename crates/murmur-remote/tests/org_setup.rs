//! The organization setup client against a real in-process murmur-server:
//! fetch, 304, an edit, a revoked key, no file, and the cached copy offline.

use murmur_core::config::{AsrBackend, CleanupLevel, ModelConfig};
use murmur_protocol::admin::code;
use murmur_remote::admin::AdminClient;
use murmur_remote::org_setup::OrgSetupCache;
use murmur_router::ServerConfig;

const TOKEN: &str = "test-token-0123456789abcdef";

#[test]
fn fetch_cache_304_and_offline() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("org-setup.toml");
    let cfg = murmur_server::Config {
        bind: vec!["127.0.0.1:0".into()],
        token: Some(TOKEN.into()),
        model: ModelConfig {
            asr_backend: AsrBackend::Mock { text: "x".into() },
            ..Default::default()
        },
        org_setup: Some(file.clone()),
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
    let client = |token: &str| {
        let cfg = ServerConfig {
            host: "127.0.0.1".into(),
            port: handle.addr().port(),
            token: token.into(),
            connect_timeout_ms: 500,
            ..Default::default()
        };
        AdminClient::new(cfg, "test")
    };
    let admin = client(TOKEN);
    let created = admin.create_key("phone", false).unwrap();
    let user = client(&created.secret);
    let path = d.path().join("app").join("org-setup.json");
    let cache = OrgSetupCache::new(&path);

    // No file: none, and the code says so.
    let r = cache.refresh(&user);
    assert_eq!((r.setup, r.changed), (None, false));
    assert_eq!(r.error.unwrap().code, code::NOT_FOUND);

    std::fs::write(&file, "name = \"Example Org\"\ncleanup_level = \"light\"\n").unwrap();
    let r = cache.refresh(&user);
    assert_eq!((r.changed, r.error), (true, None));
    let setup = r.setup.unwrap();
    assert_eq!(setup.cleanup_level, Some(CleanupLevel::Light));
    // Unchanged: a 304, the cached copy.
    let cached: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(user.org_setup(cached["etag"].as_str()).unwrap(), None);
    let r = cache.refresh(&user);
    assert_eq!((r.setup.as_ref(), r.changed), (Some(&setup), false));

    // An entry a newer server sent was cached whole; what this build knows
    // is read from it, and another server's cache not at all.
    let mut newer = cached.clone();
    newer["doc"]["hologram"] = true.into();
    std::fs::write(&path, newer.to_string()).unwrap();
    assert_eq!(cache.refresh(&user).setup.as_ref(), Some(&setup));
    newer["server"] = "198.51.100.7:7313".into();
    std::fs::write(&path, newer.to_string()).unwrap();
    assert!(cache.refresh(&user).changed);

    std::fs::write(&file, "name = \"Other Org\"\n").unwrap();
    let r = cache.refresh(&user);
    assert!(r.changed);
    assert_eq!(r.setup.unwrap().name.as_deref(), Some("Other Org"));

    // A revoked key loses the copy.
    admin.revoke_key(&created.key.id).unwrap();
    let r = cache.refresh(&user);
    assert_eq!((r.setup, r.changed), (None, true));
    assert_eq!(r.error.unwrap().code, code::UNAUTHORIZED);
    assert!(!path.exists());

    // The server gone: the last copy, and why. The file removed: none.
    assert!(cache.refresh(&admin).setup.is_some());
    std::fs::remove_file(&file).unwrap();
    assert_eq!(cache.refresh(&admin).setup, None);
    assert!(!path.exists());
    std::fs::write(&file, "name = \"Other Org\"\n").unwrap();
    cache.refresh(&admin);
    handle.kill();
    drop(rt);
    let r = cache.refresh(&admin);
    assert_eq!(r.setup.unwrap().name.as_deref(), Some("Other Org"));
    assert_eq!(r.error.unwrap().code, code::CONNECT_FAILED);
}

/// A server older than the feature has no such route: a 404 without a body.
#[test]
fn an_old_server_says_it_offers_none() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = ServerConfig {
        host: "127.0.0.1".into(),
        port: l.local_addr().unwrap().port(),
        token: TOKEN.into(),
        ..Default::default()
    };
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let _ = s.read(&mut [0u8; 4096]);
        let _ = s
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    let d = tempfile::tempdir().unwrap();
    let r = OrgSetupCache::new(d.path().join("c.json")).refresh(&AdminClient::new(cfg, "test"));
    assert_eq!((r.setup, r.changed), (None, false));
    let e = r.error.unwrap();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(e.message.contains("organization setup"), "{}", e.message);
}
