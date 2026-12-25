//! D126: Command Mode and transforms choose their own engine
//! (`RouterConfig::command_route`), separate from dictation cleanup. Fake
//! cleaners stand in for OpenRouter, the user's own AI server and the
//! on-device LLM; the server never runs commands.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use murmur_core::asr::MockAsr;
use murmur_core::cleanup::{CleanError, CleanPrompt, Cleaner};
use murmur_core::transform::{run_transform, Source};
use murmur_core::MurmurCore;
use murmur_router::*;

const OR_OUT: &str = "From the cloud.";
const OWN_OUT: &str = "From the own server.";
const LOCAL_OUT: &str = "From this device.";
const T: Duration = Duration::from_secs(5);

/// A fake cleaner that answers `out` and counts its calls.
struct Fake {
    out: &'static str,
    calls: AtomicUsize,
}

impl Fake {
    fn new(out: &'static str) -> Arc<Self> {
        Arc::new(Self {
            out,
            calls: AtomicUsize::new(0),
        })
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Cleaner for Fake {
    fn clean(&self, _p: &CleanPrompt, _d: Instant) -> Result<String, CleanError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.out.into())
    }
}

struct Rig {
    router: Router,
    or: Arc<Fake>,
    own: Arc<Fake>,
    local: Arc<Fake>,
}

impl Rig {
    fn base(&self) -> Option<Arc<dyn Cleaner>> {
        Some(self.local.clone() as Arc<dyn Cleaner>)
    }
    /// (OpenRouter, own server, on-device) calls so far.
    fn calls(&self) -> (usize, usize, usize) {
        (self.or.calls(), self.own.calls(), self.local.calls())
    }
    fn command(&self, base: Option<Arc<dyn Cleaner>>) -> Result<String, String> {
        murmur_core::command::run(self.router.command_cleaner(base), "make it formal", None, T)
            .map(|o| match o {
                murmur_core::command::CommandOutput::Text(t) => t,
                other => panic!("{other:?}"),
            })
            .map_err(|e| e.to_string())
    }
    fn transform(&self, base: Option<Arc<dyn Cleaner>>) -> Result<String, String> {
        run_transform(
            self.router.command_cleaner(base),
            "make it formal",
            "see you at the meeting",
            Source::Dictation,
            T,
        )
        .map_err(|e| e.to_string())
    }
}

fn rig(c: RouterConfig) -> Rig {
    let core = MurmurCore::from_engines(Arc::new(MockAsr::new("hello")), None);
    let (or, own, local) = (Fake::new(OR_OUT), Fake::new(OWN_OUT), Fake::new(LOCAL_OUT));
    let (o2, w2) = (or.clone(), own.clone());
    let router = Router::new(c, Some(Arc::new(core) as Arc<dyn Backend>), None)
        .with_cleanup_factory(Box::new(move |_o, _k| o2.clone() as Arc<dyn Cleaner>))
        .with_custom_cleanup_factory(Box::new(move |_c, _s, _k| w2.clone() as Arc<dyn Cleaner>));
    router.set_cloud_key("openrouter", Some(SecretString::new("sk-or-test-d125")));
    Rig {
        router,
        or,
        own,
        local,
    }
}

/// Dictation cleanup on the server only (this device and the cloud switched
/// off, so no cloud cleanup), the own AI server set up as the Cloud
/// provider with its consent.
fn server_cleans_cfg(route: CommandRoute) -> RouterConfig {
    let mut c = RouterConfig {
        cleanup_order: vec![
            CleanupRoute::Server,
            CleanupRoute::Local,
            CleanupRoute::Cloud,
        ],
        cleanup_off: vec![CleanupRoute::Local, CleanupRoute::Cloud],
        command_route: route,
        ..Default::default()
    };
    c.cloud.provider = CloudProvider::LiteLlm;
    c.cloud.custom_cleanup = CustomCleanupConfig {
        base_url: "http://ai.example:4000".into(),
        model: "example-chat-model".into(),
        consent_host: "ai.example".into(),
        consent_at_ms: 1_792_540_900_000,
        ..Default::default()
    };
    c.validate().unwrap();
    c
}

