//! OpenRouter (D18 / D28) and custom cleanup endpoint commands.
//!
//! One page (`crate::openrouter`): key, privacy, speech-to-text, text
//! cleanup, usage. Every edit is validated in `crate::openrouter`, saved to
//! prefs.json and handed to the router at once. The key is only ever in
//! Credential Manager and the router (never returned to the page).

use super::*;

pub(super) use murmur_core::clock::now_unix_ms;

/// Save the OpenRouter part of the settings and apply it. A use that was
/// just switched on refreshes the model catalogue (openrouter-only-cloud.md §2.2 "When").
pub(super) fn save_cloud(
    app: &AppHandle,
    state: &AppState,
    dev: DevSettings,
) -> Result<(), String> {
    let caps = BuildCaps::current();
    let mut prefs = state.prefs.read().unwrap().clone();
    let was = (
        prefs.developer.cloud_effective(caps),
        prefs.developer.cleanup_effective(caps),
    );
    prefs.developer = dev;
    if let Some(r) = state.router.get() {
        r.apply(&prefs.developer)?;
    }
    save_and_put(state, &prefs)?;
    let now = (
        prefs.developer.cloud_effective(caps),
        prefs.developer.cleanup_effective(caps),
    );
    if (now.0 && !was.0) || (now.1 && !was.1) {
        refresh_catalog_in_background(app, false);
    }
    Ok(())
}

pub(super) fn edit_cloud(
    app: &AppHandle,
    state: &AppState,
    f: impl FnOnce(&mut DevSettings) -> Result<(), String>,
) -> Result<crate::openrouter::OrView, String> {
    let mut dev = state.prefs.read().unwrap().developer.clone();
    f(&mut dev)?;
    save_cloud(app, state, dev)?;
    Ok(or_view(state))
}

/// `{source, fetched_at_ms, snapshot_date, models, stt, cleanup}`.
pub(super) fn catalog_status() -> serde_json::Value {
    #[cfg(feature = "cloud")]
    if let Some(s) = murmur_cloud::catalog::default_store() {
        return serde_json::from_str(&s.status_json()).unwrap_or_default();
    }
    serde_json::Value::Null
}

