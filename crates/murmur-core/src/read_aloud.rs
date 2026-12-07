//! Read aloud on the own server: the text as short chunks, one request
//! each, so playback starts after the first sentence and a slow speech
//! engine never has to synthesise a whole selection inside one timeout.
//! Windows and Android (through murmur-ffi) both split with [`chunks`].

/// D141 / D148: the murmur-server voices Read aloud offers (Windows and
/// Android), in this order, with their labels (id, label); the first one
/// the server offers is the default. The server's other voices are hidden.
pub const SERVER_VOICES: [(&str, &str); 4] = [
    ("F4", "American female"),
    ("F5", "British female"),
    ("M3", "American male"),
    ("M5", "British male"),
];

/// Longest chunk, in chars (a sentence longer than this is split).
pub const MAX_CHUNK_CHARS: usize = 300;

/// Sentence ends (Hebrew uses the same marks, plus sof pasuq).
const ENDS: [char; 6] = ['.', '!', '?', '…', '\u{05C3}', '؟'];
/// Closing marks kept with the sentence they end (`"Done."`).
const CLOSERS: [char; 8] = ['"', '\'', ')', ']', '”', '’', '»', '״'];

/// `text` as sentence chunks in order: split after `.` `!` `?` `…`
/// (followed by a space or the end, so `3.5` stays whole) and at every
/// line break, each trimmed, blank ones dropped. A sentence over
/// [`MAX_CHUNK_CHARS`] splits at its last comma past the middle, else its
/// last space; never inside a word unless one word is longer than that.
/// No chunk contains a line break.
pub fn chunks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for s in sentences(text) {
        split_long(s, MAX_CHUNK_CHARS, &mut out);
    }
    out
}

fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let end = if c == '\n' {
            Some(i + 1)
        } else if ENDS.contains(&c) {
            let mut e = i + c.len_utf8();
            while let Some(&(j, d)) = it.peek() {
                if !(ENDS.contains(&d) || CLOSERS.contains(&d)) {
                    break;
                }
                e = j + d.len_utf8();
                it.next();
            }
            match it.peek() {
                Some(&(_, d)) if !d.is_whitespace() => None,
                _ => Some(e),
            }
        } else {
            None
        };
        if let Some(e) = end {
            out.push(&text[start..e]);
            start = e;
        }
    }
    out.push(&text[start..]);
    out.into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn split_long(mut s: &str, max: usize, out: &mut Vec<String>) {
    while let Some((limit, _)) = s.char_indices().nth(max) {
        let head = &s[..limit];
        let half = s.char_indices().nth(max / 2).map_or(0, |(i, _)| i);
        let cut = head
            .rfind([',', ';', '،'])
            .filter(|&i| i >= half)
            .map(|i| i + head[i..].chars().next().map_or(1, char::len_utf8))
            .or_else(|| head.rfind(char::is_whitespace).filter(|&i| i > 0))
            .unwrap_or(limit);
        out.push(s[..cut].trim().to_string());
        s = s[cut..].trim_start();
    }
    if !s.is_empty() {
        out.push(s.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::{chunks, MAX_CHUNK_CHARS};

    fn assert_short(cs: &[String]) {
        for c in cs {
            assert!(c.chars().count() <= MAX_CHUNK_CHARS, "{c:?}");
            assert!(!c.contains('\n') && c == c.trim(), "{c:?}");
        }
    }

    #[test]
    fn english_sentences_split_after_their_marks() {
        assert_eq!(
            chunks("The cat sat down. Did it sleep? Yes! It slept…  Then it woke."),
            [
                "The cat sat down.",
                "Did it sleep?",
                "Yes!",
                "It slept…",
                "Then it woke."
            ]
        );
    }

    #[test]
    fn hebrew_sentences_split_too() {
        assert_eq!(
            chunks("החתול ישב על השטיח. האם הוא ישן? כן! הוא ישן..."),
            ["החתול ישב על השטיח.", "האם הוא ישן?", "כן!", "הוא ישן..."]
        );
    }

    #[test]
    fn line_breaks_end_a_chunk_without_punctuation() {
        assert_eq!(
            chunks("Shopping list\n\n- bread\r\n- milk\nDone"),
            ["Shopping list", "- bread", "- milk", "Done"]
        );
    }

    #[test]
    fn numbers_abbreviated_marks_and_quotes_stay_whole() {
        assert_eq!(
            chunks("It costs 3.5 dollars at example.com today. He said \"stop.\" Then left."),
            [
                "It costs 3.5 dollars at example.com today.",
                "He said \"stop.\"",
                "Then left."
            ]
        );
    }

    #[test]
    fn a_long_sentence_splits_at_a_comma_past_the_middle() {
        let a = "word ".repeat(40); // 200 chars
        let text = format!("{}, {} end.", a.trim(), "more ".repeat(30).trim());
        let cs = chunks(&text);
        assert_short(&cs);
        assert_eq!(cs.len(), 2, "{cs:?}");
        assert!(cs[0].ends_with("word,"), "{cs:?}");
        assert_eq!(cs.join(" "), text);
    }

    #[test]
    fn a_long_sentence_without_commas_splits_between_words() {
        let text = "synthetic ".repeat(100).trim().to_string() + ".";
        let cs = chunks(&text);
        assert_short(&cs);
        assert!(cs.len() >= 4, "{cs:?}");
        for c in &cs {
            assert!(
                c.trim_end_matches('.').split(' ').all(|w| w == "synthetic"),
                "mid-word cut: {c:?}"
            );
        }
        assert_eq!(cs.join(" "), text);
    }

    #[test]
    fn a_long_hebrew_sentence_splits_between_words() {
        let text = "מילה ארוכה ".repeat(60).trim().to_string();
        let cs = chunks(&text);
        assert_short(&cs);
        assert!(cs.len() >= 3);
        assert_eq!(cs.join(" "), text);
    }

    #[test]
    fn a_word_longer_than_a_chunk_is_cut_hard() {
        let cs = chunks(&"x".repeat(650));
        assert_eq!(
            cs.iter().map(|c| c.len()).collect::<Vec<_>>(),
            [300, 300, 50]
        );
    }

    #[test]
    fn blank_text_has_no_chunks() {
        assert!(chunks("").is_empty());
        assert!(chunks(" \n\n  ").is_empty());
        assert_eq!(chunks("no end mark"), ["no end mark"]);
    }
}
