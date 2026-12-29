//! The network-free half of a webhook sink (D105, D116): the URL check,
//! the redaction used in every message and log, the JSON body, and the
//! failure text. The POST itself is `murmur-cloud`'s `webhook` feature;
//! this half is here so a build without network code (Windows
//! `local,app`) still validates and formats the same way.
//!
//! Addresses (D116, like the user's own server since D111): `https://` or
//! plain `http://`, to any address, with no opt-in. The URL is the user's
//! choice; [`check_url`] checks only its shape. The URL is user config,
//! not a secret, but its query string may carry a token: messages and
//! logs only ever show [`redact`]ed URLs.

use std::time::Duration;

/// The whole request (connect, send, answer) gives up after this.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// Why a send failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The server answered with a non-2xx status.
    Status(u16),
    /// A non-2xx status with the server's short message ([`server_message`]).
    Said(u16, String),
    /// No answer: connection, timeout, bad URL.
    Other(String),
}

/// A send as an action's report has it: a 2xx is `Ok`, anything else is
/// the pill's text (`Webhook failed (HTTP 500)`).
pub fn outcome(r: Result<u16, Failure>) -> Result<(), String> {
    match r {
        Ok(_) => Ok(()),
        Err(Failure::Status(code)) => Err(format!("Webhook failed (HTTP {code})")),
        Err(Failure::Said(code, text)) => {
            let tail = format!(" (HTTP {code})");
            let room = PILL_CHARS_MAX - tail.chars().count();
            Err(if text.chars().count() > room {
                let cut: String = text.chars().take(room - 1).collect();
                format!("{}…{tail}", cut.trim_end())
            } else {
                format!("{text}{tail}")
            })
        }
        Err(Failure::Other(why)) => Err(format!("Webhook failed: {why}")),
    }
}

const SCHEME_ERR: &str = "the webhook URL must start with https:// or http://";

/// Check a webhook URL's shape (Settings save, and again before each
/// send). Errors never contain the query string.
pub fn check_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.chars().any(char::is_whitespace) {
        return Err("the webhook URL must not contain spaces".into());
    }
    let (scheme, rest) = url.split_once("://").ok_or(SCHEME_ERR)?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "https" | "http") {
        return Err(SCHEME_ERR.into());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err("the webhook URL must not contain a user name or password".into());
    }
    let (host, port) = split_host_port(authority)?;
    crate::net::validate_host(host).map_err(|e| format!("the webhook URL's host: {e}"))?;
    if let Some(p) = port {
        p.parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or("the webhook URL's port must be 1-65535")?;
    }
    Ok(())
}

/// [`check_url`] for a webhook that sends a key in header `key_header`
/// (D256; `""` = none): only over `https://`.
pub fn check_url_with_key(url: &str, key_header: &str) -> Result<(), String> {
    check_url(url)?;
    let https = |u: &str| {
        u.get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    };
    if !key_header.is_empty() && !https(url.trim()) {
        return Err("with a key, the webhook URL must start with https://".into());
    }
    Ok(())
}

/// A key as typed: trimmed, one line of printable ASCII (`Bearer …` has a space).
pub fn clean_key(raw: &str) -> Result<String, String> {
    let k = raw.trim();
    if k.is_empty() || k.len() > 1024 || !k.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return Err("the key must be one line of plain letters, digits and signs".into());
    }
    Ok(k.to_string())
}

/// The header [`check_url_with_key`]'s webhook sends, right before the send:
/// `saved` is the plugin's key and the address it was entered for. It goes to
/// no other address (D228), and without it nothing is sent.
pub fn key_to_send<'a>(
    plugin: &str,
    url: &str,
    key_header: &'a str,
    saved: Option<(&'a str, &str)>,
) -> Result<Option<(&'a str, &'a str)>, String> {
    if key_header.is_empty() {
        return Ok(None);
    }
    check_url_with_key(url, key_header)?;
    match saved {
        Some((key, address)) if !key.is_empty() && address.trim() == url.trim() => {
            Ok(Some((key_header, key)))
        }
        _ => Err(format!("Add the key for {}", plugin.trim())),
    }
}

/// `host[:port]` or `[v6][:port]` → (host, port).
fn split_host_port(authority: &str) -> Result<(&str, Option<&str>), String> {
    if authority.is_empty() {
        return Err("the webhook URL has no host".into());
    }
    if let Some(after) = authority.strip_prefix('[') {
        let (v6, tail) = after
            .split_once(']')
            .ok_or("the webhook URL's IPv6 address has no closing ]")?;
        return match tail {
            "" => Ok((v6, None)),
            t => t
                .strip_prefix(':')
                .map(|p| (v6, Some(p)))
                .ok_or_else(|| "the webhook URL's port is not valid".into()),
        };
    }
    Ok(match authority.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    })
}

