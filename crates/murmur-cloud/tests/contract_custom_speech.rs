//! Read aloud on the user's own server: `POST {base}/audio/speech` in
//! OpenAI's shape, the audio bytes back, and quick failures (a server that
//! is down must leave time for the system voice within a second).

use std::time::{Duration, Instant};

use murmur_cloud::custom;
use murmur_cloud::testing::{MockServer, Reply};
use murmur_cloud::CloudError;
use murmur_router::SecretString;

const KEY: &str = "sk-own-LEAKCHECK-speech-0001";
const TEXT: &str = "The synthetic meeting moved to Friday.";
const MP3: &[u8] = b"ID3\x04synthetic-mp3-frames";

fn audio() -> Reply {
    Reply {
        status: 200,
        headers: vec![("Content-Type".into(), "audio/mpeg".into())],
        body: MP3.to_vec(),
        delay: Duration::ZERO,
        chunks: Vec::new(),
    }
}

#[test]
fn speech_posts_the_openai_shape_and_returns_the_audio() {
    let srv = MockServer::fixed(audio());
    let key = SecretString::new(KEY);
    let got = custom::speech(&srv.url("/v1"), Some(&key), "kokoro", "af_sky", TEXT, 1.5).unwrap();
    assert_eq!(got, MP3);
    let r = &srv.requests()[0];
    assert_eq!((r.method.as_str(), r.path()), ("POST", "/v1/audio/speech"));
    assert_eq!(r.header("authorization"), Some(&*format!("Bearer {KEY}")));
    assert_eq!(
        r.json(),
        serde_json::json!({
            "model": "kokoro",
            "input": TEXT,
            "voice": "af_sky",
            "response_format": "mp3",
            "speed": 1.5,
        })
    );
}

#[test]
fn no_voice_leaves_the_field_out_and_no_key_sends_no_header() {
    let srv = MockServer::fixed(audio());
    custom::speech(&srv.url("/v1"), None, "tts-1", " ", TEXT, 1.0).unwrap();
    let r = &srv.requests()[0];
    assert!(r.json().get("voice").is_none());
    assert_eq!(r.header("authorization"), None);
}

#[test]
fn errors_come_back_fast() {
    let srv = MockServer::sequence(vec![
        Reply::json(500, serde_json::json!({"error": {"message": "boom"}})),
        Reply::json(200, serde_json::json!({"error": "not audio"})),
    ]);
    let t0 = Instant::now();
    assert_eq!(
        custom::speech(&srv.url("/v1"), None, "tts-1", "", TEXT, 1.0),
        Err(CloudError::Server(500))
    );
    assert_eq!(
        custom::speech(&srv.url("/v1"), None, "tts-1", "", TEXT, 1.0),
        Err(CloudError::Malformed),
        "a JSON answer is not audio"
    );
    // Nothing listening.
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let r = custom::speech(&format!("http://{closed}/v1"), None, "tts-1", "", TEXT, 1.0);
    assert!(matches!(r, Err(CloudError::Connect(_))), "{r:?}");
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
    assert!(custom::SPEECH_CONNECT < Duration::from_secs(1));
}

/// A server that accepts the call and then hangs is given up on after
/// `SPEECH_TIMEOUT`, not left to block read aloud.
#[test]
fn a_hanging_server_times_out() {
    let srv = MockServer::fixed(audio().delayed(Duration::from_secs(20)));
    let t0 = Instant::now();
    let r = custom::speech(&srv.url("/v1"), None, "tts-1", "", TEXT, 1.0);
    let took = t0.elapsed();
    assert!(r.is_err(), "{r:?}");
    assert!(
        took >= custom::SPEECH_TIMEOUT - Duration::from_millis(200),
        "{took:?}"
    );
    assert!(
        took < custom::SPEECH_TIMEOUT + Duration::from_secs(2),
        "{took:?}"
    );
    assert!(custom::SPEECH_TIMEOUT <= Duration::from_secs(8));
}
