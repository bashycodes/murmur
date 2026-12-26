//! Meetings on disk, next to the history: `%APPDATA%\Murmur\meetings\`
//! holds one `<id>.json` per meeting (times, app, status, transcript) and,
//! for the [`KEEP_AUDIO`] most recent meetings only, its two recordings
//! `<id>.mic.wav` / `<id>.system.wav`. Older audio is deleted
//! ([`MeetingStore::prune_audio`]); transcripts stay until the user deletes
//! them.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::record::Source;
use super::transcript::{Names, Turn};

/// Folder of the meetings under `%APPDATA%\Murmur`.
pub const MEETINGS_DIR: &str = "meetings";
/// Meetings whose audio is kept (debugging); older ones keep only text.
pub const KEEP_AUDIO: usize = 3;

/// `%APPDATA%\Murmur\meetings`.
pub fn default_dir(appdata: Option<&str>) -> PathBuf {
    crate::notes::app_dir(appdata).join(MEETINGS_DIR)
}

/// Ids become file names: lowercase ASCII letters, digits and `-`.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Being recorded now (or the app stopped mid-recording).
    #[default]
    Recording,
    /// Recorded; waiting for or in transcription.
    Transcribing,
    Done,
    /// Transcription failed (`error` says why); the audio is kept. A
    /// failed transcribing again is `Done` with an `error` ([`Meeting::fail`]).
    Failed,
}

/// Version of [`MeetingSummary`] this build writes (`v`).
pub const SUMMARY_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SummaryStatus {
    /// Waiting for, or being made by, a summary job (also after a quit
    /// mid-job: it is made at the next start).
    #[default]
    Pending,
    Done,
    /// `error` says why; an earlier summary's text, if any, is kept.
    Failed,
}

/// A meeting's AI summary and action items (D53), made from its
/// transcript by the AI cleanup order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeetingSummary {
    /// Format version ([`SUMMARY_VERSION`]); 0 = written before versions.
    pub v: u32,
    pub status: SummaryStatus,
    pub text: String,
    pub action_items: Vec<String>,
    /// The language asked for (`"he"`, `"en"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Who wrote it: `local` (this PC), `server`, `cloud` (OpenRouter).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// D216: an older server wrote it with its own prompt, not the user's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub prompt_ignored: bool,
    /// D221: the context `text` was written with; absent = none. The page
    /// compares it with [`Meeting::context`], which may be newer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// D221: an older server wrote it without the context there was.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub context_ignored: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Wall clock (ms since the Unix epoch) when it was last finished.
    pub made_ms: u64,
}

impl MeetingSummary {
    /// Queued for (re)generation; an earlier summary's text stays shown
    /// until the new one replaces it.
    pub fn pending(prev: Option<&MeetingSummary>) -> MeetingSummary {
        MeetingSummary {
            v: SUMMARY_VERSION,
            status: SummaryStatus::Pending,
            error: None,
            ..prev.cloned().unwrap_or_default()
        }
    }
}

/// A question about a meeting and its answer (D229).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Question {
    /// Wall clock (ms since the Unix epoch) when it was answered; no two of
    /// one meeting share it, so it also says which one to delete.
    pub at_ms: u64,
    pub question: String,
    pub answer: String,
}

