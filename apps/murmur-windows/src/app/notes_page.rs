//! Scratchpad (notes) commands and the debounced note saver.

use super::*;

pub(super) fn notes_now(state: &AppState) -> u64 {
    state.started.elapsed().as_millis() as u64
}

/// The note's text (an edit not yet written included); `""` if never saved.
#[tauri::command]
pub(super) fn note_load(state: tauri::State<'_, AppState>, id: String) -> Result<String, String> {
    state.notes.load(&id)
}

/// Every change of the editor; written after a pause (`notes::SAVE_DEBOUNCE_MS`).
#[tauri::command]
pub(super) fn note_edit(
    state: tauri::State<'_, AppState>,
    id: String,
    text: String,
) -> Result<(), String> {
    let now = notes_now(&state);
    state.notes.edit(&id, &text, now)
}

/// Write the note now (the page is going away); a note still empty is
/// discarded.
#[tauri::command]
pub(super) async fn note_flush(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let notes = state.notes.clone();
    blocking(move || notes.leave(&id)).await
}

/// The Notes list (content search; pinned first, then newest).
#[tauri::command]
pub(super) async fn note_list(
    state: tauri::State<'_, AppState>,
    query: String,
) -> Result<Vec<notes::NoteMeta>, String> {
    let notes = state.notes.clone();
    blocking(move || notes.list(&query)).await
}

/// A new empty note; returns its id (the page then opens it).
#[tauri::command]
pub(super) fn note_create(state: tauri::State<'_, AppState>) -> Result<String, String> {
    state.notes.create()
}

/// The page asked first (second click on Delete).
#[tauri::command]
pub(super) async fn note_delete(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let notes = state.notes.clone();
    blocking(move || notes.delete(&id)).await
}

#[tauri::command]
pub(super) async fn note_set_pinned(
    state: tauri::State<'_, AppState>,
    id: String,
    pinned: bool,
) -> Result<(), String> {
    let notes = state.notes.clone();
    blocking(move || notes.set_pinned(&id, pinned)).await
}

/// Write the note to Downloads as `<title>.txt` / `.md`; returns the path.
#[tauri::command]
pub(super) async fn note_export(
    state: tauri::State<'_, AppState>,
    id: String,
    ext: String,
) -> Result<String, String> {
    let dir = downloads_dir()?;
    let notes = state.notes.clone();
    blocking(move || {
        notes
            .export(&id, &ext, &dir)
            .map(|p| p.display().to_string())
    })
    .await
}

/// The app window's Scratchpad page: show `id` in the notes window (an
/// unknown id opens an empty editor, as `note=<id>` always has).
#[tauri::command]
pub(super) fn note_open(app: AppHandle, id: String) -> Result<(), String> {
    if !notes::valid_id(&id) {
        return Err(format!("\"{id}\" is not a note id"));
    }
    show_notes_window(&app, format!("note={id}"));
    Ok(())
}

pub(super) fn log_note_writes(results: Vec<(String, Result<(), String>)>) {
    for (id, r) in results {
        if let Err(e) = r {
            eprintln!("[notes] {id}: {e}");
            debug_log::event("notes", &format!("{id}: {e}"));
        }
    }
}

/// Writes debounced note edits (a quarter-second tick is plenty for 750 ms).
pub(super) fn spawn_note_saver(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("murmur-notes".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_millis(250));
            let st = app.state::<AppState>();
            let now = notes_now(&st);
            let done = st.notes.tick(now);
            log_note_writes(done);
        });
    if let Err(e) = spawned {
        eprintln!("[notes] {e}");
    }
}
