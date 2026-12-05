//! Supertonic 3 (D137): four ONNX models (duration predictor, text encoder,
//! flow-matching vector estimator, vocoder) that read characters, so no
//! phonemiser (no espeak-ng, D80). The folder is sherpa-onnx's int8 export
//! (`tools/fetch-models.sh --supertonic`): `tts.json`, `unicode_indexer.bin`
//! (65 536 little-endian i32: a code point's token, -1 = none) and
//! `voice.bin` (six i64 dims, `[n, 50, 256]` then `[n, 8, 16]`, then every
//! voice's text-to-latent style, then every voice's duration style; voices
//! F1–F5 then M1–M5). The steps follow upstream's `py/helper.py`.

use std::path::Path;

use unicode_normalization::UnicodeNormalization;

/// The voices in `voice.bin` order (upstream's preset names).
pub const VOICES: [&str; 10] = ["F1", "F2", "F3", "F4", "F5", "M1", "M2", "M3", "M4", "M5"];

/// Supertonic 3's languages (upstream `AVAILABLE_LANGS`, without `na`).
pub const LANGUAGES: [&str; 31] = [
    "en", "ko", "ja", "ar", "bg", "cs", "da", "de", "el", "es", "et", "fi", "fr", "hi", "hr", "hu",
    "id", "it", "lt", "lv", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "tr", "uk", "vi",
];

/// Longest piece synthesised in one pass (upstream: 300, 120 for ko/ja).
fn max_piece(lang: &str) -> usize {
    if matches!(lang, "ko" | "ja") {
        120
    } else {
        300
    }
}

