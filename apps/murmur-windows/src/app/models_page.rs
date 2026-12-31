//! Speech and cleanup models: catalogue, downloads, imports, the server's
//! library and model status.

use super::*;
use crate::model_download::InstalledModel;

/// Whether the language-ID model (D34) is on disk: Settings warns when
/// "Detect automatically" has a Hebrew model but no language ID.
#[tauri::command]
pub(super) fn lid_model_present(state: tauri::State<'_, AppState>) -> bool {
    state
        .prefs
        .read()
        .unwrap()
        .lid_model_present(state.appdata.as_deref())
}

/// The speech and AI cleanup models this build can download (D31), with
/// where each is saved and whether it is already there. With a server set
/// and "Download from" on Murmur server (D41/D79) they come from its library
/// (`from_server`; the UI marks the ones `server_models` lacks).
#[tauri::command]
pub(super) fn model_catalog(
    state: tauri::State<'_, AppState>,
) -> Vec<crate::model_download::CatalogView> {
    use crate::model_download::{catalog_view, engine_built, CAN_DOWNLOAD};
    let dir = core_adapter::models_dir(state.appdata.as_deref());
    let rows = catalog_view(&dir, CAN_DOWNLOAD, engine_built);
    #[cfg(feature = "remote")]
    {
        crate::server_library::catalog_for(rows, &download_origin(&state))
    }
    #[cfg(not(feature = "remote"))]
    {
        rows
    }
}

/// Where catalogue downloads come from now: the configured server's
/// library or Hugging Face, by the "Download from" choice (D79).
#[cfg(feature = "remote")]
pub(super) fn download_origin(state: &AppState) -> crate::server_library::Origin {
    let source = state.prefs.read().unwrap().model_source;
    crate::server_library::Origin::of(configured_server(state), source)
}

/// The saved server, when one is set (only builds that talk to servers).
#[cfg(feature = "remote")]
pub(super) fn configured_server(state: &AppState) -> Option<murmur_router::ServerConfig> {
    let dev = state.prefs.read().unwrap().developer.clone();
    router_adapter::server_config(&dev, &dev.token())
        .ok()
        .filter(|s| s.is_configured())
}

/// Settings: the configured server's model library (D41), each model with
/// its slot (or why it can't be used), size and whether it is installed /
/// in use. `configured: false` without a server.
#[tauri::command]
pub(super) async fn server_models(app: AppHandle) -> Result<serde_json::Value, String> {
    #[cfg(feature = "remote")]
    {
        use crate::server_library as sl;
        let state = app.state::<AppState>();
        let Some(cfg) = configured_server(&state) else {
            return serde_json::to_value(sl::ServerLibraryView::default())
                .map_err(|e| e.to_string());
        };
        let appdata = state.appdata.clone();
        let prefs = state.prefs.read().unwrap().clone();
        let view = tauri::async_runtime::spawn_blocking(move || {
            let dir = core_adapter::models_dir(appdata.as_deref());
            let listed = murmur_remote::library::LibraryClient::new(
                cfg,
                &crate::server_admin::client_name(),
            )
            .and_then(|c| c.list());
            match listed {
                Ok(l) => sl::ServerLibraryView {
                    configured: true,
                    error: None,
                    models: sl::views(
                        &l.models,
                        &dir,
                        &prefs,
                        appdata.as_deref(),
                        &crate::model_download::engine_built,
                    ),
                },
                Err(e) => sl::ServerLibraryView {
                    configured: true,
                    error: Some(e.message),
                    models: Vec::new(),
                },
            }
        })
        .await
        .map_err(|e| e.to_string())?;
        serde_json::to_value(view).map_err(|e| e.to_string())
    }
    #[cfg(not(feature = "remote"))]
    {
        let _ = app;
        Ok(serde_json::json!({ "configured": false, "models": [] }))
    }
}

