//! Organization setup v1 (D214): the settings a new person's app starts
//! with, written once by the server's admin and handed to every signed-in
//! app. Defaults for the app to start from, never enforced policy.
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
//! Both sides read a document entry by entry with [`OrgSetup::read`]. The
//! server refuses a file with any [`Refused`] entry, so nothing outside
//! [`OrgSetup`] (keys, addresses, certificate pins, scripts, consent) can be
//! handed out. A client goes on without the refused ones: a newer server may
//! send entries it doesn't know.
//!
//! An admin may paste a key anywhere in the file, so neither [`Refused`] nor
//! `Debug` ever holds a value from it.

use std::fmt;

use murmur_core::config::CleanupLevel;
use murmur_core::engines::{Engine, Function, Functions};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::MAX_SUMMARY_PROMPT_CHARS;

/// The setup document, for any active key (`GET`, conditional with `ETag`).
pub const PATH_ORG_SETUP: &str = "/v1/org-setup";
/// Longest organization name, in characters.
pub const MAX_NAME_CHARS: usize = 100;
/// Longest speech model folder path, in characters.
const MAX_FOLDER_CHARS: usize = 1024;
/// The AI server's time limit range (ms), the apps' "Give up after".
pub const AI_TIMEOUT_RANGE_MS: (u64, u64) = (800, 30_000);
/// The phone's bubble size, in percent, and its step.
const BUBBLE_SIZE_RANGE: (u32, u32) = (75, 150);
const BUBBLE_SIZE_STEP: u32 = 5;
/// The phone's longest dictation, in minutes.
const DICTATION_RANGE_MIN: (u32, u32) = (1, 20);
/// The choices of the phone's History page (`RetryLogic.KEEP_CHOICES`): it
/// would show another number as one of these.
const KEEP_RECORDINGS: [u32; 6] = [0, 5, 10, 20, 50, 100];
/// The entries that are tables of entries.
const TABLES: [&str; 5] = [
    "engines",
    "ai",
    "openrouter",
    "speech_model_source",
    "android",
];

/// Everything a setup file can set. Every entry is optional; a missing one
/// leaves the app's own setting alone.
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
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
    /// The meeting summary's instructions, plain text of at most
    /// [`MAX_SUMMARY_PROMPT_CHARS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary_prompt: Option<String>,
    /// Engine per function; never Calls, which only run on the device. An
    /// engine is not consent: OpenRouter still asks.
    #[serde(skip_serializing_if = "Functions::is_empty")]
    pub engines: Functions,
    /// The AI server's models. Its address is `hello_ok.ai_server`.
    #[serde(skip_serializing_if = "AiSetup::is_empty")]
    pub ai: AiSetup,
    #[serde(skip_serializing_if = "OpenRouterSetup::is_empty")]
    pub openrouter: OpenRouterSetup,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech_model_source: Option<SpeechModelSource>,
    /// The phone app's own settings (D251); Windows doesn't use them.
    #[serde(skip_serializing_if = "AndroidSetup::is_empty")]
    pub android: AndroidSetup,
}

/// No values: even a valid model name may be a key pasted in the wrong place.
impl fmt::Debug for OrgSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OrgSetup").finish_non_exhaustive()
    }
}

/// Models of the AI server (OpenAI-compatible), by the names it lists.
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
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

/// OpenRouter's settings (D251). Never consent or privacy: those are the
/// person's.
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
pub struct OpenRouterSetup {
    /// AI cleanup's model, `author/model` ([`valid_openrouter_model_id`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleanup_model: Option<String>,
}

impl OpenRouterSetup {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The Android app's look and behaviour (D251).
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
pub struct AndroidSetup {
    /// Percent, in [`BUBBLE_SIZE_RANGE`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bubble_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shrink_to_dot: Option<bool>,
    /// `system`, `light` or `dark`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Keep the Hebrew and the default speech model loaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_both_languages: Option<bool>,
    /// In [`DICTATION_RANGE_MIN`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_dictation_minutes: Option<u32>,
    /// How many of the newest dictations keep their recording, one of
    /// [`KEEP_RECORDINGS`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_recordings: Option<u32>,
}

impl AndroidSetup {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Where the device's own speech model comes from: one of the two.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechModelSource {
    /// A folder on the PC (`C:\…` or a `\\server\share`).
    Folder(String),
    /// A model id of this server's library (`murmur_protocol::library`).
    Library(String),
}

/// An entry [`OrgSetup::read`] left out. Its `Display` is a sentence that
/// names the entry and what it takes, never what it held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The table the entry is in, `""` = none.
    pub table: String,
    pub entry: String,
    why: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dot = if self.table.is_empty() { "" } else { "." };
        // Escaped: a quoted name may hold a line break.
        let entry = self.entry.escape_debug();
        write!(f, "`{}{dot}{entry}` {}", self.table, self.why)
    }
}

