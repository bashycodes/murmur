//! Cue sounds. Synthesised at startup (no bundled third-party WAVs, no
//! files to ship) and played with `PlaySoundW(SND_MEMORY|SND_ASYNC)`.
//!
//! A user can replace any cue with their own file,
//! `%APPDATA%\Murmur\sounds\<name>.wav` ([`file_name`]). The table is
//! built once, at the first cue, so new files need a restart. A missing
//! file uses the built-in tone; an unreadable, non-WAV or oversized one
//! does too, with one `[sounds]` line on stderr.

use crate::dictation::Sound;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const RATE: u32 = 22_050;

// "Pop soft" cue set: a near-pure tone that bends up a little, like a soft
// bubble. The numbers are the recipe table the cue-candidate probe
// rendered (see the parity test below).

/// Partials of one note: (frequency ratio, amplitude, decay seconds).
const PARTIALS: [(f64, f64, f64); 2] = [(1.0, 1.0, 0.08), (2.0, 0.04, 0.03)];
const ATTACK_MS: u32 = 6;
/// Pitch glide: the fundamental rises by this fraction...
const GLIDE: f64 = 0.15;
/// ...with this time constant (seconds).
const GLIDE_TAU: f64 = 0.03;
/// Raised-cosine fade over the end of every cue.
const FADE_MS: u32 = 30;

/// A cue: total ms, peak dBFS, notes (onset ms, Hz, gain).
type Cue = (u32, f64, &'static [(u32, f64, f64)]);

// Equal-tempered pitches (Hz), G major.
const B3: f64 = 246.94;
const D4: f64 = 293.66;
const G4: f64 = 392.00;
const B4: f64 = 493.88;
const D5: f64 = 587.33;
const G5: f64 = 783.99;

fn recipe(s: Sound) -> Cue {
    match s {
        // fifth up / down, rising triad, one small high pop, low falling third
        Sound::Start => (220, -10.0, &[(0, G4, 0.8), (90, D5, 1.0)]),
        Sound::Stop => (220, -10.0, &[(0, D5, 1.0), (90, G4, 0.8)]),
        Sound::Lock => (260, -10.0, &[(0, G4, 0.7), (60, B4, 0.8), (120, D5, 1.0)]),
        Sound::Paste => (120, -14.0, &[(0, G5, 1.0)]),
        Sound::Error => (360, -12.0, &[(0, D4, 1.0), (140, B3, 0.9)]),
    }
}

/// 0 → 1 over `n` samples (sample 0 is exactly 0).
fn raised_cos(i: usize, n: usize) -> f64 {
    0.5 - 0.5 * (std::f64::consts::PI * i as f64 / n.max(1) as f64).cos()
}

const fn ms_to_n(ms: u32) -> usize {
    (RATE * ms / 1000) as usize
}

/// Adds `gain` × one note at `f` Hz into `out`, starting at its sample 0.
fn add_note(out: &mut [f64], f: f64, gain: f64) {
    let na = ms_to_n(ATTACK_MS);
    let mut phase = 0.0f64;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f64 / RATE as f64;
        let mut v: f64 = PARTIALS
            .iter()
            .map(|&(r, a, d)| a * (r * phase).sin() * (-t / d).exp())
            .sum();
        if i < na {
            v *= raised_cos(i, na);
        }
        *o += gain * v;
        let inst = f * (1.0 + GLIDE * (1.0 - (-t / GLIDE_TAU).exp()));
        phase += 2.0 * std::f64::consts::PI * inst / RATE as f64;
    }
}

/// Mono PCM16 samples for a cue.
pub fn samples(s: Sound) -> Vec<i16> {
    let (ms, peak_db, notes) = recipe(s);
    let n = ms_to_n(ms);
    let mut x = vec![0.0f64; n];
    for &(onset, f, gain) in notes {
        add_note(&mut x[ms_to_n(onset)..], f, gain);
    }
    let nf = ms_to_n(FADE_MS);
    for k in 0..nf {
        x[n - 1 - k] *= raised_cos(k, nf);
    }
    let peak = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let scale = 10f64.powf(peak_db / 20.0) / peak * 32767.0;
    x.iter().map(|v| (v * scale).round() as i16).collect()
}

/// RIFF/WAVE PCM16 mono container.
pub fn wav_bytes(pcm: &[i16], rate: u32) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + data_len as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&1u16.to_le_bytes()); // mono
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&(rate * 2).to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        v.extend_from_slice(&s.to_le_bytes());
    }
    v
}

pub fn wav(s: Sound) -> Vec<u8> {
    wav_bytes(&samples(s), RATE)
}

/// Largest custom cue file accepted (bigger → built-in tone).
pub const MAX_CUSTOM_BYTES: usize = 2 * 1024 * 1024;

