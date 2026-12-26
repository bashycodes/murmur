//! Speaker 1, 2, 3 on a meeting's Others track (D223), from what the
//! speaker-label model heard ([`speaker_model`]).
//!
//! The track is cut where the speaker changes ([`Speakers::cuts`]), so a
//! transcribed piece has one speaker, and each piece gets the voice that
//! speaks in it ([`Speakers::label`]). The microphone's track is never
//! listened to: it is always Me.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use murmur_router::meeting::Segment;

use super::record::RATE;
use crate::model_download::{entry, SPEAKERS_ID};
use crate::speaker_model::{self, Listen, FRAME_MS, VOICES};

/// A change of speaker with less speech than this (10 ms frames) goes with
/// the speech next to it. Quick replies in an argument are 0.6-0.7 s (D247);
/// every shorter "yes" would otherwise be a request of its own.
const MIN_TURN: usize = 50;

/// The voices of a track with more than one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Speakers {
    /// Per 10 ms, bit n = voice n speaks.
    frames: Vec<u8>,
    /// Voices with a turn of their own, as bits.
    own: u8,
    cuts_ms: Vec<u64>,
}

/// One voice from its first to its last frame there.
struct Stretch {
    voice: usize,
    start: usize,
    end: usize,
    /// Frames it speaks in.
    speech: usize,
}

/// Split the track of `frames` where the voice changes.
fn stretches(frames: &[u8]) -> Vec<Stretch> {
    // Two at once: the one who goes on longer has the floor.
    let mut floor = vec![(0, 0); frames.len()];
    for voice in 0..VOICES {
        let mut at = 0;
        for run in frames.chunk_by(|a, b| (a >> voice) & 1 == (b >> voice) & 1) {
            let speaks = (run[0] >> voice) & 1 == 1;
            for f in &mut floor[at..at + run.len()] {
                if speaks && run.len() > f.0 {
                    *f = (run.len(), voice);
                }
            }
            at += run.len();
        }
    }
    let mut all: Vec<Stretch> = Vec::new();
    for (i, &(_, voice)) in floor.iter().enumerate().filter(|(_, f)| f.0 > 0) {
        match all.last_mut().filter(|s| s.voice == voice) {
            Some(s) => {
                s.end = i + 1;
                s.speech += 1;
            }
            None => all.push(Stretch {
                voice,
                start: i,
                end: i + 1,
                speech: 1,
            }),
        }
    }
    let shortest = |all: &[Stretch]| {
        let short = all.iter().enumerate().filter(|(_, s)| s.speech < MIN_TURN);
        short.min_by_key(|(_, s)| s.speech).map(|(i, _)| i)
    };
    while let Some(i) = shortest(&all).filter(|_| all.len() > 1) {
        let gone = all.remove(i);
        if i > 0 && all.get(i).is_some_and(|s| s.voice == all[i - 1].voice) {
            // Someone went on through it.
            let rest = all.remove(i);
            all[i - 1].end = rest.end;
            all[i - 1].speech += rest.speech;
        } else if i == all.len() || i > 0 && gone.start - all[i - 1].end <= all[i].start - gone.end
        {
            all[i - 1].end = gone.end;
        } else {
            all[i].start = gone.start;
        }
    }
    all
}

impl Speakers {
    /// `None` = no two voices to name: nothing is cut, and the track stays
    /// Others. A piece between two cuts can have no clear voice, so the
    /// labels are tried on those first.
    pub fn new(frames: Vec<u8>) -> Option<Speakers> {
        let turns = stretches(&frames);
        let own = turns.iter().fold(0, |all, s| all | 1 << s.voice);
        // Between the two, in the silence if there is one.
        let cut = |w: &[Stretch]| (w[0].end + w[1].start) as u64 / 2 * FRAME_MS;
        let cuts_ms: Vec<u64> = turns.windows(2).map(cut).collect();
        let end = frames.len() as u64 * FRAME_MS;
        let s = Speakers {
            frames,
            own,
            cuts_ms,
        };
        let starts = std::iter::once(&0).chain(&s.cuts_ms);
        let pieces = starts.zip(s.cuts_ms.iter().chain([&end]));
        let named = pieces.filter_map(|(a, b)| s.voice(*a, *b));
        let named = named.fold(0u8, |all, v| all | 1 << v);
        (named.count_ones() > 1).then_some(s)
    }

    /// Where the speaker changes, in samples.
    pub fn cuts(&self) -> Vec<usize> {
        let at = |ms: &u64| (ms * RATE / 1000) as usize;
        self.cuts_ms.iter().map(at).collect()
    }

