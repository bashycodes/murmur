//! D64: which dictionary terms a cleanup prompt names.
//!
//! The prompt's DICTIONARY line sits in the per-dictation user message (the
//! cached system prefix never changes), so every term costs prefill tokens
//! on each commit. Only terms the transcript plausibly misspells are named:
//! a window of the transcript's words that, with case, spaces and
//! punctuation ignored, is the term itself in another spelling ("vora" /
//! "Vo-Ra"), a near spelling (edit similarity >= 0.75, "Marbelford"), the
//! same consonant skeleton ("sip-sip" / "ZipZip") or, for a long word, the
//! same opening ("hyperbolic..."), always with the term's opening sound. A
//! dictation with no near term gets the prompt without a dictionary. D212:
//! the cleanup prompt matches each entry's sound-alike too and keeps exact
//! spellings ([`select_entries`]); other callers leave exact ones out.
//! D213: the cleanup prompt names up to 20 terms whether or not they match
//! ([`prompt_entries`]); matching only orders them. The model decides
//! whether a named term is meant; nothing here rewrites text.

use std::collections::{HashMap, HashSet};

use crate::dictionary::Dictionary;

/// Most dictionary terms one prompt names (closest first).
pub const MAX_PROMPT_TERMS: usize = 20;

/// A transcript word: byte span and its lowercase letters and digits.
struct Word {
    start: usize,
    end: usize,
    norm: String,
}

fn words(s: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut cur: Option<Word> = None;
    for (i, c) in s.char_indices() {
        // An apostrophe inside a word belongs to it ("what's").
        if c.is_alphanumeric() || (c == '\'' && cur.is_some()) {
            let w = cur.get_or_insert(Word {
                start: i,
                end: i,
                norm: String::new(),
            });
            w.end = i + c.len_utf8();
            if c.is_alphanumeric() {
                w.norm.extend(c.to_lowercase());
            }
        } else if let Some(w) = cur.take() {
            out.push(w);
        }
    }
    out.extend(cur);
    out
}

/// The digits of a spoken number word: (value, a tens word that a unit
/// may follow).
fn number_word(w: &str) -> Option<(u32, bool)> {
    const UNITS: &str = "zero one two three four five six seven eight nine ten eleven twelve \
                         thirteen fourteen fifteen sixteen seventeen eighteen nineteen";
    const TENS: &str = "twenty thirty forty fifty sixty seventy eighty ninety";
    if let Some(i) = UNITS.split(' ').position(|u| u == w) {
        return Some((i as u32, false));
    }
    TENS.split(' ')
        .position(|t| t == w)
        .map(|i| (20 + 10 * i as u32, true))
}

/// `ws` with every run of spoken number words as one word of their digits
/// ("x eighty six" -> "x", "86"; "k eight s" -> "k", "8", "s"; adjacent
/// numbers join as a code is read: "three twelve" -> "312"). `None` when
/// the text has no number word. D67: an entry with digits ("Go2", "K8s")
/// is then found when its number was said as words.
fn with_spoken_digits(ws: &[Word]) -> Option<Vec<Word>> {
    let mut out: Vec<Word> = Vec::new();
    let mut any = false;
    let mut i = 0;
    while i < ws.len() {
        let Some((v, tens)) = number_word(&ws[i].norm) else {
            out.push(Word {
                start: ws[i].start,
                end: ws[i].end,
                norm: ws[i].norm.clone(),
            });
            i += 1;
            continue;
        };
        any = true;
        let mut digits = String::new();
        let start = ws[i].start;
        let mut end = ws[i].end;
        let mut cur = Some((v, tens));
        while let Some((mut v, tens)) = cur {
            end = ws[i].end;
            i += 1;
            if tens {
                if let Some((u @ 1..=9, false)) = ws.get(i).and_then(|w| number_word(&w.norm)) {
                    v += u;
                    end = ws[i].end;
                    i += 1;
                }
            }
            digits.push_str(&v.to_string());
            cur = ws.get(i).and_then(|w| number_word(&w.norm));
        }
        out.push(Word {
            start,
            end,
            norm: digits,
        });
    }
    any.then_some(out)
}