/// File name of a cue's custom override in [`sounds_dir`].
pub fn file_name(s: Sound) -> &'static str {
    match s {
        Sound::Start => "start.wav",
        Sound::Stop => "stop.wav",
        Sound::Lock => "lock.wav",
        Sound::Paste => "paste.wav",
        Sound::Error => "error.wav",
    }
}

/// `%APPDATA%\Murmur\sounds`.
pub fn sounds_dir(appdata: Option<&str>) -> PathBuf {
    appdata
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(crate::prefs::APP_DIR)
        .join("sounds")
}

/// Minimal check that `b` can be handed to `PlaySoundW(SND_MEMORY)`:
/// a RIFF/WAVE header and at most [`MAX_CUSTOM_BYTES`].
pub fn validate_custom(b: &[u8]) -> Result<(), String> {
    if b.len() > MAX_CUSTOM_BYTES {
        return Err(format!(
            "larger than {} MB",
            MAX_CUSTOM_BYTES / (1024 * 1024)
        ));
    }
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    Ok(())
}

/// The bytes to play for `s`, given the result of reading its override
/// file. Returns the built-in cue when the read failed or the file is
/// invalid, plus a log reason (`None` when the file is just absent, the
/// normal case, or when the override is used).
pub fn choose(s: Sound, read: std::io::Result<Vec<u8>>) -> (Vec<u8>, Option<String>) {
    match read {
        Ok(b) => match validate_custom(&b) {
            Ok(()) => (b, None),
            Err(why) => (wav(s), Some(why)),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (wav(s), None),
        Err(e) => (wav(s), Some(format!("unreadable: {e}"))),
    }
}

/// Read at most `MAX_CUSTOM_BYTES + 1` bytes, so an oversized file is
/// detected without loading all of it.
fn read_capped(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_CUSTOM_BYTES as u64 + 1)
        .read_to_end(&mut v)?;
    Ok(v)
}

/// The cue for `s`: the user's file in `dir` if valid, else built-in.
/// Logs one `[sounds]` line when a present file is rejected.
pub fn load(s: Sound, dir: &Path) -> Vec<u8> {
    let path = dir.join(file_name(s));
    let (bytes, why) = choose(s, read_capped(&path));
    if let Some(why) = why {
        eprintln!(
            "[sounds] {}: {why}; using the built-in sound",
            path.display()
        );
    }
    bytes
}

#[cfg(windows)]
pub mod win {
    use super::{load, sounds_dir};
    use crate::dictation::Sound;
    use std::sync::OnceLock;
    use windows::core::PCWSTR;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

    static WAVS: OnceLock<[Vec<u8>; 5]> = OnceLock::new();

    fn idx(s: Sound) -> usize {
        match s {
            Sound::Start => 0,
            Sound::Stop => 1,
            Sound::Lock => 2,
            Sound::Paste => 3,
            Sound::Error => 4,
        }
    }

    /// Fire-and-forget. Buffers are 'static, as SND_ASYNC|SND_MEMORY requires.
    pub fn play(s: Sound) {
        let w = WAVS.get_or_init(|| {
            let appdata = std::env::var("APPDATA").ok();
            let dir = sounds_dir(appdata.as_deref());
            [
                load(Sound::Start, &dir),
                load(Sound::Stop, &dir),
                load(Sound::Lock, &dir),
                load(Sound::Paste, &dir),
                load(Sound::Error, &dir),
            ]
        });
        let buf = &w[idx(s)];
        unsafe {
            let _ = PlaySoundW(
                PCWSTR(buf.as_ptr() as *const u16),
                None,
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Sound; 5] = [
        Sound::Start,
        Sound::Stop,
        Sound::Lock,
        Sound::Paste,
        Sound::Error,
    ];

    #[test]
    fn wav_header_is_consistent() {
        let w = wav(Sound::Start);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        let riff = u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize;
        assert_eq!(riff + 8, w.len());
        let data = u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize;
        assert_eq!(data + 44, w.len());
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), RATE);
    }

    #[test]
    fn durations_match_recipes() {
        assert_eq!(samples(Sound::Start).len(), (RATE * 220 / 1000) as usize);
        assert_eq!(samples(Sound::Paste).len(), (RATE * 120 / 1000) as usize);
    }

    #[test]
    fn cues_are_short_quiet_and_click_free() {
        for s in ALL {
            let p = samples(s);
            let max_ms = if s == Sound::Error { 400 } else { 300 };
            assert!(
                !p.is_empty() && p.len() <= (RATE * max_ms / 1000) as usize,
                "{s:?} <= {max_ms} ms"
            );
            let peak = p.iter().map(|x| x.unsigned_abs()).max().unwrap();
            let peak_db = 20.0 * (peak as f64 / 32768.0).log10();
            assert!(peak_db <= -6.0, "{s:?} peak {peak_db:.2} dBFS");
            assert!(p[0].unsigned_abs() <= 1, "{s:?} starts silent");
            assert!(p.last().unwrap().unsigned_abs() <= 1, "{s:?} ends silent");
        }
    }

