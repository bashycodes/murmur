use super::*;
use crate::credentials::MemoryStore;
use crate::history::{Details, Entry, Retried};
use crate::meetings::record::Source;
use crate::meetings::store::{MeetingSummary, Question, Status, SummaryStatus};
use crate::secrets::{protect, unprotect};
use murmur_core::insights::LocalDate;
use serde_json::json;
use std::cell::Cell;

const NOW: u64 = 1_800_000_000_000;

/// A made-up profile in its own folder, removed with it.
struct Profile {
    dir: PathBuf,
    prefs: RwLock<Prefs>,
    insights: Mutex<InsightsStore>,
    suggestions: Mutex<SuggestionStore>,
    notes: Mutex<AutoSave>,
    history: Option<Mutex<History>>,
    creds: std::sync::Arc<MemoryStore>,
}

fn new_dir() -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("murmur-backup-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A copy of `dir`: making a full profile takes much longer.
fn copy(dir: &Path, to: PathBuf) -> PathBuf {
    std::fs::create_dir_all(&to).unwrap();
    for f in std::fs::read_dir(dir).unwrap() {
        let f = f.unwrap();
        let to = to.join(f.file_name());
        match f.file_type().unwrap().is_dir() {
            true => drop(copy(&f.path(), to)),
            false => drop(std::fs::copy(f.path(), to).unwrap()),
        }
    }
    to
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Profile {
    /// What the app opens at a start, in `dir`.
    fn open(dir: PathBuf, creds: std::sync::Arc<MemoryStore>) -> Profile {
        std::fs::create_dir_all(&dir).unwrap();
        let notes = NoteStore::new(dir.join("notes"));
        notes::migrate_scratchpad(&dir, notes.dir()).unwrap();
        Profile {
            prefs: RwLock::new(Prefs::load(&dir.join("prefs.json")).0),
            insights: Mutex::new(InsightsStore::open(&dir.join("insights.json"))),
            suggestions: Mutex::new(SuggestionStore::open(&dir.join("suggestions.json"))),
            notes: Mutex::new(AutoSave::new(notes, 750)),
            history: Some(Mutex::new(
                History::open(&dir.join("history.sqlite")).unwrap(),
            )),
            creds,
            dir,
        }
    }

    fn empty() -> Profile {
        Profile::open(new_dir(), MemoryStore::new())
    }

    /// Something in every store, `tag` in each text.
    fn full(tag: &str) -> Profile {
        let p = Profile::empty();
        let script = p.dir.join("lamp.sh");
        std::fs::write(&script, "").unwrap();
        p.edit(|s| {
            *s = serde_json::from_value(json!({
                "theme": "light", "onboarded": true, "whats_new_2": false,
                "launch_at_login": true, "retention": "days_30",
                "microphone": "Desk mic", "model_path": "/pc/model.bin",
                "styles": {"personal": "casual", "work": "formal", "email": "formal", "other": "formal"},
                "app_buckets": {"passwords.example.com": "work"},
                "summary_prompt": format!("Summarise for {tag}"),
                "dictionary": [
                    {"word": format!("Word{tag}"), "replacement": null, "is_snippet": false, "uses": 3},
                    {"word": "my sign-off", "replacement": "Best\nregards", "is_snippet": true},
                ],
                "voice_actions": {"v": 1, "items": [
                    {"id": "va_lamp", "name": "Lamp", "enabled": true,
                     "trigger": {"kind": "hold", "chord": "ctrl+shift+1"}, "entry": ["s1"],
                     "steps": [{"id": "s1", "kind": "script", "path": script}]},
                ]},
                "developer": {"server": {"host": "https://murmur.example.lan", "port": 7313}},
                "prefs_rev": crate::prefs::PREFS_REV,
            }))
            .unwrap();
            s.migrate();
            s.developer.token_dpapi = protect(&format!("token-{tag}-0123456789")).unwrap();
        });
        {
            let mut i = p.insights.lock().unwrap();
            i.record(LocalDate(20_000), 120, 60_000, "editor.exe");
            i.extra.routes = [("2027-01-01".into(), [("pc".into(), 4)].into())].into();
            i.save().unwrap();
            let mut s = p.suggestions.lock().unwrap();
            s.data.dismissed.push(format!("no{tag}"));
            s.save().unwrap();
        }
        p.note("scratchpad", &format!("quick {tag}"));
        p.note("note-1", &format!("first line {tag}\r\nשורה שנייה"));
        {
            let mut n = p.notes.lock().unwrap();
            n.flush_all();
            n.set_pinned("note-1", true).unwrap();
        }
        {
            let mut h = p.history();
            for n in 0..3i64 {
                let e = Entry {
                    ts: NOW as i64 - 1_000 + n,
                    app: "editor.exe".into(),
                    raw: format!("said {tag} {n}"),
                    formatted: Some(format!("Said {tag} {n}.")),
                    pasted: Some(format!("Said {tag} {n}.")),
                    words: 3,
                    command: n == 2,
                    answered: n == 2,
                    details: Details {
                        stt_model: Some("base".into()),
                        total_ms: Some(400),
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let id = h.record(&e, Retention::Keep, NOW as i64).unwrap().unwrap();
                h.record_audio(id, &[1, 2, 3], Some("work"), 20).unwrap();
            }
            let again = Retried {
                raw: format!("said again {tag}"),
                ..Default::default()
            };
            h.apply_retry(1, &again, NOW as i64).unwrap();
        }
        let m = p.meetings();
        m.save(&meeting("m1", tag)).unwrap();
        std::fs::write(m.audio_path("m1", Source::Mic), "wav").unwrap();
        p
    }

    fn live(&self) -> Live<'_> {
        Live {
            prefs: &self.prefs,
            insights: &self.insights,
            suggestions: &self.suggestions,
            notes: &self.notes,
            history: self.history.as_ref(),
            creds: &*self.creds,
            dir: &self.dir,
        }
    }

    fn history(&self) -> std::sync::MutexGuard<'_, History> {
        self.history.as_ref().unwrap().lock().unwrap()
    }

    fn meetings(&self) -> MeetingStore {
        MeetingStore::new(self.dir.join("meetings"))
    }

    fn edit(&self, f: impl FnOnce(&mut Prefs)) {
        let mut p = self.prefs.write().unwrap();
        f(&mut p);
        p.save(&self.dir.join("prefs.json")).unwrap();
    }

    fn note(&self, id: &str, text: &str) {
        self.notes.lock().unwrap().edit(id, text, 0).unwrap();
    }

    fn collect(&self) -> Backup {
        self.live().collect_ok()
    }

    /// The app closes: its last writes go out, and the History database is
    /// left with its log, as nothing closes it.
    fn quit(mut self) -> (PathBuf, std::sync::Arc<MemoryStore>) {
        self.notes.lock().unwrap().flush_all();
        let db = ["", "-wal", "-shm"].map(|n| self.dir.join(format!("history.sqlite{n}")));
        let open = db.each_ref().map(|f| std::fs::read(f).unwrap());
        self.history = None;
        for (f, bytes) in db.iter().zip(open) {
            std::fs::write(f, bytes).unwrap();
        }
        (std::mem::take(&mut self.dir), self.creds.clone())
    }

    /// `b` restored here: staged, closed, swapped in, opened again.
    fn restore(self, b: &Backup) -> (Profile, String) {
        b.prepare(&self);
        let (dir, creds) = self.quit();
        let done = apply(&dir).unwrap().unwrap();
        assert!(done.ok, "{}", done.text);
        (Profile::open(dir, creds), done.text)
    }

    /// Every store's content, to compare.
    fn all(&self) -> Content {
        let b = self.collect();
        Content {
            prefs: self.prefs.read().unwrap().clone(),
            insights: b.data.insights.unwrap(),
            suggestions: b.data.learn_suggestions.unwrap(),
            notes: b.data.notes.unwrap(),
            history: b.data.history.unwrap(),
            meetings: b.data.meetings.unwrap(),
        }
    }
}

impl Backup {
    fn prepare(&self, at: &Profile) {
        self.stage(&at.live(), NOW).unwrap();
        commit(&at.dir).unwrap();
    }
}

impl Live<'_> {
    fn collect_ok(&self) -> Backup {
        let (b, unread) = Backup::collect(self, NOW).unwrap();
        assert_eq!(unread, 0);
        // As a file, so that what is compared went through one.
        Backup::decode(&serde_json::to_vec(&b).unwrap(), murmur_build_info::VERSION).unwrap()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Content {
    prefs: Prefs,
    insights: insights::Saved,
    suggestions: Suggestions,
    notes: Vec<Note>,
    history: Vec<history::Saved>,
    meetings: Vec<Value>,
}

fn meeting(id: &str, tag: &str) -> Meeting {
    serde_json::from_value(json!({
        "id": id, "started_ms": NOW, "duration_ms": 60_000, "status": Status::Done,
        "turns": [{"speaker": "me", "start_ms": 0, "end_ms": 900, "text": format!("hello {tag}")},
                  {"speaker": "others", "start_ms": 900, "end_ms": 2_000, "text": "hi", "voice": 1}],
        "speaker_names": {"1": "Sample Name"},
        "summary": MeetingSummary {
            status: SummaryStatus::Done, text: format!("About {tag}"), ..Default::default()
        },
        "questions": [Question { at_ms: 5, question: "Who?".into(), answer: tag.into() }],
        "plugins": [{"id": "va_lamp", "ran": true, "tries": 1, "at_ms": 9, "ok": true, "text": "Sent"}],
    }))
    .unwrap()
}

/// Every entry of `dir` except what a restore leaves for itself.
fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

// ------------------------------------------------------------- round trips

#[test]
fn everything_is_back_on_the_same_profile() {
    let p = Profile::full("one");
    let before = p.all();
    let b = p.collect();
    // All of it changes after the backup.
    p.edit(|s| {
        s.dictionary.clear();
        s.theme = crate::prefs::Theme::Dark;
        s.voice_actions.items.clear();
    });
    p.note("scratchpad", "newer");
    p.note("note-2", "a new note");
    p.history().clear().unwrap();
    p.meetings().save(&meeting("m2", "later")).unwrap();
    p.suggestions.lock().unwrap().data.dismissed.clear();
    *p.insights.lock().unwrap() = InsightsStore::open(&p.dir.join("none"));

    let (p, said) = p.restore(&b);
    assert_eq!(p.all(), before);
    assert_eq!(said, "Restored.");
    assert!(p.meetings().has_audio("m1"), "the recording stays");
    let left: Vec<_> = files(&p.dir);
    assert!(!left.iter().any(|f| f.contains("restore")), "{left:?}");
}

#[test]
fn everything_is_there_on_an_empty_profile() {
    let from = Profile::full("one");
    let mut before = from.all();
    let (to, said) = Profile::empty().restore(&from.collect());
    // Its own: no microphone or model is chosen here, and no token is saved.
    before.prefs.microphone = None;
    before.prefs.model_path = None;
    before.prefs.developer.token_dpapi.clear();
    assert_eq!(to.all(), before);
    assert_eq!(said, "Restored. Enter again: Murmur server token.");
}

#[test]
fn recordings_stay_with_the_dictations_and_other_files_in_their_folders() {
    let p = Profile::full("one");
    let b = p.collect();
    p.history().delete(2).unwrap();
    std::fs::write(p.dir.join("notes/My own list.txt"), "mine").unwrap();
    std::fs::write(p.dir.join("scratchpad.txt"), "from before Notes").unwrap();
    let (p, _) = p.restore(&b);
    let h = p.history();
    let kept = h.audio(1).unwrap().unwrap();
    assert_eq!(
        (kept.pcm, kept.bucket),
        (vec![1, 2, 3], Some("work".into()))
    );
    assert!(!h.has_audio(2).unwrap(), "it was gone when it was restored");
    assert!(p.dir.join("notes/My own list.txt").exists());
    assert_eq!(
        p.notes.lock().unwrap().load("scratchpad").unwrap(),
        "quick one"
    );
}

#[test]
fn a_missing_section_leaves_its_store_alone() {
    let from = Profile::full("one").collect();
    let p = Profile::full("two");
    let (own, all) = (p.all(), from_file(&from));
    let (two, creds) = p.quit();
    for section in [
        "settings",
        "insights",
        "learn_suggestions",
        "notes",
        "history",
        "meetings",
    ] {
        let mut v = serde_json::to_value(&from).unwrap();
        v["data"].as_object_mut().unwrap().remove(section).unwrap();
        let b = Backup::decode(v.to_string().as_bytes(), murmur_build_info::VERSION).unwrap();
        let p = Profile::open(copy(&two, new_dir()), creds.clone());
        let (p, _) = p.restore(&b);
        let now = p.all();
        let is_own =
            |same: bool, name: &str| assert_eq!(same, name == section, "{section}: {name}");
        is_own(
            now.prefs.summary_prompt == own.prefs.summary_prompt,
            "settings",
        );
        is_own(now.suggestions == own.suggestions, "learn_suggestions");
        is_own(now.notes == own.notes, "notes");
        is_own(now.history == own.history, "history");
        is_own(now.meetings == own.meetings, "meetings");
        // The two profiles count the same.
        assert_eq!(now.insights, all.insights);
    }
    std::fs::remove_dir_all(two).unwrap();
}

fn from_file(b: &Backup) -> Content {
    let d = &b.data;
    Content {
        prefs: Prefs::deserialize(d.settings.as_ref().unwrap()).unwrap(),
        insights: d.insights.clone().unwrap(),
        suggestions: d.learn_suggestions.clone().unwrap(),
        notes: d.notes.clone().unwrap(),
        history: d.history.clone().unwrap(),
        meetings: d.meetings.clone().unwrap(),
    }
}

#[test]
fn a_backup_has_the_edit_that_is_not_saved_and_the_databases_log() {
    let p = Profile::full("one");
    assert!(p.dir.join("history.sqlite-wal").metadata().unwrap().len() > 0);
    p.note("note-1", "typed just now");
    let b = p.collect();
    let notes = b.data.notes.unwrap();
    assert!(notes.iter().any(|n| n.text == "typed just now"));
    assert_eq!(b.data.history.unwrap().len(), 3);
}

#[test]
fn a_backup_is_whole_while_the_app_writes() {
    let p = Profile::full("one");
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            let on = |_: &i32| !stop.load(std::sync::atomic::Ordering::SeqCst);
            for n in (0..).take_while(on) {
                let r = Retried {
                    raw: format!("again {n}"),
                    ..Default::default()
                };
                p.history().apply_retry(1, &r, NOW as i64).unwrap();
                p.note("note-1", &format!("{n}"));
                p.meetings().save(&meeting("m1", &format!("{n}"))).unwrap();
            }
        });
        for _ in 0..30 {
            // A row always holds its newest version.
            for r in p.collect().data.history.unwrap() {
                if let Some(v) = r.versions.last() {
                    assert_eq!(v.raw, r.entry.raw);
                }
            }
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
    });
}

