//! Client side of the server's plugins (`murmur_protocol::plugins`, D224):
//! fetch the catalogue and keep the last good copy on disk
//! ([`crate::doc_cache`]). Shared by murmur-windows and, through murmur-ffi,
//! Android; what a person added is in their own settings and needs neither.

use std::path::PathBuf;

use murmur_core::actions::VoiceActions;
use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::plugins;
use serde::{Deserialize, Serialize};

use crate::admin::AdminClient;
use crate::doc_cache::DocCache;

#[derive(Serialize, Deserialize)]
struct AsSent {
    doc: serde_json::Value,
}

/// The on-disk copy of one server's plugins.
#[derive(Debug, Clone)]
pub struct PluginsCache(DocCache);

impl PluginsCache {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(DocCache {
            path: path.into(),
            what: "plugins",
            // No file, auth off, or older than the feature.
            none: &[code::NOT_FOUND, code::AUTH_OFF, code::UNSUPPORTED],
        })
    }

    /// `client`'s plugins as last read; none when there is no good copy.
    pub fn cached(&self, client: &AdminClient) -> VoiceActions {
        let kept = self.0.load::<AsSent>(&client.server());
        kept.map(|(s, _)| read(&s)).unwrap_or_default()
    }

    /// `client`'s plugins now, else the last good copy and why. One this
    /// build can't read never takes the good copy's place.
    pub fn refresh(&self, client: &AdminClient) -> (VoiceActions, Option<AdminError>) {
        let r = self.0.refresh(&client.server(), read, |etag| {
            let Some((doc, etag)) = client.plugins(etag)? else {
                return Ok(None);
            };
            plugins::read(&doc).map_err(|e| AdminError::new(code::BAD_RESPONSE, e))?;
            Ok(Some((AsSent { doc }, etag)))
        });
        (r.doc, r.error)
    }
}

fn read(s: &AsSent) -> VoiceActions {
    plugins::read(&s.doc).unwrap_or_default()
}
