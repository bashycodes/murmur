//! Named keys (D38): many bearer secrets instead of one shared token.
//!
//! A key is a secret handed to one person or device, with a name, a stable
//! opaque id, an admin flag and usage counters. The server stores only the
//! SHA-256 of each secret; the secret itself is printed once by
//! `murmur-server keys add` and never written anywhere.
//!
//! Two files in the server's state directory, both mode 0600 and written
//! atomically (temp file + rename):
//!
//! * `keys.json`: the key records. Written by the `murmur-server keys` CLI
//!   and by the server (admin API, D39; `token_file` import; AI key
//!   sign-in, D220). `keys import` (D236) gets keys, or their SHA-256, from
//!   another system's list. Every
//!   read-modify-write holds an exclusive lock on `keys.json.lock` and
//!   re-reads the file under it, so two writers never lose each other's
//!   change. A running server re-reads it when it changes (one `stat` per
//!   authentication), so `keys add` / `keys revoke` take effect on the
//!   next connection without a restart. An open connection asks again every
//!   [`RECHECK`], so a revoke ends it too (D227).
//! * `key-usage.json`: per-key counters (last used, last connected,
//!   client, dictations, audio). Written only by the server, batched ([`KeyStore::flush`]).
//!   Never text or audio (D17).
//!
//! Interface: [`KeyStore::authenticate`] (secret → [`KeyRef`]),
//! [`KeyStore::is_ending`], [`KeyStore::settled`], [`KeyStore::is_active`], [`KeyStore::add`], [`KeyStore::sign_in`], [`KeyStore::revoke`],
//! [`KeyStore::revoke_signed_in`], [`KeyStore::import`], [`KeyStore::record_client`] /
//! [`KeyStore::record_dictation`] / [`KeyStore::record_clean`], [`KeyStore::list`], [`KeyStore::flush`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const KEYS_FILE: &str = "keys.json";
pub const USAGE_FILE: &str = "key-usage.json";
/// Lock file serialising writers of `keys.json` (CLI and server, D39) and the
/// server's edits of the team dictionary beside it.
pub const LOCK_FILE: &str = "keys.json.lock";
/// The name the imported `token_file` secret gets.
pub const OWNER: &str = "owner";
/// `Key::origin` of the key imported from `token_file`.
const ORIGIN_TOKEN_FILE: &str = "token_file";
/// `Key::origin` of a key added by [`KeyStore::import`].
const ORIGIN_IMPORT: &str = "import";
const FORMAT_VERSION: u32 = 1;
/// Keys issued by AI key sign-in that are kept, revoked ones included (D220):
/// someone with one good AI key can make up device ids, and the admins' key
/// list must still load (clients refuse one over 1 MiB).
pub const MAX_SIGNED_IN: usize = 1000;
/// How often an open connection asks whether its key still works (D227).
pub const RECHECK: Duration = Duration::from_secs(2);
/// How soon to ask again when the store was busy ([`KeyStore::is_active`],
/// [`KeyStore::settled`]). Connections opened together ask at the same moment
/// and keep each other out, so waiting for the next [`RECHECK`] could go wrong
/// every time.
pub const RECHECK_BUSY: Duration = Duration::from_millis(100);

/// One key record as stored in `keys.json`.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Key {
    /// Stable, opaque (`k-` + 16 random hex digits); never reused.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub admin: bool,
    /// SHA-256 of the secret, lowercase hex.
    pub hash: String,
    /// Unix seconds.
    pub created: u64,
    /// Unix seconds; a revoked key is kept (its id and usage stay) but
    /// never authenticates again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked: Option<u64>,
    /// `"token_file"` for the key imported from the old single token: its
    /// hash follows that file when it is regenerated (`gen-token`).
    /// `"import"` for one from another system's list (D236).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Also a key for the organization's AI server (`keys import --ai`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ai_key: bool,
    /// Revoked by `keys import --prune`, not by an admin: the next import that
    /// lists the key brings it back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pruned: bool,
    /// Only on a key issued by an AI key sign-in (D220): SHA-256 of the
    /// app's random device id, so the same device gets the same key record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

impl Key {
    pub fn active(&self) -> bool {
        self.revoked.is_none()
    }

    /// An active key made by AI key sign-in (D220). The record says so, not
    /// the name: an admin may call a key `signin-x` too.
    pub fn active_sign_in(&self) -> bool {
        self.active() && !self.admin && self.device.is_some()
    }

    /// One `import` revoked can still come back, so an admin may revoke it.
    fn revocable(&self) -> bool {
        self.active() || self.pruned
    }

    fn imported(&self) -> bool {
        self.origin.as_deref() == Some(ORIGIN_IMPORT)
    }

    fn unlisted(&self, listed: &HashSet<&str>) -> bool {
        self.active() && self.imported() && !listed.contains(self.hash.as_str())
    }
}

/// Without the hashes: this may end up in a log.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Key")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("admin", &self.admin)
            .field("revoked", &self.revoked)
            .finish_non_exhaustive()
    }
}

/// A line of the list [`KeyStore::import`] takes. No `Debug`: it has the hash.
pub struct Listed {
    name: String,
    hash: String,
}

/// What [`KeyStore::import`] did, in keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Imported {
    /// New, or back after `prune` had revoked them.
    pub added: usize,
    pub already_there: usize,
    pub revoked: usize,
    /// Listed, but an admin revoked them.
    pub still_revoked: usize,
}

/// Usage counters of one key (`key-usage.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Usage {
    /// Unix seconds of the last real use: a finished dictation, a
    /// text-only cleanup or a model download. Admin page visits and
    /// connection checks don't count.
    pub last_used: Option<u64>,
    /// Unix seconds of the last authenticated request of any kind. Files
    /// written before the split call it `last_seen`; `last_used` is then
    /// unknown until the key is used again.
    #[serde(alias = "last_seen")]
    pub last_connected: Option<u64>,
    /// `hello.client` of the last connection (e.g. `murmur-android 0.12.0`).
    pub client: Option<String>,
    pub dictations: u64,
    pub audio_ms: u64,
    /// Model library downloads (D40): requests that sent bytes, and the
    /// bytes sent (a resumed download counts again, with its own bytes).
    pub downloads: u64,
    pub download_bytes: u64,
}

/// Who a request authenticated as. Never carries the secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRef {
    pub id: String,
    pub name: String,
    pub admin: bool,
    /// [`Key::ai_key`].
    pub ai_key: bool,
}

impl From<&Key> for KeyRef {
    fn from(k: &Key) -> Self {
        Self {
            id: k.id.clone(),
            name: k.name.clone(),
            admin: k.admin,
            ai_key: k.ai_key,
        }
    }
}

