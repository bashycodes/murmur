//! Settings → Functions (D177): each function's one engine, chosen on that
//! page only (`DevSettings::functions`, the router's `RouterConfig.functions`).
//!
//! * [`migrate`]: on load, a function without a choice gets the engine it
//!   runs on today (the first set-up entry of its old list, D167/D171/D173),
//!   so an upgrade changes nothing.
//! * [`set`]: the page's write. It also keeps the old lists and switches in
//!   step (the chosen engine first and on), so what loads at start (this
//!   PC's models, the server probe, the cloud key) and an older build
//!   reading the same `prefs.json` agree with it.
//! * [`follow`]: setup still writes the old lists; a setup change to them
//!   carries over to the function it moves.
//! * [`follow_provider`]: D78's one Cloud provider is shared by AI cleanup,
//!   Translate, Summaries (and, D85, speech): a provider change moves the
//!   functions on the other cloud engine with it.

use murmur_core::engines::{Engine, Function};
use murmur_router::cloud::CloudProvider;
use murmur_router::{CleanupRoute, CommandRoute, RouterConfig};
use serde::Serialize;

use crate::dev_settings::{BuildCaps, CleanupEngine, DevSettings, MeetingRoute, Route};
use crate::prefs::Prefs;

/// The tiles, in page order.
pub const WINDOWS: [Function; 7] = [
    Function::Speech,
    Function::Meetings,
    Function::Cleanup,
    Function::Commands,
    Function::Translate,
    Function::ReadAloud,
    Function::Summaries,
];

const ENGINES: [Engine; 4] = [
    Engine::Device,
    Engine::Server,
    Engine::OwnAi,
    Engine::OpenRouter,
];

/// Text functions that share the D78 cleanup gate (one cloud provider).
const TEXT: [Function; 3] = [Function::Cleanup, Function::Translate, Function::Summaries];

fn is_speech(f: Function) -> bool {
    matches!(f, Function::Speech | Function::Meetings)
}

fn cloud_engine(p: CloudProvider) -> Engine {
    match p {
        CloudProvider::LiteLlm => Engine::OwnAi,
        CloudProvider::OpenRouter => Engine::OpenRouter,
    }
}

fn route_of(e: Engine) -> Route {
    match e {
        Engine::Device => Route::Client,
        Engine::Server => Route::Server,
        Engine::OwnAi | Engine::OpenRouter => Route::Cloud,
    }
}

fn cleanup_route_of(e: Engine) -> CleanupRoute {
    match e {
        Engine::Device => CleanupRoute::Local,
        Engine::Server => CleanupRoute::Server,
        Engine::OwnAi | Engine::OpenRouter => CleanupRoute::Cloud,
    }
}

/// `e` can run `f` in this build at all (the tile lists it).
pub fn offered(caps: BuildCaps, f: Function, e: Engine) -> bool {
    f.allows(e)
        && match e {
            // Windows' own voices need no model.
            Engine::Device => caps.local || f == Function::ReadAloud,
            Engine::Server => caps.remote,
            Engine::OwnAi => caps.cloud,
            // Read aloud has no OpenRouter voice.
            Engine::OpenRouter => caps.cloud && f != Function::ReadAloud,
        }
}

/// `e` is set up for `f` (Settings → Engines); `Err` says what is missing.
pub fn ready(dev: &DevSettings, or_key: bool, f: Function, e: Engine) -> Result<(), &'static str> {
    let cc = &dev.cloud.custom_cleanup;
    match e {
        Engine::Device => Ok(()),
        Engine::Server if dev.server.host.trim().is_empty() => Err("Not set up"),
        Engine::Server => Ok(()),
        Engine::OwnAi if cc.base_url.trim().is_empty() => Err("Not set up"),
        Engine::OwnAi if is_speech(f) && cc.stt_model.trim().is_empty() => {
            Err("Needs a speech model")
        }
        Engine::OwnAi if f != Function::ReadAloud && !is_speech(f) && !cc.ready() => {
            Err("Needs a model")
        }
        Engine::OwnAi => Ok(()),
        Engine::OpenRouter if !or_key => Err("Not set up"),
        Engine::OpenRouter => Ok(()),
    }
}

