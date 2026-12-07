//! Transforms and plugins (voice actions) pages: reset, Try and Test, and
//! the plugins file's Export / Import (D155).

use super::*;

/// "Reset to defaults": the built-in transforms come back, custom ones
/// stay. Returns the saved prefs for the page to adopt.
#[tauri::command]
pub(super) fn transforms_reset(state: tauri::State<'_, AppState>) -> Result<Prefs, String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.transforms.reset_builtins();
    prefs.validate()?;
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    if let Some(h) = state.hook.lock().unwrap().as_ref() {
        h.set_bindings(prefs.hotkey_bindings());
    }
    put_prefs(&state, prefs.clone());
    Ok(prefs)
}

/// "Try on sample text": run transform `id` on `text` typed in the page, with the
/// same route and privacy gate as a selection (the text is the user's,
/// like a selection). Nothing is pasted or recorded.
#[tauri::command]
pub(super) async fn transform_try(
    app: AppHandle,
    id: String,
    text: String,
) -> Result<String, String> {
    let state = app.state::<AppState>();
    let instruction = state
        .prefs
        .read()
        .unwrap()
        .transforms
        .find(&id)
        .map(|i| i.transform.instruction.clone())
        .ok_or("that transform no longer exists")?;
    let router = state.router.get().cloned().ok_or("AI is not ready yet")?;
    tauri::async_runtime::spawn_blocking(move || {
        use crate::core_api::CoreApi;
        router.transform(
            &instruction,
            &text,
            murmur_core::transform::Source::Selection,
            murmur_core::transform::SELECTION_TIMEOUT,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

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
                murmur_core::actions::INTERPRET_TIMEOUT,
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
) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("Type some sample text".into());
    }
    let tx = state.input.get().ok_or("dictation is not running yet")?;
    tx.send(Input::ActionTest {
        action: Box::new(action),
        text,
        dry_run,
        step,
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
/// saved plugins, each with `note` (`Prefs::import_notes`); a plugin that
/// can't be imported offers only Skip. Nothing changes.
#[tauri::command]
pub(super) fn plugins_import_preview(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Vec<serde_json::Value>, String> {
    use murmur_core::plugins_file::{preview, Choice};
    let incoming = read_plugins_file(&path)?;
    let prefs = state.prefs.read().unwrap();
    let notes = prefs.import_notes(&incoming);
    Ok(preview(&prefs.voice_actions, &incoming)
        .into_iter()
        .zip(notes)
        .map(|(mut r, note)| {
            if note.starts_with("Can't import") {
                (r.choice, r.choices) = (Choice::Skip, vec![Choice::Skip]);
            }
            let mut v = serde_json::to_value(r).unwrap_or_default();
            v["note"] = note.into();
            v
        })
        .collect())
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
