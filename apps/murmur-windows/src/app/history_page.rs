//! History and Insights pages.

use super::*;

pub(super) fn history_db(state: &AppState) -> Result<&Arc<Mutex<History>>, String> {
    state
        .history
        .as_ref()
        .ok_or_else(|| "history is unavailable (see the log)".to_string())
}

#[tauri::command]
pub(super) fn history_list(
    state: tauri::State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<history::Item>, String> {
    let retention = state.prefs.read().unwrap().retention;
    let h = history_db(&state)?.lock().unwrap();
    let rows = h
        .list(&query, limit.unwrap_or(200), retention, history::now_ms())
        .map_err(|e| e.to_string())?;
    rows.into_iter()
        .map(|e| h.item(e).map_err(|e| e.to_string()))
        .collect()
}

/// Re-transcribe row `id`'s kept recording with today's settings (never
/// pastes). Returns at once; `history:retry` {id, error} reports the end.
#[tauri::command]
pub(super) fn history_retry(state: tauri::State<'_, AppState>, id: i64) -> Result<(), String> {
    let has = history_db(&state)?
        .lock()
        .unwrap()
        .has_audio(id)
        .map_err(|e| e.to_string())?;
    if !has {
        return Err(crate::controller::RETRY_GONE.into());
    }
    let tx = state.input.get().ok_or("dictation is not running yet")?;
    tx.send(Input::Retry { row: id })
        .map_err(|_| "dictation is not running".to_string())
}

#[tauri::command]
pub(super) fn history_delete(state: tauri::State<'_, AppState>, id: i64) -> Result<bool, String> {
    history_db(&state)?
        .lock()
        .unwrap()
        .delete(id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(super) fn history_clear(state: tauri::State<'_, AppState>) -> Result<usize, String> {
    history_db(&state)?
        .lock()
        .unwrap()
        .clear()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(super) fn insights_get(state: tauri::State<'_, AppState>) -> insights::View {
    let today = insights::local_date(history::now_ms());
    let own = std::env::current_exe()
        .ok()
        .map(|p| crate::context::exe_name(&p.to_string_lossy()));
    state.insights.lock().unwrap().view(today, own.as_deref())
}

/// Clear every count (History is untouched and is not re-added).
#[tauri::command]
pub(super) async fn insights_reset(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let store = state.insights.clone();
    store.lock().unwrap().reset();
    blocking(move || InsightsStore::save_shared(&store).map_err(|e| e.to_string())).await
}

/// Row text: the raw ASR text ("undo AI edit") or what was inserted.
pub(super) fn history_text(state: &AppState, id: i64, raw: bool) -> Result<String, String> {
    let e = history_db(state)?
        .lock()
        .unwrap()
        .get(id)
        .map_err(|e| e.to_string())?
        .ok_or("that transcript is gone")?;
    let t = if raw {
        e.raw.clone()
    } else {
        e.best_text().to_string()
    };
    Ok(paste::plain_text(&t))
}

#[tauri::command]
pub(super) fn history_copy(
    state: tauri::State<'_, AppState>,
    id: i64,
    raw: bool,
) -> Result<(), String> {
    paste::win::copy_text(&history_text(&state, id, raw)?)
}

#[tauri::command]
pub(super) fn clipboard_copy(text: String) -> Result<(), String> {
    paste::win::copy_text(&text)
}
