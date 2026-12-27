//! Organization setup (`murmur_protocol::org_setup`, D214): the admin's one
//! file with the settings new apps start with. `GET /v1/org-setup` hands it
//! to any active key, with an ETag.
//!
//! The file is TOML (`org_setup` in the config, else `MURMUR_ORG_SETUP`),
//! served by [`crate::served_file`]. It is read strictly: an entry
//! [`OrgSetup`] doesn't have, a bad value, or a file that sets nothing is an
//! error, which never holds a value from the file.

use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use murmur_core::engines::{Engine, Function};
use murmur_protocol::library::ModelKind;
use murmur_protocol::org_setup::{OrgSetup, SpeechModelSource, PATH_ORG_SETUP};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use toml::Spanned;

use crate::served_file::{self, ServedFile};
use crate::AppState;

const WHAT: &str = "organization setup";
/// Largest setup file read.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// A table's entry names with their place in the file, for the line in an
/// error; empty for any other value.
#[derive(Default)]
struct Names(Vec<(Spanned<String>, Names)>);

impl Names {
    fn find(&self, name: &str) -> Option<&(Spanned<String>, Names)> {
        self.0.iter().find(|(n, _)| n.get_ref() == name)
    }

    /// Where `entry` of `table` (`""` = none) starts, in bytes.
    fn start(&self, table: &str, entry: &str) -> Option<usize> {
        let names = match table {
            "" => self,
            t => &self.find(t)?.1,
        };
        names.find(entry).map(|(n, _)| n.span().start)
    }
}

impl<'de> Deserialize<'de> for Names {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct AnyValue;
        impl<'de> Visitor<'de> for AnyValue {
            type Value = Names;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any value")
            }
            fn visit_bool<E>(self, _: bool) -> Result<Names, E> {
                Ok(Names::default())
            }
            fn visit_i64<E>(self, _: i64) -> Result<Names, E> {
                Ok(Names::default())
            }
            fn visit_f64<E>(self, _: f64) -> Result<Names, E> {
                Ok(Names::default())
            }
            fn visit_str<E>(self, _: &str) -> Result<Names, E> {
                Ok(Names::default())
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Names, A::Error> {
                while a.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Names::default())
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Names, A::Error> {
                let mut names = Vec::new();
                // A date comes as a map whose key has no place: no names.
                while let Ok(Some(name)) = m.next_key() {
                    names.push((name, m.next_value()?));
                }
                Ok(Names(names))
            }
        }
        d.deserialize_any(AnyValue)
    }
}

/// Parse and check a setup file. The error is about the first mistake: the
/// line and the entry, or only the line where the text is not TOML.
pub fn parse(text: &str) -> Result<OrgSetup, String> {
    let line = |at: Option<usize>| {
        let before = &text.as_bytes()[..at.unwrap_or(0).min(text.len())];
        1 + before.iter().filter(|b| **b == b'\n').count()
    };
    let doc: serde_json::Value = toml::from_str(text).map_err(|e| {
        let what = e.message().trim().replace('\n', ", ");
        // It may name an entry, whose quoted name can hold anything.
        let what = what.replace(char::is_control, "?");
        format!("line {}: {what}", line(e.span().map(|s| s.start)))
    })?;
    let (setup, refused) = OrgSetup::read(&doc);
    let names: Names = toml::from_str(text).unwrap_or_default();
    let place = |r: &murmur_protocol::org_setup::Refused| line(names.start(&r.table, &r.entry));
    if let Some(r) = refused.iter().min_by_key(|r| place(r)) {
        return Err(format!("line {}: {r}", place(r)));
    }
    // Some editors empty a file before they write it.
    if setup == OrgSetup::default() {
        return Err("the file sets nothing".into());
    }
    Ok(setup)
}

