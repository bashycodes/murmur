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
//!   [`apply`] only renames: one that breaks off is finished at the next
//!   start, one that can't be finished is undone.

use crate::credentials::{self, CredentialStore};
use crate::history::{self, History};
use crate::insights::{self, InsightsStore};
use crate::meetings::store::{self as meetings, Meeting, MeetingStore};
use crate::notes::{self, AutoSave, Note, NoteStore};
use crate::prefs::{write_json, Prefs, Retention};
use crate::suggestions::{self, SuggestionStore, Suggestions};
use murmur_core::engines::Engine;
use murmur_protocol::updates::parse_version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

pub const FORMAT: &str = "murmur-backup";
/// Version of the wrapper and of the sections (`docs/backup-format.md`).
pub const VERSION: u64 = 1;
const PLATFORM: &str = "windows";
/// Largest file read or written.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;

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
    pub notes: &'a Mutex<AutoSave>,
    pub history: Option<&'a Mutex<History>>,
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
        let history = live.history.ok_or("History can't be opened")?;
        let history = history.lock().unwrap().saved(retention, now_ms as i64);
        let (meetings, unread) =
            MeetingStore::new(live.dir.join(meetings::MEETINGS_DIR)).saved()?;
        let data = Data {
            settings: Some(settings),
            insights: Some(live.insights.lock().unwrap().saved()),
            learn_suggestions: Some(live.suggestions.lock().unwrap().data.clone()),
            notes: Some(live.notes.lock().unwrap().saved()?),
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
                true => std::fs::rename(&part, path).map_err(|e| e.to_string()),
                false => Err("your data is too large for one file".into()),
            });
        written.inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })
    }

    /// Read a file the person picked; `Err` says why it can't be restored.
    pub fn read(path: &Path) -> Result<Backup, String> {
        let open = |e: std::io::Error| format!("This file can't be read: {e}");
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
            && (d.settings.iter()).all(|s| s.is_object() && Prefs::deserialize(s).is_ok())
            && (d.notes.iter().flatten()).all(|n| notes::valid_id(&n.id))
            && unique(notes)
            && (d.history.iter().flatten()).all(|r| {
                let v = r.versions.iter().map(|v| v.n.to_string());
                unique(v.collect())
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

    /// Write the new stores next to the old ones, for [`commit`]. Nothing in
    /// use changes, also when it fails (a full disk).
    pub fn stage(&self, live: &Live, now_ms: u64) -> Result<(), String> {
        let d = &self.data;
        let part = live.dir.join(PART);
        let new = part.join(NEW);
        remove_all(&part).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&new).map_err(|e| e.to_string())?;
        let io = |e: std::io::Error| e.to_string();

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
            let (p, said) = settings_here(file, &here, live.creds, api_keys, now_ms);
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
            let now_here = live.history.map(|h| h.lock().unwrap());
            stage_history(&new, rows, now_here.as_deref(), keep, now_ms as i64)?;
            // The old database's log belongs to the old database.
            for log in ["-wal", "-shm"] {
                plan.away.push(format!("{}{log}", history::FILE_NAME));
            }
            plan.put.push(history::FILE_NAME.into());
        }
        if let Some(n) = &d.notes {
            NoteStore::new(new.join(notes::NOTES_DIR)).restore(n)?;
            // It would move into the restored notes at the next start.
            plan.away.push(format!("{}.txt", notes::SCRATCHPAD));
            plan.put.push(notes::NOTES_DIR.into());
        }
        if let Some(m) = &d.meetings {
            let dir = new.join(meetings::MEETINGS_DIR);
            std::fs::create_dir_all(&dir).map_err(io)?;
            for v in m {
                let v = sent_already(v.clone());
                let id = v["id"].as_str().unwrap_or_default();
                write_json(&dir.join(format!("{id}.json")), &v).map_err(io)?;
            }
            plan.put.push(meetings::MEETINGS_DIR.into());
        }
        sync_all(&new).map_err(io)?;
        write_synced(&part.join(PLAN), &plan).map_err(io)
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
    // One before it that never got its restart.
    remove_all(&dir.join(READY))
        .and_then(|()| std::fs::rename(dir.join(PART), dir.join(READY)))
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

/// A plugin that waited for this meeting's summary when the backup was made
/// must not send it again after a restore (D217: once per meeting).
fn sent_already(mut meeting: Value) -> Value {
    let runs = meeting.get_mut("plugins").and_then(Value::as_array_mut);
    for run in runs.into_iter().flatten() {
        run["ran"] = true.into();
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
    // Whoever restores has Murmur running: no first-run setup again.
    file.onboarded |= own.onboarded;

    let mut keys = Vec::new();
    let dev = &mut file.developer;
    // A key stays with the server it was saved for (D228).
    dev.token_dpapi = match dev.server.takes_token_of(&own.developer.server) {
        true => own.developer.token_dpapi,
        false => String::new(),
    };
    if !dev.server.host.is_empty() && dev.token_dpapi.is_empty() {
        keys.push("Murmur server token".to_string());
    }
    // A yes to OpenRouter is asked for again, as on the phone (D178).
    let or = &mut dev.cloud.openrouter;
    (or.stt.consent_host, or.stt.consent_at_ms) = Default::default();
    (or.cleanup.consent_host, or.cleanup.consent_at_ms) = Default::default();
    let on_openrouter = dev.functions.0.values().any(|e| *e == Engine::OpenRouter);
    if on_openrouter && !credentials::key_state(creds, credentials::OPENROUTER).set {
        keys.push("OpenRouter key".into());
    }

    let mut off = Vec::new();
    for a in file.voice_actions.items.iter_mut().filter(|a| a.enabled) {
        if crate::voice_actions::runs_program(a) && !program_is_here(a) {
            a.enabled = false;
            off.push(a.name.trim().to_string());
            continue;
        }
        for var in credentials::template_secrets(&a.template) {
            if credentials::plugin_secret(creds, var).is_none() && std::env::var_os(var).is_none() {
                keys.push(format!("{} token", a.name.trim()));
            }
        }
    }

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
    if !off.is_empty() {
        said.push_str(&format!(
            " Switched off, their program isn't on this PC: {}.",
            off.join(", ")
        ));
    }
    (file, said)
}

/// The program plugin `a` runs is a file on this PC. One on the network
/// counts as missing: a file from elsewhere must not start a program there.
fn program_is_here(a: &murmur_core::actions::Action) -> bool {
    use murmur_core::actions::StepKind;
    a.steps.iter().all(|s| match &s.kind {
        StepKind::Script { path } => {
            let p = path.trim();
            !p.starts_with(r"\\") && !p.starts_with("//") && Path::new(p).is_file()
        }
        _ => true,
    })
}

// ------------------------------------------------------ the swap at a start

/// Being written; thrown away at a start.
const PART: &str = "restore.part";
/// Whole, as long as its [`PLAN`] is there: the next start swaps it in.
const READY: &str = "restore";
/// Swapped in: the old stores in it are deleted.
const DONE: &str = "restore.done";
/// In [`READY`]: the new stores, the old ones moved out, and the [`Plan`].
const NEW: &str = "new";
const OLD: &str = "old";
const PLAN: &str = "plan.json";

#[derive(Default, Serialize, Deserialize)]
struct Plan {
    /// Moved out, with nothing in its place.
    away: Vec<String>,
    /// Replaced by its twin in [`NEW`].
    put: Vec<String>,
    /// What the page says once it is done.
    said: String,
}

/// What became of a restore, for the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
}

type Move<'a> = &'a dyn Fn(&Path, &Path) -> std::io::Result<()>;

/// At a start, before anything opens a store: finish the restore that is
/// waiting in `dir`, if any. `Err` = the stores are half of each and can be
/// neither finished nor put back now: the app must not start on them.
pub fn apply(dir: &Path) -> Result<Option<Outcome>, String> {
    apply_with(dir, &move_patiently)
}

/// A virus scanner or a backup program may hold a file for a moment.
fn move_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    let start = Instant::now();
    loop {
        match std::fs::rename(from, to) {
            Err(_) if start.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

fn apply_with(dir: &Path, mv: Move) -> Result<Option<Outcome>, String> {
    let ready = dir.join(READY);
    let mut outcome = None;
    // An earlier one's leftovers first: its name is needed again.
    let cleaned = clean_up(dir);
    if let Some(plan) = read_plan(&ready)? {
        let done = cleaned
            .and_then(|()| swap(dir, &plan, mv))
            .and_then(|()| mv(&ready, &dir.join(DONE)));
        outcome = Some(match done {
            Ok(()) => Outcome {
                ok: true,
                text: plan.said,
            },
            Err(why) => {
                put_back(dir, &plan, mv).map_err(|e| format!("{why}; {e}"))?;
                // Or the next start would try again, over newer data.
                mv(&ready.join(PLAN), &ready.join("undone")).map_err(|e| e.to_string())?;
                Outcome {
                    ok: false,
                    text: format!("Nothing was restored: {why}"),
                }
            }
        });
    }
    if let Err(e) = clean_up(dir) {
        eprintln!("[backup] {e}");
    }
    Ok(outcome)
}

fn read_plan(ready: &Path) -> Result<Option<Plan>, String> {
    let path = ready.join(PLAN);
    match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        r => r.and_then(|b| Ok(serde_json::from_slice(&b)?)).map(Some),
    }
    .map_err(|e| format!("{}: {e}", path.display()))
}

/// Old stores out, new ones in; one that broke off goes on where it stopped.
fn swap(dir: &Path, plan: &Plan, mv: Move) -> std::io::Result<()> {
    let (old, new) = (dir.join(READY).join(OLD), dir.join(READY).join(NEW));
    std::fs::create_dir_all(&old)?;
    for name in plan.away.iter().chain(&plan.put) {
        let (here, was, next) = (dir.join(name), old.join(name), new.join(name));
        let waits = next.try_exists()?;
        if here.try_exists()? && (waits || plan.away.contains(name)) {
            match was.try_exists()? {
                false => named(name, mv(&here, &was))?,
                // Not the person's: an older Murmur, started in between,
                // that doesn't know of the restore.
                true => named(name, remove_all(&here))?,
            }
        }
        if waits {
            named(name, mv(&next, &here))?;
        }
    }
    Ok(())
}

/// Undo [`swap`], wherever it stopped.
fn put_back(dir: &Path, plan: &Plan, mv: Move) -> std::io::Result<()> {
    let (old, new) = (dir.join(READY).join(OLD), dir.join(READY).join(NEW));
    for name in plan.away.iter().chain(&plan.put).rev() {
        let (here, was, next) = (dir.join(name), old.join(name), new.join(name));
        if plan.put.contains(name) && !next.try_exists()? && here.try_exists()? {
            named(name, mv(&here, &next))?;
        }
        if was.try_exists()? {
            named(name, mv(&was, &here))?;
        }
    }
    Ok(())
}

fn named<T>(name: &str, r: std::io::Result<T>) -> std::io::Result<T> {
    r.map_err(|e| std::io::Error::new(e.kind(), format!("{name}: {e}")))
}

/// Delete the old stores of a restore that is done, except what a backup
/// doesn't hold (recordings, files that aren't the app's), and one that was
/// never ready.
fn clean_up(dir: &Path) -> std::io::Result<()> {
    remove_all(&dir.join(PART))?;
    if !dir.join(READY).join(PLAN).try_exists()? {
        remove_all(&dir.join(READY))?;
    }
    let old = dir.join(DONE).join(OLD);
    for (folder, replaced) in [
        (notes::NOTES_DIR, note_file as fn(&str) -> bool),
        (meetings::MEETINGS_DIR, meeting_file),
    ] {
        let Ok(files) = std::fs::read_dir(old.join(folder)) else {
            continue;
        };
        for f in files {
            let f = f?;
            let name = f.file_name();
            let to = dir.join(folder).join(&name);
            if !replaced(&name.to_string_lossy()) && !to.try_exists()? {
                std::fs::rename(f.path(), to)?;
            }
        }
    }
    remove_all(&dir.join(DONE))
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
fn remove_all(path: &Path) -> std::io::Result<()> {
    let r = match path.is_dir() {
        true => std::fs::remove_dir_all(path),
        false => std::fs::remove_file(path),
    };
    match r {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// JSON to `path`, on the disk when this returns.
fn write_synced<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let mut w = std::io::BufWriter::new(std::fs::File::create(path)?);
    serde_json::to_writer(&mut w, value)?;
    w.into_inner()?.sync_all()
}

/// Every file under `dir` is on the disk.
fn sync_all(dir: &Path) -> std::io::Result<()> {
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
