//! D52: the `cloud` cleanup route with `cloud.provider = custom`
//! calls the user's own OpenAI-compatible server (fake cleaner injected as
//! the custom factory); OpenRouter stays the default and is unchanged.
//! Consent binds to the typed host, the key is optional, STT is untouched
//! and the OpenRouter budget neither gates nor counts the custom server.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use murmur_core::asr::{AbortFlag, MockAsr};
use murmur_core::cleanup::{CleanError, CleanPrompt, Cleaner};
use murmur_core::MurmurCore;
use murmur_router::*;

const OR_KEY: &str = "sk-or-LEAKCHECK-d52-0123456789";
const CUSTOM_KEY: &str = "sk-litellm-LEAKCHECK-d52";
const IN: &str = "the review is on friday right";
const OR_OUT: &str = "The review is on Friday, right?";
const CUSTOM_OUT: &str = "The review is on Friday, right.";
const LOCAL_OUT: &str = "The review is on Friday right?";

struct Local;
impl Cleaner for Local {
    fn clean(&self, _p: &CleanPrompt, _d: Instant) -> Result<String, CleanError> {
        Ok(LOCAL_OUT.into())
    }
}

/// A fake cleaner that answers `out`, reporting `cost` (None = unknown).
struct Fake {
    out: &'static str,
    cost: Option<f64>,
    /// Pre-flight estimate (the OpenRouter catalogue price); None = unpriced.
    est: Mutex<Option<f64>>,
    calls: AtomicUsize,
}