/// Speech to text over `dev`'s route order (D171): the first route the
/// build and switches allow that is set up, else the first allowed one.
fn speech_today(dev: &DevSettings, caps: BuildCaps, or_key: bool) -> Option<Engine> {
    let allowed: Vec<Route> = dev
        .order()
        .into_iter()
        .filter(|r| match r {
            Route::Server => caps.remote && dev.allow_server,
            Route::Client => caps.local && dev.allow_client,
            Route::Cloud => caps.cloud && dev.allow_cloud,
        })
        .collect();
    let c = &dev.cloud;
    let set_up = |r: &&Route| match r {
        Route::Server => !dev.server.host.trim().is_empty(),
        Route::Client => true,
        Route::Cloud => match c.speech_provider() {
            CloudProvider::LiteLlm => {
                c.custom_cleanup.stt_ready() && c.custom_cleanup.stt_consent_ok()
            }
            CloudProvider::OpenRouter => c.openrouter.stt.consent_ok() && or_key,
        },
    };
    let r = allowed.iter().find(set_up).or(allowed.first())?;
    Some(match r {
        Route::Server => Engine::Server,
        Route::Client => Engine::Device,
        Route::Cloud => cloud_engine(c.speech_provider()),
    })
}

/// D173 Read aloud without a choice: a picked server voice = your server,
/// else the Speech model = the own AI server, else this PC; `None` while
/// it hangs on the voices the server offers (automatic with a server set
/// up: `tts::source` keeps deciding until the user picks).
fn read_aloud_today(p: &Prefs) -> Option<Engine> {
    if p.read_aloud_voice.starts_with(crate::tts::SERVER_VOICE) {
        Some(Engine::Server)
    } else if !p.read_aloud_server_model.trim().is_empty() {
        Some(Engine::OwnAi)
    } else if p.read_aloud_voice.is_empty() && !p.developer.server.host.trim().is_empty() {
        None
    } else {
        Some(Engine::Device)
    }
}

/// What the old lists and switches pick for `f` (any choice ignored).
pub fn legacy(p: &Prefs, caps: BuildCaps, or_key: bool, f: Function) -> Option<Engine> {
    let mut dev = p.developer.clone();
    dev.functions = Default::default();
    match f {
        Function::Speech => speech_today(&dev, caps, or_key),
        Function::Meetings if dev.meeting_routes_usable(caps).is_empty() => None,
        Function::Meetings => speech_today(&dev.for_meetings(), caps, or_key),
        Function::ReadAloud => read_aloud_today(p),
        _ => {
            let rc: RouterConfig = serde_json::from_value(dev.router_config_json(caps, "")).ok()?;
            rc.engine_now(f, caps.local && p.llm_enabled, true)
        }
    }
}

/// Fill each function without a choice with the engine it runs on today.
/// `true` when something was added (the caller saves).
pub fn migrate(p: &mut Prefs, caps: BuildCaps, or_key: bool) -> bool {
    let mut changed = false;
    for f in WINDOWS {
        if p.developer.functions.get(f).is_some() {
            continue;
        }
        if let Some(e) = legacy(p, caps, or_key, f) {
            p.developer.functions.0.insert(f, e);
            changed = true;
        }
    }
    changed
}

/// The old setting `f`'s pick came from (setup still writes them).
fn inputs(d: &DevSettings, f: Function) -> String {
    let j = match f {
        Function::Speech => {
            serde_json::json!([d.order(), d.allow_server, d.allow_client, d.allow_cloud])
        }
        Function::Meetings => serde_json::json!(d.meeting_order()),
        Function::Commands => serde_json::json!([d.command_route, d.cleanup()]),
        Function::ReadAloud => serde_json::Value::Null,
        _ => serde_json::json!(d.cleanup()),
    };
    j.to_string()
}

