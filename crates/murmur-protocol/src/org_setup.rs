//! Organization setup v1 (D214): the settings a new person's app starts
//! with, written once by the server's admin and handed to every signed-in
//! app. Defaults the app applies once, never enforced policy.
//!
//! | Method + path | Request | Answer |
//! |---|---|---|
//! | `GET` [`PATH_ORG_SETUP`] (any key) | `If-None-Match` optional | 200 [`OrgSetup`] + `ETag`, or 304 |
//!
//! Same transport, key, errors ([`crate::admin::AdminError`]) and D112
//! throttle as the admin API. 404 `not_found` = no setup file, `auth_off` =
//! a server without keys, no error body = an older server; 500
//! `server_error` = a broken file the server never had a good version of.
//!
//! The server reads the file strictly: an unknown entry is an error, so
//! nothing outside [`OrgSetup`] (keys, addresses, certificate pins, scripts,
//! consent) can be handed out. A client reads the answer with
//! [`OrgSetup::known`], which leaves out what it doesn't know.

use murmur_core::config::CleanupLevel;
use murmur_core::engines::{Engine, Function, Functions};
use serde::{Deserialize, Deserializer, Serialize};

/// The setup document, for any active key (`GET`, conditional with `ETag`).
pub const PATH_ORG_SETUP: &str = "/v1/org-setup";
/// Longest organization name, in characters.
pub const MAX_NAME_CHARS: usize = 100;
/// Longest speech model folder path, in characters.
const MAX_FOLDER_CHARS: usize = 1024;
/// The AI server's time limit range (ms), the apps' "Give up after".
pub const AI_TIMEOUT_RANGE_MS: (u64, u64) = (800, 30_000);

/// Everything a setup file can set. Every entry is optional; a missing one
/// leaves the app's own setting alone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OrgSetup {
    /// The organization's name, as the app shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Dictation languages (`en`, `he`); empty = Automatic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub languages: Option<Vec<String>>,
    /// AI cleanup strength; `none` = no AI, the formatting rules only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleanup_level: Option<CleanupLevel>,
    /// The meeting summary's instructions, plain text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary_prompt: Option<String>,
    /// Engine per function. An engine is not consent: OpenRouter still asks.
    #[serde(
        skip_serializing_if = "Functions::is_empty",
        deserialize_with = "strict_functions"
    )]
    pub engines: Functions,
    /// The AI server's models. Its address is `hello_ok.ai_server`.
    #[serde(skip_serializing_if = "AiSetup::is_empty")]
    pub ai: AiSetup,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech_model_source: Option<SpeechModelSource>,
}

/// Models of the AI server (OpenAI-compatible), by the names it lists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AiSetup {
    /// AI cleanup, commands, translate, summaries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_model: Option<String>,
    /// Speech to text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech_model: Option<String>,
    /// Read aloud.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_model: Option<String>,
    /// How long AI cleanup waits ([`AI_TIMEOUT_RANGE_MS`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl AiSetup {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Where the device's own speech model comes from: one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechModelSource {
    /// A folder on the PC (`C:\…` or a `\\server\share`).
    Folder(String),
    /// A model id of this server's library (`murmur_protocol::library`).
    Library(String),
}

/// [`Functions`] whose unknown names are errors, not dropped.
fn strict_functions<'de, D: Deserializer<'de>>(d: D) -> Result<Functions, D::Error> {
    std::collections::BTreeMap::<Function, Engine>::deserialize(d).map(Functions)
}

/// An AI server's model names are free text (`gpt-4o`, `Qwen/Qwen2.5-7B`,
/// `ollama/llama3:8b`): 1-256 characters, no whitespace or control
/// characters.
pub fn valid_ai_model_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// `s` is one line of 1 to `max` characters.
fn check_line(entry: &str, s: &str, max: usize) -> Result<(), String> {
    if s.trim().is_empty() || s.chars().count() > max || s.chars().any(char::is_control) {
        return Err(format!("{entry} must be one line of 1-{max} characters"));
    }
    Ok(())
}