/// Why a key operation failed. The admin API maps each to a status code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    /// Bad key name (400).
    BadName(String),
    /// An active key already has this name (409).
    NameTaken(String),
    /// No active key with this name or id (404).
    NotFound(String),
    /// Revoking it would leave no active admin key (409); the CLI can
    /// override with `--force`.
    LastAdmin(String),
    /// [`MAX_SIGNED_IN`] devices are signed in, none of them revoked (409).
    TooMany(String),
    /// Reading or writing the key files failed (500).
    Io(String),
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::BadName(m)
            | KeyError::NameTaken(m)
            | KeyError::NotFound(m)
            | KeyError::LastAdmin(m)
            | KeyError::TooMany(m)
            | KeyError::Io(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for KeyError {}

impl From<KeyError> for String {
    fn from(e: KeyError) -> Self {
        e.to_string()
    }
}

/// A key with its usage, for listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    pub key: Key,
    pub usage: Usage,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct KeysFile {
    version: u32,
    /// Set once the `token_file` secret has been imported, so revoking
    /// `owner` is not undone by the next start.
    #[serde(default)]
    token_file_imported: bool,
    #[serde(default)]
    keys: Vec<Key>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct UsageFile {
    version: u32,
    #[serde(default)]
    usage: BTreeMap<String, Usage>,
}

/// Identity of the keys file on disk; a rename always changes the inode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    mtime: Option<SystemTime>,
    ino: u64,
}

fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let ino = 0;
    Some(Stamp {
        len: m.len(),
        mtime: m.modified().ok(),
        ino,
    })
}

struct Inner {
    keys: KeysFile,
    stamp: Option<Stamp>,
    usage: BTreeMap<String, Usage>,
    dirty: bool,
    /// The last read of a changed `keys.json` failed, and the log says so.
    unreadable: bool,
}

/// The key store. File-backed ([`KeyStore::open`]) or in memory
/// ([`KeyStore::in_memory`], for in-process servers and tests).
pub struct KeyStore {
    dir: Option<PathBuf>,
    /// Never held while a file is written: the async threads wait for it.
    inner: Mutex<Inner>,
    /// Held while a change that ends a secret is saved ([`KeyStore::settled`]).
    ending: RwLock<()>,
    /// One [`KeyStore::flush`] at a time: an older copy must not land last.
    flushing: Mutex<()>,
}

impl KeyStore {
    /// Open (creating if needed) the store in `dir`. `token` is the old
    /// single token (`token_file`): imported once as the admin key
    /// `owner`, and when the file is regenerated, the `owner` key follows.
    pub fn open(dir: &Path, token: Option<&str>) -> Result<Self, String> {
        create_dir(dir)?;
        let path = dir.join(KEYS_FILE);
        // Held through the import write below, so a concurrent writer's
        // change is read here, not overwritten.
        let _lock = match token {
            Some(_) => Some(lock_file(dir)?),
            None => None,
        };
        // In this order, as in `refresh`: a change in between is read again.
        let st = stamp(&path);
        let existing = read_json::<KeysFile>(&path)?;
        let mut keys = existing.unwrap_or(KeysFile {
            version: FORMAT_VERSION,
            ..Default::default()
        });
        let mut changed = false;
        if let Some(t) = token {
            changed = import_token(&mut keys, t);
        }
        let mut usage = read_json::<UsageFile>(&dir.join(USAGE_FILE))?
            .map(|u| u.usage)
            .unwrap_or_default();
        // An older server saved them as they came.
        for client in usage.values_mut().filter_map(|u| u.client.as_mut()) {
            *client = clean_client(client);
        }
        let s = Self {
            dir: Some(dir.to_path_buf()),
            inner: Mutex::new(Inner {
                keys,
                stamp: st,
                usage,
                dirty: false,
                unreadable: false,
            }),
            ending: RwLock::default(),
            flushing: Mutex::default(),
        };
        if changed {
            let keys = s.lock().keys.clone();
            s.save_keys(&path, keys)?;
        }
        Ok(s)
    }

    /// A store that lives only in memory, with `token` as its `owner` key.
    pub fn in_memory(token: &str) -> Self {
        let mut keys = KeysFile {
            version: FORMAT_VERSION,
            ..Default::default()
        };
        import_token(&mut keys, token);
        Self {
            dir: None,
            inner: Mutex::new(Inner {
                keys,
                stamp: None,
                usage: BTreeMap::new(),
                dirty: false,
                unreadable: false,
            }),
            ending: RwLock::default(),
            flushing: Mutex::default(),
        }
    }