// --------------------------------------------------------------- refusals

#[test]
fn a_file_that_cannot_be_restored_says_why() {
    let good = Profile::full("one").collect();
    let text = serde_json::to_string(&good).unwrap();
    let good = serde_json::to_value(good).unwrap();
    let with = |path: &str, v: Value| {
        let mut b = good.clone();
        *b.pointer_mut(path).unwrap() = v;
        b.to_string()
    };
    let same = |path: &str| {
        let list = good.pointer(path).unwrap().as_array().unwrap();
        with(path, json!([list[0], list[0]]))
    };
    let now = "2.6.3";
    let good_at = |v: &str| with("/app_version", v.into());
    assert!(Backup::decode(good_at("2.6.3").as_bytes(), now).is_ok());
    assert!(Backup::decode(good_at("2.6.2").as_bytes(), now).is_ok());
    let newer = "This backup is from a newer Murmur (2.10.0). Update this one first.";
    let v2 = "This backup is from a newer Murmur (2.6.3). Update this one first.";
    let mut later = good.clone();
    (later["version"], later["app_version"]) = (2.into(), "2.6.3".into());
    // A new format may change every section.
    later["data"] = "x".into();
    for (file, why) in [
        ("".into(), NOT_ONE),
        ("not json".into(), NOT_ONE),
        ("[1]".into(), NOT_ONE),
        (r#"{"notes": []}"#.into(), NOT_ONE),
        (with("/format", "murmur-plugins".into()), NOT_ONE),
        (with("/platform", "android".into()), FROM_A_PHONE),
        (good_at("2.10.0"), newer),
        (later.to_string(), v2),
        (text[..text.len() / 2].into(), DAMAGED),
        (with("/data", json!({})), DAMAGED),
        (with("/data", json!([])), DAMAGED),
        (with("/platform", "".into()), DAMAGED),
        (good_at("two"), DAMAGED),
        (with("/version", 0.into()), DAMAGED),
        (with("/data/settings", json!([])), DAMAGED),
        (with("/data/settings/theme", 5.into()), DAMAGED),
        (with("/data/insights", 5.into()), DAMAGED),
        (with("/data/learn_suggestions/pending", 5.into()), DAMAGED),
        (with("/data/notes/0/id", "../prefs".into()), DAMAGED),
        (with("/data/notes/0/text", 5.into()), DAMAGED),
        (same("/data/notes"), DAMAGED),
        (with("/data/history/0/ts", "x".into()), DAMAGED),
        (same("/data/history"), DAMAGED),
        (same("/data/history/0/versions"), DAMAGED),
        (with("/data/meetings/0/id", r"..\x".into()), DAMAGED),
        (with("/data/meetings/0/turns", 5.into()), DAMAGED),
        (same("/data/meetings"), DAMAGED),
    ] {
        let got = Backup::decode(file.as_bytes(), now).err();
        let cut: String = file.chars().take(200).collect();
        assert_eq!(got.as_deref(), Some(why), "{cut}");
    }
}

/// The refusals' texts are the ones the settings_mock shows.
#[test]
fn a_phones_own_file_is_refused() {
    let f = br#"{"format":"murmur-backup","version":1,"app_version":"2.6.3","platform":"android",
        "created":"2026-12-26T10:00:00+02:00","data":{"settings":{"theme":{"type":"string","value":"dark"}}}}"#;
    assert_eq!(Backup::decode(f, "2.6.3").err().unwrap(), FROM_A_PHONE);
}

