//! Back up & restore (D240, docs/backup-format.md): one JSON file with this
//! PC's settings and data, in the phone app's wrapper, and a restore that is
//! all or nothing.
//!
//! * [`STORES`] names everything the app keeps under `%APPDATA%\Murmur` and
//!   says for each whether it is in the file. A new store fails the tests
//!   until it is listed.
//! * [`Backup::collect`] reads the running app's stores, each under its own
//!   lock: unsaved notes and the History database's write-ahead log are in it.
//! * [`Backup::decode`] refuses a file with a sentence before anything changes.
//! * [`Backup::stage`] writes the new stores next to the old ones. After
//!   [`commit`] the app restarts and [`apply`] swaps them in before anything
//!   opens a store, so nothing that runs can write old data over the restored.
//!   One that breaks off is finished at the next start; one that can't be
//!   finished, or whose stores don't open, is undone. The old data is deleted
//!   once the restored stores have been opened.

use crate::credentials::{self, CredentialStore};
use crate::history::{self, History};
use crate::insights::{self, InsightsStore};
use crate::meetings::store::{self as meetings, Meeting, MeetingStore};
use crate::notes::{self, AutoSave, Note, NoteStore};
use crate::prefs::{Prefs, Retention};
use crate::suggestions::{self, SuggestionStore, Suggestions};
use crate::voice_actions::{self, runs_program};
use murmur_core::actions::{Action, StepKind, Trigger, VoiceActions};
use murmur_core::engines::Engine;
use murmur_core::plugins_file::{same_reach, MAX_STEPS};
use murmur_protocol::updates::parse_version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

pub const FORMAT: &str = "murmur-backup";
/// Version of the wrapper and of the sections (`docs/backup-format.md`).
pub const VERSION: u64 = 1;
const PLATFORM: &str = "windows";
/// Largest file read or written.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Largest History id, count and time of a file: a larger one leaves no id
/// for the next dictation, and the page can't hold it.
const MAX_NUMBER: i64 = 1 << 50;

/// One thing the app keeps in its data folder.
pub struct Store {
    /// Its file or folder there (`*` = any text).
    pub name: &'static str,
    /// Its section of the file, or why it isn't in it.
    pub choice: Result<&'static str, &'static str>,
}

const fn kept(name: &'static str, section: &'static str) -> Store {
    let choice = Ok(section);
    Store { name, choice }
}

const fn left_out(name: &'static str, why: &'static str) -> Store {
    let choice = Err(why);
    Store { name, choice }
}

/// Every store, in a backup or not. What the app keeps elsewhere is in none:
/// the keys in Credential Manager, and Windows' own start entry, which the
/// restored `launch_at_login` sets again.
pub const STORES: &[Store] = &[
    kept("prefs.json", "settings"),
    kept("insights.json", "insights"),
    kept("suggestions.json", "learn_suggestions"),
    kept("notes", "notes"),
    kept("history.sqlite", "history"),
    kept("meetings", "meetings"),
    left_out(
        "history.sqlite-*",
        "part of history.sqlite while the app runs",
    ),
    left_out("models", "large, and downloaded again"),
    left_out("api_keys.json", "keys"),
    left_out("api.json", "this run's port"),
    left_out("organization.json", "this PC's id at the organization"),
    left_out(
        "cloud_usage.json",
        "this PC's spending this month: an old count would lift the budget",
    ),
    left_out("cache", "fetched again"),
    left_out("server-plugins.json", "fetched again from the server"),
    left_out("team-dictionary.json", "fetched again from the server"),
    left_out("recent_apps.json", "this PC's apps, listed again as used"),
    left_out("debug", "the debug log, for bug reports only"),
    left_out("updates", "installers"),
    left_out("actions", "plugins' scripts: programs, not data"),
    left_out("sounds", "audio the person put there"),
    left_out("scratchpad.txt", "from before Notes, moved into notes"),
    left_out("prefs.json.corrupt", "an unreadable settings file"),
    left_out("restore*", "a restore on its way"),
    left_out("*.tmp", "a file being written"),
];

/// Settings that belong to this PC: never in a file, and a restore keeps this
/// PC's own.
const PC_ONLY: &[&str] = &[
    "/microphone",
    "/asr_threads",
    "/model_path",
    "/parakeet_model_dir",
    "/hebrew_model_dir",
    "/lid_model_path",
    "/llm_model_path",
    "/whats_new_2",
    "/developer/token_dpapi",
    "/developer/debug_log",
];

const NOT_ONE: &str = "This file isn't a Murmur backup.";
const DAMAGED: &str = "This backup is damaged.";
const TOO_BIG: &str = "This file is too large for a Murmur backup.";
const FROM_A_PHONE: &str =
    "This backup is from the phone app. A PC restores only backups made on a PC.";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Head {
    format: String,
    version: u64,
    app_version: String,
    platform: String,
}