/// Download custom server model `id` (D41; only ever sent after the user
/// pressed Download in the confirm dialog) into `<models>\server\<id>\`,
/// checked against the server's SHA-256; on `done` the prefs of its slot
/// point at it. Re-running it on an installed model only re-checks the
/// files and selects it ("Use"). Progress: `model:download` with id
/// `server:<id>`. Catalogue copies go through `model_download_start`.
#[tauri::command]
pub(super) async fn server_model_download(app: AppHandle, id: String) -> Result<(), String> {
    #[cfg(feature = "remote")]
    {
        use crate::server_library as sl;
        let state = app.state::<AppState>();
        let cfg = configured_server(&state).ok_or("no server is set")?;
        let (client, model, plan) = tauri::async_runtime::spawn_blocking(move || {
            let c = murmur_remote::library::LibraryClient::new(
                cfg,
                &crate::server_admin::client_name(),
            )
            .map_err(|e| e.message)?;
            let l = c.list().map_err(|e| e.message)?;
            let m = l
                .models
                .into_iter()
                .find(|m| m.id == id)
                .ok_or_else(|| format!("{id} is no longer on the server"))?;
            let p = sl::plan(&m, &crate::model_download::engine_built)?;
            if p.catalogue.is_some() {
                return Err("a catalogue model: use model_download_start".to_string());
            }
            Ok::<_, String>((c, m, p))
        })
        .await
        .map_err(|e| e.to_string())??;
        let total = model.size();
        let pid = sl::progress_id(&model.id);
        let slot = plan.slot;
        spawn_model_job(
            app.clone(),
            &state,
            pid,
            total,
            "server download",
            move |dir, cancel, emit| sl::install_custom(&client, &model, &plan, dir, cancel, emit),
            move |prefs, path, _dir| sl::apply(slot, path, prefs),
        )
    }
    #[cfg(not(feature = "remote"))]
    {
        let _ = (app, id);
        Err("this build has no server support".into())
    }
}

/// Where local AI cleanup would run: the plugin's probe (cached), or "no
/// local engine" in a server-only build. Blocking on the first call.
pub(super) fn probe_llm() -> core_adapter::LlmBackendView {
    if !cfg!(feature = "local-engine") {
        return core_adapter::LlmBackendView::from_probe(Err(
            murmur_core::llama::LlamaLoadError::Backend("this build has no local engine".into()),
        ));
    }
    core_adapter::llm_backend_probe(None)
}

/// Where whisper would run: the plugin's probe (cached), or "no local
/// engine" in a server-only build. Blocking on the first call.
pub(super) fn probe_whisper() -> core_adapter::LlmBackendView {
    if !cfg!(feature = "local-engine") {
        return core_adapter::whisper_backend_view(
            Err(murmur_core::whisper_plugin::WhisperPluginError::Backend(
                "this build has no local engine".into(),
            )),
            false,
        );
    }
    core_adapter::whisper_backend_probe()
}

/// Where whisper models would run (GPU through `murmur_whisper_vulkan.dll`,
/// or the CPU), for Settings → Speech to text: it recommends ivrit turbo
/// as the Hebrew model on a GPU. Probes the plugin on first use (cached).
#[tauri::command]
pub(super) async fn whisper_backend() -> Result<core_adapter::LlmBackendView, String> {
    tauri::async_runtime::spawn_blocking(probe_whisper)
        .await
        .map_err(|e| e.to_string())
}

/// Where local AI cleanup would run (GPU or CPU), for Settings → AI
/// cleanup's model recommendation. Loads the plugin on first use (cached),
/// so the page asks only when it shows the cleanup models.
#[tauri::command]
pub(super) async fn llm_backend() -> Result<core_adapter::LlmBackendView, String> {
    tauri::async_runtime::spawn_blocking(probe_llm)
        .await
        .map_err(|e| e.to_string())
}

/// This PC against the machine-class table (D117): RAM, free disk on the
/// models folder and the two GPU probes above (cached after the first ask),
/// so setup and Settings recommend the same models and say which fit.
#[tauri::command]
pub(super) async fn machine_fit(
    state: tauri::State<'_, AppState>,
) -> Result<crate::machine_fit::MachineView, String> {
    let dir = core_adapter::models_dir(state.appdata.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        use crate::machine_fit::{free_disk, ram, view, Probe};
        let llm = probe_llm();
        let whisper = probe_whisper();
        let (total_ram, available_ram) = ram();
        let p = Probe {
            total_ram,
            available_ram,
            free_disk: free_disk(&dir),
            gpu: llm.gpu,
            gpu_device: llm.device,
            whisper_gpu: whisper.gpu,
        };
        view(&p, |id| {
            crate::model_download::entry(id).is_some_and(|e| e.installed(&dir))
        })
    })
    .await
    .map_err(|e| e.to_string())
}

