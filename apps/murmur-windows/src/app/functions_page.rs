//! Settings → Functions (D177): one engine per function
//! ([`crate::functions`]).

use super::*;
use murmur_core::engines::{Engine, Function};

fn or_key(state: &AppState) -> bool {
    credentials::key_state(&*state.creds, credentials::OPENROUTER).set
}

fn tiles(state: &AppState) -> Vec<crate::functions::Tile> {
    use crate::core_api::CoreApi;
    let p = state.prefs.read().unwrap().clone();
    let server = state
        .router
        .get()
        .map(|r| r.server_voices().names)
        .unwrap_or_default();
    let now = match crate::tts::source(
        None,
        &p.read_aloud_voice,
        &p.read_aloud_server_model,
        &server,
    ) {
        crate::tts::Source::Server(_) => Engine::Server,
        crate::tts::Source::OwnAiServer => Engine::OwnAi,
        crate::tts::Source::System => Engine::Device,
    };
    crate::functions::view(&p, BuildCaps::current(), or_key(state), now)
}

#[tauri::command]
pub(super) fn dev_functions_get(state: tauri::State<'_, AppState>) -> Vec<crate::functions::Tile> {
    tiles(&state)
}

/// The page's dropdown: `function` runs on `engine` from the next use.
/// `answered` = the prompt the user just said yes to (OpenRouter's
/// consent, or the functions this moves: `functions::CONFIRM`); any other
/// prompt now needed comes back as the error.
#[tauri::command]
pub(super) fn dev_function_set(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    function: Function,
    engine: Option<Engine>,
    answered: String,
) -> Result<Vec<crate::functions::Tile>, String> {
    let old = state.prefs.read().unwrap().clone();
    let mut p = old.clone();
    // `None` = off (setup's "Keep").
    let Some(engine) = engine else {
        crate::functions::set_off(&mut p, function)?;
        return save_functions(&app, &state, old, p);
    };
    crate::functions::set(
        &mut p,
        BuildCaps::current(),
        crate::functions::Keys {
            openrouter: or_key(&state),
            custom: credentials::key_state(&*state.creds, credentials::CUSTOM).set,
        },
        function,
        engine,
        &answered,
        now_unix_ms(),
    )?;
    save_functions(&app, &state, old, p)
}

/// Saves `p` (from `old`) and applies it now: the router, This PC's AI model.
pub(super) fn save_functions(
    app: &AppHandle,
    state: &AppState,
    old: Prefs,
    p: Prefs,
) -> Result<Vec<crate::functions::Tile>, String> {
    // Saved first: a router that refuses it still starts with it next time.
    // `save_prefs` keeps the stored developer section: store it first.
    let dev = p.developer.clone();
    state.prefs.write().unwrap().developer = dev.clone();
    save_prefs(app, state, p)?;
    if let Some(r) = state.router.get() {
        r.apply(&dev)?;
    }
    let saved = state.prefs.read().unwrap().clone();
    // This PC's AI model follows the functions on it, now (`save_prefs`
    // compared against the developer section already stored).
    if let Some(core) = state.core.get() {
        if crate::core_adapter::needs_llm_reload(&old, &saved) {
            core.load_llm(LlmSpec::from_prefs(&saved, state.appdata.as_deref()));
        }
    }
    ensure_local(state, &saved);
    Ok(tiles(state))
}
