//! The team dictionary (`murmur_protocol::dictionary`): one shared word
//! list per server that every client downloads and merges under its own
//! dictionary. Any active key reads it (`GET /v1/dictionary`, with an ETag);
//! admin keys add, replace and remove entries (`/v1/admin/dictionary`).
//!
//! Stored as `team-dictionary.json` next to `keys.json` in the state dir
//! (mode 0600, written atomically), or only in memory when the key store
//! is. Only the server writes it, one edit at a time, and readers never wait
//! for the disk. A file that does not parse is logged as an error and served
//! as an empty list, and every edit is refused (500 `store_corrupt`) so the
//! file is never overwritten: the admin repairs or removes it and restarts
//! the server.
//! The words are the admin's, not dictation text, but the log still gets
//! only counts.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Router};
use murmur_core::postprocess::word_key;
use murmur_protocol::admin::code;
use murmur_protocol::dictionary::{
    check_entry, sanitize, RemoveTeamEntry, TeamDictionary, TeamEntry, CODE_STORE_CORRUPT,
    CODE_TOO_MANY, MAX_EDIT_BODY_BYTES, MAX_ENTRIES, PATH_ADMIN_DICTIONARY, PATH_DICTIONARY,
};

use crate::etag::{conditional, etag_of, tagged};
use crate::ws::clip;
use crate::AppState;

pub const TEAM_DICTIONARY_FILE: &str = "team-dictionary.json";

/// Why an edit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// Not a term-like entry (the message says why).
    Bad(String),
    /// The list already holds [`MAX_ENTRIES`].
    TooMany,
    /// No entry with that word.
    NotFound(String),
    /// The file could not be written; nothing changed.
    Io(String),
    /// The file did not parse at start: edits would overwrite it.
    Corrupt,
}

struct Current {
    list: TeamDictionary,
    etag: String,
}

/// The team list and its ETag. File-backed or in memory.
pub struct TeamDictStore {
    path: Option<PathBuf>,
    /// The file did not parse: serve empty, refuse every edit.
    corrupt: bool,
    /// Never held while the file is written: the async threads wait for it.
    inner: Mutex<Current>,
}

fn current(list: TeamDictionary) -> Current {
    Current {
        etag: etag_of(&list),
        list,
    }
}

impl TeamDictStore {
    /// The list in `dir` (`None` = memory only). A missing file is an
    /// empty list; an unreadable one is logged, served empty and never
    /// overwritten ([`EditError::Corrupt`]).
    pub fn open(dir: Option<&Path>) -> Self {
        let path = dir.map(|d| d.join(TEAM_DICTIONARY_FILE));
        let mut corrupt = false;
        let list = match path
            .as_deref()
            .map(crate::keys::read_json::<TeamDictionary>)
        {
            Some(Ok(Some(l))) => TeamDictionary {
                entries: sanitize(&l.entries),
            },
            Some(Err(e)) => {
                tracing::error!(
                    "team dictionary: {e}; serving an empty list and refusing edits until the file is repaired or removed"
                );
                corrupt = true;
                TeamDictionary::default()
            }
            _ => TeamDictionary::default(),
        };
        if !list.entries.is_empty() {
            tracing::info!(entries = list.entries.len(), "team dictionary");
        }
        Self {
            path,
            corrupt,
            inner: Mutex::new(current(list)),
        }
    }

    /// `team-dictionary.json` (None in memory).
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Current> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The list and its ETag.
    pub fn get(&self) -> (TeamDictionary, String) {
        let g = self.lock();
        (g.list.clone(), g.etag.clone())
    }

    /// Run a read-modify-write of the list, as the key store does with its
    /// keys and under the same file lock. This store changes only once the
    /// file has, and goes on answering until then. In memory there is no file
    /// and no lock.
    fn write_locked(
        &self,
        f: impl FnOnce(&mut TeamDictionary) -> Result<(), EditError>,
    ) -> Result<(TeamDictionary, String), EditError> {
        if self.corrupt {
            return Err(EditError::Corrupt);
        }
        let Some(path) = &self.path else {
            let mut g = self.lock();
            let mut list = g.list.clone();
            f(&mut list)?;
            *g = current(list);
            return Ok((g.list.clone(), g.etag.clone()));
        };
        let dir = path.parent().unwrap_or(Path::new("."));
        crate::keys::create_dir(dir).map_err(EditError::Io)?;
        let _lock = crate::keys::lock_file(dir).map_err(EditError::Io)?;
        let old = self.get();
        let mut list = old.0.clone();
        f(&mut list)?;
        if list == old.0 {
            return Ok(old);
        }
        crate::keys::write_json(path, &list).map_err(EditError::Io)?;
        *self.lock() = current(list);
        Ok(self.get())
    }

