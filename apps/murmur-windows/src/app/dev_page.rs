//! Developer pages: engines and server settings, debug log, setup's
//! server snapshot, connection and session tests.

use super::*;

/// Load the on-device models? Only when the build has them, the client
/// route is allowed, and it may be needed soon: always when it is primary,
/// and as a warm fallback behind the server unless `keep_local_warm` is off.
pub(super) fn want_local(prefs: &Prefs) -> bool {
    let caps = BuildCaps::current();
    let d = &prefs.developer;
    let (srv, cli) = d.effective(caps);
    cli && (d.keep_local_warm || !srv || d.prefer() == crate::dev_settings::Route::Client)
}

/// D24 never-fail fallback: the model the router loads on demand when the
/// client route is allowed but not kept warm (`keep_local_warm` off), so an
/// unreachable server never fails a dictation. `None` when the slot is
/// loaded at startup anyway, or the client route is off.
pub(super) fn on_demand_spec(prefs: &Prefs, appdata: Option<&str>) -> Option<ModelSpec> {
    let (_, cli) = prefs.developer.effective(BuildCaps::current());
    (cli && !want_local(prefs)).then(|| ModelSpec::from_prefs(prefs, appdata))
}

pub(super) fn sync_on_demand(state: &AppState, prefs: &Prefs) {
    if let Some(r) = state.router.get() {
        let ad = state.appdata.as_deref();
        r.set_on_demand_with(
            on_demand_spec(prefs, ad),
            LanguageSpec::from_prefs(prefs, ad),
        );
    }
}

/// Load local models now if the settings want them and nothing is loaded
/// (e.g. Allow client was just turned on). Never reloads a loaded model.
pub(super) fn ensure_local(state: &AppState, prefs: &Prefs) {
    let Some(core) = state.core.get() else { return };
    if !want_local(prefs) {
        return;
    }
    let ad = state.appdata.as_deref();
    // A slot that never started a load is `Idle`.
    if matches!(core.status(), ModelStatus::Idle { .. }) {
        core.load(ModelSpec::from_prefs(prefs, ad));
        core.load_language(LanguageSpec::from_prefs(prefs, ad));
        core.load_llm(LlmSpec::from_prefs(prefs, ad));
    }
}

#[derive(serde::Serialize)]
pub(super) struct DevCheck {
    errors: Vec<FieldError>,
    warnings: Vec<String>,
}

pub(super) fn dev_check(
    form: &DevForm,
    saved: &DevSettings,
    creds: &dyn CredentialStore,
) -> DevCheck {
    let caps = BuildCaps::current();
    match form.validate(caps) {
        Ok((s, token)) => {
            let mut s2 = s.clone();
            s2.keep_cloud(saved);
            s2.token_dpapi = if token.is_empty() {
                String::new()
            } else {
                "set".into()
            };
            // The router's own validation must agree (it is the gate).
            let errors = match router_adapter::server_config(&s, &token) {
                Ok(_) => Vec::new(),
                Err(m) => vec![FieldError {
                    field: "host",
                    message: m,
                }],
            };
            let mut warnings = s2.warnings(caps);
            warnings.extend(s2.cloud_warnings(
                caps,
                credentials::key_state(creds, credentials::OPENROUTER).set,
            ));
            DevCheck { errors, warnings }
        }
        Err(errors) => DevCheck {
            errors,
            warnings: Vec::new(),
        },
    }
}

#[derive(serde::Serialize)]
pub(super) struct DevView {
    form: DevForm,
    caps: BuildCaps,
    capabilities: murmur_router::Capabilities,
    /// D26: product version (`0.2.0`), commit (`abc1234[-dirty]`), both (`0.2.0+abc1234`).
    version: &'static str,
    build: &'static str,
    full: &'static str,
    check: DevCheck,
    route: Option<RouteView>,
    /// D47: the meeting transcription order (setup's; D177 Functions decides).
    meetings: MeetingOrderView,
}

#[derive(serde::Serialize)]
pub(super) struct MeetingOrderView {
    routes: Vec<crate::dev_settings::MeetingRoute>,
    /// Never edited: the list is dictation's order and switches.
    follows_dictation: bool,
}

pub(super) fn dev_view(state: &AppState) -> DevView {
    let caps = BuildCaps::current();
    let dev = state.prefs.read().unwrap().developer.clone();
    // S18: the decrypted token never goes to the webview.
    let form = DevForm::for_page(&dev);
    let router = state.router.get();
    DevView {
        check: dev_check(&form.with_token(&dev), &dev, &*state.creds),
        form,
        caps,
        capabilities: router
            .map(|r| r.router().capabilities())
            .unwrap_or_else(|| murmur_router::Capabilities {
                local: caps.local,
                remote: caps.remote,
                asr_engines: Vec::new(),
                llm: false,
                proto: 0,
                core_version: String::new(),
            }),
        version: murmur_build_info::VERSION,
        build: murmur_build_info::BUILD,
        full: murmur_build_info::FULL,
        route: router.map(|r| r.route_view()),
        meetings: MeetingOrderView {
            routes: dev.meeting_order(),
            follows_dictation: dev.meeting_follows_dictation(),
        },
    }
}