/// One meeting (`<id>.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meeting {
    pub id: String,
    /// Wall clock, ms since the Unix epoch.
    pub started_ms: u64,
    pub duration_ms: u64,
    /// Exe name of the app in front when the recording started, when it
    /// was not this app or the desktop.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// No sound came from the PC during the meeting (headphones on another
    /// device, or a muted call): the transcript has only "Me".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub system_silent: bool,
    pub turns: Vec<Turn>,
    /// D226: the names the user gave the voices of `turns`; new turns have
    /// new voices, so they start without.
    #[serde(skip_serializing_if = "Names::is_empty")]
    pub speaker_names: Names,
    /// D215: the language it is transcribed in: `auto`, `mixed` or a
    /// language code. Absent = not picked (`super::default_language`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Which route transcribed the meeting's pieces, as piece counts by
    /// route (`local` = this PC, `remote` = the user's server, `cloud` =
    /// OpenRouter; `none` = a piece no route served). A redone piece counts
    /// once (D215); with nothing recognised, every piece tried counts. Set
    /// by the last finished transcription job; empty before one.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub routes: std::collections::BTreeMap<String, u32>,
    /// D53: the AI summary; absent in files written before it, and until
    /// the first summary job of this meeting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<MeetingSummary>,
    /// The name the user gave it (W25); absent = [`title_of`] picks one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// D221: what the user wrote about it (its topic, who was there), for
    /// its summary and answers only: no plugin gets it and no search reads it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// D229: what the user asked about it, oldest first; a new transcript
    /// leaves them as they are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    /// D217: the plugins that were on for "When a meeting ends" when it
    /// ended, waiting or run. Set once; then only each one's state changes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<super::plugins::PluginRun>,
}

impl Meeting {
    /// Its transcription failed. A meeting transcribed before keeps that
    /// transcript (D215: transcribing again), so it stays done.
    pub fn fail(&mut self, error: String) {
        self.status = if self.turns.is_empty() {
            Status::Failed
        } else {
            Status::Done
        };
        self.error = Some(error);
    }
}

/// Longest title kept (characters).
pub const TITLE_MAX: usize = 120;
/// Words of the summary's gist a default title takes.
const TITLE_WORDS: usize = 6;

/// What the meeting is called: the user's title, else the first words of
/// its summary's first sentence, else "" (the page shows the date).
pub fn title_of(m: &Meeting) -> String {
    if let Some(t) = m.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        return t.to_string();
    }
    let Some(s) = m
        .summary
        .as_ref()
        .filter(|s| s.status == SummaryStatus::Done)
    else {
        return String::new();
    };
    let line = s
        .text
        .lines()
        .map(|l| l.trim_start_matches(['-', '*', '#', ' ']).trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let sentence = line.split(['.', '!', '?', ';', ':']).next().unwrap_or("");
    let mut words: Vec<&str> = sentence.split_whitespace().take(TITLE_WORDS).collect();
    // Not "… with the": a cut title ends on a word that carries meaning.
    while words.len() > 1 && words.last().is_some_and(|w| is_filler(w)) {
        words.pop();
    }
    words.join(" ").trim_end_matches(',').to_string()
}

fn is_filler(word: &str) -> bool {
    let w = word.trim_end_matches(',').to_lowercase();
    [
        "a", "an", "the", "and", "or", "of", "to", "for", "with", "in", "on", "at", "by",
    ]
    .contains(&w.as_str())
}

/// A row of the Meetings list.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeetingMeta {
    pub id: String,
    pub started_ms: u64,
    pub duration_ms: u64,
    pub app: Option<String>,
    pub status: Status,
    pub error: Option<String>,
    /// [`title_of`]: "" until it has a title or a summary.
    pub title: String,
    pub turns: usize,
    /// The first turn's text (cut).
    pub preview: String,
    pub has_audio: bool,
    /// [`Meeting::plugins`], for each plugin's last-run line.
    pub plugins: Vec<super::plugins::PluginRun>,
}

const PREVIEW_MAX: usize = 120;

fn preview(m: &Meeting) -> String {
    let t = m
        .turns
        .iter()
        .find(|t| !t.text.trim().is_empty())
        .map(|t| t.text.trim())
        .unwrap_or("");
    if t.chars().count() > PREVIEW_MAX {
        let cut: String = t.chars().take(PREVIEW_MAX - 1).collect();
        format!("{}…", cut.trim_end())
    } else {
        t.to_string()
    }
}

/// `s` as the search compares it: lower case, Hebrew vowel marks dropped.
/// The page marks the matches itself (`findText` in ui/src/pages/meetings.ts):
/// tests/fixtures/meeting-search.json holds both to the same cases.
fn fold(s: &str) -> String {
    s.chars()
        .filter(
            |&c| !matches!(c as u32, 0x591..=0x5BD | 0x5BF | 0x5C1..=0x5C2 | 0x5C4..=0x5C5 | 0x5C7),
        )
        .flat_map(char::to_lowercase)
        .collect()
}

