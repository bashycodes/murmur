//! D162: every HTTP/TLS client is built by murmur-tls, so all of them trust
//! the OS store. A client built anywhere else would silently fall back to
//! Mozilla's roots only and fail behind a company CA.

use std::path::Path;

const FORBIDDEN: &[&str] = &[
    "Client::builder(",
    "Client::new(",
    "ClientBuilder::new(",
    "TLS_SERVER_ROOTS",
    "RootCertStore {",
    "RootCertStore::empty(",
    "ureq::",
    "connect_async_tls",
    "client_async_tls",
    "Connector::Rustls",
];

/// `pat` in `line`, not as the tail of a longer name (`LibraryClient::new(`).
fn contains_word(line: &str, pat: &str) -> bool {
    line.match_indices(pat).any(|(i, _)| {
        !line[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

fn scan(dir: &Path, hits: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !matches!(
                name.as_str(),
                "target" | "node_modules" | "murmur-tls" | ".git"
            ) {
                scan(&p, hits);
            }
        } else if name.ends_with(".rs") {
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            for (i, line) in text.lines().enumerate() {
                if FORBIDDEN.iter().any(|f| contains_word(line, f)) {
                    hits.push(format!("{}:{}: {}", p.display(), i + 1, line.trim()));
                }
            }
        }
    }
}

#[test]
fn no_http_client_is_built_outside_murmur_tls() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut hits = Vec::new();
    scan(&root.join("crates"), &mut hits);
    scan(&root.join("apps/murmur-windows/src"), &mut hits);
    assert!(
        hits.is_empty(),
        "build HTTP clients with murmur_tls::reqwest_builder() and roots with \
         murmur_tls::root_store() (D162):\n{}",
        hits.join("\n")
    );
}