#[test]
fn a_backup_that_cannot_be_written_leaves_the_one_there() {
    let p = Profile::full("one");
    let to = p.dir.join("out");
    std::fs::create_dir(&to).unwrap();
    let file = to.join("b.json");
    p.collect().write(&file).unwrap();
    assert!(Backup::read(&file).is_ok());
    assert_eq!(files(&to), ["b.json"]);
    // The place it is written to first is taken.
    std::fs::create_dir(to.join("b.json.part")).unwrap();
    assert!(p.collect().write(&file).is_err());
    assert!(Backup::read(&file).is_ok());
}

// ------------------------------------------------- a restore that breaks off

/// How many moves the restore waiting in a copy of `dir` is.
fn moves(dir: &Path) -> usize {
    let dir = copy(dir, new_dir());
    let n = Cell::new(0);
    apply_with(&dir, &|a, b| {
        n.set(n.get() + 1);
        std::fs::rename(a, b)
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    n.get()
}

#[test]
fn a_crash_at_any_step_is_finished_at_the_next_start() {
    let b = Profile::full("one").collect();
    for (to, at_least) in [(Profile::full("two"), 14), (Profile::empty(), 7)] {
        b.prepare(&to);
        let (waiting, creds) = to.quit();
        let steps = moves(&waiting);
        assert!(steps >= at_least, "{steps}");
        let whole = copy(&waiting, new_dir());
        assert!(apply(&whole).unwrap().unwrap().ok);
        let whole = Profile::open(whole, creds.clone()).all();
        for at in 0..=steps {
            let dir = copy(&waiting, new_dir());
            // Before each move, and after the last.
            let n = Cell::new(0);
            let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                apply_with(&dir, &|a, b| {
                    let now = n.replace(n.get() + 1);
                    assert!(now != at, "crash");
                    std::fs::rename(a, b).unwrap();
                    assert!(now + 1 != steps, "crash");
                    Ok(())
                })
            }));
            assert!(crash.is_err());
            // After the last only cleaning up is left.
            let o = apply(&dir).unwrap();
            assert_eq!(o.is_none(), at == steps, "{at}");
            let p = Profile::open(dir, creds.clone());
            assert_eq!(p.all(), whole, "{at}");
            assert!(!files(&p.dir).iter().any(|f| f.contains("restore")));
        }
        std::fs::remove_dir_all(waiting).unwrap();
    }
}