/// A backup, read from a file or about to be written.
#[derive(Default, Serialize, Deserialize)]
pub struct Backup {
    format: String,
    version: u64,
    pub app_version: String,
    platform: String,
    /// ISO 8601, UTC.
    #[serde(default)]
    pub created: String,
    data: Data,
}

/// The sections; a missing one leaves that store as it is.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    insights: Option<insights::Saved>,
    #[serde(skip_serializing_if = "Option::is_none")]
    learn_suggestions: Option<Suggestions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<Vec<Note>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<Vec<history::Saved>>,
    /// The meetings' files as they are, so a field this build doesn't know
    /// survives.
    #[serde(skip_serializing_if = "Option::is_none")]
    meetings: Option<Vec<Value>>,
}

/// The running app's stores.
pub struct Live<'a> {
    pub prefs: &'a RwLock<Prefs>,
    pub insights: &'a Mutex<InsightsStore>,
    pub suggestions: &'a Mutex<SuggestionStore>,
    pub notes: &'a AutoSave,
    /// It is open. A backup reads its file next to it: the window waits for
    /// the one connection the app has.
    pub history: bool,
    pub creds: &'a dyn CredentialStore,
    /// `%APPDATA%\Murmur`.
    pub dir: &'a Path,
}

impl Backup {
    /// Everything as it is now, and how many meetings can't be read.
    pub fn collect(live: &Live, now_ms: u64) -> Result<(Backup, usize), String> {
        let (settings, retention) = {
            let p = live.prefs.read().unwrap();
            let mut v = serde_json::to_value(&*p).map_err(|e| e.to_string())?;
            for path in PC_ONLY {
                let (parent, key) = path.rsplit_once('/').expect("a JSON pointer");
                if let Some(o) = v.pointer_mut(parent).and_then(Value::as_object_mut) {
                    o.remove(key);
                }
            }
            (v, p.retention)
        };
        if !live.history {
            return Err("History can't be opened".into());
        }
        let history = History::reader(&live.dir.join(history::FILE_NAME))
            .and_then(|h| h.saved(retention, now_ms as i64));
        // Read after the lock is let go: an editor waits for it.
        let notes = live.notes.flushed()?;
        let (meetings, unread) =
            MeetingStore::new(live.dir.join(meetings::MEETINGS_DIR)).saved()?;
        let data = Data {
            settings: Some(settings),
            insights: Some(live.insights.lock().unwrap().saved()),
            learn_suggestions: Some(live.suggestions.lock().unwrap().data.clone()),
            notes: Some(notes.saved()?),
            history: Some(history.map_err(|e| format!("History can't be read: {e}"))?),
            meetings: Some(meetings),
        };
        let b = Backup {
            format: FORMAT.into(),
            version: VERSION,
            app_version: murmur_build_info::VERSION.into(),
            platform: PLATFORM.into(),
            created: murmur_core::clock::iso8601_ms(now_ms),
            data,
        };
        Ok((b, unread))
    }

