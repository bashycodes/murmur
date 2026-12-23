//! Organization setup (`murmur_protocol::org_setup`, D214): the admin's one
//! file with the settings new apps start with. `GET /v1/org-setup` hands it
//! to any active key, with an ETag.
//!
//! The file is TOML (`org_setup` in the config, else `MURMUR_ORG_SETUP`) and
//! is read again on every request, so an edit needs no restart. It is read
//! strictly: an entry [`OrgSetup`] doesn't have, or a bad value, is logged by
//! name and line, and the last good version stays served. The server never
//! writes it.
//! shortcut: the last good version is in memory only, so a restart with a
//! broken file serves none (500); keep a copy in the state dir if that bites.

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
use murmur_protocol::org_setup::{OrgSetup, PATH_ORG_SETUP};

use crate::team_dict::{etag_of, not_modified, tagged};
use crate::AppState;

/// Largest setup file read.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Parse and check a setup file. The error names the entry and line, not
/// the line's text (`toml`'s own display quotes it): a refused `token = …`
/// must not reach the log with its value.
pub fn parse(text: &str) -> Result<OrgSetup, String> {
    let s: OrgSetup = toml::from_str(text).map_err(|e| {
        let line = e.span().map_or(1, |s| {
            1 + text.as_bytes()[..s.start.min(text.len())]
                .iter()
                .filter(|b| **b == b'\n')
                .count()
        });
        format!("line {line}: {}", e.message().trim().replace('\n', ", "))
    })?;
    s.validate()?;
    Ok(s)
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

/// The setup file and its last good version.
pub struct OrgSetupStore {
    path: PathBuf,
    /// The last good version, and the problem last logged.
    inner: Mutex<(Option<OrgSetup>, Option<String>)>,
}

impl OrgSetupStore {
    /// Reads the file once, so a problem is in the log from the start.
    pub fn open(path: PathBuf) -> Self {
        let s = Self {
            path,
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
        let (good, logged) = &mut *g;
        match read(&self.path) {
            Ok(s) => {
                if s != *good && s.is_some() {
                    tracing::info!("organization setup: serving {}", self.path.display());
                }
                (*good, *logged) = (s, None);
                Ok(good.clone())
            }
            Err(e) => {
                if logged.as_ref() != Some(&e) {
                    let now = match good {
                        Some(_) => "still serving the last good version",
                        None => "serving none",
                    };
                    tracing::error!("organization setup {}: {e}; {now}", self.path.display());
                    *logged = Some(e.clone());
                }
                good.clone().map(Some).ok_or(e)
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
        Ok(Some(s)) => {
            let etag = etag_of(&s);
            if not_modified(&headers, &etag) {
                return tagged::<OrgSetup>(StatusCode::NOT_MODIFIED, None, &etag);
            }
            tagged(StatusCode::OK, Some(&s), &etag)
        }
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
        let functions = murmur_core::engines::Function::ALL.len();
        assert_eq!(keys(&v["engines"]), functions, "{v}");
        // The commented-out alternative works too.
        let other = text
            .replace("\nlibrary = ", "\n# library = ")
            .replace("\n# folder = ", "\nfolder = ");
        let v = serde_json::to_value(parse(&other).unwrap()).unwrap();
        assert!(v["speech_model_source"]["folder"].is_string(), "{v}");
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
            assert!(e.contains(&format!("`{entry}`")), "{table}.{entry}: {e}");
            assert!(e.starts_with("line "), "{table}.{entry}: {e}");
            assert!(!e.contains(SECRET), "{table}.{entry}: {e}");
        }
        // Whole tables of them as well.
        for t in ["server", "consent", "scripts", "tls"] {
            let e = parse(&format!("[{t}]\nx = \"{SECRET}\"\n")).unwrap_err();
            assert!(e.contains(t) && !e.contains(SECRET), "{t}: {e}");
        }
    }

    #[test]
    fn errors_say_the_line() {
        let e = parse("name = \"Example Org\"\n\n[ai]\ntimeout = 5\n").unwrap_err();
        assert!(e.starts_with("line 4: ") && e.contains("timeout_ms"), "{e}");
        let e = parse("name = \"Example Org\"\nname = \n").unwrap_err();
        assert!(e.starts_with("line 2: ") && !e.contains('\n'), "{e}");
        let e = parse("[engines]\nspeech = \"device\"\ncleanup = \"quantum\"\n").unwrap_err();
        assert!(e.starts_with("line 3: ") && e.contains("quantum"), "{e}");
        // Saved by Notepad: a byte order mark and CRLF.
        let s = parse("\u{feff}name = \"Example Org\"\r\nlanguages = []\r\n").unwrap();
        assert_eq!(s.languages, Some(vec![]));
    }

    #[test]
    fn a_broken_edit_keeps_the_last_good_version() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("org-setup.toml");
        let s = OrgSetupStore::open(p.clone());
        let name = |s: &OrgSetupStore| s.get().map(|x| x.and_then(|x| x.name));
        assert_eq!(name(&s), Ok(None));
        // Broken before it was ever good: an error, not "no file".
        std::fs::write(&p, "nmae = \"One\"").unwrap();
        assert!(name(&s).unwrap_err().contains("nmae"));
        std::fs::write(&p, "name = \"One\"").unwrap();
        assert_eq!(name(&s), Ok(Some("One".into())));
        for bad in [
            "name = \"Two\"\ntoken = \"x\"".to_string(),
            "name = ".into(),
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
