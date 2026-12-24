//! D39 admin API for the Android "Users & keys" page (feature `admin`, only
//! in the `hybrid` / `remote` flavours). JSON in, JSON out over
//! [`murmur_remote::admin::AdminClient`], so the JNI layer (`jni_admin`) stays
//! a thin string shim and this is testable without a JVM.
//!
//! Every function takes the saved server config (`ServerConfig` JSON, the
//! same one `nativeProbeServer` gets), blocks for at most
//! `murmur_remote::admin::REQUEST_TIMEOUT`, and never fails: it answers
//! `{"ok":true,"value":<answer>}` or `{"ok":false,"code":"…","message":"…"}`
//! (`code` = the `murmur_protocol::admin::code` values; with `throttled`,
//! D112, also `"retry_after_s":N` when the server sent a wait).
//!
//! Privacy: nothing here logs. A created key's secret exists only in the
//! returned string; the decoded copy is wiped before returning.

use murmur_protocol::admin::{code, AdminError, CreatedKey};
use murmur_protocol::dictionary::TeamDictionary;
use murmur_protocol::sign_in::SignIn;
use murmur_remote::admin::AdminClient;
use murmur_remote::org_setup::OrgSetupCache;
use murmur_remote::plugins::PluginsCache;
use murmur_remote::team_dict::TeamDictCache;
use murmur_router::ServerConfig;
use serde::Serialize;

fn config(server_json: &str) -> Result<ServerConfig, AdminError> {
    serde_json::from_str(server_json)
        .map_err(|e| AdminError::new(code::BAD_REQUEST, format!("bad server config: {e}")))
}

pub(crate) fn client_name() -> String {
    format!("murmur-android {}", murmur_build_info::FULL)
}

fn admin_client(cfg: ServerConfig) -> AdminClient {
    AdminClient::new(cfg, &client_name())
}

fn client(server_json: &str) -> Result<AdminClient, AdminError> {
    saved_client(config(server_json)?)
}

pub(crate) fn saved_client(cfg: ServerConfig) -> Result<AdminClient, AdminError> {
    if cfg.host.is_empty() || cfg.token.is_empty() {
        return Err(AdminError::new(
            code::BAD_REQUEST,
            "save a server address and token first",
        ));
    }
    Ok(admin_client(cfg))
}

fn ok<T: Serialize>(v: &T) -> String {
    #[derive(Serialize)]
    struct Ok<'a, T> {
        ok: bool,
        value: &'a T,
    }
    serde_json::to_string(&Ok { ok: true, value: v }).unwrap_or_else(|e| {
        err(&AdminError::new(
            code::SERVER_ERROR,
            format!("encode answer: {e}"),
        ))
    })
}

fn err(e: &AdminError) -> String {
    let mut j = serde_json::json!({"ok": false, "code": e.code, "message": e.message});
    if let Some(n) = e.retry_after_s {
        j["retry_after_s"] = n.into();
    }
    j.to_string()
}

pub(crate) fn answer<T: Serialize>(r: Result<T, AdminError>) -> String {
    match r {
        Ok(v) => ok(&v),
        Err(e) => err(&e),
    }
}

/// `GET /v1/whoami`: `{id, name, admin}` of the config's key.
pub fn whoami(server_json: &str) -> String {
    answer(client(server_json).and_then(|c| c.whoami()))
}

/// `GET /v1/admin/keys`: `{keys:[…]}` (admin key only, else `forbidden`).
pub fn list_keys(server_json: &str) -> String {
    answer(client(server_json).and_then(|c| c.list_keys()))
}

/// `POST /v1/admin/keys`: `{key, secret}`. The only copy of the secret is
/// in the returned string (the caller wipes it after handing it on).
pub fn create_key(server_json: &str, name: &str, admin: bool) -> String {
    let name = name.trim();
    if name.is_empty() {
        return err(&AdminError::new(
            code::BAD_REQUEST,
            "give the key a name, e.g. phone or laptop",
        ));
    }
    created(client(server_json).and_then(|c| c.create_key(name, admin)))
}

fn created(r: Result<CreatedKey, AdminError>) -> String {
    match r {
        Ok(mut created) => {
            let s = ok(&created);
            wipe(&mut created.secret);
            s
        }
        Err(e) => err(&e),
    }
}