    /// The speaker of each piece, numbered by who speaks first. A piece no
    /// voice clearly has (half of its speech, and more than any other) gets
    /// none, and nobody gets one if that leaves a single speaker.
    pub fn label<'a>(&self, pieces: impl IntoIterator<Item = &'a Segment>) -> Vec<Option<u8>> {
        let mut order: Vec<usize> = Vec::new();
        let labels: Vec<Option<u8>> = pieces
            .into_iter()
            .map(|p| {
                let voice = self.voice(p.start_ms, p.end_ms)?;
                if !order.contains(&voice) {
                    order.push(voice);
                }
                let at = order.iter().position(|v| *v == voice)?;
                Some(at as u8 + 1)
            })
            .collect();
        if order.len() < 2 {
            return vec![None; labels.len()];
        }
        labels
    }

    /// Which pieces are the user's own voice, come back from someone's
    /// loudspeaker; `back` = those that repeat the user's words. Decided per
    /// voice, by most of its speech: a person's reply can repeat the user,
    /// and an echoed "ok thanks" is too short to tell. A piece without a
    /// clear voice is on its own.
    pub fn echoes(&self, pieces: &[Segment], back: &[bool]) -> Vec<bool> {
        let voice = |p: &Segment| self.voice(p.start_ms, p.end_ms);
        let voices: Vec<Option<usize>> = pieces.iter().map(voice).collect();
        // Per voice, the frames that came back less those that did not.
        let mut most = [0i64; VOICES];
        for ((p, voice), back) in pieces.iter().zip(&voices).zip(back) {
            if let Some(v) = *voice {
                let span = self.span(p.start_ms, p.end_ms);
                let speech = span.iter().filter(|f| *f >> v & 1 == 1).count() as i64;
                most[v] += if *back { speech } else { -speech };
            }
        }
        let own = voices.iter().zip(back);
        own.map(|(v, back)| v.map_or(*back, |v| most[v] > 0))
            .collect()
    }

    /// How long anyone speaks in this time.
    pub fn speech_ms(&self, start_ms: u64, end_ms: u64) -> u64 {
        let span = self.span(start_ms, end_ms);
        span.iter().filter(|f| **f != 0).count() as u64 * FRAME_MS
    }

    fn span(&self, start_ms: u64, end_ms: u64) -> &[u8] {
        let at = |ms: u64| ((ms / FRAME_MS) as usize).min(self.frames.len());
        self.frames.get(at(start_ms)..at(end_ms)).unwrap_or(&[])
    }

    fn voice(&self, start_ms: u64, end_ms: u64) -> Option<usize> {
        let span = self.span(start_ms, end_ms);
        let speech = span.iter().filter(|f| **f != 0).count();
        let time = |v: usize| span.iter().filter(|f| *f >> v & 1 == 1).count();
        let mut most: Vec<(usize, usize)> = (0..VOICES).map(|v| (time(v), v)).collect();
        most.sort_unstable();
        let [.., (second, _), (first, voice)] = most[..] else {
            return None;
        };
        let clear = first > second && first * 2 >= speech;
        (clear && self.own >> voice & 1 == 1).then_some(voice)
    }
}

