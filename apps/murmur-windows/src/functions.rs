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
//!   functions on the other cloud engine with it, only once the user
//!   confirms each move ([`moves`], [`CONFIRM`]).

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

pub(crate) fn route_of(e: Engine) -> Route {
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
            // OpenRouter without its key or text consent fails today: the
            // old list skips to its next entry (`first_cleaner` can't see
            // either).
            let or = CloudProvider::OpenRouter;
            if dev.cloud.provider == or && !(or_key && dev.cloud.openrouter.cleanup.consent_ok()) {
                dev.set_cleanup_on(CleanupRoute::Cloud, false);
            }
            let rc: RouterConfig = serde_json::from_value(dev.router_config_json(caps, "")).ok()?;
            rc.engine_now(f, caps.local && p.llm_enabled, true)
        }
    }
}

/// Shown once after the migration to server-first users.
pub const SERVER_ONLY_NOTICE: &str =
    "Speech to text now runs on your server only: when it's down, \
     this PC no longer takes over. Change it under Settings → Functions.";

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
            // Once: server first used to fall back to this PC.
            let d = &mut p.developer;
            if f == Function::Speech
                && e == Engine::Server
                && caps.local
                && d.allow_client
                && d.cloud_notice.is_none()
            {
                d.cloud_notice = Some(SERVER_ONLY_NOTICE.into());
            }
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

/// The page's write: `f` runs on `e` from now on. Other functions that
/// move with the one cloud provider (D78) need `consent`, else a
/// [`CONFIRM`] error names them; so does OpenRouter without its consent
/// (`consent` = the user just said yes to sending audio or text there).
pub fn set(
    p: &mut Prefs,
    caps: BuildCaps,
    or_key: bool,
    f: Function,
    e: Engine,
    consent: bool,
    now_ms: u64,
) -> Result<(), String> {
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
    let own_ok = if is_speech(f) {
        dev.cloud.openrouter.stt.consent_ok()
    } else {
        dev.cloud.openrouter.cleanup.consent_ok()
    };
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
    follow_provider(dev);
    let moves = moves(&p.developer, dev, Some(f));
    if !moves.is_empty() && !consent {
        let mine = (e == Engine::OpenRouter && !own_ok).then_some((f, e));
        return Err(confirm_text(mine.iter().chain(&moves)));
    }
    if e == Engine::OpenRouter && !own_ok && !consent {
        let what = if is_speech(f) { "audio" } else { "text" };
        return Err(format!("Accept sending {what} to OpenRouter first."));
    }
    // The user said yes to all of it: OpenRouter's consent for each
    // function now on it (asked again for a move), and the own AI server
    // needs none (it's yours), so its audio consent is implied.
    accept(
        dev,
        std::iter::once((f, e)).filter(|_| consent).chain(moves),
        now_ms,
    );
    let cc = &mut dev.cloud.custom_cleanup;
    if WINDOWS
        .iter()
        .any(|g| is_speech(*g) && dev.functions.get(*g) == Some(Engine::OwnAi))
        && !cc.stt_consent_ok()
    {
        cc.stt_consent_host = cc.host();
        cc.stt_consent_at_ms = now_ms.max(1);
    }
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
    Ok(())
}

/// Starts an error that asks the user to confirm moving other functions;
/// the page asks once, then calls again with `consent`.
pub const CONFIRM: &str = "Confirm: ";

/// The functions whose engine `next` changed from `before` (`skip`, the one
/// being picked, left out).
pub fn moves(
    before: &DevSettings,
    next: &DevSettings,
    skip: Option<Function>,
) -> Vec<(Function, Engine)> {
    next.functions
        .0
        .iter()
        .filter(|(g, x)| Some(**g) != skip && before.functions.get(**g) != Some(**x))
        .map(|(g, x)| (*g, *x))
        .collect()
}

/// The [`CONFIRM`] error for `moves`: each function and where it goes, and
/// what OpenRouter would receive.
pub fn confirm_text<'a>(moves: impl IntoIterator<Item = &'a (Function, Engine)>) -> String {
    let moves: Vec<_> = moves.into_iter().collect();
    let list: Vec<String> = moves
        .iter()
        .map(|(g, x)| format!("{} runs on {}", function_name(*g), x.name("this PC")))
        .collect();
    let mut s = format!(
        "{CONFIRM}{}. They share one cloud provider.",
        list.join("; ")
    );
    let or = |speech: bool| {
        moves
            .iter()
            .any(|(g, x)| *x == Engine::OpenRouter && is_speech(*g) == speech)
    };
    if or(true) {
        s += " Your audio will be sent to OpenRouter.";
    }
    if or(false) {
        s += " Your text will be sent to OpenRouter.";
    }
    s
}

/// The user confirmed `moves`: OpenRouter's consent for audio or text for
/// each that lands on it.
pub fn accept(
    dev: &mut DevSettings,
    moves: impl IntoIterator<Item = (Function, Engine)>,
    now_ms: u64,
) {
    let or = &mut dev.cloud.openrouter;
    let host = murmur_router::cloud::OPENROUTER_HOST;
    for (g, _) in moves.into_iter().filter(|m| m.1 == Engine::OpenRouter) {
        if is_speech(g) {
            or.stt.consent_host = host.into();
            or.stt.consent_at_ms = now_ms.max(1);
        } else {
            or.cleanup.consent_host = host.into();
            or.cleanup.consent_at_ms = now_ms.max(1);
        }
    }
}

