//! A recorded meeting → one transcript of "Me" / "Others" turns.
//!
//! The two files are transcribed **separately** with the long-recording
//! engine (D44: chunked at pauses, each chunk one dictation on the route
//! order), one after the other on the same engine (a router holds one
//! session at a time). Separate streams also keep a quiet voice from being
//! dropped next to a loud one in the same chunk (the D44 risk). The
//! segments are then merged by start time.
//!
//! Without headphones the mic also hears the call: a "Me" segment that
//! overlaps an "Others" segment in time and repeats most of its words is
//! that echo, and is dropped ([`drop_echo`]). Before that, a "Me" segment
//! whose sound is nothing but the call's is dropped whatever its words say
//! (D244, [`only_leak`]).
//!
//! D215: each piece's language is detected alone, and short speech leans to
//! English, so on Automatic the pieces that came out in another language
//! than the meeting's main one are transcribed again, forced to it. With
//! speaker labels, so are the call's pieces that came back empty (D247).
//!
//! D223: with the speaker-label model, the system track is cut where the
//! speaker changes too, and its turns say Speaker 1, 2, 3 ([`Speakers`]), or
//! the name the user gave one (D226, [`Names`]).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use murmur_core::config::{primary_language, SessionConfig};
use murmur_core::script_lock::{dominant, Script};
use murmur_core::translate::script_of;
use murmur_core::CommitResult;
use murmur_protocol::org_setup::hides_text;
use murmur_router::meeting::{
    transcribe_stream, CancelHandle, ChunkTranscriber, MeetingError, MeetingParams,
    MeetingTranscriber, Segment,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::leak::{only_leak, REACH};
use super::record::{Source, RATE};
use super::speakers::Speakers;

/// Who spoke: the mic is "Me", the PC's audio "Others".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    Me,
    Others,
}

impl Speaker {
    pub fn label(self) -> &'static str {
        match self {
            Speaker::Me => "Me",
            Speaker::Others => "Others",
        }
    }

    /// The mic is "Me", the system audio "Others".
    pub fn of(src: Source) -> Speaker {
        match src {
            Source::Mic => Speaker::Me,
            Source::System => Speaker::Others,
        }
    }
}

/// One line of a meeting transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub speaker: Speaker,
    /// Speaker 1, 2, 3 of the Others; `None` = not told apart (D223).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<u8>,
    /// ms from the start of the recording.
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Every route failed for this piece (its text is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// D226: the names the user gave the voices of one meeting. The turns keep
/// their numbers, so two voices with one name can be told apart again.
pub type Names = BTreeMap<u8, String>;

impl Turn {
    /// The name its speaker was given.
    pub fn name<'a>(&self, names: &'a Names) -> Option<&'a String> {
        names.get(&self.voice?)
    }

    /// Who the transcript says it is.
    pub fn who(&self, names: &Names) -> String {
        match (self.name(names), self.voice) {
            (Some(name), _) => name.clone(),
            (None, Some(n)) => format!("Speaker {n}"),
            (None, None) => self.speaker.label().into(),
        }
    }
}

/// Longest name kept (characters).
pub const NAME_MAX: usize = 40;

/// `typed` as the name of voice `n`; `None` = its number again (nothing
/// typed, or the number itself). It goes in `name: text` lines that people,
/// plugins and an AI read: one line, with blanks for `:`, `<` and `>`, and
/// without the characters that hide text or turn its line around. A label
/// that is not a name is refused, also with others in it that show nothing
/// (they may stay in a name: Persian and emoji need some): it would be two
/// people's.
pub fn name_for(n: u8, typed: &str) -> Result<Option<String>, String> {
    static UNSEEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\p{Default_Ignorable_Code_Point}").unwrap());
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let seen = typed.replace(hides_text, "");
    let plain = seen.replace(|c: char| ":<>".contains(c) || c.is_control(), " ");
    let cut: String = one_line(&plain).chars().take(NAME_MAX).collect();
    let name = cut.trim_end().to_string();
    let label = one_line(&UNSEEN.replace_all(&name, "")).to_lowercase();
    if label.is_empty() || label == format!("speaker {n}") {
        return Ok(None);
    }
    let number = label.strip_prefix("speaker ").unwrap_or_default();
    // The last two: Me and Others in a Hebrew summary (`summary_example`).
    if ["me", "others", "אני", "אחרים"].contains(&label.as_str()) || number.parse::<u32>().is_ok()
    {
        return Err(format!("\"{name}\" is a label, not a name"));
    }
    Ok(Some(name))
}

fn turn(speaker: Speaker, s: &Segment) -> Turn {
    Turn {
        speaker,
        voice: None,
        start_ms: s.start_ms,
        end_ms: s.end_ms,
        text: s.text.clone(),
        error: s.error.clone(),
    }
}