/// Download catalogue model `id` (D9/D31: only ever sent after the user
/// pressed Download). From the server's library when a server is set and
/// "Download from" is Murmur server (D41/D79: its copy must match the
/// built-in pins; never Hugging Face then), else from Hugging Face.
/// Progress arrives as `model:download` events; on `done` the prefs point
/// the local engine at it and it loads. `auto_detect` (setup's folder
/// checklist): with English, Hebrew and language detection all there once
/// it is done, the language becomes "Detect automatically", as after the
/// checklist's own import (`model_import::auto_detect_when_ready`).
#[tauri::command]
pub(super) fn model_download_start(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
    auto_detect: Option<bool>,
) -> Result<(), String> {
    use crate::model_download as md;
    let entry = md::entry(&id).ok_or_else(|| format!("unknown model {id}"))?;
    let appdata = state.appdata.clone();
    let auto_detect = auto_detect.unwrap_or(false);
    #[cfg(feature = "remote")]
    let job = {
        let origin = download_origin(&state);
        move |dir: &std::path::Path,
              cancel: &std::sync::atomic::AtomicBool,
              emit: &mut dyn FnMut(md::Progress)| {
            crate::server_library::download_catalogue(
                entry,
                dir,
                &origin,
                &crate::server_admin::client_name(),
                &hugging_face_fetch,
                cancel,
                emit,
            )
        }
    };
    #[cfg(not(feature = "remote"))]
    let job = {
        move |dir: &std::path::Path,
              cancel: &std::sync::atomic::AtomicBool,
              emit: &mut dyn FnMut(md::Progress)| {
            let fetch = hugging_face_fetch().map_err(md::Stop::Failed)?;
            md::run(entry, dir, fetch.as_ref(), cancel, emit)
        }
    };
    spawn_model_job(
        app,
        &state,
        entry.id.to_string(),
        entry.size(),
        "download",
        job,
        move |prefs, _path, dir| {
            entry.apply_to(prefs, dir);
            if auto_detect {
                crate::model_import::auto_detect_when_ready(prefs, appdata.as_deref());
            }
        },
    )
}

/// The Hugging Face client (feature `download`); only built for a
/// download from Hugging Face (no server, or Hugging Face picked).
pub(super) fn hugging_face_fetch() -> Result<Box<dyn crate::model_download::Fetch + Send>, String> {
    #[cfg(feature = "download")]
    {
        Ok(Box::new(crate::model_download::HttpFetch::new()?))
    }
    #[cfg(not(feature = "download"))]
    {
        Err("this build has no downloader: get the model from its page".into())
    }
}

/// Import catalogue model `id` from `path` (a folder, a .zip or the model
/// file the user picked with `pick_path`): no network, the same pinned
/// fingerprints as a download, same `model:download` events (`importing`
/// while copying) and, on `done`, the same prefs as after a download.
#[tauri::command]
pub(super) fn model_import_start(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
    path: String,
) -> Result<(), String> {
    let entry = crate::model_download::entry(&id).ok_or_else(|| format!("unknown model {id}"))?;
    let src = std::path::PathBuf::from(path.trim());
    if !src.is_absolute() {
        return Err("choose the folder, zip or file with the picker".into());
    }
    spawn_model_job(
        app,
        &state,
        entry.id.to_string(),
        entry.size(),
        "import",
        move |dir, cancel, emit| crate::model_import::run_import(entry, dir, &src, cancel, emit),
        move |prefs, _path, dir| entry.apply_to(prefs, dir),
    )
}

/// The latest folder scan: an older one still hashing stops.
pub(super) static FOLDER_SCAN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Payload of `model:folder-scan`: the file a folder scan is reading to
/// tell which model it is (relative to the picked folder).
#[derive(Clone, serde::Serialize)]
pub(super) struct FolderScanTick {
    path: String,
    file: String,
}