impl Fake {
    fn new(out: &'static str, cost: Option<f64>) -> Arc<Self> {
        Arc::new(Self {
            out,
            cost,
            est: Mutex::new(None),
            calls: AtomicUsize::new(0),
        })
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Cleaner for Fake {
    fn clean(&self, p: &CleanPrompt, d: Instant) -> Result<String, CleanError> {
        self.clean_metered(p, d, &AbortFlag::default()).0
    }
    fn engine(&self) -> &'static str {
        "cloud"
    }
    fn estimate_cost_usd(&self, _p: &CleanPrompt) -> Option<f64> {
        *self.est.lock().unwrap()
    }
    fn clean_metered(
        &self,
        _p: &CleanPrompt,
        _d: Instant,
        _c: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        (
            Ok(self.out.into()),
            CleanUsage {
                cost_usd: self.cost.map(Usd),
                ..Default::default()
            },
        )
    }
}

fn custom_cfg() -> RouterConfig {
    let mut c = RouterConfig {
        allow_server: false,
        allow_cloud_cleanup: true,
        cleanup_order: vec![CleanupRoute::Cloud, CleanupRoute::Local],
        ..Default::default()
    };
    c.cloud.provider = CloudProvider::LiteLlm;
    c.cloud.custom_cleanup = CustomCleanupConfig {
        base_url: "http://10.0.0.5:4000".into(),
        model: "Qwen/Qwen2.5-7B-Instruct".into(),
        consent_host: "10.0.0.5".into(),
        consent_at_ms: 1_792_540_900_000,
        ..Default::default()
    };
    c.validate().unwrap();
    c
}

/// (base_url, key) each custom build saw.
type Builds = Arc<Mutex<Vec<(String, Option<String>)>>>;

struct Rig {
    router: Router,
    or: Arc<Fake>,
    custom: Arc<Fake>,
    custom_built: Builds,
}

fn rig(c: RouterConfig, custom_cost: Option<f64>) -> Rig {
    let core = MurmurCore::from_engines(
        Arc::new(MockAsr::new(IN)),
        Some(Arc::new(Local) as Arc<dyn Cleaner>),
    );
    let or = Fake::new(OR_OUT, Some(0.0007));
    let custom = Fake::new(CUSTOM_OUT, custom_cost);
    let built = Arc::new(Mutex::new(Vec::new()));
    let (o2, c2, b2) = (or.clone(), custom.clone(), built.clone());
    let router = Router::new(c, Some(Arc::new(core) as Arc<dyn Backend>), None)
        .with_cleanup_factory(Box::new(move |_o, _k| o2.clone() as Arc<dyn Cleaner>))
        .with_custom_cleanup_factory(Box::new(move |cc, _scope, k| {
            b2.lock()
                .unwrap()
                .push((cc.base_url.clone(), k.map(|k| k.expose().to_string())));
            c2.clone() as Arc<dyn Cleaner>
        }));
    router.set_cloud_key("openrouter", Some(SecretString::new(OR_KEY)));
    Rig {
        router,
        or,
        custom,
        custom_built: built,
    }
}

fn dictate(r: &Router) -> CommitResult {
    r.start_session(SessionConfig {
        llm_skip_clean: false,
        ..Default::default()
    })
    .unwrap();
    let pcm: Vec<i16> = (0..300 * 16)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    assert!(r.push_audio(&pcm));
    r.commit()
}

#[test]
fn custom_provider_cleans_the_cloud_route_without_a_key() {
    let k = rig(custom_cfg(), None);
    let r = dictate(&k.router);
    assert!(r.final_text.contains(CUSTOM_OUT), "{r:?}");
    assert_eq!((k.custom.calls(), k.or.calls()), (1, 0));
    let rt = r.route.unwrap();
    assert_eq!(rt.llm_engine.as_deref(), Some("cloud"));
    assert_eq!(rt.llm_model.as_deref(), Some("Qwen/Qwen2.5-7B-Instruct"));
    // Built once, keyless: the OpenRouter key never reaches it.
    assert_eq!(
        *k.custom_built.lock().unwrap(),
        [("http://10.0.0.5:4000".to_string(), None)]
    );
    let st = k.router.cleanup_status();
    assert_eq!(st.provider, CloudProvider::LiteLlm);
    assert_eq!(st.host, "10.0.0.5");
    assert!(st.supported && st.enabled && st.consent && st.blocked.is_none());
    assert_eq!(st.model, "Qwen/Qwen2.5-7B-Instruct");
    assert_eq!(st.timeout_ms, 4000);
    // Counted under its own id, cost unknown.
    let u = k.router.cloud_usage();
    let p = u
        .providers
        .iter()
        .find(|p| p.provider_id == "custom")
        .unwrap();
    assert_eq!((p.purpose.as_str(), p.requests), ("cleanup", 1));
    assert!(!k.router.has_cloud_key("custom"));
}

#[test]
fn custom_key_is_its_own_and_rebuilds_the_cleaner() {
    let k = rig(custom_cfg(), None);
    k.router
        .set_cloud_key("custom", Some(SecretString::new(CUSTOM_KEY)));
    assert!(k.router.has_cloud_key("custom") && k.router.has_cloud_key("openrouter"));
    dictate(&k.router);
    let built = k.custom_built.lock().unwrap().clone();
    assert_eq!(built.last().unwrap().1.as_deref(), Some(CUSTOM_KEY));
    // The custom key does not replace the OpenRouter key (STT keeps it).
    k.router
        .with_cloud_key(|key| assert_eq!(key.unwrap().expose(), OR_KEY));
    k.router.set_cloud_key("custom", None);
    assert!(!k.router.has_cloud_key("custom"));
}

/// D228: the settings and the key reach the router apart. An engine load reads
/// the settings, takes seconds, then reads the key of the server chosen
/// meanwhile; a restored backup names a server that isn't the key's.
#[test]
fn a_key_saved_for_another_server_never_reaches_this_one() {
    const SAVED_FOR: &str = "https://ai.example.lan/v1";
    let mut c = custom_cfg();
    let old = c.cloud.custom_cleanup.base_url.clone();
    let k = rig(c.clone(), None);
    let set = |key| k.router.set_custom_key(key, Some(SAVED_FOR));
    let lent = |url: &str| {
        k.router
            .with_custom_cleanup_key(url, |k| k.map(|k| k.expose().to_string()))
    };
    set(Some(SecretString::new(CUSTOM_KEY)));
    dictate(&k.router);
    let seen = |url: &str| {
        let b = k.custom_built.lock().unwrap();
        b.iter().any(|(u, key)| u == url && key.is_some())
    };
    assert!(!seen(&old), "{:?}", k.custom_built.lock().unwrap());
    assert_eq!(lent(&old), None);
    assert!(k.router.own_server_speech().is_none());

    // Its own server, also when no consent is recorded there yet.
    assert_eq!(
        lent("https://AI.example.lan:8443").as_deref(),
        Some(CUSTOM_KEY)
    );
    assert_eq!(lent("http://ai.example.lan"), None, "not in the clear");
    let cc = &mut c.cloud.custom_cleanup;
    cc.base_url = SAVED_FOR.into();
    cc.consent_host = "ai.example.lan".into();
    k.router.update_config(c.clone());
    assert!(seen(SAVED_FOR), "the settings catch up with the key");
    assert!(k.router.own_server_speech().unwrap().1.is_some());

    // And back: the settings change first.
    k.custom_built.lock().unwrap().clear();
    k.router.update_config(custom_cfg());
    assert!(!seen(&old));
    set(None);
    assert!(!k.router.has_cloud_key("custom"));
}

/// D228: with another server's key saved, the failure says what is missing.
#[test]
fn a_function_without_its_servers_key_says_so() {
    let mut c = custom_cfg();
    c.functions = Functions(
        [
            (Function::Speech, Engine::Device),
            (Function::Cleanup, Engine::OwnAi),
            (Function::Commands, Engine::OwnAi),
        ]
        .into(),
    );
    c.cloud.custom_cleanup.consent_at_ms = 0;
    let k = rig(c, None);
    k.router.set_custom_key(
        Some(SecretString::new(CUSTOM_KEY)),
        Some("https://ai.example.lan/v1"),
    );
    assert_eq!(
        dictate(&k.router).fallback_reason.as_deref(),
        Some("llm_error: AI cleanup is set to the AI server, which has no key saved.")
    );
    let why = k.router.command_unavailable(true, "this phone").unwrap();
    assert!(
        why.starts_with(
            "Commands and transforms are set to the AI server, which has no key saved."
        ),
        "{why}"
    );
    assert_eq!(k.custom.calls(), 0);
}

#[test]
fn openrouter_stays_the_default_and_unchanged() {
    let mut c = custom_cfg();
    c.cloud.provider = CloudProvider::OpenRouter;
    c.cloud.openrouter.cleanup.consent_host = "openrouter.ai".into();
    c.cloud.openrouter.cleanup.consent_at_ms = 1;
    let k = rig(c, None);
    let r = dictate(&k.router);
    assert!(r.final_text.contains(OR_OUT), "{r:?}");
    assert_eq!((k.or.calls(), k.custom.calls()), (1, 0));
    assert!(k.custom_built.lock().unwrap().is_empty());
    let st = k.router.cleanup_status();
    assert_eq!(st.provider, CloudProvider::OpenRouter);
    assert!(st.host.is_empty());
    // Switching the provider back and forth takes effect at once.
    let mut c = k.router.config();
    c.cloud.provider = CloudProvider::LiteLlm;
    k.router.update_config(c);
    assert!(dictate(&k.router).final_text.contains(CUSTOM_OUT));
}

#[test]
fn custom_consent_is_bound_to_the_typed_host() {
    // OpenRouter consent does not grant the custom server.
    let mut c = custom_cfg();
    c.cloud.custom_cleanup.consent_at_ms = 0;
    c.cloud.openrouter.cleanup.consent_host = "openrouter.ai".into();
    c.cloud.openrouter.cleanup.consent_at_ms = 1;
    let k = rig(c, None);
    let r = dictate(&k.router);
    assert!(!r.final_text.contains(LOCAL_OUT), "D167: {r:?}");
    assert_eq!((k.custom.calls(), k.or.calls()), (0, 0));
    assert_eq!(
        k.router.cleanup_status().blocked.as_deref(),
        Some("cloud_cleanup_not_configured")
    );
    // Pointing the URL at another host voids the consent.
    let mut c = custom_cfg();
    c.cloud.custom_cleanup.base_url = "http://10.0.0.99:4000/v1".into();
    let k = rig(c, None);
    assert!(!dictate(&k.router).final_text.contains(LOCAL_OUT));
    assert_eq!(k.custom.calls(), 0);
}

#[test]
fn custom_without_a_model_is_saved_but_skipped() {
    // The settings page saves Custom as soon as an address is typed; the
    // model comes later (picked from the server's list). Until then the
    // cloud route is not ready and the next engine cleans.
    let mut c = custom_cfg();
    c.cloud.custom_cleanup.model = String::new();
    c.validate().unwrap();
    assert!(!c.cloud.cleanup_ready());
    let k = rig(c, None);
    assert!(dictate(&k.router).final_text.contains(LOCAL_OUT));
    assert_eq!((k.custom.calls(), k.or.calls()), (0, 0));
    assert!(k.custom_built.lock().unwrap().is_empty());
    assert_eq!(
        k.router.cleanup_status().blocked.as_deref(),
        Some("cloud_cleanup_not_configured")
    );
    // The model arrives: the same config now cleans.
    let mut c = k.router.config();
    c.cloud.custom_cleanup.model = "Qwen/Qwen2.5-7B-Instruct".into();
    k.router.update_config(c);
    assert!(dictate(&k.router).final_text.contains(CUSTOM_OUT));
    assert_eq!(k.custom.calls(), 1);
}

#[test]
fn custom_needs_its_factory() {
    let core = MurmurCore::from_engines(
        Arc::new(MockAsr::new(IN)),
        Some(Arc::new(Local) as Arc<dyn Cleaner>),
    );
    let or = Fake::new(OR_OUT, Some(0.0007));
    let o2 = or.clone();
    let router = Router::new(custom_cfg(), Some(Arc::new(core) as Arc<dyn Backend>), None)
        .with_cleanup_factory(Box::new(move |_o, _k| o2.clone() as Arc<dyn Cleaner>));
    router.set_cloud_key("openrouter", Some(SecretString::new(OR_KEY)));
    assert!(dictate(&router).final_text.contains(LOCAL_OUT));
    assert_eq!(
        or.calls(),
        0,
        "custom selected: OpenRouter is not a stand-in"
    );
    assert!(!router.cleanup_status().supported);
}

#[test]
fn custom_server_is_never_budget_gated() {
    // Unknown cost, budget set: every call goes through.
    let mut c = custom_cfg();
    c.cloud.monthly_budget_usd = Some(Usd(1.0));
    let k = rig(c, None);
    for _ in 0..3 {
        assert!(dictate(&k.router).final_text.contains(CUSTOM_OUT));
    }
    assert_eq!(k.custom.calls(), 3);
    // A reported cost far over the budget still does not stop it (the
    // owner's own server), and it is shown apart from the budget.
    let mut c = custom_cfg();
    c.cloud.monthly_budget_usd = Some(Usd(0.001));
    let k = rig(c, Some(0.002));
    for _ in 0..2 {
        assert!(dictate(&k.router).final_text.contains(CUSTOM_OUT));
    }
    assert_eq!(k.custom.calls(), 2);
    let u = k.router.cloud_usage();
    assert!((u.custom_cost() - 0.004).abs() < 1e-12);
    assert_eq!(u.budget_cost(), 0.0);
    let st = k.router.cleanup_status();
    assert!((st.custom_month_cost_usd.0 - 0.004).abs() < 1e-12);
}

#[test]
fn custom_spend_does_not_count_against_the_openrouter_budget() {
    // Same model id on both providers, so a per-model cost memory would
    // collide.
    let mut c = custom_cfg();
    c.cloud.custom_cleanup.model = c.cloud.openrouter.cleanup.model.clone();
    c.cloud.monthly_budget_usd = Some(Usd(0.001));
    c.cloud.openrouter.cleanup.consent_host = "openrouter.ai".into();
    c.cloud.openrouter.cleanup.consent_at_ms = 1;
    let k = rig(c, Some(0.0001));
    // The custom server spends well past the OpenRouter budget.
    for _ in 0..12 {
        assert!(dictate(&k.router).final_text.contains(CUSTOM_OUT));
    }
    let mut c = k.router.config();
    c.cloud.provider = CloudProvider::OpenRouter;
    k.router.update_config(c);
    // Unpriced OpenRouter model, no OpenRouter cost recorded: refused (spec
    // §2.6 rule 5) — the custom server's cost for the same id does not
    // stand in for it (and, D167, no other engine cleans).
    assert!(!dictate(&k.router).final_text.contains(LOCAL_OUT));
    assert_eq!(k.or.calls(), 0);
    // Priced: runs, because custom spend is not in the budget.
    *k.or.est.lock().unwrap() = Some(0.0005);
    assert!(dictate(&k.router).final_text.contains(OR_OUT));
    assert_eq!(k.or.calls(), 1);
    let u = k.router.cloud_usage();
    assert!((u.custom_cost() - 0.0012).abs() < 1e-12);
    assert!((u.budget_cost() - 0.0007).abs() < 1e-12);
}

#[test]
fn stt_config_is_untouched_by_the_custom_provider() {
    let k = rig(custom_cfg(), None);
    let c = k.router.config();
    assert!(!c.allow_cloud);
    assert_eq!(c.cloud.openrouter.stt, SttConfig::default());
    // The custom key is not the cloud STT key.
    k.router.set_cloud_key("openrouter", None);
    k.router
        .set_cloud_key("custom", Some(SecretString::new(CUSTOM_KEY)));
    assert!(!k.router.has_cloud_key("openrouter"));
    k.router.with_cloud_key(|key| assert!(key.is_none()));
}

#[test]
fn saved_custom_key_is_lent_only_for_the_consented_host() {
    let k = rig(custom_cfg(), None);
    k.router
        .set_cloud_key("custom", Some(SecretString::new(CUSTOM_KEY)));
    let lent = |url: &str| {
        k.router
            .with_custom_cleanup_key(url, |key| key.map(|k| k.expose().to_string()))
    };
    assert_eq!(lent("http://10.0.0.5:4000/v1").as_deref(), Some(CUSTOM_KEY));
    // A URL typed into the page that points elsewhere never gets it.
    assert_eq!(lent("http://attacker.example:4000"), None);
    assert_eq!(lent("http://10.0.0.6:4000"), None);
    assert_eq!(lent("garbage"), None);
    // Without consent, not even the saved host.
    let mut c = k.router.config();
    c.cloud.custom_cleanup.consent_at_ms = 0;
    k.router.update_config(c);
    assert_eq!(lent("http://10.0.0.5:4000/v1"), None);
}

// ---- the text around the cursor on the custom path --------------------------

/// A custom cleaner that records each prompt and, like the real one
/// (`murmur_cloud::custom`), has the scope the router built it with.
struct Recorder {
    scope: murmur_core::cleanup::PromptScope,
    seen: Mutex<Vec<CleanPrompt>>,
}

impl Cleaner for Recorder {
    fn clean(&self, p: &CleanPrompt, _d: Instant) -> Result<String, CleanError> {
        self.seen.lock().unwrap().push(p.clone());
        Ok(CUSTOM_OUT.into())
    }
    fn engine(&self) -> &'static str {
        "cloud"
    }
    fn prompt_scope(&self) -> murmur_core::cleanup::PromptScope {
        self.scope
    }
}