/// First letter, then the consonants with h/w/y dropped, c/q as k, z as s,
/// doubles merged: "quillbay" and "kwillbay" -> "klb".
fn skeleton(norm: &str) -> String {
    let mut out = String::new();
    for (i, c) in norm.chars().enumerate() {
        let c = match c {
            'c' | 'q' => 'k',
            'z' => 's',
            c => c,
        };
        if i > 0 && ("aeiouhwy".contains(c) || c.is_ascii_digit()) {
            continue;
        }
        if out.ends_with(c) {
            continue;
        }
        out.push(c);
    }
    out
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut d: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut p = d[0];
        d[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let t = d[j + 1];
            d[j + 1] = (d[j + 1] + 1).min(d[j] + 1).min(p + usize::from(x != y));
            p = t;
        }
    }
    d[b.len()]
}

/// Terms of at most this many letters match only the same letters.
const EXACT_ONLY_LEN: usize = 3;
/// Edit similarity that names a term on its own ("Marbelford").
const NEAR_SIMILARITY: f32 = 0.75;
/// Lower similarity that names a term when the consonant skeletons agree
/// ("sip-sip" / "ZipZip"), for skeletons of at least
/// [`MIN_SKELETON`] letters.
const SKELETON_SIMILARITY: f32 = 0.6;
const MIN_SKELETON: usize = 3;
/// A term this long is named from an opening of [`LONG_OPENING`] letters
/// ("hyperbolic drama" / "Hyperbolicorama"), scored [`LONG_SCORE`].
const LONG_TERM: usize = 12;
const LONG_OPENING: usize = 7;
const LONG_SCORE: f32 = 0.7;

/// A dictionary term, normalised once.
struct Term {
    chars: Vec<char>,
    skel: String,
}

impl Term {
    /// `None` for a term with fewer than 2 letters or digits ("C++", "C#"),
    /// which would otherwise match every standalone letter.
    fn new(norm: &str) -> Option<Self> {
        let chars: Vec<char> = norm.chars().collect();
        (chars.len() >= 2).then(|| Term {
            skel: skeleton(norm),
            chars,
        })
    }
}

/// A run of transcript words joined, normalised once for every term.
struct Window {
    chars: Vec<char>,
    skel: String,
}

impl Window {
    fn new(joined: &str) -> Self {
        Window {
            chars: joined.chars().collect(),
            skel: skeleton(joined),
        }
    }
}

/// How close `win` is to `term`; `None` when not close enough to name.
fn closeness(term: &Term, win: &Window) -> Option<f32> {
    let (t, w) = (&term.chars, &win.chars);
    if w == t {
        return Some(1.0);
    }
    // Short terms: only the same letters count. Otherwise the opening
    // sound must agree: "loom" is not a misheard "eLoom", nor "or a" a
    // misheard "Vo-Ra".
    if t.len() <= EXACT_ONLY_LEN
        || w.len() <= 2
        || win.skel.chars().next() != term.skel.chars().next()
    {
        return None;
    }
    // The skeleton ignores digits, so a term with digits needs the same
    // digits: "velk 50" is not a misheard "Velk42".
    let digits = |s: &[char]| s.iter().filter(|c| c.is_ascii_digit()).collect::<String>();
    if t.iter().any(char::is_ascii_digit) && digits(t) != digits(w) {
        return None;
    }
    let long = t.len().max(w.len());
    if long - t.len().min(w.len()) <= long / 3 + 1 {
        let sim = 1.0 - levenshtein(t, w) as f32 / long as f32;
        if sim >= NEAR_SIMILARITY
            || (sim >= SKELETON_SIMILARITY
                && win.skel.len() >= MIN_SKELETON
                && win.skel == term.skel)
        {
            return Some(sim);
        }
    }
    // A long word cut short or misheard after a clear opening.
    let prefix = t.iter().zip(w).take_while(|(a, b)| a == b).count();
    (t.len() >= LONG_TERM && prefix >= LONG_OPENING).then_some(LONG_SCORE)
}

