//! Client side of the organization setup (`murmur_protocol::org_setup`,
//! D214): fetch the server's document and keep the last copy on disk
//! ([`crate::doc_cache`]). Shared by murmur-windows and, through murmur-ffi,
//! Android. What to do with the settings is the app's.
//!
//! The cache file is `{server, etag, doc}`: the document as the server sent
//! it, so an updated app also reads entries its older build didn't know.
//!
//! [`fetch`] is for setting a device up with it (D222), and [`OrgState`] what
//! the device remembers about that.

use std::path::{Path, PathBuf};

use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::org_setup::{OrgSetup, SpeechModelSource};
use serde::{Deserialize, Serialize};

use crate::admin::AdminClient;
use crate::doc_cache::{AsSent, DocCache};
use crate::org_connect::{line, Failure, NO_SETUP};

/// The server has none: no file, no keys, or older than the feature.
const NONE: &[&str] = &[code::NOT_FOUND, code::AUTH_OFF, code::UNSUPPORTED];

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
            none: NONE,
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

/// The server's setup as it is now, or why there is none to apply
/// ([`NO_SETUP`] when the server has none).
pub fn fetch(client: &AdminClient) -> Result<OrgSetup, Failure> {
    let doc = client.org_setup(None).map_err(|e| {
        if NONE.contains(&e.code.as_str()) {
            Failure::new(NO_SETUP, line(&AdminError::new(code::NOT_FOUND, "")))
        } else {
            e.into()
        }
    })?;
    Ok(doc
        .map(|(doc, _)| OrgSetup::read(&doc).0)
        .unwrap_or_default())
}

/// Step 2 (D222): the setup whose settings go into the app, and whether they
/// go in now ([`OrgState::applies`]); if not, it only says what is still to do.
pub fn next(
    client: &AdminClient,
    state: &OrgState,
    again: bool,
) -> Result<(OrgSetup, bool), Failure> {
    let now = state.applies(&client.server(), again);
    let setup = match fetch(client) {
        // Applied, and gone from the server since.
        Err(e) if !now && e.code == NO_SETUP => OrgSetup::default(),
        r => r?,
    };
    Ok((setup, now))
}

/// Step 3 (D222): where the speech model that is still to be installed comes
/// from; `None` = nothing is left to install. The server says it on every try:
/// an admin may have corrected it. After the install: [`model_installed`].
pub fn pending_model(
    client: &AdminClient,
    path: &Path,
) -> Result<Option<SpeechModelSource>, Failure> {
    if !OrgState::load(path).model_pending {
        return Ok(None);
    }
    let source = fetch(client)?.speech_model_source;
    if source.is_none() {
        model_installed(path)?;
    }
    Ok(source)
}

/// The setup's speech model is in use, or it no longer names one.
pub fn model_installed(path: &Path) -> Result<(), String> {
    let mut state = OrgState::load(path);
    state.model_pending = false;
    state.save(path)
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
    /// The setup's speech model isn't installed yet. Which one it is, the
    /// server says on every try: an admin may have corrected it.
    pub model_pending: bool,
}

impl OrgState {
    /// The state in `path`; a missing or broken file is a device that was
    /// never set up.
    pub fn load(path: &Path) -> Self {
        let read = std::fs::read(path).ok();
        read.and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        crate::doc_cache::write_json(path, self)
            .map_err(|e| format!("Murmur can't save its settings: {e}"))
    }

    /// This device's id for the server: the one in `path`, or else the random
    /// `new`, saved before it is first sent. So every later sign-in, also
    /// after one that failed, is the same device to the server (D220).
    pub fn device_id(path: &Path, new: String) -> Result<String, String> {
        let mut state = Self::load(path);
        if state.device_id.is_empty() {
            state.device_id = new;
            state.save(path)?;
        }
        Ok(state.device_id)
    }

    /// Whether `server`'s settings go into the app now: once, and after that
    /// only when the person asks (`again`).
    pub fn applies(&self, server: &str, again: bool) -> bool {
        again || self.applied.is_empty() || self.applied != server
    }

    /// `setup` came from `server` and its settings are saved in the app.
    /// Never call it without a setup: a server that has none, or doesn't
    /// answer, is "no setup yet".
    pub fn set_applied(&mut self, server: &str, setup: &OrgSetup) {
        self.applied = server.into();
        self.name = setup.name.clone().unwrap_or_default();
        self.model_pending = setup.speech_model_source.is_some();
    }
}