/// The picker row of one model (`None` = not in the catalogue).
pub(super) fn model_row(purpose: &str, id: &str) -> Option<serde_json::Value> {
    #[cfg(feature = "cloud")]
    {
        let store = murmur_cloud::catalog::default_store()?;
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(&store.search_json(purpose, id, r#"{"zdr_only":false}"#)).ok()?;
        rows.into_iter().find(|r| r["id"] == id)
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = (purpose, id);
        None
    }
}

pub(super) fn or_view(state: &AppState) -> crate::openrouter::OrView {
    let dev = state.prefs.read().unwrap().developer.clone();
    let router = state.router.get();
    let or = &dev.cloud.openrouter;
    crate::openrouter::view(
        &dev,
        crate::openrouter::ViewInputs {
            caps: BuildCaps::current(),
            key: credentials::key_state(&*state.creds, credentials::OPENROUTER),
            usage: router.map(|r| r.cloud_usage()).unwrap_or_default(),
            cleanup_status: router
                .map(|r| r.router().cleanup_status())
                .unwrap_or_default(),
            catalog: catalog_status(),
            stt_model_info: model_row("stt", &or.stt.model),
            cleanup_model_info: model_row("cleanup", &or.cleanup.model),
            custom_key: credentials::key_state(&*state.creds, credentials::CUSTOM),
        },
    )
}

/// Blocking (≤ 10 s): refresh the catalogue unless the cache is fresh (or
/// `force`); with a stored key the account's privacy filter applies. Sends
/// no user data. Returns the status, plus `error` (a code) on failure.
pub(super) fn refresh_catalog(router: &RouterAdapter, force: bool) -> serde_json::Value {
    #[cfg(feature = "cloud")]
    {
        let Some(store) = murmur_cloud::catalog::default_store() else {
            return serde_json::json!({"error": "cloud_not_configured"});
        };
        let t0 = Instant::now();
        let err = router
            .router()
            .with_cloud_key(|k| store.refresh(k, force).err());
        let mut v: serde_json::Value =
            serde_json::from_str(&store.status_json()).unwrap_or_default();
        let ms = t0.elapsed().as_millis();
        debug_log::event(
            "cloud_catalog_refresh",
            &format!(
                "source={} models={} ms={ms}{}",
                v["source"].as_str().unwrap_or("?"),
                v["models"],
                err.as_ref()
                    .map(|e| format!(" error={}", e.code()))
                    .unwrap_or_default()
            ),
        );
        if let (Some(e), Some(o)) = (err, v.as_object_mut()) {
            o.insert("error".into(), e.code().into());
        }
        v
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = (router, force);
        serde_json::json!({"error": "cloud_not_configured"})
    }
}

pub(super) fn refresh_catalog_in_background(app: &AppHandle, force: bool) {
    let Some(r) = app.state::<AppState>().router.get().cloned() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("murmur-or-catalog".into())
        .spawn(move || {
            let _ = refresh_catalog(&r, force);
        });
}

#[tauri::command]
pub(super) fn dev_or_get(state: tauri::State<'_, AppState>) -> crate::openrouter::OrView {
    or_view(&state)
}

/// Picker rows from memory / cache / the baked list (never the network).
/// `filters` = `{zdr_only, fast_only, free_only, stt_path}`.
#[tauri::command]
pub(super) fn dev_or_catalog(
    purpose: String,
    query: String,
    filters: serde_json::Value,
) -> serde_json::Value {
    #[cfg(feature = "cloud")]
    if let Some(s) = murmur_cloud::catalog::default_store() {
        return serde_json::from_str(&s.search_json(&purpose, &query, &filters.to_string()))
            .unwrap_or_else(|_| serde_json::json!([]));
    }
    let _ = (purpose, query, filters);
    serde_json::json!([])
}

#[tauri::command]
pub(super) fn dev_or_catalog_status() -> serde_json::Value {
    catalog_status()
}

/// "Refresh models" / the page opening (blocking: off the UI thread).
#[tauri::command]
pub(super) async fn dev_or_refresh_catalog(
    app: AppHandle,
    force: bool,
) -> Result<serde_json::Value, String> {
    let router = app
        .state::<AppState>()
        .router
        .get()
        .cloned()
        .ok_or("router not ready")?;
    tauri::async_runtime::spawn_blocking(move || refresh_catalog(&router, force))
        .await
        .map_err(|e| e.to_string())
}

/// "Check key": `GET /api/v1/key` with the stored key → credit limit,
/// remaining, monthly usage (never the key), or `{error: code}`.
#[tauri::command]
pub(super) async fn dev_or_key_info(app: AppHandle) -> Result<serde_json::Value, String> {
    let router = app
        .state::<AppState>()
        .router
        .get()
        .cloned()
        .ok_or("router not ready")?;
    tauri::async_runtime::spawn_blocking(move || key_info(&router))
        .await
        .map_err(|e| e.to_string())
}

pub(super) fn key_info(router: &RouterAdapter) -> serde_json::Value {
    #[cfg(feature = "cloud")]
    {
        router.router().with_cloud_key(|k| match k {
            None => serde_json::json!({"error": "cloud_not_configured"}),
            Some(k) => match murmur_cloud::keyinfo::fetch(k) {
                Ok(i) => {
                    debug_log::event(
                        "cloud_key_info",
                        &format!(
                            "limit_remaining={:?} usage_monthly={:?}",
                            i.limit_remaining, i.usage_monthly
                        ),
                    );
                    let mut v = serde_json::to_value(&i).unwrap_or_default();
                    if let Some(o) = v.as_object_mut() {
                        o.insert("warn_no_limit".into(), i.warn_no_limit().into());
                    }
                    v
                }
                Err(e) => {
                    debug_log::event("cloud_key_info", &format!("error={}", e.code()));
                    crate::cloud::key_check_error(&e)
                }
            },
        })
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = router;
        serde_json::json!({"error": "cloud_not_configured"})
    }
}

#[tauri::command]
pub(super) fn dev_or_set_model(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    purpose: String,
    model: String,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_model(d, &purpose, &model)
    })
}

