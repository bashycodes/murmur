//! The webhook sink's POST (D105, D116), shared by Windows and Android:
//! one attempt, at most [`TIMEOUT`], no redirects, no retry. Consent: the
//! user typed the URL and set the action up, and the app says what is
//! sent there (D105, like D52); this route bypasses the router's cloud
//! gate. The check, redaction, body and failure text are
//! `murmur_router::webhook`, re-exported here.

pub use murmur_router::webhook::*;

/// POST `body` (JSON) to `url`: `Ok(status)` on a 2xx answer.
pub fn post(url: &str, body: &str) -> Result<u16, Failure> {
    post_with(url, body, &|b| b)
}

/// [`post`] with a last say over the client (tests: point a public name
/// at a local listener).
fn post_with(
    url: &str,
    body: &str,
    configure: &dyn Fn(reqwest::blocking::ClientBuilder) -> reqwest::blocking::ClientBuilder,
) -> Result<u16, Failure> {
    check_url(url).map_err(Failure::Other)?;
    let builder = murmur_tls::reqwest_builder()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .connect_timeout(TIMEOUT)
        .timeout(TIMEOUT);
    let client = configure(builder)
        .build()
        .map_err(|e| Failure::Other(e.without_url().to_string()))?;
    let r = client
        .post(url.trim())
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
    // One byte past the cap, so an oversized body is seen without reading it all.
    let mut buf = Vec::new();
    let _ = std::io::Read::read_to_end(
        &mut std::io::Read::take(r, MESSAGE_BODY_MAX as u64 + 1),
        &mut buf,
    );
    Err(match server_message(ct.as_deref(), &buf) {
        Some(text) => Failure::Said(code, text),
        None => Failure::Status(code),
    })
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

    #[test]
    fn a_non_2xx_answer_carries_the_servers_short_message() {
        let (url, h) = mock_body(
            "422 Unprocessable Entity",
            Duration::ZERO,
            "No matching device",
        );
        assert_eq!(
            post(&url, "{}"),
            Err(Failure::Said(422, "No matching device".into()))
        );
        h.join().unwrap();
        let huge: &'static str = "y".repeat(64 * 1024).leak();
        let (url, h) = mock_body("500 Internal Server Error", Duration::ZERO, huge);
        assert_eq!(post(&url, "{}"), Err(Failure::Status(500)));
        h.join().unwrap();
    }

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
