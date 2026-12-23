//! Client side of the team dictionary (`murmur_protocol::dictionary`):
//! fetch the server's list with `If-None-Match`, keep the last copy on disk,
//! and use that copy while the server can't be reached. Shared by
//! murmur-windows and, through murmur-ffi, Android, so both apps refresh,
//! cache and fall back the same way.
//!
//! The cache file is one JSON object `{server, etag, entries}`: the list of
//! the server it came from (`host:port`), never the key. A cache from
//! another server is ignored (switching servers drops the old team list).
//! What is read or downloaded passes `dictionary::sanitize` first.

use std::path::{Path, PathBuf};

use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::dictionary::{sanitize, TeamDictionary, TeamEntry};
use serde::Serialize;

use crate::admin::AdminClient;
use crate::doc_cache::DocCache;

fn clean(list: &TeamDictionary) -> TeamDictionary {
    TeamDictionary {
        entries: sanitize(&list.entries),
    }
}

/// What [`TeamDictCache::refresh`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Refresh {
    /// The list to use now: fresh, or the cached copy.
    pub entries: Vec<TeamEntry>,
    /// `entries` differ from the cached copy.
    pub changed: bool,
    /// Why the server's list could not be read; `entries` is then the
    /// cached copy (or empty when the server has no team dictionary).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AdminError>,
}

/// The on-disk copy of one server's team dictionary.
#[derive(Debug, Clone)]
pub struct TeamDictCache(DocCache);