/// The terms of `terms` worth naming in a prompt for `transcript`, closest
/// first (ties keep dictionary order), at most `cap`. Duplicates (ignoring
/// case) are named once. A term already spelled exactly is left out.
pub fn select_terms<'a>(terms: &[&'a str], transcript: &str, cap: usize) -> Vec<&'a str> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut picked: Vec<(f32, usize, &'a str)> = scores(terms, transcript, false)
        .into_iter()
        .enumerate()
        .filter(|&(i, _)| seen.insert(words(terms[i]).iter().map(|w| w.norm.as_str()).collect()))
        .filter_map(|(i, c)| c.map(|c| (c, i, terms[i])))
        .collect();
    picked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    picked.truncate(cap);
    picked.into_iter().map(|(_, _, t)| t).collect()
}

/// D212: the dictionary entries `transcript` comes near (D213: they lead
/// [`prompt_entries`]),
/// closest first, at most `cap`, as `(sound-alike, term)`: a term near the
/// transcript (plain or a replacement's target) is `(None, term)`; a
/// replacement whose sound-alike is near is `(Some(word), target)`. Exact
/// spellings count too: a short or odd term ("k9x") is otherwise what the
/// model "corrects" away. Snippets are never named.
pub fn select_entries<'a>(
    dict: &'a Dictionary,
    transcript: &str,
    cap: usize,
) -> Vec<(Option<&'a str>, &'a str)> {
    let spellings = entry_spellings(dict);
    let s: Vec<&str> = spellings.iter().map(|&(_, s)| s).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut picked: Vec<(f32, usize)> = scores(&s, transcript, true)
        .into_iter()
        .enumerate()
        .filter_map(|(i, c)| c.map(|c| (c, i)))
        .collect();
    // Closest first, so a pair listed twice keeps its best place.
    picked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    picked
        .into_iter()
        .map(|(_, i)| spellings[i].0)
        .filter(|&(k, t)| {
            seen.insert(format!(
                "{}\u{0}{}",
                k.unwrap_or("").to_lowercase(),
                t.to_lowercase()
            ))
        })
        .take(cap)
        .collect()
}

/// D213: the dictionary entries every cleanup prompt names, at most `cap`
/// terms. One term's entries travel together (its sound-alike pairs and its
/// plain word), and the cap counts terms, not lines. Order: terms this
/// transcript names ([`select_entries`], closest first), then the most
/// used ([`crate::dictionary::DictEntry::uses`], summed over the term's
/// entries), then the newest (latest in the list). With `cap` terms or
/// fewer, every entry is named, matched or not: speech-to-text keeps
/// inventing new spellings of a short term that no match finds. Snippets
/// are never named.
pub fn prompt_entries<'a>(
    dict: &'a Dictionary,
    transcript: &str,
    cap: usize,
) -> Vec<(Option<&'a str>, &'a str)> {
    struct Unit<'a> {
        key: String,
        items: Vec<(Option<&'a str>, &'a str)>,
        uses: u32,
        newest: usize,
    }
    let mut units: Vec<Unit<'a>> = Vec::new();
    for (i, e) in dict
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_snippet)
    {
        let term = e.term();
        let item = if term != e.word && spelling_key(term) != spelling_key(&e.word) {
            (Some(e.word.as_str()), term)
        } else {
            (None, term)
        };
        let key = spelling_key(term);
        let u = match units.iter().position(|u| u.key == key) {
            Some(p) => &mut units[p],
            None => {
                units.push(Unit {
                    key,
                    items: Vec::new(),
                    uses: 0,
                    newest: 0,
                });
                units.last_mut().expect("just pushed")
            }
        };
        let lower = |(k, t): (Option<&str>, &str)| (k.map(str::to_lowercase), t.to_lowercase());
        if !u.items.iter().any(|&x| lower(x) == lower(item)) {
            u.items.push(item);
        }
        u.uses = u.uses.saturating_add(e.uses);
        u.newest = i;
    }
    let matched: Vec<String> = select_entries(dict, transcript, usize::MAX)
        .into_iter()
        .map(|(_, t)| spelling_key(t))
        .collect();
    units.sort_by_key(|u| {
        (
            matched
                .iter()
                .position(|m| *m == u.key)
                .unwrap_or(usize::MAX),
            std::cmp::Reverse(u.uses),
            std::cmp::Reverse(u.newest),
        )
    });
    units.into_iter().take(cap).flat_map(|u| u.items).collect()
}