/// The host a valid webhook URL sends to (`hooks.example.com`, `fd00::1`):
/// what "Sends to:" and the privacy sheet name. `None` for a URL
/// [`check_url`] refuses.
pub fn host(url: &str) -> Option<String> {
    check_url(url).ok()?;
    let rest = url.trim().split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    split_host_port(authority)
        .ok()
        .map(|(h, _)| h.to_ascii_lowercase())
}

/// The URL without its query string and fragment: safe to show and log.
pub fn redact(url: &str) -> String {
    let url = url.trim();
    let cut = url.find(['?', '#']).unwrap_or(url.len());
    let mut s = url[..cut].to_string();
    if cut < url.len() {
        s.push_str("?…");
    }
    s
}

/// The body for `text` (cleaned) and `raw`, dictated into `app`, sent at
/// `now_ms` (Unix ms), with an AI step's `fields`: the action's envelope.
pub fn body(
    text: &str,
    raw: &str,
    app: &str,
    now_ms: u64,
    fields: Option<serde_json::Map<String, serde_json::Value>>,
) -> String {
    murmur_core::actions::Envelope {
        text: text.into(),
        raw: raw.into(),
        app: app.into(),
        time: murmur_core::clock::iso8601_ms(now_ms),
        fields,
    }
    .to_json()
}

/// The most body bytes a failed send reads for its message.
pub const MESSAGE_BODY_MAX: usize = 2048;
/// The longest pill line a server's message makes, `(HTTP n)` included.
const PILL_CHARS_MAX: usize = 80;

/// The short message a non-2xx answer carries, fit for the pill: the body
/// as short plain text, or a JSON body's top-level `message` / `error` /
/// `detail` string, folded to one line ([`outcome`] caps its length).
/// `None` (the caller keeps "Webhook failed (HTTP n)") unless the type is
/// `text/plain`, `application/json` or absent; and for HTML, a body over
/// [`MESSAGE_BODY_MAX`] bytes, an empty body, JSON that does not parse or
/// has no such string, control or invisible format characters, or text
/// that looks like a URL or a credential.
pub fn server_message(content_type: Option<&str>, body: &[u8]) -> Option<String> {
    let typed_ok = content_type.is_none_or(|c| {
        let c = c.to_ascii_lowercase();
        let mime = c.split(';').next().unwrap_or("").trim();
        mime == "text/plain" || mime == "application/json"
    });
    if body.len() > MESSAGE_BODY_MAX || !typed_ok {
        return None;
    }
    let text = std::str::from_utf8(body).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).trim();
    if text.starts_with('<') {
        return None;
    }
    let text = match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Object(o)) => ["message", "error", "detail"]
            .iter()
            .find_map(|k| o.get(*k)?.as_str())?
            .to_string(),
        Ok(serde_json::Value::String(s)) => s,
        Ok(_) => return None,
        // Broken or cut-off JSON: never show a piece of it.
        Err(_) if text.starts_with(['{', '[', '"']) => return None,
        Err(_) => text.to_string(),
    };
    // Line breaks and tabs fold to spaces; any other control or format
    // character (bidi overrides, zero-width, ESC, NUL) refuses the text.
    if text
        .chars()
        .any(|c| (c.is_control() && !c.is_whitespace()) || is_format(c))
    {
        return None;
    }
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let words: Vec<&str> = line.split(' ').collect();
    let basic = words.windows(2).any(|w| {
        w[0].eq_ignore_ascii_case("basic")
            && w[1].len() >= 8
            && w[1]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c))
    });
    if line.is_empty() || basic || words.iter().any(|w| secretish(w)) {
        return None;
    }
    Some(line)
}

/// Unicode's format characters (category Cf): invisible, and some reorder
/// the text around them.
fn is_format(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x0890..=0x0891
        | 0x08E2 | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064
        | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD
        | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A
        | 0xE0001 | 0xE0020..=0xE007F)
}

