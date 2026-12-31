//! Worker leasing and the queue (§3.3).

mod common;

use std::time::Duration;

use common::*;
use murmur_core::config::SessionConfig;
use murmur_protocol::{code, ClientMsg, ServerMsg};

fn cfg(max_queue: usize, queue_timeout_ms: u64) -> murmur_server::Config {
    murmur_server::Config {
        max_queue,
        queue_timeout_ms,
        ..mock_cfg("queued words")
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn second_session_queues_third_is_busy_and_queued_audio_is_replayed() {
    let s = start(cfg(1, 10_000)).await;
    let mut a = session(s.addr()).await;
    let mut b = session(s.addr()).await;
    let mut c = session(s.addr()).await;
    send(
        &mut a,
        &ClientMsg::Start {
            sid: 1,
            config: SessionConfig::default(),
        },
    )
    .await;
    assert_eq!(
        recv(&mut a).await,
        Some(ServerMsg::Started {
            sid: 1,
            queued: false
        })
    );
    send(
        &mut b,
        &ClientMsg::Start {
            sid: 1,
            config: SessionConfig::default(),
        },
    )
    .await;
    assert_eq!(
        recv(&mut b).await,
        Some(ServerMsg::Started {
            sid: 1,
            queued: true
        })
    );
    send(
        &mut c,
        &ClientMsg::Start {
            sid: 1,
            config: SessionConfig::default(),
        },
    )
    .await;
    let Some(ServerMsg::Error(e)) = recv(&mut c).await else {
        panic!()
    };
    assert_eq!(e.code, code::BUSY);
    assert!(!e.fatal);

    // B speaks and commits while still queued.
    send_audio(&mut b, &speech(700)).await;
    send(&mut b, &ClientMsg::Commit { sid: 1 }).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    // A finishes; its worker goes to B.
    send_audio(&mut a, &speech(300)).await;
    send(&mut a, &ClientMsg::Commit { sid: 1 }).await;
    assert!(matches!(
        recv_final(&mut a).await,
        Some(ServerMsg::Result { .. })
    ));
    let Some(ServerMsg::Result {
        result,
        server_timings,
        ..
    }) = recv_final(&mut b).await
    else {
        panic!()
    };
    assert_eq!(result.timings.audio_ms, 700, "all queued audio replayed");
    assert_eq!(result.asr_text, "queued words");
    assert!(server_timings.queue_ms >= 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn queue_timeout_is_busy() {
    let s = start(cfg(2, 300)).await;
    let mut a = session(s.addr()).await;
    let mut b = session(s.addr()).await;
    send(
        &mut a,
        &ClientMsg::Start {
            sid: 1,
            config: SessionConfig::default(),
        },
    )
    .await;
    recv(&mut a).await;
    send(
        &mut b,
        &ClientMsg::Start {
            sid: 9,
            config: SessionConfig::default(),
        },
    )
    .await;
    assert_eq!(
        recv(&mut b).await,
        Some(ServerMsg::Started {
            sid: 9,
            queued: true
        })
    );
    let Some(ServerMsg::Error(e)) = recv(&mut b).await else {
        panic!()
    };
    assert_eq!((e.code.as_str(), e.sid), (code::BUSY, Some(9)));
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_returns_the_worker() {
    let s = start(cfg(0, 1000)).await;
    {
        let mut a = session(s.addr()).await;
        send(
            &mut a,
            &ClientMsg::Start {
                sid: 1,
                config: SessionConfig::default(),
            },
        )
        .await;
        recv(&mut a).await;
        send_audio(&mut a, &speech(300)).await;
    }
    // A dropped without commit/cancel.
    let mut b = session(s.addr()).await;
    let mut ok = false;
    for _ in 0..50 {
        send(
            &mut b,
            &ClientMsg::Start {
                sid: 2,
                config: SessionConfig::default(),
            },
        )
        .await;
        match recv(&mut b).await {
            Some(ServerMsg::Started { queued: false, .. }) => {
                ok = true;
                break;
            }
            _ => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
    assert!(ok, "worker freed after disconnect");
}

#[tokio::test(flavor = "multi_thread")]
async fn set_busy_hook_queues_new_sessions() {
    let s = start(cfg(2, 10_000)).await;
    s.set_busy(true);
    let mut a = session(s.addr()).await;
    send(
        &mut a,
        &ClientMsg::Start {
            sid: 1,
            config: SessionConfig::default(),
        },
    )
    .await;
    assert_eq!(
        recv(&mut a).await,
        Some(ServerMsg::Started {
            sid: 1,
            queued: true
        })
    );
    send(&mut a, &ClientMsg::Ping { n: 1 }).await;
    assert_eq!(recv(&mut a).await, Some(ServerMsg::Pong { n: 1, busy: 1 }));
}

/// `msgs` in one write, so the server handles all of them before it runs
/// any task they started. With `current_thread` that holds every time.
async fn send_at_once(ws: &mut Ws, msgs: &[ClientMsg]) {
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    for m in msgs {
        ws.feed(Message::Text(m.to_json().into())).await.unwrap();
    }
    ws.flush().await.unwrap();
}

fn start_msg(sid: u64) -> ClientMsg {
    ClientMsg::Start {
        sid,
        config: SessionConfig::default(),
    }
}

fn started(sid: u64, queued: bool) -> Option<ServerMsg> {
    Some(ServerMsg::Started { sid, queued })
}

#[tokio::test]
async fn a_session_cancelled_at_once_gives_its_queue_slot_back() {
    let s = start(cfg(2, 10_000)).await;
    let mut a = session(s.addr()).await;
    send(&mut a, &start_msg(1)).await;
    assert_eq!(recv(&mut a).await, started(1, false));

    let mut b = session(s.addr()).await;
    let cancel = |sid| ClientMsg::Cancel { sid };
    let msgs = [
        start_msg(1),
        cancel(1),
        start_msg(2),
        cancel(2),
        start_msg(3),
    ];
    send_at_once(&mut b, &msgs).await;
    for sid in [1, 2] {
        assert_eq!(recv(&mut b).await, started(sid, true));
        assert_eq!(recv(&mut b).await, Some(ServerMsg::Cancelled { sid }));
    }
    assert_eq!(recv(&mut b).await, started(3, true));
}

#[tokio::test]
async fn a_start_that_replaces_a_queued_one_takes_over_its_slot() {
    let s = start(cfg(1, 10_000)).await;
    let mut a = session(s.addr()).await;
    send(&mut a, &start_msg(1)).await;
    assert_eq!(recv(&mut a).await, started(1, false));

    let mut b = session(s.addr()).await;
    send(&mut b, &start_msg(1)).await;
    assert_eq!(recv(&mut b).await, started(1, true));
    send(&mut b, &start_msg(2)).await;
    assert_eq!(recv(&mut b).await, started(2, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn max_queue_still_holds_after_slots_were_given_back() {
    let s = start(cfg(1, 10_000)).await;
    let mut a = session(s.addr()).await;
    let mut b = session(s.addr()).await;
    let mut c = session(s.addr()).await;
    send(&mut a, &start_msg(1)).await;
    assert_eq!(recv(&mut a).await, started(1, false));
    // B queues, gets A's worker, and so no longer counts as waiting.
    send(&mut b, &start_msg(1)).await;
    assert_eq!(recv(&mut b).await, started(1, true));
    send(&mut a, &ClientMsg::Cancel { sid: 1 }).await;
    assert_eq!(recv(&mut a).await, Some(ServerMsg::Cancelled { sid: 1 }));
    send_audio(&mut b, &speech(300)).await;
    send(&mut b, &ClientMsg::Commit { sid: 1 }).await;
    assert!(matches!(
        recv_final(&mut b).await,
        Some(ServerMsg::Result { .. })
    ));
    // One runs, one waits, the next is refused.
    send(&mut a, &start_msg(2)).await;
    assert_eq!(recv(&mut a).await, started(2, false));
    send(&mut b, &start_msg(2)).await;
    assert_eq!(recv(&mut b).await, started(2, true));
    send(&mut c, &start_msg(2)).await;
    let Some(ServerMsg::Error(e)) = recv(&mut c).await else {
        panic!()
    };
    assert_eq!(e.code, code::BUSY);
}