#[test]
fn a_step_that_fails_puts_everything_back() {
    let b = Profile::full("one").collect();
    let p = Profile::full("two");
    let before = p.all();
    b.prepare(&p);
    let (waiting, creds) = p.quit();
    for at in 0..moves(&waiting) {
        let dir = copy(&waiting, new_dir());
        let n = Cell::new(0);
        let o = apply_with(&dir, &|a, b| {
            if n.replace(n.get() + 1) == at {
                return Err(std::io::Error::other("in use"));
            }
            std::fs::rename(a, b)
        });
        let o = o.unwrap().unwrap();
        assert!(!o.ok);
        assert!(o.text.starts_with("Nothing was restored: "), "{}", o.text);
        assert!(o.text.ends_with("in use"), "{}", o.text);
        assert!(apply(&dir).unwrap().is_none(), "not tried again");
        let p = Profile::open(dir, creds.clone());
        assert_eq!(p.all(), before, "{at}");
        assert!(p.meetings().has_audio("m1"));
        assert!(p.history().has_audio(1).unwrap());
        assert!(!files(&p.dir).iter().any(|f| f.contains("restore")));
    }
    std::fs::remove_dir_all(waiting).unwrap();
}

/// Neither forward nor back: the app must not start, and the next start,
/// with the file free again, finishes.
#[test]
fn what_cannot_be_put_back_stops_the_start() {
    let b = Profile::full("one").collect();
    let p = Profile::full("two");
    b.prepare(&p);
    let (dir, creds) = p.quit();
    let n = Cell::new(0);
    let stuck = apply_with(&dir, &|a, b| {
        if n.replace(n.get() + 1) >= 3 {
            return Err(std::io::Error::other("in use"));
        }
        std::fs::rename(a, b)
    });
    assert!(stuck.unwrap_err().contains("in use"));
    assert!(apply(&dir).unwrap().unwrap().ok);
    let p = Profile::open(dir, creds);
    assert_eq!(p.all().notes, b.data.notes.unwrap());
}