/// A word that may be a URL, an address with a user name, or a token.
fn secretish(word: &str) -> bool {
    let w = word.to_ascii_lowercase();
    let run = word
        .split(|c: char| !(c.is_ascii_alphanumeric() || "-_+/=.".contains(c)))
        .any(|r| {
            r.len() >= 20
                && r.chars().any(|c| c.is_ascii_digit())
                && r.chars().any(|c| c.is_ascii_alphabetic())
        });
    run || w.contains("://")
        || w.contains('@')
        || w.starts_with("www.")
        || w.starts_with("bearer")
        || w.starts_with("sk-")
        || w.starts_with("gsk_")
        || ["token", "key", "secret", "password", "auth"]
            .iter()
            .any(|k| w.contains(&format!("{k}=")) || w.contains(&format!("{k}:")))
}

/// The failure text of a send that got no answer in time.
pub fn timeout_message() -> String {
    format!("no answer within {} s", TIMEOUT.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_and_http_to_any_host() {
        for u in [
            "https://hooks.example.com/in?token=abc",
            "HTTP://hooks.example.com:8080/in",
            "http://127.0.0.1:8080/hook",
            "http://localhost/hook",
            "http://192.168.1.20/hook",
            "http://10.0.0.5:5678/webhook/x",
            "http://100.64.0.10/hook",
            "http://[fd00::1]:9000/",
            "http://my-nas/hook",
            // D116: public addresses too, by IP or by name.
            "http://203.0.113.9/hook",
            "http://[2001:db8::1]:8080/hook",
            "http://hooks.example.com/in?token=abc",
        ] {
            assert!(check_url(u).is_ok(), "{u}");
        }
    }

    #[test]
    fn bad_urls_are_refused_without_echoing_the_query() {
        for u in [
            "",
            "hooks.example.com/in",
            "ftp://example.com/x",
            "https://",
            "https://a b.example.com/",
            "https://user:pw@example.com/",
            "https://example.com:0/",
            "https://example.com:99999/",
            "https://[fd00::1/",
        ] {
            assert!(check_url(u).is_err(), "{u}");
        }
        let e = check_url("ftp://203.0.113.9/hook?token=s3cret").unwrap_err();
        assert!(!e.contains("s3cret"), "{e}");
        assert_eq!(e, SCHEME_ERR);
    }

    #[test]
    fn a_key_goes_only_over_https_to_the_address_it_was_entered_for() {
        let url = "https://hooks.example.com/in?u=1";
        let send = |url: &str, saved| key_to_send(" Notes ", url, "X-Api-Key", saved);
        assert_eq!(
            send(url, Some(("k3y", url))),
            Ok(Some(("X-Api-Key", "k3y")))
        );
        let missing = Err("Add the key for Notes".to_string());
        assert_eq!(send(url, None), missing);
        assert_eq!(send(url, Some(("", url))), missing);
        for other in [
            "https://hooks.example.com/other",
            "https://evil.example.com/in?u=1",
            "http://hooks.example.com/in?u=1",
        ] {
            assert_eq!(send(url, Some(("k3y", other))), missing, "{other}");
        }
        let plain = "http://hooks.example.com/in";
        assert!(send(plain, Some(("k3y", plain)))
            .unwrap_err()
            .contains("https://"));
        // Without a header D116's rule holds, and a saved key is not sent.
        assert_eq!(
            key_to_send("Notes", plain, "", Some(("k3y", plain))),
            Ok(None)
        );
        assert!(check_url_with_key(plain, "").is_ok());
        assert!(check_url_with_key("HTTPS://hooks.example.com/in", "X-Api-Key").is_ok());
    }

    #[test]
    fn a_key_is_one_line_of_ascii() {
        assert_eq!(clean_key(" Bearer abc \n").as_deref(), Ok("Bearer abc"));
        for bad in ["", "  ", "a\nb", "a\rb", "מפתח"] {
            assert!(clean_key(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn host_names_where_it_sends_without_port_or_query() {
        assert_eq!(
            host("https://Hooks.Example.com:8443/in?token=s3cret").as_deref(),
            Some("hooks.example.com")
        );
        assert_eq!(host("http://[fd00::1]:9000/").as_deref(), Some("fd00::1"));
        assert_eq!(host("ftp://example.com/"), None);
        assert_eq!(host(""), None);
    }

    #[test]
    fn a_short_server_message_is_shown_with_the_status() {
        let said = |ct: Option<&str>, b: &[u8]| server_message(ct, b);
        assert_eq!(
            said(Some("text/plain"), b"No matching device\n").as_deref(),
            Some("No matching device")
        );
        assert_eq!(
            outcome(Err(Failure::Said(422, "No matching device".into()))),
            Err("No matching device (HTTP 422)".into())
        );
        let json = br#"{"error": "Quota\nreached", "code": 9}"#;
        assert_eq!(
            said(Some("application/json"), json).as_deref(),
            Some("Quota reached")
        );
        assert_eq!(
            said(None, br#"{"detail":"Not found","message":1}"#).as_deref(),
            Some("Not found")
        );
        assert_eq!(
            said(
                Some("text/plain; charset=utf-8"),
                "\u{feff}Device offline".as_bytes()
            )
            .as_deref(),
            Some("Device offline")
        );
        assert_eq!(
            said(None, b"Basic plan expired").as_deref(),
            Some("Basic plan expired")
        );
        let long = "word ".repeat(40);
        let pill = outcome(Err(Failure::Said(
            422,
            said(None, long.as_bytes()).unwrap(),
        )))
        .unwrap_err();
        assert!(pill.ends_with("… (HTTP 422)"), "{pill}");
        assert_eq!(pill.chars().count(), 80, "{pill}");
    }

    #[test]
    fn unfit_bodies_keep_the_plain_failure() {
        for (ct, b) in [
            (Some("text/html; charset=utf-8"), b"Bad gateway".as_slice()),
            (None, b"<!DOCTYPE html><html>Oops</html>".as_slice()),
            (None, b"".as_slice()),
            (None, b"   \n ".as_slice()),
            (None, br#"{"status":"bad"}"#.as_slice()),
            (None, br#"[1,2]"#.as_slice()),
            (None, b"Denied for token=abc".as_slice()),
            (None, b"Bad key sk-or-v1-0123456789abcdef".as_slice()),
            (None, b"Use https://user:pw@hooks.example.com/x".as_slice()),
            (None, b"Bearer abc".as_slice()),
            (
                None,
                br#"{"error":"bad Ab3dE5fG7hJ9kL1mN3pQ5rS"}"#.as_slice(),
            ),
        ] {
            assert_eq!(
                server_message(ct, b),
                None,
                "{:?}",
                String::from_utf8_lossy(b)
            );
        }
        let huge = "x ".repeat(MESSAGE_BODY_MAX);
        assert_eq!(server_message(None, huge.as_bytes()), None);
    }

    #[test]
    fn redact_drops_the_query_and_fragment() {
        assert_eq!(
            redact("https://hooks.example.com/in?token=s3cret"),
            "https://hooks.example.com/in?…"
        );
        assert_eq!(
            redact("https://h.example.com/a#frag"),
            "https://h.example.com/a?…"
        );
        assert_eq!(
            redact(" https://h.example.com/a "),
            "https://h.example.com/a"
        );
    }

    #[test]
    fn body_has_text_raw_app_and_an_iso_time() {
        let b = body(
            "Hello there.",
            "hello there",
            "notepad.exe",
            1_790_000_000_123,
            None,
        );
        // D105's body, byte for byte (what a migrated action sends).
        assert_eq!(
            b,
            r#"{"text":"Hello there.","raw":"hello there","app":"notepad.exe","time":"2026-09-21T14:13:20.123Z"}"#
        );
    }

    /// Golden bodies (the D105 envelope, with and without an AI step's
    /// fields): every platform's webhook must send these bytes.
    #[test]
    fn golden_body_with_and_without_ai_fields() {
        let fields = serde_json::json!({"title": "Buy oat milk", "due": null, "list": "errands"});
        let plain = body("Buy oat milk.", "buy oat milk", "", 1_793_096_130_123, None);
        assert_eq!(
            plain,
            r#"{"text":"Buy oat milk.","raw":"buy oat milk","app":"","time":"2026-10-27T10:15:30.123Z"}"#
        );
        let with = body(
            "Buy oat milk.",
            "buy oat milk",
            "notepad.exe",
            0,
            fields.as_object().cloned(),
        );
        assert_eq!(
            with,
            r#"{"text":"Buy oat milk.","raw":"buy oat milk","app":"notepad.exe","time":"1970-01-01T00:00:00.000Z","fields":{"due":null,"list":"errands","title":"Buy oat milk"}}"#
        );
    }

    #[test]
    fn outcomes_name_the_http_status() {
        assert_eq!(
            outcome(Err(Failure::Status(503))),
            Err("Webhook failed (HTTP 503)".into())
        );
        assert_eq!(
            outcome(Err(Failure::Other("could not connect".into()))),
            Err("Webhook failed: could not connect".into())
        );
        assert_eq!(outcome(Ok(204)), Ok(()));
        assert_eq!(timeout_message(), "no answer within 10 s");
    }
}