    /// Write the file at `path`; one that is there stays until this is whole.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let written = write_synced(&part, self)
            .and_then(|()| std::fs::metadata(&part))
            .map_err(|e| e.to_string())
            .and_then(|m| match m.len() <= MAX_BYTES {
                true => step(&part, Some(path)).map_err(|e| e.to_string()),
                false => Err("your data is too large for one file".into()),
            });
        written.inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })
    }

    /// Read a file the person picked; `Err` says why it can't be restored.
    pub fn read(path: &Path) -> Result<Backup, String> {
        let open = |e: io::Error| format!("This file can't be read: {e}");
        if std::fs::metadata(path).map_err(open)?.len() > MAX_BYTES {
            return Err(TOO_BIG.into());
        }
        Backup::decode(
            &std::fs::read(path).map_err(open)?,
            murmur_build_info::VERSION,
        )
    }

    /// [`Self::read`] of a file's bytes in Murmur `this`.
    fn decode(bytes: &[u8], this: &str) -> Result<Backup, String> {
        let head: Head = serde_json::from_slice(bytes).map_err(|_| {
            // Cut off or changed, but it begins as one.
            let start = String::from_utf8_lossy(&bytes[..bytes.len().min(100)]);
            match start.contains(FORMAT) {
                true => DAMAGED,
                false => NOT_ONE,
            }
        })?;
        if head.format != FORMAT {
            return Err(NOT_ONE.into());
        }
        match head.platform.as_str() {
            PLATFORM => {}
            "" => return Err(DAMAGED.into()),
            _ => return Err(FROM_A_PHONE.into()),
        }
        let made_by = parse_version(&head.app_version).ok_or(DAMAGED)?;
        if head.version > VERSION || Some(made_by) > parse_version(this) {
            return Err(format!(
                "This backup is from a newer Murmur ({}). Update this one first.",
                head.app_version
            ));
        }
        let b: Backup = serde_json::from_slice(bytes).map_err(|_| DAMAGED)?;
        match b.whole() {
            true => Ok(b),
            false => Err(DAMAGED.into()),
        }
    }

    /// Every section can be written as this app's stores.
    fn whole(&self) -> bool {
        let d = &self.data;
        let sane = |n: i64| (0..=MAX_NUMBER).contains(&n);
        // Checking a plugin recurses along its steps.
        let short = |p: Prefs| {
            let mut plugins = p.voice_actions.items.iter();
            plugins.all(|a| a.steps.len() <= MAX_STEPS)
        };
        // Ids become file names, and database rows.
        let unique = |ids: Vec<String>| {
            let n = ids.len();
            ids.into_iter().collect::<HashSet<_>>().len() == n
        };
        let notes = d.notes.iter().flatten().map(|n| n.id.clone()).collect();
        let rows = d.history.iter().flatten().map(|r| r.entry.id.to_string());
        let meetings: Option<Vec<String>> = (d.meetings.iter().flatten())
            .map(|m| Some(Meeting::deserialize(m).ok()?.id))
            .collect();
        self.version == VERSION
            && (d.settings.is_some()
                || d.insights.is_some()
                || d.learn_suggestions.is_some()
                || d.notes.is_some()
                || d.history.is_some()
                || d.meetings.is_some())
            && (d.settings.iter()).all(|s| s.is_object() && Prefs::deserialize(s).is_ok_and(short))
            && (d.notes.iter().flatten()).all(|n| notes::valid_id(&n.id))
            && unique(notes)
            && (d.history.iter().flatten()).all(|r| {
                let v = r.versions.iter().map(|v| v.n.to_string());
                (r.entry.id > 0 && sane(r.entry.id) && sane(r.entry.ts))
                    && r.versions.iter().all(|v| sane(v.n) && sane(v.ts))
                    && unique(v.collect())
            })
            && unique(rows.collect())
            && meetings.is_some_and(|m| m.iter().all(|id| meetings::valid_id(id)) && unique(m))
    }

    /// What is in it, a line each, for the question.
    pub fn summary(&self) -> Vec<String> {
        let d = &self.data;
        let n = |n: usize, one: &str, many: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {many}")),
        };
        let prefs = d.settings.as_ref().map(|s| Prefs::deserialize(s).ok());
        let prefs = prefs.flatten();
        let words = prefs.as_ref().map_or(0, |p| p.dictionary.len());
        let snippets = prefs
            .as_ref()
            .map_or(0, |p| p.dictionary.iter().filter(|e| e.is_snippet).count());
        let plugins = prefs.as_ref().map_or(0, |p| p.voice_actions.items.len());
        let count = |len: Option<usize>| len.unwrap_or(0);
        [
            prefs.as_ref().map(|_| "settings".to_string()),
            n(words - snippets, "dictionary word", "dictionary words"),
            n(snippets, "snippet", "snippets"),
            n(plugins, "plugin", "plugins"),
            n(count(d.notes.as_ref().map(Vec::len)), "note", "notes"),
            n(
                count(d.history.as_ref().map(Vec::len)),
                "dictation in History",
                "dictations in History",
            ),
            n(
                count(d.meetings.as_ref().map(Vec::len)),
                "meeting",
                "meetings",
            ),
            d.insights.as_ref().map(|_| "Insights".to_string()),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// What the question says about dictations History won't take, as they are
    /// past the limit it will have: the file's, or `here` without settings.
    pub fn too_old(&self, here: Retention, now_ms: u64) -> Option<String> {
        let d = &self.data;
        let file = d.settings.as_ref().and_then(|s| Prefs::deserialize(s).ok());
        let oldest = history::cutoff(file.map_or(here, |p| p.retention), now_ms as i64)?;
        let rows = d.history.iter().flatten();
        let n = rows.filter(|r| r.entry.ts < oldest).count();
        let line = "of the dictations won't come back: past History's time limit.";
        (n > 0).then(|| format!("{n} {line}"))
    }

    /// Write the new stores next to the old ones, for [`commit`]. Nothing in
    /// use changes, also when it fails (a full disk).
    pub fn stage(&self, live: &Live, now_ms: u64) -> Result<(), String> {
        let d = &self.data;
        let part = live.dir.join(PART);
        let new = part.join(NEW);
        remove_all(&part).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&new).map_err(|e| e.to_string())?;
        let io = |e: io::Error| e.to_string();

        let here = live.prefs.read().unwrap().clone();
        let mut plan = Plan {
            said: "Restored.".into(),
            ..Default::default()
        };
        let mut keep = (here.retention, here.retry_audio_keep);
        if let Some(s) = &d.settings {
            let mut file = Prefs::deserialize(s).map_err(|e| e.to_string())?;
            file.migrate();
            bind_old_key(&here, live.creds);
            let api_keys = !crate::local_api::KeyStore::open(live.dir.join("api_keys.json"))
                .views()
                .is_empty();
            let appdata = live.dir.parent().and_then(Path::to_str);
            let (p, said) = settings_here(file, &here, live.creds, api_keys, now_ms, appdata);
            write_json(&new.join(crate::prefs::FILE_NAME), &p).map_err(io)?;
            plan.said.push_str(&said);
            plan.put.push(crate::prefs::FILE_NAME.into());
            keep = (p.retention, p.retry_audio_keep);
        }
        if let Some(i) = &d.insights {
            write_json(&new.join(insights::FILE_NAME), i).map_err(io)?;
            plan.put.push(insights::FILE_NAME.into());
        }
        if let Some(s) = &d.learn_suggestions {
            write_json(&new.join(suggestions::FILE_NAME), s).map_err(io)?;
            plan.put.push(suggestions::FILE_NAME.into());
        }
        if let Some(rows) = &d.history {
            let now_here = live
                .history
                .then(|| History::reader(&live.dir.join(history::FILE_NAME)))
                .transpose()
                .map_err(|e| e.to_string())?;
            stage_history(&new, rows, now_here.as_ref(), keep, now_ms as i64)?;
            plan.put.push(history::FILE_NAME.into());
        }
        if let Some(n) = &d.notes {
            NoteStore::new(new.join(notes::NOTES_DIR)).restore(n)?;
            plan.put.push(notes::NOTES_DIR.into());
        }
        if let Some(m) = &d.meetings {
            let dir = new.join(meetings::MEETINGS_DIR);
            std::fs::create_dir_all(&dir).map_err(io)?;
            for v in m {
                let v = settled(v.clone());
                let id = v["id"].as_str().unwrap_or_default();
                write_json(&dir.join(format!("{id}.json")), &v).map_err(io)?;
            }
            plan.put.push(meetings::MEETINGS_DIR.into());
        }
        plan.away = moved_out(&plan.put);
        sync_all(&new).map_err(io)?;
        write_synced(&part.join(PLAN), &plan).map_err(io)
    }
}