/// Dictate into a field with text around the cursor on the custom server;
/// returns the result and everything the server was sent.
fn dictate_into_field() -> (CommitResult, String) {
    let c = custom_cfg();
    let core = MurmurCore::from_engines(
        Arc::new(MockAsr::new(IN)),
        Some(Arc::new(Local) as Arc<dyn Cleaner>),
    );
    let built: Arc<Mutex<Option<Arc<Recorder>>>> = Arc::default();
    let b2 = built.clone();
    let router = Router::new(c, Some(Arc::new(core) as Arc<dyn Backend>), None)
        .with_cleanup_factory(Box::new(|_o, _k| {
            Fake::new(OR_OUT, None) as Arc<dyn Cleaner>
        }))
        .with_custom_cleanup_factory(Box::new(move |_cc, scope, _k| {
            let r = Arc::new(Recorder {
                scope,
                seen: Mutex::default(),
            });
            *b2.lock().unwrap() = Some(r.clone());
            r as Arc<dyn Cleaner>
        }));
    router
        .start_session(SessionConfig {
            llm_skip_clean: false,
            ..Default::default()
        })
        .unwrap();
    router.set_context(murmur_core::config::FieldContext {
        before: "Dear team, BEFORESECRET".into(),
        selected: "SELECTEDSECRET".into(),
        after: "AFTERSECRET".into(),
        ..Default::default()
    });
    let pcm: Vec<i16> = (0..300 * 16)
        .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
        .collect();
    assert!(router.push_audio(&pcm));
    let r = router.commit();
    let rec = built.lock().unwrap().clone().expect("custom cleaner built");
    let seen = rec.seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "one call to the custom server");
    let p = &seen[0];
    let mut s = format!("{}{}", p.system, p.user);
    for (u, a) in &p.examples {
        s += u;
        s += a;
    }
    (r, s)
}

