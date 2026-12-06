//! D39 Users & keys: the saved server's admin API.

use super::*;

/// D39 Users & keys: run `f` on the saved server's admin client, off the
/// UI thread (each call is one HTTP request).
pub(super) async fn with_admin<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(&dyn crate::server_admin::AdminApi) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let dev = app
        .state::<AppState>()
        .prefs
        .read()
        .unwrap()
        .developer
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        let api = crate::server_admin::for_settings(&dev)?;
        f(&*api)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whether the saved token is an admin key (shows "Users & keys").
#[tauri::command]
pub(super) async fn admin_status(app: AppHandle) -> crate::server_admin::AdminStatus {
    let dev = app
        .state::<AppState>()
        .prefs
        .read()
        .unwrap()
        .developer
        .clone();
    tauri::async_runtime::spawn_blocking(move || crate::server_admin::status(&dev))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub(super) async fn admin_list_keys(
    app: AppHandle,
) -> Result<murmur_protocol::admin::KeyList, String> {
    with_admin(&app, |a| a.list()).await
}

/// The answer carries the new key's secret: shown once by the page, never
/// logged or stored here.
#[tauri::command]
pub(super) async fn admin_create_key(
    app: AppHandle,
    name: String,
    admin: bool,
) -> Result<murmur_protocol::admin::CreatedKey, String> {
    with_admin(&app, move |a| a.create(&name, admin)).await
}

#[tauri::command]
pub(super) async fn admin_revoke_key(
    app: AppHandle,
    id: String,
) -> Result<murmur_protocol::admin::RevokedKey, String> {
    with_admin(&app, move |a| a.revoke(&id)).await
}