/// `folded` is in the meeting's title, transcript, summary, a speaker's name
/// or a question and its answer (D229), as the page shows them. Not in "Speaker 1", "Me" or "Others": every
/// meeting has those.
fn matches(m: &Meeting, folded: &str) -> bool {
    let has = |s: &str| fold(s).contains(folded);
    has(&title_of(m))
        || m.turns.iter().any(|t| has(&t.text))
        || m.turns
            .iter()
            .any(|t| t.name(&m.speaker_names).is_some_and(|n| has(n)))
        || m.summary
            .as_ref()
            .is_some_and(|s| has(&s.text) || s.action_items.iter().any(|a| has(a)))
        || m.questions
            .iter()
            .any(|q| has(&q.question) || has(&q.answer))
}

pub struct MeetingStore {
    dir: PathBuf,
}

impl MeetingStore {
    pub fn new(dir: PathBuf) -> Self {
        MeetingStore { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn json(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// The recording of `src` for meeting `id`.
    pub fn audio_path(&self, id: &str, src: Source) -> PathBuf {
        self.dir.join(format!("{id}.{}.wav", src.file_tag()))
    }

    pub fn audio_paths(&self, id: &str) -> [PathBuf; 2] {
        [
            self.audio_path(id, Source::Mic),
            self.audio_path(id, Source::System),
        ]
    }

    pub fn has_audio(&self, id: &str) -> bool {
        self.audio_paths(id).iter().any(|p| p.is_file())
    }

    /// A fresh id for a meeting started at `started_ms` (unique in the
    /// folder).
    pub fn new_id(&self, started_ms: u64) -> String {
        let base = format!("m{started_ms}");
        let mut id = base.clone();
        let mut n = 1;
        while self.json(&id).exists() || self.has_audio(&id) {
            n += 1;
            id = format!("{base}-{n}");
        }
        id
    }

    /// Write `m` (temp file + rename, so a crash never leaves half a file).
    pub fn save(&self, m: &Meeting) -> Result<(), String> {
        if !valid_id(&m.id) {
            return Err(format!("bad meeting id {:?}", m.id));
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let path = self.json(&m.id);
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(m).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, body).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn get(&self, id: &str) -> Option<Meeting> {
        if !valid_id(id) {
            return None;
        }
        let body = std::fs::read(self.json(id)).ok()?;
        let mut m: Meeting = serde_json::from_slice(&body).ok()?;
        m.id = id.to_string();
        Some(m)
    }

    /// Every meeting's file for a backup, by id, and how many are damaged.
    /// `Err` = one can't be read now (another program holds it).
    pub fn saved(&self) -> Result<(Vec<serde_json::Value>, usize), String> {
        let rd = match std::fs::read_dir(&self.dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
            rd => rd.map_err(|e| format!("{}: {e}", self.dir.display()))?,
        };
        let mut ids = Vec::new();
        for e in rd {
            let name = e.map_err(|e| e.to_string())?.file_name();
            let name = name.to_string_lossy();
            ids.extend(name.strip_suffix(".json").map(str::to_string));
        }
        ids.retain(|id| valid_id(id));
        ids.sort();
        let valid = |body: &[u8]| {
            let v: serde_json::Value = serde_json::from_slice(body).ok()?;
            Meeting::deserialize(&v).ok().map(|_| v)
        };
        let (mut out, mut damaged) = (Vec::new(), 0);
        for id in ids {
            let path = self.json(&id);
            match crate::backup::patiently(|| std::fs::read(&path)) {
                // Deleted just now.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("a meeting can't be read: {e}")),
                Ok(body) => match valid(&body) {
                    Some(mut v) => {
                        v["id"] = id.into();
                        out.push(v);
                    }
                    None => damaged += 1,
                },
            }
        }
        Ok((out, damaged))
    }

    /// Every meeting, newest first.
    pub fn all(&self) -> Vec<Meeting> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut v: Vec<Meeting> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let id = name.strip_suffix(".json")?.to_string();
                self.get(&id)
            })
            .collect();
        v.sort_by(|a, b| b.started_ms.cmp(&a.started_ms).then(b.id.cmp(&a.id)));
        v
    }

    /// The Meetings list, newest first: the meetings whose title, transcript,
    /// summary, speakers' names or questions contain `query` (blank = all).
    pub fn list(&self, query: &str) -> Vec<MeetingMeta> {
        let q = fold(query.trim());
        self.all()
            .into_iter()
            .filter(|m| q.is_empty() || matches(m, &q))
            .map(|m| MeetingMeta {
                has_audio: self.has_audio(&m.id),
                preview: preview(&m),
                title: title_of(&m),
                turns: m.turns.len(),
                id: m.id,
                started_ms: m.started_ms,
                duration_ms: m.duration_ms,
                app: m.app,
                status: m.status,
                error: m.error,
                plugins: m.plugins,
            })
            .collect()
    }

    /// Delete a meeting: its transcript and its audio. `Ok(false)` = there
    /// was nothing to delete.
    pub fn delete(&self, id: &str) -> Result<bool, String> {
        if !valid_id(id) {
            return Err(format!("bad meeting id {id:?}"));
        }
        let mut any = false;
        let mut paths = vec![self.json(id)];
        paths.extend(self.audio_paths(id));
        for p in paths {
            match std::fs::remove_file(&p) {
                Ok(()) => any = true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", p.display())),
            }
        }
        Ok(any)
    }

    /// Keep the audio of the `keep` most recent meetings and delete the
    /// rest, plus any recording whose meeting is gone. A meeting still
    /// being recorded or transcribed always keeps its audio (it needs it)
    /// and counts towards `keep`. Returns the files deleted.
    pub fn prune_audio(&self, keep: usize) -> Vec<PathBuf> {
        self.prune_listed(&self.all(), keep)
    }

    /// [`Self::prune_audio`] given the meetings listed at its start. A
    /// recording can begin after that listing (`Meetings::start` writes
    /// the meeting file, then its WAVs), so an orphan is a WAV whose
    /// meeting file is missing *now*, not one missing from `listed`;
    /// otherwise the newest recording could be deleted as an orphan.
    fn prune_listed(&self, listed: &[Meeting], keep: usize) -> Vec<PathBuf> {
        let mut deleted = Vec::new();
        for (i, m) in listed.iter().enumerate() {
            let busy = matches!(m.status, Status::Recording | Status::Transcribing);
            if i < keep || busy {
                continue;
            }
            for p in self.audio_paths(&m.id) {
                if std::fs::remove_file(&p).is_ok() {
                    deleted.push(p);
                }
            }
        }
        // Orphans: recordings without a meeting file. A meeting file that
        // exists but doesn't parse keeps its WAVs: never delete audio we
        // can't attribute.
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.filter_map(|e| e.ok()) {
                let name = e.file_name().to_string_lossy().into_owned();
                let Some(stem) = name.strip_suffix(".wav") else {
                    continue;
                };
                let id = stem.rsplit_once('.').map_or(stem, |(id, _)| id);
                if !self.json(id).exists() && std::fs::remove_file(e.path()).is_ok() {
                    deleted.push(e.path());
                }
            }
        }
        deleted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::transcript::Speaker;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "murmur-meet-store-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn meeting(s: &MeetingStore, started: u64, status: Status) -> Meeting {
        let m = Meeting {
            id: s.new_id(started),
            started_ms: started,
            duration_ms: 60_000,
            status,
            turns: vec![Turn {
                speaker: Speaker::Me,
                voice: None,
                start_ms: 0,
                end_ms: 1_000,
                text: format!("meeting at {started}"),
                error: None,
            }],
            ..Meeting::default()
        };
        s.save(&m).unwrap();
        for p in s.audio_paths(&m.id) {
            std::fs::write(p, b"RIFF").unwrap();
        }
        m
    }