/// Does `text` hold a likely misspelling of an entry's term or sound-alike
/// ([`select_entries`] without exact spellings, which need no fix)?
pub fn misspells_an_entry(dict: &Dictionary, text: &str) -> bool {
    let s: Vec<&str> = entry_spellings(dict).iter().map(|&(_, s)| s).collect();
    scores(&s, text, false).iter().any(Option::is_some)
}

/// D213: does `dict` hold a term no match can find on a new spelling: at
/// most [`EXACT_ONLY_LEN`] letters or digits, or with a digit ("q4z")?
pub fn has_short_or_digit_term(dict: &Dictionary) -> bool {
    dict.entries.iter().filter(|e| !e.is_snippet).any(|e| {
        let norm: String = words(e.term()).into_iter().map(|w| w.norm).collect();
        norm.chars().count() <= EXACT_ONLY_LEN || norm.chars().any(|c| c.is_ascii_digit())
    })
}

/// Every spelling to match, with the prompt item it names: each
/// non-snippet entry's term, and a replacement's sound-alike (unless it
/// differs from the target only in case or spacing).
#[allow(clippy::type_complexity)]
fn entry_spellings(dict: &Dictionary) -> Vec<((Option<&str>, &str), &str)> {
    let key = spelling_key;
    let mut out = Vec::new();
    for e in dict.entries.iter().filter(|e| !e.is_snippet) {
        let term = e.term();
        out.push(((None, term), term));
        if term != e.word && key(term) != key(&e.word) {
            out.push(((Some(e.word.as_str()), term), e.word.as_str()));
        }
    }
    out
}

/// A spelling with case and spacing ignored: a sound-alike equal to its
/// target under it is no sound-alike.
pub(crate) fn spelling_key(s: &str) -> String {
    crate::postprocess::word_key(s)
        .to_lowercase()
        .replace(' ', "")
}

/// How close each of `terms` comes to a window of `transcript` (`None`:
/// not near). Without `keep_exact`, words spelled exactly as the term take
/// part in no window for it.
fn scores(terms: &[&str], transcript: &str, keep_exact: bool) -> Vec<Option<f32>> {
    let plain = words(transcript);
    let digits = with_spoken_digits(&plain);
    // Joined windows of k words, built once per word list and k for every
    // term.
    let mut windows: HashMap<(bool, usize), Vec<Window>> = HashMap::new();
    let mut out = Vec::with_capacity(terms.len());
    for &term in terms {
        let tw = words(term);
        let norm: String = tw.iter().map(|w| w.norm.as_str()).collect();
        let has_digit = norm.chars().any(|c| c.is_ascii_digit());
        let Some(t) = Term::new(&norm) else {
            out.push(None);
            continue;
        };
        let mut best: Option<f32> = None;
        // An entry with digits is also matched against the text with its
        // spoken numbers as digits.
        let lists = [
            (false, Some(&plain)),
            (true, digits.as_ref().filter(|_| has_digit)),
        ];
        for (as_digits, ws) in lists {
            let Some(ws) = ws else { continue };
            // Words already spelled as the entry take part in no window.
            let mut exact = vec![false; ws.len()];
            for (i, win) in ws.windows(tw.len()).enumerate() {
                if !keep_exact && &transcript[win[0].start..win[tw.len() - 1].end] == term {
                    exact[i..i + tw.len()].iter_mut().for_each(|e| *e = true);
                }
            }
            // Up to 3 words even for a one-word term: "kay b ex", "k nine x".
            for k in tw.len().saturating_sub(1).max(1)..=(tw.len() + 1).max(3) {
                let wins = windows.entry((as_digits, k)).or_insert_with(|| {
                    ws.windows(k)
                        .map(|win| {
                            Window::new(&win.iter().map(|w| w.norm.as_str()).collect::<String>())
                        })
                        .collect()
                });
                for (i, win) in wins.iter().enumerate() {
                    if exact[i..i + k].contains(&true) {
                        continue;
                    }
                    if let Some(c) = closeness(&t, win) {
                        best = Some(best.map_or(c, |b| b.max(c)));
                    }
                }
            }
        }
        out.push(best);
    }
    out
}