/// Setup changed old settings in `after` (it still writes them): each
/// function whose own old setting changed takes that setting's pick now.
/// Anything else (an address, a key) never moves a choice.
pub fn follow(before: &Prefs, after: &mut Prefs, caps: BuildCaps, or_key: bool) {
    for f in WINDOWS {
        if inputs(&before.developer, f) == inputs(&after.developer, f) {
            continue;
        }
        match legacy(after, caps, or_key, f) {
            Some(e) => after.developer.functions.0.insert(f, e),
            None => after.developer.functions.0.remove(&f),
        };
    }
}

/// D78/D85: functions on a cloud engine take the one their gate uses now
/// (text: the Cloud provider; speech: the provider with speech). Returns
/// the ones that moved.
pub fn follow_provider(dev: &mut DevSettings) -> Vec<Function> {
    let text = cloud_engine(dev.cloud.provider);
    let speech = cloud_engine(dev.cloud.speech_provider());
    let mut moved = Vec::new();
    for (f, e) in dev.functions.0.iter_mut() {
        let want = if TEXT.contains(f) {
            text
        } else if is_speech(*f) {
            speech
        } else {
            continue;
        };
        if e.is_cloud() && *e != want {
            *e = want;
            moved.push(*f);
        }
    }
    moved
}

fn function_name(f: Function) -> &'static str {
    match f {
        Function::Commands => "Commands & plugins",
        _ => f.title(),
    }
}

/// The page's write: `f` runs on `e` from now on. `consent` = the user
/// just accepted sending audio (speech) or text to OpenRouter. Returns a
/// note when other functions moved with the cloud provider.
pub fn set(
    p: &mut Prefs,
    caps: BuildCaps,
    or_key: bool,
    f: Function,
    e: Engine,
    consent: bool,
    now_ms: u64,
) -> Result<Option<String>, String> {
    if !WINDOWS.contains(&f) || !offered(caps, f, e) {
        return Err(format!(
            "{} can't run on {}.",
            function_name(f),
            e.name("this PC")
        ));
    }
    ready(&p.developer, or_key, f, e)
        .map_err(|_| format!("Set up {} in Engines first.", e.name("this PC")))?;
    let mut next = p.clone();
    let dev = &mut next.developer;
    if e == Engine::OpenRouter {
        let or = &mut dev.cloud.openrouter;
        let speech = is_speech(f);
        let ok = if speech {
            or.stt.consent_ok()
        } else {
            or.cleanup.consent_ok()
        };
        if consent {
            let (host, at) = if speech {
                (&mut or.stt.consent_host, &mut or.stt.consent_at_ms)
            } else {
                (&mut or.cleanup.consent_host, &mut or.cleanup.consent_at_ms)
            };
            *host = murmur_router::cloud::OPENROUTER_HOST.into();
            *at = now_ms.max(1);
        } else if !ok {
            let what = if speech { "audio" } else { "text" };
            return Err(format!("Accept sending {what} to OpenRouter first."));
        }
    }
    // One Cloud provider (D78): the pick decides it for its gate.
    match (e, f) {
        (Engine::OwnAi, f) if TEXT.contains(&f) || is_speech(f) => {
            dev.cloud.provider = CloudProvider::LiteLlm;
        }
        (Engine::OpenRouter, f) if TEXT.contains(&f) => {
            dev.cloud.provider = CloudProvider::OpenRouter
        }
        (Engine::OpenRouter, f)
            if is_speech(f) && dev.cloud.speech_provider() != CloudProvider::OpenRouter =>
        {
            dev.cloud.provider = CloudProvider::OpenRouter;
        }
        _ => {}
    }
    let was = p.developer.functions.get(f);
    dev.functions.0.insert(f, e);
    let moved: Vec<&str> = follow_provider(dev)
        .into_iter()
        .filter(|m| *m != f)
        .map(function_name)
        .collect();
    // The old lists, in step: the chosen engine first and on.
    match f {
        Function::Speech => {
            let r = route_of(e);
            dev.route_order = std::iter::once(r)
                .chain(dev.order().into_iter().filter(|x| *x != r))
                .collect();
            match r {
                Route::Server => dev.allow_server = true,
                Route::Client => dev.allow_client = true,
                Route::Cloud => dev.allow_cloud = true,
            }
        }
        Function::Meetings => {
            let r = route_of(e);
            let mut list = vec![MeetingRoute {
                route: r,
                enabled: true,
            }];
            list.extend(dev.meeting_order().into_iter().filter(|m| m.route != r));
            dev.meeting_routes = list;
        }
        Function::Cleanup => {
            let r = cleanup_route_of(e);
            let mut list = vec![CleanupEngine {
                route: r,
                enabled: true,
            }];
            list.extend(dev.cleanup().into_iter().filter(|c| c.route != r));
            dev.cleanup_engines = list;
        }
        Function::Commands => {
            dev.command_route = match e {
                Engine::Device => CommandRoute::Local,
                Engine::OwnAi => CommandRoute::OwnServer,
                _ => CommandRoute::OpenRouter,
            }
        }
        // The voice belongs to the old engine.
        Function::ReadAloud if was != Some(e) => next.read_aloud_voice.clear(),
        _ => {}
    }
    if e == Engine::Device && !is_speech(f) && f != Function::ReadAloud {
        next.llm_enabled = true;
    }
    let dev = &next.developer;
    crate::router_adapter::router_config(dev, caps)?;
    crate::router_adapter::router_config(&dev.for_meetings(), caps)?;
    *p = next;
    Ok((!moved.is_empty()).then(|| {
        format!(
            "{} moved too: they share one cloud provider.",
            moved.join(", ")
        )
    }))
}