    /// Add `e`, or replace the entry with the same word (case and spacing
    /// ignored) in place.
    pub fn upsert(&self, e: &TeamEntry) -> Result<(TeamDictionary, String), EditError> {
        let e = check_entry(e).map_err(EditError::Bad)?;
        let k = word_key(&e.word);
        self.write_locked(|list| {
            match list.entries.iter().position(|x| word_key(&x.word) == k) {
                Some(i) => list.entries[i] = e,
                None if list.entries.len() >= MAX_ENTRIES => return Err(EditError::TooMany),
                None => list.entries.push(e),
            }
            Ok(())
        })
    }

    /// Remove the entry with `word` (case and spacing ignored).
    pub fn remove(&self, word: &str) -> Result<(TeamDictionary, String), EditError> {
        let k = word_key(word);
        self.write_locked(|list| {
            let before = list.entries.len();
            list.entries.retain(|x| word_key(&x.word) != k);
            if k.is_empty() || list.entries.len() == before {
                return Err(EditError::NotFound(word.trim().to_string()));
            }
            Ok(())
        })
    }
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(PATH_DICTIONARY, get(read))
        .route(PATH_ADMIN_DICTIONARY, post(add).delete(remove))
        .layer(DefaultBodyLimit::max(MAX_EDIT_BODY_BYTES))
}

fn edit_error(e: EditError) -> Response {
    let (status, c, m) = match e {
        EditError::Bad(m) => (StatusCode::BAD_REQUEST, code::BAD_REQUEST, m),
        EditError::TooMany => (
            StatusCode::BAD_REQUEST,
            CODE_TOO_MANY,
            format!("the team dictionary is full ({MAX_ENTRIES} entries); remove one first"),
        ),
        EditError::NotFound(w) => (
            StatusCode::NOT_FOUND,
            code::NOT_FOUND,
            format!("\"{}\" is not in the team dictionary", clip(&w)),
        ),
        EditError::Corrupt => {
            tracing::error!(
                "team dictionary: edit refused, the list file does not parse; repair or remove it and restart"
            );
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                CODE_STORE_CORRUPT,
                "the server's team dictionary file is damaged; the server admin must repair or remove it".into(),
            )
        }
        EditError::Io(m) => {
            tracing::warn!("team dictionary: {m}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                code::SERVER_ERROR,
                "the server could not write its team dictionary".into(),
            )
        }
    };
    crate::admin::error(status, c, m)
}

/// The store, or the refusal (`auth_off` / 401 / 429 / 403, as the admin API).
async fn store(
    state: &AppState,
    peer: SocketAddr,
    headers: &HeaderMap,
    need_admin: bool,
) -> Result<(crate::keys::KeyRef, Arc<TeamDictStore>), Box<Response>> {
    let (key, _) = crate::admin::caller(state, peer, headers, need_admin).await?;
    // Auth on always opens the store (see `serve_with_pool`).
    let s = state.team_dict.clone().ok_or_else(|| {
        Box::new(crate::admin::error(
            StatusCode::NOT_FOUND,
            code::AUTH_OFF,
            "this server runs without keys (auth = \"none\")",
        ))
    })?;
    Ok((key, s))
}

