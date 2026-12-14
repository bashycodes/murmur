//! Settings › Apps (D201): the Local API's switch, port and keys. The
//! listener itself is `local_api::http` (feature `local-api`); a build
//! without it shows the page with the switch unavailable.

use super::*;
use crate::local_api::{self, KeyView};

#[derive(serde::Serialize)]
pub(super) struct ApiView {
    /// This build has the listener.
    available: bool,
    on: bool,
    port: u16,
    keys: Vec<KeyView>,
}

#[derive(serde::Serialize)]
pub(super) struct CreatedApiKey {
    key: KeyView,
    /// Shown once; never stored.
    secret: String,
}

fn view(state: &AppState) -> ApiView {
    let p = state.prefs.read().unwrap().local_api.clone();
    ApiView {
        available: cfg!(feature = "local-api"),
        on: p.on,
        port: p.port,
        keys: state.api_keys.lock().unwrap().views(),
    }
}

/// Listen when the saved switch says so (app start; the router and the
/// controller's dictating flag exist by then).
#[cfg(feature = "local-api")]
pub(super) fn start_local_api(app: &AppHandle, dictating: Arc<std::sync::atomic::AtomicBool>) {
    let state = app.state::<AppState>();
    let Some(router) = state.router.get().cloned() else {
        return;
    };
    let control = local_api::http::Control::new(
        Arc::new(local_api::http::Shared {
            core: router,
            prefs: state.prefs.clone(),
            keys: state.api_keys.clone(),
            dictating,
        }),
        local_api::discovery_path(state.appdata.as_deref()),
    );
    if let Err(e) = control.apply() {
        debug_log::event("local_api", &e);
    }
    let _ = state.local_api.set(control);
}

#[cfg(feature = "local-api")]
fn apply(state: &AppState) -> Result<(), String> {
    state
        .local_api
        .get()
        .ok_or("The app is still starting. Try again in a moment.")?
        .apply()
}

#[cfg(not(feature = "local-api"))]
fn apply(state: &AppState) -> Result<(), String> {
    if state.prefs.read().unwrap().local_api.on {
        return Err("This build has no local API".into());
    }
    Ok(())
}

fn save_api(state: &AppState, api: local_api::ApiPrefs) -> Result<(), String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.local_api = api;
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    put_prefs(state, prefs);
    Ok(())
}

#[tauri::command]
pub(super) fn local_api_get(state: tauri::State<'_, AppState>) -> ApiView {
    view(&state)
}

/// The switch or the port changed: save, then start, move or stop the
/// listener. A port that is taken turns the switch back off.
#[tauri::command]
pub(super) fn local_api_set(
    state: tauri::State<'_, AppState>,
    on: bool,
    port: u16,
) -> Result<ApiView, String> {
    if !local_api::valid_port(port) {
        return Err("Pick a port from 1024 to 65535".into());
    }
    save_api(&state, local_api::ApiPrefs { on, port })?;
    if let Err(e) = apply(&state) {
        save_api(&state, local_api::ApiPrefs { on: false, port })?;
        let _ = apply(&state);
        return Err(e);
    }
    Ok(view(&state))
}

#[tauri::command]
pub(super) fn local_api_create_key(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<CreatedApiKey, String> {
    let (key, secret) = state
        .api_keys
        .lock()
        .unwrap()
        .create(&name, history::now_ms())?;
    Ok(CreatedApiKey { key, secret })
}

#[tauri::command]
pub(super) fn local_api_remove_key(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<ApiView, String> {
    state.api_keys.lock().unwrap().remove(&id)?;
    Ok(view(&state))
}