/// What the page says after a backup.
pub fn saved_text(unread: usize) -> String {
    let left_out = match unread {
        0 => String::new(),
        1 => " 1 meeting isn't in it: its file is damaged.".into(),
        n => format!(" {n} meetings aren't in it: their files are damaged."),
    };
    format!("Saved. Keep it private.{left_out}")
}

/// Whether a backup or a restore runs: an update waits for it.
#[derive(Default)]
pub struct Working(AtomicUsize);

pub struct AtWork<'a>(&'a Working);

impl Working {
    /// Until the answer is dropped.
    pub fn start(&self) -> AtWork<'_> {
        self.0.fetch_add(1, Ordering::SeqCst);
        AtWork(self)
    }

    pub fn on(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }
}

impl Drop for AtWork<'_> {
    fn drop(&mut self) {
        self.0 .0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What [`Backup::stage`] wrote is not wanted, or not whole: on a full disk it
/// is in the way.
pub fn discard(dir: &Path) {
    // The next start does it otherwise.
    let _ = remove_all(&dir.join(PART));
}

/// What [`Backup::stage`] wrote is swapped in at the next start.
pub fn commit(dir: &Path) -> Result<(), String> {
    let ready = dir.join(READY);
    // One before it that never got its restart: its plan first, or a crash
    // here leaves a part of it waiting.
    step(&ready.join(PLAN), None)
        .and_then(|()| step(&ready, None))
        .and_then(|()| step(&dir.join(PART), Some(&ready)))
        .map_err(|e| e.to_string())
}

fn stage_history(
    new: &Path,
    rows: &[history::Saved],
    now_here: Option<&History>,
    keep: (Retention, u32),
    now: i64,
) -> Result<(), String> {
    let path = new.join(history::FILE_NAME);
    History::restore_to(&path, rows, now_here, keep, now).map_err(|e| e.to_string())
}

/// `meeting` with nothing left to do at the next start: what was still going
/// on when the backup was made (the recording, its transcript, its summary, a
/// plugin that waited for that) was done after it on the PC it comes from, and
/// a second time would send it again (D217: once per meeting).
pub(crate) fn settled(mut meeting: Value) -> Value {
    const WHY: &str = "it wasn't finished when the backup was made";
    let ended = |v: &Value| matches!(v["status"].as_str(), Some("done" | "failed"));
    let runs = meeting.get_mut("plugins").and_then(Value::as_array_mut);
    for run in runs.into_iter().flatten() {
        run["ran"] = true.into();
    }
    if let Some(s) = meeting.get_mut("summary").filter(|s| s.is_object()) {
        if !ended(s) {
            (s["status"], s["error"]) = ("failed".into(), WHY.into());
        }
    }
    if !ended(&meeting) {
        // As `Meeting::fail`.
        let turns = meeting["turns"].as_array().is_some_and(|t| !t.is_empty());
        meeting["status"] = if turns { "done" } else { "failed" }.into();
        meeting["error"] = WHY.into();
    }
    meeting
}

/// An AI server key from before D228 has no address, only a consent in the
/// settings, and those are about to be replaced: it gets the address now.
fn bind_old_key(here: &Prefs, creds: &dyn CredentialStore) {
    let cc = &here.developer.cloud.custom_cleanup;
    if let Some((key, None)) = credentials::custom_key_and_address(creds) {
        if cc.consent_ok() {
            let _ = credentials::store_custom_key(creds, &key, &cc.base_url);
        }
    }
}

/// The settings of a `file` as this PC (`here`) takes them, and what to say
/// about them: the keys to type again and the plugins switched off.
fn settings_here(
    mut file: Prefs,
    here: &Prefs,
    creds: &dyn CredentialStore,
    api_keys: bool,
    now_ms: u64,
    appdata: Option<&str>,
) -> (Prefs, String) {
    // This PC's own ([`PC_ONLY`]).
    let own = here.clone();
    file.microphone = own.microphone;
    file.asr_threads = own.asr_threads;
    file.model_path = own.model_path;
    file.parakeet_model_dir = own.parakeet_model_dir;
    // The folder of the Hebrew model that is chosen here.
    let same = file.hebrew_model == own.hebrew_model;
    file.hebrew_model_dir = own.hebrew_model_dir.filter(|_| same);
    file.lid_model_path = own.lid_model_path;
    file.llm_model_path = own.llm_model_path;
    file.whats_new_2 = own.whats_new_2;
    file.developer.debug_log = own.developer.debug_log;
    // Whoever restores has Murmur running: no first-run setup again.
    file.onboarded |= own.onboarded;

    let mut keys = Vec::new();
    let dev = &mut file.developer;
    // A key stays with the server it was saved for (D228), and so does the
    // certificate it goes to: the file's may be an older one, or a stranger's.
    dev.token_dpapi.clear();
    if dev.server.takes_token_of(&own.developer.server) {
        dev.token_dpapi = own.developer.token_dpapi;
        dev.server.tls_pin_sha256 = own.developer.server.tls_pin_sha256;
    }
    if !dev.server.host.is_empty() && dev.token_dpapi.is_empty() {
        keys.push("Murmur key".to_string());
    }
    // A yes to OpenRouter is asked for again, as on the phone (D178).
    let or = &mut dev.cloud.openrouter;
    (or.stt.consent_host, or.stt.consent_at_ms) = Default::default();
    (or.cleanup.consent_host, or.cleanup.consent_at_ms) = Default::default();
    let on_openrouter = dev.functions.0.values().any(|e| *e == Engine::OpenRouter);
    if on_openrouter && !credentials::key_state(creds, credentials::OPENROUTER).set {
        keys.push("OpenRouter key".into());
    }

    // One that can't be saved, even off, would fail every later save.
    let (mut ids, mut refused) = (HashSet::new(), Vec::new());
    file.voice_actions.items.retain(|a| {
        let ok = ids.insert(a.id.clone()) && voice_actions::refused(a).is_none();
        if !ok {
            refused.push(a.name.trim().to_string());
        }
        ok
    });
    let mut off = Vec::new();
    for a in file.voice_actions.items.iter_mut().filter(|a| a.enabled) {
        if !stays_on(a, &own.voice_actions) {
            a.enabled = false;
            off.push(a.name.trim().to_string());
        }
        for var in credentials::template_secrets(&a.template) {
            if credentials::plugin_secret(creds, var).is_none() && std::env::var_os(var).is_none() {
                keys.push(format!("{} token", a.name.trim()));
            }
        }
    }
    let hooks = credentials::missing_webhook_keys(creds, &file.voice_actions);
    keys.extend(hooks.iter().map(|name| format!("{name} key")));

    // The AI server's address is the yes to it (D121), except for a saved key
    // of another one.
    let cc = &mut dev.cloud.custom_cleanup;
    let saved = credentials::custom_key(creds).is_some();
    let url = cc.base_url.clone();
    let goes = credentials::custom_key_to(creds, &own.developer.cloud.custom_cleanup, &url);
    if saved && goes.is_none() {
        (cc.consent_host, cc.consent_at_ms) = Default::default();
        (cc.stt_consent_host, cc.stt_consent_at_ms) = Default::default();
    } else {
        crate::openrouter::imply_own_server_consent(&mut dev.cloud, now_ms, false);
    }
    // Last: the note at its end is its own.
    match (url.trim().is_empty(), saved, goes) {
        (true, ..) | (_, _, Some(_)) => {}
        (_, true, None) => keys.push("AI server key".into()),
        (_, false, None) => keys.push("AI server key, if it needs one".into()),
    }

    let mut said = String::new();
    if !keys.is_empty() {
        said.push_str(&format!(" Enter again: {}.", keys.join(", ")));
    }
    if file.local_api.on && !api_keys {
        said.push_str(" Make new Local API keys.");
    }
    if on_openrouter {
        said.push_str(" Pick OpenRouter again in Settings › Functions: it needs your OK.");
    }
    if let Some(line) = file.no_speech_model(appdata) {
        said.push_str(&format!(" {line}"));
    }
    if !refused.is_empty() {
        let refused = refused.join(", ");
        said.push_str(&format!(
            " Plugins left out, this PC can't save them: {refused}."
        ));
    }
    if !off.is_empty() {
        let off = off.join(", ");
        said.push_str(&format!(
            " Plugins switched off: {off}. Turn on the ones you trust."
        ));
    }
    (file, said)
}

/// A file's plugin that is on stays on by the rules of an import (D155, D217,
/// D224): nothing starts a program, runs by itself after a meeting or differs
/// from the plugin here until the person switches it on.
fn stays_on(a: &Action, here: &VoiceActions) -> bool {
    let program = |a: &Action| {
        let mut steps = a.steps.iter();
        runs_program(a) || steps.any(|s| matches!(s.kind, StepKind::Script { .. }))
    };
    let one = VoiceActions {
        items: vec![a.clone()],
        ..Default::default()
    };
    let as_here = match here.items.iter().find(|h| h.id == a.id) {
        Some(h) => h.enabled && same_reach(h, a),
        None => !program(a),
    };
    as_here && a.trigger != Trigger::MeetingEnd && voice_actions::validate(&one).is_ok()
}

// ------------------------------------------------------ the swap at a start

/// Being written; thrown away at a start.
const PART: &str = "restore.part";
/// Whole, as long as its [`PLAN`] is there: the next start swaps it in.
const READY: &str = "restore";
/// Swapped in. With [`PLAN`]: the new stores haven't been opened yet, and the
/// old ones in it can go back. With [`SAID`]: they were, and the old ones go.
const DONE: &str = "restore.done";
/// In [`READY`]: the new stores, the old ones moved out, and the [`Plan`].
const NEW: &str = "new";
const OLD: &str = "old";
const PLAN: &str = "plan.json";
/// The [`Plan`] in [`DONE`], until the page has said what it says.
const SAID: &str = "said.json";

#[derive(Default, Serialize, Deserialize)]
struct Plan {
    /// Moved out, with nothing in its place.
    away: Vec<String>,
    /// Replaced by its twin in [`NEW`].
    put: Vec<String>,
    /// What the page says once it is done.
    said: String,
    /// In [`SAID`]: nothing was restored.
    #[serde(default)]
    failed: bool,
}

/// What became of a restore, for the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
}

