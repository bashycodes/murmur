//! The webhook sink of a voice action (D105): the dictation is POSTed as
//! JSON to the URL the action holds.
//!
//! Consent (D105, like D52): the user typed the URL and set the action's
//! shortcut, and Settings says what is sent there; that is the consent for
//! this route, which bypasses the router's cloud gate.
//!
//! Addresses (D116, like the user's own server since D111): `https://` or
//! plain `http://`, to any address, with no opt-in. The URL is the user's
//! choice; [`check_url`] checks only its shape. A name is resolved the
//! usual way when sending.
//!
//! One attempt, at most [`TIMEOUT`], no redirects, no retry. The URL is
//! user config, not a secret, but its query string may carry a token:
//! messages and logs only ever show [`redact`]ed URLs.

use std::time::Duration;

/// The whole request (connect, send, answer) gives up after this.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// Webhooks need network code: not in the client-only (`local,app`) build.
pub const CAN_WEBHOOK: bool = cfg!(feature = "webhook");

/// Overlay text after a successful send.
pub const SENT: &str = "Sent to webhook";
/// Overlay text when Esc came too late: the request had already gone out.
pub const ALREADY_SENT: &str = "Already sent to webhook";

/// Why a send failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The server answered with a non-2xx status.
    Status(u16),
    /// No answer: connection, timeout, bad URL.
    Other(String),
}

/// A send as the action's report has it: a 2xx is done, anything else
/// fails with the pill's text (`Webhook failed (HTTP 500)`).
pub fn outcome(r: Result<u16, Failure>) -> crate::voice_actions::Outcome {
    use crate::voice_actions::Outcome;
    match r {
        Ok(_) => Outcome::Done,
        Err(Failure::Status(code)) => Outcome::Failed(format!("Webhook failed (HTTP {code})")),
        Err(Failure::Other(why)) => Outcome::Failed(format!("Webhook failed: {why}")),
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
    murmur_router::net::validate_host(host).map_err(|e| format!("the webhook URL's host: {e}"))?;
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
        time: crate::debug_log::iso8601_ms(now_ms),
        fields,
    }
    .to_json()
}

/// POST `body` (JSON) to `url`: `Ok(status)` on a 2xx answer.
#[cfg(feature = "webhook")]
pub fn post(url: &str, body: &str) -> Result<u16, Failure> {
    post_with(url, body, &|b| b)
}

/// [`post`] with a last say over the client (tests: point a public name
/// at a local listener).
#[cfg(feature = "webhook")]
fn post_with(
    url: &str,
    body: &str,
    configure: &dyn Fn(reqwest::blocking::ClientBuilder) -> reqwest::blocking::ClientBuilder,
) -> Result<u16, Failure> {
    check_url(url).map_err(Failure::Other)?;
    let builder = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .connect_timeout(TIMEOUT)
        .timeout(TIMEOUT)
        .user_agent(concat!("murmur/", env!("CARGO_PKG_VERSION")));
    let client = configure(builder)
        .build()
        .map_err(|e| Failure::Other(e.without_url().to_string()))?;
    let r = client
        .post(url.trim())
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .map_err(|e| {
            Failure::Other(if e.is_timeout() {
                timeout_message()
            } else if e.is_connect() {
                "could not connect".into()
            } else {
                e.without_url().to_string()
            })
        })?;
    let code = r.status().as_u16();
    if r.status().is_success() {
        Ok(code)
    } else {
        Err(Failure::Status(code))
    }
}

/// The failure text of a send that got no answer in time.
pub fn timeout_message() -> String {
    format!("no answer within {} s", TIMEOUT.as_secs())
}

