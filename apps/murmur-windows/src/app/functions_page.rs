//! Settings → Functions (D177): one engine per function
//! ([`crate::functions`]).

use super::*;
use murmur_core::engines::{Engine, Function};

#[derive(serde::Serialize)]
pub(super) struct FunctionsSet {
    tiles: Vec<crate::functions::Tile>,
    /// Other functions moved with the cloud provider.
    note: Option<String>,
}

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
/// `consent` = the user just accepted OpenRouter's dialog.
#[tauri::command]
pub(super) fn dev_function_set(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    function: Function,
    engine: Engine,
    consent: bool,
) -> Result<FunctionsSet, String> {
    let mut p = state.prefs.read().unwrap().clone();
    let note = crate::functions::set(
        &mut p,
        BuildCaps::current(),
        or_key(&state),
        function,
        engine,
        consent,
        now_unix_ms(),
    )?;
    if let Some(r) = state.router.get() {
        r.apply(&p.developer)?;
    }
    // `save_prefs` keeps the stored developer section: store it first.
    state.prefs.write().unwrap().developer = p.developer.clone();
    save_prefs(&app, &state, p)?;
    let saved = state.prefs.read().unwrap().clone();
    ensure_local(&state, &saved);
    Ok(FunctionsSet {
        tiles: tiles(&state),
        note,
    })
}
