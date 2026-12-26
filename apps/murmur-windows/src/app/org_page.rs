//! "Set up with my organization" (D222): the three steps of
//! [`crate::org_setup`], each a command the setup page can call again.

use super::*;
use crate::org_setup::{self as org, AiServer, Applied, ConnectForm, Failure, View};

/// The running app, as the steps use it.
struct Running<'a> {
    app: &'a AppHandle,
    state: &'a AppState,
}

impl org::App for Running<'_> {
    fn prefs(&self) -> Prefs {
        self.state.prefs.read().unwrap().clone()
    }

    fn save(&self, prefs: Prefs) -> Result<(), String> {
        save_functions(self.app, self.state, self.prefs(), prefs)?;
        refresh_debug_secrets(self.state, &self.prefs().developer);
        Ok(())
    }

    fn use_unsaved(&self, dev: &DevSettings) {
        if let Some(r) = self.state.router.get() {
            let _ = r.apply(dev); // the save's error is the one to show
        }
        refresh_debug_secrets(self.state, dev);
    }

    fn creds(&self) -> &dyn CredentialStore {
        &*self.state.creds
    }

    fn keys_changed(&self) {
        if let Some(r) = self.state.router.get() {
            r.load_cloud_keys(&*self.state.creds);
        }
        refresh_debug_secrets(self.state, &self.prefs().developer);
    }

    fn appdata(&self) -> Option<String> {
        self.state.appdata.clone()
    }
}

/// Run a step off the UI thread: each talks to the server or reads big files.
async fn step<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&Running<'_>) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    let run = move || {
        let state = app.state::<AppState>();
        f(&Running {
            app: &app,
            state: &state,
        })
    };
    let done = tauri::async_runtime::spawn_blocking(run).await;
    done.unwrap_or_else(|e| Err(e.to_string().into()))
}

/// The saved server, and whether its setup was applied.
#[tauri::command]
pub(super) async fn org_view(app: AppHandle) -> Result<View, Failure> {
    step(app, |a| Ok(org::view(a))).await
}

/// Step 1. The key is never logged or echoed.
#[tauri::command]
pub(super) async fn org_connect(app: AppHandle, form: ConnectForm) -> Result<AiServer, Failure> {
    step(app, move |a| {
        let ai = org::connect(a, &form, now_unix_ms())?;
        // The server may be another one now.
        probe_in_background(a.app);
        start_team_refresh(a.app);
        Ok(ai)
    })
    .await
}

/// Step 2. `again`: the person said yes to replacing their settings.
#[tauri::command]
pub(super) async fn org_apply(app: AppHandle, again: bool) -> Result<Applied, Failure> {
    step(app, move |a| org::apply(a, again, now_unix_ms())).await
}

/// Step 3, until the models are installed. `folder` and `bytes`: what the person
/// said yes to. Progress: `model:download`, with the id of the model it gets and
/// the bytes of all of them; `model_download_cancel` takes [`org::JOB_ID`].
#[tauri::command]
pub(super) async fn org_install_model(
    app: AppHandle,
    folder: String,
    bytes: u64,
) -> Result<org::Installed, Failure> {
    use crate::model_download::{Progress, State};
    step(app, move |a| {
        let cancel = a.state.downloads.begin(org::JOB_ID)?;
        let send = |p: Progress| {
            let _ = a.app.emit_to(SETTINGS, "model:download", p);
        };
        let mut last = None;
        let done = org::install_model(a, &folder, bytes, &cancel, &mut |p| {
            last = Some(p.clone());
            send(p);
        });
        a.state.downloads.finish(org::JOB_ID);
        // The end of what the model lists showed as running.
        if let Some(p) = last.filter(|p| p.state != State::Done) {
            send(Progress {
                state: match &done {
                    Ok(_) => State::Done,
                    Err(e) if e.code == org::CANCELLED => State::Cancelled,
                    Err(_) => State::Error,
                },
                error: done.as_ref().err().map(|e| e.text.clone()),
                ..p
            });
        }
        done
    })
    .await
}