    /// `keys.json` (None for an in-memory store).
    pub fn keys_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(KEYS_FILE))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Run a read-modify-write of `keys.json`: under the writers' file
    /// lock, re-read the file (whatever its stamp says), apply `f`, save
    /// when `f` succeeds. This store changes only once the file has, and
    /// goes on answering until then. In memory there is no file and no lock.
    fn write_locked<T>(
        &self,
        f: impl FnOnce(&mut KeysFile) -> Result<T, KeyError>,
    ) -> Result<T, KeyError> {
        let Some(dir) = &self.dir else {
            let mut g = self.lock();
            let mut keys = g.keys.clone();
            let r = f(&mut keys)?;
            g.keys = keys;
            return Ok(r);
        };
        let path = dir.join(KEYS_FILE);
        let _lock = lock_file(dir).map_err(KeyError::Io)?;
        let keys = read_json::<KeysFile>(&path).map_err(KeyError::Io)?;
        let mut keys = keys.unwrap_or_default();
        let r = f(&mut keys)?;
        self.save_keys(&path, keys).map_err(KeyError::Io)?;
        Ok(r)
    }

    /// Take before [`Self::write_locked`] when the change ends a secret.
    fn end_a_secret(&self) -> std::sync::RwLockWriteGuard<'_, ()> {
        self.ending.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Is a change that ends a secret being saved? Until it is, nobody can say
    /// whether a key that works now still does: accepted, it could be one just
    /// revoked; refused, the change could still fail. Ask before
    /// [`Self::authenticate`], then wait ([`Self::settled`]) and look again.
    pub fn is_ending(&self) -> bool {
        matches!(self.ending.try_read(), Err(TryLockError::WouldBlock))
    }

    /// Wait until [`Self::is_ending`] says no. Takes no thread, as on a slow
    /// disk many new connections may wait here for long.
    pub async fn settled(&self) {
        while self.is_ending() {
            tokio::time::sleep(RECHECK_BUSY).await;
        }
    }

    /// Pick up changes another process (the CLI) made to `keys.json`.
    fn refresh(&self, g: &mut Inner) {
        let Some(path) = self.keys_path() else { return };
        let st = stamp(&path);
        if st == g.stamp {
            g.unreadable = false;
            return;
        }
        match read_json::<KeysFile>(&path) {
            Ok(k) => {
                g.keys = k.unwrap_or_default();
                g.stamp = st;
                g.unreadable = false;
                tracing::info!(
                    keys = g.keys.keys.iter().filter(|k| k.active()).count(),
                    "keys file reloaded"
                );
            }
            // Atomic writes make a torn file unlikely; keep the last good
            // set and retry on the next request. Open connections ask every
            // [`RECHECK`], so one line per breakage, not per try.
            Err(e) => {
                if !std::mem::replace(&mut g.unreadable, true) {
                    tracing::warn!("keys file: {e}; keeping the keys read before");
                }
            }
        }
    }

    /// The active key whose secret this is, if any; touches its
    /// `last_connected` (not `last_used`). Compares every key's hash in constant time.
    pub fn authenticate(&self, secret: &str) -> Option<KeyRef> {
        let h = sha256_hex(secret);
        let mut g = self.lock();
        self.refresh(&mut g);
        let mut hit: Option<KeyRef> = None;
        for k in g.keys.keys.iter().filter(|k| k.active()) {
            if ct_eq(h.as_bytes(), k.hash.as_bytes()) && hit.is_none() {
                hit = Some(k.into());
            }
        }
        if let Some(k) = &hit {
            g.usage.entry(k.id.clone()).or_default().last_connected = Some(now_s());
            g.dirty = true;
        }
        hit
    }

    /// Is this one of this server's own keys, and if so is it active? Unlike
    /// [`Self::authenticate`] it isn't a use of the key.
    pub fn is_ours(&self, secret: &str) -> Option<bool> {
        let h = sha256_hex(secret);
        let mut g = self.lock();
        self.refresh(&mut g);
        let ours = g.keys.keys.iter();
        let ours = ours.filter(|k| ct_eq(h.as_bytes(), k.hash.as_bytes()));
        ours.map(Key::active).max()
    }

    /// Does this key still work? For a connection that is already open
    /// (D227): not a use of the key. Costs a `stat` and a look through the
    /// ids; the file is read only when it changed. Never waits: `None` while
    /// somebody else is in the store, because every open connection asks on
    /// the async threads.
    pub fn is_active(&self, id: &str) -> Option<bool> {
        let mut g = match self.inner.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        self.refresh(&mut g);
        Some(g.keys.keys.iter().any(|k| k.id == id && k.active()))
    }

    /// The client string a key's connection sent in `hello`.
    pub fn record_client(&self, id: &str, client: &str) {
        let mut g = self.lock();
        let u = g.usage.entry(id.to_string()).or_default();
        let client = clean_client(client);
        if u.client.as_deref() != Some(client.as_str()) {
            u.client = Some(client);
            g.dirty = true;
        }
    }

    /// One finished dictation of `audio_ms` milliseconds.
    pub fn record_dictation(&self, id: &str, audio_ms: u64) {
        let mut g = self.lock();
        let u = g.usage.entry(id.to_string()).or_default();
        u.dictations += 1;
        u.audio_ms = u.audio_ms.saturating_add(audio_ms);
        u.last_used = Some(now_s());
        g.dirty = true;
    }

    /// One successful text-only cleanup (D36): a use, though it counts
    /// no dictation (the client transcribed on its own).
    pub fn record_clean(&self, id: &str) {
        let mut g = self.lock();
        g.usage.entry(id.to_string()).or_default().last_used = Some(now_s());
        g.dirty = true;
    }

    /// One model-library download request that sent `bytes` (D40).
    pub fn record_download(&self, id: &str, bytes: u64) {
        let mut g = self.lock();
        let u = g.usage.entry(id.to_string()).or_default();
        u.downloads += 1;
        u.download_bytes = u.download_bytes.saturating_add(bytes);
        u.last_used = Some(now_s());
        g.dirty = true;
    }

    /// Create a key. Returns it and its secret, which is never stored.
    pub fn add(&self, name: &str, admin: bool) -> Result<(KeyRef, String), KeyError> {
        check_name(name)?;
        self.write_locked(|keys| {
            if keys.keys.iter().any(|k| k.active() && k.name == name) {
                return Err(KeyError::NameTaken(format!(
                    "a key named {name:?} already exists"
                )));
            }
            let secret = crate::config::gen_token();
            let key = Key {
                id: new_id(keys),
                name: name.into(),
                admin,
                hash: sha256_hex(&secret),
                created: now_s(),
                revoked: None,
                origin: None,
                ai_key: false,
                pruned: false,
                device: None,
            };
            let r = KeyRef::from(&key);
            keys.keys.push(key);
            Ok((r, secret))
        })
    }

    /// A key for a device whose AI key was just accepted (D220), never an
    /// admin key. A device that already has an active one keeps its record
    /// (id, name, usage) and gets a new secret; the old one stops working.
    /// At [`MAX_SIGNED_IN`] the one revoked longest ago makes room.
    /// `device_name` is untrusted: only [`signed_in_name`] shows it.
    pub fn sign_in(
        &self,
        device_id: &str,
        device_name: &str,
    ) -> Result<(KeyRef, String), KeyError> {
        let device = Some(sha256_hex(device_id));
        let secret = crate::config::gen_token();
        let hash = sha256_hex(&secret);
        let mut dropped = None;
        // shortcut: a new device ends no secret, but only `keys.json` under its
        // lock says which it is. Tell them apart when sign-ins on a very slow
        // disk keep new connections waiting.
        let _ending = self.end_a_secret();
        let key = self.write_locked(|keys| {
            let mut active = keys.keys.iter_mut().filter(|k| k.active() && !k.admin);
            if let Some(k) = active.find(|k| k.device == device) {
                k.hash = hash;
                return Ok(KeyRef::from(&*k));
            }
            let signed_in = |k: &Key| k.device.is_some();
            if keys.keys.iter().filter(|k| signed_in(k)).count() >= MAX_SIGNED_IN {
                let revoked = keys.keys.iter().enumerate();
                let revoked = revoked.filter(|(_, k)| signed_in(k) && !k.active());
                let Some((i, _)) = revoked.min_by_key(|(_, k)| k.revoked) else {
                    return Err(KeyError::TooMany(format!(
                        "{MAX_SIGNED_IN} devices are signed in: an admin must revoke some first"
                    )));
                };
                dropped = Some(keys.keys.remove(i).id);
            }
            let key = Key {
                id: new_id(keys),
                name: signed_in_name(keys, device_name),
                admin: false,
                hash,
                created: now_s(),
                revoked: None,
                origin: None,
                ai_key: false,
                pruned: false,
                device,
            };
            let r = KeyRef::from(&key);
            keys.keys.push(key);
            Ok(r)
        })?;
        if let Some(id) = dropped {
            tracing::info!(key = %id, "AI key sign-in: record of a revoked key dropped to make room");
            let mut g = self.lock();
            g.dirty |= g.usage.remove(&id).is_some();
        }
        Ok((key, secret))
    }

    /// Revoke the active key with this id or name. New connections with it
    /// get 401, open ones close when they next ask ([`RECHECK`]), after the
    /// dictation they are in (D227). Refuses to revoke the last active admin key
    /// ([`KeyError::LastAdmin`]) unless `force`. A key that `import` revoked is
    /// found, too, and then stays revoked when it is listed again.
    pub fn revoke(&self, name_or_id: &str, force: bool) -> Result<KeyRef, KeyError> {
        let find = |keys: &[Key]| {
            // Ids first: an imported key's name may be another key's id.
            if let Some(i) = keys.iter().position(|k| k.id == name_or_id) {
                return keys[i].revocable().then_some(i);
            }
            // The newest: only active keys have a name of their own.
            let named = |which: fn(&Key) -> bool| {
                let mut keys = keys.iter();
                keys.rposition(|k| k.name == name_or_id && which(k))
            };
            named(Key::active).or_else(|| named(Key::revocable))
        };
        self.revoke_where(force, find, || {
            format!("no active key named or with id {name_or_id:?}")
        })
    }

    /// [`KeyStore::revoke`] by id only (the admin API).
    pub fn revoke_id(&self, id: &str, force: bool) -> Result<KeyRef, KeyError> {
        let find = |keys: &[Key]| keys.iter().position(|k| k.revocable() && k.id == id);
        self.revoke_where(force, find, || format!("no active key with id {id:?}"))
    }

    /// Revoke every key [`Key::active_sign_in`] at the time of the write, and say
    /// how many that were. Open connections close as in [`KeyStore::revoke`].
    pub fn revoke_signed_in(&self) -> Result<usize, KeyError> {
        let _ending = self.end_a_secret();
        self.write_locked(|keys| {
            let mut n = 0;
            for k in keys.keys.iter_mut().filter(|k| k.active_sign_in()) {
                k.revoked = Some(now_s());
                n += 1;
            }
            Ok(n)
        })
    }

    /// Add the keys of another system's list (D236), never as admin keys.
    /// Known ones keep their name, id and usage; one that `prune` had revoked
    /// comes back, one an admin revoked doesn't. A key added another way is left
    /// as it is. `ai_key` is set or cleared on every imported key that is listed
    /// and active. `prune` revokes the active imported keys that aren't listed;
    /// their open connections close as in [`KeyStore::revoke`].
    pub fn import(&self, list: &[Listed], ai_key: bool, prune: bool) -> Result<Imported, KeyError> {
        let _ending = self.end_a_secret();
        self.write_locked(|file| {
            let mut n = Imported::default();
            // First, so that a person's new key gets the name of their old one.
            if prune {
                let listed = hashes(list);
                for k in file.keys.iter_mut().filter(|k| k.unlisted(&listed)) {
                    k.revoked = Some(now_s());
                    k.pruned = true;
                    n.revoked += 1;
                }
            }
            let mut known: HashMap<String, usize> = HashMap::new();
            for (i, k) in file.keys.iter().enumerate() {
                if k.active() || !known.contains_key(&k.hash) {
                    known.insert(k.hash.clone(), i);
                }
            }
            let active = file.keys.iter().filter(|k| k.active());
            let mut taken: HashSet<String> = active.map(|k| k.name.clone()).collect();
            // Where to go on counting: thousands may share one name.
            let mut next: HashMap<String, usize> = HashMap::new();
            let mut free_name = |name: &str| {
                let name = imported_name(name);
                let n = next.entry(name.clone()).or_insert(1);
                loop {
                    let numbered = match *n {
                        1 => name.clone(),
                        n => format!("{name}-{n}"),
                    };
                    *n += 1;
                    if taken.insert(numbered.clone()) {
                        return numbered;
                    }
                }
            };
            let mut seen = HashSet::new();
            for l in list.iter().filter(|l| seen.insert(&l.hash)) {
                let Some(&i) = known.get(&l.hash) else {
                    let key = Key {
                        id: new_id(file),
                        name: free_name(&l.name),
                        admin: false,
                        hash: l.hash.clone(),
                        created: now_s(),
                        revoked: None,
                        origin: Some(ORIGIN_IMPORT.into()),
                        ai_key,
                        pruned: false,
                        device: None,
                    };
                    file.keys.push(key);
                    n.added += 1;
                    continue;
                };
                let k = &mut file.keys[i];
                if k.pruned {
                    k.name = free_name(&k.name);
                    (k.revoked, k.pruned) = (None, false);
                    n.added += 1;
                } else if k.active() {
                    n.already_there += 1;
                } else {
                    n.still_revoked += 1;
                }
                if k.active() && k.imported() {
                    k.ai_key = ai_key;
                }
            }
            Ok(n)
        })
    }

    /// How many keys [`KeyStore::import`] with `prune` would revoke now.
    pub fn unlisted(&self, list: &[Listed]) -> usize {
        let listed = hashes(list);
        let mut g = self.lock();
        self.refresh(&mut g);
        g.keys.keys.iter().filter(|k| k.unlisted(&listed)).count()
    }

    fn revoke_where(
        &self,
        force: bool,
        find: impl FnOnce(&[Key]) -> Option<usize>,
        not_found: impl FnOnce() -> String,
    ) -> Result<KeyRef, KeyError> {
        let _ending = self.end_a_secret();
        self.write_locked(|keys| {
            let i = find(&keys.keys).ok_or_else(|| KeyError::NotFound(not_found()))?;
            let k = &keys.keys[i];
            let admins = keys.keys.iter().filter(|k| k.active() && k.admin).count();
            if k.admin && admins <= 1 && !force {
                return Err(KeyError::LastAdmin(format!(
                    "{:?} is the last admin key: add another admin key first",
                    k.name
                )));
            }
            keys.keys[i].revoked = Some(now_s());
            keys.keys[i].pruned = false;
            Ok(KeyRef::from(&keys.keys[i]))
        })
    }

    /// Every key (revoked ones too), oldest first, with its usage.
    pub fn list(&self) -> Vec<KeyInfo> {
        let mut g = self.lock();
        self.refresh(&mut g);
        g.keys
            .keys
            .iter()
            .map(|k| KeyInfo {
                key: k.clone(),
                usage: g.usage.get(&k.id).cloned().unwrap_or_default(),
            })
            .collect()
    }

    /// Active keys.
    pub fn active(&self) -> usize {
        let mut g = self.lock();
        self.refresh(&mut g);
        g.keys.keys.iter().filter(|k| k.active()).count()
    }

    /// Write the usage counters if they changed (no-op in memory).
    pub fn flush(&self) -> Result<(), String> {
        let Some(dir) = &self.dir else { return Ok(()) };
        let _flushing = self.flushing.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = self.lock();
        if !std::mem::take(&mut g.dirty) {
            return Ok(());
        }
        let f = UsageFile {
            version: FORMAT_VERSION,
            usage: g.usage.clone(),
        };
        drop(g);
        let r = write_json(&dir.join(USAGE_FILE), &f);
        if r.is_err() {
            self.lock().dirty = true;
        }
        r
    }

    /// Write `keys` to `path`, then take them over. Under the file lock, so
    /// that no other writer's list comes between the two.
    fn save_keys(&self, path: &Path, mut keys: KeysFile) -> Result<(), String> {
        keys.version = FORMAT_VERSION;
        write_json(path, &keys)?;
        let st = stamp(path);
        let mut g = self.lock();
        g.stamp = st;
        g.keys = keys;
        Ok(())
    }
}