/// A file another program holds, for real: an open file on Windows, a folder
/// that lets nothing out here.
#[test]
fn a_locked_store_restores_nothing() {
    let b = Profile::full("one").collect();
    let p = Profile::full("two");
    let before = p.all();
    b.prepare(&p);
    let (dir, creds) = p.quit();
    #[cfg(windows)]
    let held = {
        use std::os::windows::fs::OpenOptionsExt;
        let mut o = std::fs::File::options();
        // No sharing, as a program that locks its file.
        o.read(true)
            .share_mode(0)
            .open(dir.join("notes/note-1.txt"))
            .unwrap()
    };
    #[cfg(unix)]
    let held = {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return; // Nothing is forbidden to root.
        }
        // Moving a folder writes its "..", which this forbids.
        let to = |m| std::fs::set_permissions(dir.join("notes"), PermissionsExt::from_mode(m));
        to(0o500).unwrap();
        to
    };
    let o = apply(&dir).unwrap().unwrap();
    #[cfg(windows)]
    drop(held);
    #[cfg(unix)]
    held(0o700).unwrap();
    assert!(
        !o.ok && o.text.starts_with("Nothing was restored: notes: "),
        "{o:?}"
    );
    assert_eq!(Profile::open(dir, creds).all(), before);
}

/// A disk that is full or refuses while the new stores are written: nothing
/// in use has changed, and nothing waits for the next start.
#[test]
fn a_restore_that_cannot_be_prepared_changes_nothing() {
    let b = Profile::full("one").collect();
    let p = Profile::full("two");
    let before = p.all();
    // Two rows the database refuses stand in for the disk: past the notes.
    let mut bad = serde_json::to_value(&b).unwrap();
    let row = bad["data"]["history"][0].clone();
    bad["data"]["history"].as_array_mut().unwrap().push(row);
    let bad: Backup = serde_json::from_value(bad).unwrap();
    assert!(bad.stage(&p.live(), NOW).is_err());
    assert!(p.dir.join(PART).exists());
    let (dir, creds) = p.quit();
    assert!(apply(&dir).unwrap().is_none());
    let p = Profile::open(dir, creds);
    assert_eq!(p.all(), before);
    assert!(!files(&p.dir).iter().any(|f| f.contains("restore")));
}

/// Every amount of space that is too little, on a real full disk: run the
/// test binary with TMPDIR on a tmpfs of its own (`docker run --tmpfs
/// /t:size=3m`) and `full_disk --ignored`.
#[test]
#[ignore = "needs TMPDIR on a disk of a few megabytes"]
fn a_full_disk_changes_nothing() {
    let b = Profile::full("one").collect();
    let p = Profile::full("two");
    let before = p.all();
    let filler = p.dir.join("models");
    let mut failed = 0;
    for free in (0..).map(|n| n * 8 * 1024) {
        // All that is left, then `free` bytes back.
        let mut size = 0;
        let mut f = std::fs::File::create(&filler).unwrap();
        while std::io::Write::write_all(&mut f, &[1; 4096]).is_ok() {
            size += 4096;
        }
        f.set_len(size - free).unwrap();
        let staged = b.stage(&p.live(), NOW);
        discard(&p.dir);
        std::fs::remove_file(&filler).unwrap();
        assert_eq!(p.all(), before, "{free}");
        match staged {
            Ok(()) => break,
            Err(_) => failed += 1,
        }
    }
    println!("{failed} sizes failed");
    assert!(failed > 3);
}

/// The note's window is open and the person types until the app is gone; a
/// dictation and a meeting are written late too.
#[test]
fn what_the_app_still_writes_never_reaches_the_restored_data() {
    let b = Profile::full("one").collect();
    let p = Profile::full("two");
    b.prepare(&p);
    p.note("note-1", "typed after the restore began");
    p.note("note-9", "a new one");
    let late = Entry {
        ts: NOW as i64,
        raw: "late".into(),
        ..Default::default()
    };
    p.history()
        .record(&late, Retention::Keep, NOW as i64)
        .unwrap();
    p.meetings().save(&meeting("m1", "late")).unwrap();
    p.edit(|s| s.dictionary.clear());
    let (dir, creds) = p.quit();
    assert!(dir.join("notes/note-9.txt").exists());
    assert!(apply(&dir).unwrap().unwrap().ok);
    let now = Profile::open(dir, creds).all();
    let want = from_file(&b);
    assert_eq!((now.notes, now.history), (want.notes, want.history));
    assert_eq!(now.meetings, want.meetings);
    assert_eq!(now.prefs.dictionary, want.prefs.dictionary);
}

