//! Client side of the organization setup (`murmur_protocol::org_setup`,
//! D214): fetch the server's document and keep the last copy on disk
//! ([`crate::doc_cache`]). Shared by murmur-windows and, through murmur-ffi,
//! Android. What to do with the settings is the app's.
//!
//! The cache file is `{server, etag, doc}`: the document as the server sent
//! it, so an updated app also reads entries its older build didn't know.

use std::path::PathBuf;

use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::org_setup::OrgSetup;
use serde::{Deserialize, Serialize};

use crate::admin::AdminClient;
use crate::doc_cache::DocCache;

#[derive(Serialize, Deserialize)]
struct AsSent {
    doc: serde_json::Value,
}

/// What [`OrgSetupCache::refresh`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Refresh {
    /// The setup to use, fresh or cached; the entries this build knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<OrgSetup>,
    /// `setup` differs from the cached copy.
    pub changed: bool,
    /// Why the server's setup could not be read (`setup` is then the cached
    /// copy, or none after a refused key) or saved (`setup` is the fresh
    /// one). `not_found`, `auth_off` and `unsupported` = the server has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AdminError>,
}

/// The on-disk copy of one server's organization setup.
#[derive(Debug, Clone)]
pub struct OrgSetupCache(DocCache);

impl OrgSetupCache {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(DocCache {
            path: path.into(),
            what: "organization setup",
            // No file, auth off, or older than the feature.
            none: &[code::NOT_FOUND, code::AUTH_OFF, code::UNSUPPORTED],
        })
    }

    /// Fetch `client`'s setup if it changed since the cached copy.
    pub fn refresh(&self, client: &AdminClient) -> Refresh {
        let r = self.0.refresh(
            &client.server(),
            |s: &AsSent| Some(OrgSetup::read(&s.doc).0),
            |etag| {
                Ok(client
                    .org_setup(etag)?
                    .map(|(doc, etag)| (AsSent { doc }, etag)))
            },
        );
        Refresh {
            setup: r.doc,
            changed: r.changed,
            error: r.error,
        }
    }
}
