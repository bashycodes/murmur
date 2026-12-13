//! Style per app, dictionary suggestions, import and export.

use super::*;

/// Recent apps + the built-in exe → group mapping (Writing style table).
#[tauri::command]
pub(super) fn app_style_choices(state: tauri::State<'_, AppState>) -> recent_apps::StyleChoices {
    recent_apps::style_choices(&state.recent_apps.lock().unwrap().data)
}

#[tauri::command]
pub(super) fn recent_apps_clear(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mut r = state.recent_apps.lock().unwrap();
    r.data.clear();
    r.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub(super) fn suggestions_list(state: tauri::State<'_, AppState>) -> Vec<sugg::Suggestion> {
    state.suggestions.lock().unwrap().data.pending.clone()
}

/// Explicit accept: the only way a learned word reaches the dictionary.
#[tauri::command]
pub(super) fn suggestion_accept(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    word: String,
    as_replacement: bool,
) -> Result<Prefs, String> {
    let entry = state
        .suggestions
        .lock()
        .unwrap()
        .data
        .accept(&word, as_replacement)
        .ok_or("suggestion not found")?;
    let mut prefs = state.prefs.read().unwrap().clone();
    let merged = crate::dictionary::merge(&prefs.dictionary, vec![entry]);
    prefs.dictionary = merged.entries;
    set_prefs(app, state.clone(), prefs)?;
    Ok(state.prefs.read().unwrap().clone())
}

#[tauri::command]
pub(super) fn suggestion_dismiss(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    word: String,
) -> Result<(), String> {
    let pending = {
        let mut s = state.suggestions.lock().unwrap();
        s.data.dismiss(&word);
        s.save().map_err(|e| e.to_string())?;
        s.data.pending.len()
    };
    show_suggestion_count(&app, pending);
    Ok(())
}

#[tauri::command]
pub(super) fn suggestions_dismiss_many(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    words: Vec<String>,
) -> Result<(), String> {
    let pending = {
        let mut s = state.suggestions.lock().unwrap();
        for w in &words {
            s.data.dismiss(w);
        }
        s.save().map_err(|e| e.to_string())?;
        s.data.pending.len()
    };
    show_suggestion_count(&app, pending);
    Ok(())
}

/// Parse an exchange file the UI read and merge it into `entries` (not
/// saved until the user presses Save).
#[tauri::command]
pub(super) fn dictionary_import(
    entries: Vec<crate::prefs::DictEntry>,
    json: String,
    replace: bool,
) -> Result<crate::dictionary::MergeReport, String> {
    crate::dictionary::import(&entries, &json, replace)
}

/// `%USERPROFILE%\Downloads` (else Documents, else the profile folder).
pub(super) fn downloads_dir() -> Result<PathBuf, String> {
    let base = std::env::var("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default();
    [base.join("Downloads"), base.join("Documents"), base]
        .into_iter()
        .find(|d| d.is_dir())
        .ok_or_else(|| "no Downloads folder".to_string())
}

/// Write the exchange JSON to the Downloads folder; returns the path.
#[tauri::command]
pub(super) fn dictionary_export(entries: Vec<crate::prefs::DictEntry>) -> Result<String, String> {
    let dir = downloads_dir()?;
    let path = dir.join("murmur-dictionary.json");
    std::fs::write(&path, crate::dictionary::export(&entries)).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub(super) fn dictionary_export_text(entries: Vec<crate::prefs::DictEntry>) -> String {
    crate::dictionary::export(&entries)
}