/// What a good setup asks for that this server lacks: a speech model in its
/// library (the folder `library`), the named one, one for Hebrew or the one that
/// tells Hebrew from the other languages (D242).
pub fn warning(s: &OrgSetup, library: Option<&Path>) -> Option<&'static str> {
    // Without a named library model the apps are promised none; Android's own
    // entry still puts Hebrew on phones, which get their models only here.
    let mut hebrew = s.engines.get(Function::HebrewSpeech) == Some(Engine::Device)
        && s.hebrew_on_device(Function::HebrewSpeech);
    if let Some(SpeechModelSource::Library(id)) = &s.speech_model_source {
        match library.and_then(|dir| crate::library::kind_of(dir, id)) {
            Some(ModelKind::Hebrew) => return None,
            Some(ModelKind::Stt) => {}
            _ => return Some("`speech_model_source.library` is not a speech model in this server's library (see `murmur-server library list`)"),
        }
        hebrew = [Function::Speech, Function::HebrewSpeech]
            .iter()
            .any(|f| s.hebrew_on_device(*f));
    }
    let lacks = |kind| !library.is_some_and(|dir| crate::library::has_kind(dir, kind));
    if !hebrew {
        None
    } else if lacks(ModelKind::Hebrew) {
        Some("Hebrew runs on the device, but this server's library has no Hebrew speech model (`kind = \"hebrew\"`, see `murmur-server library list`)")
    } else if s.languages.iter().flatten().count() > 1 && lacks(ModelKind::Lid) {
        Some("the device can't tell Hebrew from the other languages: add `whisper-tiny-lid` (`ggml-tiny-q5_1.bin`, `kind = \"lid\"`) to this server's library")
    } else {
        None
    }
}

/// The file's setup; `None` = there is no file.
pub fn read(path: &Path) -> Result<Option<OrgSetup>, String> {
    let text = served_file::text(path, MAX_FILE_BYTES)?;
    text.map(|t| parse(&t)).transpose()
}

/// The setup file; `library` = the model library's folder ([`warning`]).
pub fn open(path: PathBuf, library: Option<PathBuf>) -> ServedFile<OrgSetup> {
    ServedFile::open(path, WHAT, read, move |s| warning(s, library.as_deref()))
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route(PATH_ORG_SETUP, get(handler))
}