async fn read(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Response {
    let (_, s) = match store(&state, peer, &headers, false).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let (list, etag) = s.get();
    conditional(&headers, &list, &etag)
}

async fn edit(
    me: crate::keys::KeyRef,
    s: Arc<TeamDictStore>,
    what: &'static str,
    f: impl FnOnce(&TeamDictStore) -> Result<(TeamDictionary, String), EditError> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || f(&s)).await {
        Ok(Ok((list, etag))) => {
            tracing::info!(by = %me.id, entries = list.entries.len(), "team dictionary: {what}");
            tagged(&list, &etag)
        }
        Ok(Err(e)) => edit_error(e),
        Err(e) => edit_error(EditError::Io(e.to_string())),
    }
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Box<Response>> {
    serde_json::from_slice(body).map_err(|e| {
        Box::new(crate::admin::error(
            StatusCode::BAD_REQUEST,
            code::BAD_REQUEST,
            clip(&e.to_string()),
        ))
    })
}

async fn add(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Auth first: a stranger's bad body is a 401, not a 400.
    let ((me, s), e) = match store(&state, peer, &headers, true)
        .await
        .and_then(|x| Ok((x, parse::<TeamEntry>(&body)?)))
    {
        Ok(x) => x,
        Err(r) => return *r,
    };
    edit(me, s, "entry saved", move |s| s.upsert(&e)).await
}

async fn remove(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let ((me, s), r) = match store(&state, peer, &headers, true)
        .await
        .and_then(|x| Ok((x, parse::<RemoveTeamEntry>(&body)?)))
    {
        Ok(x) => x,
        Err(r) => return *r,
    };
    edit(me, s, "entry removed", move |s| s.remove(&r.word)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(w: &str, r: Option<&str>) -> TeamEntry {
        TeamEntry {
            word: w.into(),
            replacement: r.map(Into::into),
        }
    }

    #[test]
    fn upsert_replaces_the_same_word_in_place_and_changes_the_etag() {
        let s = TeamDictStore::open(None);
        let (_, t0) = s.get();
        s.upsert(&e("Zephyr", None)).unwrap();
        let (_, t1) = s.upsert(&e("acme", Some("AcmeCorp"))).unwrap();
        assert_ne!(t0, t1);
        let (l, t2) = s.upsert(&e(" ZEPHYR ", Some("ZephyrCo"))).unwrap();
        assert_eq!(
            l.entries,
            [e("ZEPHYR", Some("ZephyrCo")), e("acme", Some("AcmeCorp"))]
        );
        assert_ne!(t1, t2);
        // The same entry again: nothing changes.
        let (_, t3) = s.upsert(&e("ZEPHYR", Some("ZephyrCo"))).unwrap();
        assert_eq!(t2, t3);
        assert!(matches!(s.upsert(&e("<b>", None)), Err(EditError::Bad(_))));
        assert_eq!(s.remove("nope"), Err(EditError::NotFound("nope".into())));
        let (l, _) = s.remove("Zephyr").unwrap();
        assert_eq!(l.entries, [e("acme", Some("AcmeCorp"))]);
    }

    #[test]
    fn the_list_is_capped() {
        let s = TeamDictStore::open(None);
        for i in 0..MAX_ENTRIES {
            s.upsert(&e(&format!("w{i}"), None)).unwrap();
        }
        assert_eq!(s.upsert(&e("one more", None)), Err(EditError::TooMany));
        // Replacing an existing word still works when full.
        assert!(s.upsert(&e("w0", Some("W0"))).is_ok());
    }

    #[test]
    fn persists_and_reopens_with_the_same_etag() {
        let d = tempfile::tempdir().unwrap();
        let s = TeamDictStore::open(Some(d.path()));
        let (_, etag) = s.upsert(&e("Quillon", None)).unwrap();
        let again = TeamDictStore::open(Some(d.path()));
        assert_eq!(
            again.get(),
            (
                TeamDictionary {
                    entries: vec![e("Quillon", None)]
                },
                etag
            )
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(s.path().unwrap())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(m & 0o777, 0o600);
        }
        // A broken file is served empty and never overwritten.
        let file = d.path().join(TEAM_DICTIONARY_FILE);
        std::fs::write(&file, "not json").unwrap();
        let broken = TeamDictStore::open(Some(d.path()));
        assert!(broken.get().0.entries.is_empty());
        assert_eq!(broken.upsert(&e("Velloria", None)), Err(EditError::Corrupt));
        assert_eq!(broken.remove("Quillon"), Err(EditError::Corrupt));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
    }

    /// The apps read the list on the server's async threads: on a slow disk
    /// none of them may wait for an edit to be written.
    #[test]
    fn saving_an_edit_holds_up_no_reader() {
        let d = tempfile::tempdir().unwrap();
        let s = TeamDictStore::open(Some(d.path()));
        let file = d.path().join(TEAM_DICTIONARY_FILE);
        let writing = || {
            let mut files = std::fs::read_dir(d.path()).unwrap();
            files.any(|f| f.unwrap().path().extension().is_some_and(|x| x == "tmp"))
        };
        // The list can be read while its new file is being written: a short
        // moment, so more than one try.
        let read = (0..20).any(|i| {
            let _ = std::fs::remove_file(&file);
            std::thread::scope(|t| {
                let save = t.spawn(|| s.upsert(&e(&format!("w{i}"), None)).unwrap());
                let mut free = false;
                while !free && !save.is_finished() {
                    free = writing() && s.inner.try_lock().is_ok() && !file.exists();
                }
                free
            })
        });
        assert!(read, "the list was locked during every save");
    }

    #[test]
    fn edits_at_once_lose_none() {
        let d = tempfile::tempdir().unwrap();
        for dir in [Some(d.path()), None] {
            let s = TeamDictStore::open(dir);
            std::thread::scope(|t| {
                for w in ["a", "b", "c", "d"] {
                    let s = &s;
                    t.spawn(move || {
                        for i in 0..10 {
                            s.upsert(&e(&format!("{w}{i}"), None)).unwrap();
                        }
                    });
                }
            });
            let now = s.get();
            assert_eq!(now.0.entries.len(), 40);
            if dir.is_some() {
                assert_eq!(TeamDictStore::open(dir).get(), now);
            }
        }
    }

    #[test]
    fn an_edit_that_cannot_be_saved_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let s = TeamDictStore::open(Some(d.path()));
        let before = s.upsert(&e("Quillon", None)).unwrap();
        // A folder is in the way.
        let file = d.path().join(TEAM_DICTIONARY_FILE);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let failed = s.upsert(&e("Velloria", None));
        assert!(matches!(failed, Err(EditError::Io(_))), "{failed:?}");
        let failed = s.remove("Quillon");
        assert!(matches!(failed, Err(EditError::Io(_))), "{failed:?}");
        assert_eq!(s.get(), before);
        std::fs::remove_dir(&file).unwrap();
        let after = s.upsert(&e("Velloria", None)).unwrap();
        assert_eq!(after.0.entries.len(), 2);
        assert_eq!(TeamDictStore::open(Some(d.path())).get(), after);
    }
}