/// `murmur-server keys list`: one row per key, revoked ones last-marked.
pub fn table(keys: &[KeyInfo]) -> String {
    let when = |t: Option<u64>| match t {
        Some(t) => {
            let s = crate::capture::ts(UNIX_EPOCH + std::time::Duration::from_secs(t));
            format!("{} {}", &s[..10], &s[11..16])
        }
        None => "-".into(),
    };
    let mut rows = vec![[
        "NAME",
        "ID",
        "ADMIN",
        "CREATED (UTC)",
        "LAST USED (UTC)",
        "LAST CONNECTED (UTC)",
        "CLIENT",
        "DICTATIONS",
        "AUDIO MIN",
        "DOWNLOADS",
        "STATUS",
    ]
    .map(String::from)];
    for k in keys {
        let u = &k.usage;
        rows.push([
            k.key.name.clone(),
            k.key.id.clone(),
            if k.key.admin { "yes" } else { "no" }.into(),
            when(Some(k.key.created)),
            when(u.last_used),
            when(u.last_connected),
            u.client.clone().unwrap_or_else(|| "-".into()),
            u.dictations.to_string(),
            format!("{:.1}", u.audio_ms as f64 / 60_000.0),
            match u.downloads {
                0 => "0".into(),
                n => format!("{n} ({:.1} MB)", u.download_bytes as f64 / 1e6),
            },
            match k.key.revoked {
                Some(t) => format!("revoked {}", when(Some(t))),
                None => "active".into(),
            },
        ]);
    }
    align_columns(&rows)
}