/// Save developer settings: validate → DPAPI the token → prefs.json →
/// `router.update_config` (next session) → probe in the background.
/// The OpenRouter settings are not part of the form: they are kept as
/// stored (the OpenRouter page saves them with [`save_cloud`]).
pub(super) fn save_dev(
    app: &AppHandle,
    state: &AppState,
    mut dev: DevSettings,
) -> Result<(), String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    // Its own toggle (debug_log_set) owns it; a form save keeps it.
    dev.debug_log = prefs.developer.debug_log;
    dev.keep_cloud(&prefs.developer);
    prefs.developer = dev;
    if let Some(r) = state.router.get() {
        r.apply(&prefs.developer)?;
    }
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    ensure_local(state, &prefs);
    sync_on_demand(state, &prefs);
    refresh_debug_secrets(state, &prefs.developer);
    put_prefs(state, prefs);
    probe_in_background(app);
    // Another server (or none) has another team dictionary.
    start_team_refresh(app);
    Ok(())
}

/// The server token and the OpenRouter key, so the debug log can scrub
/// them out of any error text (memory only).
pub(super) fn refresh_debug_secrets(state: &AppState, dev: &DevSettings) {
    let mut secrets = vec![dev.token()];
    if let Some(k) = credentials::openrouter_key(&*state.creds) {
        secrets.push(k);
    }
    if let Some(k) = credentials::custom_key(&*state.creds) {
        secrets.push(k);
    }
    secrets.extend(credentials::plugin_secrets(&*state.creds));
    secrets.retain(|s| !s.is_empty());
    state.debug.set_secrets(secrets);
}

#[derive(serde::Serialize)]
pub(super) struct DebugLogView {
    enabled: bool,
    /// Lines in `dictations.jsonl` (`None` = unreadable).
    count: Option<usize>,
    path: String,
    stats: debug_log::Stats,
}

pub(super) fn debug_view(state: &AppState) -> DebugLogView {
    DebugLogView {
        enabled: state.debug.is_enabled(),
        count: state.debug.count(),
        path: state.debug_path.display().to_string(),
        stats: state.debug.stats(),
    }
}

#[tauri::command]
pub(super) fn debug_log_status(state: tauri::State<'_, AppState>) -> DebugLogView {
    debug_view(&state)
}

/// The Developer toggle: saved at once (prefs.json `developer.debug_log`).
#[tauri::command]
pub(super) fn debug_log_set(
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<DebugLogView, String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.developer.debug_log = enabled;
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    put_prefs(&state, prefs);
    state.debug.set_enabled(enabled);
    Ok(debug_view(&state))
}

#[tauri::command]
pub(super) fn debug_log_clear(state: tauri::State<'_, AppState>) -> Result<DebugLogView, String> {
    state.debug.clear()?;
    Ok(debug_view(&state))
}