/// Who speaks on the recording `wav`; `None` = the model is not on this PC,
/// or fewer than two voices. No audio is listened to while `busy` (a
/// dictation) is set; `stop` = the job was cancelled.
pub fn find(
    models_dir: &Path,
    wav: &Path,
    busy: &AtomicBool,
    stop: &dyn Fn() -> bool,
    on_progress: &mut dyn FnMut(f32),
) -> Result<Option<Speakers>, String> {
    let model = entry(SPEAKERS_ID).filter(|e| e.installed(models_dir));
    let Some(model) = model.filter(|_| wav.is_file()) else {
        return Ok(None);
    };
    let blocks = murmur_core::audio::WavBlocks::open(wav, RATE as usize)?;
    let samples = blocks.total_samples();
    let job = Listen {
        cmd: speaker_model::command()?,
        model: &model.dest_path(models_dir),
        samples,
        limit: speaker_model::time_limit(samples),
        busy,
    };
    let frames = job.run(blocks.map_while(Result::ok), stop, on_progress)?;
    Ok(Speakers::new(frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(voices as bits, ms)` one after the other.
    fn track(parts: &[(u8, usize)]) -> Vec<u8> {
        let part = |&(voices, ms): &(u8, usize)| vec![voices; ms / 10];
        parts.iter().flat_map(part).collect()
    }

    fn piece(start_ms: u64, end_ms: u64) -> Segment {
        Segment {
            start_ms,
            end_ms,
            ..Segment::default()
        }
    }

    const A: u8 = 1 << 3;
    const B: u8 = 1 << 1;
    const C: u8 = 1 << 6;

    #[test]
    fn the_track_is_cut_where_the_speaker_changes() {
        let t = track(&[(0, 500), (A, 4_000), (0, 1_000), (B, 3_000), (A, 2_000)]);
        let s = Speakers::new(t).unwrap();
        // In the middle of the silence, or where one takes over.
        assert_eq!(s.cuts_ms, [5_000, 8_500]);
        assert_eq!(s.cuts(), [80_000, 136_000]);
    }

    #[test]
    fn a_returning_speaker_keeps_the_number_and_the_first_to_speak_is_1() {
        let s = Speakers::new(track(&[(A, 3_000), (B, 3_000), (C, 3_000), (A, 3_000)])).unwrap();
        let pieces: Vec<Segment> = (0..4).map(|n| piece(n * 3_000, (n + 1) * 3_000)).collect();
        assert_eq!(s.label(&pieces), [Some(1), Some(2), Some(3), Some(1)]);
        // A voice whose words came out as nothing leaves no gap.
        let heard = [piece(0, 3_000), piece(6_000, 9_000)];
        assert_eq!(s.label(&heard), [Some(1), Some(2)]);
    }

    #[test]
    fn one_voice_is_not_told_apart_and_nothing_is_cut() {
        for t in [
            track(&[]),
            track(&[(0, 9_000)]),
            track(&[(A, 9_000), (0, 5_000), (A, 9_000)]),
            // Someone says yes now and then.
            track(&[(A, 9_000), (B, 300), (A, 9_000), (0, 900), (B, 450)]),
        ] {
            assert_eq!(Speakers::new(t), None);
        }
        // Two at once all the time B speaks, so B is nowhere clear.
        let t = track(&[
            (A, 6_000),
            (A | B, 3_000),
            (B, 200),
            (A | B, 2_000),
            (A, 450),
        ]);
        assert_eq!(stretches(&t).len(), 2);
        assert_eq!(Speakers::new(t), None);
        // Two voices, but only one of them has words.
        let s = Speakers::new(track(&[(A, 3_000), (B, 3_000)])).unwrap();
        assert_eq!(s.label(&[piece(0, 1_000), piece(1_000, 2_900)]), [None; 2]);
    }

    #[test]
    fn a_change_under_half_a_second_goes_with_the_speech_next_to_it() {
        // B says yes while A talks, C a word right before B's turn.
        let t = [
            (A, 3_000),
            (B, 490),
            (A, 3_010),
            (0, 2_000),
            (C, 400),
            (B, 5_000),
        ];
        let s = Speakers::new(track(&t)).unwrap();
        assert_eq!(s.cuts_ms, [7_500]);
        // Alone it would be a piece of C's, who has no turn.
        let pieces = [piece(0, 6_500), piece(8_500, 8_900), piece(8_900, 13_900)];
        assert_eq!(s.label(&pieces), [Some(1), None, Some(2)]);
        // Short turns of one voice with only yeses between them are one.
        let t = track(&[(A, 400), (B, 200), (A, 400), (B, 2_000)]);
        assert_eq!(Speakers::new(t).unwrap().cuts_ms, [1_000]);
    }

    /// D247: a question and its quick answer are two people's.
    #[test]
    fn a_quick_reply_keeps_its_speaker() {
        for reply in [500, 600] {
            let t = [(A, 3_000), (B, reply), (A, 3_000)];
            let s = Speakers::new(track(&t)).unwrap();
            let back = 3_000 + reply as u64;
            assert_eq!(s.cuts_ms, [3_000, back]);
            let pieces = [
                piece(0, 3_000),
                piece(3_000, back),
                piece(back, back + 3_000),
            ];
            assert_eq!(s.label(&pieces), [Some(1), Some(2), Some(1)]);
        }
        let t = [(A, 3_000), (B, 490), (A, 3_000)];
        assert_eq!(Speakers::new(track(&t)), None);
    }

    #[test]
    fn who_goes_on_longer_has_the_floor_and_an_unclear_piece_stays_others() {
        // B talks over A for 2 s, then the two talk at once for 4 s.
        let t = [(A, 3_000), (A | B, 2_000), (A, 1_000), (B, 3_000)];
        let s = Speakers::new(track(&t)).unwrap();
        assert_eq!(s.cuts_ms, [6_000]);
        let t = [(A, 3_000), (B, 3_000), (A | B, 4_000), (C, 3_000)];
        let s = Speakers::new(track(&t)).unwrap();
        let pieces = [
            piece(0, 3_000),
            piece(3_000, 6_000),
            // Both, and nobody enough.
            piece(6_000, 10_000),
            piece(2_000, 11_500),
            // No speech at all, or past the end.
            piece(13_000, 14_000),
        ];
        let labels = s.label(&pieces);
        assert_eq!(labels[..3], [Some(1), Some(2), None]);
        assert_eq!(labels[4], None);
        assert_eq!(s.voice(2_000, 11_500), Some(1), "7 of 9.5 s are B's");
        assert_eq!(Speakers::new(track(&[(A, 450), (B, 450), (C, 450)])), None);
    }
}