/// `POST /v1/sign-in` (D220): the person's AI key for a Murmur key of this
/// device, `{key, secret}` like [`create_key`]. `server_json` needs no token
/// (one is not sent). `device_id`: 22-128 random characters the app made once
/// and keeps private.
pub fn sign_in(
    server_json: &str,
    ai_key: String,
    device_id: String,
    device_name: String,
) -> String {
    let mut req = SignIn {
        ai_key,
        device_id,
        device_name,
    };
    let r = created(match config(server_json) {
        Ok(cfg) if cfg.host.is_empty() => Err(AdminError::new(
            code::BAD_REQUEST,
            "type the server's address first",
        )),
        Ok(cfg) => admin_client(cfg).sign_in(&req),
        Err(e) => Err(e),
    });
    wipe(&mut req.ai_key);
    r
}

/// `DELETE /v1/admin/keys/{id}`: `{key}` (refuses the last admin key).
pub fn revoke_key(server_json: &str, id: &str) -> String {
    answer(client(server_json).and_then(|c| c.revoke_key(id)))
}

/// Read aloud with murmur-server's voice (D137), blocking: `text` as a WAV
/// in `voice` ("" = the server's default) for BCP-47 `lang` at `speed`.
/// `None` = no address or token saved (nothing is sent), or any failure
/// (unreachable, no voice model, a language it doesn't read): the shell
/// then tries its next voice. Uses the saved server whatever the dictation
/// switch says, like Windows (D141).
pub fn server_speech(
    server_json: &str,
    text: &str,
    voice: &str,
    lang: &str,
    speed: f32,
) -> Option<Vec<u8>> {
    client(server_json)
        .ok()?
        .speech(text, voice, lang, speed)
        .ok()
}

/// The team dictionary cache for `server_json`'s server at `cache_path`.
fn team(server_json: &str, cache_path: &str) -> Result<(AdminClient, TeamDictCache), AdminError> {
    if cache_path.trim().is_empty() {
        return Err(AdminError::new(code::BAD_REQUEST, "no cache path"));
    }
    Ok((client(server_json)?, TeamDictCache::new(cache_path)))
}

/// The team dictionary cached at `cache_path` for `server_json`'s server,
/// without any network: `{entries:[{word, replacement?}]}` (empty for no
/// server, another server's cache or none). For the app's start, before
/// the first refresh.
pub fn team_dictionary_cached(server_json: &str, cache_path: &str) -> String {
    let server = serde_json::from_str::<ServerConfig>(server_json)
        .ok()
        .filter(|c| !c.host.trim().is_empty())
        .map(|c| c.addr());
    let entries = match server {
        Some(s) if !cache_path.trim().is_empty() => TeamDictCache::new(cache_path).load(&s),
        _ => Vec::new(),
    };
    ok(&TeamDictionary { entries })
}

/// `GET /v1/dictionary` with the cached ETag; caches a new list. Always
/// `ok`: `{entries, changed, error?:{code,message}}`, where `entries` is the
/// list to use now (the cached copy when the server can't be reached; empty
/// when it has no team dictionary). A bad config is an error answer.
pub fn team_dictionary_refresh(server_json: &str, cache_path: &str) -> String {
    match team(server_json, cache_path) {
        Ok((c, cache)) => ok(&cache.refresh(&c)),
        Err(e) => err(&e),
    }
}

/// `POST /v1/admin/dictionary` (admin key): add `word` (with `replacement`
/// when not blank) or replace the entry with that word, and cache the
/// answer. `{entries}`, or `forbidden` / `bad_request` (the message says
/// what is wrong with the entry) / `too_many`.
pub fn team_dictionary_add(
    server_json: &str,
    cache_path: &str,
    word: &str,
    replacement: &str,
) -> String {
    answer(team(server_json, cache_path).and_then(|(c, cache)| {
        let a = c.add_team_word(word, replacement)?;
        Ok(TeamDictionary {
            entries: cache.edited(&c, &a),
        })
    }))
}

/// `DELETE /v1/admin/dictionary` (admin key): remove `word` and cache the
/// answer. `{entries}`, or `forbidden` / `not_found`.
pub fn team_dictionary_remove(server_json: &str, cache_path: &str, word: &str) -> String {
    answer(team(server_json, cache_path).and_then(|(c, cache)| {
        let a = c.remove_team_entry(word)?;
        Ok(TeamDictionary {
            entries: cache.edited(&c, &a),
        })
    }))
}

