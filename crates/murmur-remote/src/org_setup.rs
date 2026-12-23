//! Client side of the organization setup (`murmur_protocol::org_setup`,
//! D214): fetch the server's document with `If-None-Match` and keep the last
//! copy on disk. Shared by murmur-windows and, through murmur-ffi, Android.
//! Applying the settings (once, as defaults) is the app's.
//!
//! The cache file is `{server, etag, doc}`: the document as the server sent
//! it, so an updated app also reads entries its older build didn't know. It
//! never holds the key, and another server's cache is ignored.

use std::path::PathBuf;

use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::dictionary::valid_etag;
use murmur_protocol::org_setup::OrgSetup;
use serde::{Deserialize, Serialize};

use crate::admin::AdminClient;
use crate::team_dict::write_cache;

#[derive(Debug, Serialize, Deserialize)]
struct CacheFile {
    server: String,
    etag: Option<String>,
    doc: serde_json::Value,
}

/// What [`OrgSetupCache::refresh`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Refresh {
    /// The setup to use, fresh or cached. `None` without an error: the
    /// server has none (no file, no keys, or older than the feature).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<OrgSetup>,
    /// `setup` differs from the cached copy.
    pub changed: bool,
    /// Why the server could not be asked; `setup` is then the cached copy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AdminError>,
}

/// The on-disk copy of one server's organization setup.
#[derive(Debug, Clone)]
pub struct OrgSetupCache {
    path: PathBuf,
}

impl OrgSetupCache {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn read(&self, server: &str) -> Option<CacheFile> {
        let c: CacheFile = serde_json::from_slice(&std::fs::read(&self.path).ok()?).ok()?;
        (c.server == server).then_some(c)
    }

    /// Fetch `client`'s setup if it changed since the cached copy.
    pub fn refresh(&self, client: &AdminClient) -> Refresh {
        let server = client.server();
        let cached = self.read(&server);
        let old = cached.as_ref().map(|c| OrgSetup::known(&c.doc));
        let etag = cached.as_ref().and_then(|c| c.etag.as_deref());
        let (setup, error) = match client.org_setup(etag.filter(|t| valid_etag(t))) {
            Ok(Some((doc, etag))) => {
                let setup = OrgSetup::known(&doc);
                let stored = write_cache(&self.path, &CacheFile { server, etag, doc });
                let error = stored.err().map(|e| {
                    AdminError::new(code::SERVER_ERROR, format!("organization setup cache: {e}"))
                });
                (Some(setup), error)
            }
            Ok(None) => (old.clone(), None),
            Err(e) => match e.code.as_str() {
                code::NOT_FOUND | code::AUTH_OFF | code::UNSUPPORTED | code::UNAUTHORIZED => {
                    let _ = std::fs::remove_file(&self.path);
                    (None, Some(e).filter(|e| e.code == code::UNAUTHORIZED))
                }
                // Offline, throttled, a server error: keep the last copy.
                _ => (old.clone(), Some(e)),
            },
        };
        Refresh {
            changed: setup != old,
            setup,
            error,
        }
    }
}
