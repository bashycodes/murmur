//! Organization setup (`murmur_protocol::org_setup`, D214): the admin's one
//! file with the settings new apps start with. `GET /v1/org-setup` hands it
//! to any active key, with an ETag.
//!
//! The file is TOML (`org_setup` in the config, else `MURMUR_ORG_SETUP`) and
//! is read again on every request, so an edit needs no restart. It is read
//! strictly: an entry [`OrgSetup`] doesn't have, a bad value, or a file that
//! sets nothing is logged, and the last good version stays served. The
//! server never writes it.
//!
//! An admin may paste a key into the wrong entry, so no error, log line or
//! `check-config` output holds a value from the file.
//! shortcut: the last good version is in memory only, so a restart with a
//! broken file serves none (500); keep a copy in the state dir if that bites.

use std::fmt;
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use murmur_protocol::admin::code;
use murmur_protocol::org_setup::{OrgSetup, SpeechModelSource, PATH_ORG_SETUP};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use toml::Spanned;

use crate::etag::{conditional, etag_of};
use crate::AppState;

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
/// library (the folder `library`).
pub fn warning(s: &OrgSetup, library: Option<&Path>) -> Option<&'static str> {
    match &s.speech_model_source {
        Some(SpeechModelSource::Library(id))
            if !library.is_some_and(|dir| crate::library::has_speech_model(dir, id)) =>
        {
            Some("`speech_model_source.library` is not a speech model in this server's library (see `murmur-server library list`)")
        }
        _ => None,
    }
}

/// The file's setup; `None` = there is no file.
pub fn read(path: &Path) -> Result<Option<OrgSetup>, String> {
    let mut b = Vec::new();
    match std::fs::File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        f => f.and_then(|f| f.take(MAX_FILE_BYTES + 1).read_to_end(&mut b)),
    }
    .map_err(|e| e.to_string())?;
    if b.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("larger than {} KiB", MAX_FILE_BYTES / 1024));
    }
    let text = std::str::from_utf8(&b).map_err(|_| "not UTF-8 text")?;
    parse(text).map(Some)
}

#[derive(Default)]
struct Current {
    /// The last good version.
    good: Option<OrgSetup>,
    /// The problem last logged.
    logged: Option<String>,
}

/// The setup file and its last good version.
pub struct OrgSetupStore {
    path: PathBuf,
    /// The model library's folder ([`warning`]).
    library: Option<PathBuf>,
    inner: Mutex<Current>,
}

impl OrgSetupStore {
    /// Reads the file once, so a problem is in the log from the start.
    pub fn open(path: PathBuf, library: Option<PathBuf>) -> Self {
        let s = Self {
            path,
            library,
            inner: Mutex::default(),
        };
        if let Ok(None) = s.get() {
            tracing::warn!("organization setup: no file at {}", s.path.display());
        }
        s
    }

    /// What to serve now: the file, else its last good version. `None` =
    /// there is no file; the error = it is broken and never was good.
    pub fn get(&self) -> Result<Option<OrgSetup>, String> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.path.display();
        match read(&self.path) {
            Ok(new) => {
                if let Some(s) = new.as_ref().filter(|_| new != g.good) {
                    tracing::info!("organization setup: serving {path}");
                    if let Some(w) = warning(s, self.library.as_deref()) {
                        tracing::warn!("organization setup {path}: {w}");
                    }
                }
                *g = Current {
                    good: new,
                    logged: None,
                };
                Ok(g.good.clone())
            }
            Err(e) => {
                if g.logged.as_ref() != Some(&e) {
                    let now = match g.good {
                        Some(_) => "still serving the last good version",
                        None => "serving none",
                    };
                    tracing::error!("organization setup {path}: {e}; {now}");
                    g.logged = Some(e.clone());
                }
                g.good.clone().map(Some).ok_or(e)
            }
        }
    }
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route(PATH_ORG_SETUP, get(handler))
}

async fn handler(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = crate::admin::caller(&state, peer, &headers, false) {
        return *r;
    }
    let setup = match state.org_setup.clone() {
        Some(s) => tokio::task::spawn_blocking(move || s.get())
            .await
            .unwrap_or_else(|e| Err(e.to_string())),
        None => Ok(None),
    };
    match setup {
        Ok(Some(s)) => conditional(&headers, &s, &etag_of(&s)),
        Ok(None) => crate::admin::error(
            StatusCode::NOT_FOUND,
            code::NOT_FOUND,
            "this server has no organization setup",
        ),
        Err(_) => crate::admin::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            code::SERVER_ERROR,
            "the server's organization setup file has an error; its log says where",
        ),
    }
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
        assert_eq!((keys(&v), keys(&v["ai"])), (7, 4), "{v}");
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
        assert!(OrgSetupStore::open(p, Some(lib)).get().unwrap().is_some());
    }

    #[test]
    fn a_broken_edit_keeps_the_last_good_version() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("org-setup.toml");
        let s = OrgSetupStore::open(p.clone(), None);
        let name = |s: &OrgSetupStore| s.get().map(|x| x.and_then(|x| x.name));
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
