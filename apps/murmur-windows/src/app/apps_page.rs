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

/// Listen when the saved switch says so (app start; the router exists by
/// then). Each job runs on its own router and on-device slot built from the
/// dictation's settings (as meetings do, D44): the dictation router holds
/// one session, so sharing it could hand the user's speech to the caller.
#[cfg(feature = "local-api")]
pub(super) fn start_local_api(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(main) = state.router.get().cloned() else {
        return;
    };
    let p = state.prefs.clone();
    let appdata = state.appdata.clone();
    let creds = state.creds.clone();
    let h = app.clone();
    let engine: local_api::http::EngineFactory = Arc::new(move || {
        let prefs = p.read().unwrap().clone();
        let ad = appdata.as_deref();
        let caps = BuildCaps::current();
        let slot = caps.local.then(MurmurCoreAdapter::new);
        // One monthly counter with dictation: the budget is checked per
        // request against, and the job's spend added to, the same total.
        let r = RouterAdapter::sharing_usage(
            router_adapter::router_config(&prefs.developer, caps)?,
            slot.clone(),
            router_adapter::remote_factory(),
            Some(main.router().cloud_usage_handle()),
        );
        r.set_off(&prefs.developer);
        // Saved like a dictation's spend (the shared counter, to disk).
        let (h, m) = (h.clone(), main.clone());
        r.on_route(move |last| {
            if last.engine.as_deref() == Some("cloud")
                || last.llm_engine.as_deref() == Some("cloud")
            {
                persist_usage(&h.state::<AppState>(), &m);
            }
        });
        r.load_cloud_keys(&*creds);
        if let Some(s) = &slot {
            let lang = LanguageSpec::from_prefs(&prefs, ad);
            if want_local(&prefs) {
                s.load_now(&ModelSpec::from_prefs(&prefs, ad));
                s.load_language_now(lang);
                r.refresh_local();
            } else {
                r.set_on_demand_with(on_demand_spec(&prefs, ad), lang);
            }
            s.load_llm_now(LlmSpec::from_prefs(&prefs, ad));
        }
        Ok(r as Arc<dyn crate::core_api::CoreApi>)
    });
    let control = local_api::http::Control::new(
        Arc::new(local_api::http::Shared {
            engine,
            prefs: state.prefs.clone(),
            keys: state.api_keys.clone(),
            dictating: state.dictating.get().cloned().unwrap_or_default(),
            dictate: dictate_door(&state),
            realtime: Default::default(),
        }),
        local_api::discovery_path(state.appdata.as_deref()),
    );
    if let Err(e) = control.apply() {
        debug_log::event("local_api", &e);
    }
    let _ = state.local_api.set(control);
}

/// D205: an app's dictate request goes to the dictation controller, which
/// runs it as a hands-free dictation and answers instead of pasting.
#[cfg(feature = "local-api")]
fn dictate_door(state: &AppState) -> local_api::http::Dictate {
    let tx = state.input.get().cloned();
    Arc::new(move |call| {
        if let Some(tx) = &tx {
            let _ = tx.send(Input::ApiDictate(call));
        }
    })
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
pub(super) async fn local_api_create_key(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<CreatedApiKey, String> {
    let keys = state.api_keys.clone();
    blocking(move || {
        let (key, secret) =
            local_api::KeyStore::change(&keys, |k| k.create(&name, history::now_ms()))?;
        Ok(CreatedApiKey { key, secret })
    })
    .await
}

#[tauri::command]
pub(super) async fn local_api_remove_key(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<ApiView, String> {
    let keys = state.api_keys.clone();
    blocking(move || local_api::KeyStore::change(&keys, |k| k.remove(&id))).await?;
    Ok(view(&state))
}
