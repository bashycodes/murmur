//! D178: once a shell sends any explicit choice (`functions`), the choices
//! are the only truth. A function missing from them, or `off`, has no
//! engine: it fails naming that and never falls back to the old ranked
//! lists or `command_route`. AI cleanup that is off just doesn't clean.
//! Fake cleaners stand in for OpenRouter and this device; values made up.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use murmur_core::asr::MockAsr;
use murmur_core::cleanup::{CleanError, CleanPrompt, Cleaner};
use murmur_core::MurmurCore;
use murmur_router::*;

const T: Duration = Duration::from_secs(5);

struct Fake(AtomicUsize);

impl Cleaner for Fake {
    fn clean(&self, _p: &CleanPrompt, _d: Instant) -> Result<String, CleanError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok("From the cloud.".into())
    }
}

/// OpenRouter set up for every text function (consent, key, cloud first
/// in the cleanup order, `command_route` = OpenRouter): the old lists all
/// point at it, so any fallback would call it.
fn cfg(functions: &[(Function, Engine)]) -> RouterConfig {
    let c = raw(functions);
    c.validate().unwrap();
    c
}

/// [`cfg`] before its check.
fn raw(functions: &[(Function, Engine)]) -> RouterConfig {
    let mut c = RouterConfig {
        allow_cloud_cleanup: true,
        cleanup_order: vec![CleanupRoute::Cloud, CleanupRoute::Local],
        command_route: CommandRoute::OpenRouter,
        functions: Functions(functions.iter().copied().collect()),
        ..Default::default()
    };
    c.cloud.openrouter.cleanup.consent_host = "openrouter.ai".into();
    c.cloud.openrouter.cleanup.consent_at_ms = 1_792_540_900_000;
    c
}

fn rig(c: RouterConfig) -> (Router, Arc<Fake>) {
    let core = MurmurCore::from_engines(Arc::new(MockAsr::new("hello")), None);
    let or = Arc::new(Fake(AtomicUsize::new(0)));
    let o2 = or.clone();
    let router = Router::new(c, Some(Arc::new(core) as Arc<dyn Backend>), None)
        .with_cleanup_factory(Box::new(move |_o, _k| o2.clone() as Arc<dyn Cleaner>));
    router.set_cloud_key("openrouter", Some(SecretString::new("sk-or-test-d178")));
    (router, or)
}

fn translate(r: &Router) -> Result<String, String> {
    let req = murmur_core::translate::Request {
        text: "תזכיר לי לקנות חלב".into(),
        source: Some("he".into()),
        target: Some("en".into()),
        ..Default::default()
    };
    r.translate(&req, T)
        .map(|t| t.text)
        .map_err(|e| e.to_string())
}

#[test]
fn an_unchosen_translate_fails_named_after_a_cleanup_pick() {
    let (r, or) = rig(cfg(&[(Function::Cleanup, Engine::Device)]));
    assert_eq!(
        translate(&r),
        Err("Translate has no engine chosen. Pick one in Settings › Functions.".into())
    );
    assert_eq!(or.0.load(Ordering::SeqCst), 0, "never OpenRouter");
}

#[test]
fn off_is_stored_and_fails_named() {
    let c = cfg(&[
        (Function::Translate, Engine::Off),
        (Function::Commands, Engine::Off),
        (Function::Cleanup, Engine::Off),
    ]);
    let back: RouterConfig = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
    assert_eq!(back.functions.get(Function::Translate), Some(Engine::Off));
    let (r, or) = rig(c);
    assert!(translate(&r)
        .unwrap_err()
        .starts_with("Translate has no engine chosen."));
    assert_eq!(
        r.command_unavailable(true, "this phone").as_deref(),
        Some("Commands and plugins has no engine chosen. Pick one in Settings › Functions.")
    );
    assert!(r.command_cleaner(None).is_none());
    assert_eq!(or.0.load(Ordering::SeqCst), 0);
}

#[test]
fn nothing_falls_back_to_the_old_lists_once_a_function_is_chosen() {
    let c = cfg(&[(Function::Speech, Engine::Server)]);
    for f in [
        Function::Cleanup,
        Function::Translate,
        Function::Commands,
        Function::Summaries,
    ] {
        assert_eq!(c.engine(f, true), None, "{f:?}");
        assert!(c.function_order(f).is_empty(), "{f:?}");
    }
    assert!(
        c.effective_cleanup_order().is_empty(),
        "AI cleanup off: no cleanup"
    );
    assert!(c.commands_off());
    assert_eq!(c.engine(Function::Calls, true), Some(Engine::Device));
    // AI cleanup off is not an error: a dictation just isn't cleaned.
    assert!(!c.cloud_cleanup_wanted());
}

#[test]
fn without_any_choice_the_old_lists_still_decide() {
    // A shell with no Functions page yet (Windows today): unchanged.
    let c = cfg(&[]);
    assert_eq!(
        c.engine(Function::Translate, true),
        Some(Engine::OpenRouter)
    );
    assert_eq!(
        c.function_order(Function::Translate),
        vec![CleanupRoute::Cloud, CleanupRoute::Local]
    );
    assert!(!c.commands_off());
}

#[test]
fn speech_without_a_choice_fails_named() {
    let (r, _) = rig(cfg(&[(Function::Cleanup, Engine::Off)]));
    let err = r
        .start_session(SessionConfig::default())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("Speech to text has no engine chosen."),
        "{err}"
    );
}

#[test]
fn the_own_ai_server_chosen_but_not_set_up_fails_named() {
    let mut c = raw(&[(Function::Translate, Engine::OwnAi)]);
    c.cloud.provider = CloudProvider::LiteLlm;
    c.cloud.custom_cleanup = CustomCleanupConfig {
        base_url: "http://ai.example:4000".into(),
        ..Default::default()
    };
    c.validate().unwrap();
    let (r, or) = rig(c);
    assert_eq!(
        translate(&r),
        Err("Translate is set to your own AI server, which isn't set up.".into())
    );
    assert_eq!(or.0.load(Ordering::SeqCst), 0, "never OpenRouter");
}

/// D178: OpenRouter chosen without that function's own OK is sent as off,
/// and its failure says what to do; nothing reaches OpenRouter.
#[test]
fn openrouter_without_its_own_ok_says_so() {
    let mut c = cfg(&[
        (Function::Speech, Engine::Device),
        (Function::Translate, Engine::Off),
        (Function::Commands, Engine::Off),
        (Function::Summaries, Engine::Off),
    ]);
    c.functions_unconsented = [Function::Translate, Function::Commands, Function::Summaries].into();
    let back: RouterConfig = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
    assert_eq!(back.functions_unconsented, c.functions_unconsented);
    let (r, or) = rig(c);
    let want = "Translate needs your OK to send to OpenRouter — pick OpenRouter again in Settings › Functions.";
    assert_eq!(translate(&r), Err(want.into()));
    assert_eq!(
        r.command_unavailable(true, "this phone").as_deref(),
        Some("Commands and plugins needs your OK to send to OpenRouter — pick OpenRouter again in Settings › Functions.")
    );
    let cl = r.function_cleaner(Function::Summaries, None).unwrap();
    let p = murmur_core::cleanup::CleanRequest {
        text: "hi".into(),
        ..Default::default()
    }
    .prompt_for(Default::default());
    match cl.clean(&p, Instant::now() + T) {
        Err(CleanError::Unavailable(m)) => assert!(m.starts_with("Summaries needs your OK"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(or.0.load(Ordering::SeqCst), 0, "never OpenRouter");
}