/// Without the `webhook` feature there is no network code to send with.
#[cfg(not(feature = "webhook"))]
pub fn post(_url: &str, _body: &str) -> Result<u16, Failure> {
    Err(Failure::Other("this build cannot send to a webhook".into()))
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
        use crate::voice_actions::Outcome;
        assert_eq!(
            outcome(Err(Failure::Status(503))),
            Outcome::Failed("Webhook failed (HTTP 503)".into())
        );
        assert_eq!(
            outcome(Err(Failure::Other("could not connect".into()))),
            Outcome::Failed("Webhook failed: could not connect".into())
        );
        assert_eq!(outcome(Ok(204)), Outcome::Done);
    }

    /// A one-request HTTP server on loopback: answers `status`, after
    /// `delay`, and hands back the request it read.
    #[cfg(feature = "webhook")]
    fn mock(status: &'static str, delay: Duration) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            // Headers, then Content-Length bytes of body.
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                    if req.len() >= end + 4 + len {
                        break;
                    }
                }
            }
            std::thread::sleep(delay);
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            String::from_utf8_lossy(&req).to_string()
        });
        (format!("http://127.0.0.1:{port}/hook?token=abc"), h)
    }

    #[cfg(feature = "webhook")]
    #[test]
    fn posts_the_json_body_to_a_local_server() {
        let (url, h) = mock("200 OK", Duration::ZERO);
        let b = body("Hi.", "hi", "notepad.exe", 0, None);
        assert_eq!(post(&url, &b), Ok(200));
        let req = h.join().unwrap();
        assert!(
            req.starts_with("POST /hook?token=abc HTTP/1.1\r\n"),
            "{req}"
        );
        assert!(req
            .to_ascii_lowercase()
            .contains("content-type: application/json"));
        assert!(req.ends_with(&b), "{req}");
    }

    /// The whole request, byte for byte: line, headers, body.
    #[cfg(feature = "webhook")]
    #[test]
    fn golden_request_bytes() {
        let (url, h) = mock("200 OK", Duration::ZERO);
        let port = url.split(':').nth(2).unwrap().split('/').next().unwrap();
        let b = body("Hi.", "hi", "notepad.exe", 0, None);
        assert_eq!(post(&url, &b), Ok(200));
        assert_eq!(
            h.join().unwrap(),
            format!(
                "POST /hook?token=abc HTTP/1.1\r\ncontent-type: application/json\r\ncontent-length: {}\r\naccept: */*\r\nuser-agent: murmur/{}\r\nhost: 127.0.0.1:{port}\r\n\r\n{b}",
                b.len(),
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[cfg(feature = "webhook")]
    #[test]
    fn a_non_2xx_answer_is_a_failure_with_its_status() {
        let (url, h) = mock("500 Internal Server Error", Duration::ZERO);
        assert_eq!(post(&url, "{}"), Err(Failure::Status(500)));
        h.join().unwrap();
        let (url, h) = mock("302 Found", Duration::ZERO);
        assert_eq!(
            post(&url, "{}"),
            Err(Failure::Status(302)),
            "no redirect follow"
        );
        h.join().unwrap();
    }

    #[cfg(feature = "webhook")]
    #[test]
    fn a_silent_server_times_out_after_ten_seconds_without_retrying() {
        let (url, h) = mock("200 OK", TIMEOUT + Duration::from_secs(2));
        let t = std::time::Instant::now();
        let r = post(&url, "{}");
        let took = t.elapsed();
        assert_eq!(r, Err(Failure::Other(timeout_message())));
        assert_eq!(timeout_message(), "no answer within 10 s");
        assert!(
            took >= TIMEOUT && took < TIMEOUT + Duration::from_secs(2),
            "{took:?}"
        );
        // One request only: the mock served exactly one and exits.
        h.join().unwrap();
    }

    #[cfg(feature = "webhook")]
    #[test]
    fn nothing_listening_is_a_connect_failure_without_the_query() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let r = post(&format!("http://127.0.0.1:{port}/h?token=s3cret"), "{}");
        let Err(Failure::Other(why)) = r else {
            panic!("{r:?}")
        };
        assert!(!why.contains("s3cret"), "{why}");
    }

    #[cfg(feature = "webhook")]
    #[test]
    fn cleartext_to_a_public_name_is_sent() {
        // D116: plain http:// to a public name goes out like any other
        // send. The name is pointed at the local mock: no real DNS.
        let (local, h) = mock("204 No Content", Duration::ZERO);
        let addr: std::net::SocketAddr = local
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let url = format!("http://hooks.example.com:{}/in?token=abc", addr.port());
        let b = body("Hi.", "hi", "notepad.exe", 0, None);
        let r = post_with(&url, &b, &|c| c.resolve("hooks.example.com", addr));
        assert_eq!(r, Ok(204));
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /in?token=abc HTTP/1.1\r\n"), "{req}");
        assert!(
            req.to_ascii_lowercase()
                .contains(&format!("host: hooks.example.com:{}", addr.port())),
            "{req}"
        );
        assert!(req.ends_with(&b), "{req}");
    }
}