/// `rows` as left-aligned columns two spaces apart, one line each.
pub(crate) fn align_columns<const N: usize>(rows: &[[String; N]]) -> String {
    let mut w = [0usize; N];
    for r in rows {
        for (i, c) in r.iter().enumerate() {
            w[i] = w[i].max(c.chars().count());
        }
    }
    let mut out = String::new();
    for r in rows {
        let line: Vec<String> = r
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{c:<width$}", width = w[i]))
            .collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    }
    out
}

/// Import `token` as the admin key `owner` (once), or move the imported
/// key to it after `gen-token` regenerated the file. Returns whether
/// anything changed.
fn import_token(keys: &mut KeysFile, token: &str) -> bool {
    let h = sha256_hex(token);
    if keys.token_file_imported {
        return match keys
            .keys
            .iter_mut()
            .find(|k| k.active() && k.origin.as_deref() == Some(ORIGIN_TOKEN_FILE))
        {
            Some(k) if k.hash != h => {
                k.hash = h;
                tracing::info!(key = %k.id, "token_file changed: owner key updated");
                true
            }
            _ => false,
        };
    }
    keys.token_file_imported = true;
    if keys.keys.iter().any(|k| k.active() && k.name == OWNER) {
        tracing::warn!("token_file not imported: a key named {OWNER:?} already exists");
        return true;
    }
    let key = Key {
        id: new_id(keys),
        name: OWNER.into(),
        admin: true,
        hash: h,
        created: now_s(),
        revoked: None,
        origin: Some(ORIGIN_TOKEN_FILE.into()),
        ai_key: false,
        pruned: false,
        device: None,
    };
    tracing::info!(key = %key.id, "token_file imported as the admin key {OWNER:?}");
    keys.keys.push(key);
    true
}

/// `signin-<device>`, with `-2`, `-3`… when an active key has that name. The
/// prefix keeps a device from passing as a key an admin made; the rest is the
/// name's own letters, digits and dots, at most 40 characters.
fn signed_in_name(keys: &KeysFile, device_name: &str) -> String {
    let words: Vec<&str> = device_name
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .filter(|w| !w.is_empty())
        .collect();
    let mut name = format!("signin-{}", words.join("-"));
    name.truncate(47);
    let name = match name.trim_end_matches('-') {
        "signin" => "signin-device",
        n => n,
    };
    let taken = |n: &str| keys.keys.iter().any(|k| k.active() && k.name == n);
    std::iter::once(name.to_string())
        .chain((2..).map(|n| format!("{name}-{n}")))
        .find(|n| !taken(n))
        .expect("an endless list")
}

/// The list `keys import` reads: `name,key` or `name,sha256:<64 hex>` on each
/// line, empty lines aside. An error has the line's number and nothing from it.
/// A second comma is an error, not part of the name: a list with one column too
/// many would else turn e.g. e-mail addresses into keys.
pub fn read_list(text: &str) -> Result<Vec<Listed>, String> {
    let lines = text.lines().enumerate();
    lines
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| listed(l).map_err(|e| format!("line {}: {e}", i + 1)))
        .collect()
}

fn listed(line: &str) -> Result<Listed, String> {
    let form = "expected name,key or name,sha256:<64 hex digits>, with one comma";
    let (name, key) = line.split_once(',').ok_or(form)?;
    let key = key.trim();
    let hash = match key.split_once(':') {
        _ if key.contains(',') => return Err(form.into()),
        Some((kind, hash)) if kind.eq_ignore_ascii_case("sha256") => {
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("sha256: must be followed by 64 hex digits".into());
            }
            hash.to_ascii_lowercase()
        }
        _ if key.len() < murmur_protocol::MIN_TOKEN_LEN => {
            return Err(format!(
                "the key is shorter than {} characters",
                murmur_protocol::MIN_TOKEN_LEN
            ))
        }
        _ if key.contains('"') || !key.bytes().all(|b| b.is_ascii_graphic()) => {
            return Err("the key has a space, a quote or another character no key has".into())
        }
        // As the key itself it would let in anybody who sees the hash, and
        // not the person whose key it is.
        _ if looks_hashed(key) => {
            return Err(
                "this looks like a hash: put sha256: before its 64 hex digits \
                 (a real key that looks like this can be listed as its hash)"
                    .into(),
            )
        }
        _ => sha256_hex(key),
    };
    let name = name.into();
    Ok(Listed { name, hash })
}

/// 64 hex digits, alone or after something like `sha-256:` or `sha256=`.
fn looks_hashed(key: &str) -> bool {
    let Some(start) = key.len().checked_sub(64) else {
        return false;
    };
    let (kind, digits) = key.as_bytes().split_at(start);
    let sha = |k: &[u8]| k.eq_ignore_ascii_case(b"sha");
    digits.iter().all(u8::is_ascii_hexdigit) && (kind.is_empty() || kind.get(..3).is_some_and(sha))
}

fn hashes(list: &[Listed]) -> HashSet<&str> {
    list.iter().map(|l| l.hash.as_str()).collect()
}

/// A listed name as [`check_name`] allows it: dashes for anything else, and
/// room for a number at the end.
fn imported_name(name: &str) -> String {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let words = name.split(|c| !allowed(c)).filter(|w| !w.is_empty());
    let mut name = words.collect::<Vec<_>>().join("-");
    name.truncate(58);
    match name.trim_matches('-') {
        "" => "imported".into(),
        n => n.into(),
    }
}

/// A client string as kept: at most 128 characters. The client chose it, and
/// control characters could steer the terminal `keys list` prints to.
fn clean_client(client: &str) -> String {
    let shown = client.chars().filter(|c| !c.is_control());
    shown.take(128).collect()
}

