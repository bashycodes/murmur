//! The server's team dictionary: cache, refresh and edits.

use super::*;

pub(super) fn team_cache(app: &AppHandle) -> (DevSettings, PathBuf) {
    let state = app.state::<AppState>();
    let dev = state.prefs.read().unwrap().developer.clone();
    (dev, crate::team_dictionary::cache_path(&state.path))
}

/// Use `view`'s list for dictation from now on, unless the saved server
/// or key changed since it was fetched (`team_dictionary::apply`). Under
/// the prefs write lock; every other prefs write goes through
/// [`save_and_put`], which keeps the team list, so neither loses the other.
pub(super) fn apply_team(app: &AppHandle, view: &crate::team_dictionary::TeamView) {
    let state = app.state::<AppState>();
    let mut p = state.prefs.write().unwrap();
    crate::team_dictionary::apply(&mut p, view);
}

/// Held from saving prefs.json until what is in it is in use: a
/// [`save_current`] in between would write the old settings back.
static SAVING: Mutex<()> = Mutex::new(());

/// Save `prefs`, then put them in use, keeping the team dictionary in place (it is the server's, applied only by [`apply_team`]): a
/// read-clone-modify-write never rolls back a list applied meanwhile.
pub(super) fn save_and_put(state: &AppState, prefs: &Prefs) -> Result<(), String> {
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    let mut prefs = prefs.clone();
    let mut g = state.prefs.write().unwrap();
    prefs.team_dictionary = std::mem::take(&mut g.team_dictionary);
    *g = prefs;
    Ok(())
}

/// Save the settings in use.
pub(super) fn save_current(state: &AppState) -> Result<(), String> {
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let prefs = state.prefs.read().unwrap().clone();
    prefs.save(&state.path).map_err(|e| e.to_string())
}

/// Fetch the saved server's team dictionary (blocking, off the UI thread)
/// and use it. App start, a saved server change and Settings opening
/// (`team_dictionary_refresh`) call it.
pub(super) fn refresh_team_in_background(
    app: &AppHandle,
) -> tauri::async_runtime::JoinHandle<crate::team_dictionary::TeamView> {
    let app = app.clone();
    let (dev, cache) = team_cache(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let v = crate::team_dictionary::refresh(&dev, &cache);
        apply_team(&app, &v);
        v
    })
}

/// [`refresh_team_in_background`] without waiting for it (app start, a
/// saved server change): the task runs on, its handle is not needed.
pub(super) fn start_team_refresh(app: &AppHandle) {
    std::mem::drop(refresh_team_in_background(app));
}

/// Settings opened, or the Dictionary page: the team list, fetched again
/// when it changed on the server (the cached copy when offline).
#[tauri::command]
pub(super) async fn team_dictionary_refresh(app: AppHandle) -> crate::team_dictionary::TeamView {
    refresh_team_in_background(&app).await.unwrap_or_default()
}

/// Users & keys (admin key): add an entry or replace the one with that word.
#[tauri::command]
pub(super) async fn team_dictionary_add(
    app: AppHandle,
    word: String,
    replacement: String,
) -> Result<crate::team_dictionary::TeamView, String> {
    let (dev, cache) = team_cache(&app);
    let v = tauri::async_runtime::spawn_blocking(move || {
        crate::team_dictionary::add(&dev, &cache, &word, &replacement)
    })
    .await
    .map_err(|e| e.to_string())??;
    apply_team(&app, &v);
    Ok(v)
}

/// Users & keys (admin key): remove the entry with that word.
#[tauri::command]
pub(super) async fn team_dictionary_remove(
    app: AppHandle,
    word: String,
) -> Result<crate::team_dictionary::TeamView, String> {
    let (dev, cache) = team_cache(&app);
    let v = tauri::async_runtime::spawn_blocking(move || {
        crate::team_dictionary::remove(&dev, &cache, &word)
    })
    .await
    .map_err(|e| e.to_string())??;
    apply_team(&app, &v);
    Ok(v)
}
