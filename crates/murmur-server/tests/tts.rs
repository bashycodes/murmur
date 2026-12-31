//! Read aloud (D137): `POST /v1/audio/speech` with a fake voice; the
//! real-model test runs Supertonic 3 when `MURMUR_TTS_MODEL` names its
//! folder (and the build has `tts`), else passes with a note.

mod common;

use std::net::SocketAddr;

use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// POST `body` to the speech route; (status, content type, body).
async fn post(addr: SocketAddr, token: Option<&str>, body: &str) -> (u16, String, Vec<u8>) {
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth = token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
    s.write_all(
        format!(
            "POST /v1/audio/speech HTTP/1.1\r\nHost: x\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).await.unwrap();
    let end = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&out[..end]).to_string();
    let ty = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-type:")
                .map(|v| v.trim().to_string())
        })
        .unwrap_or_default();
    (head[9..12].parse().unwrap(), ty, out[end + 4..].to_vec())
}

fn with_voice() -> murmur_server::Config {
    let mut c = mock_cfg("x");
    c.tts.mock = true;
    c
}

#[tokio::test(flavor = "multi_thread")]
async fn speech_needs_the_key() {
    let s = start(with_voice()).await;
    let body = r#"{"input":"Hello there."}"#;
    assert_eq!(post(s.addr(), None, body).await.0, 401);
    assert_eq!(
        post(s.addr(), Some("wrong-token-0123456789"), body).await.0,
        401
    );
    assert_eq!(post(s.addr(), Some(TOKEN), body).await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn speech_answers_a_wav() {
    let s = start(with_voice()).await;
    let (st, ty, b) = post(
        s.addr(),
        Some(TOKEN),
        r#"{"model":"tts-1","input":"Hello there.","voice":"m1","response_format":"wav","speed":1.2}"#,
    )
    .await;
    assert_eq!((st, ty.as_str()), (200, "audio/wav"));
    assert_eq!((&b[..4], &b[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
    assert_eq!(u16::from_le_bytes([b[22], b[23]]), 1, "mono");
    assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), 16_000);
    assert_eq!(u16::from_le_bytes([b[34], b[35]]), 16, "16-bit");
    let data = u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize;
    assert_eq!((data, b.len()), ("Hello there.".len() * 160 * 2, 44 + data));
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_requests_are_400_with_a_code() {
    let s = start(with_voice()).await;
    for (body, code) in [
        ("not json", "bad_json"),
        (r#"{"voice":"F1"}"#, "bad_json"),
        (r#"{"input":"  "}"#, "empty_input"),
        (r#"{"input":"Hi.","voice":"nobody"}"#, "unknown_voice"),
        (
            r#"{"input":"Hi.","response_format":"mp3"}"#,
            "unsupported_format",
        ),
        (
            r#"{"input":"Hi.","language":"he-IL"}"#,
            "unsupported_language",
        ),
    ] {
        let (st, ty, b) = post(s.addr(), Some(TOKEN), body).await;
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!((st, ty.as_str()), (400, "application/json"), "{body}");
        assert_eq!(v["error"]["code"], code, "{body}");
    }
    let long = format!(
        r#"{{"input":"{}"}}"#,
        "a".repeat(murmur_server::tts::MAX_INPUT_CHARS + 1)
    );
    assert_eq!(post(s.addr(), Some(TOKEN), &long).await.0, 400);
    // The error repeats only the start of what was sent.
    let bad = format!(r#"{{"input":"Hi.","speed":"{}"}}"#, "ש".repeat(9000));
    let (st, _, b) = post(s.addr(), Some(TOKEN), &bad).await;
    assert_eq!(st, 400);
    assert!(b.len() < 400, "{} bytes", b.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn hello_advertises_tts_and_its_voices_only_with_a_model() {
    let s = start(with_voice()).await;
    let h = hello(&mut connect(s.addr(), Some(TOKEN)).await.unwrap()).await;
    assert!(h.features.iter().any(|f| f == murmur_protocol::FEATURE_TTS));
    assert_eq!(h.models.voices, ["F1", "M1"]);
    assert_eq!(h.models.voice_languages, ["en"]);

    let s = start(mock_cfg("x")).await;
    let h = hello(&mut connect(s.addr(), Some(TOKEN)).await.unwrap()).await;
    assert!(!h.features.iter().any(|f| f == murmur_protocol::FEATURE_TTS));
    assert!(h.models.voices.is_empty());
    let (st, _, b) = post(s.addr(), Some(TOKEN), r#"{"input":"Hi."}"#).await;
    assert_eq!(st, 404, "{}", String::from_utf8_lossy(&b));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_reading_at_once_is_told_to_retry() {
    let s = start(with_voice()).await;
    let body = r#"{"input":"[slow] Hello there."}"#;
    let (a, b, c) = tokio::join!(
        post(s.addr(), Some(TOKEN), body),
        post(s.addr(), Some(TOKEN), body),
        post(s.addr(), Some(TOKEN), body),
    );
    let mut st = [a.0, b.0, c.0];
    st.sort();
    assert_eq!(st, [200, 200, 503]);
    let busy = [a, b, c].into_iter().find(|r| r.0 == 503).unwrap();
    assert!(String::from_utf8_lossy(&busy.2).contains(r#""busy""#));
    // The slots come back once the readings finish.
    assert_eq!(post(s.addr(), Some(TOKEN), body).await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_voice_model_that_fails_to_load_leaves_dictation_running() {
    let mut c = mock_cfg("x");
    c.tts.path = Some("/nonexistent/voice-model".into());
    let s = start(c).await;
    let h = hello(&mut connect(s.addr(), Some(TOKEN)).await.unwrap()).await;
    assert!(!h.features.iter().any(|f| f == murmur_protocol::FEATURE_TTS));
    assert!(h.models.voices.is_empty());
    assert_eq!(
        post(s.addr(), Some(TOKEN), r#"{"input":"Hi."}"#).await.0,
        404
    );
}

/// Supertonic 3 for real: two sentences give a 44.1 kHz WAV of plausible
/// length. `MURMUR_TTS_OUT` also writes it there (never into the repo).
#[cfg(feature = "tts")]
#[tokio::test(flavor = "multi_thread")]
async fn supertonic_reads_two_sentences() {
    let Some(dir) = std::env::var_os("MURMUR_TTS_MODEL") else {
        eprintln!("skipped: set MURMUR_TTS_MODEL to the Supertonic 3 folder");
        return;
    };
    let mut c = mock_cfg("x");
    c.tts.path = Some(dir.into());
    let s = start(c).await;
    let t0 = std::time::Instant::now();
    let (st, _, b) = post(
        s.addr(),
        Some(TOKEN),
        r#"{"input":"The parcel arrives on Monday morning. Please leave it by the side door.","voice":"F1"}"#,
    )
    .await;
    assert_eq!(st, 200, "{}", String::from_utf8_lossy(&b));
    assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), 44_100);
    let secs = (b.len() - 44) as f32 / 2.0 / 44_100.0;
    eprintln!(
        "two sentences: {secs:.2} s of audio in {:.2} s",
        t0.elapsed().as_secs_f32()
    );
    assert!((2.0..15.0).contains(&secs), "{secs} s");
    if let Some(out) = std::env::var_os("MURMUR_TTS_OUT") {
        std::fs::write(out, &b).unwrap();
    }
}