impl OrgSetup {
    /// The first entry whose value no app can use, named in a sentence.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(n) = &self.name {
            check_line("name", n, MAX_NAME_CHARS)?;
        }
        for l in self.languages.iter().flatten() {
            if !((2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase())) {
                return Err(format!(
                    "languages: {l:?} is not a language code like \"en\" or \"he\" ([] = Automatic)"
                ));
            }
        }
        if let Some(p) = &self.summary_prompt {
            let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t');
            if p.trim().is_empty() || p.chars().any(odd) {
                return Err("summary_prompt must be plain text, not empty".into());
            }
        }
        self.engines
            .validate()
            .map_err(|e| format!("engines: {e}"))?;
        for (entry, m) in [
            ("ai.chat_model", &self.ai.chat_model),
            ("ai.speech_model", &self.ai.speech_model),
            ("ai.voice_model", &self.ai.voice_model),
        ] {
            if m.as_deref().is_some_and(|m| !valid_ai_model_id(m)) {
                return Err(format!(
                    "{entry} must be a model name as the AI server lists it, without spaces"
                ));
            }
        }
        let (lo, hi) = AI_TIMEOUT_RANGE_MS;
        if self.ai.timeout_ms.is_some_and(|t| !(lo..=hi).contains(&t)) {
            return Err(format!("ai.timeout_ms must be {lo}-{hi}"));
        }
        match &self.speech_model_source {
            Some(SpeechModelSource::Folder(f)) => {
                check_line("speech_model_source.folder", f, MAX_FOLDER_CHARS)?;
                let drive =
                    matches!(f.as_bytes(), [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic());
                if !drive && !f.starts_with(r"\\") {
                    return Err(r"speech_model_source.folder must be a full Windows path like 'C:\Models\parakeet' (in single quotes)".into());
                }
            }
            Some(SpeechModelSource::Library(id)) if !crate::library::is_safe_name(id) => {
                return Err("speech_model_source.library must be a model id from `murmur-server library list`".into());
            }
            _ => {}
        }
        Ok(())
    }

    /// `doc` as a whole, or why not.
    fn check(doc: serde_json::Value) -> Result<Self, String> {
        let s: Self = serde_json::from_value(doc).map_err(|e| e.to_string())?;
        s.validate()?;
        Ok(s)
    }

    /// The client's reading of a server's document: each entry is taken or
    /// left on its own, so one this build doesn't know (a newer server's)
    /// never costs the others.
    pub fn known(doc: &serde_json::Value) -> Self {
        let mut kept = serde_json::json!({});
        let mut out = Self::default();
        let mut keep = |set: &dyn Fn(&mut serde_json::Value)| {
            let mut next = kept.clone();
            set(&mut next);
            if let Ok(s) = Self::check(next.clone()) {
                (kept, out) = (next, s);
            }
        };
        for (k, v) in doc.as_object().into_iter().flatten() {
            match v.as_object() {
                Some(table) => {
                    for (entry, x) in table {
                        keep(&|d| d[k][entry] = x.clone());
                    }
                }
                None => keep(&|d| d[k] = v.clone()),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn full() -> serde_json::Value {
        json!({
            "name": "Example Org",
            "languages": ["en", "he"],
            "cleanup_level": "light",
            "summary_prompt": "Decisions first.\nThen who does what.",
            "engines": {
                "speech": "device", "meetings": "server", "cleanup": "own_ai",
                "commands": "own_ai", "translate": "openrouter", "read_aloud": "device",
                "summaries": "off"
            },
            "ai": {
                "chat_model": "example/chat-8b", "speech_model": "example-stt",
                "voice_model": "example-tts", "timeout_ms": 15000
            },
            "speech_model_source": {"library": "parakeet-tdt-0.6b-v2-int8"}
        })
    }

    #[test]
    fn every_entry_round_trips() {
        let doc = full();
        let s = OrgSetup::check(doc.clone()).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap(), doc);
        assert_eq!(OrgSetup::known(&doc), s);
        // Each entry alone too, and the other speech model source.
        for (k, v) in doc.as_object().unwrap() {
            let one = json!({ k: v });
            let s = OrgSetup::check(one.clone()).unwrap();
            assert_eq!(serde_json::to_value(&s).unwrap(), one);
        }
        for f in [r"C:\Models\parakeet", r"\\files\models\parakeet"] {
            let one = json!({"speech_model_source": {"folder": f}});
            let s = OrgSetup::check(one.clone()).unwrap();
            assert_eq!(serde_json::to_value(&s).unwrap(), one);
        }
        // Automatic is said, not left out.
        let auto = json!({"languages": []});
        let s = OrgSetup::check(auto.clone()).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap(), auto);
        assert_eq!(
            serde_json::to_value(OrgSetup::default()).unwrap(),
            json!({})
        );
    }

    #[test]
    fn a_bad_value_is_refused_by_name() {
        for (doc, says) in [
            (json!({"name": " "}), "name"),
            (json!({"name": "a\nb"}), "name"),
            (json!({"name": "x".repeat(MAX_NAME_CHARS + 1)}), "name"),
            (json!({"languages": ["English"]}), "English"),
            (json!({"languages": ["auto"]}), "auto"),
            (json!({"cleanup_level": "max"}), "max"),
            (json!({"summary_prompt": ""}), "summary_prompt"),
            (json!({"summary_prompt": "a\u{0}b"}), "summary_prompt"),
            (json!({"engines": {"telepathy": "device"}}), "telepathy"),
            (json!({"engines": {"speech": "quantum"}}), "quantum"),
            (json!({"engines": {"commands": "server"}}), "Commands"),
            (json!({"ai": {"chat_model": "two words"}}), "ai.chat_model"),
            (json!({"ai": {"speech_model": ""}}), "ai.speech_model"),
            (json!({"ai": {"voice_model": " "}}), "ai.voice_model"),
            (json!({"ai": {"timeout_ms": 799}}), "ai.timeout_ms"),
            (json!({"ai": {"timeout_ms": 30001}}), "ai.timeout_ms"),
            (
                json!({"speech_model_source": {"folder": "models/parakeet"}}),
                "speech_model_source.folder",
            ),
            // `"C:\temp"` in double quotes is a tab.
            (
                json!({"speech_model_source": {"folder": "C:\temp"}}),
                "speech_model_source.folder",
            ),
            (
                json!({"speech_model_source": {"library": "../keys.json"}}),
                "speech_model_source.library",
            ),
            (json!({"speech_model_source": {"url": "x"}}), "url"),
        ] {
            let e = OrgSetup::check(doc.clone()).unwrap_err();
            assert!(e.contains(says), "{doc}: {e}");
            assert_eq!(OrgSetup::known(&doc), OrgSetup::default(), "{doc}");
        }
        let both = json!({"speech_model_source": {"folder": r"C:\m", "library": "m"}});
        assert!(OrgSetup::check(both).is_err());
    }

    #[test]
    fn a_client_keeps_what_it_knows_of_a_newer_document() {
        let mut doc = full();
        doc["hologram"] = json!(true);
        doc["future"] = json!({"a": 1});
        doc["engines"]["telepathy"] = json!("device");
        doc["engines"]["calls"] = json!("quantum");
        doc["ai"]["image_model"] = json!("x");
        assert_eq!(
            OrgSetup::known(&doc),
            OrgSetup::check(full()).unwrap(),
            "the known entries survive"
        );
        doc["cleanup_level"] = json!("extreme");
        let s = OrgSetup::known(&doc);
        assert_eq!((s.cleanup_level, s.name.is_some()), (None, true));
        assert_eq!(OrgSetup::known(&json!([1])), OrgSetup::default());
    }
}