// ----------------------------------------------------- keys, consents, PCs

fn ai(url: &str, consent: &str) -> Prefs {
    let mut p = Prefs::default();
    let cc = &mut p.developer.cloud.custom_cleanup;
    cc.base_url = url.into();
    (cc.consent_host, cc.consent_at_ms) = (consent.into(), 5);
    (cc.stt_consent_host, cc.stt_consent_at_ms) = (consent.into(), 5);
    p
}

#[test]
fn a_restored_ai_server_never_gets_another_ones_key() {
    let (a, b) = ("https://a.example.com/v1", "https://b.example.com/v1");
    let plain = "http://a.example.com/v1";
    let here = ai(a, "a.example.com");
    // (saved for, `None` = a key from before D228; the file's server; may go)
    for (saved_for, url, goes) in [
        (Some(a), a, true),
        (Some(a), b, false),
        (Some(a), plain, false),
        (Some(plain), a, true),
        (None, a, true),
        (None, b, false),
        (None, plain, false),
    ] {
        let creds = MemoryStore::new();
        match saved_for {
            Some(s) => credentials::store_custom_key(&*creds, "sk-1", s).unwrap(),
            None => creds.set(credentials::CUSTOM, "sk-1").unwrap(),
        }
        bind_old_key(&here, &*creds);
        // The file brings a yes for its own server.
        let host = ai(url, "").developer.cloud.custom_cleanup.host();
        let (p, said) = settings_here(ai(url, &host), &here, &*creds, false, NOW);
        let cc = p.developer.cloud.custom_cleanup;
        assert_eq!(cc.base_url, url);
        assert_eq!(cc.consent_ok(), goes, "{saved_for:?} {url}");
        assert_eq!(cc.stt_consent_ok(), goes, "{saved_for:?} {url}");
        let may = credentials::custom_key_to(&*creds, &cc, url).is_some();
        assert_eq!(may, goes, "{saved_for:?} {url}");
        let ask = if goes {
            ""
        } else {
            " Enter again: AI server key."
        };
        assert_eq!(said, ask);
        // It is kept, and works again with its own server.
        assert!(credentials::custom_key(&*creds).is_some());
        let (_, bound) = credentials::custom_key_and_address(&*creds).unwrap();
        assert_eq!(bound.as_deref(), Some(saved_for.unwrap_or(a)));
    }
    // No key: its address is the yes (D121).
    let (p, said) = settings_here(ai(b, ""), &here, &*MemoryStore::new(), false, NOW);
    assert!(p.developer.cloud.custom_cleanup.consent_ok());
    assert_eq!(said, " Enter again: AI server key, if it needs one.");
}

#[test]
fn a_restored_murmur_server_never_gets_another_ones_token() {
    let at = |host: &str, port: u16| {
        let mut p = Prefs::default();
        (p.developer.server.host, p.developer.server.port) = (host.into(), port);
        p
    };
    let t: Value = serde_json::from_str(include_str!(
        "../../../../crates/murmur-router/fixtures/rules/key_addresses.json"
    ))
    .unwrap();
    let mut seen = 0;
    for row in t["murmur_server"].as_array().unwrap() {
        // As the app saves an address.
        let server = |host: &Value, port: &Value| {
            let host = host.as_str().unwrap().trim().trim_end_matches('/');
            let (scheme, bare) = host.rsplit_once("://").unwrap_or(("", host));
            let bare = murmur_router::net::validate_host(bare).ok()?;
            let host = match scheme {
                "" => bare,
                s => format!("{s}://{bare}"),
            };
            Some(at(&host, port.as_u64().unwrap() as u16))
        };
        let mut here = server(&row[0], &row[1]).unwrap();
        here.developer.token_dpapi = protect("0123456789abcdef").unwrap();
        let Some(mut file) = server(&row[2], &row[3]) else {
            continue;
        };
        // A token in a file someone wrote by hand is never used.
        file.developer.token_dpapi = protect("from-the-file-0123").unwrap();
        let (p, said) = settings_here(file, &here, &*MemoryStore::new(), false, NOW);
        let token = unprotect(&p.developer.token_dpapi).unwrap_or_default();
        let goes = row[4].as_bool().unwrap();
        assert_eq!(token, if goes { "0123456789abcdef" } else { "" }, "{row}");
        assert_eq!(said.contains("Murmur server token"), !goes, "{row}");
        seen += 1;
    }
    assert!(seen > 5);
}

#[test]
fn openrouter_is_asked_for_again_and_its_key_named() {
    let mut file = Prefs::default();
    let dev = &mut file.developer;
    let or = &mut dev.cloud.openrouter;
    (or.stt.consent_host, or.stt.consent_at_ms) = ("openrouter.ai".into(), 5);
    (or.cleanup.consent_host, or.cleanup.consent_at_ms) = ("openrouter.ai".into(), 5);
    dev.functions
        .0
        .insert(murmur_core::engines::Function::Cleanup, Engine::OpenRouter);
    let creds = MemoryStore::new();
    let here = Prefs::default();
    let (p, said) = settings_here(file.clone(), &here, &*creds, false, NOW);
    let or = &p.developer.cloud.openrouter;
    assert!(!or.stt.consent_ok() && !or.cleanup.consent_ok());
    assert_eq!(p.developer.functions, file.developer.functions);
    let ok = " Pick OpenRouter again in Settings › Functions: it needs your OK.";
    assert_eq!(said, format!(" Enter again: OpenRouter key.{ok}"));
    credentials::store_openrouter_key(&*creds, "sk-or-1").unwrap();
    assert_eq!(settings_here(file, &here, &*creds, false, NOW).1, ok);
}

