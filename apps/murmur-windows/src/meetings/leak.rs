//! D244: is a "Me" piece only the PC's own sound, heard by the microphone?
//!
//! Such a piece is a delayed, filtered copy of the system track, so the
//! system track predicts it: per second and frequency, a short filter is
//! fitted from one to the other. What the filter can't explain is somebody
//! in the room, also a quiet voice in the gaps of a loud one. Where the PC
//! leaves no gaps (music), nobody could be told from it, so the piece stays.
//! Every doubt keeps it: losing the user's words is worse than a stray line.

// Matrices and spectra are walked by index, as in the formulas.
#![allow(clippy::needless_range_loop)]

use std::f32::consts::PI;
use std::ops::Range;

use super::record::RATE;

/// How far the two tracks may lie apart either way (samples, 500 ms).
pub const REACH: usize = RATE as usize / 2;
/// One frame: 32 ms, every 16 ms.
const FRAME: usize = 512;
const HOP: usize = FRAME / 2;
/// The delay is looked for in windows of 2 s.
const WINDOW: usize = 2 * RATE as usize;
/// Frames per fitted filter (1 s): a noise suppressor's gain keeps changing.
const FIT: usize = 64;
/// The filter's taps, in frames: one early, two late.
const TAPS: usize = 3;
/// Bin edges of 24 bands, 150 Hz to 7 kHz, equally wide to the ear.
const BANDS: [usize; 25] = [
    5, 7, 10, 13, 17, 21, 25, 29, 34, 40, 46, 52, 59, 67, 76, 85, 96, 107, 120, 133, 148, 165, 183,
    202, 224,
];
/// A band this far (30 dB) under the piece's usual loudest one is noise.
const FLOOR: f32 = 1e-3;
/// Unexplained: twice the power the filter gives, in this many bands at once.
const UNEXPLAINED: f32 = 2.0;
const UNEXPLAINED_BANDS: usize = 3;
/// That many such frames (96 ms) are speech.
const SPEECH_FRAMES: usize = 6;
/// A gap: a frame in which this many bands of the PC's sound are under the
/// floor. A quiet user is only heard in those, so over three fifths of the
/// speech's frames must be gaps, and one in every second ([`FIT`]).
const GAP_BANDS: usize = 18;
/// The filter must explain three quarters of the sound (leaks: 88 % up).
const EXPLAINED: f32 = 4.0;
/// Shorter pieces (0.5 s) fit any filter.
const MIN_FRAMES: usize = 32;
/// The room's reverb comes after the leak: this much more sound behind the
/// delay than ahead of it (leaks: 3.6 up). Ahead of it, the system track is
/// the copy: the user, back from a loudspeaker on the other side.
const REVERB: f32 = 2.0;

type Complex = (f32, f32);