#[tauri::command]
pub(super) fn dev_or_set_stt(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: crate::openrouter::SttForm,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_stt(d, &form, now_unix_ms())
    })
}

#[tauri::command]
pub(super) fn dev_or_set_cleanup(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: crate::openrouter::CleanupForm,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_cleanup(d, &form, now_unix_ms())
    })
}

/// D52: the AI server's base URL,
/// model and time limit (D121: the typed address is the consent unless a key is
/// saved for another one). `key`: typed with them in setup, saved for this
/// address in the same go (D250).
#[tauri::command]
pub(super) fn dev_or_set_custom_cleanup(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: crate::openrouter::CustomCleanupForm,
    key: Option<String>,
) -> Result<crate::openrouter::OrView, String> {
    let key = key.as_deref().map(credentials::normalize_key).transpose()?;
    let running = Running::cloud(&app, &state);
    crate::undo::save_ai_server(&running, &form, key.as_deref(), now_unix_ms())
        .map_err(|e| e.line)?;
    Ok(or_view(&state))
}

/// AI cleanup → Advanced → Give up after: both cloud limits, nothing else.
#[tauri::command]
pub(super) fn dev_or_set_cleanup_timeouts(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: crate::openrouter::CleanupTimeoutsForm,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_cleanup_timeouts(d, &form)
    })
}

/// D36: the cleanup order on the AI cleanup page (order + this PC / your
/// server switches; OpenRouter's switch is `dev_or_set_cleanup`'s). In
/// every build: the answer's `cleanup.engines` is what the page shows.
/// D47: the meeting transcription order and its switches. Dictation's
/// router is not touched; the next meeting job builds its engine from it.
#[tauri::command]
pub(super) fn dev_meeting_routes_set(
    state: tauri::State<'_, AppState>,
    routes: Vec<crate::dev_settings::MeetingRoute>,
) -> Result<DevView, String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.developer.set_meeting_order(&routes)?;
    save_and_put(&state, &prefs)?;
    Ok(dev_view(&state))
}

#[tauri::command]
pub(super) fn dev_cleanup_set_engines(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    engines: Vec<crate::dev_settings::CleanupEngine>,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_cleanup_engines(d, &engines)
    })
}

#[tauri::command]
pub(super) fn dev_or_set_privacy(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    zdr: bool,
    data_collection: String,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_privacy(d, zdr, &data_collection)
    })
}

#[tauri::command]
pub(super) fn dev_or_set_budget(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    budget: Option<f64>,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| crate::openrouter::apply_budget(d, budget))
}