#[test]
fn a_plugin_whose_program_is_not_here_arrives_off() {
    let plugin = |name: &str, path: &str, template: &str| {
        json!({"id": format!("va_{name}"), "name": name, "enabled": true, "template": template,
               "trigger": {"kind": "hold", "chord": ""}, "entry": ["s1"],
               "steps": [{"id": "s1", "kind": "script", "path": path}]})
    };
    let here = std::env::current_exe().unwrap().display().to_string();
    let mut file = Prefs {
        voice_actions: serde_json::from_value(json!({"v": 1, "items": [
            plugin("Here", &here, ""),
            plugin("Gone", "/no/such/program", ""),
            plugin("Share", r"\\server.example.com\x\run.exe", ""),
            plugin("Todo", &here, "ticktick"),
        ]}))
        .unwrap(),
        ..Default::default()
    };
    file.local_api.on = true;
    let (p, said) = settings_here(file, &Prefs::default(), &*MemoryStore::new(), false, NOW);
    let on: Vec<bool> = p.voice_actions.items.iter().map(|a| a.enabled).collect();
    assert_eq!(on, [true, false, false, true]);
    assert_eq!(
        said,
        " Enter again: Todo token. Make new Local API keys. \
         Switched off, their program isn't on this PC: Gone, Share."
    );
}

#[test]
fn a_plugin_that_waited_for_a_meeting_does_not_send_after_a_restore() {
    let p = Profile::full("one");
    let mut m = meeting("m1", "one");
    (m.plugins[0].ran, m.plugins[0].at_ms) = (false, 0);
    assert!(m.plugins[0].due());
    p.meetings().save(&m).unwrap();
    let b = p.collect();
    let (p, _) = p.restore(&b);
    assert!(!p.meetings().get("m1").unwrap().plugins[0].due());
}

/// [`PC_ONLY`] and [`settings_here`] agree: none is in a file, and one in a
/// file someone wrote by hand is not taken.
#[test]
fn what_belongs_to_a_pc_stays_there() {
    let filled = |tag: &str| {
        let mut v = serde_json::to_value(Prefs::default()).unwrap();
        for path in PC_ONLY {
            *v.pointer_mut(path).unwrap() = match *path {
                "/asr_threads" => (tag.len()).into(),
                "/whats_new_2" => (tag == "here").into(),
                _ => tag.into(),
            };
        }
        v
    };
    let here = Prefs::deserialize(filled("here")).unwrap();
    let p = Profile::empty();
    p.edit(|s| *s = Prefs::deserialize(filled("file's")).unwrap());
    let file = p.collect().data.settings.unwrap();
    let by_hand = Prefs::deserialize(filled("file's")).unwrap();
    let (taken, _) = settings_here(by_hand, &here, &*MemoryStore::new(), false, NOW);
    let taken = serde_json::to_value(taken).unwrap();
    for path in PC_ONLY {
        assert_eq!(file.pointer(path), None, "{path}");
        assert_eq!(taken.pointer(path), filled("here").pointer(path), "{path}");
    }
}

// ------------------------------------------------- nothing is left out unsaid

const SAY_IT: &str = "say in backup::STORES whether it is in a backup, \
     read and restore it if it is, then correct this list";

fn listed(name: &str) -> bool {
    STORES.iter().any(|s| match s.name.split_once('*') {
        Some((a, b)) => name.starts_with(a) && name.ends_with(b),
        None => name == s.name,
    })
}

/// Every file of a full profile is listed, and every section is restored.
#[test]
fn every_store_of_a_profile_is_listed() {
    let p = Profile::full("one");
    std::fs::remove_file(p.dir.join("lamp.sh")).unwrap();
    for f in files(&p.dir) {
        assert!(listed(&f), "{f}: {SAY_IT}");
    }
    let sections: Vec<_> = STORES.iter().filter_map(|s| s.choice.ok()).collect();
    let v = serde_json::to_value(p.collect()).unwrap();
    let in_file: Vec<_> = v["data"].as_object().unwrap().keys().collect();
    assert_eq!(in_file.len(), sections.len());
    assert!(in_file.iter().all(|s| sections.contains(&s.as_str())));
    assert!(STORES.iter().all(|s| s.choice.err() != Some("")));
}

