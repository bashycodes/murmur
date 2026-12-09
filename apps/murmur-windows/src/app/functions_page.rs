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
/// `consent` = the user said yes to the page's dialog (OpenRouter's
/// consent, or the other functions this moves: `functions::CONFIRM`).
#[tauri::command]
pub(super) fn dev_function_set(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    function: Function,
    engine: Engine,
    consent: bool,
) -> Result<Vec<crate::functions::Tile>, String> {
    let mut p = state.prefs.read().unwrap().clone();
    crate::functions::set(
        &mut p,
        BuildCaps::current(),
        or_key(&state),
        function,
        engine,
        consent,
        now_unix_ms(),
    )?;
    // Saved first: a router that refuses it still starts with it next time.
    // `save_prefs` keeps the stored developer section: store it first.
    let dev = p.developer.clone();
    state.prefs.write().unwrap().developer = dev.clone();
    save_prefs(&app, &state, p)?;
    if let Some(r) = state.router.get() {
        r.apply(&dev)?;
    }
    let saved = state.prefs.read().unwrap().clone();
    ensure_local(&state, &saved);
    Ok(tiles(&state))
}
