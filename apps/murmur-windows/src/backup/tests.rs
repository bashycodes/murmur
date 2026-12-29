use super::*;
use crate::credentials::MemoryStore;
use crate::history::{Details, Entry, Retried};
use crate::meetings::record::Source;
use crate::meetings::store::{MeetingSummary, Question, Status, SummaryStatus};
use crate::secrets::{protect, unprotect};
use murmur_core::insights::LocalDate;
use serde_json::json;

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
        // Windows deletes no open file.
        self.history = None;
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
            history: self.history.is_some(),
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
        let mut more = s.voice_actions.items[0].clone();
        more.id = "va_later".into();
        s.voice_actions.items.push(more);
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
    nothing_left(&p);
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
    before.prefs.voice_actions.items[0].enabled = false;
    assert_eq!(to.all(), before);
    let off = "Plugins switched off: Lamp. Turn on the ones you trust.";
    let want = format!("Restored. Enter again: Murmur key. {off}");
    assert_eq!(said, want);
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

/// D246: a failed dictation is back with its reason, on this PC with its
/// recording too, and the reason holds nothing of an older row's message.
#[test]
fn a_failed_dictation_comes_back_with_its_reason() {
    let p = Profile::empty();
    let failed = Entry {
        ts: NOW as i64 - 900,
        duration_ms: 1_500,
        details: Details {
            error: Some("Speech model not found: C:\\models\\sam\\x.bin.".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let id = {
        let h = p.history();
        let id = h.record(&failed, Retention::Keep, NOW as i64).unwrap();
        h.record_audio(id.unwrap(), &[4, 5], None, 20).unwrap();
        id.unwrap()
    };
    let b = p.collect();
    assert!(!serde_json::to_string(&b).unwrap().contains("sam"));
    let elsewhere = Profile::empty().restore(&b).0;
    let here = p.restore(&b).0;
    for (p, audio) in [(here, true), (elsewhere, false)] {
        let h = p.history();
        let e = h.get(id).unwrap().unwrap();
        assert_eq!(
            e.details.error.as_deref(),
            Some("The speech model is missing on this PC.")
        );
        assert_eq!((e.best_text(), e.duration_ms), ("", 1_500));
        assert_eq!(h.has_audio(id).unwrap(), audio);
    }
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
                for (id, r) in p.notes.lock().unwrap().flush_all() {
                    r.unwrap_or_else(|e| panic!("{id}: {e}"));
                }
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

/// A folder in its place: reading it fails, as for a file another program
/// holds.
fn hold(file: &Path) {
    std::fs::remove_file(file).unwrap();
    std::fs::create_dir(file).unwrap();
}

#[test]
fn a_backup_leaves_out_only_what_is_damaged_and_says_how_many() {
    let p = Profile::full("one");
    std::fs::write(p.dir.join("meetings/m2.json"), "{").unwrap();
    let (b, unread) = Backup::collect(&p.live(), NOW).unwrap();
    assert_eq!((b.data.meetings.unwrap().len(), unread), (1, 1));
    assert_eq!(saved_text(0), "Saved. Keep it private.");
    let one = "Saved. Keep it private. 1 meeting isn't in it: its file is damaged.";
    assert_eq!(saved_text(1), one);
    assert!(saved_text(2).ends_with(" 2 meetings aren't in it: their files are damaged."));
}

#[test]
fn a_file_that_cannot_be_read_now_fails_the_backup() {
    let why = |file: &str| {
        let p = Profile::full("one");
        hold(&p.dir.join(file));
        std::thread::scope(|s| {
            let backup = s.spawn(|| Backup::collect(&p.live(), NOW).err().unwrap());
            std::thread::sleep(Duration::from_millis(500));
            // It tries again for seconds, and no window waits for it.
            assert!(!backup.is_finished());
            assert!(p.notes.try_lock().is_ok() && p.history.as_ref().unwrap().try_lock().is_ok());
            backup.join().unwrap()
        })
    };
    std::thread::scope(|s| {
        let meeting = s.spawn(|| why("meetings/m1.json"));
        // The pins and dates of all notes.
        let index = s.spawn(|| why("notes/index.json"));
        let meeting = meeting.join().unwrap();
        assert!(
            meeting.starts_with("a meeting can't be read: "),
            "{meeting}"
        );
        let index = index.join().unwrap();
        assert!(index.starts_with("a note can't be read: "), "{index}");
    });
}

/// `file` can't be used for a moment, as when a virus scanner holds it.
#[cfg(unix)]
fn held_for_a_moment(file: &Path) -> std::thread::JoinHandle<()> {
    use std::os::unix::fs::PermissionsExt;
    let to = |path: &Path, m| std::fs::set_permissions(path, PermissionsExt::from_mode(m));
    to(file, 0).unwrap();
    let file = file.to_path_buf();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        to(&file, 0o700).unwrap();
    })
}

#[cfg(unix)]
fn is_root() -> bool {
    // Nothing is forbidden to it.
    unsafe { libc::geteuid() == 0 }
}

/// Taken for empty, a store would be backed up empty and saved over.
#[test]
#[cfg(unix)]
fn a_store_held_for_a_moment_at_a_start_isnt_empty() {
    let p = Profile::full("one");
    let before = p.all();
    let (dir, creds) = p.quit();
    let held = ["prefs.json", "insights.json", "suggestions.json"];
    let held = held.map(|f| held_for_a_moment(&dir.join(f)));
    assert_eq!(Profile::open(dir, creds).all(), before);
    for h in held {
        h.join().unwrap();
    }
}

#[test]
fn the_question_says_how_many_dictations_are_past_the_time_limit() {
    let from = Profile::full("one");
    let now = NOW as i64;
    for days in [40, 31, 29] {
        let old = Entry {
            ts: now - days * 24 * 3_600_000,
            raw: "a while ago".into(),
            ..Default::default()
        };
        from.history().record(&old, Retention::Keep, now).unwrap();
    }
    let mut b = from.collect();
    assert_eq!(b.data.history.as_ref().unwrap().len(), 4, "30 days, as set");
    assert_eq!(b.too_old(Retention::Keep, NOW), None);
    // Two days later one more is too old.
    let later = NOW + 2 * 24 * 3_600_000;
    let line = "1 of the dictations won't come back: past History's time limit.";
    assert_eq!(b.too_old(Retention::Keep, later).as_deref(), Some(line));
    // Without settings in the file, the limit here.
    b.data.settings = None;
    assert_eq!(b.too_old(Retention::Keep, later), None);
    let day = b.too_old(Retention::Day, NOW).unwrap();
    assert!(day.starts_with("1 of"), "{day}");
    let to = Profile::empty();
    to.edit(|p| p.retention = Retention::Day);
    assert_eq!(to.restore(&b).0.all().history.len(), 3, "as said");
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
    let long: Vec<Value> = (0..101)
        .map(|n| json!({"id": format!("s{n}"), "kind": "popup"}))
        .collect();
    let long: Value = long.into();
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
        // No id would be left for the next dictation.
        (with("/data/history/0/id", i64::MAX.into()), DAMAGED),
        (with("/data/history/0/id", 0.into()), DAMAGED),
        (with("/data/history/0/id", (-1).into()), DAMAGED),
        (with("/data/history/0/ts", i64::MIN.into()), DAMAGED),
        (
            with("/data/history/0/versions/0/n", i64::MAX.into()),
            DAMAGED,
        ),
        (
            with("/data/history/0/versions/0/ts", i64::MAX.into()),
            DAMAGED,
        ),
        (
            with("/data/settings/voice_actions/items/0/steps", long),
            DAMAGED,
        ),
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

/// A full profile with a restore of another waiting, the app closed: its
/// folder, its keys and what was in it.
fn waiting(to: Profile, b: &Backup) -> (PathBuf, std::sync::Arc<MemoryStore>, Content) {
    let before = to.all();
    b.prepare(&to);
    let (dir, creds) = to.quit();
    (dir, creds, before)
}

/// A move or a deletion that a crash comes in.
const CRASH: &str = "crash";

/// What [`apply_with`] answers; `None` = it crashed.
type Ended = Option<Result<Option<Outcome>, String>>;

/// [`apply_with`] in a copy of `dir`; `f` answers for each step, by its number
/// (`Err(CRASH)` = the process dies at it). The copy, how it ended and the
/// steps it took.
fn run(dir: &Path, f: impl Fn(usize) -> Result<(), &'static str>) -> (PathBuf, Ended, Vec<String>) {
    let dir = copy(dir, new_dir());
    let steps = std::cell::RefCell::new(Vec::new());
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        apply_with(&dir, &|from, to| {
            // Its folders and name, with the same separator on every system.
            let name = |p: &Path| {
                let p = p.strip_prefix(&dir).unwrap().components();
                let p: Vec<_> = p.map(|c| c.as_os_str().to_str().unwrap()).collect();
                p.join("/")
            };
            let what = to.map_or("-".into(), name);
            steps.borrow_mut().push(format!("{} > {what}", name(from)));
            let now = f(steps.borrow().len() - 1);
            if now == Err(CRASH) {
                // A deletion has begun.
                if let (None, Ok(mut files)) = (to, std::fs::read_dir(from)) {
                    let _ = files.next().map(|f| remove_all(&f.unwrap().path()));
                }
                panic!("crash");
            }
            now.map_err(io::Error::other)?;
            step(from, to)
        })
    }));
    (dir, r.ok(), steps.into_inner())
}