impl TeamDictCache {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(DocCache {
            path: path.into(),
            what: "team dictionary",
            // Auth off, or older than the feature.
            none: &[code::AUTH_OFF, code::UNSUPPORTED],
        })
    }

    pub fn path(&self) -> &Path {
        &self.0.path
    }

    /// The cached list of `server` (`host:port`); empty for none or
    /// another server's.
    pub fn load(&self, server: &str) -> Vec<TeamEntry> {
        let cached = self.0.load::<TeamDictionary>(server);
        cached.map_or_else(Vec::new, |(l, _)| sanitize(&l.entries))
    }

    /// Save `list` as `server`'s current copy (after a fetch or an edit).
    /// Returns the sanitized entries.
    pub fn store(
        &self,
        server: &str,
        list: &TeamDictionary,
        etag: Option<String>,
    ) -> std::io::Result<Vec<TeamEntry>> {
        let list = clean(list);
        self.0.store(server, &list, etag)?;
        Ok(list.entries)
    }

    /// Forget the cached list (no server set any more).
    pub fn clear(&self) {
        self.0.clear();
    }

    /// Fetch `client`'s list if it changed since the cached copy.
    pub fn refresh(&self, client: &AdminClient) -> Refresh {
        self.refresh_with(&client.server(), |etag| client.team_dictionary(etag))
    }

    /// Cache the list an admin edit answered with (`AdminClient::add_team_entry`
    /// / `remove_team_entry`), so the editing app uses it at once. Returns the
    /// entries to use.
    pub fn edited(
        &self,
        client: &AdminClient,
        answer: &(TeamDictionary, Option<String>),
    ) -> Vec<TeamEntry> {
        let (list, etag) = answer;
        self.store(&client.server(), list, etag.clone())
            .unwrap_or_else(|_| sanitize(&list.entries))
    }

    /// [`Self::refresh`] with the fetch given (tests). `fetch` gets the
    /// cached ETag and answers like `AdminClient::team_dictionary`.
    pub fn refresh_with(
        &self,
        server: &str,
        fetch: impl FnOnce(Option<&str>) -> Result<Option<(TeamDictionary, Option<String>)>, AdminError>,
    ) -> Refresh {
        let r = self.0.refresh(
            server,
            |l: &TeamDictionary| sanitize(&l.entries),
            |etag| Ok(fetch(etag)?.map(|(l, etag)| (clean(&l), etag))),
        );
        Refresh {
            entries: r.doc,
            changed: r.changed,
            error: r.error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "192.0.2.1:7313";

    fn e(w: &str) -> TeamEntry {
        TeamEntry {
            word: w.into(),
            replacement: None,
        }
    }

    fn list(words: &[&str]) -> TeamDictionary {
        TeamDictionary {
            entries: words.iter().map(|w| e(w)).collect(),
        }
    }

    fn cache() -> (tempfile::TempDir, TeamDictCache) {
        let d = tempfile::tempdir().unwrap();
        let c = TeamDictCache::new(d.path().join("cache").join("team-dictionary.json"));
        (d, c)
    }

    #[test]
    fn first_fetch_caches_and_the_next_sends_the_etag() {
        let (_d, c) = cache();
        let r = c.refresh_with(SERVER, |etag| {
            assert_eq!(etag, None);
            Ok(Some((list(&["Quillon"]), Some("\"t1\"".into()))))
        });
        assert_eq!(
            (r.entries.clone(), r.changed, r.error),
            (vec![e("Quillon")], true, None)
        );
        // 304: the cached copy, unchanged.
        let r = c.refresh_with(SERVER, |etag| {
            assert_eq!(etag, Some("\"t1\""));
            Ok(None)
        });
        assert_eq!((r.entries, r.changed), (vec![e("Quillon")], false));
        // A new list replaces it.
        let r = c.refresh_with(SERVER, |_| {
            Ok(Some((list(&["Brixwell"]), Some("\"t2\"".into()))))
        });
        assert_eq!((r.entries, r.changed), (vec![e("Brixwell")], true));
        assert_eq!(c.load(SERVER), vec![e("Brixwell")]);
    }

    #[test]
    fn offline_uses_the_cache_and_no_team_list_clears_it() {
        let (_d, c) = cache();
        c.store(SERVER, &list(&["Velloria"]), Some("\"t\"".into()))
            .unwrap();
        let r = c.refresh_with(SERVER, |_| {
            Err(AdminError::new(code::CONNECT_FAILED, "can't reach"))
        });
        assert_eq!(r.entries, vec![e("Velloria")]);
        assert_eq!(r.error.unwrap().code, code::CONNECT_FAILED);
        let r = c.refresh_with(SERVER, |_| Err(AdminError::new(code::THROTTLED, "")));
        assert_eq!(r.entries, vec![e("Velloria")], "a lockout keeps the copy");
        // An old server (no route) or auth off: no team list at all.
        let r = c.refresh_with(SERVER, |_| Err(AdminError::new(code::UNSUPPORTED, "")));
        assert_eq!((r.entries.is_empty(), r.changed), (true, true));
        assert!(c.load(SERVER).is_empty());
    }

    #[test]
    fn a_revoked_key_clears_the_copy() {
        let (_d, c) = cache();
        c.store(SERVER, &list(&["Velloria"]), None).unwrap();
        let r = c.refresh_with(SERVER, |_| Err(AdminError::new(code::UNAUTHORIZED, "")));
        assert_eq!((r.entries.is_empty(), r.changed), (true, true));
        assert_eq!(r.error.unwrap().code, code::UNAUTHORIZED);
        assert!(c.load(SERVER).is_empty() && !c.path().exists());
    }

    #[test]
    fn a_malformed_etag_is_never_stored_or_sent() {
        let (_d, c) = cache();
        c.store(
            SERVER,
            &list(&["Velloria"]),
            Some("\"a\"\r\nX-Evil: 1".into()),
        )
        .unwrap();
        let mut sent = Some("unset".to_string());
        c.refresh_with(SERVER, |t| {
            sent = t.map(str::to_string);
            Ok(None)
        });
        assert_eq!(sent, None);
        // A hand-edited cache with a bad one: read as none.
        let bad = serde_json::json!({"server": SERVER, "etag": "\"x\"\n", "entries": [{"word": "Velloria"}]});
        std::fs::write(c.path(), bad.to_string()).unwrap();
        c.refresh_with(SERVER, |t| {
            sent = t.map(str::to_string);
            Ok(None)
        });
        assert_eq!(sent, None);
        assert_eq!(c.load(SERVER), vec![e("Velloria")]);
    }

    #[test]
    fn a_store_leaves_no_tmp_file() {
        let (d, c) = cache();
        c.store(SERVER, &list(&["Velloria"]), None).unwrap();
        c.store(SERVER, &list(&["Quillon"]), None).unwrap();
        let names: Vec<_> = std::fs::read_dir(d.path().join("cache"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["team-dictionary.json"]);
        assert_eq!(c.load(SERVER), vec![e("Quillon")]);
    }

    #[test]
    fn another_servers_cache_is_ignored_and_bad_entries_dropped() {
        let (_d, c) = cache();
        c.store(SERVER, &list(&["Velloria"]), Some("\"t\"".into()))
            .unwrap();
        assert!(c.load("198.51.100.7:7313").is_empty());
        // No ETag is sent for another server's copy.
        let r = c.refresh_with("198.51.100.7:7313", |etag| {
            assert_eq!(etag, None);
            Ok(Some((list(&["Orvane", "<b>x</b>", "orvane"]), None)))
        });
        assert_eq!(r.entries, vec![e("Orvane")]);
        // A broken file is an empty cache.
        std::fs::write(c.path(), "not json").unwrap();
        assert!(c.load(SERVER).is_empty());
    }
}
