//! Shared dictionary / snippet export format: `[{word, replacement, isSnippet}]`.
//!
//! Matches the Android Room `dictionary_words` table and the Windows app's
//! dictionary. An entry with no replacement is a pure vocabulary word (ASR
//! bias only); with a replacement it is a deterministic rewrite; with
//! `isSnippet` the replacement is an expansion body.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictEntry {
    pub word: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<String>,
    #[serde(default)]
    pub is_snippet: bool,
    /// D213: finished dictations whose text held this entry's term
    /// ([`Dictionary::used_in`]); ranks the entry for the cleanup prompt.
    /// Missing in older files (0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub uses: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl DictEntry {
    pub fn word(w: &str) -> Self {
        Self {
            word: w.into(),
            replacement: None,
            is_snippet: false,
            uses: 0,
        }
    }
    pub fn replacement(w: &str, r: &str) -> Self {
        Self {
            word: w.into(),
            replacement: Some(r.into()),
            is_snippet: false,
            uses: 0,
        }
    }
    pub fn snippet(w: &str, body: &str) -> Self {
        Self {
            word: w.into(),
            replacement: Some(body.into()),
            is_snippet: true,
            uses: 0,
        }
    }
    /// The spelling the user wants: the replacement, else the word.
    pub fn term(&self) -> &str {
        self.replacement.as_deref().unwrap_or(&self.word)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Dictionary {
    pub entries: Vec<DictEntry>,
}

impl Dictionary {
    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("dictionary serializes")
    }

    /// Words that should bias the ASR: plain words and the *target* of
    /// replacements (the spelling the user wants). Snippet bodies are not
    /// vocabulary.
    pub fn vocabulary(&self) -> Vec<&str> {
        self.entries
            .iter()
            .filter(|e| !e.is_snippet)
            .map(DictEntry::term)
            .collect()
    }

    /// D213: the indices of the non-snippet entries whose term (the
    /// replacement, else the word) is in `text` as whole words, case
    /// ignored. Each finished dictation adds 1 to their `uses` (both apps
    /// call this on the final text).
    pub fn used_in(&self, text: &str) -> Vec<usize> {
        let hay = text.to_lowercase();
        let is_word = |t: &str| {
            !t.is_empty()
                && hay.match_indices(t).any(|(i, m)| {
                    !hay[..i]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_alphanumeric)
                        && !hay[i + m.len()..]
                            .chars()
                            .next()
                            .is_some_and(char::is_alphanumeric)
                })
        };
        // One use per term and dictation, however many entries share it.
        let mut seen = std::collections::HashSet::new();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_snippet && is_word(&e.term().trim().to_lowercase()))
            .filter(|(_, e)| seen.insert(crate::cleanup::terms::spelling_key(e.term())))
            .map(|(i, _)| i)
            .collect()
    }
}

/// The dictionary a dictation uses: the user's `personal` entries, then the
/// server's `team` entries (murmur-server's team dictionary) that no
/// personal entry already has. "The same word" is
/// [`crate::postprocess::word_key`] (case and spacing ignored), so a
/// personal entry wins over a team entry on the same word whatever either
/// replaces it with. Team snippets and blank team words are dropped (the
/// server never sends them; this guards an old or hand-edited cache), and a
/// team word listed twice keeps its first entry. Every client merges here
/// (Android: `TeamDictionary.merge`, checked against the same vectors)
/// before it starts a session, so the on-device engine, the server route
/// and the AI cleanup all get one list in `SessionConfig.dictionary`.
pub fn with_team(personal: &[DictEntry], team: &[DictEntry]) -> Dictionary {
    use std::collections::HashSet;
    let key = crate::postprocess::word_key;
    let mut seen: HashSet<String> = personal.iter().map(|e| key(&e.word)).collect();
    let mut entries = personal.to_vec();
    for e in team {
        if e.is_snippet {
            continue;
        }
        let k = key(&e.word);
        if k.is_empty() || !seen.insert(k) {
            continue;
        }
        entries.push(DictEntry {
            word: e.word.trim().to_string(),
            replacement: e
                .replacement
                .as_deref()
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .map(str::to_string),
            is_snippet: false,
            uses: 0,
        });
    }
    Dictionary { entries }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shared_json_format() {
        let json = r#"[
            {"word": "zephyr", "replacement": "Zephyr", "isSnippet": false},
            {"word": "my address", "replacement": "1 Main St", "isSnippet": true},
            {"word": "Kubernetes"}
        ]"#;
        let d = Dictionary::from_json(json).unwrap();
        assert_eq!(d.entries.len(), 3);
        assert_eq!(d.entries[0].replacement.as_deref(), Some("Zephyr"));
        assert!(d.entries[1].is_snippet);
        assert!(!d.entries[2].is_snippet);
        assert_eq!(d.entries[2].replacement, None);
    }

    #[test]
    fn serializes_camel_case_is_snippet() {
        let d = Dictionary {
            entries: vec![DictEntry::snippet("sig", "Best, Me")],
        };
        let s = d.to_json();
        assert!(s.contains("\"isSnippet\":true"), "{s}");
    }

    #[test]
    fn vocabulary_lists_words_and_replacements_without_snippet_bodies() {
        let d = Dictionary {
            entries: vec![
                DictEntry::word("Kubernetes"),
                DictEntry::replacement("zephyr", "Zephyr"),
                DictEntry::snippet("my address", "1 Main Street, Springfield"),
            ],
        };
        assert_eq!(d.vocabulary(), vec!["Kubernetes", "Zephyr"]);
    }

    #[test]
    fn used_in_finds_whole_terms_case_ignored() {
        let d = Dictionary {
            entries: vec![
                DictEntry::word("q4z"),
                DictEntry::replacement("cue for zed", "Vellmar"),
                DictEntry::snippet("vellmar", "body"),
                DictEntry::word("Kwill Bay"),
                DictEntry::word("orb"),
            ],
        };
        assert_eq!(d.used_in("Ship Q4Z to vellmar, via kwill bay."), [0, 1, 3]);
        // A term with several entries (any spacing) counts once.
        let d = Dictionary {
            entries: vec![
                DictEntry::word("Quillmate"),
                DictEntry::replacement("quill mate", "Quill mate"),
                DictEntry::replacement("kwil mate", "Quillmate"),
            ],
        };
        assert_eq!(d.used_in("the quill mate notes"), [1]);
        assert_eq!(d.used_in("the Quillmate notes"), [0]);
        // Inside a longer word is not a use.
        assert!(d.used_in("q4zz and orbit").is_empty());
    }

    #[test]
    fn uses_persist_and_old_files_load() {
        let old = Dictionary::from_json(r#"[{"word":"q4z"}]"#).unwrap();
        assert_eq!(old.entries[0].uses, 0);
        assert!(
            !old.to_json().contains("uses"),
            "a zero count is not written"
        );
        let mut d = old;
        for i in d.used_in("q4z again") {
            d.entries[i].uses += 1;
        }
        let back = Dictionary::from_json(&d.to_json()).unwrap();
        assert_eq!(back.entries[0].uses, 1);
    }
}