/// The one-time migration notice was read.
#[tauri::command]
pub(super) fn dev_or_ack_notice(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<crate::openrouter::OrView, String> {
    if let Some(r) = state.router.get() {
        r.router().ack_cloud_notice();
    }
    edit_cloud(&app, &state, |d| {
        crate::openrouter::ack_notice(d);
        Ok(())
    })
}

/// STT "Test": the bundled 3 s public-domain clip through the saved
/// speech-to-text settings; `key` = an OpenRouter key typed but not saved
/// yet (`None` = the stored one). D85: on the LiteLLM proxy when it is the
/// speech provider, with its saved key. Needs no consent (not the user's
/// audio).
#[tauri::command]
pub(super) async fn dev_or_test_stt(
    app: AppHandle,
    key: Option<String>,
) -> Result<murmur_router::HealthReport, String> {
    let state = app.state::<AppState>();
    let router = state.router.get().cloned().ok_or("router not ready")?;
    let dev = state.prefs.read().unwrap().developer.clone();
    let cloud = dev.cloud.clone();
    let key = match key.as_deref().map(str::trim) {
        Some(k) if !k.is_empty() => Some(murmur_router::SecretString::new(
            credentials::normalize_key(k)?,
        )),
        _ => None,
    };
    // D85: the proxy when Speech runs on it (the OpenRouter key field's
    // text is never sent there).
    let litellm = dev.speech_provider() == murmur_router::CloudProvider::LiteLlm;
    tauri::async_runtime::spawn_blocking(move || {
        if litellm {
            router
                .router()
                .probe_custom_stt(&cloud.custom_cleanup, None)
        } else {
            router.router().probe_cloud(&cloud.openrouter, key)
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Cleanup "Test" result (a fixed sample sentence, never user text).
#[derive(serde::Serialize, Default)]
pub(super) struct CleanupTest {
    ok: bool,
    text: Option<String>,
    error: Option<String>,
    message: Option<String>,
    latency_ms: Option<u32>,
    cost_usd: Option<f64>,
    model: String,
}

/// "Test cleanup" on AI cleanup's cloud engine (D52): OpenRouter with its key,
/// or the custom server with its optional key (only the one saved for it).
/// Never the OpenRouter key on a custom server.
#[tauri::command]
pub(super) async fn dev_or_test_cleanup(app: AppHandle) -> Result<CleanupTest, String> {
    let state = app.state::<AppState>();
    let router = state.router.get().cloned().ok_or("router not ready")?;
    let cloud = state.prefs.read().unwrap().developer.cleanup_cloud();
    if !cloud.provider.is_openrouter() {
        let cc = cloud.custom_cleanup;
        let key = credentials::custom_key_to(&*state.creds, &cc, &cc.base_url);
        return tauri::async_runtime::spawn_blocking(move || test_custom_cleanup(&cc, key))
            .await
            .map_err(|e| e.to_string());
    }
    let cfg = cloud.openrouter;
    tauri::async_runtime::spawn_blocking(move || test_cleanup(&router, &cfg))
        .await
        .map_err(|e| e.to_string())
}

pub(super) fn test_custom_cleanup(
    cc: &murmur_router::cloud::CustomCleanupConfig,
    key: Option<String>,
) -> CleanupTest {
    #[cfg(feature = "cloud")]
    {
        let t = murmur_cloud::custom::test_cleanup(cc, key.map(murmur_router::SecretString::new));
        CleanupTest {
            ok: t.ok,
            text: t.text,
            error: t.error,
            message: t.message,
            latency_ms: t.latency_ms,
            cost_usd: t.cost_usd,
            model: t.model,
        }
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = key;
        CleanupTest {
            error: Some("cloud_not_configured".into()),
            model: cc.model.clone(),
            ..Default::default()
        }
    }
}

pub(super) fn test_cleanup(
    router: &RouterAdapter,
    cfg: &murmur_router::OpenRouterConfig,
) -> CleanupTest {
    let model = cfg.cleanup.model.clone();
    #[cfg(feature = "cloud")]
    {
        use murmur_core::cleanup::Cleaner;
        let Some(key) = router.router().with_cloud_key(|k| k.cloned()) else {
            return CleanupTest {
                error: Some("cloud_not_configured".into()),
                message: Some("save an OpenRouter key first".into()),
                model,
                ..Default::default()
            };
        };
        let c = murmur_cloud::OpenRouterCleaner::new(cfg.into(), key);
        let prompt = murmur_core::cleanup::build_prompt(
            crate::openrouter::CLEANUP_SAMPLE,
            murmur_core::config::CleanupLevel::Light,
            murmur_core::config::Style::default(),
            &murmur_core::config::FieldContext::default(),
            &murmur_core::dictionary::Dictionary::default(),
        );
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_millis(cfg.cleanup.timeout_ms.max(800) * 2);
        let r = c.clean(&prompt, deadline);
        let call = c.last_call().unwrap_or_default();
        let latency_ms = Some(t0.elapsed().as_millis() as u32);
        match r {
            Ok(text) => CleanupTest {
                ok: true,
                text: Some(murmur_core::cleanup::strip_think(&text).trim().into()),
                latency_ms,
                cost_usd: call.cost_usd,
                model,
                ..Default::default()
            },
            Err(e) => CleanupTest {
                error: Some(
                    call.error
                        .map(str::to_string)
                        .unwrap_or_else(|| e.code().to_string()),
                ),
                latency_ms,
                model,
                ..Default::default()
            },
        }
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = router;
        CleanupTest {
            error: Some("cloud_not_configured".into()),
            model,
            ..Default::default()
        }
    }
}

#[tauri::command]
pub(super) fn dev_or_cleanup_status(
    state: tauri::State<'_, AppState>,
) -> murmur_router::CleanupStatus {
    state
        .router
        .get()
        .map(|r| r.router().cleanup_status())
        .unwrap_or_default()
}

/// Save the OpenRouter key: Credential Manager (bound to openrouter.ai),
/// then the router. Never echoed back; the page gets `KeyState` only.
#[tauri::command]
pub(super) fn dev_cloud_set_key(
    state: tauri::State<'_, AppState>,
    key: String,
) -> Result<KeyState, String> {
    let key = credentials::normalize_key(&key)?;
    credentials::store_openrouter_key(&*state.creds, &key)?;
    if let Some(r) = state.router.get() {
        r.load_cloud_keys(&*state.creds);
    }
    let dev = state.prefs.read().unwrap().developer.clone();
    refresh_debug_secrets(&state, &dev);
    Ok(credentials::key_state(
        &*state.creds,
        credentials::OPENROUTER,
    ))
}

#[tauri::command]
pub(super) fn dev_cloud_clear_key(state: tauri::State<'_, AppState>) -> Result<KeyState, String> {
    state.creds.delete(credentials::OPENROUTER)?;
    if let Some(r) = state.router.get() {
        r.router().set_cloud_key(credentials::OPENROUTER, None);
    }
    Ok(credentials::key_state(
        &*state.creds,
        credentials::OPENROUTER,
    ))
}

/// The running app, for [`crate::undo`] and organization setup.
pub(super) struct Running<'a> {
    pub(super) app: &'a AppHandle,
    pub(super) state: &'a AppState,
    /// How the page saves: `save_functions` all of `Prefs`, `save_cloud` only
    /// their developer section.
    pub(super) save: fn(&AppHandle, &AppState, Prefs) -> Result<(), String>,
}

impl<'a> Running<'a> {
    /// Saving as Settings › Engines does.
    pub(super) fn cloud(app: &'a AppHandle, state: &'a AppState) -> Self {
        Self {
            app,
            state,
            save: |app, state, p| save_cloud(app, state, p.developer),
        }
    }
}

impl crate::undo::App for Running<'_> {
    fn prefs(&self) -> Prefs {
        self.state.prefs.read().unwrap().clone()
    }

    fn save(&self, prefs: Prefs) -> Result<(), String> {
        (self.save)(self.app, self.state, prefs)?;
        refresh_debug_secrets(self.state, &self.prefs().developer);
        Ok(())
    }

    fn use_unsaved(&self, dev: &DevSettings) {
        self.state.prefs.write().unwrap().developer = dev.clone();
        if let Some(r) = self.state.router.get() {
            let _ = r.apply(dev); // the save's error is the one to show
        }
        refresh_debug_secrets(self.state, dev);
    }

    fn creds(&self) -> &dyn CredentialStore {
        &*self.state.creds
    }

    fn keys_changed(&self) {
        if let Some(r) = self.state.router.get() {
            r.load_cloud_keys(&*self.state.creds);
        }
        refresh_debug_secrets(self.state, &self.prefs().developer);
    }

    fn appdata(&self) -> Option<String> {
        self.state.appdata.clone()
    }
}

/// D52: save the custom cleanup server's optional key (Credential Manager
/// `murmur/cloud/custom`), then the router. Never echoed back.
#[tauri::command]
pub(super) fn dev_cloud_set_custom_key(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    key: String,
    base_url: String,
) -> Result<KeyState, String> {
    let key = credentials::normalize_key(&key)?;
    // D121: the key goes only to the address it was typed (and tested) with.
    let running = Running::cloud(&app, &state);
    crate::undo::save_ai_key(&running, &base_url, &key, now_unix_ms()).map_err(|e| e.line)?;
    Ok(credentials::key_state(&*state.creds, credentials::CUSTOM))
}

#[tauri::command]
pub(super) fn dev_cloud_clear_custom_key(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<KeyState, String> {
    crate::undo::clear_ai_key(&Running::cloud(&app, &state), now_unix_ms()).map_err(|e| e.line)?;
    Ok(credentials::key_state(&*state.creds, credentials::CUSTOM))
}

/// D52 "Load models" / "Test connection": `GET {base_url}/models` with the
/// typed key, else the saved one if it is for `base_url`
/// ([`credentials::custom_key_for`]), else none. A saved key
/// held back is `{error: "consent_needed"}`, not a keyless call: the page
/// asks for this server's key (D121), it never moves the saved one.
/// `murmur_cloud::custom::models_with_speech_json`: `{models,
/// speech_models}` (D85) or `{error, message}` (a code and a line that
/// never holds the URL or the key).
#[tauri::command]
pub(super) async fn dev_or_custom_models(
    app: AppHandle,
    base_url: String,
    key: Option<String>,
) -> Result<serde_json::Value, String> {
    let state = app.state::<AppState>();
    let typed = key.as_deref().is_some_and(|k| !k.trim().is_empty());
    let cc = state
        .prefs
        .read()
        .unwrap()
        .developer
        .cloud
        .custom_cleanup
        .clone();
    if !typed && credentials::saved_custom_key_withheld(&*state.creds, &cc, &base_url) {
        // Calling without the key would only get a 401 that hides why.
        return Ok(serde_json::json!({
            "error": "consent_needed",
            "message": "the saved key is for another address",
        }));
    }
    let key = credentials::custom_key_for(key.as_deref(), &*state.creds, &cc, &base_url)?;
    tauri::async_runtime::spawn_blocking(move || custom_models(&base_url, key))
        .await
        .map_err(|e| e.to_string())
}

pub(super) fn custom_models(base_url: &str, key: Option<String>) -> serde_json::Value {
    #[cfg(feature = "cloud")]
    {
        let key = key.map(murmur_router::SecretString::new);
        // D85: with the speech models among them.
        murmur_cloud::custom::models_with_speech_json(
            base_url,
            key.as_ref(),
            Duration::from_secs(8),
        )
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = (base_url, key);
        serde_json::json!({"error": "cloud_not_configured", "message": "not in this build"})
    }
}

/// D52: the custom server address as the router normalises it —
/// `{url, host, model_ok}` or `{error: "bad_base_url", message, model_ok}`
/// (same JSON as Android's `nativeCustomCleanupAddress`). The page uses it
/// for the shown URL and the consent-host decision; it never parses URLs.
#[tauri::command]
pub(super) fn dev_custom_cleanup_address(base_url: String, model: String) -> serde_json::Value {
    crate::openrouter::custom_address(&base_url, &model)
}

#[tauri::command]
pub(super) fn dev_cloud_usage(state: tauri::State<'_, AppState>) -> crate::cloud::UsageView {
    or_view(&state).usage
}

#[tauri::command]
pub(super) async fn dev_cloud_reset_usage(
    app: AppHandle,
) -> Result<crate::cloud::UsageView, String> {
    blocking(move || {
        let state = app.state::<AppState>();
        if let Some(r) = state.router.get() {
            r.router().reset_cloud_usage();
            persist_usage(&state, r);
        }
        Ok(or_view(&state).usage)
    })
    .await
}

static USAGE: crate::cloud::UsageSaver = crate::cloud::UsageSaver::new();

/// [`persist_usage`] off this thread: a dictation's text waits for it.
pub(super) fn persist_usage_soon(app: &AppHandle, r: &Arc<RouterAdapter>) {
    if r.cloud_capabilities().cloud && USAGE.ask() {
        let (app, r) = (app.clone(), r.clone());
        std::thread::spawn(move || write_usage(&app.state::<AppState>(), &r));
    }
}

/// Waits for the disk.
pub(super) fn persist_usage(state: &AppState, r: &RouterAdapter) {
    if r.cloud_capabilities().cloud {
        write_usage(state, r);
    }
}

fn write_usage(state: &AppState, r: &RouterAdapter) {
    if let Err(e) = USAGE.save(&state.usage_path, || r.cloud_usage()) {
        eprintln!("[cloud] could not save usage: {e}");
        debug_log::event("cloud", &format!("could not save usage: {e}"));
    }
}