/// Where the app builds a path in its data folder: a new place is a new store,
/// or a second one for a store that is listed.
#[test]
fn a_new_store_needs_a_choice() {
    let mut places = Vec::new();
    let mut folders = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
    let root = folders[0].clone();
    while let Some(d) = folders.pop() {
        for f in std::fs::read_dir(d).unwrap() {
            let f = f.unwrap().path();
            let name = f.strip_prefix(&root).unwrap().display().to_string();
            let name = name.replace('\\', "/");
            if f.is_dir() {
                folders.push(f);
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                let text = std::fs::read_to_string(&f).unwrap();
                let code = text.split("\nmod tests {").next().unwrap();
                let n = [
                    "join(APP_DIR)",
                    "prefs::APP_DIR)",
                    "app_dir(",
                    "with_file_name(",
                ]
                .map(|p| code.matches(p).count())
                .iter()
                .sum::<usize>();
                if n > 0 {
                    places.push((name, n));
                }
            }
        }
    }
    places.sort();
    let known = [
        ("action_templates.rs", 1),
        ("app.rs", 2),
        ("app/backup_page.rs", 2),
        ("app/updates_page.rs", 2),
        ("cloud.rs", 2),
        ("core_adapter.rs", 1),
        ("debug_log.rs", 1),
        ("history.rs", 1),
        ("insights.rs", 1),
        ("local_api/mod.rs", 2),
        ("meetings/store.rs", 1),
        ("model_download.rs", 1),
        ("notes.rs", 3),
        ("org_setup.rs", 1),
        ("prefs.rs", 1),
        ("recent_apps.rs", 1),
        ("server_library.rs", 1),
        ("server_plugins.rs", 1),
        ("sounds.rs", 1),
        ("speaker_model.rs", 1),
        ("suggestions.rs", 1),
        ("team_dictionary.rs", 1),
    ];
    let places: Vec<_> = places.iter().map(|(f, n)| (f.as_str(), *n)).collect();
    assert_eq!(places, known, "{SAY_IT}");
}

/// The tables of the History database: a backup has both but the recordings.
#[test]
fn every_table_of_the_history_is_known() {
    let p = Profile::full("one");
    let db = rusqlite::Connection::open(p.dir.join("history.sqlite")).unwrap();
    let mut q = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap();
    let tables: Vec<String> = q
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let known = [
        "history",
        "history_audio",
        "history_versions",
        "sqlite_sequence",
    ];
    assert_eq!(tables, known, "{SAY_IT}");
}

/// No setting that looks like a key or like a path of this PC goes into a file
/// without a choice.
#[test]
fn no_setting_in_the_file_looks_like_a_key_or_a_path() {
    fn walk(v: &Value, at: &str, found: &mut Vec<String>) {
        for (k, v) in v.as_object().into_iter().flatten() {
            let secret = ["token", "secret", "password", "key", "credential", "dpapi"];
            let path = ["_path", "_dir", "_file", "device"];
            if secret.iter().any(|w| k.contains(w)) || path.iter().any(|w| k.ends_with(w)) {
                found.push(format!("{at}/{k}"));
            }
            walk(v, &format!("{at}/{k}"), found);
        }
    }
    let mut found = Vec::new();
    let settings = Profile::full("one").collect().data.settings.unwrap();
    walk(&settings, "", &mut found);
    let fine = [
        "/app_buckets/passwords.example.com",
        "/developer/cloud/openrouter/stt/stt_path",
        "/keyboard_language",
    ];
    assert_eq!(
        found, fine,
        "a setting that must not be in a backup goes in PC_ONLY"
    );
}

// ------------------------------------------------------------------- size

/// 10,000 dictations and 50 meetings of an hour, in time and bytes: run with
/// `--release -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn a_large_profile() {
    let p = Profile::full("one");
    let words = "the quick brown fox jumps over the lazy dog and runs away ";
    let rows: Vec<history::Saved> = (0..10_000i64)
        .map(|n| {
            let text = words.repeat(1 + (n % 9) as usize);
            let entry = Entry {
                id: n + 1,
                ts: NOW as i64 - n * 60_000,
                app: "editor.exe".into(),
                raw: text.clone(),
                formatted: Some(text.clone()),
                pasted: Some(text),
                words: 40,
                ..Default::default()
            };
            history::Saved {
                entry,
                versions: Vec::new(),
            }
        })
        .collect();
    p.edit(|s| s.retention = Retention::Keep);
    let big = Backup {
        data: Data {
            history: Some(rows),
            ..Default::default()
        },
        ..Default::default()
    };
    big.prepare(&p);
    let (dir, creds) = p.quit();
    apply(&dir).unwrap();
    let p = Profile::open(dir, creds);
    for n in 0..50 {
        let mut m = meeting(&format!("m{}", 100 + n), "large");
        let turn = m.turns[0].clone();
        m.turns = (0..600)
            .map(|i| {
                let mut t = turn.clone();
                (t.start_ms, t.end_ms) = (i * 6_000, i * 6_000 + 5_000);
                t.text = words.repeat(2);
                t
            })
            .collect();
        p.meetings().save(&m).unwrap();
    }
    let file = p.dir.join("b.json");
    let t = Instant::now();
    p.collect_and_write(&file);
    let backup = t.elapsed();
    let bytes = std::fs::metadata(&file).unwrap().len();
    let t = Instant::now();
    let b = Backup::read(&file).unwrap();
    let read = t.elapsed();
    let t = Instant::now();
    b.prepare(&p);
    let stage = t.elapsed();
    let before = p.all();
    let (dir, creds) = p.quit();
    let t = Instant::now();
    apply(&dir).unwrap();
    let swap = t.elapsed();
    println!(
        "{} MB; back up {backup:?}; read {read:?}, prepare {stage:?}, swap {swap:?}",
        bytes as f64 / 1e6
    );
    let p = Profile::open(dir, creds);
    assert_eq!(p.all(), before);
    assert_eq!(before.history.len(), 10_000);
}

impl Profile {
    fn collect_and_write(&self, file: &Path) {
        let (b, _) = Backup::collect(&self.live(), NOW).unwrap();
        b.write(file).unwrap();
    }
}