/// `GET /v1/org-setup` (D214) with the cached ETag; caches a new document at
/// `cache_path`. Always `ok`: `{setup?, changed, error?:{code,message}}`
/// (`murmur_remote::org_setup::Refresh`), `setup` being the entries this
/// build knows; none, with the reason, when the server has no setup. A bad config is an error
/// answer.
pub fn org_setup_refresh(server_json: &str, cache_path: &str) -> String {
    if cache_path.trim().is_empty() {
        return err(&AdminError::new(code::BAD_REQUEST, "no cache path"));
    }
    answer(client(server_json).map(|c| OrgSetupCache::new(cache_path).refresh(&c)))
}

/// The server's plugins (D224) with the last good copy at `cache_path`
/// (only that copy, without the network, unless `fetch`): `value` =
/// `{file, error?}`, `file` being a plugins file's text without any plugins
/// when the server has none.
pub fn server_plugins(server_json: &str, cache_path: &str, fetch: bool) -> String {
    if cache_path.trim().is_empty() {
        return err(&AdminError::new(code::BAD_REQUEST, "no cache path"));
    }
    answer(client(server_json).map(|c| {
        let cache = PluginsCache::new(cache_path);
        let (va, error) = match fetch {
            true => cache.refresh(&c),
            false => (cache.cached(&c), None),
        };
        let mut v = serde_json::json!({"file": murmur_core::plugins_file::export(&va)});
        if let Some(e) = error {
            v["error"] = serde_json::to_value(e).unwrap_or_default();
        }
        v
    }))
}