fn check_name(name: &str) -> Result<(), KeyError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(KeyError::BadName(format!(
            "key name {name:?}: 1-64 characters of A-Z a-z 0-9 . _ -"
        )))
    }
}

fn new_id(keys: &KeysFile) -> String {
    loop {
        let mut b = [0u8; 8];
        getrandom::getrandom(&mut b).expect("OS randomness");
        let id = format!("k-{}", hex(&b));
        if !keys.keys.iter().any(|k| k.id == id) {
            return id;
        }
    }
}

pub fn sha256_hex(secret: &str) -> String {
    hex(&Sha256::digest(secret.as_bytes()))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Constant-time equality (length is not secret: hashes are fixed-size).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

pub fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn create_dir(dir: &Path) -> Result<(), String> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir)
        .map_err(|e| format!("state dir {}: {e}", dir.display()))
}

/// Take the writers' exclusive lock ([`LOCK_FILE`]; blocks until free,
/// released when the returned file drops). The lock file is empty and
/// never removed: removing it would let two writers lock different files.
pub(crate) fn lock_file(dir: &Path) -> Result<std::fs::File, String> {
    let p = dir.join(LOCK_FILE);
    let mut o = std::fs::OpenOptions::new();
    o.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    #[cfg(unix)]
    {
        // Same hand-over as write_json: a root CLI must not leave a lock
        // file the service user cannot open.
        use std::os::unix::fs::MetadataExt;
        if let (Ok(d), Ok(m)) = (std::fs::metadata(dir), f.metadata()) {
            if (d.uid(), d.gid()) != (m.uid(), m.gid()) {
                let _ = std::os::unix::fs::chown(&p, Some(d.uid()), Some(d.gid()));
            }
        }
    }
    f.lock().map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(f)
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<Option<T>, String> {
    match std::fs::read(p) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// Write `v` to `p` atomically, mode 0600. When the CLI runs as root on a
/// state dir owned by the service user, the file is handed to that user so
/// the server can still read it.
pub(crate) fn write_json<T: Serialize>(p: &Path, v: &T) -> Result<(), String> {
    use std::io::Write;
    let dir = p.parent().unwrap_or(Path::new("."));
    let mut rnd = [0u8; 4];
    getrandom::getrandom(&mut rnd).expect("OS randomness");
    let tmp = dir.join(format!(
        ".{}.{}-{}.tmp",
        p.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id(),
        hex(&rnd)
    ));
    let err = |e: std::io::Error| format!("{}: {e}", p.display());
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let body = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    let r = (|| {
        let mut f = o.open(&tmp)?;
        f.write_all(&body)?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let (d, m) = (std::fs::metadata(dir)?, f.metadata()?);
            if (d.uid(), d.gid()) != (m.uid(), m.gid()) {
                // Only root may do this; anyone else keeps their own file.
                let _ = std::os::unix::fs::chown(&tmp, Some(d.uid()), Some(d.gid()));
            }
        }
        std::fs::rename(&tmp, p)
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(err(e));
    }
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "old-single-token-0123456789abcdef";

    fn mode(p: &Path) -> u32 {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(p).unwrap().permissions().mode() & 0o777
        }
        #[cfg(not(unix))]
        {
            let _ = p;
            0o600
        }
    }

    #[test]
    fn the_key_revoked_longest_ago_makes_room() {
        let s = KeyStore::in_memory(TOKEN);
        let add = |n: usize| s.sign_in(&format!("synthetic-device-{n:08}"), &format!("d{n}"));
        let ids: Vec<String> = (0..MAX_SIGNED_IN).map(|n| add(n).unwrap().0.id).collect();
        assert!(matches!(add(MAX_SIGNED_IN), Err(KeyError::TooMany(_))));
        // The one created first was revoked last.
        for (n, when) in [(0, 300), (5, 100), (9, 200)] {
            s.revoke_id(&ids[n], false).unwrap();
            let mut g = s.lock();
            let k = g.keys.keys.iter_mut().find(|k| k.id == ids[n]).unwrap();
            k.revoked = Some(when);
        }
        for (new, gone) in [(1, 5), (2, 9), (3, 0)] {
            add(MAX_SIGNED_IN + new).unwrap();
            let list = s.list();
            assert_eq!(list.len(), MAX_SIGNED_IN + 1);
            assert!(!list.iter().any(|k| k.key.id == ids[gone]), "{gone}");
        }
        assert!(matches!(add(MAX_SIGNED_IN + 4), Err(KeyError::TooMany(_))));
    }

    #[test]
    fn a_client_name_saved_by_an_older_server_loses_its_control_characters() {
        let d = tempfile::tempdir().unwrap();
        let usage = r#"{"version": 1, "usage": {"ID": {"client": "phone\u001b[2J\u0007 1.0"}}}"#;
        let id = KeyStore::open(d.path(), Some(TOKEN)).unwrap().list()[0]
            .key
            .id
            .clone();
        std::fs::write(d.path().join(USAGE_FILE), usage.replace("ID", &id)).unwrap();
        let s = KeyStore::open(d.path(), None).unwrap();
        assert_eq!(s.list()[0].usage.client.as_deref(), Some("phone[2J 1.0"));
    }

    #[test]
    fn token_migrates_to_admin_owner_once() {
        let d = tempfile::tempdir().unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        let k = s.authenticate(TOKEN).expect("old token still works");
        assert_eq!((k.name.as_str(), k.admin), (OWNER, true));
        assert!(k.id.starts_with("k-") && k.id.len() == 18, "{}", k.id);
        // Reopening keeps the same key (stable id), no duplicate.
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.authenticate(TOKEN).unwrap().id, k.id);
        // A revoked owner is not re-imported on the next start.
        assert!(matches!(
            s.revoke(OWNER, false),
            Err(KeyError::LastAdmin(_))
        ));
        s.revoke(OWNER, true).unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        assert!(s.authenticate(TOKEN).is_none());
        assert_eq!(s.list().len(), 1);
    }

    #[test]
    fn regenerated_token_file_moves_the_owner_key() {
        let d = tempfile::tempdir().unwrap();
        let id = KeyStore::open(d.path(), Some(TOKEN))
            .unwrap()
            .authenticate(TOKEN)
            .unwrap()
            .id;
        let new = "regenerated-token-0123456789abcdef";
        let s = KeyStore::open(d.path(), Some(new)).unwrap();
        assert!(s.authenticate(TOKEN).is_none());
        assert_eq!(s.authenticate(new).unwrap().id, id);
    }

    #[test]
    fn only_hashes_on_disk_mode_0600() {
        let d = tempfile::tempdir().unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        let (k, secret) = s.add("phone", false).unwrap();
        assert_eq!(secret.len(), 43);
        s.record_client(&k.id, "murmur-android 9.9.9");
        s.flush().unwrap();
        for f in [KEYS_FILE, USAGE_FILE] {
            let p = d.path().join(f);
            let body = std::fs::read_to_string(&p).unwrap();
            assert!(
                !body.contains(&secret) && !body.contains(TOKEN),
                "{f}: {body}"
            );
            assert_eq!(mode(&p), 0o600, "{f}");
        }
        let body = std::fs::read_to_string(d.path().join(KEYS_FILE)).unwrap();
        assert!(body.contains(&sha256_hex(&secret)));
        assert!(body.contains(&sha256_hex(TOKEN)));
        // No temp files left behind (the writers' lock file stays).
        let mut names: Vec<String> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, [USAGE_FILE, KEYS_FILE, LOCK_FILE]);
        assert_eq!(mode(&d.path().join(LOCK_FILE)), 0o600);
    }

    #[test]
    fn add_revoke_and_names() {
        let s = KeyStore::in_memory(TOKEN);
        let (k, secret) = s.add("laptop", true).unwrap();
        assert!(k.admin);
        assert_eq!(s.authenticate(&secret).unwrap(), k);
        assert!(s.add("laptop", false).is_err(), "names are unique");
        assert!(s.add("bad name", false).is_err());
        assert!(s.add("", false).is_err());
        assert!(s.authenticate("laptop").is_none());
        assert!(s.authenticate(&secret[..42]).is_none());
        // Revoke by id; the name is free again, the new key gets a new id.
        assert_eq!(s.revoke(&k.id, false).unwrap().id, k.id);
        assert!(s.authenticate(&secret).is_none());
        assert!(s.revoke(&k.id, false).is_err(), "already revoked");
        let (k2, _) = s.add("laptop", false).unwrap();
        assert_ne!(k2.id, k.id);
        assert_eq!(s.list().len(), 3);
        assert_eq!(s.active(), 2);
    }

    #[test]
    fn a_list_may_come_from_any_editor() {
        let key = "sk-LEAKCHECK-ann-000001";
        let hash = sha256_hex(key);
        let upper = hash.to_ascii_uppercase();
        let text = format!(
            "\u{feff}ann,{key}\r\n  \r\n ben , {key}\t\r\nc,sha256:{upper}\r\nd, SHA256:{hash} "
        );
        let list = read_list(&text).unwrap();
        let names: Vec<_> = list.iter().map(|l| imported_name(&l.name)).collect();
        assert_eq!(names, ["ann", "ben", "c", "d"]);
        assert!(list.iter().all(|l| l.hash == hash));
        // Digits like a hash's, but a key by its start.
        assert!(read_list(&format!("ann,sk-or-v1-{hash}")).is_ok());
    }

    #[test]
    fn imported_names_are_allowed_free_and_stay() {
        let s = KeyStore::in_memory(TOKEN);
        s.add("phone", false).unwrap();
        let key = |n: usize| format!("sk-LEAKCHECK-{n:04}");
        let import = |names: &[(&str, usize)], prune| {
            let lines = names.iter().map(|(name, n)| format!("{name},{}", key(*n)));
            let list = read_list(&lines.collect::<Vec<_>>().join("\n")).unwrap();
            s.import(&list, false, prune).unwrap()
        };
        let long = "n".repeat(80);
        let names = [
            ("a.b_c-1", "a.b_c-1"),
            ("phone", "phone-2"),
            ("Phone 1 (desk)", "Phone-1-desk"),
            ("--force", "force"),
            ("דנה", "imported"),
            ("", "imported-2"),
            ("owner", "owner-2"),
            ("phone", "phone-3"),
            (&long, &long[..58]),
            (&long, &format!("{}-2", &long[..58])),
        ];
        let listed: Vec<_> = names.iter().enumerate().map(|(i, n)| (n.0, i)).collect();
        assert_eq!(import(&listed, false).added, names.len());
        for (i, (_, want)) in names.iter().enumerate() {
            let k = s.authenticate(&key(i)).unwrap();
            assert_eq!((k.name.as_str(), k.admin), (*want, false));
            check_name(&k.name).unwrap();
        }
        // The same key twice is one key, and a new name in the list changes nothing.
        let n = import(&[("renamed", 0), ("again", 0)], false);
        assert_eq!((n.added, n.already_there), (0, 1));
        assert_eq!(s.authenticate(&key(0)).unwrap().name, "a.b_c-1");
        // A person's new key gets the name of the old one, which then has to
        // come back under another.
        let n = import(&[("a.b_c-1", 90)], true);
        assert_eq!((n.added, n.revoked), (1, names.len()));
        assert_eq!(s.authenticate(&key(90)).unwrap().name, "a.b_c-1");
        import(&[("a.b_c-1", 0)], false);
        assert_eq!(s.authenticate(&key(0)).unwrap().name, "a.b_c-1-2");
        assert_eq!(s.active(), 4, "owner, phone and two imported ones");
    }

    #[test]
    fn running_store_sees_cli_changes() {
        let d = tempfile::tempdir().unwrap();
        let server = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        assert!(server.authenticate(TOKEN).is_some());
        // The CLI is another process with its own store on the same dir.
        let cli = KeyStore::open(d.path(), None).unwrap();
        let (_, secret) = cli.add("tablet", false).unwrap();
        assert_eq!(server.authenticate(&secret).unwrap().name, "tablet");
        KeyStore::open(d.path(), None)
            .unwrap()
            .revoke("tablet", false)
            .unwrap();
        assert!(server.authenticate(&secret).is_none());
        assert!(server.authenticate(TOKEN).is_some());
    }

    /// D227: a save on a slow disk must not hold up the connections that ask.
    #[test]
    fn a_busy_store_answers_at_once_that_it_does_not_know() {
        let s = KeyStore::in_memory(TOKEN);
        let id = s.list()[0].key.id.clone();
        let busy = s.lock();
        assert_eq!(s.is_active(&id), None);
        drop(busy);
        assert_eq!(s.is_active(&id), Some(true));
        assert_eq!(s.is_active("k-gone"), Some(false));
    }

    /// Open connections ask every [`RECHECK`]: one line per breakage.
    #[test]
    fn a_broken_keys_file_is_logged_once_until_it_is_whole_again() {
        let d = tempfile::tempdir().unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        let id = s.list()[0].key.id.clone();
        let (file, aside) = (d.path().join(KEYS_FILE), d.path().join("aside"));
        let log = crate::ws::tests::logged(|| {
            for _ in 0..2 {
                std::fs::rename(&file, &aside).unwrap();
                std::fs::write(&file, "{").unwrap();
                for _ in 0..3 {
                    assert_eq!(s.is_active(&id), Some(true));
                }
                // The very file read before, so there is nothing to reload.
                std::fs::rename(&aside, &file).unwrap();
                assert_eq!(s.is_active(&id), Some(true));
            }
        });
        assert_eq!(
            log.matches("keeping the keys read before").count(),
            2,
            "{log}"
        );
    }

    #[test]
    fn usage_counts_and_survives_reopen() {
        let d = tempfile::tempdir().unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        let id = s.authenticate(TOKEN).unwrap().id;
        s.record_client(&id, "murmur-windows 1.0.0");
        s.record_dictation(&id, 1500);
        s.record_dictation(&id, 2500);
        s.record_download(&id, 1000);
        s.record_download(&id, 500);
        s.flush().unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        let u = &s.list()[0].usage;
        assert_eq!((u.dictations, u.audio_ms), (2, 4000));
        assert_eq!((u.downloads, u.download_bytes), (2, 1500));
        assert_eq!(u.client.as_deref(), Some("murmur-windows 1.0.0"));
        assert!(u.last_used.is_some());
        assert!(u.last_connected.is_some());
    }

    /// They are saved every 30 s: on a slow disk nobody may wait for that, and
    /// what is counted meanwhile, or after a failed save, is saved later.
    #[test]
    fn saving_the_counters_holds_up_nobody_and_loses_nothing() {
        let d = tempfile::tempdir().unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        let id = s.list()[0].key.id.clone();
        let file = d.path().join(USAGE_FILE);
        let mut counted = 0;
        // The store answers and the file isn't there yet: a short moment, so
        // more than one try.
        let answered = (0..20).any(|_| {
            let _ = std::fs::remove_file(&file);
            s.record_dictation(&id, 1);
            counted += 1;
            std::thread::scope(|t| {
                let save = t.spawn(|| s.flush().unwrap());
                let mut free = false;
                while !free && !save.is_finished() {
                    free = s.inner.try_lock().is_ok_and(|g| !g.dirty) && !file.exists();
                }
                if free {
                    s.record_dictation(&id, 1);
                    counted += 1;
                }
                free
            })
        });
        assert!(answered, "the store was locked during every save");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(s.flush().is_err(), "a folder is in the way");
        std::fs::remove_dir(&file).unwrap();
        s.flush().unwrap();
        let saved = KeyStore::open(d.path(), None).unwrap();
        assert_eq!(saved.list()[0].usage.dictations, counted);
    }

    #[test]
    fn authenticate_connects_but_does_not_use() {
        let s = KeyStore::in_memory(TOKEN);
        let id = s.authenticate(TOKEN).unwrap().id;
        let u = s.list()[0].usage.clone();
        assert!(u.last_connected.is_some());
        assert_eq!(u.last_used, None, "an auth alone is not a use");
        s.record_dictation(&id, 1000);
        assert!(s.list()[0].usage.last_used.is_some());
    }

    #[test]
    fn old_usage_file_last_seen_becomes_last_connected() {
        let d = tempfile::tempdir().unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        let id = s.list()[0].key.id.clone();
        drop(s);
        // key-usage.json as written before the split: only `last_seen`.
        std::fs::write(
            d.path().join(USAGE_FILE),
            format!(
                r#"{{"version":1,"usage":{{"{id}":{{"last_seen":1700000500,"client":"murmur-android 1.0.0","dictations":3,"audio_ms":4000}}}}}}"#
            ),
        )
        .unwrap();
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        let u = &s.list()[0].usage;
        assert_eq!(u.last_connected, Some(1_700_000_500));
        assert_eq!(u.last_used, None);
        assert_eq!((u.dictations, u.audio_ms), (3, 4000));
        // Rewritten in the new shape: no `last_seen` left behind.
        s.record_client(&id, "murmur-android 1.1.0");
        s.flush().unwrap();
        let raw = std::fs::read_to_string(d.path().join(USAGE_FILE)).unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["usage"][&id]["last_connected"], 1_700_000_500, "{raw}");
        assert!(!raw.contains("last_seen"), "{raw}");
    }

    #[test]
    fn table_shows_usage_never_hashes() {
        let s = KeyStore::in_memory(TOKEN);
        let id = s.authenticate(TOKEN).unwrap().id;
        s.record_client(&id, "murmur-android 1.0.0");
        s.record_dictation(&id, 90_000);
        s.record_download(&id, 2_500_000);
        let (k, _) = s.add("old", false).unwrap();
        s.revoke(&k.id, false).unwrap();
        let t = table(&s.list());
        assert_eq!(t.lines().count(), 3, "{t}");
        let owner = t.lines().nth(1).unwrap();
        for want in [
            OWNER,
            id.as_str(),
            "yes",
            "murmur-android 1.0.0",
            " 1 ",
            "1.5",
            "1 (2.5 MB)",
            "active",
        ] {
            assert!(owner.contains(want), "{want}: {t}");
        }
        assert!(t.lines().nth(2).unwrap().contains("revoked 20"), "{t}");
        assert!(!t.contains(&sha256_hex(TOKEN)), "{t}");
    }

    #[test]
    fn no_token_and_no_file_means_no_keys() {
        let d = tempfile::tempdir().unwrap();
        let s = KeyStore::open(d.path(), None).unwrap();
        assert_eq!(s.active(), 0);
        assert!(!d.path().join(KEYS_FILE).exists(), "nothing to write");
    }

    #[test]
    fn last_admin_guard() {
        let s = KeyStore::in_memory(TOKEN);
        let (phone, _) = s.add("phone", false).unwrap();
        assert!(matches!(
            s.revoke(OWNER, false),
            Err(KeyError::LastAdmin(_))
        ));
        let (laptop, _) = s.add("laptop", true).unwrap();
        // Another admin remains: the owner may go (even revoking itself).
        s.revoke(OWNER, false).unwrap();
        assert!(matches!(
            s.revoke_id(&laptop.id, false),
            Err(KeyError::LastAdmin(_))
        ));
        // Non-admin keys are never guarded.
        s.revoke_id(&phone.id, false).unwrap();
        assert!(matches!(
            s.revoke_id(&phone.id, false),
            Err(KeyError::NotFound(_))
        ));
        assert!(
            matches!(s.revoke_id("phone", false), Err(KeyError::NotFound(_))),
            "id only"
        );
        s.revoke_id(&laptop.id, true).unwrap();
        assert_eq!(s.active(), 0);
    }

    #[test]
    fn concurrent_writers_lose_nothing() {
        // Several stores on one dir (the server and CLI runs), and several
        // threads on one store (the admin API), all adding keys: every add
        // must survive.
        let d = tempfile::tempdir().unwrap();
        let server = std::sync::Arc::new(KeyStore::open(d.path(), Some(TOKEN)).unwrap());
        let threads: Vec<_> = (0..4)
            .map(|t| {
                let s = match t {
                    0 | 1 => server.clone(),
                    _ => KeyStore::open(d.path(), None).unwrap().into(),
                };
                std::thread::spawn(move || {
                    for i in 0..10 {
                        s.add(&format!("k{t}-{i}"), false).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(server.active(), 41);
        let s = KeyStore::open(d.path(), Some(TOKEN)).unwrap();
        assert_eq!(s.active(), 41);
        // A store whose cached copy is stale still writes on top of the
        // file, not over it.
        let stale = KeyStore::open(d.path(), None).unwrap();
        stale.list();
        KeyStore::open(d.path(), None)
            .unwrap()
            .add("other", false)
            .unwrap();
        stale.add("mine", false).unwrap();
        let names: Vec<String> = s.list().into_iter().map(|k| k.key.name).collect();
        assert!(names.contains(&"other".into()) && names.contains(&"mine".into()));
    }
}
