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
//! * After the migration the choices are the only source of truth: a
//!   write to the old lists (setup, the Cloud page) never moves one.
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

/// `None` = off.
pub(crate) fn route_of(e: Engine) -> Option<Route> {
    match e {
        Engine::Device => Some(Route::Client),
        Engine::Server => Some(Route::Server),
        Engine::OwnAi | Engine::OpenRouter => Some(Route::Cloud),
        Engine::Off => None,
    }
}

/// `None` = off.
fn cleanup_route_of(e: Engine) -> Option<CleanupRoute> {
    match e {
        Engine::Device => Some(CleanupRoute::Local),
        Engine::Server => Some(CleanupRoute::Server),
        Engine::OwnAi | Engine::OpenRouter => Some(CleanupRoute::Cloud),
        Engine::Off => None,
    }
}

/// D178: `f` is explicitly off (it fails named, never the old lists).
pub fn is_off(dev: &DevSettings, f: Function) -> bool {
    dev.functions.get(f) == Some(Engine::Off)
}

/// Pre-D178 files kept off functions in `functions_off`: they become
/// [`Engine::Off`] in the map (read once, never written again).
pub fn fold_off(dev: &mut DevSettings) -> bool {
    let off = std::mem::take(&mut dev.functions_off);
    for f in &off {
        dev.functions.0.insert(*f, Engine::Off);
    }
    !off.is_empty()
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
            // Not an engine to list: the tile's off state ([`set_off`]).
            Engine::Off => false,
        }
}