/// Both streams' segments as turns in time order (start, then end; "Me"
/// first on a tie), with the mic's echo of the call removed.
pub fn merge(mic: &[Segment], system: &[Segment], speakers: Option<&Speakers>) -> Vec<Turn> {
    let mut others: Vec<Turn> = system.iter().map(|s| turn(Speaker::Others, s)).collect();
    let mine: Vec<Turn> = mic.iter().map(|s| turn(Speaker::Me, s)).collect();
    // The user's own voice among the others.
    let mut own = vec![false; others.len()];
    if let Some(s) = speakers {
        let back = |o: &Turn| came_back(o, &mine, &others);
        own = s.echoes(system, &others.iter().map(back).collect::<Vec<_>>());
        let told: Vec<usize> = (0..others.len()).filter(|i| !own[*i]).collect();
        let voices = s.label(told.iter().map(|i| &system[*i]));
        for (i, voice) in told.into_iter().zip(voices) {
            others[i].voice = voice;
        }
    }
    // An echo of the user is no reason to drop what the user said.
    let sources = others.iter().zip(&own).filter(|(_, own)| !**own);
    let sources: Vec<&Turn> = sources.map(|(o, _)| o).collect();
    let mut all: Vec<Turn> = mine
        .into_iter()
        .filter(|t| !drop_echo(t, &sources))
        .collect();
    all.extend(others);
    all.sort_by_key(|t| (t.start_ms, t.end_ms, t.speaker == Speaker::Others));
    all
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// At least 3 words, and 60 % of them among `source`: `said` repeats it.
fn repeats(said: &[String], source: &HashSet<String>) -> bool {
    let shared = said.iter().filter(|w| source.contains(*w)).count();
    said.len() >= 3 && shared * 10 >= said.len() * 6
}

/// How much later an echo's turn begins, at least: a loudspeaker's reaches
/// the microphone sooner, and the two tracks' times differ by less.
const ECHO_LAG_MS: u64 = 100;

/// D223: `o` sounds like the user's own voice, back from someone's
/// loudspeaker: it begins during a "Me" turn whose words it repeats. Where
/// the microphone heard the call instead, the "Others" turn with the "Me"
/// turn's first words began first. A person's reply can do the same, so
/// [`Speakers::echoes`] decides.
fn came_back(o: &Turn, mine: &[Turn], others: &[Turn]) -> bool {
    let said = words(&o.text);
    let after = |a: &Turn, b: &Turn| a.start_ms > b.start_ms + ECHO_LAG_MS;
    let mut during = mine.iter().filter(|m| after(o, m) && o.start_ms < m.end_ms);
    during.any(|m| {
        let mine = words(&m.text);
        let first: HashSet<String> = mine.iter().take(6).cloned().collect();
        let opens = |x: &&Turn| {
            let w: HashSet<String> = words(&x.text).into_iter().collect();
            (
                w.intersection(&first).count(),
                std::cmp::Reverse(x.start_ms),
            )
        };
        let near = others
            .iter()
            .filter(|x| x.start_ms < m.end_ms && m.start_ms < x.end_ms);
        repeats(&said, &mine.iter().cloned().collect())
            && near.max_by_key(opens).is_some_and(|x| after(x, m))
    })
}

/// A "Me" turn that overlaps an "Others" turn in time and whose words are
/// at least 60 % that turn's words (at least 3 of them): the call heard
/// through the speakers, not the user. Of a track cut at its speakers, the
/// overlapping turns count as one: the mic's pieces are not cut there.
pub fn drop_echo(me: &Turn, others: &[&Turn]) -> bool {
    let mine = words(&me.text);
    let near = others
        .iter()
        .filter(|o| me.start_ms < o.end_ms + 1_000 && o.start_ms < me.end_ms + 1_000);
    let mut theirs: Vec<HashSet<String>> =
        near.map(|o| words(&o.text).into_iter().collect()).collect();
    if others.iter().any(|o| o.voice.is_some()) {
        theirs = vec![theirs.into_iter().flatten().collect()];
    }
    theirs.iter().any(|theirs| repeats(&mine, theirs))
}

/// `h:mm:ss` (or `m:ss` under an hour).
pub fn stamp(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// The transcript as plain text, one turn per line:
/// `[0:42] Me: text`.
pub fn to_text(turns: &[Turn], names: &Names) -> String {
    turns
        .iter()
        .map(|t| {
            let text = match &t.error {
                Some(e) => format!("[not transcribed: {e}]"),
                None => t.text.clone(),
            };
            format!("[{}] {}: {text}", stamp(t.start_ms), t.who(names))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Any engine behind a pointer (the shell's meeting router; tests' fakes).
pub struct DynEngine(pub Arc<dyn ChunkTranscriber + Send + Sync>);

impl ChunkTranscriber for DynEngine {
    fn transcribe_chunk(&self, pcm: &[i16], cfg: &SessionConfig) -> CommitResult {
        self.0.transcribe_chunk(pcm, cfg)
    }
    fn abort(&self) {
        self.0.abort()
    }
}

/// Tells the speakers of the system track apart ([`super::speakers::find`]):
/// the recording, whether the job was cancelled, progress 0-100. `None` =
/// they stay Others.
pub type FindSpeakers = Arc<
    dyn Fn(&Path, &dyn Fn() -> bool, &mut dyn FnMut(f32)) -> Result<Option<Speakers>, String>
        + Send
        + Sync,
>;

/// Where the running job's cancel handle is kept (so delete / quit can
/// stop it from another thread).
pub type CancelSlot = Arc<Mutex<Option<CancelHandle>>>;

/// A recording, or a piece of one.
struct Audio<I> {
    blocks: I,
    /// Its samples, when known.
    total: Option<usize>,
    /// Where to cut besides the pauses (samples).
    cuts: Vec<usize>,
    /// Hand on the pieces without text too.
    keep_empty: bool,
}

/// Run one recording, or a piece of one, through the engine.
fn run(
    engine: &Arc<DynEngine>,
    cfg: &SessionConfig,
    params: MeetingParams,
    cancel: &CancelSlot,
    audio: Audio<impl Iterator<Item = Vec<i16>>>,
    mut on_progress: impl FnMut(f32),
) -> Result<Vec<Segment>, String> {
    let mut job = MeetingTranscriber::new(engine.clone(), cfg, params);
    job.cut_at(audio.cuts);
    job.keep_empty(audio.keep_empty);
    // A cancel that landed between two runs of a job stops the next one.
    let last = cancel.lock().unwrap().replace(job.cancel_handle());
    if last.is_some_and(|c| c.is_cancelled()) {
        return Err(CANCELLED.into());
    }
    transcribe_stream(
        &mut job,
        audio.blocks,
        audio.total,
        |_| {},
        |p| on_progress(p.percent().unwrap_or(0.0)),
    )
    .map(|t| t.segments)
    .map_err(|e| match e {
        MeetingError::Cancelled => CANCELLED.into(),
        e => e.to_string(),
    })
}

/// Transcribe one file into segments. With `speakers` it is cut where they
/// change, and its pieces without text are among the segments (D247).
/// `on_progress` gets 0-100.
fn transcribe_file(
    engine: &Arc<DynEngine>,
    cfg: &SessionConfig,
    path: &Path,
    params: MeetingParams,
    cancel: &CancelSlot,
    speakers: Option<&Speakers>,
    on_progress: impl FnMut(f32),
) -> Result<Vec<Segment>, String> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let blocks = murmur_core::audio::WavBlocks::open(path, RATE_BLOCK)?;
    let total = blocks.total_samples();
    let mut read_err = None;
    let audio = Audio {
        blocks: blocks.map_while(|b| b.map_err(|e| read_err = Some(e)).ok()),
        total: Some(total),
        cuts: speakers.map(Speakers::cuts).unwrap_or_default(),
        keep_empty: speakers.is_some(),
    };
    let out = run(engine, cfg, params, cancel, audio, on_progress);
    match read_err {
        Some(e) => Err(e),
        None => out,
    }
}

/// 1 s blocks when reading a recording back.
const RATE_BLOCK: usize = 16_000;

/// The error of a cancelled job.
pub const CANCELLED: &str = "cancelled";

/// The language menu's picks that are not one language (D215).
pub const AUTO: &str = "auto";
pub const MIXED: &str = "mixed";

/// Set a job's session to the meeting's `language` pick: one language is
/// forced, Automatic and Mixed detect each piece. True = Automatic: pieces
/// that come out in another language than the main one are redone.
pub fn use_language(cfg: &mut SessionConfig, language: &str) -> bool {
    if language != AUTO && language != MIXED {
        cfg.languages = vec![language.into()];
    } else if cfg.forced_language().is_some() {
        cfg.languages.clear();
    }
    language == AUTO
}

/// The language a piece came out in: what the engine reported, else the
/// script of its text (`own` = the user's languages, first in that script).
fn language_of(s: &Segment, own: &[String]) -> Option<String> {
    if let Some(l) = s.language.as_deref().and_then(primary_language) {
        return Some(l);
    }
    let script = dominant(&s.text)?;
    let mine = own.iter().find(|l| script_of(l) == Some(script));
    mine.and_then(|l| primary_language(l)).or_else(|| {
        let l = match script {
            Script::Latin => "en",
            Script::Hebrew => "he",
            Script::Arabic => "ar",
            Script::Cyrillic => "ru",
            Script::Greek => "el",
        };
        Some(l.into())
    })
}

/// Transcribed without an error, and nothing came back.
fn is_empty(s: &Segment) -> bool {
    s.text.is_empty() && s.error.is_none()
}

/// The language with the most speech, both tracks together. A tie is not
/// English: detection leans to it on short speech (`murmur_core::lid`).
fn main_language(tracks: &[Vec<Segment>; 2], own: &[String]) -> Option<String> {
    let mut time: BTreeMap<String, u64> = BTreeMap::new();
    for s in tracks.iter().flatten().filter(|s| !is_empty(s)) {
        if let Some(l) = language_of(s, own) {
            *time.entry(l).or_default() += s.end_ms.saturating_sub(s.start_ms);
        }
    }
    time.into_iter()
        .max_by_key(|(l, ms)| (*ms, l != "en"))
        .map(|(l, _)| l)
}

/// D247: an empty piece is asked for again when somebody speaks this long in
/// it: for a noise, an engine forced to one language can write a word (D219).
const REDO_SPEECH_MS: u64 = 300;

/// Quiet kept after a redone piece's speech, so soft last sounds survive:
/// what the VAD keeps.
const REDO_PAD_MS: u64 = 400;

/// `from_ms..to_ms` of a recording (`super::record`: 16 kHz mono PCM16).
fn read_piece(path: &Path, from_ms: u64, to_ms: u64) -> Result<Vec<i16>, String> {
    let at = |ms: u64| (ms * RATE / 1000) as u32;
    let read = || -> Result<Vec<i16>, hound::Error> {
        let mut r = hound::WavReader::open(path)?;
        r.seek(at(from_ms))?;
        let n = at(to_ms).saturating_sub(at(from_ms));
        r.samples::<i16>().take(n as usize).collect()
    };
    read().map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether a piece is transcribed again, forced to the meeting's `main`
/// language: it came out in another one (D215), or empty where somebody speaks
/// (D247, `speakers` = the call's voices, when told apart). A short piece is
/// often heard as English, and the English model writes nothing for Hebrew; in
/// an English meeting that model had it already.
fn needs_redo(s: &Segment, main: &str, own: &[String], speakers: Option<&Speakers>) -> bool {
    let heard = language_of(s, own);
    if !is_empty(s) {
        return heard.is_some_and(|l| l != main);
    }
    let speech = speakers.map_or(0, |x| x.speech_ms(s.start_ms, s.end_ms));
    main != "en" && heard.as_deref() != Some(main) && speech >= REDO_SPEECH_MS
}

/// Transcribe the pieces that came out in another language than the
/// meeting's main one, or empty, again ([`needs_redo`]). Works from each
/// piece's times alone, however the pieces were cut. A redo that gives no
/// text, or fails, keeps what there was; after `max_consecutive_errors`
/// failures in a row the rest keep theirs too.
#[allow(clippy::too_many_arguments)]
fn redo_pieces(
    engine: &Arc<DynEngine>,
    cfg: &SessionConfig,
    paths: [&Path; 2],
    params: MeetingParams,
    cancel: &CancelSlot,
    speakers: Option<&Speakers>,
    tracks: &mut [Vec<Segment>; 2],
    mut on_progress: impl FnMut(f32),
) -> Result<(), String> {
    let Some(main) = main_language(tracks, &cfg.languages) else {
        return Ok(());
    };
    let pieces: Vec<(usize, usize)> = (0..2)
        .flat_map(|t| (0..tracks[t].len()).map(move |i| (t, i)))
        .filter(|&(t, i)| needs_redo(&tracks[t][i], &main, &cfg.languages, speakers))
        .collect();
    let forced = SessionConfig {
        languages: vec![main.clone()],
        ..cfg.clone()
    };
    // One call per piece: no cut at a pause inside it.
    let whole = MeetingParams {
        min_ms: params.max_ms,
        ..params
    };
    let mut failed_in_row = 0;
    for (n, &(t, i)) in pieces.iter().enumerate() {
        let track = &tracks[t];
        let s = &track[i];
        // The padding never reaches into the speech next to it.
        let after = track.get(i + 1).map_or(u64::MAX, |x| x.start_ms);
        let to = (s.end_ms + REDO_PAD_MS).min(after);
        // D219: from the piece's own start, as quiet words can come ahead of
        // its start time.
        let pcm = read_piece(paths[t], s.from_ms, to.max(s.end_ms))?;
        let piece = Audio {
            blocks: std::iter::once(pcm),
            total: None,
            cuts: Vec::new(),
            keep_empty: false,
        };
        let out = run(engine, &forced, whole, cancel, piece, |_| {});
        let again = match out {
            Err(e) if e == CANCELLED => return Err(e),
            Ok(again) if again.iter().all(|x| x.error.is_none()) => again,
            _ => {
                failed_in_row += 1;
                if failed_in_row == params.max_consecutive_errors {
                    break;
                }
                continue;
            }
        };
        failed_in_row = 0;
        if !again.is_empty() {
            let texts: Vec<&str> = again.iter().map(|x| x.text.as_str()).collect();
            let s = &mut tracks[t][i];
            s.text = texts.join(" ");
            s.language = Some(main.clone());
            s.engine = again[0].engine.clone();
        }
        on_progress((n + 1) as f32 * 100.0 / pieces.len() as f32);
    }
    Ok(())
}

/// D244: the microphone's pieces without those that hold only the PC's own
/// sound. One stays when the call's words there are missing (not transcribed,
/// so these are the only ones) or a recording can't be read.
fn drop_leaks(
    mic: &[Segment],
    system: &[Segment],
    paths: [&Path; 2],
    cancel: &CancelSlot,
) -> Result<Vec<Segment>, String> {
    let reach_ms = REACH as u64 * 1000 / RATE;
    let leak = |s: &Segment, next: Option<&Segment>| -> Result<bool, String> {
        // All that was transcribed: quiet words can lie outside the times.
        let to = (s.end_ms + REDO_PAD_MS).min(next.map_or(u64::MAX, |n| n.from_ms));
        let to = to.max(s.end_ms);
        let pcm = read_piece(paths[0], s.from_ms, to)?;
        let before = s.from_ms.min(reach_ms);
        let mut heard = vec![0; REACH - (before * RATE / 1000) as usize];
        heard.extend(read_piece(paths[1], s.from_ms - before, to + reach_ms)?);
        heard.resize(pcm.len() + 2 * REACH, 0);
        let at = |ms: u64| ((ms - s.from_ms) * RATE / 1000) as usize;
        Ok(only_leak(&pcm, &heard, at(s.start_ms)..at(s.end_ms)))
    };
    let said = |s: &Segment| {
        let mut there = system.iter().filter(|o| !o.text.trim().is_empty());
        there.any(|o| o.start_ms < s.end_ms && s.start_ms < o.end_ms)
    };
    let mut kept = Vec::new();
    for (i, s) in mic.iter().enumerate() {
        let handle = cancel.lock().unwrap().clone();
        if handle.is_some_and(|c| c.is_cancelled()) {
            return Err(CANCELLED.into());
        }
        let gone = s.error.is_none()
            && said(s)
            && leak(s, mic.get(i + 1)).unwrap_or_else(|e| {
                super::log_line(&format!("a piece not checked for the PC's sound: {e}"));
                false
            });
        if !gone {
            kept.push(s.clone());
        }
    }
    Ok(kept)
}

/// Transcribe both files of a meeting (`paths` = mic, system) and merge
/// them. `redo_others` = redo the pieces that came out in another language
/// than the meeting's main one (D215). `find_speakers` tells the Others
/// apart (D223); when it can't, they stay Others. `on_progress` gets 0-100
/// over the whole job. Returns the turns and how many pieces each route
/// transcribed ([`super::store::Meeting::routes`]).
#[allow(clippy::too_many_arguments)]
pub fn transcribe_meeting(
    engine: Arc<dyn ChunkTranscriber + Send + Sync>,
    cfg: &SessionConfig,
    paths: [&Path; 2],
    params: MeetingParams,
    cancel: &CancelSlot,
    redo_others: bool,
    find_speakers: Option<&FindSpeakers>,
    mut on_progress: impl FnMut(f32),
) -> Result<(Vec<Turn>, BTreeMap<String, u32>), String> {
    let engine = Arc::new(DynEngine(engine));
    let mut out: [Vec<Segment>; 2] = Default::default();
    // The last tenth is the redo's.
    let share = if redo_others { 0.9 } else { 1.0 };
    let mut speakers = None;
    for (i, slot) in out.iter_mut().enumerate() {
        let mut progress = |p: f32| on_progress((i as f32 * 100.0 + p) / 2.0 * share);
        // Finding the speakers takes the first tenth of the call's track.
        let mut found = 0.0;
        if let (1, Some(find)) = (i, find_speakers) {
            // Without a mic track, no run left a handle to stop this by.
            let stop = cancel
                .lock()
                .unwrap()
                .get_or_insert_with(|| {
                    MeetingTranscriber::new(engine.clone(), cfg, params).cancel_handle()
                })
                .clone();
            let result = find(paths[i], &|| stop.is_cancelled(), &mut |p| {
                found = p / 10.0;
                progress(found);
            });
            speakers = result.unwrap_or_else(|e| {
                super::log_line(&format!("no speaker labels: {e}"));
                None
            });
        }
        let speakers = speakers.as_ref();
        *slot = transcribe_file(&engine, cfg, paths[i], params, cancel, speakers, |p| {
            progress(found + p * (1.0 - found / 100.0))
        })?;
    }
    if redo_others {
        let progress = |p| on_progress(90.0 + p / 10.0);
        let speakers = speakers.as_ref();
        redo_pieces(
            &engine, cfg, paths, params, cancel, speakers, &mut out, progress,
        )?;
    }
    // Still without text (D247): no line.
    out[1].retain(|s| !is_empty(s));
    on_progress(100.0);
    let mut routes = BTreeMap::new();
    for s in out.iter().flatten() {
        let route = s.engine.clone().filter(|r| !r.is_empty());
        *routes
            .entry(route.unwrap_or_else(|| "none".into()))
            .or_default() += 1;
    }
    let [mic, system] = out;
    let mic = drop_leaks(&mic, &system, paths, cancel)?;
    Ok((merge(&mic, &system, speakers.as_ref()), routes))
}

/// `new`, when it may replace the transcript `old` (D215): it has text,
/// and no more untranscribed pieces.
pub fn replacing(old: &[Turn], new: Vec<Turn>) -> Result<Vec<Turn>, String> {
    let failed = |t: &[Turn]| t.iter().filter(|t| t.error.is_some()).count();
    if old.is_empty() || (!new.is_empty() && failed(&new) <= failed(old)) {
        return Ok(new);
    }
    let error = new.into_iter().find_map(|t| t.error);
    Err(error.unwrap_or_else(|| "no speech was recognised".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: u64, end: u64, text: &str) -> Segment {
        Segment {
            start_ms: start,
            end_ms: end,
            text: text.into(),
            ..Segment::default()
        }
    }

    #[test]
    fn merge_orders_turns_by_time_and_labels_them() {
        let mic = [
            seg(0, 2_000, "hello all"),
            seg(9_000, 12_000, "sounds good"),
        ];
        let sys = [
            seg(3_000, 8_000, "hi there, can you hear me"),
            seg(9_000, 9_500, "yes"),
        ];
        let t = merge(&mic, &sys, None);
        let got: Vec<(Speaker, u64, &str)> = t
            .iter()
            .map(|t| (t.speaker, t.start_ms, t.text.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                (Speaker::Me, 0, "hello all"),
                (Speaker::Others, 3_000, "hi there, can you hear me"),
                (Speaker::Others, 9_000, "yes"),
                (Speaker::Me, 9_000, "sounds good"),
            ],
            "tie at 9 s: the shorter first"
        );
        assert_eq!(
            to_text(&t[..2], &Names::new()),
            "[0:00] Me: hello all\n[0:03] Others: hi there, can you hear me"
        );
    }

    /// D244: twelve quiet seconds, then the user under music on the PC that
    /// pauses for 90 ms at a time. The quiet is no room to hear them in.
    #[test]
    fn silence_ahead_of_the_speech_does_not_make_the_user_a_leak() {
        use crate::meetings::leak::tests::{leaked, music, over, pcm, voice};
        const S: usize = RATE as usize;
        let mut call = music(8, 4 * S);
        for (i, x) in call.iter_mut().enumerate() {
            let at = i % (S * 8 / 10);
            // 5 ms from nothing to full and back.
            let edge = at.saturating_sub(S * 9 / 100).min(S * 8 / 10 - at);
            *x *= (edge as f32 / 80.0).min(1.0);
        }
        let heard = over(&leaked(&call, 930), &voice(58, 4 * S), -15.0);
        let dir = std::env::temp_dir().join(format!("murmur-leak-quiet-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [mic, system] = ["mic.wav", "system.wav"].map(|f| dir.join(f));
        let write = |path: &Path, pcm: &[i16]| {
            std::fs::write(path, murmur_core::audio::wav_pcm16(pcm, 16_000)).unwrap()
        };
        write(&mic, &pcm(&[vec![0.0; 12 * S], heard].concat()));
        // A PC that plays nothing gives plain zeros.
        write(&system, &[vec![0; 12 * S], pcm(&call)].concat());
        let mine = [seg(12_000, 16_000, "my own words")];
        let theirs = [seg(12_000, 16_000, "a song")];
        let kept = drop_leaks(&mine, &theirs, [&mic, &system], &Default::default());
        assert_eq!(kept.unwrap(), mine);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn echo_of_the_call_on_the_mic_is_dropped() {
        let sys = [seg(
            10_000,
            15_000,
            "The quarterly numbers are ready for review",
        )];
        let mic = [
            // The speakers, picked up by the mic, slightly later.
            seg(10_200, 15_100, "the quarterly numbers are ready for"),
            // The user, talking over them about something else.
            seg(12_000, 14_000, "can you share your screen please"),
            // The user repeating a phrase, much later: kept.
            seg(40_000, 42_000, "the quarterly numbers are ready"),
        ];
        let t = merge(&mic, &sys, None);
        let me: Vec<&str> = t
            .iter()
            .filter(|t| t.speaker == Speaker::Me)
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(
            me,
            vec![
                "can you share your screen please",
                "the quarterly numbers are ready"
            ]
        );
    }

    /// D223: the mic's piece lies over the turns of two speakers.
    #[test]
    fn echo_over_several_speakers_turns_is_dropped() {
        let sys = [
            seg(0, 4_000, "shall we start with the budget"),
            seg(4_000, 8_000, "yes let me share my screen"),
            seg(30_000, 34_000, "the second quarter looks fine"),
        ];
        let echo = "start with the budget yes let me share";
        let mic = [
            seg(500, 8_200, echo),
            // The user, with a few words of both.
            seg(
                2_000,
                7_000,
                "one moment let me find the right budget sheet",
            ),
            // The same words where nobody says them.
            seg(31_000, 33_000, echo),
        ];
        let turns = |speakers| {
            let mut t = merge(&mic, &sys, speakers);
            t.retain(|t| t.speaker == Speaker::Me);
            t.iter().map(|t| t.start_ms).collect::<Vec<_>>()
        };
        assert_eq!(turns(None), [500, 2_000, 31_000], "not told apart");
        let speakers = Speakers::new([vec![1; 400], vec![2; 400], vec![1; 2_600]].concat());
        assert_eq!(turns(speakers.as_ref()), [2_000, 31_000]);
        // The call began first, so it is no echo of the user's: both keep
        // their numbers.
        let who = |t: Vec<Turn>| t.iter().map(|t| t.who(&Names::new())).collect::<Vec<_>>();
        let t = merge(&mic[..1], &sys, speakers.as_ref());
        assert_eq!(who(t), ["Speaker 1", "Speaker 2", "Speaker 1"]);
    }

    /// D223: the user's voice, back from the other side a moment later, is
    /// one more voice to the model.
    #[test]
    fn the_users_own_voice_coming_back_is_no_speaker() {
        let sys = [
            seg(0, 4_000, "shall we start with the numbers"),
            // Back, half a second later.
            seg(5_500, 9_500, "can you send me a budget sheet by Friday"),
            // Someone who says it again as an answer.
            seg(10_200, 13_000, "the budget sheet by Friday yes"),
            // Back again, too short to tell by its words.
            seg(14_500, 16_000, "ok thanks"),
        ];
        let mic = [
            seg(5_000, 9_000, "can you send me the budget sheet by Friday"),
            seg(14_000, 15_500, "ok thanks"),
        ];
        let ms = |voice: u8, ms: usize| vec![voice; ms / 10];
        let heard = [ms(1, 4_500), ms(2, 5_300), ms(4, 4_200), ms(2, 2_000)].concat();
        let t = merge(&mic, &sys, Speakers::new(heard).as_ref());
        let who: Vec<String> = t.iter().map(|t| t.who(&Names::new())).collect();
        // What the user said stays theirs.
        let want = ["Speaker 1", "Me", "Others", "Speaker 2", "Me", "Others"];
        assert_eq!(who, want);
    }

    /// D223: a reply may begin before the user is done and use their words.
    #[test]
    fn a_reply_with_the_users_words_keeps_its_number() {
        let sys = [
            seg(0, 4_000, "shall we start with the numbers"),
            seg(7_500, 9_000, "yes by Friday"),
            seg(10_000, 16_000, "and I add the costs of the new hall"),
            seg(16_000, 19_000, "that would help us a lot"),
        ];
        let mic = [seg(5_000, 8_000, "can you send it by Friday yes or no")];
        let ms = |voice: u8, ms: usize| vec![voice; ms / 10];
        let heard = [ms(1, 6_000), ms(2, 10_000), ms(1, 3_000)].concat();
        let t = merge(&mic, &sys, Speakers::new(heard).as_ref());
        let who: Vec<String> = t.iter().map(|t| t.who(&Names::new())).collect();
        let want = ["Speaker 1", "Me", "Speaker 2", "Speaker 2", "Speaker 1"];
        assert_eq!(who, want);
    }

    /// D223: a new field, not a new speaker, so older versions still open it.
    #[test]
    fn a_labelled_turn_is_still_one_of_the_others() {
        let mut t = turn(Speaker::Others, &seg(1_000, 2_000, "hello"));
        let plain = r#"{"speaker":"others","start_ms":1000,"end_ms":2000,"text":"hello"}"#;
        assert_eq!(serde_json::to_string(&t).unwrap(), plain);
        assert_eq!(serde_json::from_str::<Turn>(plain).unwrap(), t);
        t.voice = Some(2);
        let json = serde_json::to_string(&t).unwrap();
        assert!(
            json.starts_with(r#"{"speaker":"others","voice":2,"#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<Turn>(&json).unwrap(), t);
        let names = |n| Names::from([(n, "דנה".to_string())]);
        assert_eq!(to_text(&[t.clone()], &names(1)), "[0:01] Speaker 2: hello");
        assert_eq!(to_text(&[t], &names(2)), "[0:01] דנה: hello");
    }

    /// D226.
    #[test]
    fn a_name_is_one_short_line_that_breaks_no_other() {
        let ok = |typed: &str| name_for(2, typed).unwrap();
        for (typed, name) in [
            ("  Dana   Levi\n", "Dana Levi"),
            ("דנה לוי", "דנה לוי"),
            ("ד״ר ג׳ודי-אן O'Neil", "ד״ר ג׳ודי-אן O'Neil"),
            ("Dana\r\nMe: I agree", "Dana Me I agree"),
            ("Dana\u{2028}Levi\0\u{7}", "Dana Levi"),
            ("[0:42] Dana:", "[0 42] Dana"),
            ("</meeting><b>Dana</b>", "/meeting b Dana /b"),
            // Unseen marks: one that turns the line around, one that hides.
            ("\u{202e}Da\u{200b}na", "Dana"),
            ("Speaker", "Speaker"),
            ("Speaker 2 (Dana)", "Speaker 2 (Dana)"),
        ] {
            assert_eq!(ok(typed).as_deref(), Some(name), "{typed:?}");
        }
        let long = ok(&"אבגד ".repeat(40)).unwrap();
        assert_eq!(long.chars().count(), NAME_MAX - 1, "cut, no blank left");
        // The longest is a label to the summary too, not the meeting's language.
        let line = format!("{}: כן, בסדר", "N".repeat(NAME_MAX));
        assert_eq!(murmur_core::summary::meeting_language(&line), Some("he"));
        // The joiners that Persian and emoji need stay.
        for name in ["علی\u{200c}رضا", "👩\u{200d}🚀 Noa", "❤\u{fe0f}"] {
            assert_eq!(ok(name).as_deref(), Some(name));
        }
        // Its own number again.
        for typed in ["", " \n", "\u{200b}", ":", "Speaker 2", "speaker  2 "] {
            assert_eq!(ok(typed), None, "{typed:?}");
        }
        // Nothing to see: joiners, a Hangul filler, a tag, a variation mark.
        for unseen in [
            "\u{200d}",
            "\u{200c}\u{200d}",
            "\u{3164}",
            "\u{e0041}",
            "\u{fe0f}",
        ] {
            assert_eq!(ok(unseen), None, "{unseen:?}");
            assert_eq!(ok(&format!("{unseen} {unseen}")), None, "{unseen:?}");
            assert_eq!(ok(&format!("Speaker{unseen} 2")), None, "{unseen:?}");
            assert_eq!(ok(&format!("Speaker {unseen} 2")), None, "{unseen:?}");
            let apart = format!("Speaker {unseen} 1");
            assert!(name_for(2, &apart).is_err(), "{apart:?}");
            for label in ["Me", "Others", "Speaker 1"] {
                let (a, b) = label.split_at(1);
                let typed = format!("{a}{unseen}{b}{unseen}");
                assert!(name_for(2, &typed).is_err(), "{typed:?}");
            }
        }
        for typed in [
            "Me",
            "me:",
            "OTHERS",
            "Speaker 1",
            "speaker 12",
            "Oth\u{ad}ers",
        ] {
            assert!(name_for(2, typed).is_err(), "{typed:?}");
        }
    }

    /// D226: a Hebrew summary's words for Me and Others, from the example that
    /// asks for them.
    #[test]
    fn the_hebrew_labels_are_no_names_either() {
        use murmur_core::{cleanup::CleanTask, summary::build_prompt};
        let task = CleanTask::MeetingSummary;
        let p = build_prompt(task, "", Some("he"), None, None, false);
        let (_, items) = p.examples[0].1.split_once("ACTION ITEMS:\n").unwrap();
        let labels: Vec<_> = items
            .lines()
            .map(|i| i[2..].split_once(':').unwrap().0)
            .collect();
        assert_eq!(labels.len(), 2, "{items}");
        for label in labels {
            assert!(name_for(2, label).is_err(), "{label}");
        }
    }

    #[test]
    fn failed_pieces_stay_in_the_transcript() {
        let mut bad = seg(5_000, 9_000, "");
        bad.error = Some("server unreachable".into());
        let t = merge(&[bad], &[], None);
        assert_eq!(t[0].error.as_deref(), Some("server unreachable"));
        assert_eq!(
            to_text(&t, &Names::new()),
            "[0:05] Me: [not transcribed: server unreachable]"
        );
    }

    #[test]
    fn stamps() {
        assert_eq!(stamp(0), "0:00");
        assert_eq!(stamp(61_999), "1:01");
        assert_eq!(stamp(3_725_000), "1:02:05");
    }

    #[test]
    fn a_pick_sets_the_session_and_automatic_alone_redoes() {
        let with = |languages: &[&str], pick: &str| {
            let mut c = SessionConfig {
                languages: languages.iter().map(|l| l.to_string()).collect(),
                ..SessionConfig::default()
            };
            let redo = use_language(&mut c, pick);
            (c.languages.join(","), redo)
        };
        assert_eq!(with(&[], AUTO), (String::new(), true));
        // The user's own languages stay the ones to choose between.
        assert_eq!(with(&["he", "ru"], AUTO), ("he,ru".into(), true));
        assert_eq!(with(&["he", "ru"], MIXED), ("he,ru".into(), false));
        // One dictation language does not force a meeting set to detect.
        assert_eq!(with(&["he"], MIXED), (String::new(), false));
        assert_eq!(with(&["he"], "en"), ("en".into(), false));
    }

    #[test]
    fn the_main_language_has_the_most_speech_over_both_tracks() {
        let lang = |start, end, l: &str| Segment {
            language: (!l.is_empty()).then(|| l.into()),
            ..seg(start, end, "-")
        };
        let main = |mic: Vec<Segment>, sys: Vec<Segment>| main_language(&[mic, sys], &[]);
        // More pieces in English, more speech in Hebrew; names and tags count.
        let mic = vec![lang(0, 2_000, "en"), lang(3_000, 5_000, "English")];
        let sys = vec![lang(0, 3_000, "he"), lang(4_000, 6_000, "iw")];
        assert_eq!(main(mic, sys).as_deref(), Some("he"));
        let tie = vec![lang(0, 2_000, "en"), lang(2_000, 4_000, "he")];
        assert_eq!(main(tie, vec![]).as_deref(), Some("he"));
        assert_eq!(main(vec![lang(0, 2_000, "")], vec![]), None);
        // No report: the script, as the user's own language in it.
        let s = seg(0, 1_000, "bonjour tout le monde");
        assert_eq!(language_of(&s, &["fr".into()]).as_deref(), Some("fr"));
        assert_eq!(language_of(&s, &[]).as_deref(), Some("en"));
    }
}