/// Upstream's text clean-up: NFKD, no emoji, plain dashes and quotes,
/// tidy spaces, a final stop, then the `<lang>…</lang>` tags.
pub fn preprocess(text: &str, lang: &str) -> String {
    let mut t: String = text
        .nfkd()
        .filter(|c| !is_emoji(*c) && !"♥☆♡©\\".contains(*c))
        .map(|c| match c {
            '–' | '‑' | '—' => '-',
            '_' | '[' | ']' | '|' | '/' | '#' | '→' | '←' => ' ',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2018}' | '\u{2019}' | '´' | '`' => '\'',
            c => c,
        })
        .collect();
    for (k, v) in [
        ("@", " at "),
        ("e.g.,", "for example, "),
        ("i.e.,", "that is, "),
    ] {
        t = t.replace(k, v);
    }
    let mut t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    for p in [",", ".", "!", "?", ";", ":", "'"] {
        t = t.replace(&format!(" {p}"), p);
    }
    while t.contains("\"\"") {
        t = t.replace("\"\"", "\"");
    }
    while t.contains("''") {
        t = t.replace("''", "'");
    }
    if !t.ends_with(|c: char| ".!?;:,'\")]}…。」』】〉》›»".contains(c)) {
        t.push('.');
    }
    format!("<{lang}>{t}</{lang}>")
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32,
        0x1f600..=0x1f64f | 0x1f300..=0x1f5ff | 0x1f680..=0x1f6ff | 0x1f700..=0x1faff
        | 0x2600..=0x26ff | 0x2700..=0x27bf | 0x1f1e6..=0x1f1ff)
}

/// Paragraphs, then sentences packed up to `max` characters (upstream
/// `chunk_text`, without its abbreviation list: a split after "Dr." only
/// adds a short pause).
pub fn pieces(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        let mut cur = String::new();
        for s in sentences(para) {
            if !cur.is_empty() && cur.chars().count() + s.chars().count() + 1 > max {
                out.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(s);
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// Longest a piece may last: 0.4 s per character at `speed`, at most
/// [`MAX_PIECE_SECS`]. Caps the predicted duration before the noise buffer
/// (`latent_dim × frames`) is allocated, so a broken prediction cannot ask
/// for gigabytes.
pub fn cap_secs(secs: f32, chars: usize, speed: f32) -> f32 {
    secs.min(chars as f32 * 0.4 / speed.max(0.1))
        .min(MAX_PIECE_SECS)
}

/// See [`cap_secs`].
pub const MAX_PIECE_SECS: f32 = 60.0;

/// Split after `.`, `!` or `?` followed by white space.
fn sentences(p: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let b: Vec<(usize, char)> = p.char_indices().collect();
    for w in b.windows(2) {
        if ".!?".contains(w[0].1) && w[1].1.is_whitespace() {
            out.push(p[start..w[1].0].trim());
            start = w[1].0;
        }
    }
    out.push(p[start..].trim());
    out.retain(|s| !s.is_empty());
    out
}

/// `unicode_indexer.bin` → a code point's token (`None` = not in the
/// model's alphabet: the character is dropped).
pub struct Indexer(Vec<i32>);

impl Indexer {
    pub fn parse(b: &[u8]) -> Result<Self, String> {
        if b.len() != 65_536 * 4 {
            return Err(format!(
                "unicode_indexer.bin: {} bytes, want 262144",
                b.len()
            ));
        }
        Ok(Self(
            b.chunks_exact(4)
                .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
                .collect(),
        ))
    }

    pub fn ids(&self, text: &str) -> Vec<i64> {
        text.chars()
            .filter_map(|c| self.0.get(c as usize).copied())
            .filter(|&i| i >= 0)
            .map(i64::from)
            .collect()
    }
}

/// One voice's two style tensors.
pub struct Style {
    pub ttl: Vec<f32>,
    pub ttl_shape: [i64; 3],
    pub dp: Vec<f32>,
    pub dp_shape: [i64; 3],
}

/// `voice.bin` → every voice's style, in [`VOICES`] order.
pub fn parse_voices(b: &[u8]) -> Result<Vec<Style>, String> {
    let bad = |m: &str| format!("voice.bin: {m}");
    if b.len() < 48 {
        return Err(bad("too short"));
    }
    let d: Vec<usize> = b[..48]
        .chunks_exact(8)
        .map(|c| i64::from_le_bytes(c.try_into().unwrap()).clamp(0, 1 << 20) as usize)
        .collect();
    let (n, ttl, dp) = (d[0], d[1] * d[2], d[4] * d[5]);
    if n == 0 || d[3] != n || 48 + 4 * n * (ttl + dp) != b.len() {
        return Err(bad("dims do not match its size"));
    }
    let f: Vec<f32> = b[48..]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    Ok((0..n)
        .map(|i| Style {
            ttl: f[i * ttl..(i + 1) * ttl].to_vec(),
            ttl_shape: [1, d[1] as i64, d[2] as i64],
            dp: f[n * ttl + i * dp..n * ttl + (i + 1) * dp].to_vec(),
            dp_shape: [1, d[4] as i64, d[5] as i64],
        })
        .collect())
}

/// The audio settings in `tts.json`.
pub struct Shape {
    pub sample_rate: u32,
    pub base_chunk: usize,
    pub compress: usize,
    pub latent_dim: usize,
}

pub fn parse_shape(json: &[u8]) -> Result<Shape, String> {
    let v: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| format!("tts.json: {e}"))?;
    let n = |p: &str| {
        v.pointer(p)
            .and_then(serde_json::Value::as_u64)
            .filter(|&x| x > 0 && x < 1 << 20)
            .ok_or_else(|| format!("tts.json: no {p}"))
    };
    Ok(Shape {
        sample_rate: n("/ae/sample_rate")? as u32,
        base_chunk: n("/ae/base_chunk_size")? as usize,
        compress: n("/ttl/chunk_compress_factor")? as usize,
        latent_dim: n("/ttl/latent_dim")? as usize,
    })
}

/// Read a model file of the folder.
fn read(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    std::fs::read(dir.join(name)).map_err(|e| format!("{}: {e}", dir.join(name).display()))
}

/// The first of `names` that is in `dir` (int8 export, else fp32).
fn first_model(dir: &Path, names: &[&str]) -> Result<Vec<u8>, String> {
    let n = names
        .iter()
        .find(|n| dir.join(n).is_file())
        .ok_or_else(|| format!("{}: no {}", dir.display(), names[0]))?;
    read(dir, n)
}

#[cfg(feature = "tts")]
pub use engine::Supertonic;

#[cfg(feature = "tts")]
mod engine {
    use super::*;
    use crate::tts::ort::{Input, Session};
    use crate::tts::{Audio, Voice};

    /// Supertonic 3 on the CPU. One synthesis at a time (`lock`), so Read
    /// aloud never takes more than `threads` cores from dictation.
    pub struct Supertonic {
        dp: Session,
        enc: Session,
        est: Session,
        voc: Session,
        indexer: Indexer,
        styles: Vec<Style>,
        shape: Shape,
        steps: u32,
        voices: Vec<String>,
        lock: std::sync::Mutex<u64>,
    }

    impl Supertonic {
        pub fn load(dir: &Path, threads: usize, steps: u32) -> Result<Self, String> {
            let s = |names: &[&str]| Session::new(&first_model(dir, names)?, threads);
            let (dp, enc, est, voc) = (
                s(&["duration_predictor.int8.onnx", "duration_predictor.onnx"])?,
                s(&["text_encoder.int8.onnx", "text_encoder.onnx"])?,
                s(&["vector_estimator.int8.onnx", "vector_estimator.onnx"])?,
                s(&["vocoder.int8.onnx", "vocoder.onnx"])?,
            );
            // The order `synthesize` passes its tensors in.
            for (sess, want) in [
                (&dp, &["text_ids", "style_dp", "text_mask"][..]),
                (&enc, &["text_ids", "style_ttl", "text_mask"][..]),
                (
                    &est,
                    &[
                        "noisy_latent",
                        "text_emb",
                        "style_ttl",
                        "latent_mask",
                        "text_mask",
                        "current_step",
                        "total_step",
                    ][..],
                ),
                (&voc, &["latent"][..]),
            ] {
                let mut got = sess.inputs.clone();
                let mut w: Vec<String> = want.iter().map(|s| s.to_string()).collect();
                got.sort();
                w.sort();
                if got != w {
                    return Err(format!("unexpected model inputs {:?}", sess.inputs));
                }
            }
            let styles = parse_voices(&read(dir, "voice.bin")?)?;
            if styles.len() != VOICES.len() {
                return Err(format!(
                    "voice.bin: {} voices, want {}",
                    styles.len(),
                    VOICES.len()
                ));
            }
            let mut seed = [0u8; 8];
            getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
            Ok(Self {
                dp,
                enc,
                est,
                voc,
                indexer: Indexer::parse(&read(dir, "unicode_indexer.bin")?)?,
                styles,
                shape: parse_shape(&read(dir, "tts.json")?)?,
                steps: steps.clamp(1, 32),
                voices: VOICES.iter().map(|v| v.to_string()).collect(),
                lock: std::sync::Mutex::new(u64::from_le_bytes(seed) | 1),
            })
        }

        /// One piece (≤ [`max_piece`] characters) → samples.
        fn piece(
            &self,
            text: &str,
            style: &Style,
            lang: &str,
            speed: f32,
            rng: &mut u64,
        ) -> Result<Vec<f32>, String> {
            let ids = self.indexer.ids(&preprocess(text, lang));
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            let len = ids.len() as i64;
            let ones = vec![1f32; ids.len()];
            let (id_shape, mask_shape) = ([1, len], [1, 1, len]);
            let by_name = |sess: &Session, all: Vec<(&str, Input)>| -> Result<_, String> {
                let mut all = all;
                let ordered: Vec<Input> = sess
                    .inputs
                    .iter()
                    .map(|n| {
                        let i = all.iter().position(|(k, _)| k == n).unwrap();
                        all.swap_remove(i).1
                    })
                    .collect();
                sess.run(&ordered)
            };
            let dur = by_name(
                &self.dp,
                vec![
                    ("text_ids", Input::I64(&id_shape, &ids)),
                    ("style_dp", Input::F32(&style.dp_shape, &style.dp)),
                    ("text_mask", Input::F32(&mask_shape, &ones)),
                ],
            )?;
            let secs = dur.data.first().copied().unwrap_or(0.0) / (1.05 * speed);
            if !secs.is_finite() || secs <= 0.0 {
                return Ok(Vec::new());
            }
            let secs = cap_secs(secs, ids.len(), speed);
            let emb = by_name(
                &self.enc,
                vec![
                    ("text_ids", Input::I64(&id_shape, &ids)),
                    ("style_ttl", Input::F32(&style.ttl_shape, &style.ttl)),
                    ("text_mask", Input::F32(&mask_shape, &ones)),
                ],
            )?;
            let sh = &self.shape;
            let wav_len = (secs * sh.sample_rate as f32) as usize;
            let chunk = sh.base_chunk * sh.compress;
            let frames = wav_len.div_ceil(chunk).max(1);
            let dim = sh.latent_dim * sh.compress;
            let mut x: Vec<f32> = (0..dim * frames).map(|_| gauss(rng)).collect();
            let lat_shape = [1, dim as i64, frames as i64];
            let lat_mask = vec![1f32; frames];
            let lat_mask_shape = [1, 1, frames as i64];
            let total = [self.steps as f32];
            for step in 0..self.steps {
                let cur = [step as f32];
                x = by_name(
                    &self.est,
                    vec![
                        ("noisy_latent", Input::F32(&lat_shape, &x)),
                        ("text_emb", Input::F32(&emb.shape, &emb.data)),
                        ("style_ttl", Input::F32(&style.ttl_shape, &style.ttl)),
                        ("latent_mask", Input::F32(&lat_mask_shape, &lat_mask)),
                        ("text_mask", Input::F32(&mask_shape, &ones)),
                        ("current_step", Input::F32(&[1], &cur)),
                        ("total_step", Input::F32(&[1], &total)),
                    ],
                )?
                .data;
            }
            let mut wav = by_name(&self.voc, vec![("latent", Input::F32(&lat_shape, &x))])?.data;
            wav.truncate(wav_len);
            Ok(wav)
        }
    }

    /// A standard normal sample (xorshift64 + Box–Muller).
    fn gauss(s: &mut u64) -> f32 {
        let mut u = || {
            *s ^= *s << 13;
            *s ^= *s >> 7;
            *s ^= *s << 17;
            ((*s >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        };
        let (a, b) = (u(), u());
        ((-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()) as f32
    }

    impl Voice for Supertonic {
        fn voices(&self) -> &[String] {
            &self.voices
        }

        fn languages(&self) -> &[&'static str] {
            &LANGUAGES
        }

        fn synthesize(
            &self,
            text: &str,
            voice: &str,
            lang: &str,
            speed: f32,
        ) -> Result<Audio, String> {
            let i = self.voices.iter().position(|v| v == voice).unwrap_or(0);
            let mut rng = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            let mut samples = Vec::new();
            for (n, p) in pieces(text, max_piece(lang)).iter().enumerate() {
                if n > 0 {
                    // Upstream's 0.3 s between pieces.
                    samples.extend(std::iter::repeat_n(
                        0.0,
                        self.shape.sample_rate as usize * 3 / 10,
                    ));
                }
                samples.extend(self.piece(p, &self.styles[i], lang, speed, &mut rng)?);
            }
            Ok(Audio {
                samples,
                sample_rate: self.shape.sample_rate,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preprocess_tidies_and_tags() {
        assert_eq!(preprocess("Hello  world", "en"), "<en>Hello world.</en>");
        assert_eq!(
            preprocess("“Yes” — he said , ok?", "en"),
            "<en>\"Yes\" - he said, ok?</en>"
        );
        assert_eq!(preprocess("mail me@x 😀", "de"), "<de>mail me at x.</de>");
    }

    #[test]
    fn pieces_pack_sentences_up_to_the_limit() {
        let t = "One two. Three four! Five?\n\nNew paragraph.";
        assert_eq!(
            pieces(t, 300),
            vec!["One two. Three four! Five?", "New paragraph."]
        );
        assert_eq!(
            pieces(t, 12),
            vec!["One two.", "Three four!", "Five?", "New paragraph."]
        );
        assert_eq!(pieces("  ", 300), Vec::<String>::new());
        assert_eq!(
            pieces("No stop at the end", 300),
            vec!["No stop at the end"]
        );
    }

    #[test]
    fn a_predicted_duration_is_capped_by_length_and_a_hard_max() {
        assert_eq!(cap_secs(2.0, 30, 1.0), 2.0);
        assert_eq!(cap_secs(1e9, 10, 1.0), 4.0);
        assert_eq!(cap_secs(1e9, 10, 2.0), 2.0);
        assert_eq!(cap_secs(1e9, 300, 0.5), MAX_PIECE_SECS);
    }

    #[test]
    fn indexer_maps_and_drops_unknown_characters() {
        let mut b = vec![0xffu8; 65_536 * 4];
        b[4 * 'a' as usize..4 * 'a' as usize + 4].copy_from_slice(&7i32.to_le_bytes());
        let ix = Indexer::parse(&b).unwrap();
        assert_eq!(ix.ids("a?a😀"), vec![7, 7]);
        assert!(Indexer::parse(&b[..8]).is_err());
    }

    #[test]
    fn voice_bin_layout_is_all_ttl_then_all_dp() {
        let mut b = Vec::new();
        for d in [2i64, 1, 2, 2, 1, 1] {
            b.extend(d.to_le_bytes());
        }
        // ttl: voice 0 = [1, 2], voice 1 = [3, 4]; dp: voice 0 = [5], voice 1 = [6].
        for f in [1f32, 2., 3., 4., 5., 6.] {
            b.extend(f.to_le_bytes());
        }
        let v = parse_voices(&b).unwrap();
        assert_eq!(
            (v[1].ttl.as_slice(), v[1].dp.as_slice()),
            (&[3., 4.][..], &[6.][..])
        );
        assert_eq!(v[0].ttl_shape, [1, 1, 2]);
        assert!(parse_voices(&b[..b.len() - 4]).is_err());
    }
}
