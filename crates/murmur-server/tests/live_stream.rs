//! D142 on the server: a session on a streaming engine (Nemotron in the
//! `stt_nemotron` slot) is fed while the client streams audio, sends
//! previews from the stream, and its commit only finishes the stream.
//! `StreamingEchoAsr` stands in for the model.

mod common;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use murmur_core::asr::StreamingEchoAsr;
use murmur_core::config::SessionConfig;
use murmur_core::MurmurCore;
use murmur_protocol::{ClientMsg, ServerMsg};
use murmur_server::Pool;

#[tokio::test(flavor = "multi_thread")]
async fn a_streaming_engine_decodes_while_the_client_streams() {
    let asr = StreamingEchoAsr::with_rtf(0.1);
    let counts = asr.counts.clone();
    let cfg = mock_cfg("unused");
    let core = MurmurCore::from_engines(Arc::new(asr), None);
    let pool = Pool::from_cores(vec![Arc::new(core)], &cfg.model, cfg.max_queue);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let s = murmur_server::serve_with_pool(cfg, Arc::new(pool), vec![l])
        .await
        .unwrap();
    let mut ws = session(s.addr()).await;
    let config = SessionConfig {
        segment_pause_ms: Some(800),
        partial_interval_ms: Some(200),
        ..Default::default()
    };
    send(&mut ws, &ClientMsg::Start { sid: 1, config }).await;
    assert!(matches!(
        recv(&mut ws).await,
        Some(ServerMsg::Started { .. })
    ));
    // 2 s of speech in 100 ms frames at 4x real time.
    for c in speech(2000).chunks(1600) {
        send_audio(&mut ws, c).await;
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let mut partial = false;
    for _ in 0..100 {
        if counts.decoded_live.load(Ordering::SeqCst) >= 30_000 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        counts.decoded_live.load(Ordering::SeqCst) > 0,
        "nothing decoded before commit"
    );
    send(&mut ws, &ClientMsg::Commit { sid: 1 }).await;
    let result = loop {
        match recv(&mut ws).await {
            Some(ServerMsg::Partial { text, .. }) => partial |= !text.is_empty(),
            Some(ServerMsg::Result { result, .. }) => break result,
            other => panic!("expected a result, got {other:?}"),
        }
    };
    assert!(!result.asr_text.is_empty(), "{result:?}");
    assert_eq!(result.timings.segments, 0, "no D22 pieces");
    assert!(partial, "no preview from the stream");
    assert_eq!(counts.finishes.load(Ordering::SeqCst), 1);
    assert_eq!(counts.whole_decodes.load(Ordering::SeqCst), 0);
}
