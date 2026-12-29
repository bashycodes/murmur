//! The plugins (voice actions) page: templates, Preview and Test, and
//! the plugins file's Export / Import (D155).

use super::*;

/// A gallery card's starter script: copied to `%APPDATA%\Murmur\actions`
/// once (never overwritten); its full path for the editor.
#[tauri::command]
pub(super) fn voice_action_template(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<String, String> {
    let dir = crate::action_templates::dir(state.appdata.as_deref());
    crate::action_templates::install(&dir, &name).map(|p| p.display().to_string())
}

/// D197: a plugin secret's state (`TICKTICK_TOKEN`, …) for its field.
#[tauri::command]
pub(super) fn plugin_secret_state(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<KeyState, String> {
    credentials::plugin_secret_state(&*state.creds, &name)
}

/// D197: save plugin secret `name` in Credential Manager (never echoed
/// back, never in prefs or the plugins file); `""` deletes it.
#[tauri::command]
pub(super) fn plugin_secret_set(
    state: tauri::State<'_, AppState>,
    name: String,
    value: String,
) -> Result<KeyState, String> {
    let k = credentials::set_plugin_secret(&*state.creds, &name, &value)?;
    let dev = state.prefs.read().unwrap().developer.clone();
    refresh_debug_secrets(&state, &dev);
    Ok(k)
}

/// D256: whether plugin `id` has a key for the webhook at `url` (masked).
#[tauri::command]
pub(super) fn webhook_key_state(
    state: tauri::State<'_, AppState>,
    id: String,
    url: String,
) -> KeyState {
    credentials::webhook_key_state(&*state.creds, &id, &url)
}

/// D256: save plugin `id`'s webhook key for `url` in Credential Manager (never
/// echoed back, never in prefs or the plugins file).
#[tauri::command]
pub(super) fn webhook_key_set(
    state: tauri::State<'_, AppState>,
    id: String,
    url: String,
    value: String,
) -> Result<KeyState, String> {
    let k = credentials::set_webhook_key(&*state.creds, &id, &url, &value)?;
    let dev = state.prefs.read().unwrap().developer.clone();
    refresh_debug_secrets(&state, &dev);
    Ok(k)
}

/// D256: the plugins whose webhook has no key for its address (their names).
#[tauri::command]
pub(super) fn webhook_keys_missing(state: tauri::State<'_, AppState>) -> Vec<String> {
    let plugins = state.prefs.read().unwrap().voice_actions.clone();
    credentials::missing_webhook_keys(&*state.creds, &plugins)
}

/// The voice action editor's AI step "Preview": the fields `prompt` reads
/// out of `text` typed in the page, on the route a dictation would use.
/// Nothing is sent or recorded. A non-JSON answer is shown as it came.
#[tauri::command]
pub(super) async fn voice_action_try(
    app: AppHandle,
    prompt: String,
    fields: Vec<murmur_core::actions::Field>,
    text: String,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    crate::voice_actions::check_try(&prompt, &fields, &text)?;
    let state = app.state::<AppState>();
    let router = state.router.get().cloned().ok_or("AI is not ready yet")?;
    tauri::async_runtime::spawn_blocking(move || {
        use crate::core_api::CoreApi;
        router
            .interpret(
                &prompt,
                &fields,
                &text,
                murmur_core::actions::interpret_timeout(text.chars().count()),
                &std::sync::Arc::default(),
            )
            .map_err(|e| {
                let m = crate::openrouter::windows_destination_names(e.to_string());
                match e {
                    murmur_core::actions::InterpretError::NotJson { raw } => {
                        format!("{m}. It answered: {raw}")
                    }
                    _ => m,
                }
            })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The plugin editor's Test run: run `action`, the draft as the editor
/// has it, saved or not (D139), on typed `text` (no speech-to-text or
/// cleanup), or retry its step `step` on `text`; `dry_run` stops before
/// the sinks. Returns at once; `voice-action:steps` {id, steps, retry}
/// reports the steps.
#[tauri::command]
pub(super) fn voice_action_test(
    state: tauri::State<'_, AppState>,
    action: murmur_core::actions::Action,
    text: String,
    dry_run: bool,
    step: Option<String>,
    key: Option<String>,
) -> Result<(), String> {
    // D217: a meeting plugin runs on a made-up meeting, not typed text.
    let typed = action.trigger != murmur_core::actions::Trigger::MeetingEnd;
    if typed && text.trim().is_empty() {
        return Err("Type some sample text".into());
    }
    let tx = state.input.get().ok_or("dictation is not running yet")?;
    tx.send(Input::ActionTest {
        action: Box::new(action),
        text,
        dry_run,
        step,
        key: key.map(credentials::TypedKey),
    })
    .map_err(|_| "dictation is not running".to_string())
}

fn plugins_filter() -> Vec<crate::shell::PickFilter> {
    vec![crate::shell::PickFilter {
        name: "Murmur plugins".into(),
        pattern: "*.json".into(),
    }]
}

/// "Export…": the Save As dialog at `name`, then the plugins file. The
/// path written, or `None` when cancelled.
#[tauri::command]
pub(super) async fn plugins_export(app: AppHandle, name: String) -> Result<Option<String>, String> {
    if name.contains(['\\', '/', ':']) || name.chars().count() > 120 {
        return Err("bad file name".into());
    }
    let req = crate::shell::PickRequest::new(
        crate::shell::PickKind::File,
        Some("Export plugins".into()),
        Some(plugins_filter()),
    )?;
    let owner = app
        .get_webview_window(SETTINGS)
        .and_then(|w| hwnd_of(&w))
        .map_or(0, |h| h.0 as isize);
    let path =
        tauri::async_runtime::spawn_blocking(move || crate::shell::save_as(owner, req, name))
            .await
            .map_err(|e| e.to_string())??;
    if let Some(p) = &path {
        // What is saved now, not when the dialog opened.
        let text = murmur_core::plugins_file::export(
            &app.state::<AppState>().prefs.read().unwrap().voice_actions,
        );
        std::fs::write(p, text).map_err(|e| format!("Couldn't save the file: {e}"))?;
    }
    Ok(path)
}

/// The plugins in the file at `path` (picked with `pick_path`), refused
/// when too large, not a plugins file or newer.
fn read_plugins_file(path: &str) -> Result<murmur_core::actions::VoiceActions, String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| {
            f.take(murmur_core::plugins_file::MAX_BYTES as u64 + 1)
                .read_to_string(&mut text)
        })
        .map_err(|e| format!("Couldn't read the file: {e}"))?;
    murmur_core::plugins_file::read(&text)
}

/// "Import…" step 1: the preview rows of the file at `path` against the
/// saved plugins (`Prefs::import_rows`). Nothing changes.
#[tauri::command]
pub(super) fn plugins_import_preview(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Vec<serde_json::Value>, String> {
    let incoming = read_plugins_file(&path)?;
    let prefs = state.prefs.read().unwrap();
    Ok(prefs.import_rows(&incoming))
}

/// "Import…" step 2: merge the file by `choices` (file id → choice; missing
/// = the preview's default) and save. Returns the saved prefs for the page
/// to adopt.
#[tauri::command]
pub(super) fn plugins_import(
    app: AppHandle,
    path: String,
    choices: std::collections::BTreeMap<String, murmur_core::plugins_file::Choice>,
) -> Result<Prefs, String> {
    let incoming = read_plugins_file(&path)?;
    let state = app.state::<AppState>();
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.import_plugins(&incoming, &choices)?;
    save_prefs(&app, &state, prefs)?;
    let saved = state.prefs.read().unwrap().clone();
    Ok(saved)
}

/// The server's plugins (D224) as preview rows (`Prefs::server_rows`): the
/// last good copy, asking the server first with `fetch`. None = no server,
/// or one without plugins.
#[tauri::command]
pub(super) async fn server_plugins(
    app: AppHandle,
    fetch: bool,
) -> Result<Vec<serde_json::Value>, String> {
    let state = app.state::<AppState>();
    let dev = state.prefs.read().unwrap().developer.clone();
    let cache = crate::server_plugins::cache_path(&state.path);
    let load = move || crate::server_plugins::load(&dev, &cache, fetch);
    let catalogue = tauri::async_runtime::spawn_blocking(load)
        .await
        .map_err(|e| e.to_string())?;
    let rows = state.prefs.read().unwrap().server_rows(&catalogue);
    Ok(rows)
}

/// Add or update the `plugin` of a `server_plugins` row, as the page showed
/// it. Returns the saved prefs for the page to adopt.
#[tauri::command]
pub(super) fn server_plugin_add(
    app: AppHandle,
    plugin: murmur_core::actions::Action,
    choice: murmur_core::plugins_file::Choice,
) -> Result<Prefs, String> {
    let state = app.state::<AppState>();
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.add_from_server(plugin, choice)?;
    save_prefs(&app, &state, prefs)?;
    let saved = state.prefs.read().unwrap().clone();
    Ok(saved)
}
