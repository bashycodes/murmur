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
    /// No answer: connection, timeout, bad URL.
    Other(String),
}

/// A send as an action's report has it: a 2xx is `Ok`, anything else is
/// the pill's text (`Webhook failed (HTTP 500)`).
pub fn outcome(r: Result<u16, Failure>) -> Result<(), String> {
    match r {
        Ok(_) => Ok(()),
        Err(Failure::Status(code)) => Err(format!("Webhook failed (HTTP {code})")),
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