/// The number of the step after which all the new stores are in their place.
fn swapped(steps: &[String]) -> usize {
    let done = |s: &String| s == "restore > restore.done";
    steps.iter().position(done).unwrap()
}

/// Nothing of a restore is left once the page has said what became of it.
fn nothing_left(p: &Profile) {
    shown(&p.dir);
    let left = files(&p.dir);
    assert!(!left.iter().any(|f| f.contains("restore")), "{left:?}");
}

#[test]
fn a_crash_at_any_step_is_finished_at_the_next_start() {
    let b = Profile::full("one").collect();
    for (to, at_least) in [(Profile::full("two"), 14), (Profile::empty(), 7)] {
        let (dir, creds, _) = waiting(to, &b);
        let (whole, done, steps) = run(&dir, |_| Ok(()));
        let done = done.unwrap().unwrap().unwrap();
        assert!(done.text.contains("Plugins switched off: Lamp."));
        assert!(swapped(&steps) >= at_least, "{steps:?}");
        assert!(
            steps.len() > swapped(&steps) + 2,
            "and cleaned up: {steps:?}"
        );
        let whole = Profile::open(whole, creds.clone()).all();
        for (at, what) in steps.iter().enumerate() {
            let crash = |n| if n == at { Err(CRASH) } else { Ok(()) };
            let (dir, crashed, _) = run(&dir, crash);
            assert!(crashed.is_none());
            // Which keys to enter and which plugins are off is still said.
            assert_eq!(apply(&dir).unwrap(), Some(done.clone()), "{what}");
            let p = Profile::open(dir, creds.clone());
            assert_eq!(p.all(), whole, "{what}");
            nothing_left(&p);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn it_is_said_until_the_page_has_shown_it() {
    let b = Profile::full("one").collect();
    for ok in [true, false] {
        let (dir, creds, _) = waiting(Profile::full("two"), &b);
        // The last move of the swap works or not.
        let done = apply_with(&dir, &|from, to| match to {
            Some(to) if !ok && to.ends_with(DONE) => Err(io::Error::other("in use")),
            _ => step(from, to),
        });
        let done = done.unwrap().unwrap();
        assert_eq!(done.ok, ok);
        // Murmur was closed before its window came up.
        let p = Profile::open(dir, creds);
        p.note("note-1", "written since");
        let (dir, creds) = p.quit();
        assert_eq!(apply(&dir).unwrap(), Some(done));
        shown(&dir);
        assert_eq!(apply(&dir).unwrap(), None);
        let p = Profile::open(dir, creds);
        let note = p.notes.lock().unwrap().load("note-1").unwrap();
        assert_eq!(note, "written since");
        nothing_left(&p);
    }
}

#[test]
fn a_step_that_fails_puts_everything_back_or_only_leaves_old_files() {
    let b = Profile::full("one").collect();
    let (dir, creds, before) = waiting(Profile::full("two"), &b);
    let (whole, _, steps) = run(&dir, |_| Ok(()));
    let whole = Profile::open(whole, creds.clone()).all();
    for (at, what) in steps.iter().enumerate() {
        let (dir, r, _) = run(&dir, |n| if n == at { Err("in use") } else { Ok(()) });
        let r = r.unwrap();
        if at <= swapped(&steps) {
            let o = r.unwrap().unwrap();
            assert!(!o.ok);
            assert!(o.text.starts_with("Nothing was restored: "), "{}", o.text);
            assert!(o.text.ends_with("in use"), "{}", o.text);
            assert_eq!(apply(&dir).unwrap(), Some(o), "said, not tried again");
        } else if at == swapped(&steps) + 1 {
            // It can't be told that the new stores were opened.
            assert!(r.unwrap_err().contains("in use"));
            assert!(apply(&dir).unwrap().unwrap().ok);
        } else {
            assert!(r.unwrap().unwrap().ok, "{what}");
            assert!(apply(&dir).unwrap().unwrap().ok);
        }
        let p = Profile::open(dir, creds.clone());
        let want = if at <= swapped(&steps) {
            &before
        } else {
            &whole
        };
        assert_eq!(&p.all(), want, "{what}");
        assert!(p.meetings().has_audio("m1"), "{what}");
        assert!(p.history().has_audio(1).unwrap(), "{what}");
        nothing_left(&p);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The last move fails, so all of it goes back, and the app dies on the way.
#[test]
fn a_crash_while_the_old_data_is_put_back_leaves_one_or_the_other() {
    let b = Profile::full("one").collect();
    let (dir, creds, before) = waiting(Profile::full("two"), &b);
    let (whole, _, steps) = run(&dir, |_| Ok(()));
    let whole = Profile::open(whole, creds.clone()).all();
    let last = swapped(&steps);
    let (undone, o, all) = run(&dir, |n| if n == last { Err("in use") } else { Ok(()) });
    assert!(!o.unwrap().unwrap().unwrap().ok);
    std::fs::remove_dir_all(undone).unwrap();
    let mut ends = [0, 0];
    for (at, what) in all.iter().enumerate().skip(last + 1) {
        let (dir, crashed, _) = run(&dir, |n| match n {
            _ if n == last => Err("in use"),
            _ if n == at => Err(CRASH),
            _ => Ok(()),
        });
        assert!(crashed.is_none());
        let forward = apply(&dir).unwrap().unwrap().ok;
        let p = Profile::open(dir, creds.clone());
        let want = if forward { &whole } else { &before };
        assert_eq!(&p.all(), want, "{what}");
        nothing_left(&p);
        ends[usize::from(forward)] += 1;
    }
    assert!(ends[0] > 0 && ends[1] > 10, "{ends:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The old data goes only once the restored stores were opened.
#[test]
fn restored_stores_that_do_not_open_go_and_the_old_data_comes_back() {
    let b = Profile::full("one").collect();
    let (dir, creds, before) = waiting(Profile::full("two"), &b);
    for file in [
        "prefs.json",
        "insights.json",
        "suggestions.json",
        "history.sqlite",
        "meetings/m1.json",
    ] {
        let dir = copy(&dir, new_dir());
        let new = dir.join(READY).join(NEW).join(file);
        std::fs::write(&new, "no store, and too long to be cut off".repeat(9)).unwrap();
        let o = apply(&dir).unwrap().unwrap();
        let name = file.split('/').next().unwrap();
        let why = format!("Nothing was restored: {name}: ");
        assert!(!o.ok && o.text.starts_with(&why), "{o:?}");
        assert_eq!(apply(&dir).unwrap(), Some(o), "said, not tried again");
        let p = Profile::open(dir, creds.clone());
        assert_eq!(p.all(), before, "{file}");
        assert!(p.meetings().has_audio("m1"));
        assert!(p.history().has_audio(1).unwrap());
        nothing_left(&p);
    }
    // And with a crash at any step of it.
    let new = dir.join(READY).join(NEW).join("meetings/m1.json");
    std::fs::write(new, "x").unwrap();
    let (undone, _, steps) = run(&dir, |_| Ok(()));
    std::fs::remove_dir_all(undone).unwrap();
    for (at, what) in steps.iter().enumerate() {
        let (dir, crashed, _) = run(&dir, |n| if n == at { Err(CRASH) } else { Ok(()) });
        assert!(crashed.is_none());
        apply(&dir).unwrap();
        let p = Profile::open(dir, creds.clone());
        assert_eq!(p.all(), before, "{what}");
        nothing_left(&p);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Neither forward nor back: the app must not start, and the next start,
/// with the file free again, finishes.
#[test]
fn what_cannot_be_put_back_stops_the_start() {
    let b = Profile::full("one").collect();
    let (dir, creds, _) = waiting(Profile::full("two"), &b);
    let (free, _, steps) = run(&dir, |_| Ok(()));
    std::fs::remove_dir_all(free).unwrap();
    // The second store of the swap, and everything after it.
    let at = swapped(&steps) - 3;
    let (stuck, r, _) = run(&dir, |n| if n >= at { Err("in use") } else { Ok(()) });
    assert!(r.unwrap().unwrap_err().contains("in use"));
    assert!(apply(&stuck).unwrap().unwrap().ok);
    let p = Profile::open(stuck, creds);
    assert_eq!(p.all().notes, b.data.notes.unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Without its plan a restore still knows what is in it: it is finished, also
/// when some of it is in place already.
#[test]
fn a_damaged_plan_does_not_keep_murmur_from_starting() {
    let b = Profile::full("one").collect();
    let (dir, creds, before) = waiting(Profile::full("two"), &b);
    let (whole, _, steps) = run(&dir, |_| Ok(()));
    let whole = Profile::open(whole, creds.clone()).all();
    for at in 0..=swapped(&steps) + 1 {
        for gone in [false, true] {
            let (dir, _, _) = run(&dir, |n| if n == at { Err(CRASH) } else { Ok(()) });
            let plan = [READY, DONE].map(|d| dir.join(d).join(PLAN));
            let plan = plan.iter().find(|p| p.exists()).unwrap();
            match gone {
                true => std::fs::remove_file(plan).unwrap(),
                false => std::fs::write(plan, "{").unwrap(),
            }
            let o = apply(&dir).unwrap();
            let p = Profile::open(dir, creds.clone());
            // Nothing had moved, and nothing says that a restore waits.
            let old = gone && !steps[..at].iter().any(|s| s.contains("old/"));
            let want = if old { &before } else { &whole };
            assert_eq!(&p.all(), want, "{at} {gone}");
            if !gone {
                let text = o.unwrap().text;
                assert!(text.contains("which keys to enter again"), "{text}");
            }
            nothing_left(&p);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The place the backup goes to can't be written for a moment.
#[test]
#[cfg(unix)]
fn a_backups_last_step_waits_too() {
    let p = Profile::full("one");
    let file = p.dir.join("b.json");
    // No file replaces a folder.
    std::fs::create_dir(&file).unwrap();
    let free = {
        let file = file.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::remove_dir(file).unwrap();
        })
    };
    p.collect().write(&file).unwrap();
    free.join().unwrap();
    assert!(Backup::read(&file).is_ok());
}

/// The two steps next to the swap wait for a virus scanner too.
#[test]
#[cfg(unix)]
fn a_file_held_for_a_moment_is_no_failure() {
    if is_root() {
        return;
    }
    let b = Profile::full("one").collect();
    let p = Profile::full("two");
    b.stage(&p.live(), NOW).unwrap();
    // A folder that can't be written lets nothing be renamed in it.
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p.dir, PermissionsExt::from_mode(0o500)).unwrap();
    let dir = p.dir.clone();
    let free = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        std::fs::set_permissions(&dir, PermissionsExt::from_mode(0o700)).unwrap();
    });
    commit(&p.dir).unwrap();
    free.join().unwrap();
    let (dir, creds) = p.quit();
    let free = held_for_a_moment(&dir.join(READY).join(PLAN));
    let o = apply(&dir).unwrap().unwrap();
    free.join().unwrap();
    // The plan's own words, not those for a damaged one.
    assert!(o.text.contains("Plugins switched off: Lamp."), "{o:?}");
    drop(Profile::open(dir, creds));
}

/// What a backup doesn't hold is moved out of the old data before that goes;
/// when it can't be, the old data stays for the next start.
#[test]
#[cfg(unix)]
fn recordings_that_cannot_be_moved_now_are_not_deleted() {
    if is_root() {
        return;
    }
    let b = Profile::full("one").collect();
    let (dir, creds, _) = waiting(Profile::full("two"), &b);
    let old = dir.join(DONE).join(OLD).join("meetings");
    // Until the restore is over, however long this machine takes for it.
    use std::os::unix::fs::PermissionsExt;
    let set = |m| std::fs::set_permissions(&old, PermissionsExt::from_mode(m)).unwrap();
    let r = apply_with(&dir, &|from, to| {
        if to.is_none() && from.ends_with(OLD) && old.exists() {
            // Or the lock would save them from a wrong deletion.
            set(0o700);
        }
        step(from, to)?;
        if to.is_some_and(|t| t.ends_with(DONE)) {
            set(0);
        }
        Ok(())
    });
    assert!(old.exists());
    set(0o700);
    assert!(r.unwrap().unwrap().ok);
    assert!(apply(&dir).unwrap().unwrap().ok);
    let p = Profile::open(dir, creds);
    assert!(p.meetings().has_audio("m1"));
    nothing_left(&p);
}

/// Another program has the History database open, so on Windows it can't be
/// moved. What is written into it while the restore fails stays.
#[test]
fn a_dictation_written_while_a_restore_fails_is_still_there() {
    let b = Profile::full("one").collect();
    let (dir, creds, before) = waiting(Profile::full("two"), &b);
    let other = History::open(&dir.join("history.sqlite")).unwrap();
    let late = Entry {
        ts: NOW as i64,
        raw: "late".into(),
        ..Default::default()
    };
    let writes = std::cell::Cell::new(0);
    let o = apply_with(&dir, &|from, to| {
        if from != dir.join("history.sqlite-wal") {
            return step(from, to);
        }
        writes.set(writes.get() + 1);
        let id = other.record(&late, Retention::Keep, NOW as i64);
        assert!(id.unwrap().is_some());
        match cfg!(windows) {
            true => step(from, to),
            false => Err(io::Error::other("in use")),
        }
    });
    let o = o.unwrap().unwrap();
    let why = "Nothing was restored: history.sqlite-wal: ";
    assert!(!o.ok && o.text.starts_with(why), "{o:?}");
    assert_eq!(writes.get(), 1);
    drop(other);
    let p = Profile::open(dir, creds);
    let rows = p.all().history;
    assert_eq!(rows[..3], before.history[..]);
    assert_eq!((rows.len(), rows[3].entry.raw.as_str()), (4, "late"));
    nothing_left(&p);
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
        if is_root() {
            return;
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
    let p = Profile::open(dir, creds);
    assert_eq!(p.all(), before);
    nothing_left(&p);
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
    nothing_left(&p);
}

/// A History that can't be opened here is what a restore is for.
#[test]
fn a_damaged_history_is_replaced() {
    let b = Profile::full("one").collect();
    let mut p = Profile::empty();
    p.history = None;
    std::fs::write(p.dir.join("history.sqlite"), "no database".repeat(99)).unwrap();
    let why = Backup::collect(&p.live(), NOW).err().unwrap();
    assert_eq!(why, "History can't be opened");
    b.prepare(&p);
    let (dir, creds) = (std::mem::take(&mut p.dir), p.creds.clone());
    assert!(apply(&dir).unwrap().unwrap().ok);
    let now = Profile::open(dir, creds).all();
    assert_eq!(now.history, b.data.history.unwrap());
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
        let (p, said) = settings_here(ai(url, &host), &here, &*creds, false, NOW, None);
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
    let (p, said) = settings_here(ai(b, ""), &here, &*MemoryStore::new(), false, NOW, None);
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
        here.developer.server.tls_pin_sha256 = "a".repeat(64);
        let Some(mut file) = server(&row[2], &row[3]) else {
            continue;
        };
        // A token in a file someone wrote by hand is never used.
        file.developer.token_dpapi = protect("from-the-file-0123").unwrap();
        file.developer.server.tls_pin_sha256 = "b".repeat(64);
        let (p, said) = settings_here(file, &here, &*MemoryStore::new(), false, NOW, None);
        let token = unprotect(&p.developer.token_dpapi).unwrap_or_default();
        let goes = row[4].as_bool().unwrap();
        assert_eq!(token, if goes { "0123456789abcdef" } else { "" }, "{row}");
        // Nor does it reach a server the file names the certificate of.
        let pin = &p.developer.server.tls_pin_sha256;
        assert_eq!(*pin, if goes { "a" } else { "b" }.repeat(64), "{row}");
        assert_eq!(said.contains("Murmur key"), !goes, "{row}");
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
    let (p, said) = settings_here(file.clone(), &here, &*creds, false, NOW, None);
    let or = &p.developer.cloud.openrouter;
    assert!(!or.stt.consent_ok() && !or.cleanup.consent_ok());
    assert_eq!(p.developer.functions, file.developer.functions);
    let ok = " Pick OpenRouter again in Settings › Functions: it needs your OK.";
    assert_eq!(said, format!(" Enter again: OpenRouter key.{ok}"));
    credentials::store_openrouter_key(&*creds, "sk-or-1").unwrap();
    assert_eq!(settings_here(file, &here, &*creds, false, NOW, None).1, ok);
}

/// The rules of an import (D155, D217, D224), against the plugins here.
#[test]
fn a_plugin_of_a_file_arrives_off_unless_an_import_would_keep_it_on() {
    let here = std::env::current_exe().unwrap().display().to_string();
    let plugin = |id: &str, trigger: &str, step: Value| {
        let mut step = step;
        step["id"] = "s1".into();
        json!({"id": id, "name": id, "enabled": true, "trigger": {"kind": trigger},
               "entry": ["s1"], "steps": [step]})
    };
    let runs = |path: &str| json!({"kind": "script", "path": path});
    let posts = |url: &str| json!({"kind": "webhook", "url": url, "body": ""});
    let prefs = |items: Value| Prefs {
        voice_actions: serde_json::from_value(json!({"v": 1, "items": items})).unwrap(),
        ..Default::default()
    };
    let hook = "https://hooks.example.com/a";
    let mut mine = prefs(json!([
        plugin("Same", "hold", runs(&here)),
        plugin("Changed", "hold", runs(&here)),
        plugin("Off here", "hold", runs(&here)),
        plugin("Same hook", "hold", posts(hook)),
        plugin("Moved hook", "hold", posts(hook)),
        plugin("After", "meeting_end", posts(hook)),
    ]));
    mine.voice_actions.items[2].enabled = false;
    let mut file = prefs(json!([
        plugin("Same", "hold", runs(&here)),
        plugin("Changed", "hold", runs(&format!("{here}.bat"))),
        plugin("Off here", "hold", runs(&here)),
        plugin("New", "hold", runs(&here)),
        plugin("Same hook", "hold", posts(hook)),
        plugin(
            "Moved hook",
            "hold",
            posts("https://elsewhere.example.com/a")
        ),
        plugin("New hook", "hold", posts(hook)),
        plugin("Broken hook", "hold", posts("ftp://hooks.example.com")),
        plugin("After", "meeting_end", posts(hook)),
        plugin("Script after", "meeting_end", runs(&here)),
        plugin("Todo", "hold", runs(&here)),
        plugin("Off", "hold", runs(&here)),
        plugin("Relative", "hold", runs("x.bat")),
        plugin("Same", "hold", runs(&here)),
    ]));
    file.voice_actions.items[10].template = "ticktick".into();
    file.voice_actions.items[11].enabled = false;
    // The shortcut and the icon are no other plugin.
    file.voice_actions.items[0].icon = "home".into();
    file.voice_actions.items[0].trigger = Trigger::Hold {
        chord: "Ctrl+Alt+K".into(),
    };
    file.local_api.on = true;
    let (p, said) = settings_here(file, &mine, &*MemoryStore::new(), false, NOW, None);
    let on = p.voice_actions.items.iter().filter(|a| a.enabled);
    let on: Vec<&str> = on.map(|a| a.name.as_str()).collect();
    // A build that can't send leaves its webhooks out.
    let send = cfg!(feature = "webhook");
    let (hooks, off, out) = match send {
        true => (
            &["Same", "Same hook", "New hook"][..],
            "Changed, Off here, New, Moved hook, After, Script after, Todo",
            "Broken hook, Relative, Same",
        ),
        false => (
            &["Same"][..],
            "Changed, Off here, New, Script after, Todo",
            "Same hook, Moved hook, New hook, Broken hook, After, Relative, Same",
        ),
    };
    assert_eq!(on, hooks);
    assert_eq!(p.validate(), Ok(()), "or no setting could be saved");
    let want = format!(
        " Enter again: Todo token. Make new Local API keys. \
         Plugins left out, this PC can't save them: {out}. \
         Plugins switched off: {off}. Turn on the ones you trust."
    );
    assert_eq!(said, want);
}

#[test]
fn a_new_pc_hears_that_its_speech_model_is_missing() {
    use murmur_core::engines::Function;
    let mut file = Prefs {
        onboarded: true,
        ..Default::default()
    };
    let speech = |p: &mut Prefs, e| p.developer.functions.0.insert(Function::Speech, e);
    speech(&mut file, Engine::Device);
    let said = |file: &Prefs, here: &Prefs, appdata: &Path| {
        let appdata = appdata.to_str();
        let keys = MemoryStore::new();
        settings_here(file.clone(), here, &*keys, false, NOW, appdata).1
    };
    let (appdata, here) = (new_dir(), Prefs::default());
    let missing = " No speech model yet. Add one in Settings → Functions → Speech to text.";
    assert_eq!(said(&file, &here, &appdata), missing);
    // It is there, in its place or where this PC's own setting says.
    let model = crate::core_adapter::default_model_path(appdata.to_str());
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    std::fs::write(&model, "").unwrap();
    assert_eq!(said(&file, &here, &appdata), "");
    let own = Prefs {
        model_path: Some(model.display().to_string()),
        ..Default::default()
    };
    assert_eq!(said(&file, &own, Path::new("none")), "");
    // Speech to text elsewhere needs none.
    speech(&mut file, Engine::Server);
    assert_eq!(said(&file, &here, Path::new("none")), "");
    std::fs::remove_dir_all(appdata).unwrap();
}

#[test]
fn an_update_waits_while_a_backup_or_a_restore_runs() {
    let w = Working::default();
    assert!(!w.on());
    let (a, b) = (w.start(), w.start());
    drop(a);
    assert!(w.on());
    drop(b);
    assert!(!w.on());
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
                "/developer/debug_log" => (tag != "here").into(),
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
    let (taken, _) = settings_here(by_hand, &here, &*MemoryStore::new(), false, NOW, None);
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

/// Writes its module's stores under this `%APPDATA%`; the answer stays open.
type Writes = fn(&str) -> Option<History>;

/// Every module that builds a path in the app's folder, and what it writes
/// there.
// shortcut: a second store of a module that is here already isn't noticed when
// only new code writes it; look for that when a module gets one.
const WRITERS: &[(&str, Writes)] = &[
    ("action_templates.rs", |a| {
        let dir = crate::action_templates::dir(Some(a));
        crate::action_templates::install(&dir, "example.py").unwrap();
        None
    }),
    // Opens what the others write.
    ("app.rs", |_| None),
    ("app/backup_page.rs", |_| None),
    ("app/updates_page.rs", |a| {
        touch(&notes::app_dir(Some(a)).join("updates/setup.exe"))
    }),
    ("cloud.rs", |a| {
        let usage = crate::cloud::usage_path(Some(a));
        crate::cloud::save_usage(&usage, &Default::default()).unwrap();
        touch(&crate::cloud::catalog_cache_path(Some(a)))
    }),
    ("core_adapter.rs", |a| {
        touch(&crate::core_adapter::default_model_path(Some(a)))
    }),
    ("debug_log.rs", |a| {
        use crate::debug_log::{default_path, FileSink, Sink};
        FileSink::new(default_path(Some(a))).append("{}").unwrap();
        None
    }),
    ("history.rs", |a| {
        let h = History::open(&history::default_path(Some(a))).unwrap();
        let e = Entry::default();
        h.record(&e, Retention::Keep, NOW as i64).unwrap();
        Some(h)
    }),
    ("insights.rs", |a| {
        let i = InsightsStore::open(&insights::default_path(Some(a)));
        i.save().unwrap();
        None
    }),
    ("local_api/mod.rs", |a| {
        use crate::local_api::{discovery_path, keys_path, write_discovery, KeyStore};
        let mut keys = KeyStore::open(keys_path(Some(a)));
        keys.create("made up", 1).unwrap();
        write_discovery(&discovery_path(Some(a)), 7).unwrap();
        None
    }),
    ("meetings/store.rs", |a| {
        let m = MeetingStore::new(meetings::default_dir(Some(a)));
        m.save(&meeting("m1", "one")).unwrap();
        None
    }),
    // Next to the model it downloads.
    ("model_download.rs", |_| None),
    ("notes.rs", |a| {
        let n = NoteStore::new(notes::default_dir(Some(a)));
        n.save(notes::SCRATCHPAD, "quick").unwrap();
        None
    }),
    #[cfg(feature = "remote")]
    ("org_setup.rs", |a| {
        let state = murmur_remote::org_setup::OrgState::default();
        state.save(&crate::org_setup::state_path(Some(a))).unwrap();
        None
    }),
    #[cfg(not(feature = "remote"))]
    ("org_setup.rs", |a| {
        touch(&notes::app_dir(Some(a)).join("organization.json"))
    }),
    ("prefs.rs", |a| {
        let path = Prefs::default_path(Some(a));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{").unwrap();
        // The unreadable one is put aside.
        Prefs::load(&path).0.save(&path).unwrap();
        None
    }),
    ("recent_apps.rs", |a| {
        use crate::recent_apps::{default_path, RecentAppStore};
        RecentAppStore::open(&default_path(Some(a))).record("editor.exe", true);
        None
    }),
    // Next to the model it downloads.
    ("server_library.rs", |_| None),
    ("server_plugins.rs", |a| {
        let prefs = Prefs::default_path(Some(a));
        touch(&crate::server_plugins::cache_path(&prefs))
    }),
    ("sounds.rs", |a| {
        touch(&crate::sounds::sounds_dir(Some(a)).join("start.wav"))
    }),
    // Next to the program.
    ("speaker_model.rs", |_| None),
    ("suggestions.rs", |a| {
        let s = SuggestionStore::open(&suggestions::default_path(Some(a)));
        s.save().unwrap();
        None
    }),
    ("team_dictionary.rs", |a| {
        let prefs = Prefs::default_path(Some(a));
        touch(&crate::team_dictionary::cache_path(&prefs))
    }),
];

/// A file its module writes only with a server or a download.
fn touch(path: &Path) -> Option<History> {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "").unwrap();
    None
}

/// What the app writes in its folder, all of it, is what [`STORES`] lists,
/// and what is in a backup there has a section.
#[test]
fn every_store_the_app_writes_is_listed() {
    let appdata = new_dir();
    let at = appdata.to_str().unwrap();
    let open: Vec<_> = WRITERS.iter().map(|(_, write)| write(at)).collect();
    let dir = notes::app_dir(Some(at));
    // A restore on its way.
    let full = Profile::full("one");
    full.collect().stage(&full.live(), NOW).unwrap();
    std::fs::rename(full.dir.join(PART), dir.join(PART)).unwrap();

    let written = files(&dir);
    for f in &written {
        assert!(listed(f), "{f}: {SAY_IT}");
    }
    let is = |s: &Store, f: &String| match s.name.split_once('*') {
        Some((a, b)) => f.starts_with(a) && f.ends_with(b),
        None => f == s.name,
    };
    let idle = STORES.iter().filter(|s| !written.iter().any(|f| is(s, f)));
    let idle: Vec<_> = idle.map(|s| s.name).collect();
    // From an older Murmur, and there only while a file is written.
    assert_eq!(idle, ["scratchpad.txt", "*.tmp"], "listed, but not written");

    let sections: Vec<_> = STORES.iter().filter_map(|s| s.choice.ok()).collect();
    let v = serde_json::to_value(full.collect()).unwrap();
    let in_file: Vec<_> = v["data"].as_object().unwrap().keys().collect();
    assert_eq!(in_file.len(), sections.len());
    assert!(in_file.iter().all(|s| sections.contains(&s.as_str())));
    assert!(STORES.iter().all(|s| s.choice.err() != Some("")));
    // Windows deletes no open file.
    drop(open);
    std::fs::remove_dir_all(appdata).unwrap();
}

/// A module that starts to build paths in the app's folder joins [`WRITERS`],
/// so that the test above sees what it writes.
#[test]
fn a_new_store_has_its_writer_in_the_test() {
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
                let builds = [
                    "join(APP_DIR)",
                    "prefs::APP_DIR)",
                    "app_dir(",
                    "with_file_name(",
                ];
                if builds.iter().any(|p| code.contains(p)) {
                    places.push(name);
                }
            }
        }
    }
    places.sort();
    let known: Vec<_> = WRITERS.iter().map(|(f, _)| *f).collect();
    assert_eq!(
        places, known,
        "add what it writes to WRITERS, then {SAY_IT}"
    );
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

#[cfg(feature = "webhook")]
#[test]
fn a_webhook_key_is_in_no_file_and_is_asked_for_again() {
    const KEY: &str = "sk-LEAKCHECK-hook-key";
    let voice_actions = serde_json::from_value(serde_json::json!({"items": [{
        "id": "va_h", "name": "Notes", "enabled": false, "trigger": {"kind": "hold"}, "entry": ["s"],
        "steps": [{"id": "s", "kind": "webhook", "url": "https://hooks.example.com/in",
                   "body": "{\"a\":\"{{id}}\"}", "key_header": "X-Api-Key"}],
    }]}))
    .unwrap();
    let p = Prefs {
        voice_actions,
        ..Default::default()
    };
    let creds = MemoryStore::new();
    let ask = |creds: &MemoryStore| settings_here(p.clone(), &p, creds, false, NOW, None).1;
    // A plugin that is off is named too.
    assert_eq!(ask(&creds), " Enter again: Notes key.");
    let url = "https://hooks.example.com/in";
    credentials::set_webhook_key(&*creds, "va_h", url, KEY).unwrap();
    assert_eq!(ask(&creds), "");

    // The preferences are what a backup and the plugins file are made of.
    let saved = serde_json::to_string(&p).unwrap();
    let file = murmur_core::plugins_file::export(&p.voice_actions);
    for t in [&saved, &file] {
        assert!(t.contains("X-Api-Key") && !t.contains(KEY), "{t}");
    }
    let back = murmur_core::plugins_file::read(&file).unwrap();
    assert_eq!(back.items[0].steps, p.voice_actions.items[0].steps);
}
