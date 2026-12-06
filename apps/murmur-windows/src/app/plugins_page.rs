//! Transforms and plugins (voice actions) pages: reset, Try and Test.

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