#[test]
fn own_server_runs_commands_and_transforms_while_the_server_cleans() {
    let k = rig(server_cleans_cfg(CommandRoute::OwnServer));
    assert_eq!(k.router.command_unavailable(true, "this PC"), None);
    assert_eq!(k.command(k.base()).as_deref(), Ok(OWN_OUT));
    assert_eq!(k.transform(k.base()).as_deref(), Ok(OWN_OUT));
    assert_eq!(k.calls(), (0, 2, 0), "own AI server only");
    // Dictation cleanup still leaves the own AI server out.
    assert!(k.router.cleanup_cleaner(None).is_none());
}

#[test]
fn default_keeps_the_cleanup_route() {
    // Cloud cleanup off: this device's model answers, as before D126.
    let k = rig(server_cleans_cfg(CommandRoute::Cleanup));
    assert_eq!(k.router.command_unavailable(false, "this PC"), None);
    assert_eq!(k.command(k.base()).as_deref(), Ok(LOCAL_OUT));
    assert_eq!(k.transform(k.base()).as_deref(), Ok(LOCAL_OUT));
    assert_eq!(k.calls(), (0, 0, 2));
    assert!(k.router.command_cleaner(None).is_none());

    // Cloud cleanup on and first: the cloud, as before D126.
    let mut c = server_cleans_cfg(CommandRoute::Cleanup);
    c.allow_cloud_cleanup = true;
    c.cleanup_order = vec![CleanupRoute::Cloud, CleanupRoute::Server];
    c.cleanup_off.clear();
    let k = rig(c);
    assert_eq!(k.command(k.base()).as_deref(), Ok(OWN_OUT));
    assert_eq!(k.calls(), (0, 1, 0));
}

#[test]
fn own_server_runs_commands_whatever_the_cloud_switch_says() {
    // The Cloud provider switch on OpenRouter, consented, and cloud
    // cleanup on for dictation: commands still go to the own AI server only.
    let mut c = server_cleans_cfg(CommandRoute::OwnServer);
    c.cloud.provider = CloudProvider::OpenRouter;
    c.cloud.openrouter.cleanup.consent_host = "openrouter.ai".into();
    c.cloud.openrouter.cleanup.consent_at_ms = 1_792_540_900_000;
    c.allow_cloud_cleanup = true;
    c.cleanup_off = vec![CleanupRoute::Local];
    let k = rig(c);
    assert_eq!(k.router.command_unavailable(true, "this PC"), None);
    assert_eq!(k.command(k.base()).as_deref(), Ok(OWN_OUT));
    assert_eq!(k.transform(k.base()).as_deref(), Ok(OWN_OUT));
    assert_eq!(
        k.calls(),
        (0, 2, 0),
        "own AI server only, nothing to OpenRouter"
    );
}

#[test]
fn own_server_needs_no_consent_for_commands() {
    // D121: typing the address is the consent. Never recorded here, the
    // switch on OpenRouter: commands still run on the own AI server.
    let mut c = server_cleans_cfg(CommandRoute::OwnServer);
    c.cloud.provider = CloudProvider::OpenRouter;
    c.cloud.custom_cleanup.consent_host.clear();
    c.cloud.custom_cleanup.consent_at_ms = 0;
    let k = rig(c);
    assert_eq!(k.router.command_unavailable(true, "this PC"), None);
    assert_eq!(k.command(k.base()).as_deref(), Ok(OWN_OUT));
    assert_eq!(k.transform(k.base()).as_deref(), Ok(OWN_OUT));
    assert_eq!(k.calls(), (0, 2, 0));
    // A saved key stays bound to the host it was typed with: no recorded
    // consent for this address, so the key is never sent here.
    k.router
        .set_cloud_key("custom", Some(SecretString::new("sk-own-test-d126")));
    assert!(k
        .router
        .command_unavailable(true, "this PC")
        .unwrap()
        .contains("has no key saved"));
    assert!(k.command(k.base()).is_err());
    assert_eq!(k.calls(), (0, 2, 0));
}