async fn handler(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Response {
    let file = state.org_setup.clone();
    served_file::answer(&state, peer, &headers, file, WHAT).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example in docs/server-setup.md is valid and sets every entry.
    #[test]
    fn the_documented_example_is_complete() {
        let doc = include_str!("../../../docs/server-setup.md");
        let start = doc.find("```toml\n# org-setup.toml").expect("example") + 8;
        let text = &doc[start..start + doc[start..].find("```").unwrap()];
        let v = serde_json::to_value(parse(text).unwrap()).unwrap();
        let keys = |v: &serde_json::Value| v.as_object().unwrap().len();
        assert_eq!((keys(&v), keys(&v["ai"])), (9, 4), "{v}");
        assert_eq!((keys(&v["openrouter"]), keys(&v["android"])), (1, 6), "{v}");
        // All but Calls, which have no choice of engine.
        let functions = murmur_core::engines::Function::ALL.len() - 1;
        assert_eq!(keys(&v["engines"]), functions, "{v}");
        // The commented-out alternative works too.
        let other = text
            .replace("\nlibrary = ", "\n# library = ")
            .replace("\n# folder = ", "\nfolder = ");
        let v = serde_json::to_value(parse(&other).unwrap()).unwrap();
        assert!(v["speech_model_source"]["folder"].is_string(), "{v}");
    }

    #[test]
    fn mistakes_name_the_entry_and_line_and_never_the_value() {
        const SECRET: &str = "LEAKCHECK-value";
        let long = format!("summary_prompt = '{SECRET}{}'", "x".repeat(1_500));
        // (the text from line 3 on, the entry named, its line)
        for (text, entry, at) in [
            // A wrong type, a wrong variant, a bad list item.
            ("ai = 'LEAKCHECK-value'", "ai", 3),
            ("[[ai]]\nchat_model = 'LEAKCHECK-value'", "ai", 3),
            ("summary_prompt = ['LEAKCHECK-value']", "summary_prompt", 3),
            ("[ai]\ntimeout_ms = 'LEAKCHECK-value'", "ai.timeout_ms", 4),
            (
                "[ai]\n\nchat_model.x = 'LEAKCHECK-value'",
                "ai.chat_model",
                5,
            ),
            ("cleanup_level = 'LEAKCHECK-value'", "cleanup_level", 3),
            ("[engines]\nspeech = 'LEAKCHECK-value'", "engines.speech", 4),
            ("languages = [\n'en',\n'LEAKCHECK-value']", "languages", 3),
            ("languages = 'LEAKCHECK-value'", "languages", 3),
            ("cleanup_level = 1979-05-27", "cleanup_level", 3),
            // A value no app can use.
            (&long, "summary_prompt", 3),
            (
                "ai = { chat_model = 'LEAKCHECK-value x' }",
                "ai.chat_model",
                3,
            ),
            ("ai.timeout_ms = 5", "ai.timeout_ms", 3),
            (
                "[speech_model_source]\nfolder = 'LEAKCHECK-value'",
                "speech_model_source.folder",
                4,
            ),
            // The first of two mistakes, by line.
            (
                "[speech_model_source]\nlibrary = '/LEAKCHECK-value'\n[ai]\nurl = 'x'",
                "speech_model_source.library",
                4,
            ),
            // An entry that doesn't exist, close or not.
            ("cleanup = 'LEAKCHECK-value'", "cleanup", 3),
            ("[engines]\ncalls = 'device'", "engines.calls", 4),
            (
                "[android]\ntheme = 'dark'\nbubble_size = 102",
                "android.bubble_size",
                5,
            ),
            ("[android]\ntheme = 'LEAKCHECK-value'", "android.theme", 4),
            (
                "[android]\nvibrate = 'LEAKCHECK-value'",
                "android.vibrate",
                4,
            ),
            (
                "[openrouter]\ncleanup_model = 'LEAKCHECK-value'",
                "openrouter.cleanup_model",
                4,
            ),
        ] {
            let e = parse(&format!("name = 'Example Org'\r\n\n{text}\n")).unwrap_err();
            assert!(
                e.starts_with(&format!("line {at}: `{entry}` ")),
                "{text}: {e}"
            );
            assert!(!e.contains("LEAKCHECK"), "{text}: {e}");
        }
        // Not TOML: the line, and still no value.
        for text in [
            "name = LEAKCHECK-value",
            "name = 'LEAKCHECK-value",
            "name = 'LEAKCHECK-value' LEAKCHECK-value",
            "LEAKCHECK-value",
            "languages = ['en', LEAKCHECK-value]",
            "name = 1\nname = 'LEAKCHECK-value'",
            "name =",
        ] {
            let e = parse(&format!("cleanup_level = 'light'\n{text}\n")).unwrap_err();
            let line = 2 + text.matches('\n').count();
            assert!(e.starts_with(&format!("line {line}: ")), "{text}: {e}");
            assert!(!e.contains("LEAKCHECK") && !e.contains('\n'), "{text}: {e}");
        }
        // A quoted name can't start a log line of its own.
        for text in [
            r#""a\nERROR b" = 1"#,
            r#"ai."a\r\u001b[1mb" = 1"#,
            r#""a\n\u001bb".x = 1
"a\n\u001bb".x = 2"#,
        ] {
            let e = parse(text).unwrap_err();
            assert!(
                e.starts_with("line ") && !e.contains(char::is_control),
                "{e:?}"
            );
        }
        // One of the newer tables (D251) alone sets something.
        for text in [
            "[android]\nkeep_recordings = 0",
            "[openrouter]\ncleanup_model = 'a/b'",
        ] {
            assert!(parse(text).is_ok(), "{text}");
        }
        let e = parse("[speech_model_source]\nfolder = 'C:\\m'\nlibrary = 'm'\n").unwrap_err();
        assert!(
            e.starts_with("line 3: ") && e.contains("keep only one"),
            "{e}"
        );
        // Saved by Notepad: a byte order mark and CRLF.
        let s = parse("\u{feff}name = \"Example Org\"\r\nlanguages = []\r\n").unwrap();
        assert_eq!(s.languages, Some(vec![]));
        let e = parse("\u{feff}name = \"Example Org\"\r\ntoken = 1\r\n").unwrap_err();
        assert!(e.starts_with("line 2: `token` "), "{e}");
    }

    #[test]
    fn forbidden_entries_are_refused_by_name_and_never_echoed() {
        const SECRET: &str = "LEAKCHECK-value";
        for (table, entry) in [
            ("", "token"),
            ("", "key"),
            ("", "api_key"),
            ("", "ai_key"),
            ("", "openrouter_key"),
            ("", "server"),
            ("", "host"),
            ("", "ai_url"),
            ("", "tls_pin_sha256"),
            ("", "script"),
            ("", "plugins"),
            ("", "voice_actions"),
            ("", "webhook_url"),
            ("", "cloud_consent"),
            ("", "consent_host"),
            ("ai", "key"),
            ("ai", "api_key"),
            ("ai", "url"),
            ("ai", "base_url"),
            ("ai", "consent_at_ms"),
            ("engines", "consent"),
            ("openrouter", "key"),
            ("openrouter", "consent_host"),
            ("openrouter", "data_collection"),
            ("speech_model_source", "url"),
            ("speech_model_source", "script"),
        ] {
            let head = match table {
                "" => String::new(),
                t => format!("[{t}]\n"),
            };
            let e = parse(&format!(
                "name = \"Example Org\"\n{head}{entry} = \"{SECRET}\"\n"
            ))
            .unwrap_err();
            let (line, name) = match table {
                "" => (2, entry.to_string()),
                t => (3, format!("{t}.{entry}")),
            };
            assert!(e.starts_with(&format!("line {line}: `{name}` ")), "{e}");
            assert!(!e.contains(SECRET), "{table}.{entry}: {e}");
        }
        // Whole tables of them as well.
        for t in ["server", "consent", "scripts", "tls"] {
            let e = parse(&format!("[{t}]\nx = \"{SECRET}\"\n")).unwrap_err();
            assert!(e.contains(t) && !e.contains(SECRET), "{t}: {e}");
        }
    }

    #[test]
    fn a_library_model_the_server_lacks_is_a_warning() {
        let d = tempfile::tempdir().unwrap();
        let lib = d.path().join("models");
        std::fs::create_dir_all(lib.join("example-stt")).unwrap();
        let s = parse("[speech_model_source]\nlibrary = 'example-stt'\n").unwrap();
        assert!(warning(&s, None).is_some());
        let w = warning(&s, Some(&lib)).expect("untagged folder");
        assert!(w.contains("library") && !w.contains("example-stt"), "{w}");
        for (kind, speech) in [
            ("stt", true),
            ("hebrew", true),
            ("llm", false),
            ("vad", false),
        ] {
            let tag = format!("title = \"Example\"\nkind = \"{kind}\"\n");
            std::fs::write(lib.join("example-stt/model.toml"), tag).unwrap();
            assert_eq!(warning(&s, Some(&lib)).is_none(), speech, "{kind}");
        }
        assert_eq!(warning(&parse("name = 'x'").unwrap(), None), None);
        // Only a warning: it is served.
        let p = d.path().join("org-setup.toml");
        std::fs::write(&p, "[speech_model_source]\nlibrary = 'other'\n").unwrap();
        assert!(open(p, Some(lib)).get().unwrap().is_some());
    }

    /// D242: the apps take the library's Hebrew model, so it has to have one.
    #[test]
    fn hebrew_on_the_device_without_a_hebrew_model_is_a_warning() {
        let d = tempfile::tempdir().unwrap();
        let lib = d.path();
        let model = |id: &str, kind: &str| {
            std::fs::create_dir_all(lib.join(id)).unwrap();
            let tag = format!("title = \"Example\"\nkind = \"{kind}\"\n");
            std::fs::write(lib.join(id).join("model.toml"), tag).unwrap();
        };
        model("en", "stt");
        let source = "[speech_model_source]\nlibrary = 'en'\n";
        let folder = "[speech_model_source]\nfolder = 'C:\\m'\n";
        let he = "languages = ['en', 'he']\n";
        let on = |e: &str| format!("[engines]\nspeech = '{e}'\nhebrew_speech = '{e}'\n");
        let cases = [
            (format!("{he}{source}"), true),
            (format!("{he}{}{source}", on("device")), true),
            (format!("{he}{}", on("device")), true),
            (format!("{he}{}{folder}", on("device")), true),
            // A folder on a PC may have one; so may a PC without a source.
            (format!("{he}{folder}"), false),
            (he.to_string(), false),
            (format!("{he}{}{source}", on("own_ai")), false),
            (
                format!("languages = ['en']\n{}{source}", on("device")),
                false,
            ),
        ];
        let warns = |text: &str| {
            let w = warning(&parse(text).unwrap(), Some(lib));
            w.is_some_and(|w| w.contains("no Hebrew speech model"))
        };
        for (text, want) in &cases {
            assert_eq!(warns(text), *want, "{text}");
        }
        assert!(!warns(
            "languages = ['he']\n[speech_model_source]\nlibrary = 'gone'"
        ));
        model("he", "hebrew");
        // Then the one that tells the languages apart, when there are several.
        let warned = |text: &str| warning(&parse(text).unwrap(), Some(lib));
        for (text, want) in &cases {
            let w = warned(text);
            assert_eq!(
                w.is_some_and(|w| w.contains("whisper-tiny-lid")),
                *want,
                "{text}"
            );
        }
        assert_eq!(warned(&format!("languages = ['he']\n{source}")), None);
        model("whisper-tiny-lid", "lid");
        for (text, _) in &cases {
            assert_eq!(warned(text), None, "{text}");
        }
    }

    #[test]
    fn a_broken_edit_keeps_the_last_good_version() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("org-setup.toml");
        let s = open(p.clone(), None);
        let name = |s: &ServedFile<OrgSetup>| s.get().map(|x| x.and_then(|x| x.name));
        assert_eq!(name(&s), Ok(None));
        // Broken before it was ever good: an error, not "no file".
        std::fs::write(&p, "nmae = \"One\"").unwrap();
        assert!(name(&s).unwrap_err().contains("nmae"));
        std::fs::write(&p, "").unwrap();
        assert!(name(&s).unwrap_err().contains("sets nothing"));
        std::fs::write(&p, "name = \"One\"").unwrap();
        assert_eq!(name(&s), Ok(Some("One".into())));
        for bad in [
            "name = \"Two\"\ntoken = \"x\"".to_string(),
            "name = ".into(),
            // An editor that empties the file before it writes it.
            "".into(),
            " \r\n\t\n".into(),
            "\u{feff}# name = \"Two\"\n".into(),
            "[ai]\n".into(),
            "languages = [\"English\"]".into(),
            format!("# {}", "x".repeat(MAX_FILE_BYTES as usize)),
        ] {
            std::fs::write(&p, &bad).unwrap();
            assert_eq!(name(&s), Ok(Some("One".into())), "{:.40}", bad);
        }
        std::fs::write(&p, [0xff, 0xfe]).unwrap();
        assert_eq!(name(&s), Ok(Some("One".into())));
        // Same length and possibly the same mtime: still picked up.
        std::fs::write(&p, "name = \"Two\"").unwrap();
        assert_eq!(name(&s), Ok(Some("Two".into())));
        std::fs::remove_file(&p).unwrap();
        assert_eq!(name(&s), Ok(None));
        // A folder where the file should be (Docker makes one).
        std::fs::create_dir(&p).unwrap();
        assert!(name(&s).is_err());
    }
}