/// This PC's AI model loads only when a text function runs on
/// it (no choice yet = before the migration: the old switch decides).
pub fn uses_device_ai(dev: &DevSettings) -> bool {
    dev.functions.is_empty()
        || [
            Function::Cleanup,
            Function::Commands,
            Function::Translate,
            Function::Summaries,
        ]
        .iter()
        .any(|f| dev.functions.get(*f) == Some(Engine::Device))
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
        assert_eq!(
            p.developer.cloud_notice.as_deref(),
            Some(SERVER_ONLY_NOTICE)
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

        // OpenRouter first for cleanup without its key (or its consent):
        // cleanup runs on the next engine today, so it migrates there.
        let mut p = prefs(
            serde_json::json!({
                "allow_server": true, "server": server(),
                "cleanup_engines": [
                    {"route": "cloud", "enabled": true},
                    {"route": "server", "enabled": true},
                    {"route": "local", "enabled": true}
                ]
            }),
            serde_json::json!({}),
        );
        let mut q = p.clone();
        migrate(&mut p, ALL, false);
        assert_eq!(
            p.developer.functions.get(Function::Cleanup),
            Some(Engine::Server)
        );
        migrate(&mut q, ALL, true);
        assert_eq!(
            q.developer.functions.get(Function::Cleanup),
            Some(Engine::Server),
            "no consent"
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

    /// A small `set` for the tests (key saved, time 9).
    fn pick(p: &mut Prefs, f: Function, e: Engine, consent: bool) -> Result<(), String> {
        set(p, ALL, true, f, e, consent, 9)
    }

    #[test]
    fn a_pick_that_moves_others_asks_first() {
        // Speech and AI cleanup on the own AI server (no consent: it's yours).
        let mut p = prefs(
            serde_json::json!({
                "allow_cloud": true,
                "cloud": {"schema": 2, "provider": "custom",
                    "custom_cleanup": {"base_url": "http://aibox:4000/v1", "model": "m1", "stt_model": "s1"}}
            }),
            serde_json::json!({}),
        );
        pick(&mut p, Function::Speech, Engine::OwnAi, false).unwrap();
        assert!(p.developer.cloud.custom_cleanup.stt_consent_ok(), "implied");
        pick(&mut p, Function::Cleanup, Engine::OwnAi, false).unwrap();
        pick(&mut p, Function::Translate, Engine::OwnAi, false).unwrap();
        // An old OpenRouter audio consent never lets speech move silently.
        let at = 5;
        p.developer.cloud.openrouter.stt.consent_host =
            murmur_router::cloud::OPENROUTER_HOST.into();
        p.developer.cloud.openrouter.stt.consent_at_ms = at;
        let before = p.clone();
        let e = pick(&mut p, Function::Cleanup, Engine::OpenRouter, false).unwrap_err();
        assert_eq!(p, before, "nothing changes until confirmed");
        assert_eq!(
            e,
            "Confirm: AI cleanup runs on OpenRouter; Speech to text runs on OpenRouter; \
             Translate runs on OpenRouter. They share one cloud provider. \
             Your audio will be sent to OpenRouter. Your text will be sent to OpenRouter."
        );
        pick(&mut p, Function::Cleanup, Engine::OpenRouter, true).unwrap();
        let d = &p.developer;
        for f in [Function::Speech, Function::Cleanup, Function::Translate] {
            assert_eq!(d.functions.get(f), Some(Engine::OpenRouter), "{f:?}");
        }
        assert!(d.cloud.openrouter.stt.consent_at_ms > at, "asked again");
        assert!(d.cloud.openrouter.cleanup.consent_ok());

        // The reverse: back to the own AI server moves them back, asked
        // too, with nothing sent to OpenRouter.
        let e = pick(&mut p, Function::Translate, Engine::OwnAi, false).unwrap_err();
        assert_eq!(
            e,
            "Confirm: Speech to text runs on your own AI server; AI cleanup runs on your own AI server. \
             They share one cloud provider."
        );
        pick(&mut p, Function::Translate, Engine::OwnAi, true).unwrap();
        assert_eq!(
            p.developer.functions.get(Function::Speech),
            Some(Engine::OwnAi)
        );
    }

    #[test]
    fn a_cloud_provider_switch_asks_before_moving_functions() {
        let mut p = prefs(
            serde_json::json!({
                "cloud": {"schema": 2, "provider": "custom",
                    "custom_cleanup": {"base_url": "http://aibox:4000/v1", "model": "m1"}}
            }),
            serde_json::json!({}),
        );
        pick(&mut p, Function::Cleanup, Engine::OwnAi, false).unwrap();
        let mut form = crate::openrouter::CustomCleanupForm {
            provider: CloudProvider::OpenRouter,
            base_url: "http://aibox:4000/v1".into(),
            model: "m1".into(),
            timeout_ms: 4000,
            consent: true,
            ..Default::default()
        };
        let mut d = p.developer.clone();
        let e = crate::openrouter::apply_custom_cleanup(&mut d, &form, 9).unwrap_err();
        assert!(
            e.starts_with("Confirm: AI cleanup runs on OpenRouter"),
            "{e}"
        );
        assert_eq!(d, p.developer);
        form.confirm = true;
        crate::openrouter::apply_custom_cleanup(&mut d, &form, 9).unwrap();
        assert_eq!(d.functions.get(Function::Cleanup), Some(Engine::OpenRouter));
        assert!(d.cloud.openrouter.cleanup.consent_ok());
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