#[test]
fn custom_server_gets_cursor_context() {
    let (r, sent) = dictate_into_field();
    assert_eq!(r.cleanup_route.as_deref(), Some("cloud"), "{r:?}");
    for x in ["BEFORESECRET", "SELECTEDSECRET", "AFTERSECRET"] {
        assert!(sent.contains(x), "{x} missing: {sent}");
    }
}

/// Read aloud on the own AI server (D121): no consent needed without a
/// key; a saved key only to the host it was tested on; never OpenRouter.
#[test]
fn own_server_speech_follows_the_key_binding() {
    let k = rig(custom_cfg(), None);
    let target = || {
        k.router
            .own_server_speech()
            .map(|(base, key)| (base, key.map(|k| k.expose().to_string())))
    };
    let mut c = k.router.config();
    c.cloud.custom_cleanup.consent_at_ms = 0;
    k.router.update_config(c.clone());
    assert_eq!(target(), Some(("http://10.0.0.5:4000/v1".into(), None)));
    // A saved key without a consent for this host: nothing is sent.
    k.router
        .set_cloud_key("custom", Some(SecretString::new(CUSTOM_KEY)));
    assert_eq!(target(), None);
    c.cloud.custom_cleanup.consent_at_ms = 1_792_540_900_000;
    k.router.update_config(c.clone());
    assert_eq!(
        target(),
        Some(("http://10.0.0.5:4000/v1".into(), Some(CUSTOM_KEY.into())))
    );
    // OpenRouter chosen, own-server address left over: nothing is sent.
    let mut or = c.clone();
    or.cloud.provider = CloudProvider::OpenRouter;
    k.router.update_config(or);
    assert_eq!(target(), None, "provider is OpenRouter");
    c.cloud.custom_cleanup.base_url = "https://openrouter.ai/api".into();
    c.cloud.custom_cleanup.consent_host = "openrouter.ai".into();
    k.router.update_config(c);
    assert_eq!(target(), None, "never OpenRouter");
    // No address: off.
    let k = rig(RouterConfig::default(), None);
    assert!(k.router.own_server_speech().is_none());
}