/// Setup's "Use model files on this PC" and Settings' "Import from
/// folder…": which English, Hebrew and language-ID model the folder `path`
/// holds, by their files (`model_import::scan_folder`), and what in it can't
/// be used. Reads the listing, plus files whose size is ambiguous: each of
/// those is announced as `model:folder-scan` first. The newest scan wins: a
/// scan started meanwhile stops this one (`model_import::SCAN_STOPPED`).
#[tauri::command]
pub(super) async fn model_folder_scan(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<crate::model_import::FolderScan, String> {
    use std::sync::atomic::Ordering;
    let src = picked_path(&path)?;
    let dir = core_adapter::models_dir(state.appdata.as_deref());
    let gen = FOLDER_SCAN.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn_blocking(move || {
        let stop = || FOLDER_SCAN.load(Ordering::SeqCst) != gen;
        let mut checking = |file: &str| {
            let tick = FolderScanTick {
                path: path.clone(),
                file: file.to_string(),
            };
            let _ = app.emit_to(SETTINGS, "model:folder-scan", tick);
        };
        crate::model_import::scan_folder(&src, &dir, &mut checking, &stop)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Install the `pick`ed rows of `model_folder_scan` (copied and checked
/// like "Import from file…", each model all or nothing), point the prefs at
/// them and, with English, Hebrew and language detection all there, set the
/// language to "Detect automatically". Progress: `model:download` with id
/// `folder-import`, which `model_download_cancel` stops. Answers each row's
/// outcome once done.
#[tauri::command]
pub(super) async fn model_folder_import(
    app: AppHandle,
    path: String,
    pick: crate::model_import::FolderPick,
) -> Result<crate::model_import::FolderImportView, String> {
    use crate::model_download::{Progress, State};
    use crate::model_import::FOLDER_JOB_ID;
    let src = picked_path(&path)?;
    let state = app.state::<AppState>();
    let cancel = state.downloads.begin(FOLDER_JOB_ID)?;
    let dir = core_adapter::models_dir(state.appdata.as_deref());
    let job = {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let mut done =
                crate::model_import::import_folder(&src, &dir, pick, &cancel, &mut |p| {
                    let _ = app.emit_to(SETTINGS, "model:download", p);
                })?;
            let mut saved = Ok(());
            if done.any() {
                let state = app.state::<AppState>();
                saved = save_prefs(&app, &state, |p| {
                    done.apply(p, &dir, state.appdata.as_deref());
                    Ok(())
                });
            }
            Ok((done, saved))
        })
    };
    let r = job.await;
    state.downloads.finish(FOLDER_JOB_ID);
    let (state_end, error, view) = match r {
        Err(e) => (State::Error, Some(e.to_string()), None),
        Ok(Err(crate::model_download::Stop::Cancelled)) => (State::Cancelled, None, None),
        Ok(Err(crate::model_download::Stop::Failed(e))) => (State::Error, Some(e), None),
        Ok(Ok((done, saved))) => {
            let errors = done.errors();
            match saved {
                Err(e) => (
                    State::Error,
                    Some(format!("installed, but the setting was not saved: {e}")),
                    None,
                ),
                Ok(()) if done.view.cancelled => (State::Cancelled, None, Some(done.view)),
                Ok(()) if !errors.is_empty() => {
                    (State::Error, Some(errors.join(" ")), Some(done.view))
                }
                Ok(()) => (State::Done, None, Some(done.view)),
            }
        }
    };
    eprintln!("model folder import: {state_end:?}");
    let _ = app.emit_to(
        SETTINGS,
        "model:download",
        Progress {
            id: FOLDER_JOB_ID.to_string(),
            received: 0,
            total: 0,
            state: state_end,
            error: error.clone(),
            path: None,
        },
    );
    view.ok_or_else(|| error.unwrap_or_else(|| "cancelled".into()))
}

/// A path from the picker: absolute, else refused.
pub(super) fn picked_path(path: &str) -> Result<std::path::PathBuf, String> {
    let src = std::path::PathBuf::from(path.trim());
    if src.is_absolute() {
        Ok(src)
    } else {
        Err("choose the folder with the picker".into())
    }
}

/// Run a download or import (`id` = its `model:download` id, `total` its
/// bytes) on its own thread (one at a time, cancellable with
/// `model_download_cancel`), then `apply` the prefs for the installed
/// model and send the final `model:download` event.
pub(super) fn spawn_model_job<F, A>(
    app: AppHandle,
    state: &AppState,
    id: String,
    total: u64,
    what: &'static str,
    job: F,
    apply: A,
) -> Result<(), String>
where
    F: FnOnce(
            &std::path::Path,
            &std::sync::atomic::AtomicBool,
            &mut dyn FnMut(crate::model_download::Progress),
        ) -> Result<std::path::PathBuf, crate::model_download::Stop>
        + Send
        + 'static,
    A: FnOnce(&mut Prefs, &std::path::Path, &std::path::Path) + Send + 'static,
{
    use crate::model_download::{Progress, State, Stop};
    let cancel = state.downloads.begin(&id)?;
    let dir = core_adapter::models_dir(state.appdata.as_deref());
    let downloads = state.downloads.clone();
    std::thread::spawn(move || {
        let send = |p: Progress| {
            let _ = app.emit_to(SETTINGS, "model:download", p);
        };
        let r = job(&dir, &cancel, &mut |p| send(p));
        let end = |state: State, error: Option<String>, path: Option<String>| Progress {
            id: id.clone(),
            received: if state == State::Done { total } else { 0 },
            total,
            state,
            error,
            path,
        };
        let last = match r {
            Ok(path) => {
                let st = app.state::<AppState>();
                let saved = save_prefs(&app, &st, |p| {
                    apply(p, &path, &dir);
                    Ok(())
                });
                match saved {
                    Ok(()) => end(State::Done, None, Some(path.display().to_string())),
                    Err(e) => end(
                        State::Error,
                        Some(format!("installed, but the setting was not saved: {e}")),
                        None,
                    ),
                }
            }
            Err(Stop::Cancelled) => end(State::Cancelled, None, None),
            Err(Stop::Failed(e)) => end(State::Error, Some(e), None),
        };
        eprintln!("model {what} {id}: {:?}", last.state);
        downloads.finish(&id);
        send(last);
    });
    Ok(())
}

/// Stop the running download of `id`; its `.part` file is deleted and a
/// `cancelled` event follows. False when it was not running.
#[tauri::command]
pub(super) fn model_download_cancel(state: tauri::State<'_, AppState>, id: String) -> bool {
    state.downloads.cancel(&id)
}

/// Delete a downloaded AI cleanup model (Settings → AI cleanup) or the
/// speaker-label model. When the prefs use a cleanup model, local cleanup is
/// turned off first so the engine lets go of the file; the formatting rules
/// keep working. Speech models are not deleted from the app.
#[tauri::command]
pub(super) fn model_delete(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let entry = crate::model_download::entry(&id).ok_or_else(|| format!("unknown model {id}"))?;
    if entry.is_speech() {
        return Err("speech models can't be deleted here".into());
    }
    if state.downloads.running().as_deref() == Some(entry.id) {
        return Err("this model is downloading; cancel it first".into());
    }
    let ad = state.appdata.as_deref();
    let dir = core_adapter::models_dir(ad);
    let mut prefs = state.prefs.read().unwrap().clone();
    if entry.forget_in(&mut prefs, &dir, ad) {
        save_prefs(&app, &state, |p| {
            entry.forget_in(p, &dir, ad);
            Ok(())
        })?;
    }
    entry.delete(&dir)
}

pub(super) fn model_ready(state: &AppState) -> bool {
    state.core.get().is_some_and(|c| c.status().is_ready())
}

/// Saving again retries a failed LLM load (e.g. after copying the file in).
pub(super) fn llm_wanted_but_down(state: &AppState, prefs: &Prefs) -> bool {
    prefs.llm_enabled
        && state
            .core
            .get()
            .is_some_and(|c| c.llm_status().problem().is_some())
}

#[derive(serde::Serialize)]
pub(super) struct ModelInfo {
    status: ModelStatus,
    /// The Hebrew model (D33 route); `null` = none chosen.
    hebrew: Option<ModelStatus>,
    default_path: String,
    default_parakeet_dir: String,
    models_dir: String,
    llm: LlmStatus,
    default_llm_path: String,
}

#[tauri::command]
pub(super) fn get_model_status(state: tauri::State<'_, AppState>) -> ModelInfo {
    let ad = state.appdata.as_deref();
    // A slot nobody loaded (this PC as a cold fallback, D24) says which model
    // the prefs point at and whether it is there, instead of an empty
    // "Loading" that never resolves.
    let status = match state.core.get() {
        Some(c) => c.reported_status(Some(&ModelSpec::from_prefs(
            &state.prefs.read().unwrap(),
            ad,
        ))),
        // No model slot in this build (server only).
        None => ModelStatus::Idle {
            path: String::new(),
        },
    };
    ModelInfo {
        status,
        hebrew: state.core.get().and_then(|c| c.language_status()),
        default_path: core_adapter::default_model_path(ad).display().to_string(),
        default_parakeet_dir: core_adapter::default_parakeet_dir(ad).display().to_string(),
        models_dir: core_adapter::models_dir(ad).display().to_string(),
        llm: state
            .core
            .get()
            .map(|c| c.llm_status())
            .unwrap_or(LlmStatus::Off),
        default_llm_path: core_adapter::default_llm_path(ad).display().to_string(),
    }
}