/// Is `phrase`, its words joined, one of `terms` in another spelling or a
/// near one? The rules ask before collapsing a repeated word, so that
/// "bop bop" for an entry BopBop reaches the cleanup intact.
pub fn names_a_term(terms: &[&str], phrase: &str) -> bool {
    let joined: String = words(phrase).iter().map(|w| w.norm.as_str()).collect();
    let win = Window::new(&joined);
    terms.iter().any(|term| {
        let norm: String = words(term).iter().map(|w| w.norm.as_str()).collect();
        Term::new(&norm).is_some_and(|t| closeness(&t, &win).is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictionary::DictEntry;

    fn sel<'a>(terms: &[&'a str], t: &str) -> Vec<&'a str> {
        select_terms(terms, t, MAX_PROMPT_TERMS)
    }

    #[test]
    fn names_misspelled_and_respaced_terms() {
        let terms = [
            "Quillmate",
            "Marbleford",
            "Vo-Ra",
            "ZipZip",
            "Kwill Bay",
            "Zentrova",
        ];
        assert_eq!(
            sel(&terms, "I opened quill mate on the train."),
            ["Quillmate"]
        );
        assert_eq!(
            sel(&terms, "Meet me in Marbelford at noon."),
            ["Marbleford"]
        );
        assert_eq!(sel(&terms, "The vora dropped again."), ["Vo-Ra"]);
        assert_eq!(sel(&terms, "Add it to sip-sip for Monday."), ["ZipZip"]);
        assert_eq!(
            sel(&terms, "I dictated this with quill bay."),
            ["Kwill Bay"]
        );
        assert_eq!(sel(&terms, "The zentroba invoice is late."), ["Zentrova"]);
    }

    fn entries<'a>(d: &'a Dictionary, t: &str) -> Vec<(Option<&'a str>, &'a str)> {
        select_entries(d, t, MAX_PROMPT_TERMS)
    }

    fn short_term_dict() -> Dictionary {
        Dictionary {
            entries: vec![
                DictEntry::word("k9x"),
                DictEntry::replacement("kay nine ex", "k9x"),
                DictEntry::replacement("canine x", "k9x"),
                DictEntry::replacement("zephyr", "Zephyr"),
                DictEntry::snippet("my sig", "Best, Me"),
                DictEntry::word("Quillmate"),
            ],
        }
    }

    #[test]
    fn prompt_entries_name_a_short_term_on_an_unseen_variant() {
        let d = Dictionary {
            entries: vec![
                DictEntry::word("q4z"),
                DictEntry::replacement("cue for zed", "q4z"),
                DictEntry::snippet("my sig", "Best"),
            ],
        };
        // No spelling near q4z: the term and its sound-alike still go.
        assert_eq!(
            prompt_entries(&d, "send the queue forest now", MAX_PROMPT_TERMS),
            [(None, "q4z"), (Some("cue for zed"), "q4z")]
        );
    }

    #[test]
    fn prompt_entries_rank_matched_then_used_then_newest() {
        let mut d = Dictionary {
            entries: (0..25)
                .map(|i| DictEntry::word(&format!("Zorbex{i}")))
                .collect(),
        };
        d.entries[3].uses = 5;
        d.entries[7].uses = 9;
        d.entries
            .push(DictEntry::replacement("marbel ford", "Marbleford"));
        let got = prompt_entries(&d, "Meet me in Marbelford.", 20);
        assert_eq!(got.len(), 20);
        assert_eq!(got[0], (Some("marbel ford"), "Marbleford"), "matched first");
        assert_eq!(got[1], (None, "Zorbex7"));
        assert_eq!(got[2], (None, "Zorbex3"));
        // Then newest first: 24, 23, ...
        assert_eq!(got[3], (None, "Zorbex24"));
        assert_eq!(got[19], (None, "Zorbex8"));
        // A term's entries count once against the cap.
        let mut d = Dictionary {
            entries: vec![DictEntry::word("q4z"), DictEntry::word("Vellmar")],
        };
        d.entries
            .push(DictEntry::replacement("cue four zee", "q4z"));
        d.entries[0].uses = 3;
        assert_eq!(
            prompt_entries(&d, "hello", 1),
            [(None, "q4z"), (Some("cue four zee"), "q4z")]
        );
    }

    #[test]
    fn a_short_term_is_named_when_spelled_exactly() {
        let d = short_term_dict();
        assert_eq!(entries(&d, "Deploy k9x now."), [(None, "k9x")]);
        assert_eq!(entries(&d, "Deploy K9X now."), [(None, "k9x")]);
    }

    #[test]
    fn a_sound_alike_and_its_variants_name_the_pair() {
        let d = short_term_dict();
        let pair = (Some("kay nine ex"), "k9x");
        for t in [
            "Push it to kay nine ex today.",   // the sound-alike itself
            "Push it to kaynine ex today.",    // spaced differently
            "Push it to kay nine x today.",    // split / shortened
            "Push it to kay nine exes today.", // suffixed
            "Push it to Kay-Nine-Ex today.",   // punctuated
        ] {
            assert!(entries(&d, t).contains(&pair), "{t}: {:?}", entries(&d, t));
        }
        assert_eq!(entries(&d, "the canines bark"), [(Some("canine x"), "k9x")]);
    }

    #[test]
    fn unrelated_entries_and_snippets_stay_out() {
        let d = short_term_dict();
        assert!(entries(&d, "We walked to the market and bought gravel.").is_empty());
        assert!(entries(&d, "add my sig please").is_empty());
        // A case-only replacement is a plain term.
        assert_eq!(entries(&d, "zephyr is up"), [(None, "Zephyr")]);
    }

    #[test]
    fn entries_closest_first_and_capped() {
        let d = short_term_dict();
        let t = "k9x and quilmate and kay nine x";
        assert_eq!(
            entries(&d, t),
            [
                (None, "k9x"),
                (Some("kay nine ex"), "k9x"),
                (None, "Quillmate"),
                (Some("canine x"), "k9x"),
            ]
        );
        assert_eq!(select_entries(&d, t, 3).len(), 3);
        // Several entries with one target name it once.
        assert_eq!(entries(&d, "k9x, k9x"), [(None, "k9x")]);
        assert_eq!(select_entries(&d, t, 1), [(None, "k9x")]);
        assert!(select_entries(&d, t, 0).is_empty());
    }

    #[test]
    fn a_one_word_entry_matches_three_spoken_words() {
        let d = Dictionary {
            entries: vec![
                DictEntry::word("k9x"),
                DictEntry::replacement("kaybex", "Q7v"),
            ],
        };
        assert_eq!(entries(&d, "ship k nine x today"), [(None, "k9x")]);
        assert_eq!(
            entries(&d, "ship kay b ex today"),
            [(Some("kaybex"), "Q7v")]
        );
        // Three ordinary words still name nothing.
        assert!(entries(&d, "a cat and a dog ran by").is_empty());
    }

    #[test]
    fn a_spacing_only_replacement_is_a_plain_term() {
        let d = Dictionary {
            entries: vec![DictEntry::replacement("quill mate", "Quillmate")],
        };
        assert_eq!(entries(&d, "open quill mate"), [(None, "Quillmate")]);
    }

    #[test]
    fn an_exactly_spelled_entry_needs_no_fix() {
        let d = short_term_dict();
        assert!(!misspells_an_entry(&d, "Deploy k9x and Quillmate."));
        assert!(misspells_an_entry(&d, "Push it to kaynine ex."));
    }

    #[test]
    fn short_or_digit_terms_are_found() {
        let d = |w: &str| Dictionary {
            entries: vec![DictEntry::word("Quillmate"), DictEntry::word(w)],
        };
        assert!(has_short_or_digit_term(&d("Vex")));
        assert!(has_short_or_digit_term(&d("Velk42")));
        assert!(!has_short_or_digit_term(&d("Marbleford")));
        let snippet = Dictionary {
            entries: vec![DictEntry::snippet("q4", "body")],
        };
        assert!(!has_short_or_digit_term(&snippet));
    }

    #[test]
    fn prompt_entries_group_a_term_across_spacing() {
        let d = Dictionary {
            entries: vec![
                DictEntry::word("Quillmate"),
                DictEntry::word("Vellmar"),
                DictEntry::replacement("kwil mate", "Quill mate"),
            ],
        };
        assert_eq!(
            prompt_entries(&d, "hello", 1),
            [(None, "Quillmate"), (Some("kwil mate"), "Quill mate")]
        );
    }

    #[test]
    fn a_long_word_is_named_from_its_opening() {
        let terms = ["Hyperbolicorama"];
        assert_eq!(
            sel(&terms, "That was hyperbolic drama, honestly."),
            ["Hyperbolicorama"]
        );
    }

    #[test]
    fn exact_spellings_and_unrelated_words_name_nothing() {
        let terms = ["Quillmate", "ZipZip", "Kwill Bay", "Gradle", "VEX"];
        assert!(sel(&terms, "Quillmate and ZipZip both synced.").is_empty());
        assert!(sel(&terms, "Kwill Bay typed this.").is_empty());
        assert!(sel(&terms, "We walked to the market and bought gravel.").is_empty());
        // Three letters: only the same letters (another case) count.
        assert!(sel(&terms, "The vet was very kind.").is_empty());
        assert_eq!(sel(&terms, "Open vex and check."), ["VEX"]);
        assert!(sel(&terms, "").is_empty());
        // A near spelling with another opening sound is another word.
        let t = "Her loom was busy, or a friend's was.";
        assert!(sel(&["eLoom", "Vo-Ra"], t).is_empty());
    }

    #[test]
    fn a_wrong_spelling_next_to_a_right_one_is_still_named() {
        assert_eq!(
            sel(&["ZipZip"], "ZipZip, I mean zip zip, is open."),
            ["ZipZip"]
        );
    }

    #[test]
    fn closest_first_capped_and_deduplicated() {
        let terms = ["Brightloom", "Quillmate", "quillmate", "Marbleford"];
        let t = "Use brightlume, quillmate and marbleford.";
        assert_eq!(sel(&terms, t), ["Quillmate", "Marbleford", "Brightloom"]);
        assert_eq!(select_terms(&terms, t, 2), ["Quillmate", "Marbleford"]);
        assert!(select_terms(&terms, t, 0).is_empty());
    }

    #[test]
    fn a_term_of_one_letter_and_symbols_matches_nothing() {
        assert!(sel(&["C++", "C#"], "Plan C is to write it in c.").is_empty());
        assert_eq!(sel(&["C++", "Go2"], "We wrote it in go 2."), ["Go2"]);
    }

    #[test]
    fn an_entry_with_digits_is_named_when_its_number_is_said_as_words() {
        // Made-up entries (D67).
        assert_eq!(sel(&["Zorb9"], "Open zorb nine and check."), ["Zorb9"]);
        assert_eq!(
            sel(&["Velk42"], "The velk forty two build is out."),
            ["Velk42"]
        );
        assert_eq!(
            sel(&["Pelto3"], "Ship it on pelto three tonight."),
            ["Pelto3"]
        );
        // Another number, or the words alone, are another word.
        assert!(sel(&["Velk42"], "The velk fifty build is out.").is_empty());
        assert!(sel(&["Zorb9"], "Two zorbs and nine cats.").is_empty());
        // An entry without digits never matches number words.
        assert!(sel(&["Tenfold"], "Ten folders arrived.").is_empty());
    }

    #[test]
    fn an_entry_with_digits_needs_exactly_its_digits() {
        // Made-up entries (D67). Other digits name nothing.
        assert!(sel(&["Velk42"], "The velk forty three build is out.").is_empty());
        assert!(sel(&["Velk42"], "The velk four build is out.").is_empty());
        // Merged number words ("three twelve" -> 312) match only an entry
        // with exactly those digits.
        assert_eq!(
            sel(&["Rho312"], "Flash rho three twelve first."),
            ["Rho312"]
        );
        assert!(sel(&["Rho31"], "Flash rho three twelve first.").is_empty());
        assert!(sel(&["Rho312"], "Flash rho three eleven first.").is_empty());
        assert!(sel(&["Rho3"], "Flash rho three twelve first.").is_empty());
    }

    #[test]
    fn an_entry_that_is_a_word_plus_a_number_is_named_in_prose_too() {
        // Known limit: "win ten dollars" holds the entry Win10's word and
        // number, so the entry is named, as it already was when the speech
        // model wrote "win 10 dollars" (D64). Naming only lists it on the
        // DICTIONARY line; the prompt keeps a word used in its ordinary
        // sense, so the model decides.
        assert_eq!(sel(&["Win10"], "You could win ten dollars."), ["Win10"]);
        assert_eq!(sel(&["Win10"], "You could win 10 dollars."), ["Win10"]);
        // Without the entry's word nothing is named.
        assert!(sel(&["Win10"], "We got ten dollars back.").is_empty());
    }

    #[test]
    fn spoken_numbers_become_one_digit_word() {
        let norms = |t: &str| -> Vec<String> {
            with_spoken_digits(&words(t))
                .map(|ws| ws.into_iter().map(|w| w.norm).collect())
                .unwrap_or_default()
        };
        assert_eq!(norms("x eighty six"), ["x", "86"]);
        assert_eq!(norms("three twelve now"), ["312", "now"]);
        assert_eq!(norms("forty"), ["40"]);
        assert_eq!(norms("twenty ten"), ["2010"]);
        assert!(norms("no numbers here").is_empty());
    }

    #[test]
    fn a_repeated_word_names_a_term_only_when_joined_it_is_one() {
        assert!(names_a_term(&["BopBop"], "bop bop"));
        assert!(names_a_term(&["Bop Bop"], "bop, bop"));
        assert!(!names_a_term(&["BopBop"], "the the"));
        assert!(!names_a_term(&["Quillmate"], "bop bop"));
        assert!(!names_a_term(&[], "bop bop"));
    }

    #[test]
    fn skeleton_merges_vowels_and_soft_letters() {
        assert_eq!(skeleton("quillbay"), skeleton("kwillbay"));
        assert_eq!(skeleton("sipsip"), skeleton("zipzip"));
        assert_ne!(skeleton("kilobyte"), skeleton("kwillbay"));
    }
}