    #[test]
    fn save_list_get_delete() {
        let d = tmp("crud");
        let s = MeetingStore::new(d.clone());
        assert!(s.list("").is_empty(), "no folder yet");
        let a = meeting(&s, 1_000, Status::Done);
        let mut b = meeting(&s, 2_000, Status::Done);
        b.app = Some("zoom.exe".into());
        s.save(&b).unwrap();
        let l = s.list("");
        assert_eq!(
            l.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            [&b.id, &a.id]
        );
        assert_eq!(l[0].app.as_deref(), Some("zoom.exe"));
        assert_eq!(l[0].preview, "meeting at 2000");
        assert!(l[0].has_audio);
        assert_eq!(s.get(&b.id).unwrap(), b);
        assert_eq!(s.delete(&a.id), Ok(true));
        assert!(!s.has_audio(&a.id));
        assert_eq!(s.delete(&a.id), Ok(false));
        assert_eq!(s.list("").len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn said(text: &str) -> Turn {
        Turn {
            speaker: Speaker::Others,
            voice: None,
            start_ms: 0,
            end_ms: 1_000,
            text: text.into(),
            error: None,
        }
    }

    #[test]
    fn list_finds_text_in_titles_transcripts_and_summaries() {
        let d = tmp("search");
        let s = MeetingStore::new(d.clone());
        let mut m = meeting(&s, 1_000, Status::Done);
        m.title = Some("Garden Party".into());
        // D221: the context is not searched: its box can't mark a match.
        m.context = Some("Planning with zebra".into());
        m.turns = vec![said("Hello"), said("Is 50% <b>off</b> & (a+b)* [x] ok?")];
        m.turns[0].voice = Some(1);
        m.turns[1].voice = Some(2);
        // No turn has the 3: the page can't mark that name.
        m.speaker_names = Names::from([(1, "Dana Levi".into()), (3, "Omer".into())]);
        m.questions = vec![Question {
            at_ms: 1,
            question: "Who brings the ladder?".into(),
            answer: "Nobody took it on.".into(),
        }];
        s.save(&m).unwrap();
        let mut m = meeting(&s, 2_000, Status::Done);
        // "Shalom, meeting tomorrow", with vowel marks.
        m.turns = vec![said("שָׁלוֹם, פְּגִישָׁה מָחָר")];
        s.save(&m).unwrap();
        let mut m = meeting(&s, 3_000, Status::Done);
        m.turns = vec![said("ניפגש מחר בבוקר")];
        m.summary = Some(MeetingSummary {
            status: SummaryStatus::Done,
            text: "Two people met.".into(),
            action_items: vec!["Order the Lanterns".into()],
            ..MeetingSummary::default()
        });
        s.save(&m).unwrap();
        let found = |q: &str| -> Vec<u64> { s.list(q).iter().map(|m| m.started_ms).collect() };

        assert_eq!(found("garden PARTY"), [1_000], "title, any case");
        assert_eq!(found("hello"), [1_000], "transcript");
        assert_eq!(found("dana"), [1_000], "a speaker's name");
        assert_eq!(found("people MET"), [3_000], "summary");
        assert_eq!(found("lanterns"), [3_000], "action items");
        assert_eq!(found("the LADDER"), [1_000], "a question");
        assert_eq!(found("nobody took"), [1_000], "an answer");
        assert_eq!(found("מחר"), [3_000, 2_000], "Hebrew without vowel marks");
        assert_eq!(found("מָחָר"), [3_000, 2_000], "Hebrew with vowel marks");
        assert_eq!(found("פגישה"), [2_000]);
        for q in ["50% <b>", "</b> & (", "(a+b)*", "[x]", "ok?"] {
            assert_eq!(found(q), [1_000], "{q}");
        }
        // Plain text: no pattern, no field name, no speaker label.
        for q in ["zebra", ".*", "a.b", "h_llo", "others", "speaker", "omer"] {
            assert!(found(q).is_empty(), "{q}");
        }
        assert_eq!(found("  hello "), [1_000], "blanks around it");
        for q in ["", "  "] {
            assert_eq!(found(q), [3_000, 2_000, 1_000], "cleared: all of them");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The cases the page's `findText` runs too (ui/tests/meetings-page.test.mjs).
    #[test]
    fn the_search_and_the_pages_marks_follow_the_same_cases() {
        #[derive(serde::Deserialize)]
        struct Case {
            name: String,
            text: String,
            query: String,
            found: Vec<String>,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../tests/fixtures/meeting-search.json")).unwrap();
        let d = tmp("cases");
        let s = MeetingStore::new(d.clone());
        let mut m = meeting(&s, 1_000, Status::Done);
        for c in cases {
            m.turns = vec![said(&c.text)];
            s.save(&m).unwrap();
            assert_eq!(
                s.list(&c.query).is_empty(),
                c.found.is_empty(),
                "{}",
                c.name
            );
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Release mode only: `cargo test --release --lib -- --ignored
    /// --nocapture searching_200`.
    #[test]
    #[ignore = "a benchmark"]
    fn searching_200_one_hour_meetings_takes_under_300_ms() {
        let d = tmp("bench");
        let s = MeetingStore::new(d.clone());
        let words: Vec<&str> = "budget the review פגישה is ready and מחר next Week"
            .split(' ')
            .collect();
        for i in 0..200u64 {
            // An hour at 150 words a minute, in turns of about 9 s.
            let turns = (0..400u64)
                .map(|t| {
                    let text: Vec<&str> = (0..23)
                        .map(|w| words[((i + t * 7 + w * 3 + t * w) % 10) as usize])
                        .collect();
                    Turn {
                        start_ms: t * 9_000,
                        end_ms: t * 9_000 + 8_500,
                        ..said(&text.join(" "))
                    }
                })
                .collect();
            let m = Meeting {
                id: s.new_id(i + 1),
                started_ms: i + 1,
                duration_ms: 3_600_000,
                status: Status::Done,
                turns,
                ..Meeting::default()
            };
            s.save(&m).unwrap();
        }
        let mut worst = 0;
        for (q, n) in [("", 200), ("budget", 200), ("not said anywhere", 0)] {
            for _ in 0..5 {
                let t = std::time::Instant::now();
                assert_eq!(s.list(q).len(), n);
                let ms = t.elapsed().as_millis();
                println!("{q:?}: {ms} ms");
                worst = worst.max(ms);
            }
        }
        let _ = std::fs::remove_dir_all(&d);
        assert!(worst < 300, "{worst} ms");
    }

    #[test]
    fn title_is_the_users_else_the_summarys_first_words() {
        let mut m = Meeting::default();
        assert_eq!(title_of(&m), "", "no summary yet: the page shows the date");
        m.summary = Some(MeetingSummary {
            status: SummaryStatus::Done,
            text:
                "\nPlanning the spring garden party with the neighbours. More.\n\nKey points:\n- x"
                    .into(),
            ..MeetingSummary::default()
        });
        assert_eq!(title_of(&m), "Planning the spring garden party");
        m.summary.as_mut().unwrap().text = "A quick sync, nothing else".into();
        assert_eq!(title_of(&m), "A quick sync, nothing else");
        m.summary.as_mut().unwrap().text = "The plan was reviewed; the build is ready".into();
        assert_eq!(title_of(&m), "The plan was reviewed");
        m.summary.as_mut().unwrap().status = SummaryStatus::Pending;
        assert_eq!(title_of(&m), "");
        m.title = Some("  Budget call ".into());
        assert_eq!(title_of(&m), "Budget call");
        // Files without a title (before W25) still load; none is written back.
        let old: Meeting = serde_json::from_str(r#"{"id":"m1","status":"done"}"#).unwrap();
        assert_eq!(old.title, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("title"));
    }

    #[test]
    fn files_without_or_with_a_summary_load() {
        let d = tmp("summary");
        let s = MeetingStore::new(d.clone());
        std::fs::create_dir_all(&d).unwrap();
        // Written by 1.1.1: no summary field.
        let old = r#"{"id":"m9","started_ms":9,"duration_ms":1000,"status":"done",
            "turns":[{"speaker":"me","start_ms":0,"end_ms":900,"text":"made up line"}]}"#;
        std::fs::write(d.join("m9.json"), old).unwrap();
        let m = s.get("m9").unwrap();
        assert_eq!((m.status, m.summary.as_ref()), (Status::Done, None));
        assert_eq!(m.context, None);
        let same = serde_json::to_string(&m).unwrap();
        for unused in ["summary", "context", "questions"] {
            assert!(!same.contains(unused), "{same}");
        }
        // With one, and a field from a later version that this build skips.
        let new = r#"{"id":"m10","started_ms":10,"status":"done","turns":[],
            "summary":{"v":2,"status":"done","text":"A short sync.","action_items":["Me: book it"],
            "engine":"server","made_ms":5,"later_field":true}}"#;
        std::fs::write(d.join("m10.json"), new).unwrap();
        let summary = s.get("m10").unwrap().summary.unwrap();
        assert_eq!(summary.status, SummaryStatus::Done);
        assert_eq!(summary.action_items, ["Me: book it"]);
        assert_eq!(summary.engine.as_deref(), Some("server"));
        assert_eq!((&summary.context, summary.context_ignored), (&None, false));
        assert!(!serde_json::to_string(&summary).unwrap().contains("context"));
        // Regenerate keeps the old text while pending.
        let p = MeetingSummary::pending(Some(&summary));
        assert_eq!(
            (p.status, p.text.as_str(), p.v),
            (SummaryStatus::Pending, "A short sync.", 1)
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ids_are_unique_and_safe() {
        let d = tmp("ids");
        let s = MeetingStore::new(d.clone());
        let a = meeting(&s, 5, Status::Done);
        assert_eq!(a.id, "m5");
        assert_eq!(s.new_id(5), "m5-2");
        assert!(s.get("../prefs").is_none());
        assert!(s.delete("..\\x").is_err());
        assert!(!valid_id("M5") && !valid_id("") && valid_id("m5-2"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn exactly_the_last_three_recordings_are_kept() {
        let d = tmp("prune");
        let s = MeetingStore::new(d.clone());
        for i in 1..=6 {
            meeting(&s, i * 1_000, Status::Done);
        }
        std::fs::write(d.join("m77.mic.wav"), b"orphan").unwrap();
        let deleted = s.prune_audio(KEEP_AUDIO);
        assert_eq!(deleted.len(), 3 * 2 + 1);
        let with_audio: Vec<String> = s
            .list("")
            .into_iter()
            .filter(|m| m.has_audio)
            .map(|m| m.id)
            .collect();
        assert_eq!(with_audio, ["m6000", "m5000", "m4000"]);
        assert_eq!(s.list("").len(), 6, "transcripts stay");
        assert!(!d.join("m77.mic.wav").exists());
        // A fourth recording pushes the oldest kept one out.
        meeting(&s, 7_000, Status::Done);
        s.prune_audio(KEEP_AUDIO);
        let n = s.list("").iter().filter(|m| m.has_audio).count();
        assert_eq!(n, 3);
        assert!(!s.has_audio("m4000"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_recording_started_during_a_prune_is_not_an_orphan() {
        let d = tmp("race");
        let s = MeetingStore::new(d.clone());
        for i in 1..=4 {
            meeting(&s, i * 1_000, Status::Done);
        }
        // The prune lists the meetings, then a new recording writes its
        // meeting file and WAVs before the prune looks for orphans.
        let listed = s.all();
        meeting(&s, 5_000, Status::Recording);
        std::fs::write(d.join("m77.mic.wav"), b"orphan").unwrap();
        s.prune_listed(&listed, KEEP_AUDIO);
        assert!(s.has_audio("m5000"), "the new recording keeps its audio");
        assert!(!s.has_audio("m1000"));
        assert!(!d.join("m77.mic.wav").exists(), "real orphans still go");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_meeting_still_in_work_keeps_its_audio() {
        let d = tmp("busy");
        let s = MeetingStore::new(d.clone());
        meeting(&s, 1_000, Status::Transcribing);
        for i in 2..=5 {
            meeting(&s, i * 1_000, Status::Done);
        }
        s.prune_audio(KEEP_AUDIO);
        assert!(s.has_audio("m1000"), "still needed");
        assert!(!s.has_audio("m2000"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
