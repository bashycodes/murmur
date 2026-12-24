//! Client side of the organization setup (`murmur_protocol::org_setup`,
//! D214): fetch the server's document and keep the last copy on disk
//! ([`crate::doc_cache`]). Shared by murmur-windows and, through murmur-ffi,
//! Android. What to do with the settings is the app's.
//!
//! The cache file is `{server, etag, doc}`: the document as the server sent
//! it, so an updated app also reads entries its older build didn't know.
//!
//! [`OrgState`] is what a device remembers about being set up (D222).

use std::path::{Path, PathBuf};

use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::org_setup::{OrgSetup, SpeechModelSource};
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

/// "Set up with my organization" on this device (D222), one small file next
/// to the app's settings. Its own file, so nothing that resets or replaces the
/// settings makes this look like a new device to the server.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrgState {
    /// This device's id for `murmur_protocol::sign_in`: random, made once by
    /// the app. Private: whoever knows it can end the device's access.
    pub device_id: String,
    /// The server (`host:port`) whose setup was applied; empty = none was.
    /// The setup is applied once: only the person applies it again.
    pub applied: String,
    /// The organization's name.
    pub name: String,
    /// The setup's speech model, until it is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech_model: Option<SpeechModelSource>,
}

impl OrgState {
    /// The state in `path`; a missing or broken file is a device that was
    /// never set up.
    pub fn load(path: &Path) -> Self {
        let read = std::fs::read(path).ok();
        read.and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::doc_cache::write_json(path, self)
    }

    /// `setup` came from `server` and its settings are saved in the app.
    /// Never call it without a setup: a server that has none, or doesn't
    /// answer, is "no setup yet".
    pub fn set_applied(&mut self, server: &str, setup: &OrgSetup) {
        self.applied = server.into();
        self.name = setup.name.clone().unwrap_or_default();
        self.speech_model = setup.speech_model_source.clone();
    }
}
