//! The webhook sink's POST (D105, D116), shared by Windows and Android:
//! one attempt, at most [`TIMEOUT`], no redirects, no retry. Consent: the
//! user typed the URL and set the action up, and the app says what is
//! sent there (D105, like D52); this route bypasses the router's cloud
//! gate. The check, redaction, body and failure text are
//! `murmur_router::webhook`, re-exported here.

pub use murmur_router::webhook::*;

/// POST `body` (JSON) to `url`, with `key` (a header's name and value,
/// [`key_to_send`]): `Ok(status)` on a 2xx answer.
pub fn post(url: &str, body: &str, key: Option<(&str, &str)>) -> Result<u16, Failure> {
    post_with(url, body, key, &|b| b)
}

/// [`post`] with a last say over the client (tests: point a public name
/// at a local listener).
fn post_with(
    url: &str,
    body: &str,
    key: Option<(&str, &str)>,
    configure: &dyn Fn(reqwest::blocking::ClientBuilder) -> reqwest::blocking::ClientBuilder,
) -> Result<u16, Failure> {
    check_url(url).map_err(Failure::Other)?;
    let deadline = std::time::Instant::now() + TIMEOUT;
    let builder = murmur_tls::reqwest_builder()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .connect_timeout(TIMEOUT)
        .timeout(TIMEOUT);
    let client = configure(builder)
        .build()
        .map_err(|e| Failure::Other(e.without_url().to_string()))?;
    let mut request = client.post(url.trim());
    if let Some((name, value)) = key {
        let mut value = reqwest::header::HeaderValue::from_str(value)
            .map_err(|_| Failure::Other("the key can't be sent".into()))?;
        value.set_sensitive(true);
        request = request.header(name, value);
    }
    let r = request
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .map_err(|e| {
            let host = e.url().and_then(|u| u.host_str()).unwrap_or("the server");
            Failure::Other(if let Some(why) = murmur_tls::cert_error_text(&e, host) {
                why
            } else if e.is_timeout() {
                timeout_message()
            } else if e.is_connect() {
                "could not connect".into()
            } else {
                e.without_url().to_string()
            })
        })?;
    let code = r.status().as_u16();
    if r.status().is_success() {
        return Ok(code);
    }
    let ct = r
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    Err(
        match read_capped(r, deadline).and_then(|b| server_message(ct.as_deref(), &b)) {
            // A server that repeats the key back must not get it on screen.
            Some(text) if !key.is_some_and(|(_, k)| text.contains(k)) => Failure::Said(code, text),
            _ => Failure::Status(code),
        },
    )
}