#[test]
fn an_unavailable_choice_never_falls_back() {
    // Own AI server chosen but never set up (no address).
    let mut c = server_cleans_cfg(CommandRoute::OwnServer);
    c.cloud.provider = CloudProvider::OpenRouter;
    c.cloud.custom_cleanup = CustomCleanupConfig::default();
    let k = rig(c);
    assert!(k.router.command_cleaner(k.base()).is_none());
    let why = k.router.command_unavailable(true, "this PC").unwrap();
    assert!(
        why.contains("the AI server") && why.contains("isn't set up"),
        "{why}"
    );
    assert!(k.command(k.base()).is_err());
    assert_eq!(k.calls(), (0, 0, 0));

    // This PC chosen without a loaded model: no cloud call.
    let k = rig(server_cleans_cfg(CommandRoute::Local));
    assert!(k.router.command_cleaner(None).is_none());
    let why = k.router.command_unavailable(false, "this PC").unwrap();
    assert!(why.contains("the AI model on this PC"), "{why}");
    assert_eq!(k.router.command_unavailable(true, "this PC"), None);
    assert_eq!(k.transform(k.base()).as_deref(), Ok(LOCAL_OUT));
    assert_eq!(k.calls(), (0, 0, 1));
}

#[test]
fn openrouter_is_used_only_with_its_consent_whatever_the_switch_says() {
    // The switch on the own AI server (set up), OpenRouter chosen.
    let mut c = server_cleans_cfg(CommandRoute::OpenRouter);
    let k = rig(c.clone());
    let why = k.router.command_unavailable(true, "this PC").unwrap();
    assert!(
        why.contains("OpenRouter") && why.contains("permission"),
        "{why}"
    );
    assert!(k.command(k.base()).is_err());
    assert!(k.transform(k.base()).is_err());
    assert_eq!(k.calls(), (0, 0, 0), "nothing sent, no fallback");

    // With the consent it is used, and only it.
    c.cloud.openrouter.cleanup.consent_host = "openrouter.ai".into();
    c.cloud.openrouter.cleanup.consent_at_ms = 1_792_540_900_000;
    k.router.update_config(c);
    assert_eq!(k.router.command_unavailable(true, "this PC"), None);
    assert_eq!(k.command(k.base()).as_deref(), Ok(OR_OUT));
    assert_eq!(k.transform(k.base()).as_deref(), Ok(OR_OUT));
    assert_eq!(k.calls(), (2, 0, 0));

    // Without a key: refused, and said so.
    k.router.set_cloud_key("openrouter", None);
    let why = k.router.command_unavailable(true, "this PC").unwrap();
    assert!(why.contains("no key"), "{why}");
    assert!(k.command(k.base()).is_err());
    assert_eq!(k.calls(), (2, 0, 0));
}

