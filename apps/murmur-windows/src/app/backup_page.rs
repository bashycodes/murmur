//! Back up & restore (D240, Settings › Data and privacy): the running app
//! around [`crate::backup`].

use super::*;
use crate::backup::{self, Backup, Live, Outcome};
use crate::shell::{PickFilter, PickKind, PickRequest};
use std::path::Path;
use std::sync::atomic::Ordering;

pub(super) struct Restore {
    /// The file the page's question is about.
    asked: Mutex<Option<Backup>>,
    /// What became of the restore this start finished.
    outcome: Option<Outcome>,
}

impl Restore {
    pub fn new(outcome: Option<Outcome>) -> Self {
        let asked = Mutex::default();
        Restore { asked, outcome }
    }
}

/// What the question says about a file.
#[derive(serde::Serialize)]
pub(super) struct Asked {
    created: String,
    app_version: String,
    holds: Vec<String>,
}

fn live<'a>(st: &'a AppState, dir: &'a Path) -> Live<'a> {
    Live {
        prefs: &st.prefs,
        insights: &st.insights,
        suggestions: &st.suggestions,
        notes: &st.notes,
        history: st.history.as_deref(),
        creds: &*st.creds,
        dir,
    }
}

/// `f` off the UI thread.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

/// The Save As dialog at `name`, or the open dialog; `None` = cancelled.
async fn picked(
    app: &AppHandle,
    title: &str,
    name: Option<String>,
) -> Result<Option<String>, String> {
    let filter = PickFilter {
        name: "Murmur backup".into(),
        pattern: "*.json".into(),
    };
    let req = PickRequest::new(PickKind::File, Some(title.into()), Some(vec![filter]))?;
    let owner = app
        .get_webview_window(SETTINGS)
        .and_then(|w| hwnd_of(&w))
        .map_or(0, |h| h.0 as isize);
    blocking(move || match name {
        Some(name) => crate::shell::save_as(owner, req, name),
        None => crate::shell::pick(owner, req),
    })
    .await
}

/// "Back up…": what the page says, `None` = cancelled.
#[tauri::command]
pub(super) async fn backup_save(app: AppHandle) -> Result<Option<String>, String> {
    let today = insights::local_date(history::now_ms()).key();
    let name = format!("murmur-backup-{today}.json");
    let Some(path) = picked(&app, "Back up", Some(name)).await? else {
        return Ok(None);
    };
    blocking(move || {
        let st = app.state::<AppState>();
        let dir = notes::app_dir(st.appdata.as_deref());
        let (b, unread) = Backup::collect(&live(&st, &dir), now_unix_ms())
            .and_then(|(b, n)| b.write(Path::new(&path)).map(|()| (b, n)))
            .map_err(|e| format!("Couldn't back up: {e}"))?;
        drop(b);
        Ok(Some(match unread {
            0 => format!("Saved to {path}"),
            n => format!("Saved to {path}, without {n} meetings whose files are damaged"),
        }))
    })
    .await
}

/// "Restore…": pick a file and read it; `Err` = why it can't be restored,
/// `None` = cancelled. Nothing changes yet.
#[tauri::command]
pub(super) async fn backup_open(app: AppHandle) -> Result<Option<Asked>, String> {
    let Some(path) = picked(&app, "Restore from a backup", None).await? else {
        return Ok(None);
    };
    blocking(move || {
        let b = Backup::read(Path::new(&path))?;
        let asked = Asked {
            created: b.created.clone(),
            app_version: b.app_version.clone(),
            holds: b.summary(),
        };
        *app.state::<Restore>().asked.lock().unwrap() = Some(b);
        Ok(Some(asked))
    })
    .await
}

/// The question's yes: prepare the restore, then restart into it.
#[tauri::command]
pub(super) async fn backup_restore(app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    blocking(move || {
        let st = app.state::<AppState>();
        let dir = notes::app_dir(st.appdata.as_deref());
        busy(&st)?;
        let b = app.state::<Restore>().asked.lock().unwrap().take();
        let b = b.ok_or("Pick the file again.")?;
        b.stage(&live(&st, &dir), now_unix_ms())
            // A large backup takes seconds.
            .and_then(|()| busy(&st))
            .and_then(|()| backup::commit(&dir))
            .inspect_err(|_| backup::discard(&dir))
    })
    .await?;
    crate::single_instance::win::next_waits_for_us();
    handle.request_restart();
    Ok(())
}

/// The restart would cut it off.
fn busy(st: &AppState) -> Result<(), String> {
    if st.dictating.get().is_some_and(|d| d.load(Ordering::SeqCst)) {
        return Err("Finish the dictation first.".into());
    }
    match st.meetings.get().is_some_and(|m| m.busy()) {
        true => Err("Wait until Murmur is done with the meeting.".into()),
        false => Ok(()),
    }
}

/// What became of the restore this start finished, if it did.
#[tauri::command]
pub(super) fn backup_outcome(restore: tauri::State<'_, Restore>) -> Option<Outcome> {
    restore.outcome.clone()
}

/// The data is half old, half new: Murmur must not start on it.
pub(super) fn say_half_restored(why: &str) {
    use windows::core::{h, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let text = format!(
        "The restore isn't finished: {why}\n\nClose programs that use Murmur's data \
         folder, then start Murmur again. No data is lost."
    );
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            h!("Murmur"),
            MB_OK | MB_ICONERROR,
        )
    };
}