fn mul(a: Complex, b: Complex) -> Complex {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

/// `a` times the conjugate of `b`.
fn mul_conj(a: Complex, b: Complex) -> Complex {
    mul(a, (b.0, -b.1))
}

fn power(a: Complex) -> f32 {
    a.0 * a.0 + a.1 * a.1
}

/// Forward FFT in place; the length is a power of two.
struct Fft(Vec<Complex>);

impl Fft {
    fn new(len: usize) -> Fft {
        let turn = |k: usize| (-2.0 * PI * k as f32 / len as f32).sin_cos();
        Fft((0..len / 2).map(turn).map(|(s, c)| (c, s)).collect())
    }

    fn run(&self, x: &mut [Complex]) {
        let n = x.len();
        for i in 1..n {
            let j = i.reverse_bits() >> (n.leading_zeros() + 1);
            if i < j {
                x.swap(i, j);
            }
        }
        let mut half = 1;
        while half < n {
            for block in x.chunks_exact_mut(2 * half) {
                let (a, b) = block.split_at_mut(half);
                let turns = self.0.iter().step_by(n / 2 / half);
                for ((a, b), w) in a.iter_mut().zip(b).zip(turns) {
                    let t = mul(*b, *w);
                    *b = (a.0 - t.0, a.1 - t.1);
                    *a = (a.0 + t.0, a.1 + t.1);
                }
            }
            half *= 2;
        }
    }

    /// The spectra of two real signals, packed as `(mic, system)`, at bin `k`.
    fn pair(x: &[Complex], k: usize) -> (Complex, Complex) {
        let (a, b) = (x[k], x[(x.len() - k) % x.len()]);
        let mic = ((a.0 + b.0) / 2.0, (a.1 - b.1) / 2.0);
        let system = ((a.1 + b.1) / 2.0, (b.0 - a.0) / 2.0);
        (mic, system)
    }
}

/// How much later than on the system track (offset by [`REACH`]) the sound is
/// on the microphone's, by the phases alone; `None` = nothing to compare, or
/// no reverb behind it.
fn delay(mic: &[f32], system: &[f32]) -> Option<usize> {
    let len = 2 * WINDOW.next_power_of_two();
    let fft = Fft::new(len);
    let mut sum = vec![(0.0, 0.0); len];
    let mut buf = Vec::with_capacity(len);
    for (m, s) in mic.chunks(WINDOW).zip(system[REACH..].chunks(WINDOW)) {
        let silent = |x: &[f32]| x.iter().all(|v| *v == 0.0);
        if silent(m) || silent(s) {
            continue;
        }
        buf.clear();
        buf.extend(m.iter().copied().zip(s.iter().copied()));
        buf.resize(len, (0.0, 0.0));
        fft.run(&mut buf);
        for (k, sum) in sum.iter_mut().enumerate() {
            let (m, s) = Fft::pair(&buf, k);
            // Conjugated, so that the forward FFT brings the lags back.
            let x = mul_conj(s, m);
            let size = power(x).sqrt() + 1e-9;
            *sum = (sum.0 + x.0 / size, sum.1 + x.1 / size);
        }
    }
    fft.run(&mut sum);
    let at = |lag: isize| sum[lag.rem_euclid(len as isize) as usize].0.powi(2);
    let reach = REACH as isize;
    let peak = (-reach..=reach).max_by(|a, b| at(*a).total_cmp(&at(*b)))?;
    // 1 to 10 ms around it.
    let after: f32 = (16..160).map(|d| at(peak + d)).sum();
    let before: f32 = (16..160).map(|d| at(peak - d)).sum();
    (after > REVERB * before).then_some((peak + reach) as usize)
}

/// Solve `g` h = `r` (Hermitian, positive).
fn solve(mut g: [[Complex; TAPS]; TAPS], mut r: [Complex; TAPS]) -> [Complex; TAPS] {
    let less = |a: Complex, b: Complex| (a.0 - b.0, a.1 - b.1);
    for i in 0..TAPS {
        let top = g[i];
        for j in i + 1..TAPS {
            let f = (g[j][i].0 / top[i].0, g[j][i].1 / top[i].0);
            for k in i..TAPS {
                g[j][k] = less(g[j][k], mul(f, top[k]));
            }
            r[j] = less(r[j], mul(f, r[i]));
        }
    }
    for i in (0..TAPS).rev() {
        for k in i + 1..TAPS {
            r[i] = less(r[i], mul(g[i][k], r[k]));
        }
        r[i] = (r[i].0 / g[i][i].0, r[i].1 / g[i][i].0);
    }
    r
}

/// Power per band.
type Bands = [f32; BANDS.len() - 1];

/// Per frame, the bands of the microphone, of what the system track explains
/// of it, and of the rest. Twice, with the filters fitted half a second apart:
/// a step in the gain spoils only one of them.
fn explain(mic: &[f32], system: &[f32]) -> [Vec<[Bands; 3]>; 2] {
    let fft = Fft::new(FRAME);
    let window = |i: usize| 0.5 - 0.5 * (2.0 * PI * i as f32 / FRAME as f32).cos();
    let window: Vec<f32> = (0..FRAME).map(window).collect();
    let mut buf = vec![(0.0, 0.0); FRAME];
    let frames = mic.windows(FRAME).zip(system.windows(FRAME)).step_by(HOP);
    let spectra: Vec<Spectra> = frames
        .map(|(m, s)| {
            for (i, x) in buf.iter_mut().enumerate() {
                *x = (m[i] * window[i], s[i] * window[i]);
            }
            fft.run(&mut buf);
            std::array::from_fn(|k| Fft::pair(&buf, BANDS[0] + k))
        })
        .collect();
    [0, FIT / 2].map(|early| fit(&spectra, early))
}

/// Both tracks' spectra in one frame.
const BINS: usize = BANDS[BANDS.len() - 1] - BANDS[0];
type Spectra = [(Complex, Complex); BINS];

/// One filter per [`FIT`] frames and bin, the first ending `early` sooner.
fn fit(spectra: &[Spectra], early: usize) -> Vec<[Bands; 3]> {
    let mut out = vec![[[0.0; BANDS.len() - 1]; 3]; spectra.len()];
    let add = |to: &mut Complex, x: Complex| *to = (to.0 + x.0, to.1 + x.1);
    // The frames of the system track that one of the microphone's is made of.
    let taps = |t: usize, k: usize| -> [Complex; TAPS] {
        let at = |i: usize| (t + 1).checked_sub(i).and_then(|t| spectra.get(t));
        std::array::from_fn(|i| at(i).map_or((0.0, 0.0), |f| f[k].1))
    };
    let mut start = 0;
    while start < spectra.len() {
        let mut end = start + FIT - if start == 0 { early } else { 0 };
        // The last one takes what is left with it.
        if end + FIT / 2 > spectra.len() {
            end = spectra.len();
        }
        let mut band = 0;
        for k in 0..BINS {
            if BANDS[0] + k == BANDS[band + 1] {
                band += 1;
            }
            let mut g = [[(0.0, 0.0); TAPS]; TAPS];
            let mut r = [(0.0, 0.0); TAPS];
            for t in start..end {
                let y = taps(t, k);
                for i in 0..TAPS {
                    for j in 0..TAPS {
                        add(&mut g[i][j], mul_conj(y[j], y[i]));
                    }
                    add(&mut r[i], mul_conj(spectra[t][k].0, y[i]));
                }
            }
            let mean = (0..TAPS).map(|i| g[i][i].0).sum::<f32>() / TAPS as f32;
            for (i, row) in g.iter_mut().enumerate() {
                row[i].0 += mean * 1e-3 + 1e-9;
            }
            let h = solve(g, r);
            let width = (BANDS[band + 1] - BANDS[band]) as f32;
            for t in start..end {
                let mut heard = (0.0, 0.0);
                for (h, y) in h.iter().zip(taps(t, k)) {
                    add(&mut heard, mul(*h, y));
                }
                let m = spectra[t][k].0;
                let rest = (m.0 - heard.0, m.1 - heard.1);
                for (out, x) in out[t].iter_mut().zip([m, heard, rest]) {
                    out[band] += power(x) / width;
                }
            }
        }
        start = end;
    }
    out
}

/// `mic` is nothing but the system track, heard through the loudspeakers.
/// `system` = the same time with [`REACH`] more at both ends; `speech` = the
/// samples of `mic` without the silence around them.
pub fn only_leak(mic: &[i16], system: &[i16], speech: Range<usize>) -> bool {
    unexplained(mic, system, speech).is_some_and(|frames| frames < SPEECH_FRAMES)
}

/// Frames of `mic` with a sound that the system track doesn't explain;
/// `None` = it explains too little, or leaves too few gaps, to say.
fn unexplained(mic: &[i16], system: &[i16], speech: Range<usize>) -> Option<usize> {
    if mic.len() < FRAME + (MIN_FRAMES - 1) * HOP || system.len() != mic.len() + 2 * REACH {
        return None;
    }
    let float = |x: &[i16]| -> Vec<f32> { x.iter().map(|s| *s as f32 / 32768.0).collect() };
    let (mic, system) = (float(mic), float(system));
    let late = delay(&mic, &system)?;
    let fits = explain(&mic, &system[2 * REACH - late..]);
    let total = |part: usize| fits[0].iter().flat_map(|f| f[part]).sum::<f32>();
    if total(0) < EXPLAINED * total(2) {
        return None;
    }
    let loudest = |f: &[Bands; 3]| f[0].iter().copied().fold(0.0, f32::max);
    // Weighted by itself, so silence around the speech doesn't lower it.
    let loud = |power: i32| fits[0].iter().map(|f| loudest(f).powi(power)).sum::<f32>();
    let floor = loud(2) / loud(1) * FLOOR;
    // What a sound must exceed to be somebody else's.
    let limit = |frames: &[[Bands; 3]], t: usize, b: usize| {
        // The frame's own window blurs a sound into its neighbours.
        let near = |t: usize| frames.get(t).map_or(0.0, |f| f[1][b] * 0.7);
        let heard = near(t + 1).max(near(t.wrapping_sub(1)));
        UNEXPLAINED * heard.max(frames[t][1][b])
    };
    // The bands that pass `test`, in both fits.
    let bands = |test: &dyn Fn(&[[Bands; 3]], usize) -> bool| {
        let count = |f: &Vec<_>| (0..BANDS.len() - 1).filter(|&b| test(f, b)).count();
        fits.iter().map(count).min().unwrap_or(0)
    };
    let count = fits[0].len();
    let gap = |t: &usize| bands(&|f, b| limit(f, *t, b) < floor) >= GAP_BANDS;
    let gaps: Vec<usize> = (0..count).filter(gap).collect();
    let ends = [&[0], &gaps[..], &[count]].concat();
    // Silence ahead of the speech would make up for a PC that never pauses.
    let speech = speech.start / HOP..count.min(speech.end / HOP);
    let within = gaps.iter().filter(|t| speech.contains(t)).count();
    if within * 5 <= speech.len() * 3 || ends.windows(2).any(|w| w[1] - w[0] > FIT) {
        return None;
    }
    let strange = |t: &usize| {
        let more = |f: &[[Bands; 3]], b: usize| f[*t][2][b] > limit(f, *t, b).max(floor);
        bands(&more) >= UNEXPLAINED_BANDS
    };
    Some((0..count).filter(strange).count())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const SECOND: usize = RATE as usize;

    /// A made-up voice: syllables of a gliding pitch's harmonics through two
    /// resonances, hisses, and pauses between the words.
    pub fn voice(seed: u32, len: usize) -> Vec<f32> {
        let mut random = noise(seed);
        let mut pick = move |from: f32, to: f32| from + (to - from) * (random() + 1.0) / 2.0;
        let base = pick(95.0, 230.0);
        let mut hiss = noise(seed + 1);
        let mut out = Vec::new();
        while out.len() < len {
            let n = pick(0.08, 0.25) * RATE as f32;
            let (pitch, glide) = (base * pick(0.8, 1.3), pick(-0.2, 0.2));
            let (low, high, loud) = (pick(300.0, 800.0), pick(1_000.0, 2_600.0), pick(0.3, 1.0));
            let unvoiced = pick(0.0, 1.0) < 0.2;
            let mut phase = 0.0;
            for i in 0..n as usize {
                let at = i as f32 / n;
                let f = pitch * (1.0 + glide * at);
                phase += 2.0 * PI * f / RATE as f32;
                let near = |h: f32, to: f32| 1.0 / (1.0 + ((h * f - to) / 120.0).powi(2));
                let tone = |h: f32| (h * phase).sin() * (near(h, low) + 0.6 * near(h, high) + 0.02);
                let x = match unvoiced {
                    true => 0.2 * hiss(),
                    false => (1..=30).map(|h| tone(h as f32)).sum::<f32>() + 0.03 * hiss(),
                };
                out.push(x * loud * (PI * at).sin() * 0.2);
            }
            if pick(0.0, 1.0) < 0.3 {
                out.resize(out.len() + (pick(0.05, 0.4) * RATE as f32) as usize, 0.0);
            }
        }
        out.truncate(len);
        out
    }

    /// A voice that says a phrase of a second every two and a half.
    pub fn phrases(seed: u32, len: usize) -> Vec<f32> {
        let mut out = voice(seed, len);
        for (i, x) in out.iter_mut().enumerate() {
            let at = i % (SECOND * 5 / 2);
            // 50 ms from nothing to full and back.
            let edge = at.min(SECOND.saturating_sub(at));
            *x *= (edge as f32 / 800.0).min(1.0);
        }
        out
    }

    /// Chords without a pause, and a voice over them.
    pub fn music(seed: u32, len: usize) -> Vec<f32> {
        let mut hiss = noise(seed + 9);
        let chord = |i: usize| {
            let root = [110.0, 147.0, 98.0, 131.0][(i / SECOND + seed as usize) % 4];
            let t = (i % (4 * SECOND)) as f32 / RATE as f32;
            let tone = |f: f32| {
                let at = |h: usize| (2.0 * PI * f * h as f32 * t).sin() / h as f32;
                (1..=12).map(at).sum::<f32>()
            };
            [1.0, 1.26, 1.5, 2.52, 5.04]
                .map(|x| tone(root * x))
                .iter()
                .sum::<f32>()
        };
        let music: Vec<f32> = (0..len).map(|i| 0.03 * chord(i) + 0.02 * hiss()).collect();
        mix(&music, &voice(seed, len))
    }

    /// `x` on the microphone, `db` against the PC's sound `heard` there.
    pub fn over(heard: &[f32], x: &[f32], db: f32) -> Vec<f32> {
        // Of the time there is a sound.
        let level = |x: &[f32]| {
            let loud = x.iter().filter(|x| x.abs() > 1e-4);
            (loud.clone().map(|x| x * x).sum::<f32>() / loud.count() as f32).sqrt()
        };
        let gain = level(heard) / level(x) * 10f32.powf(db / 20.0);
        mix(heard, &moved(x, gain, 0))
    }

    /// -1 to 1.
    fn noise(seed: u32) -> impl FnMut() -> f32 {
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as f32 / u32::MAX as f32 * 2.0 - 1.0
        }
    }

    /// `x` in a room: itself and a decaying tail.
    fn room(x: &[f32], seed: u32) -> Vec<f32> {
        let mut random = noise(seed);
        let tail = (0..100).map(|i| 16 + i * 5);
        let tail: Vec<(usize, f32)> = tail
            .map(|at| (at, 0.25 * random() * (-(at as f32) / 250.0).exp()))
            .collect();
        let at = |i: usize| x[i] + tail.iter().map(|(d, g)| g * get(x, i, *d)).sum::<f32>();
        (0..x.len()).map(at).collect()
    }

    fn get(x: &[f32], i: usize, late: usize) -> f32 {
        i.checked_sub(late).map_or(0.0, |i| x[i])
    }

    /// `x`, `gain` times as loud and `late` samples later (or sooner).
    fn moved(x: &[f32], gain: f32, late: isize) -> Vec<f32> {
        let from = |i: usize| x.get(i.wrapping_add_signed(-late)).copied();
        (0..x.len())
            .map(|i| gain * from(i).unwrap_or(0.0))
            .collect()
    }

    fn mix(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| a + b).collect()
    }

    /// With a little noise of its own, as a recorded piece.
    pub fn pcm(x: &[f32]) -> Vec<i16> {
        let mut hiss = noise(77);
        x.iter()
            .map(|x| ((x + 1e-4 * hiss()) * 32767.0) as i16)
            .collect()
    }

    fn judge(mic: &[f32], system: &[f32]) -> bool {
        let quiet = vec![0; REACH];
        only_leak(
            &pcm(mic),
            &[&quiet[..], &pcm(system), &quiet].concat(),
            0..mic.len(),
        )
    }

    /// The PC's sound on the microphone: 24 dB down.
    pub fn leaked(system: &[f32], late: isize) -> Vec<f32> {
        moved(&room(system, 5), 0.06, late)
    }

    const LEN: usize = 8 * SECOND;

    #[test]
    fn the_pcs_own_sound_is_a_leak_early_or_late() {
        for (seed, late) in [(1, 930), (2, -1_740), (3, 0), (4, 4_800)] {
            let system = phrases(seed, LEN);
            assert!(judge(&leaked(&system, late), &system), "{seed} {late}");
        }
        // A suppressor turns it down and up again, second by second.
        let system = phrases(5, LEN);
        let mut mic = leaked(&system, 930);
        for (i, x) in mic.iter_mut().enumerate() {
            *x *= [1.0, 0.3, 0.6, 0.0][i / SECOND % 4];
        }
        assert!(judge(&mic, &system));
    }

    /// The user from `from` on, for one second, for three, and all through;
    /// the PC says a phrase now and then, talks, or plays music under a voice.
    #[test]
    fn a_user_who_talks_over_it_stays_down_to_15_db_below() {
        type Sound = fn(u32, usize) -> Vec<f32>;
        let sounds: [(&str, Sound, u32); 3] = [
            ("phrases", phrases, 10),
            ("voice", voice, 11),
            ("music", music, 10),
        ];
        for (what, sound, seed) in sounds {
            let system = sound(seed, LEN);
            let heard = leaked(&system, 930);
            // The second one is a reply at the piece's very end.
            for (from, to) in [(5, 6), (7, 8), (2, 5), (0, 8)] {
                let mut user = room(&voice(seed + 50, LEN), 9);
                user[..from * SECOND].fill(0.0);
                user[to * SECOND..].fill(0.0);
                for db in [-10.0, -15.0] {
                    let mic = over(&heard, &user, db);
                    assert!(!judge(&mic, &system), "{what}, {from}-{to} s, {db} dB");
                }
            }
        }
    }

    #[test]
    fn a_user_on_headphones_or_beside_silence_stays() {
        let user = moved(&room(&voice(20, LEN), 9), 0.06, 0);
        assert!(!judge(&user, &voice(21, LEN)), "headphones");
        assert!(!judge(&user, &vec![0.0; LEN]), "a silent PC");
        assert!(!only_leak(&pcm(&user), &vec![0; LEN + 2 * REACH], 0..LEN));
        assert!(!only_leak(&vec![0; LEN], &vec![0; LEN + 2 * REACH], 0..LEN));
        assert!(!judge(&vec![0.0; LEN], &voice(21, LEN)), "a muted user");
        // Too short to tell, and nothing at all.
        let short = SECOND * 4 / 10;
        assert!(!judge(&user[..short], &voice(21, short)));
        assert!(!only_leak(&[], &[], 0..0));
    }

    #[test]
    fn a_user_stays_with_clocks_that_drift_or_a_delay_that_jumps() {
        for seed in 30..34 {
            let system = phrases(seed, LEN);
            let room = leaked(&system, 930);
            let between = |x: &[f32], at: f32| {
                let (i, part) = (at as usize, at.fract());
                let y = |i: usize| x.get(i).copied().unwrap_or(0.0);
                y(i) * (1.0 - part) + y(i + 1) * part
            };
            let drift = |ppm: f32| -> Vec<f32> {
                let at = |i: usize| i as f32 + i as f32 * ppm / 1e6;
                (0..LEN).map(|i| between(&room, at(i))).collect()
            };
            assert!(judge(&drift(50.0), &system), "drift {seed}");
            let jumps = [&room[..LEN / 2], &leaked(&system, 3_000)[LEN / 2..]].concat();
            let user = moved(&voice(seed + 50, LEN), 0.06 * 0.178, 0);
            assert!(!judge(&mix(&drift(200.0), &user), &system), "drift {seed}");
            assert!(!judge(&mix(&jumps, &user), &system), "jump {seed}");
        }
    }

    /// From someone's loudspeaker on the other side, the system track is the
    /// copy, and its sound explains the microphone's just as well.
    #[test]
    fn a_user_whose_voice_comes_back_stays() {
        for (seed, late) in [(40, 1_600), (41, 3_200), (42, 6_400)] {
            let user = moved(&voice(seed, LEN), 0.3, 0);
            let back = moved(&room(&user, 5), 0.5, late);
            assert!(!judge(&user, &back), "{seed} {late}");
        }
    }
}
