//! App updates (D232): the running app around [`crate::updates`], and the
//! sidebar card's commands.

use super::*;
use crate::updates::{Busy, Host, Updates, View};

struct Running(AppHandle);

impl Host for Running {
    fn server(&self) -> Option<murmur_router::ServerConfig> {
        configured_server(&self.0.state::<AppState>())
    }

    fn busy(&self) -> Option<Busy> {
        let st = self.0.state::<AppState>();
        let dictating = st.dictating.get();
        if dictating.is_some_and(|d| d.load(std::sync::atomic::Ordering::SeqCst)) {
            return Some(Busy::Dictation);
        }
        if self.0.state::<Restore>().working.on() {
            return Some(Busy::Backup);
        }
        st.meetings.get()?.busy().then_some(Busy::Meeting)
    }

    fn show(&self, v: &View) {
        let _ = self.0.emit_to(SETTINGS, "update:changed", v);
    }

    fn notes(&self) -> Arc<AutoSave> {
        self.0.state::<AppState>().notes.clone()
    }

    fn run(&self, installer: &std::path::Path) -> Result<(), String> {
        let st = self.0.state::<AppState>();
        // The installer may end this process before it exits.
        st.finish_saves();
        crate::updates::start_installer(installer)?;
        st.keep_dictation();
        self.0.exit(0);
        Ok(())
    }
}

/// Look for updates while the app runs. Not in a build without the release
/// key, and only where our installer put the app (its uninstaller is next to
/// the exe): over an MSI or a copied folder it would add a second Murmur.
pub(super) fn start_updates(app: &AppHandle) {
    let ours = std::env::current_exe().is_ok_and(|e| e.with_file_name("uninstall.exe").exists());
    let key = murmur_remote::updates::UpdateKey::built_in().filter(|_| ours);
    let dir = notes::app_dir(app.state::<AppState>().appdata.as_deref()).join("updates");
    let host = Arc::new(Running(app.clone()));
    let now = murmur_build_info::VERSION;
    let Some(u) = Updates::new(host, key, now, dir, Duration::from_secs(1)) else {
        return;
    };
    let u = Arc::new(u);
    app.manage(u.clone());
    std::thread::spawn(move || u.keep_checking());
}

/// The card's state; `null` in a build without updates.
#[tauri::command]
pub(super) fn update_state(app: AppHandle) -> Option<View> {
    Some(app.try_state::<Arc<Updates>>()?.view())
}

/// The click. What becomes of it shows as `update:changed`.
#[tauri::command]
pub(super) fn update_install(app: AppHandle) {
    if let Some(u) = app.try_state::<Arc<Updates>>() {
        let u = u.inner().clone();
        std::thread::spawn(move || u.install());
    }
}

/// The click, taken back.
#[tauri::command]
pub(super) fn update_cancel(app: AppHandle) {
    if let Some(u) = app.try_state::<Arc<Updates>>() {
        u.cancel();
    }
}
