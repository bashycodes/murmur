//! A call the app stops itself (a dictation needs the engine, Esc, a deleted
//! meeting) is no failure of the provider: the router's circuit stays closed
//! and the next call goes out. A refusal that still arrives is one. Over the real router gates and cleaners, on a
//! mock OpenRouter and the user's own AI server.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{mock, KEY};
use murmur_cloud::testing::{Recorded, Reply};
use murmur_core::asr::{AbortFlag, MockAsr};
use murmur_core::cleanup::{CleanPrompt, Cleaner};
use murmur_core::command::build_prompt;
use murmur_core::MurmurCore;
use murmur_router::{
    Backend, CleanupRoute, CloudProvider, CommandRoute, Router, RouterConfig, SecretString,
};

const EVENT: &str = "data: {\"id\":\"gen-x\",\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n";
/// The time a call gets here; the slow answers take longer.
const TIME: Duration = Duration::from_millis(400);
const SLOW: Duration = Duration::from_millis(900);

/// Where a call is when it is stopped.
#[derive(Debug, Clone, Copy, PartialEq)]
enum At {
    BeforeTheRequest,
    Headers,
    Stream,
    /// A server that ignores `stream: true`, in the middle of its answer.
    PlainJson,
}
use At::*;

fn slow(at: At) -> Reply {
    let r = match at {
        BeforeTheRequest => return quick(),
        Headers => Reply::sse(&[EVENT], Duration::ZERO).delayed(SLOW),
        Stream => Reply::sse(&[EVENT; 60], Duration::from_millis(20)),
        PlainJson => Reply {
            body: Vec::new(),
            chunks: vec![(SLOW, b"{}".to_vec())],
            ..Reply::json(200, serde_json::json!({}))
        },
    };
    r.header("X-Generation-Id", "gen-x")
}

fn quick() -> Reply {
    Reply::sse(&[EVENT, "data: [DONE]\n\n"], Duration::ZERO)
}

/// (provider, Command Mode's own engine instead of dictation cleanup)
const ENGINES: [(CloudProvider, bool); 4] = [
    (CloudProvider::OpenRouter, false),
    (CloudProvider::OpenRouter, true),
    (CloudProvider::LiteLlm, false),
    (CloudProvider::LiteLlm, true),
];

/// The router on a provider whose first answer is `first`, later ones quick.
fn engine(provider: CloudProvider, commands: bool, first: Reply) -> (Rig, Arc<dyn Cleaner>) {
    let srv = mock(move |_: &Recorded, i| if i == 0 { first.clone() } else { quick() });
    let mut c = RouterConfig {
        allow_server: false,
        allow_cloud_cleanup: true,
        cleanup_order: vec![CleanupRoute::Cloud],
        ..Default::default()
    };
    c.cloud.provider = provider;
    c.cloud.openrouter.cleanup.consent_host = "openrouter.ai".into();
    c.cloud.openrouter.cleanup.consent_at_ms = 1;
    c.cloud.custom_cleanup.base_url = srv.url("");
    c.cloud.custom_cleanup.model = "example-chat-model".into();
    c.cloud.custom_cleanup.consent_host = "127.0.0.1".into();
    c.cloud.custom_cleanup.consent_at_ms = 1;
    if commands {
        c.command_route = match provider {
            CloudProvider::OpenRouter => CommandRoute::OpenRouter,
            CloudProvider::LiteLlm => CommandRoute::OwnServer,
        };
    }
    c.validate().unwrap();
    let core = MurmurCore::from_engines(Arc::new(MockAsr::new("x")), None);
    let router = Router::new(c, Some(Arc::new(core) as Arc<dyn Backend>), None);
    let router = murmur_cloud::attach(router, None);
    router.set_cloud_key("openrouter", Some(SecretString::new(KEY)));
    let cleaner = match commands {
        true => router.command_cleaner(None),
        false => router.cleanup_cleaner(None),
    };
    (Rig { router, srv }, cleaner.unwrap())
}

struct Rig {
    router: Router,
    srv: common::Mock,
}

fn prompt() -> CleanPrompt {
    build_prompt("make it formal", None)
}

fn ask(c: &Arc<dyn Cleaner>) -> Result<String, String> {
    c.clean(&prompt(), Instant::now() + Duration::from_secs(5))
        .map_err(|e| e.to_string())
}

#[test]
fn a_stopped_call_leaves_the_circuit_closed() {
    for (provider, commands) in ENGINES {
        for at in [BeforeTheRequest, Headers, Stream, PlainJson] {
            let what = format!("{provider:?}, commands {commands}, {at:?}");
            let (k, c) = engine(provider, commands, slow(at));
            let flag = Arc::new(AtomicBool::new(at == BeforeTheRequest));
            let (c2, abort) = (c.clone(), AbortFlag(Some(flag.clone())));
            let call = std::thread::spawn(move || {
                c2.clean_metered(&prompt(), Instant::now() + TIME, &abort)
            });
            std::thread::sleep(Duration::from_millis(150));
            flag.store(true, Ordering::SeqCst);
            let (r, usage) = call.join().unwrap();
            assert!(r.is_err(), "{what}: {r:?}");
            let sent = usize::from(at != BeforeTheRequest);
            assert_eq!(k.srv.count(), sent, "{what}");
            // OpenRouter bills what it started: the stopped call still counts.
            if provider == CloudProvider::OpenRouter && matches!(at, Stream | PlainJson) {
                assert!(usage.cost_usd.unwrap().0 > 0.0, "{what}: {usage:?}");
                assert!(k.router.cloud_usage().budget_cost() > 0.0, "{what}");
            }
            if at == BeforeTheRequest {
                assert_eq!(usage.cost_usd, None, "{what}: nothing was sent");
            }
            assert_eq!(ask(&c).as_deref(), Ok("x"), "{what}: the next call");
        }
    }
}

/// The provider's own answer counts, also when it comes after the stop.
#[test]
fn a_refusal_after_a_stop_still_opens_it() {
    for (provider, commands) in ENGINES {
        for status in [401, 402, 429] {
            let what = format!("{provider:?}, commands {commands}, {status}");
            let refused = Reply::json(status, serde_json::json!({"error": {"message": "no"}}));
            let (k, c) = engine(provider, commands, refused.delayed(TIME / 2));
            let flag = Arc::new(AtomicBool::new(false));
            let (c2, abort) = (c.clone(), AbortFlag(Some(flag.clone())));
            let call = std::thread::spawn(move || {
                c2.clean_metered(&prompt(), Instant::now() + 5 * TIME, &abort)
                    .0
            });
            std::thread::sleep(TIME / 4);
            flag.store(true, Ordering::SeqCst);
            let e = call.join().unwrap().unwrap_err();
            assert_ne!(e.code(), "timeout", "{what}");
            assert!(ask(&c).is_err(), "{what}");
            assert_eq!(k.srv.count(), 1, "{what}: nothing more was sent");
        }
    }
}

/// The caller raises the same flag when the time is up.
#[test]
fn a_real_timeout_still_opens_it() {
    for (provider, commands) in ENGINES {
        for at in [Headers, Stream, PlainJson] {
            let what = format!("{provider:?}, commands {commands}, {at:?}");
            let (k, c) = engine(provider, commands, slow(at));
            let e = murmur_core::command::run(Some(c.clone()), "make it formal", None, TIME);
            assert!(e.is_err(), "{what}: {e:?}");
            // The call may end a moment after its caller gave up.
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(ask(&c), Err("circuit_open".into()), "{what}");
            assert_eq!(k.srv.count(), 1, "{what}: nothing more was sent");
        }
    }
}