/// D200: each text function uses its own cloud engine, whatever the stored
/// D78 provider says: AI cleanup on OpenRouter, Translate on the AI server.
#[test]
fn each_function_uses_its_own_cloud_engine() {
    let mut c = custom_cfg();
    c.cloud.openrouter.cleanup.consent_host = "openrouter.ai".into();
    c.cloud.openrouter.cleanup.consent_at_ms = 1;
    c.functions = Functions(
        [
            (Function::Speech, Engine::Device),
            (Function::Cleanup, Engine::OpenRouter),
            (Function::Translate, Engine::OwnAi),
        ]
        .into(),
    );
    c.validate().unwrap();
    let k = rig(c, None);
    assert!(dictate(&k.router).final_text.contains(OR_OUT));
    assert_eq!((k.or.calls(), k.custom.calls()), (1, 0));
    assert_eq!(
        k.router.cleanup_status().provider,
        CloudProvider::OpenRouter
    );
    let base = Some(Arc::new(Local) as Arc<dyn Cleaner>);
    let tr = k
        .router
        .function_cleaner(Function::Translate, base)
        .unwrap();
    let p = CleanPrompt {
        system: String::new(),
        examples: Vec::new(),
        user: "hola".into(),
        transcript: "hola".into(),
        source: None,
        counts: Default::default(),
    };
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    assert_eq!(tr.clean(&p, deadline).unwrap(), CUSTOM_OUT);
    assert_eq!((k.or.calls(), k.custom.calls()), (1, 1));
    // Swapped: AI cleanup on the AI server, Translate on OpenRouter.
    let mut c = k.router.config();
    c.cloud.provider = CloudProvider::OpenRouter;
    c.functions.0.insert(Function::Cleanup, Engine::OwnAi);
    c.functions
        .0
        .insert(Function::Translate, Engine::OpenRouter);
    k.router.update_config(c);
    assert!(dictate(&k.router).final_text.contains(CUSTOM_OUT));
    // Status reads the AI server's model, timeout and consent, though the
    // stored provider says OpenRouter.
    let st = k.router.cleanup_status();
    assert_eq!(st.provider, CloudProvider::LiteLlm);
    assert_eq!((st.host.as_str(), st.consent), ("10.0.0.5", true));
    assert_eq!(st.model, "Qwen/Qwen2.5-7B-Instruct");
    assert_eq!(st.timeout_ms, 4000);
}
