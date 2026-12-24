//! A server's document kept on disk: fetched with `If-None-Match`, and the
//! last copy used while the server can't be reached. The team dictionary
//! ([`crate::team_dict`]), the organization setup ([`crate::org_setup`]) and
//! the plugins ([`crate::plugins`]) refresh, cache and fall back through here,
//! the same way on both apps.
//!
//! The cache file is one JSON object: `server` (`host:port`, never the key),
//! `etag` and the document's own fields. Another server's file is ignored.

use std::path::{Path, PathBuf};

use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::dictionary::valid_etag;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct CacheFile<T> {
    server: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(flatten)]
    doc: T,
}

/// A document as the server sent it, so an updated app also reads entries its
/// older build didn't know.
#[derive(Serialize, Deserialize)]
pub(crate) struct AsSent {
    pub doc: serde_json::Value,
}

/// Replace the file at `path`, creating its folder.
pub(crate) fn write_json<T: Serialize>(path: &Path, v: &T) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    // A tmp name of its own (two writers never share one), synced
    // before the rename so a crash leaves the old file or the new one.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}.{n}.tmp", std::process::id()));
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec(v).expect("serialises"))?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The on-disk copy of one kind of document.
#[derive(Debug, Clone)]
pub(crate) struct DocCache {
    pub path: PathBuf,
    /// The document in an error message.
    pub what: &'static str,
    /// The error codes that mean this server has no such document.
    pub none: &'static [&'static str],
}

/// What [`DocCache::refresh`] found.
pub(crate) struct Refreshed<P> {
    /// The document to use now, fresh or cached; the default for none.
    pub doc: P,
    /// `doc` differs from the cached copy.
    pub changed: bool,
    /// Why the server's document could not be read, or the fresh one saved.
    pub error: Option<AdminError>,
}

impl DocCache {
    /// `server`'s cached document and its ETag.
    pub fn load<T: DeserializeOwned>(&self, server: &str) -> Option<(T, Option<String>)> {
        let c: CacheFile<T> = serde_json::from_slice(&std::fs::read(&self.path).ok()?).ok()?;
        (c.server == server).then(|| (c.doc, c.etag.filter(|t| valid_etag(t))))
    }

    /// Replace the cache file.
    pub fn store<T: Serialize>(
        &self,
        server: &str,
        doc: &T,
        etag: Option<String>,
    ) -> std::io::Result<()> {
        let c = CacheFile {
            server: server.into(),
            etag: etag.filter(|t| valid_etag(t)),
            doc,
        };
        write_json(&self.path, &c)
    }

    pub fn clear(&self) {
        let _ = std::fs::remove_file(&self.path);
    }

    /// Fetch `server`'s document if it changed since the cached copy.
    /// `fetch` gets the cached ETag; `Ok(None)` = unchanged. `parse` reads
    /// what is kept on disk.
    pub fn refresh<T, P>(
        &self,
        server: &str,
        parse: impl Fn(&T) -> P,
        fetch: impl FnOnce(Option<&str>) -> Result<Option<(T, Option<String>)>, AdminError>,
    ) -> Refreshed<P>
    where
        T: Serialize + DeserializeOwned,
        P: Default + PartialEq,
    {
        let (old, etag) = match self.load(server) {
            Some((doc, etag)) => (parse(&doc), etag),
            None => Default::default(),
        };
        let (doc, error) = match fetch(etag.as_deref()) {
            Ok(Some((doc, etag))) => {
                let failed = self.store(server, &doc, etag).err();
                let error = failed.map(|e| format!("{} cache: {e}", self.what));
                let error = error.map(|m| AdminError::new(code::SERVER_ERROR, m));
                (parse(&doc), error)
            }
            // The server has none, or no longer takes this key (revoked).
            Err(e) if e.code == code::UNAUTHORIZED || self.none.contains(&e.code.as_str()) => {
                self.clear();
                (P::default(), Some(e))
            }
            // Unchanged; or offline, throttled, a server error: keep using
            // the last copy.
            r => {
                return Refreshed {
                    doc: old,
                    changed: false,
                    error: r.err(),
                }
            }
        };
        Refreshed {
            changed: doc != old,
            doc,
            error,
        }
    }
}