/// The whole body of a failed send, if it ends by `deadline` within
/// [`MESSAGE_BODY_MAX`] bytes; `None` if it is longer, slower, or the
/// read fails (never part of a body). The client's timeout restarts at
/// each read, so a server trickling bytes is cut off here instead: the
/// reader gives up by `deadline`, its thread at the next read after it.
fn read_capped<R: std::io::Read + Send + 'static>(
    r: R,
    deadline: std::time::Instant,
) -> Option<Vec<u8>> {
    use std::io::Read;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // One byte past the cap, so an oversized body is seen without reading it all.
        let mut r = r.take(MESSAGE_BODY_MAX as u64 + 1);
        let mut buf = Vec::new();
        let mut chunk = [0u8; 512];
        let whole = loop {
            match r.read(&mut chunk) {
                Ok(0) => break buf.len() <= MESSAGE_BODY_MAX,
                Ok(n) if std::time::Instant::now() < deadline => buf.extend_from_slice(&chunk[..n]),
                Ok(_) | Err(_) => break false,
            }
        };
        let _ = tx.send(whole.then_some(buf));
    });
    rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A one-request HTTP server on loopback: answers `status`, after
    /// `delay`, and hands back the request it read.
    fn mock(status: &'static str, delay: Duration) -> (String, std::thread::JoinHandle<String>) {
        mock_body(status, delay, "")
    }

    /// [`mock`] answering with `reply` as a plain-text body.
    fn mock_body(
        status: &'static str,
        delay: Duration,
        reply: &'static str,
    ) -> (String, std::thread::JoinHandle<String>) {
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
                "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            String::from_utf8_lossy(&req).to_string()
        });
        (format!("http://127.0.0.1:{port}/hook?token=abc"), h)
    }

    #[test]
    fn posts_the_json_body_to_a_local_server() {
        let (url, h) = mock("200 OK", Duration::ZERO);
        let b = body("Hi.", "hi", "notepad.exe", 0, None);
        assert_eq!(post(&url, &b, None), Ok(200));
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
    #[test]
    fn golden_request_bytes() {
        let (url, h) = mock("200 OK", Duration::ZERO);
        let port = url.split(':').nth(2).unwrap().split('/').next().unwrap();
        let b = body("Hi.", "hi", "notepad.exe", 0, None);
        assert_eq!(post(&url, &b, None), Ok(200));
        assert_eq!(
            h.join().unwrap(),
            format!(
                "POST /hook?token=abc HTTP/1.1\r\ncontent-type: application/json\r\ncontent-length: {}\r\naccept: */*\r\nuser-agent: murmur/{}\r\nhost: 127.0.0.1:{port}\r\n\r\n{b}",
                b.len(),
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    /// D256: a service's own five fields and its key header, and the key
    /// nowhere else in the request.
    #[test]
    fn a_template_and_a_key_header_send_exactly_that() {
        use murmur_core::actions::{render_body, with_capture};
        let template = r#"{"captureId":"{{id}}","text":"{{text}}","capturedAt":"{{time}}","timezone":"{{timezone}}","source":"{{source}}"}"#;
        let text = "לקנות \"חלב\"\nand a back\\slash";
        let env = body(text, "raw words", "app", 1_793_096_130_123, None);
        let id = "3f2b8c1e-5d4a-4b6f-9a7e-0c1d2e3f4a5b";
        let env = with_capture(template, env, id, "Europe/Paris", "android");
        let b = render_body(template, &env);
        let (url, h) = mock("200 OK", Duration::ZERO);
        assert_eq!(post(&url, &b, Some(("X-Api-Key", "s3cret-k3y"))), Ok(200));
        let req = h.join().unwrap();
        let (head, sent) = req.split_once("\r\n\r\n").unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(sent).unwrap(),
            serde_json::json!({"captureId": id, "text": text,
                "capturedAt": "2026-10-27T10:15:30.123Z", "timezone": "Europe/Paris",
                "source": "android"})
        );
        assert!(head.contains("\r\nx-api-key: s3cret-k3y\r\n"), "{head}");
        assert_eq!(req.matches("s3cret-k3y").count(), 1, "{req}");
    }

    #[test]
    fn a_key_the_server_repeats_is_not_shown() {
        let (url, h) = mock_body("401 Unauthorized", Duration::ZERO, "Unknown caller k3y9");
        assert_eq!(
            post(&url, "{}", Some(("X-Api-Key", "k3y9"))),
            Err(Failure::Status(401))
        );
        h.join().unwrap();
        let bad = post(&url, "{}", Some(("X-Api-Key", "k3y\n9")));
        assert_eq!(bad, Err(Failure::Other("the key can't be sent".into())));
    }

    #[test]
    fn a_non_2xx_answer_is_a_failure_with_its_status() {
        let (url, h) = mock("500 Internal Server Error", Duration::ZERO);
        assert_eq!(post(&url, "{}", None), Err(Failure::Status(500)));
        h.join().unwrap();
        let (url, h) = mock("302 Found", Duration::ZERO);
        assert_eq!(
            post(&url, "{}", None),
            Err(Failure::Status(302)),
            "no redirect follow"
        );
        h.join().unwrap();
    }

    #[test]
    fn a_non_2xx_answer_carries_the_servers_short_message() {
        let (url, h) = mock_body(
            "422 Unprocessable Entity",
            Duration::ZERO,
            "No matching device",
        );
        assert_eq!(
            post(&url, "{}", None),
            Err(Failure::Said(422, "No matching device".into()))
        );
        h.join().unwrap();
        let huge: &'static str = "y".repeat(64 * 1024).leak();
        let (url, h) = mock_body("500 Internal Server Error", Duration::ZERO, huge);
        assert_eq!(post(&url, "{}", None), Err(Failure::Status(500)));
        h.join().unwrap();
    }

    /// A body that yields `step` bytes per read, after `pause`, `total`
    /// in all (then fails if `fail`), counting what was read.
    struct Body {
        step: usize,
        pause: Duration,
        total: usize,
        fail: bool,
        read: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl std::io::Read for Body {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            use std::sync::atomic::Ordering;
            std::thread::sleep(self.pause);
            let done = self.read.load(Ordering::SeqCst);
            let n = self.step.min(out.len()).min(self.total - done);
            if n == 0 && self.fail {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            out[..n].fill(b'y');
            self.read.fetch_add(n, Ordering::SeqCst);
            Ok(n)
        }
    }

    fn body_of(
        step: usize,
        pause: Duration,
        total: usize,
        fail: bool,
    ) -> (Body, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let read = std::sync::Arc::default();
        let b = Body {
            step,
            pause,
            total,
            fail,
            read: std::sync::Arc::clone(&read),
        };
        (b, read)
    }

    #[test]
    fn a_huge_body_is_refused_after_reading_one_byte_past_the_cap() {
        use std::sync::atomic::Ordering;
        let far = std::time::Instant::now() + TIMEOUT;
        let (b, read) = body_of(4096, Duration::ZERO, 64 * 1024, false);
        assert_eq!(read_capped(b, far), None);
        assert_eq!(read.load(Ordering::SeqCst), MESSAGE_BODY_MAX + 1);
        let (b, _) = body_of(4096, Duration::ZERO, MESSAGE_BODY_MAX, false);
        assert_eq!(read_capped(b, far).map(|v| v.len()), Some(MESSAGE_BODY_MAX));
    }

    #[test]
    fn a_trickling_body_is_given_up_at_the_deadline() {
        let t = std::time::Instant::now();
        let (b, _) = body_of(1, Duration::from_millis(200), 100, false);
        assert_eq!(read_capped(b, t + Duration::from_millis(500)), None);
        assert!(
            t.elapsed() < Duration::from_millis(800),
            "{:?}",
            t.elapsed()
        );
    }

    #[test]
    fn a_body_cut_short_is_not_used() {
        let far = std::time::Instant::now() + TIMEOUT;
        let (b, _) = body_of(8, Duration::ZERO, 16, true);
        assert_eq!(read_capped(b, far), None);
    }

    #[test]
    fn a_silent_server_times_out_after_ten_seconds_without_retrying() {
        let (url, h) = mock("200 OK", TIMEOUT + Duration::from_secs(2));
        let t = std::time::Instant::now();
        let r = post(&url, "{}", None);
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

    #[test]
    fn nothing_listening_is_a_connect_failure_without_the_query() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let r = post(
            &format!("http://127.0.0.1:{port}/h?token=s3cret"),
            "{}",
            None,
        );
        let Err(Failure::Other(why)) = r else {
            panic!("{r:?}")
        };
        assert!(!why.contains("s3cret"), "{why}");
    }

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
        let r = post_with(&url, &b, None, &|c| c.resolve("hooks.example.com", addr));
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