/// Overwrite a string's bytes in place (best effort: copies made by
/// serde or the allocator are out of reach).
pub fn wipe(s: &mut String) {
    // SAFETY: zero bytes are valid UTF-8.
    unsafe { s.as_bytes_mut().fill(0) };
    s.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use murmur_protocol::dictionary::TeamEntry;

    fn v(s: &str) -> serde_json::Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn bad_or_missing_config_is_an_answer_not_a_panic() {
        let r = v(&whoami("not json"));
        assert_eq!(r["ok"], false);
        assert_eq!(r["code"], code::BAD_REQUEST);
        let r = v(&list_keys(r#"{"host":"","token":""}"#));
        assert_eq!(r["code"], code::BAD_REQUEST);
        assert!(r["message"].as_str().unwrap().contains("save a server"));
    }

    #[test]
    fn create_needs_a_name_and_revoke_a_sane_id() {
        let cfg = r#"{"host":"127.0.0.1","port":1,"token":"secret-token-0123456789"}"#;
        assert_eq!(v(&create_key(cfg, "  ", false))["code"], code::BAD_REQUEST);
        assert_eq!(v(&revoke_key(cfg, "../x"))["code"], code::BAD_REQUEST);
    }

    #[test]
    fn plaintext_to_a_public_host_is_dialled() {
        // D111: no cleartext rule; TEST-NET-3 goes nowhere, so only the
        // network fails, and an old `allow_plaintext` key is ignored.
        let cfg = r#"{"host":"203.0.113.5","tls":false,"allow_plaintext":true,"connect_timeout_ms":300,"token":"secret-token-0123456789"}"#;
        let r = v(&whoami(cfg));
        assert_eq!(r["code"], code::CONNECT_FAILED, "{r}");
        assert!(!r["message"].as_str().unwrap().contains("plaintext"), "{r}");
    }

    #[test]
    fn team_dictionary_without_a_server_or_with_a_bad_entry() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("team.json");
        let p = path.to_str().unwrap();
        // No server: nothing cached, and a refresh is a config error.
        let r = v(&team_dictionary_cached(r#"{"host":""}"#, p));
        assert_eq!(r["value"]["entries"], serde_json::json!([]));
        assert_eq!(v(&team_dictionary_cached("not json", p))["ok"], true);
        let r = v(&team_dictionary_refresh(r#"{"host":"","token":""}"#, p));
        assert_eq!(r["code"], code::BAD_REQUEST);
        // A bad entry is refused before any socket.
        let cfg = r#"{"host":"203.0.113.5","port":1,"token":"secret-token-0123456789"}"#;
        let r = v(&team_dictionary_add(cfg, p, "<b>x</b>", ""));
        assert_eq!(r["code"], code::BAD_REQUEST);
        assert!(r["message"].as_str().unwrap().contains("markup"), "{r}");
        assert_eq!(
            v(&team_dictionary_add(cfg, "", "ok", ""))["code"],
            code::BAD_REQUEST
        );
    }

    #[test]
    fn team_dictionary_offline_answers_the_cache() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("team.json");
        let p = path.to_str().unwrap();
        let cfg = r#"{"host":"127.0.0.1","port":1,"connect_timeout_ms":300,"token":"secret-token-0123456789"}"#;
        TeamDictCache::new(&path)
            .store(
                "127.0.0.1:1",
                &TeamDictionary {
                    entries: vec![TeamEntry {
                        word: "Quillon".into(),
                        replacement: None,
                    }],
                },
                Some("\"t\"".into()),
            )
            .unwrap();
        let r = v(&team_dictionary_cached(cfg, p));
        assert_eq!(r["value"]["entries"][0]["word"], "Quillon");
        let r = v(&team_dictionary_refresh(cfg, p));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["value"]["entries"][0]["word"], "Quillon");
        assert_eq!(r["value"]["changed"], false);
        assert_eq!(r["value"]["error"]["code"], code::CONNECT_FAILED);
    }

    #[test]
    fn server_speech_without_a_saved_server_sends_nothing() {
        assert_eq!(
            server_speech(r#"{"host":"","token":""}"#, "Hi.", "F4", "en", 1.0),
            None
        );
        assert_eq!(
            server_speech(r#"{"host":"127.0.0.1","token":""}"#, "Hi.", "F4", "en", 1.0),
            None
        );
        assert_eq!(server_speech("not json", "Hi.", "F4", "en", 1.0), None);
    }

    /// A one-request HTTP server on loopback: answers `reply` and hands
    /// back the request it got.
    fn mock(reply: &'static [u8]) -> (u16, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = c.read(&mut buf).unwrap();
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req).to_string();
                if let Some(head) = text.find("\r\n\r\n") {
                    let len = text[..head]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if req.len() >= head + 4 + len || n == 0 {
                        break;
                    }
                }
            }
            c.write_all(reply).unwrap();
            String::from_utf8_lossy(&req).to_string()
        });
        (port, h)
    }

    #[test]
    fn server_speech_posts_the_voice_language_and_text_and_returns_the_wav() {
        let (port, h) = mock(b"HTTP/1.1 200 OK\r\ncontent-type: audio/wav\r\ncontent-length: 12\r\nconnection: close\r\n\r\nRIFF\0\0\0\0WAVE");
        let cfg = format!(
            r#"{{"host":"127.0.0.1","port":{port},"tls":false,"token":"secret-token-0123456789"}}"#
        );
        let wav = server_speech(&cfg, "A synthetic sentence.", "F4", "en-US", 1.5);
        let req = h.join().unwrap();
        assert_eq!(wav.as_deref(), Some(&b"RIFF\0\0\0\0WAVE"[..]));
        assert!(req.starts_with("POST /v1/audio/speech "), "{req}");
        let body: serde_json::Value = v(&req[req.find("\r\n\r\n").unwrap() + 4..]);
        assert_eq!(body["input"], "A synthetic sentence.");
        assert_eq!(body["voice"], "F4");
        assert_eq!(body["language"], "en-US");
        assert_eq!(body["response_format"], "wav");
        assert_eq!(body["speed"], 1.5);
    }

    #[test]
    fn server_speech_refused_is_none_so_the_next_voice_reads() {
        let (port, h) = mock(b"HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
        let cfg = format!(
            r#"{{"host":"127.0.0.1","port":{port},"tls":false,"token":"secret-token-0123456789"}}"#
        );
        assert_eq!(server_speech(&cfg, "Shalom.", "F4", "he", 1.0), None);
        h.join().unwrap();
    }

    #[test]
    fn wipe_zeroes_and_clears() {
        let mut s = String::from("abc");
        wipe(&mut s);
        assert!(s.is_empty());
    }
}
