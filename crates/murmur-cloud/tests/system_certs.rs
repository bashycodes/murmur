//! D162: a server whose certificate comes from a CA the device does not
//! trust fails with its own kind (`cert_untrusted`, naming the host), and
//! succeeds once that CA is among the trusted roots (the OS store, or
//! Android's `AndroidCAStore` via `murmur_tls::add_roots`).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use murmur_cloud::http::{self, CloudError};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

/// A company-style CA and a `localhost` leaf it signed.
fn company_ca() -> (Vec<u8>, rustls::ServerConfig) {
    let ca_key = rcgen::KeyPair::generate().unwrap();
    let mut ca = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    ca.distinguished_name
        .push(rcgen::DnType::CommonName, "Example Corp Test CA");
    let ca = ca.self_signed(&ca_key).unwrap();
    let leaf_key = rcgen::KeyPair::generate().unwrap();
    let leaf = rcgen::CertificateParams::new(vec!["localhost".to_string()])
        .unwrap()
        .signed_by(&leaf_key, &ca, &ca_key)
        .unwrap();
    let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![leaf.der().clone(), ca.der().clone()],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
    )
    .unwrap();
    (ca.der().to_vec(), cfg)
}

/// HTTPS on loopback: every connection that completes a handshake gets
/// `200 {"ok":true}`.
fn serve(cfg: rustls::ServerConfig) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let cfg = Arc::new(cfg);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let conn = rustls::ServerConnection::new(cfg.clone()).unwrap();
            let mut tls = rustls::StreamOwned::new(conn, s);
            let mut req = Vec::new();
            let mut buf = [0u8; 1024];
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                match tls.read(&mut buf) {
                    Ok(n) if n > 0 => req.extend_from_slice(&buf[..n]),
                    _ => break,
                }
            }
            if req.is_empty() {
                continue; // the client rejected our certificate
            }
            let body = br#"{"ok":true}"#;
            let _ = write!(
                tls,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = tls.write_all(body);
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    port
}

#[test]
fn an_untrusted_ca_is_a_certificate_error_until_the_device_trusts_it() {
    let (ca_der, cfg) = company_ca();
    let url = format!("https://localhost:{}/v1/models?k=secret", serve(cfg));
    let deadline = || Instant::now() + Duration::from_secs(10);

    let e = http::send(http::client().get(&url), deadline()).unwrap_err();
    assert!(matches!(e, CloudError::Certificate(_)), "{e:?}");
    assert_eq!(e.code(), "cert_untrusted");
    let text = e.to_string();
    assert!(
        text.starts_with("localhost's certificate isn't trusted by this device: install"),
        "{text}"
    );
    assert!(
        !text.contains("secret") && !text.contains("OpenRouter"),
        "{text}"
    );

    murmur_tls::add_roots([ca_der]);
    let r = http::send(http::client().get(&url), deadline()).unwrap();
    assert_eq!(http::json(r).unwrap(), serde_json::json!({"ok": true}));
}