/// An AI server's model names are free text (`gpt-4o`, `Qwen/Qwen2.5-7B`,
/// `ollama/llama3:8b`): 1-256 characters, no whitespace or control
/// characters.
pub fn valid_ai_model_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The one check of an OpenRouter model id, for the apps, the router, the
/// OpenRouter client (it goes in a URL) and the setup file:
/// `^[a-z0-9._~/-]+(:[a-z]+)*$`, at most 128 characters, without empty, `.`
/// or `..` path parts.
pub fn valid_openrouter_model_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 {
        return false;
    }
    let mut parts = id.split(':');
    let head = parts.next().unwrap_or("");
    head.split('/').all(|p| !["", ".", ".."].contains(&p))
        && head
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._~/-".contains(&b))
        && parts.all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase()))
}

/// Unicode's invisible direction marks and zero-width characters: they can
/// make a folder, a name or an address read as another one, and a person
/// decides by what they read (D222, D224, D226). Not the two joiners (U+200C,
/// U+200D): some scripts and emoji need them.
pub fn hides_text(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// `s` is one line of 1 to `max` characters that shows as it is.
fn one_line(s: &str, max: usize) -> bool {
    let odd = |c: char| c.is_control() || hides_text(c);
    !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(odd)
}

/// A language code (`en`), not a language's name.
fn language_code(s: &str) -> bool {
    (2..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase())
}

fn summary_prompt(p: &str) -> bool {
    let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t');
    !p.trim().is_empty() && p.chars().count() <= MAX_SUMMARY_PROMPT_CHARS && !p.chars().any(odd)
}

/// A full Windows path, on a drive or a share.
fn windows_folder(f: &str) -> bool {
    let drive = matches!(f.as_bytes(), [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic());
    one_line(f, MAX_FOLDER_CHARS) && (drive || f.starts_with(r"\\"))
}

/// Fill `slot` with `v` if that has the slot's type and is `ok`.
fn take<T: DeserializeOwned>(slot: &mut Option<T>, v: &Value, ok: impl FnOnce(&T) -> bool) -> bool {
    *slot = T::deserialize(v).ok().filter(ok);
    slot.is_some()
}

impl OrgSetup {
    /// Reads `doc`, each entry taken or left on its own: what it sets, and
    /// the entries left out.
    pub fn read(doc: &Value) -> (Self, Vec<Refused>) {
        let (mut s, mut refused) = (Self::default(), Vec::new());
        for (k, v) in doc.as_object().into_iter().flatten() {
            let table = v.as_object().filter(|_| TABLES.contains(&k.as_str()));
            let entries: Vec<(&str, &String, &Value)> = match table {
                Some(t) => t.iter().map(|(e, v)| (k.as_str(), e, v)).collect(),
                None => vec![("", k, v)],
            };
            for (table, entry, v) in entries {
                if let Err(why) = s.set(table, entry, v) {
                    let (table, entry) = (table.into(), entry.clone());
                    refused.push(Refused { table, entry, why });
                }
            }
        }
        (s, refused)
    }

    /// The engine choices to change in an app that runs on `now` (D222),
    /// without the functions and engines this build doesn't have (`runs`).
    ///
    /// Make these changes in the app's own complete list; never save them as
    /// the list. A file may name only one function, and once any function has
    /// a choice, one without counts as off (D178), speech included.
    pub fn engine_changes(
        &self,
        now: &Functions,
        runs: impl Fn(Function, Engine) -> bool,
    ) -> Vec<(Function, Engine)> {
        let all = self.engines.0.iter().map(|(f, e)| (*f, *e));
        all.filter(|(f, e)| now.get(*f) != Some(*e) && runs(*f, *e))
            .collect()
    }

    /// Hebrew is among the languages and `f` runs on the device, as far as the
    /// file says: the app then takes a Hebrew model of the server's library too
    /// (D242), the first it can run of [`crate::library::hebrew_models`]. `f` is
    /// what decides where Hebrew runs in the app: speech on Windows, Hebrew
    /// speech on Android.
    pub fn hebrew_on_device(&self, f: Function) -> bool {
        self.languages.iter().flatten().any(|l| l == "he")
            && self.engines.get(f).is_none_or(|e| e == Engine::Device)
    }

    /// Set one entry, or say what it takes.
    fn set(&mut self, table: &str, entry: &str, v: &Value) -> Result<(), String> {
        const UNKNOWN: &str = "is not an entry of the setup file";
        const MODEL: &str = "must be a model name as the AI server lists it, without spaces";
        let (ok, why) = match (table, entry) {
            ("", "name") => (
                take(&mut self.name, v, |n: &String| one_line(n, MAX_NAME_CHARS)),
                format!(
                    "must be one line of 1-{MAX_NAME_CHARS} characters, without invisible characters"
                ),
            ),
            ("", "languages") => {
                let all = v.as_array();
                let codes = all.into_iter().flatten().filter_map(Value::as_str);
                let codes: Vec<_> = codes.filter(|c| language_code(c)).map(Into::into).collect();
                let whole = all.is_some_and(|a| a.len() == codes.len());
                // [] means Automatic: a list that lost every code sets nothing.
                if whole || !codes.is_empty() {
                    self.languages = Some(codes);
                }
                let why = r#"must be a list of language codes like ["en", "he"] ([] = Automatic)"#;
                (whole, why.into())
            }
            ("", "cleanup_level") => (
                take(&mut self.cleanup_level, v, |_| true),
                "must be none, light, medium or high".into(),
            ),
            ("", "summary_prompt") => (
                take(&mut self.summary_prompt, v, |p: &String| summary_prompt(p)),
                format!("must be plain text of 1-{MAX_SUMMARY_PROMPT_CHARS} characters"),
            ),
            ("", t) if TABLES.contains(&t) => (false, format!("must be a table, [{t}]")),
            ("engines", name) => {
                let f = Function::deserialize(&Value::from(name)).ok();
                let Some(f) = f.filter(|f| *f != Function::Calls) else {
                    return Err(UNKNOWN.into());
                };
                let e = Engine::deserialize(v).ok().filter(|e| f.allows(*e));
                self.engines.0.extend(e.map(|e| (f, e)));
                let server = if f.allows(Engine::Server) {
                    "server, "
                } else {
                    ""
                };
                let why = format!("must be device, {server}own_ai, openrouter or off");
                (e.is_some(), why)
            }
            ("ai", "chat_model" | "speech_model" | "voice_model") => {
                let slot = match entry {
                    "chat_model" => &mut self.ai.chat_model,
                    "speech_model" => &mut self.ai.speech_model,
                    _ => &mut self.ai.voice_model,
                };
                (
                    take(slot, v, |m: &String| valid_ai_model_id(m)),
                    MODEL.into(),
                )
            }
            ("ai", "timeout_ms") => {
                let (lo, hi) = AI_TIMEOUT_RANGE_MS;
                (
                    take(&mut self.ai.timeout_ms, v, |t| (lo..=hi).contains(t)),
                    format!("must be a number, {lo}-{hi}"),
                )
            }
            ("openrouter", "cleanup_model") => (
                take(&mut self.openrouter.cleanup_model, v, |m: &String| {
                    // Both parts, so that a pasted key is refused.
                    valid_openrouter_model_id(m) && m.split('/').count() == 2
                }),
                "must be a model id as openrouter.ai shows it (author/model)".into(),
            ),
            ("android", "bubble_size") => {
                let ((lo, hi), step) = (BUBBLE_SIZE_RANGE, BUBBLE_SIZE_STEP);
                (
                    take(&mut self.android.bubble_size, v, |p| {
                        (lo..=hi).contains(p) && p % step == 0
                    }),
                    format!("must be a number, {lo}-{hi} in steps of {step}"),
                )
            }
            ("android", "shrink_to_dot" | "keep_both_languages") => {
                let slot = match entry {
                    "shrink_to_dot" => &mut self.android.shrink_to_dot,
                    _ => &mut self.android.keep_both_languages,
                };
                (take(slot, v, |_| true), "must be true or false".into())
            }
            ("android", "theme") => (
                take(&mut self.android.theme, v, |t: &String| {
                    ["system", "light", "dark"].contains(&t.as_str())
                }),
                "must be system, light or dark".into(),
            ),
            ("android", "max_dictation_minutes") => {
                let (lo, hi) = DICTATION_RANGE_MIN;
                (
                    take(&mut self.android.max_dictation_minutes, v, |m| {
                        (lo..=hi).contains(m)
                    }),
                    format!("must be a number, {lo}-{hi}"),
                )
            }
            ("android", "keep_recordings") => (
                take(&mut self.android.keep_recordings, v, |n| {
                    KEEP_RECORDINGS.contains(n)
                }),
                format!("must be one of {}", KEEP_RECORDINGS.map(|n| n.to_string()).join(", ")),
            ),
            ("speech_model_source", "folder" | "library") => {
                if self.speech_model_source.is_some() {
                    return Err(
                        "can't be set with the other: keep only one, folder or library".into(),
                    );
                }
                let s = v.as_str();
                let (source, why) = if entry == "folder" {
                    (
                        s.filter(|f| windows_folder(f))
                            .map(|f| SpeechModelSource::Folder(f.into())),
                        r"must be a full Windows path like 'C:\Models\parakeet' (in single quotes), without invisible characters",
                    )
                } else {
                    (
                        s.filter(|id| crate::library::is_safe_name(id))
                            .map(|id| SpeechModelSource::Library(id.into())),
                        "must be a model id from `murmur-server library list`",
                    )
                };
                self.speech_model_source = source;
                (self.speech_model_source.is_some(), why.into())
            }
            _ => (false, UNKNOWN.into()),
        };
        ok.then_some(()).ok_or(why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn full() -> Value {
        json!({
            "name": "Example Org",
            "languages": ["en", "he"],
            "cleanup_level": "light",
            "summary_prompt": "Decisions first.\nThen who does what.",
            "engines": {
                "speech": "device", "hebrew_speech": "device", "meetings": "server",
                "cleanup": "own_ai", "commands": "own_ai", "translate": "openrouter",
                "read_aloud": "device", "summaries": "off"
            },
            "ai": {
                "chat_model": "example/chat-8b", "speech_model": "example-stt",
                "voice_model": "example-tts", "timeout_ms": 15000
            },
            "openrouter": {"cleanup_model": "example/chat-70b:nitro"},
            "speech_model_source": {"library": "parakeet-tdt-0.6b-v2-int8"},
            "android": {
                "bubble_size": 110, "shrink_to_dot": false, "theme": "system",
                "keep_both_languages": true, "max_dictation_minutes": 10, "keep_recordings": 50
            }
        })
    }

    /// `doc` read without a refused entry, back as JSON.
    fn strict(doc: &Value) -> Value {
        let (s, refused) = OrgSetup::read(doc);
        assert_eq!(refused, [], "{doc}");
        serde_json::to_value(&s).unwrap()
    }

    #[test]
    fn every_entry_round_trips() {
        let doc = full();
        assert_eq!(strict(&doc), doc);
        // Each entry alone too, and the other speech model source.
        for (k, v) in doc.as_object().unwrap() {
            let one = json!({ k: v });
            assert_eq!(strict(&one), one);
        }
        for f in [r"C:\Models\parakeet", r"\\files\models\parakeet"] {
            let one = json!({"speech_model_source": {"folder": f}});
            assert_eq!(strict(&one), one);
        }
        for (table, entry, ends) in [
            ("android", "bubble_size", [json!(75), json!(150)]),
            ("android", "max_dictation_minutes", [json!(1), json!(20)]),
            ("android", "keep_recordings", [json!(0), json!(100)]),
            ("android", "theme", [json!("light"), json!("dark")]),
            ("android", "shrink_to_dot", [json!(true), json!(false)]),
            (
                "android",
                "keep_both_languages",
                [json!(true), json!(false)],
            ),
            (
                "openrouter",
                "cleanup_model",
                [
                    json!("~example/chat-latest:free"),
                    json!(format!("a/{}", "x".repeat(126))),
                ],
            ),
        ] {
            for v in ends {
                let one = json!({ table: { entry: v } });
                assert_eq!(strict(&one), one);
            }
        }
        // Automatic is said, not left out.
        let auto = json!({"languages": []});
        assert_eq!(strict(&auto), auto);
        let longest = json!({"summary_prompt": "\u{05d0}".repeat(MAX_SUMMARY_PROMPT_CHARS)});
        assert_eq!(strict(&longest), longest);
        assert_eq!(strict(&json!({})), json!({}));
    }

    #[test]
    fn a_bad_value_is_refused_by_name_and_never_shown() {
        const SECRET: &str = "LEAKCHECK value";
        for (table, entry, bad) in [
            ("", "name", json!(" ")),
            ("", "name", json!(format!("{SECRET}\nb"))),
            ("", "name", json!(SECRET.repeat(MAX_NAME_CHARS))),
            ("", "name", json!([SECRET])),
            ("", "languages", json!(SECRET)),
            ("", "languages", json!([SECRET])),
            ("", "languages", json!(["auto"])),
            ("", "languages", json!([5])),
            ("", "cleanup_level", json!(SECRET)),
            ("", "cleanup_level", json!(5)),
            ("", "summary_prompt", json!(" ")),
            ("", "summary_prompt", json!("a\u{0}b")),
            (
                "",
                "summary_prompt",
                json!("x".repeat(MAX_SUMMARY_PROMPT_CHARS + 1)),
            ),
            ("", "engines", json!(SECRET)),
            ("", "ai", json!(SECRET)),
            ("", "speech_model_source", json!([SECRET])),
            ("", "token", json!(SECRET)),
            ("", "server", json!({"x": SECRET})),
            ("engines", "telepathy", json!("device")),
            ("engines", "calls", json!("device")),
            ("engines", "speech", json!(SECRET)),
            ("engines", "commands", json!("server")),
            ("ai", "key", json!(SECRET)),
            ("ai", "chat_model", json!(SECRET)),
            ("ai", "speech_model", json!("")),
            ("ai", "voice_model", json!({"x": SECRET})),
            ("ai", "timeout_ms", json!(SECRET)),
            ("ai", "timeout_ms", json!(799)),
            ("ai", "timeout_ms", json!(30001)),
            ("", "openrouter", json!(SECRET)),
            ("openrouter", "cleanup_model", json!(SECRET)),
            (
                "openrouter",
                "cleanup_model",
                json!(format!("a/{}", "x".repeat(127))),
            ),
            ("openrouter", "cleanup_model", json!("a/b/c")),
            ("openrouter", "cleanup_model", json!("a//b")),
            ("openrouter", "cleanup_model", json!("../b")),
            ("openrouter", "cleanup_model", json!(5)),
            ("openrouter", "consent_host", json!(SECRET)),
            ("", "android", json!(SECRET)),
            ("android", "bubble_size", json!(70)),
            ("android", "bubble_size", json!(155)),
            ("android", "bubble_size", json!(102)),
            ("android", "bubble_size", json!(1.1)),
            ("android", "bubble_size", json!(SECRET)),
            ("android", "shrink_to_dot", json!(1)),
            ("android", "shrink_to_dot", json!(SECRET)),
            ("android", "theme", json!(SECRET)),
            ("android", "theme", json!(true)),
            ("android", "keep_both_languages", json!(SECRET)),
            ("android", "max_dictation_minutes", json!(0)),
            ("android", "max_dictation_minutes", json!(21)),
            ("android", "max_dictation_minutes", json!(SECRET)),
            ("android", "keep_recordings", json!(-1)),
            ("android", "keep_recordings", json!(1)),
            ("android", "keep_recordings", json!(200)),
            ("android", "keep_recordings", json!([SECRET])),
            ("android", "vibrate", json!(SECRET)),
            ("speech_model_source", "url", json!(SECRET)),
            ("speech_model_source", "folder", json!(SECRET)),
            // `"C:\temp"` in double quotes is a tab.
            ("speech_model_source", "folder", json!("C:\temp")),
            ("speech_model_source", "library", json!("../keys.json")),
        ] {
            let (doc, name) = match table {
                "" => (json!({ entry: bad }), entry.to_string()),
                t => (json!({ t: { entry: bad } }), format!("{t}.{entry}")),
            };
            let (s, refused) = OrgSetup::read(&doc);
            assert!(s == OrgSetup::default(), "{doc}");
            let [r] = &refused[..] else {
                panic!("{doc}: {refused:?}")
            };
            assert_eq!((r.table.as_str(), r.entry.as_str()), (table, entry));
            let said = r.to_string();
            assert!(said.starts_with(&format!("`{name}` ")), "{said}");
            assert!(!format!("{said}{r:?}").contains("LEAKCHECK"), "{said}");
        }
        // Accepted (it looks like a model name), so Debug must hide it.
        let doc = json!({"ai": {"chat_model": "LEAKCHECK"}});
        assert_eq!(strict(&doc), doc);
        let shown = format!("{:?}", OrgSetup::read(&doc));
        assert!(!shown.contains("LEAKCHECK"), "{shown}");
    }

    /// A key made of the characters of a model id.
    #[test]
    fn a_key_pasted_as_the_openrouter_model_is_refused_and_never_shown() {
        let key = format!("sk-or-v1-{}", "0f".repeat(32));
        let doc = json!({"openrouter": {"cleanup_model": key}});
        let (s, refused) = OrgSetup::read(&doc);
        assert!(s == OrgSetup::default());
        assert_eq!(refused.len(), 1);
        let said = format!("{}{refused:?}", refused[0]);
        assert!(said.starts_with("`openrouter.cleanup_model` must be"));
        assert!(!said.contains("0f0f"), "{said}");
    }

    /// `C:\Models\<RLO>…` can show as another folder than the one it opens.
    #[test]
    fn a_name_or_folder_with_hidden_direction_marks_is_refused() {
        let marks = "\u{061c}\u{200e}\u{200f}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}\u{200b}\u{2060}\u{feff}";
        for c in marks.chars() {
            for doc in [
                json!({"name": format!("Example{c}Org")}),
                json!({"speech_model_source": {"folder": format!(r"C:\Models\{c}parakeet")}}),
            ] {
                let (s, refused) = OrgSetup::read(&doc);
                assert!(s == OrgSetup::default(), "{doc}");
                assert!(
                    refused[0].to_string().contains("invisible characters"),
                    "{doc}"
                );
            }
        }
        // Hebrew itself is fine.
        let name = json!({"name": "\u{05d0}\u{05e8}\u{05d2}\u{05d5}\u{05df} 1"});
        assert_eq!(strict(&name), name);
    }

    #[test]
    fn engine_changes_are_the_named_ones_this_app_runs() {
        let doc = json!({"engines": {
            "speech": "device", "hebrew_speech": "device", "cleanup": "own_ai", "summaries": "off"
        }});
        let s = OrgSetup::read(&doc).0;
        let now = Functions([(Function::Speech, Engine::Device)].into());
        let runs = |f, _| f != Function::HebrewSpeech;
        assert_eq!(
            s.engine_changes(&now, runs),
            [
                (Function::Cleanup, Engine::OwnAi),
                (Function::Summaries, Engine::Off)
            ]
        );
        assert!(OrgSetup::default().engine_changes(&now, runs).is_empty());
    }

    #[test]
    fn hebrew_runs_on_the_device_unless_the_file_says_otherwise() {
        for (doc, windows, android) in [
            (json!({"languages": ["en", "he"]}), true, true),
            (json!({"languages": ["en"]}), false, false),
            (json!({"languages": []}), false, false),
            (
                json!({"engines": {"hebrew_speech": "device"}}),
                false,
                false,
            ),
            (
                json!({"languages": ["he"], "engines": {"speech": "device", "hebrew_speech": "server"}}),
                true,
                false,
            ),
            (
                json!({"languages": ["he"], "engines": {"speech": "own_ai"}}),
                false,
                true,
            ),
        ] {
            let s = OrgSetup::read(&doc).0;
            let on = [Function::Speech, Function::HebrewSpeech].map(|f| s.hebrew_on_device(f));
            assert_eq!(on, [windows, android], "{doc}");
        }
    }

    #[test]
    fn two_speech_model_sources_say_to_keep_one() {
        let both = json!({"speech_model_source": {"folder": r"C:\m", "library": "m"}});
        let (_, refused) = OrgSetup::read(&both);
        assert_eq!(refused.len(), 1);
        assert!(refused[0].to_string().contains("keep only one"));
    }

    #[test]
    fn a_client_keeps_what_it_knows_of_a_newer_document() {
        let mut doc = full();
        doc["hologram"] = json!(true);
        doc["future"] = json!({"a": 1});
        // A dotted name at the top is not the table's entry.
        doc["ai.timeout_ms"] = json!(900);
        doc["engines"]["telepathy"] = json!("device");
        doc["engines"]["speech"] = json!("quantum");
        doc["ai"]["image_model"] = json!("x");
        doc["languages"] = json!(["en", "zh-Hant", "he"]);
        doc["cleanup_level"] = json!("extreme");
        let mut known = full();
        known["engines"].as_object_mut().unwrap().remove("speech");
        known.as_object_mut().unwrap().remove("cleanup_level");
        let (s, refused) = OrgSetup::read(&doc);
        assert_eq!(serde_json::to_value(&s).unwrap(), known);
        assert_eq!(refused.len(), 8, "{refused:?}");
        assert!(OrgSetup::read(&json!([1])).0 == OrgSetup::default());
    }
}