/// One change to the data folder: `from` moved to a place, or deleted.
type Step<'a> = &'a dyn Fn(&Path, Option<&Path>) -> io::Result<()>;

fn step(from: &Path, to: Option<&Path>) -> io::Result<()> {
    patiently(|| match to {
        Some(to) => std::fs::rename(from, to),
        None => remove_all(from),
    })
}

/// `f`, tried for a few seconds: a virus scanner or a backup program may hold
/// a file for a moment.
pub fn patiently<T>(f: impl Fn() -> io::Result<T>) -> io::Result<T> {
    // What is damaged stays so (a cut-off JSON is an end too soon).
    use io::ErrorKind::{InvalidData, NotFound, UnexpectedEof};
    let start = Instant::now();
    loop {
        match f() {
            Err(e)
                if !matches!(e.kind(), NotFound | InvalidData | UnexpectedEof)
                    && start.elapsed() < Duration::from_secs(3) =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

/// At a start, before anything opens a store: finish the restore that is
/// waiting in `dir`, if any. `Err` = the stores are half of each and can be
/// neither finished nor put back now: the app must not start on them.
pub fn apply(dir: &Path) -> Result<Option<Outcome>, String> {
    apply_with(dir, &step)
}

/// The page has said what became of the restore.
pub fn shown(dir: &Path) {
    let done = dir.join(DONE);
    // The old data is still there when it couldn't be deleted at the start.
    let _ = remove_all(&done.join(SAID)).and_then(|()| std::fs::remove_dir(&done));
}

fn apply_with(dir: &Path, step: Step) -> Result<Option<Outcome>, String> {
    let (ready, done) = (dir.join(READY), dir.join(DONE));
    if waits(&ready).map_err(|e| e.to_string())? {
        let plan = read_plan(&ready.join(PLAN));
        // An earlier one's leftovers first: its name is needed again.
        let swapped = clean_up(dir, step)
            .and_then(|()| step(&done, None))
            .and_then(|()| swap(dir, &plan, step))
            .and_then(|()| step(&ready, Some(&done)));
        if let Err(why) = swapped {
            return put_back(dir, &plan, step, &why).map(Some);
        }
    }
    if patiently(|| done.join(PLAN).try_exists()).map_err(|e| e.to_string())? {
        let plan = read_plan(&done.join(PLAN));
        if let Err(why) = patiently(|| opens(dir, &plan)) {
            // The new database's log, if opening it left one.
            let logs = plan.away.iter().try_for_each(|n| step(&dir.join(n), None));
            return logs
                .and_then(|()| step(&done, Some(&ready)))
                .map_err(|e| format!("{why}; {e}"))
                .and_then(|()| put_back(dir, &plan, step, &why))
                .map(Some);
        }
        // From here on the old data never comes back.
        step(&done.join(PLAN), Some(&done.join(SAID))).map_err(|e| e.to_string())?;
    }
    if let Err(e) = clean_up(dir, step) {
        eprintln!("[backup] {e}");
    }
    let said = done.join(SAID);
    Ok(said.exists().then(|| {
        let plan = read_plan(&said);
        Outcome {
            ok: !plan.failed,
            text: plan.said,
        }
    }))
}

/// A restore is in `ready`, or a part of the old data.
fn waits(ready: &Path) -> io::Result<bool> {
    patiently(|| match std::fs::read_dir(ready.join(OLD)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => ready.join(PLAN).try_exists(),
        r => Ok(r?.next().is_some() || ready.join(PLAN).try_exists()?),
    })
}

/// The plan at `path`. [`commit`] gave the folder its name, so everything of
/// the restore is in it: one whose plan can't be read is finished all the same,
/// with what is there.
fn read_plan(path: &Path) -> Plan {
    let plan = patiently(|| Ok(serde_json::from_slice(&std::fs::read(path)?)?));
    plan.unwrap_or_else(|e| {
        eprintln!("[backup] {}: {e}", path.display());
        let folder = path.parent().unwrap_or(path);
        let in_it = |name: &str| {
            [NEW, OLD]
                .iter()
                .any(|d| folder.join(d).join(name).exists())
        };
        let kept = STORES.iter().filter(|s| s.choice.is_ok() && in_it(s.name));
        let put: Vec<String> = kept.map(|s| s.name.to_string()).collect();
        Plan {
            away: moved_out(&put),
            put,
            said: "Restored. Look in Settings › Engines which keys to enter again.".into(),
            failed: false,
        }
    })
}

/// What goes when `put` comes.
fn moved_out(put: &[String]) -> Vec<String> {
    let mut away = Vec::new();
    if put.iter().any(|n| n == history::FILE_NAME) {
        // The old database's log belongs to the old database.
        away.extend(["-wal", "-shm"].map(|log| format!("{}{log}", history::FILE_NAME)));
    }
    if put.iter().any(|n| n == notes::NOTES_DIR) {
        // It would move into the restored notes at the next start.
        away.push(format!("{}.txt", notes::SCRATCHPAD));
    }
    away
}

/// The new stores open and can be read, as the app is about to.
fn opens(dir: &Path, plan: &Plan) -> io::Result<()> {
    fn json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<()> {
        serde_json::from_slice::<T>(&std::fs::read(path)?)?;
        Ok(())
    }
    for name in &plan.put {
        let at = dir.join(name);
        std::fs::metadata(&at)
            .and_then(|_| match name.as_str() {
                crate::prefs::FILE_NAME => json::<Prefs>(&at),
                insights::FILE_NAME => json::<insights::Saved>(&at),
                suggestions::FILE_NAME => json::<Suggestions>(&at),
                history::FILE_NAME => History::open(&at)
                    .and_then(|h| h.saved(Retention::Keep, 0))
                    .map(drop)
                    .map_err(io::Error::other),
                notes::NOTES_DIR => NoteStore::new(&at)
                    .saved()
                    .map(drop)
                    .map_err(io::Error::other),
                _ => match MeetingStore::new(at).saved() {
                    Ok((_, 0)) => Ok(()),
                    Ok(_) => {
                        let kind = io::ErrorKind::InvalidData;
                        Err(io::Error::new(kind, "a file is damaged"))
                    }
                    Err(e) => Err(io::Error::other(e)),
                },
            })
            .map_err(|e| io::Error::new(e.kind(), format!("{name}: {e}")))?;
    }
    Ok(())
}

/// Old stores out, new ones in; one that broke off goes on where it stopped.
fn swap(dir: &Path, plan: &Plan, step: Step) -> io::Result<()> {
    let (old, new) = (dir.join(READY).join(OLD), dir.join(READY).join(NEW));
    std::fs::create_dir_all(&old)?;
    for name in plan.away.iter().chain(&plan.put) {
        let (here, was, next) = (dir.join(name), old.join(name), new.join(name));
        let waits = next.try_exists()?;
        if here.try_exists()? && (waits || plan.away.contains(name)) {
            match was.try_exists()? {
                false => named(name, step(&here, Some(&was)))?,
                // Not the person's: an older Murmur, started in between,
                // that doesn't know of the restore.
                true => named(name, step(&here, None))?,
            }
        }
        if waits {
            named(name, step(&next, Some(&here)))?;
        }
    }
    Ok(())
}

/// Undo [`swap`], wherever it stopped because of `why`. A crash in it leaves a
/// restore that waits, so the next start goes forward again.
fn put_back(dir: &Path, plan: &Plan, step: Step, why: &io::Error) -> Result<Outcome, String> {
    let ready = dir.join(READY);
    let (old, new) = (ready.join(OLD), ready.join(NEW));
    let text = format!("Nothing was restored: {why}");
    // Until the page has shown it.
    let say = || {
        let plan = Plan {
            said: text.clone(),
            failed: true,
            ..Default::default()
        };
        std::fs::create_dir_all(dir.join(DONE))?;
        write_synced(&dir.join(DONE).join(SAID), &plan)
    };
    let back = || {
        for name in plan.away.iter().chain(&plan.put).rev() {
            let (here, was, next) = (dir.join(name), old.join(name), new.join(name));
            if plan.put.contains(name) && !next.try_exists()? && here.try_exists()? {
                named(name, step(&here, Some(&next)))?;
            }
            if was.try_exists()? {
                named(name, step(&was, Some(&here)))?;
            }
        }
        if let Err(e) = say() {
            eprintln!("[backup] {e}");
        }
        // Or the next start would try again, over newer data.
        step(&ready.join(PLAN), None)
    };
    back().map_err(|e| format!("{why}; {e}"))?;
    if let Err(e) = step(&ready, None) {
        eprintln!("[backup] {e}");
    }
    Ok(Outcome { ok: false, text })
}

fn named<T>(name: &str, r: io::Result<T>) -> io::Result<T> {
    r.map_err(|e| io::Error::new(e.kind(), format!("{name}: {e}")))
}

/// Delete one that was never ready, and the old stores of one that is done,
/// except what a backup doesn't hold (recordings, files that aren't the app's).
// shortcut: those move by a rename, so the old data of a `meetings` folder that
// is a junction to another drive stays, and each start tries again; copy them
// when somebody has one.
fn clean_up(dir: &Path, step: Step) -> io::Result<()> {
    step(&dir.join(PART), None)?;
    if !waits(&dir.join(READY))? {
        step(&dir.join(READY), None)?;
    }
    let done = dir.join(DONE);
    for (folder, replaced) in [
        (notes::NOTES_DIR, note_file as fn(&str) -> bool),
        (meetings::MEETINGS_DIR, meeting_file),
    ] {
        let files = match std::fs::read_dir(done.join(OLD).join(folder)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            r => r?,
        };
        for f in files {
            let f = f?;
            let name = f.file_name();
            let to = dir.join(folder).join(&name);
            if !replaced(&name.to_string_lossy()) && !to.try_exists()? {
                step(&f.path(), Some(&to))?;
            }
        }
    }
    step(&done.join(OLD), None)?;
    step(&done.join(NEW), None)?;
    // Unless its words are still in it.
    let _ = std::fs::remove_dir(&done);
    Ok(())
}

fn note_file(name: &str) -> bool {
    let id = name.strip_suffix(".txt");
    name == notes::INDEX_FILE || name.ends_with(".tmp") || id.is_some_and(notes::valid_id)
}

fn meeting_file(name: &str) -> bool {
    let id = name.strip_suffix(".json");
    name.ends_with(".tmp") || id.is_some_and(meetings::valid_id)
}

// ------------------------------------------------------------------- files

/// Remove a file or folder; none there is fine.
fn remove_all(path: &Path) -> io::Result<()> {
    let r = match path.is_dir() {
        true => std::fs::remove_dir_all(path),
        false => std::fs::remove_file(path),
    };
    match r {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// JSON to a new file at `path`; [`sync_all`] follows.
fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    std::fs::write(path, serde_json::to_vec_pretty(value)?)
}

/// JSON to `path`, on the disk when this returns.
fn write_synced<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut w = io::BufWriter::new(std::fs::File::create(path)?);
    serde_json::to_writer(&mut w, value)?;
    w.into_inner()?.sync_all()
}

/// Every file under `dir` is on the disk.
fn sync_all(dir: &Path) -> io::Result<()> {
    for f in std::fs::read_dir(dir)? {
        let f = f?;
        match f.file_type()?.is_dir() {
            true => sync_all(&f.path())?,
            // Windows syncs only a file open for writing.
            false => std::fs::File::options()
                .write(true)
                .open(f.path())?
                .sync_all()?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