/// `e` is set up for `f` (Settings → Engines); `Err` says what is missing.
pub fn ready(dev: &DevSettings, or_key: bool, f: Function, e: Engine) -> Result<(), &'static str> {
    let cc = &dev.cloud.custom_cleanup;
    match e {
        Engine::Device | Engine::Off => Ok(()),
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

/// D173 Read aloud without a choice: a picked server voice, or none with
/// a server set up (its default voice), = your server; else the Speech
/// model = the own AI server, else this PC.
fn read_aloud_today(p: &Prefs) -> Option<Engine> {
    let voice = &p.read_aloud_voice;
    let host = !p.developer.server.host.trim().is_empty();
    Some(if voice.starts_with(crate::tts::SERVER_VOICE) {
        Engine::Server
    } else if !p.read_aloud_server_model.trim().is_empty() {
        Engine::OwnAi
    } else if voice.is_empty() && host {
        Engine::Server
    } else {
        Engine::Device
    })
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
            if !(or_key && dev.cloud.openrouter.cleanup.consent_ok()) {
                if dev.cloud.provider == or {
                    dev.set_cleanup_on(CleanupRoute::Cloud, false);
                }
                if dev.command_route == CommandRoute::OpenRouter {
                    dev.command_route = CommandRoute::Cleanup;
                }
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

/// Fill each function without a choice with the engine it runs on today,
/// or explicit off when nothing runs it: after this every function has a
/// choice. `true` when something was added (the caller saves).
pub fn migrate(p: &mut Prefs, caps: BuildCaps, or_key: bool) -> bool {
    let mut changed = fold_off(&mut p.developer);
    for f in WINDOWS {
        if p.developer.functions.get(f).is_some() {
            continue;
        }
        changed = true;
        let Some(e) = legacy(p, caps, or_key, f) else {
            p.developer.functions.0.insert(f, Engine::Off);
            continue;
        };
        let d = &mut p.developer;
        d.functions.0.insert(f, e);
        // Once: server first used to fall back to this PC.
        if f == Function::Speech
            && e == Engine::Server
            && caps.local
            && d.allow_client
            && d.cloud_notice.is_none()
        {
            d.cloud_notice = Some(SERVER_ONLY_NOTICE.into());
        }
    }
    changed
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
/// move with the one cloud provider (D78), and OpenRouter, need a yes:
/// the error is the prompt to show ([`CONFIRM`] for moves, else
/// OpenRouter's consent); the page calls again with it as `answered`.
pub fn set(
    p: &mut Prefs,
    caps: BuildCaps,
    keys: Keys,
    f: Function,
    e: Engine,
    answered: &str,
    now_ms: u64,
) -> Result<(), String> {
    if e == Engine::Off {
        return set_off(p, f);
    }
    let or_key = keys.openrouter;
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
    // What the user must say yes to: every move, and OpenRouter for this
    // pick (asked on each pick: an older consent never counts).
    let mine = (e == Engine::OpenRouter).then_some((f, e));
    let prompt = if !moves.is_empty() {
        Some(confirm_text(mine.iter().chain(&moves)))
    } else {
        mine.map(|_| {
            let what = if is_speech(f) { "audio" } else { "text" };
            format!("Accept sending {what} to OpenRouter first.")
        })
    };
    // `answered` must be the very prompt shown: if anything changed since,
    // the user is asked again.
    if let Some(prompt) = prompt.filter(|q| q != answered) {
        return Err(prompt);
    }
    accept(dev, mine.into_iter().chain(moves), now_ms);
    // Your own AI server needs no consent (it's yours): implied (D121; a
    // saved key stays bound to its host).
    if e == Engine::OwnAi {
        crate::openrouter::imply_own_server_consent(&mut dev.cloud, now_ms, keys.custom);
    }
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
            let r = route_of(e).expect("not off");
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
            let r = route_of(e).expect("not off");
            let mut list = vec![MeetingRoute {
                route: r,
                enabled: true,
            }];
            list.extend(dev.meeting_order().into_iter().filter(|m| m.route != r));
            dev.meeting_routes = list;
        }
        Function::Cleanup => {
            let r = cleanup_route_of(e).expect("not off");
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

/// `f` is off from now on (setup's "Keep" putting an off back): it fails
/// named and sends nothing anywhere, so it needs no yes.
pub fn set_off(p: &mut Prefs, f: Function) -> Result<(), String> {
    if !WINDOWS.contains(&f) {
        return Err(format!("{} isn't on this PC.", function_name(f)));
    }
    p.developer.functions.0.insert(f, Engine::Off);
    Ok(())
}

/// Settings with every function off (unusable settings at start).
pub fn all_off() -> DevSettings {
    DevSettings {
        functions: murmur_core::engines::Functions(
            WINDOWS.into_iter().map(|f| (f, Engine::Off)).collect(),
        ),
        ..DevSettings::default()
    }
}

/// Which keys are saved in Credential Manager.
#[derive(Debug, Clone, Copy, Default)]
pub struct Keys {
    pub openrouter: bool,
    /// The own AI server's (bound to its host, D121).
    pub custom: bool,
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
    /// The engine it runs on; `None` = off (nothing ran it).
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
            let off = is_off(&p.developer, f);
            let chosen = p.developer.functions.get(f).filter(|_| !off);
            let now = match f {
                _ if off => None,
                Function::ReadAloud => Some(read_aloud_now),
                _ => legacy(p, caps, or_key, f),
            };
            Tile {
                function: f,
                title: function_name(f),
                engine: chosen.or(now),
                automatic: p.developer.functions.get(f).is_none(),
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
                // No voice picked, a server set up: its default voice.
                (ReadAloud, Server),
                (Summaries, Device),
            ]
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
        let off = Some(Engine::Off);
        assert_eq!(f.get(Function::Meetings), off, "every meeting route off");
        assert_eq!(f.get(Function::Cleanup), off, "nothing on and set up");
        // Explicitly off: every function has a choice now.
        for g in [
            Function::Meetings,
            Function::Cleanup,
            Function::Translate,
            Function::Summaries,
        ] {
            assert_eq!(f.get(g), off, "{g:?}");
        }
        assert!(WINDOWS.iter().all(|g| f.get(*g).is_some()));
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

        // Commands set to OpenRouter without its key or consent: it fails
        // today, so the cleanup order's next engine (D28) runs it.
        let mut p = prefs(
            serde_json::json!({ "command_route": "open_router" }),
            serde_json::json!({}),
        );
        migrate(&mut p, ALL, true);
        assert_eq!(
            p.developer.functions.get(Function::Commands),
            Some(Engine::Device)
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
        assert_eq!(
            p.developer.functions.get(Function::Commands),
            Some(Engine::Off)
        );
    }

    const OR_KEY: Keys = Keys {
        openrouter: true,
        custom: false,
    };

    /// A small `set` for the tests (OpenRouter key saved, no own AI key,
    /// time 9); `answered` = the prompt the user said yes to.
    fn pick(p: &mut Prefs, f: Function, e: Engine, answered: &str) -> Result<(), String> {
        set(p, ALL, OR_KEY, f, e, answered, 9)
    }

    /// `pick`, saying yes to whatever it asks.
    fn yes(p: &mut Prefs, f: Function, e: Engine) {
        if let Err(q) = pick(p, f, e, "") {
            pick(p, f, e, &q).unwrap();
        }
    }

    #[test]
    fn the_choice_goes_to_the_router_and_wins() {
        let mut p = prefs(
            serde_json::json!({ "server": server() }),
            serde_json::json!({}),
        );
        migrate(&mut p, ALL, false);
        pick(&mut p, Function::Speech, Engine::Device, "").unwrap();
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
            Keys::default(),
            Function::Speech,
            Engine::Server,
            "",
            1,
        )
        .unwrap_err();
        assert!(e.contains("Set up your server"), "{e}");
        assert!(pick(&mut p, Function::ReadAloud, Engine::OpenRouter, "").is_err());
        let ask = pick(&mut p, Function::Cleanup, Engine::OpenRouter, "").unwrap_err();
        assert_eq!(ask, "Accept sending text to OpenRouter first.");
        pick(&mut p, Function::Cleanup, Engine::OpenRouter, &ask).unwrap();
        assert!(p.developer.cloud.openrouter.cleanup.consent_ok());
        assert_eq!(p.developer.cleanup()[0].route, CleanupRoute::Cloud);
        // A stored consent never counts: each OpenRouter pick asks.
        let e = pick(&mut p, Function::Translate, Engine::OpenRouter, "").unwrap_err();
        assert_eq!(e, ask);
    }

    /// Speech, AI cleanup and Translate on the own AI server.
    fn own_ai() -> Prefs {
        let mut p = prefs(
            serde_json::json!({
                "allow_cloud": true,
                "cloud": {"schema": 2, "provider": "custom",
                    "custom_cleanup": {"base_url": "http://aibox:4000/v1", "model": "m1", "stt_model": "s1"}}
            }),
            serde_json::json!({}),
        );
        for f in [Function::Speech, Function::Cleanup, Function::Translate] {
            pick(&mut p, f, Engine::OwnAi, "").unwrap();
        }
        p
    }

    #[test]
    fn a_pick_that_moves_others_asks_first() {
        let mut p = own_ai();
        assert!(p.developer.cloud.custom_cleanup.stt_consent_ok(), "implied");
        // An old OpenRouter audio consent never lets speech move silently.
        let at = 5;
        p.developer.cloud.openrouter.stt.consent_host =
            murmur_router::cloud::OPENROUTER_HOST.into();
        p.developer.cloud.openrouter.stt.consent_at_ms = at;
        let before = p.clone();
        let ask = pick(&mut p, Function::Cleanup, Engine::OpenRouter, "").unwrap_err();
        assert_eq!(p, before, "nothing changes until confirmed");
        assert_eq!(
            ask,
            "Confirm: AI cleanup runs on OpenRouter; Speech to text runs on OpenRouter; \
             Translate runs on OpenRouter. They share one cloud provider. \
             Your audio will be sent to OpenRouter. Your text will be sent to OpenRouter."
        );
        // A yes to a different list (stale page) is asked again.
        let stale = "Confirm: AI cleanup runs on OpenRouter. They share one cloud provider. \
                     Your text will be sent to OpenRouter.";
        assert_eq!(
            pick(&mut p, Function::Cleanup, Engine::OpenRouter, stale).unwrap_err(),
            ask
        );
        assert_eq!(p, before);
        pick(&mut p, Function::Cleanup, Engine::OpenRouter, &ask).unwrap();
        let d = &p.developer;
        for f in [Function::Speech, Function::Cleanup, Function::Translate] {
            assert_eq!(d.functions.get(f), Some(Engine::OpenRouter), "{f:?}");
        }
        assert!(d.cloud.openrouter.stt.consent_at_ms > at, "asked again");
        assert!(d.cloud.openrouter.cleanup.consent_ok());

        // The reverse: back to the own AI server moves them back, asked
        // too, with nothing sent to OpenRouter.
        let ask = pick(&mut p, Function::Translate, Engine::OwnAi, "").unwrap_err();
        assert_eq!(
            ask,
            "Confirm: Speech to text runs on your own AI server; AI cleanup runs on your own AI server. \
             They share one cloud provider."
        );
        pick(&mut p, Function::Translate, Engine::OwnAi, &ask).unwrap();
        assert_eq!(
            p.developer.functions.get(Function::Speech),
            Some(Engine::OwnAi)
        );
    }

    #[test]
    fn a_cloud_provider_switch_asks_before_moving_functions() {
        let p = own_ai();
        let mut form = crate::openrouter::CustomCleanupForm {
            provider: CloudProvider::OpenRouter,
            base_url: "http://aibox:4000/v1".into(),
            model: "m1".into(),
            timeout_ms: 4000,
            consent: true,
            ..Default::default()
        };
        let mut d = p.developer.clone();
        let ask = crate::openrouter::apply_custom_cleanup(&mut d, &form, 9).unwrap_err();
        assert!(
            ask.starts_with("Confirm: Speech to text runs on OpenRouter"),
            "{ask}"
        );
        assert_eq!(d, p.developer);
        form.confirm = "Confirm: something else".into();
        assert!(crate::openrouter::apply_custom_cleanup(&mut d, &form, 9).is_err());
        form.confirm = ask;
        crate::openrouter::apply_custom_cleanup(&mut d, &form, 9).unwrap();
        assert_eq!(d.functions.get(Function::Cleanup), Some(Engine::OpenRouter));
        assert!(d.cloud.openrouter.stt.consent_ok());
    }

    /// Speech off (no route was on) stays off whatever turns a route on
    /// outside Functions: the Developer form, the speech card's consent
    /// tick, the wizard's cloud step whose pick needs a confirm.
    #[test]
    fn speech_off_gets_no_route_from_anywhere_else() {
        use crate::openrouter::{apply_stt, SttForm};
        let or = murmur_router::cloud::OPENROUTER_HOST;
        let mut p = prefs(
            serde_json::json!({
                "allow_server": false, "allow_client": false, "allow_cloud": false,
                "cloud": {"schema": 2, "provider": "openrouter",
                    "openrouter": {"stt": {"consent_host": or, "consent_at_ms": 5}}}
            }),
            serde_json::json!({}),
        );
        migrate(&mut p, ALL, true);
        assert!(is_off(&p.developer, Function::Speech));
        let no_route = |d: &DevSettings| {
            let j = d.router_config_json(ALL, "");
            assert_eq!(
                (j["allow_server"].as_bool(), j["allow_client"].as_bool()),
                (Some(false), Some(false))
            );
            assert!(j.get("allow_cloud").is_none(), "{j}");
        };
        // 1. Developer → Engines: cloud on and first.
        let mut form = p.developer.clone();
        form.allow_client = true;
        form.allow_cloud = true;
        form.route_order = vec![Route::Cloud, Route::Client];
        form.keep_cloud(&p.developer);
        no_route(&form);
        assert!(!form.allow_client);
        // 2. The speech card's consent tick with "on".
        let mut d = p.developer.clone();
        let on = SttForm {
            allow: true,
            consent: true,
            ..Default::default()
        };
        apply_stt(&mut d, &on, 9).unwrap();
        assert!(!d.allow_cloud);
        no_route(&d);
        // 3. The wizard: the card, then its pick refused (a confirm it never gives).
        let mut q = p.clone();
        q.developer = d;
        assert!(pick(&mut q, Function::Speech, Engine::OpenRouter, "").is_err());
        no_route(&q.developer);
        // Even with the switch set by hand: off means no route.
        let mut hand = q.developer.clone();
        hand.allow_cloud = true;
        hand.allow_client = true;
        no_route(&hand);
    }

    /// D178: a D177 file's `functions_off` becomes `off` in the map, once,
    /// and is never written again.
    #[test]
    fn an_older_files_off_list_is_folded_into_the_map() {
        let mut p = prefs(
            serde_json::json!({ "functions": {"speech": "device"}, "functions_off": ["translate"] }),
            serde_json::json!({}),
        );
        migrate(&mut p, ALL, false);
        assert_eq!(
            p.developer.functions.get(Function::Translate),
            Some(Engine::Off)
        );
        assert!(p.developer.functions_off.is_empty());
        let j = serde_json::to_value(&p.developer).unwrap();
        assert!(j.get("functions_off").is_none(), "{j}");
        assert_eq!(j["functions"]["translate"], "off");
    }

    #[test]
    fn off_can_be_put_back_and_unusable_settings_start_all_off() {
        let mut p = own_ai();
        set_off(&mut p, Function::Speech).unwrap();
        let d = &p.developer;
        assert_eq!(d.functions.get(Function::Speech), Some(Engine::Off));
        let off = all_off();
        let rc = crate::router_adapter::router_config(&off, ALL).unwrap();
        for f in WINDOWS {
            assert!(is_off(&off, f));
            assert_eq!(rc.engine_now(f, true, true), None, "{f:?}");
        }
    }

    /// Translate had nothing to run on: it stays off when AI cleanup moves
    /// to OpenRouter (the router never falls back to the cleanup order).
    #[test]
    fn an_off_function_stays_off_when_cleanup_goes_to_openrouter() {
        let mut p = prefs(
            serde_json::json!({
                "cleanup_engines": [
                    {"route": "local", "enabled": false},
                    {"route": "server", "enabled": false},
                    {"route": "cloud", "enabled": false}
                ]
            }),
            serde_json::json!({ "llm_enabled": false }),
        );
        migrate(&mut p, ALL, true);
        assert!(is_off(&p.developer, Function::Translate));
        yes(&mut p, Function::Cleanup, Engine::OpenRouter);
        let d = &p.developer;
        assert_eq!(d.functions.get(Function::Cleanup), Some(Engine::OpenRouter));
        for f in [Function::Translate, Function::Summaries, Function::Commands] {
            assert_ne!(d.functions.get(f), Some(Engine::OpenRouter), "{f:?}");
        }
        assert_eq!(d.functions.get(Function::Translate), Some(Engine::Off));
        // A pick ends off.
        yes(&mut p, Function::Translate, Engine::Device);
        assert!(!is_off(&p.developer, Function::Translate));
    }

    /// After the migration the choices are the only truth: every writer of
    /// the old lists (setup's steps and "keep old setup", the Cloud page,
    /// the meeting routes, a Developer save) leaves them alone, so nothing
    /// reaches OpenRouter without its own confirm.
    #[test]
    fn old_list_writes_never_move_a_choice() {
        use crate::openrouter::*;
        let mut p = own_ai();
        yes(&mut p, Function::Commands, Engine::Device);
        yes(&mut p, Function::Summaries, Engine::Device);
        let chosen = p.developer.functions.clone();
        let d = &mut p.developer;
        // Setup's cloud step / Cloud page: OpenRouter speech and cleanup on, with their ticks.
        let stt = SttForm {
            allow: true,
            consent: true,
            ..Default::default()
        };
        apply_stt(d, &stt, 9).unwrap();
        let cleanup = CleanupForm {
            allow: true,
            consent: true,
            order: Some(vec![
                CleanupRoute::Cloud,
                CleanupRoute::Local,
                CleanupRoute::Server,
            ]),
            sort: "latency".into(),
            timeout_ms: 2500,
        };
        apply_cleanup(d, &cleanup, 9).unwrap();
        // Setup's server / this PC step: the cleanup order.
        let order: Vec<CleanupEngine> = [
            CleanupRoute::Server,
            CleanupRoute::Local,
            CleanupRoute::Cloud,
        ]
        .map(|route| CleanupEngine {
            route,
            enabled: true,
        })
        .into();
        apply_cleanup_engines(d, &order).unwrap();
        // Meeting routes.
        d.set_meeting_order(&[MeetingRoute {
            route: Route::Client,
            enabled: true,
        }])
        .unwrap();
        // A Developer form save (setup's engine step, "keep old setup").
        let mut form = DevSettings::default();
        form.keep_cloud(d);
        *d = form;
        assert_eq!(d.functions, chosen);
        // "Keep old setup" putting OpenRouter back as the provider: refused
        // until confirmed (setup never confirms it).
        let back = CustomCleanupForm {
            provider: CloudProvider::OpenRouter,
            base_url: "http://aibox:4000/v1".into(),
            model: "m1".into(),
            timeout_ms: 4000,
            consent: true,
            ..Default::default()
        };
        let mut e = d.clone();
        assert!(apply_custom_cleanup(&mut e, &back, 9)
            .unwrap_err()
            .starts_with(CONFIRM));
        assert_eq!(d.functions, chosen);
        let rc = crate::router_adapter::router_config(d, ALL).unwrap();
        for f in WINDOWS {
            assert_ne!(rc.functions.get(f), Some(Engine::OpenRouter), "{f:?}");
        }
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