    /// (samples, peak, RMS, zero crossings) per cue, rendered by the
    /// cue-candidate probe (Python/numpy, "pop_soft" set). Zero crossings
    /// catch a wrong pitch, which peak and RMS would not.
    const REFERENCE: [(Sound, usize, u16, f64, usize); 5] = [
        (Sound::Start, 4851, 10362, 3225.52, 248),
        (Sound::Stop, 4851, 10362, 3910.03, 232),
        (Sound::Lock, 5733, 10362, 3415.76, 296),
        (Sound::Paste, 2646, 6538, 2616.28, 208),
        (Sound::Error, 7938, 8231, 2666.45, 214),
    ];

    #[test]
    fn cues_match_the_reference_render() {
        for (s, len, peak, rms, zc) in REFERENCE {
            let p = samples(s);
            assert_eq!(p.len(), len, "{s:?} length");
            let got_peak = p.iter().map(|x| x.unsigned_abs()).max().unwrap();
            assert!(
                got_peak.abs_diff(peak) <= 1,
                "{s:?} peak {got_peak} vs {peak}"
            );
            let got_rms =
                (p.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / p.len() as f64).sqrt();
            assert!((got_rms - rms).abs() <= 0.5, "{s:?} rms {got_rms} vs {rms}");
            let got_zc = p.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
            assert!(
                got_zc.abs_diff(zc) <= 2,
                "{s:?} zero crossings {got_zc} vs {zc}"
            );
        }
    }

    fn not_found() -> std::io::Result<Vec<u8>> {
        Err(std::io::Error::from(std::io::ErrorKind::NotFound))
    }

    #[test]
    fn valid_override_is_used() {
        let custom = wav_bytes(&[0, 100, -100, 0], 8000);
        let (b, why) = choose(Sound::Start, Ok(custom.clone()));
        assert_eq!(b, custom);
        assert!(why.is_none());
    }

    #[test]
    fn missing_override_uses_builtin_quietly() {
        let (b, why) = choose(Sound::Stop, not_found());
        assert_eq!(b, wav(Sound::Stop));
        assert!(why.is_none());
    }

    #[test]
    fn unreadable_override_uses_builtin_and_says_why() {
        let e = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let (b, why) = choose(Sound::Lock, Err(e));
        assert_eq!(b, wav(Sound::Lock));
        assert!(why.unwrap().contains("unreadable"));
    }

    #[test]
    fn non_riff_override_uses_builtin() {
        for junk in [
            b"ID3\x03not a wav file".to_vec(),
            Vec::new(),
            b"RIFF".to_vec(),
        ] {
            let (b, why) = choose(Sound::Paste, Ok(junk));
            assert_eq!(b, wav(Sound::Paste));
            assert!(why.unwrap().contains("RIFF/WAVE"));
        }
        // RIFF but not WAVE (e.g. an AVI).
        let mut avi = wav(Sound::Start);
        avi[8..12].copy_from_slice(b"AVI ");
        assert!(choose(Sound::Start, Ok(avi)).1.is_some());
    }

    #[test]
    fn oversize_override_uses_builtin() {
        let pcm = vec![0i16; MAX_CUSTOM_BYTES / 2];
        let big = wav_bytes(&pcm, RATE);
        assert!(big.len() > MAX_CUSTOM_BYTES);
        let (b, why) = choose(Sound::Error, Ok(big));
        assert_eq!(b, wav(Sound::Error));
        assert!(why.unwrap().contains("larger"));
        // Exactly at the limit is fine.
        let mut edge = wav_bytes(&[], RATE);
        edge.resize(MAX_CUSTOM_BYTES, 0);
        assert!(choose(Sound::Error, Ok(edge)).1.is_none());
    }

    #[test]
    fn load_reads_files_from_the_sounds_dir() {
        let dir = std::env::temp_dir().join(format!("murmur-sounds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let custom = wav_bytes(&[1, 2, 3], 8000);
        std::fs::write(dir.join("start.wav"), &custom).unwrap();
        std::fs::write(dir.join("stop.wav"), b"not a wav").unwrap();
        assert_eq!(load(Sound::Start, &dir), custom);
        assert_eq!(load(Sound::Stop, &dir), wav(Sound::Stop));
        assert_eq!(load(Sound::Lock, &dir), wav(Sound::Lock));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sounds_dir_and_names() {
        let d = sounds_dir(Some("AD"));
        assert!(d.ends_with(Path::new("Murmur").join("sounds")));
        let names: Vec<_> = ALL.iter().map(|s| file_name(*s)).collect();
        assert_eq!(
            names,
            [
                "start.wav",
                "stop.wav",
                "lock.wav",
                "paste.wav",
                "error.wav"
            ]
        );
    }

    #[test]
    fn cues_are_distinct() {
        assert_ne!(samples(Sound::Start), samples(Sound::Stop));
        assert_ne!(samples(Sound::Start), samples(Sound::Lock));
    }
}