/// One engine in a tile's dropdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EngineOption {
    pub engine: Engine,
    /// `None` = set up; else why not (the option is disabled, "Set up").
    pub missing: Option<&'static str>,
}

/// One tile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tile {
    pub function: Function,
    pub title: &'static str,
    /// The engine it runs on; `None` = none yet (nothing was on).
    pub engine: Option<Engine>,
    /// No choice saved yet: `engine` is what the old settings pick now.
    pub automatic: bool,
    pub options: Vec<EngineOption>,
}

/// `dev_functions_get`: every tile. `read_aloud_now` = Read aloud's engine
/// as `tts::source` decides it now (used while it has no choice).
pub fn view(p: &Prefs, caps: BuildCaps, or_key: bool, read_aloud_now: Engine) -> Vec<Tile> {
    WINDOWS
        .iter()
        .map(|&f| {
            let chosen = p.developer.functions.get(f);
            let now = match f {
                Function::ReadAloud => Some(read_aloud_now),
                _ => legacy(p, caps, or_key, f),
            };
            Tile {
                function: f,
                title: function_name(f),
                engine: chosen.or(now),
                automatic: chosen.is_none(),
                options: ENGINES
                    .iter()
                    .filter(|e| offered(caps, f, **e))
                    .map(|&e| EngineOption {
                        engine: e,
                        missing: ready(&p.developer, or_key, f, e).err(),
                    })
                    .collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: BuildCaps = BuildCaps {
        local: true,
        remote: true,
        cloud: true,
    };

    /// A real-shaped `prefs.json` (synthetic values) with `developer` laid over.
    fn prefs(dev: serde_json::Value, top: serde_json::Value) -> Prefs {
        let mut j = serde_json::json!({ "llm_enabled": true, "developer": dev });
        for (k, v) in top.as_object().unwrap() {
            j[k] = v.clone();
        }
        let mut p: Prefs = serde_json::from_value(j).unwrap();
        p.migrate();
        p
    }

    fn server() -> serde_json::Value {
        serde_json::json!({ "host": "homebox", "port": 7313 })
    }

    fn chosen(p: &Prefs) -> Vec<(Function, Engine)> {
        p.developer
            .functions
            .0
            .iter()
            .map(|(f, e)| (*f, *e))
            .collect()
    }

    #[test]
    fn golden_server_first_install_keeps_what_runs_today() {
        let mut p = prefs(
            serde_json::json!({
                "allow_server": true, "allow_client": true,
                "route_order": ["server", "client", "cloud"], "server": server(),
                "cleanup_engines": [
                    {"route": "local", "enabled": true},
                    {"route": "server", "enabled": true},
                    {"route": "cloud", "enabled": false}
                ]
            }),
            serde_json::json!({}),
        );
        assert!(migrate(&mut p, ALL, false));
        use Engine::*;
        use Function::*;
        assert_eq!(
            chosen(&p),
            vec![
                (Speech, Server),
                (Meetings, Server),
                (Cleanup, Device),
                (Commands, Device),
                // D90: this PC last for translation.
                (Translate, Server),
                (Summaries, Device),
            ],
            "Read aloud waits for the server's voices"
        );
        assert!(!migrate(&mut p, ALL, false), "idempotent");
    }

    #[test]
    fn golden_odd_cases() {
        // No server address: speech skips it; AI model off: cleanup skips
        // this PC; everything off for cleanup = no engine.
        let mut p = prefs(
            serde_json::json!({
                "allow_server": true, "allow_client": true,
                "route_order": ["server", "client"],
                "cleanup_engines": [
                    {"route": "local", "enabled": true},
                    {"route": "server", "enabled": false},
                    {"route": "cloud", "enabled": false}
                ],
                "meeting_routes": [{"route": "client", "enabled": false}, {"route": "server", "enabled": false}, {"route": "cloud", "enabled": false}]
            }),
            serde_json::json!({ "llm_enabled": false, "read_aloud_voice": "voice-en-US" }),
        );
        migrate(&mut p, ALL, false);
        let f = &p.developer.functions;
        assert_eq!(f.get(Function::Speech), Some(Engine::Device));
        assert_eq!(f.get(Function::Meetings), None, "every meeting route off");
        assert_eq!(f.get(Function::Cleanup), None, "nothing on and set up");
        assert_eq!(f.get(Function::ReadAloud), Some(Engine::Device));

        // Cloud first but without its key: the next set-up route runs today.
        let mut p = prefs(
            serde_json::json!({
                "allow_server": true, "allow_client": true, "allow_cloud": true,
                "route_order": ["cloud", "client", "server"]
            }),
            serde_json::json!({ "read_aloud_voice": "server:F1" }),
        );
        migrate(&mut p, ALL, false);
        assert_eq!(
            p.developer.functions.get(Function::Speech),
            Some(Engine::Device)
        );
        assert_eq!(
            p.developer.functions.get(Function::ReadAloud),
            Some(Engine::Server)
        );

        // A build without this PC's engine never picks it.
        let mut p = prefs(
            serde_json::json!({ "allow_server": true, "server": server() }),
            serde_json::json!({}),
        );
        let remote = BuildCaps {
            local: false,
            remote: true,
            cloud: false,
        };
        migrate(&mut p, remote, false);
        assert_eq!(
            p.developer.functions.get(Function::Speech),
            Some(Engine::Server)
        );
        assert_eq!(p.developer.functions.get(Function::Commands), None);
    }

    #[test]
    fn the_choice_goes_to_the_router_and_wins() {
        let mut p = prefs(
            serde_json::json!({ "server": server() }),
            serde_json::json!({}),
        );
        migrate(&mut p, ALL, false);
        set(
            &mut p,
            ALL,
            false,
            Function::Speech,
            Engine::Device,
            false,
            1,
        )
        .unwrap();
        let rc = crate::router_adapter::router_config(&p.developer, ALL).unwrap();
        assert_eq!(rc.functions.get(Function::Speech), Some(Engine::Device));
        assert_eq!(p.developer.order()[0], Route::Client, "old list in step");
        // A Developer form save keeps the choices.
        let mut form = DevSettings::default();
        form.keep_cloud(&p.developer);
        assert_eq!(form.functions, p.developer.functions);
    }

    #[test]
    fn set_refuses_what_is_not_set_up_or_consented() {
        let mut p = prefs(serde_json::json!({}), serde_json::json!({}));
        let e = set(
            &mut p,
            ALL,
            false,
            Function::Speech,
            Engine::Server,
            false,
            1,
        )
        .unwrap_err();
        assert!(e.contains("Set up your server"), "{e}");
        let e = set(
            &mut p,
            ALL,
            true,
            Function::Cleanup,
            Engine::OpenRouter,
            false,
            1,
        )
        .unwrap_err();
        assert!(e.contains("Accept sending text"), "{e}");
        assert!(set(
            &mut p,
            ALL,
            false,
            Function::Commands,
            Engine::Server,
            false,
            1
        )
        .is_err());
        assert!(set(
            &mut p,
            ALL,
            true,
            Function::ReadAloud,
            Engine::OpenRouter,
            false,
            1
        )
        .is_err());
        set(
            &mut p,
            ALL,
            true,
            Function::Cleanup,
            Engine::OpenRouter,
            true,
            1,
        )
        .unwrap();
        assert!(p.developer.cloud.openrouter.cleanup.consent_ok());
        assert_eq!(p.developer.cleanup()[0].route, CleanupRoute::Cloud);
    }

    #[test]
    fn one_cloud_provider_moves_the_text_functions_together() {
        let mut p = prefs(
            serde_json::json!({
                "cloud": {"schema": 2, "provider": "custom",
                    "custom_cleanup": {"base_url": "http://aibox:4000/v1", "model": "m1"}}
            }),
            serde_json::json!({}),
        );
        set(
            &mut p,
            ALL,
            true,
            Function::Cleanup,
            Engine::OwnAi,
            false,
            1,
        )
        .unwrap();
        set(
            &mut p,
            ALL,
            true,
            Function::Translate,
            Engine::OwnAi,
            false,
            1,
        )
        .unwrap();
        let note = set(
            &mut p,
            ALL,
            true,
            Function::Summaries,
            Engine::OpenRouter,
            true,
            1,
        )
        .unwrap()
        .unwrap();
        assert!(note.starts_with("AI cleanup, Translate moved"), "{note}");
        assert_eq!(
            p.developer.functions.get(Function::Cleanup),
            Some(Engine::OpenRouter)
        );
    }

    #[test]
    fn setup_moves_a_function_only_when_it_changes_its_list() {
        let mut before = prefs(
            serde_json::json!({ "allow_server": true, "allow_client": true, "route_order": ["server", "client"] }),
            serde_json::json!({}),
        );
        migrate(&mut before, ALL, false);
        assert_eq!(
            before.developer.functions.get(Function::Speech),
            Some(Engine::Device)
        );
        // An address alone: the choice stays, though the old list would now pick the server.
        let mut after = before.clone();
        after.developer.server.host = "homebox".into();
        follow(&before, &mut after, ALL, false);
        assert_eq!(
            after.developer.functions.get(Function::Speech),
            Some(Engine::Device)
        );
        // Setup switches this PC off: speech follows; cleanup is untouched.
        let mut later = after.clone();
        later.developer.allow_client = false;
        follow(&after, &mut later, ALL, false);
        assert_eq!(
            later.developer.functions.get(Function::Speech),
            Some(Engine::Server)
        );
        assert_eq!(
            later.developer.functions.get(Function::Cleanup),
            Some(Engine::Device)
        );
    }

    #[test]
    fn view_lists_built_engines_and_what_is_missing() {
        let p = prefs(serde_json::json!({}), serde_json::json!({}));
        let tiles = view(&p, ALL, false, Engine::Device);
        assert_eq!(tiles.len(), 7);
        let cmd = &tiles[3];
        assert_eq!(cmd.title, "Commands & plugins");
        assert!(cmd.options.iter().all(|o| o.engine != Engine::Server));
        assert_eq!(tiles[0].options[1].missing, Some("Not set up"));
        assert!(tiles[0].automatic);
    }
}