#[tauri::command]
pub(super) fn debug_log_open_folder(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let dir = state
        .debug_path
        .parent()
        .ok_or("no log folder")?
        .to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::process::Command::new("explorer.exe")
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Refresh "Server info" and the Read aloud voices (D141) off the UI
/// thread when a server is configured.
pub(super) fn probe_in_background(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(r) = state.router.get().cloned() else {
        return;
    };
    let dev = state.prefs.read().unwrap().developer.clone();
    if !dev.should_probe_server(BuildCaps::current()) {
        let _ = app.emit_to(SETTINGS, "dev:route", r.route_view());
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("murmur-probe".into())
        .spawn(move || {
            let report = r.router().probe_server();
            if !report.ok {
                debug_log::event(
                    "server",
                    &format!(
                        "probe {}: {} {}",
                        report.server.as_deref().unwrap_or("?"),
                        report.error.as_deref().unwrap_or("failed"),
                        report.message.as_deref().unwrap_or("")
                    ),
                );
            }
            let _ = app.emit_to(SETTINGS, "dev:route", r.route_view());
        });
}

#[tauri::command]
pub(super) fn dev_get(state: tauri::State<'_, AppState>) -> DevView {
    dev_view(&state)
}

#[tauri::command]
pub(super) fn dev_validate(state: tauri::State<'_, AppState>, form: DevForm) -> DevCheck {
    let saved = state.prefs.read().unwrap().developer.clone();
    dev_check(&form.with_token(&saved), &saved, &*state.creds)
}

#[tauri::command]
pub(super) fn dev_set(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: DevForm,
) -> Result<DevView, Vec<FieldError>> {
    let saved = state.prefs.read().unwrap().developer.clone();
    let (mut dev, token) = form.with_token(&saved).validate(BuildCaps::current())?;
    let as_error = |m: String| {
        vec![FieldError {
            field: "host",
            message: m,
        }]
    };
    router_adapter::server_config(&dev, &token).map_err(as_error)?;
    dev.token_dpapi = crate::secrets::protect(&token).map_err(|m| {
        vec![FieldError {
            field: "token",
            message: m,
        }]
    })?;
    save_dev(&app, &state, dev).map_err(as_error)?;
    Ok(dev_view(&state))
}

/// Setup re-run (D95, D253): remember the saved Murmur server (address and
/// token) and AI server (address, key, models). An error = nothing is
/// remembered, an earlier run's servers neither.
#[tauri::command]
pub(super) fn setup_server_snapshot(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    let mut kept = state.setup_server.lock().unwrap();
    *kept = None;
    let ai = AiServerSnapshot::of(&Running::cloud(&app, &state))?;
    let server = ServerSnapshot::of(&state.prefs.read().unwrap().developer);
    *kept = Some((server, ai));
    Ok(())
}

/// What [`setup_server_snapshot`] remembered.
fn setup_servers(state: &AppState) -> Result<(ServerSnapshot, AiServerSnapshot), String> {
    let kept = state.setup_server.lock().unwrap().clone();
    kept.ok_or("Nothing to put back: setup was not opened again.".into())
}

/// Setup re-run "Keep my old setup" (D253): the AI server remembered by
/// [`setup_server_snapshot`], all of it or none. The key never goes to the page.
#[tauri::command]
pub(super) fn setup_ai_server_restore(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<crate::openrouter::OrView, String> {
    let (_, ai) = setup_servers(&state)?;
    ai.restore(&Running::cloud(&app, &state))
        .map_err(|e| e.line)?;
    Ok(or_view(&state))
}

/// Setup re-run "Keep my old setup" (D95): save the server remembered by
/// [`setup_server_snapshot`] again. The token is never sent to the page.
#[tauri::command]
pub(super) fn setup_server_restore(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<DevView, String> {
    let (snap, _) = setup_servers(&state)?;
    let dev = snap.restore(&state.prefs.read().unwrap().developer);
    save_dev(&app, &state, dev)?;
    Ok(dev_view(&state))
}

/// Probe the form's (unsaved) server; blocking, so async = off the UI thread.
#[tauri::command]
pub(super) async fn dev_test_connection(
    app: AppHandle,
    form: DevForm,
) -> Result<murmur_router::HealthReport, String> {
    let saved = app
        .state::<AppState>()
        .prefs
        .read()
        .unwrap()
        .developer
        .clone();
    let (dev, token) = form
        .with_token(&saved)
        .validate(BuildCaps::current())
        .map_err(|e| {
            e.into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
    let server = router_adapter::server_config(&dev, &token)?;
    let state = app.state::<AppState>();
    let router = state.router.get().cloned().ok_or("router not ready")?;
    tauri::async_runtime::spawn_blocking(move || router.router().probe_config(&server))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(super) async fn dev_test_session(app: AppHandle) -> Result<SessionTest, String> {
    let state = app.state::<AppState>();
    if state
        .dictating
        .get()
        .is_some_and(|d| d.load(std::sync::atomic::Ordering::Relaxed))
    {
        return Err("a dictation is running".into());
    }
    let router = state.router.get().cloned().ok_or("router not ready")?;
    let cfg = state.prefs.read().unwrap().session_config();
    let r = tauri::async_runtime::spawn_blocking(move || router.test_session(cfg))
        .await
        .map_err(|e| e.to_string())?;
    if let Some(router) = state.router.get() {
        let _ = app.emit_to(SETTINGS, "dev:route", router.route_view());
    }
    Ok(r)
}

/// D75: can a dictation start now, and if not why (setup's last step).
/// Probes a configured server, so off the UI thread.
#[tauri::command]
pub(super) async fn setup_readiness(app: AppHandle) -> Result<Readiness, String> {
    let router = app
        .state::<AppState>()
        .router
        .get()
        .cloned()
        .ok_or("The app is still starting. Wait a moment and try again.")?;
    tauri::async_runtime::spawn_blocking(move || router.readiness())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(super) fn dev_route_status(state: tauri::State<'_, AppState>) -> Option<RouteView> {
    state.router.get().map(|r| r.route_view())
}