#[test]
fn old_config_loads_with_the_default() {
    let c: RouterConfig = serde_json::from_str(r#"{"allow_server":true}"#).unwrap();
    assert_eq!(c.command_route, CommandRoute::Cleanup);
    let j = serde_json::to_value(&c).unwrap();
    assert!(j.get("command_route").is_none(), "default omitted: {j}");
    let c = RouterConfig {
        command_route: CommandRoute::OwnServer,
        ..Default::default()
    };
    let j = serde_json::to_string(&c).unwrap();
    assert!(j.contains(r#""command_route":"own_server""#), "{j}");
    assert_eq!(serde_json::from_str::<RouterConfig>(&j).unwrap(), c);
    // A value from a newer version reads as the default.
    let c: RouterConfig = serde_json::from_str(r#"{"command_route":"robot"}"#).unwrap();
    assert_eq!(c.command_route, CommandRoute::Cleanup);
}

#[test]
fn voice_action_ai_steps_reach_openrouter_only_with_its_consent() {
    use murmur_core::actions::{run_interpret, Field};
    use murmur_core::insights::LocalDate;
    let ask = |k: &Rig| {
        let f = [Field {
            name: "title".into(),
            ..Default::default()
        }];
        let today = LocalDate::from_ymd(2026, 3, 2);
        // The fakes answer prose: the step fails, but the calls show where it went.
        let _ = run_interpret(
            k.router.command_cleaner(k.base()),
            "A task.",
            &f,
            today,
            "buy milk",
            T,
        );
    };
    // OpenRouter switched on for dictation cleanup, never consented: the
    // default route's engine is OpenRouter, which refuses; nothing is sent
    // and this device doesn't step in (D167).
    let mut c = server_cleans_cfg(CommandRoute::Cleanup);
    c.cloud.provider = CloudProvider::OpenRouter;
    c.allow_cloud_cleanup = true;
    c.cleanup_order = vec![CleanupRoute::Cloud, CleanupRoute::Local];
    c.cleanup_off.clear();
    let k = rig(c.clone());
    ask(&k);
    assert_eq!(k.calls(), (0, 0, 0), "refused, no other engine");
    // The own AI server chosen: it alone, no consent needed.
    c.command_route = CommandRoute::OwnServer;
    let k = rig(c.clone());
    ask(&k);
    assert_eq!(k.calls(), (0, 1, 0), "own AI server only");
    // OpenRouter chosen without its consent: refused, nothing sent.
    c.command_route = CommandRoute::OpenRouter;
    let k = rig(c);
    assert!(k.router.command_unavailable(true, "this PC").is_some());
    ask(&k);
    assert_eq!(k.calls(), (0, 0, 0));
}

/// Android's seam: `fixtures/router_config_command.json` is what the phone
/// sends for "cleanup on the server, commands on the own AI server"
/// (Android `RouterJsonTest`); `Router::command` is what `nativeCommand`
/// runs.
#[test]
fn android_config_sends_commands_to_the_own_server_only() {
    let json = include_str!("../fixtures/router_config_command.json");
    let k = rig(serde_json::from_str(json).unwrap());
    let out = k
        .router
        .command("write a short greeting", None, T, "this phone");
    assert_eq!(
        out,
        Ok(murmur_core::command::CommandOutput::Text(OWN_OUT.into()))
    );
    assert_eq!(k.calls(), (0, 1, 0), "own AI server only");
}

#[test]
fn android_names_this_phone_when_its_model_is_off() {
    let k = rig(server_cleans_cfg(CommandRoute::Local));
    let e = k
        .router
        .command("make it formal", Some("see you there"), T, "this phone")
        .unwrap_err();
    let want = "Commands and transforms are set to the AI model on this phone, which isn't on. \
                Set it up, or choose another engine for them in the AI cleanup settings.";
    assert_eq!(
        e,
        murmur_core::command::CommandError::Unavailable(want.into())
    );
    // The bubble shows the sentence as is, with its own kind.
    assert_eq!(e.to_string(), want);
    assert_eq!(
        murmur_core::command::result_json(&Err(e)),
        serde_json::json!({"ok": false, "kind": "unavailable", "error": want})
    );
    assert_eq!(k.calls(), (0, 0, 0));
}

/// A plugin's AI step on the phone (`nativePluginInterpret`) takes the
/// command engine (D128), never another one.
#[test]
fn android_ai_fields_follow_the_command_engine() {
    use murmur_core::actions::{Field, InterpretError};
    let fields = [Field {
        name: "title".into(),
        ..Default::default()
    }];
    let today = murmur_core::insights::LocalDate::from_ymd(2026, 12, 7);
    let json = include_str!("../fixtures/router_config_command.json");
    let k = rig(serde_json::from_str(json).unwrap());
    let e = k
        .router
        .interpret("A task.", &fields, today, "buy oat milk", T, "this phone")
        .unwrap_err();
    // The fake answers prose, not JSON: what matters is who was asked.
    assert_eq!(
        e,
        InterpretError::NotJson {
            raw: OWN_OUT.into()
        }
    );
    assert_eq!(k.calls(), (0, 1, 0), "own AI server only");

    let k = rig(server_cleans_cfg(CommandRoute::Local));
    let e = k
        .router
        .interpret("A task.", &fields, today, "buy oat milk", T, "this phone")
        .unwrap_err();
    assert!(matches!(e, InterpretError::Unavailable(_)), "{e:?}");
    assert!(
        e.to_string()
            .starts_with("AI couldn't read fields: Commands and transforms are set to the AI model on this phone"),
        "{e}"
    );
    assert_eq!(k.calls(), (0, 0, 0));
}
