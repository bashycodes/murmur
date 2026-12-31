//! Tauri 2 shell (Windows only): tray, overlay pill, settings window, and
//! the Win32 [`Platform`] implementation the controller drives.

use crate::audio::capture::{self, Capture};
use crate::context::{uia, RawSnapshot};
use crate::controller::{AudioSink, Controller, Platform};
use crate::core_adapter::{
    self, LanguageSpec, LlmSpec, LlmStatus, ModelSpec, ModelStatus, MurmurCoreAdapter,
};
use crate::credentials::{self, CredentialStore, KeyState};
use crate::debug_log::{self, DebugLog};
use crate::dev_settings::{BuildCaps, DevForm, DevSettings, FieldError};
use crate::dictation::{Input, OverlayState, Sound};
use crate::ducking::win::Ducker;
use crate::history::{self, History};
use crate::hotkeys::{self, raw_input, win::HookHandle};
use crate::insights::{self, InsightsStore};
use crate::meetings::{self, Meetings};
use crate::notes::{self, AutoSave, NoteStore};
use crate::paste::{self, PasteOptions};
use crate::prefs::{LoadOutcome, Prefs};
use crate::recent_apps::{self, RecentAppStore};
use crate::router_adapter::{self, Readiness, RouteView, RouterAdapter, SessionTest};
use crate::suggestions::{self as sugg, SuggestionStore};
use crate::undo::{Edit, SetupServers};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, DeviceEventFilter, Emitter, LogicalSize, Manager, PhysicalPosition, RunEvent,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, RedrawWindow, HMONITOR, HRGN,
    MONITORINFO, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, RDW_ALLCHILDREN, RDW_INVALIDATE,
    RDW_UPDATENOW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    IsWindowVisible, SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW,
    GWL_EXSTYLE, GW_HWNDPREV, HWND_TOPMOST, SPI_GETWORKAREA, SPI_SETWORKAREA, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_SETTINGCHANGE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

mod admin_page;
mod apps_page;
mod backup_page;
mod bar;
mod cloud_page;
mod dev_page;
mod dictionary_page;
mod functions_page;
mod history_page;
mod hotkey_capture;
mod meetings_page;
mod models_page;
mod notes_page;
#[cfg(feature = "remote")]
mod org_page;
/// A build without the Murmur server has the commands too, as every build
/// has every command; the page doesn't offer them there (`caps.remote`).
#[cfg(not(feature = "remote"))]
mod org_page {
    const NO: &str = "This build can't use a Murmur server.";

    #[tauri::command]
    pub(super) fn org_view() -> Result<(), &'static str> {
        Err(NO)
    }
    #[tauri::command]
    pub(super) fn org_connect() -> Result<(), &'static str> {
        Err(NO)
    }
    #[tauri::command]
    pub(super) fn org_apply() -> Result<(), &'static str> {
        Err(NO)
    }
    #[tauri::command]
    pub(super) fn org_install_model() -> Result<(), &'static str> {
        Err(NO)
    }
}
mod platform;
mod plugins_page;
mod popups;
mod team_page;
#[cfg(feature = "tls")]
mod updates_page;
/// Every build has every command (as `org_page`): this one has no updates.
#[cfg(not(feature = "tls"))]
mod updates_page {
    #[tauri::command]
    pub(super) fn update_state() {}
    #[tauri::command]
    pub(super) fn update_install() {}
    #[tauri::command]
    pub(super) fn update_cancel() {}
}
mod webviews;
use admin_page::*;
use apps_page::*;
use backup_page::*;
use bar::*;
use cloud_page::*;
use dev_page::*;
use dictionary_page::*;
use functions_page::*;
use history_page::*;
use hotkey_capture::*;
use meetings_page::*;
use models_page::*;
use notes_page::*;
use org_page::*;
use platform::*;
use plugins_page::*;
use popups::*;
use team_page::*;
use updates_page::*;
use webviews::*;

const OVERLAY: &str = "overlay";
const SETTINGS: &str = "settings";
/// Created on demand (tray / shortcut), destroyed on close.
const SCRATCHPAD: &str = "scratchpad";

struct AppState {
    prefs: Arc<RwLock<Prefs>>,
    path: PathBuf,
    appdata: Option<String>,
    hook: Mutex<Option<HookHandle>>,
    /// The local model slot; empty in server-only builds.
    core: OnceLock<Arc<MurmurCoreAdapter>>,
    /// Setup re-run (D95, D253): both servers as saved when setup opened.
    setup_server: SetupServers,
    /// Every dictation goes through this (D17, invariant I1).
    router: OnceLock<Arc<RouterAdapter>>,
    /// Controller's "dictation running" flag (Test session must not race it).
    dictating: OnceLock<Arc<std::sync::atomic::AtomicBool>>,
    /// The dictation controller, to end it when the app closes (D248).
    controller: OnceLock<crate::controller::ControllerHandle>,
    /// Controller input (overlay ✕/✓ clicks).
    input: OnceLock<mpsc::Sender<Input>>,
    /// Box (CSS px) of the bubble's "Fix →" link while the overlay shows
    /// one; the hover watcher makes it clickable (`overlay::click_through`).
    overlay_link: Arc<Mutex<Option<crate::overlay::Rect>>>,
    history: Option<Arc<Mutex<History>>>,
    /// Insights page counts (`insights.json`, local only).
    insights: Arc<Mutex<InsightsStore>>,
    suggestions: Arc<Mutex<SuggestionStore>>,
    /// Exe names dictated into, for the "Style per app" picker.
    recent_apps: Arc<Mutex<RecentAppStore>>,
    /// Tray line "Dictionary suggestions (n)…".
    suggest_item: OnceLock<MenuItem<tauri::Wry>>,
    /// The OpenRouter API key (D18 C3 / D28): Credential Manager.
    creds: Arc<dyn CredentialStore>,
    /// `cloud_usage.json` (this month's counters; never sent anywhere).
    usage_path: PathBuf,
    /// Opt-in debug log (Developer → Debug log; off by default).
    debug: Arc<DebugLog>,
    debug_path: PathBuf,
    /// Notes (Scratchpad = Quick note): debounced writes to `notes\<id>.txt`.
    notes: Arc<AutoSave>,
    /// Clock of `notes` (ms since start).
    started: Instant,
    /// The speech-model download the user started (at most one, D31).
    downloads: Arc<crate::model_download::Downloads>,
    /// Notetaker (D45): meeting recordings and their transcripts.
    meetings: OnceLock<Arc<Meetings>>,
    /// Tray line "Start / Stop meeting recording".
    meeting_item: OnceLock<MenuItem<tauri::Wry>>,
    /// Meeting detection (D48): the prompt's answer goes here.
    meeting_detect: OnceLock<Arc<meetings::detect::AutoDetect>>,
    /// Last state sent to the pill (shared with [`WinPlatform`]).
    overlay_state: Arc<Mutex<OverlayState>>,
    /// Local API keys (D201, `api_keys.json`: hashes only).
    api_keys: Arc<Mutex<crate::local_api::KeyStore>>,
    /// Local API listener, set once the router exists.
    #[cfg(feature = "local-api")]
    local_api: OnceLock<crate::local_api::http::Control>,
    /// Did the bar's page paint after a show (`overlay_action` ready /
    /// painted).
    paint: Arc<crate::overlay::PaintWatch>,
}

impl AppState {
    /// D248: Murmur is closing: the dictation in progress goes to History.
    /// Bounded; every way out that can calls it off the UI thread first, and
    /// `RunEvent::Exit` for the rest.
    fn keep_dictation(&self) {
        if let Some(c) = self.controller.get() {
            c.stop();
        }
    }

    /// Before the process ends: wait for the saves under way on other threads.
    /// Only those: the settings or counts of a file that couldn't be read at
    /// the start would replace it.
    fn finish_saves(&self) {
        if let Some(c) = self.controller.get() {
            c.finish_saves();
        }
        Prefs::finish_save();
        crate::local_api::KeyStore::finish_save();
        if let Some(m) = self.meetings.get() {
            m.finish_save();
        }
        if let Some(r) = self.router.get() {
            persist_usage(self, r);
        }
    }
}

fn hwnd_of(w: &WebviewWindow) -> Option<HWND> {
    w.hwnd().ok().map(|h| HWND(h.0 as _))
}

// ---------------------------------------------------------------- model notice

/// The resting tray tooltip: names the push-to-talk shortcut in use.
fn tray_tip(app: &AppHandle) -> String {
    app.state::<AppState>().prefs.read().unwrap().tray_tip()
}

/// Tray notice for the model state: menu line + tooltip; Settings opens on
/// a missing/broken model so the user sees why dictation can't start.
fn apply_model_status(app: &AppHandle, item: &MenuItem<tauri::Wry>, st: &ModelStatus) {
    let file = |p: &str| {
        std::path::Path::new(p)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let (line, tip) = match st {
        ModelStatus::Idle { .. } => (
            "Speech model: loads on demand if the server is unreachable".to_string(),
            tray_tip(app),
        ),
        ModelStatus::Loading { path } => (
            format!("Speech model: loading {}…", file(path)),
            tray_tip(app),
        ),
        ModelStatus::Ready { path, .. } => (format!("Speech model: {}", file(path)), tray_tip(app)),
        ModelStatus::Missing { .. } => (
            "⚠ Speech model missing — open Settings".to_string(),
            "Murmur — speech model missing (see Settings)".to_string(),
        ),
        ModelStatus::Failed { .. } => (
            "⚠ Speech model failed to load — open Settings".to_string(),
            "Murmur — speech model failed to load (see Settings)".to_string(),
        ),
    };
    let _ = item.set_text(line);
    if let Some(t) = app.tray_by_id("main") {
        let _ = t.set_tooltip(Some(tip));
    }
    let _ = app.emit_to(SETTINGS, "model:status", st);
    if let Some(problem) = st.problem() {
        if !matches!(st, ModelStatus::Loading { .. } | ModelStatus::Idle { .. }) {
            eprintln!("[model] {problem}");
            debug_log::event("engine_load", &problem);
            show_settings(app);
        }
    }
}

/// Tray line for the optional LLM cleanup (D5: off by default). A failure
/// is a notice only: dictation keeps pasting deterministic output.
fn apply_llm_status(app: &AppHandle, item: &MenuItem<tauri::Wry>, st: &LlmStatus) {
    let file = |p: &str| {
        std::path::Path::new(p)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let line = match st {
        LlmStatus::Off => "AI cleanup: off".to_string(),
        LlmStatus::Loading { path } => format!("AI cleanup: loading {}…", file(path)),
        LlmStatus::Ready { path, backend, .. } => {
            let on = match backend {
                Some(b) if b.is_gpu() => " (GPU)",
                _ => "",
            };
            format!("AI cleanup: {}{on}", file(path))
        }
        LlmStatus::Missing { .. } => "⚠ AI cleanup model missing — open Settings".to_string(),
        LlmStatus::PluginMissing { .. } => {
            format!(
                "⚠ AI cleanup engine ({}) missing",
                core_adapter::llm_plugin_file()
            )
        }
        LlmStatus::Failed { .. } => "⚠ AI cleanup failed to load — open Settings".to_string(),
    };
    let _ = item.set_text(line);
    let _ = app.emit_to(SETTINGS, "llm:status", st);
    // The cloud backend shares the LLM cleaner: rebuild it on a change.
    if matches!(st, LlmStatus::Ready { .. } | LlmStatus::Off) {
        if let Some(r) = app.state::<AppState>().router.get() {
            r.refresh_local();
        }
    }
    if let Some(problem) = st.problem() {
        eprintln!("[llm] {problem}");
        debug_log::event("llm_load", &problem);
    }
}

// ---------------------------------------------------------------- commands

#[tauri::command]
fn get_prefs(state: tauri::State<'_, AppState>) -> Prefs {
    state.prefs.read().unwrap().clone()
}

/// D181: "What's new in Murmur 2.0" was shown; only that flag is written,
/// so the page's cached prefs never overwrite a newer backend change.
#[tauri::command]
fn whats_new_seen(state: tauri::State<'_, AppState>) -> Result<(), String> {
    change_prefs(&state, |p| {
        p.whats_new_2 = false;
        Ok(())
    })
    .map(drop)
}

/// W27: the release notes bundled at build time, newest first.
#[tauri::command]
fn whats_new_notes() -> Vec<crate::whats_new::Release> {
    crate::whats_new::notes()
}

/// `prefs`: the fields to change.
#[tauri::command]
fn set_prefs(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    prefs: serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    save_prefs(&app, &state, |p| p.set_fields(prefs))
}

/// Edit, validate, save and apply the prefs (reloads the model when its
/// choice changed). `set_prefs` and a finished model download use it.
fn save_prefs(
    app: &AppHandle,
    state: &AppState,
    edit: impl FnOnce(&mut Prefs) -> Result<(), String>,
) -> Result<(), String> {
    let (old, new) = change_prefs(state, |p| {
        let now = p.clone();
        edit(p)?;
        *p = std::mem::take(p).into_saved(&now)?;
        Ok(())
    })?;
    use_prefs(app, state, &old, new);
    Ok(())
}

/// Apply the saved `prefs`, in place of `old`.
fn use_prefs(app: &AppHandle, state: &AppState, old: &Prefs, prefs: Prefs) {
    if let Some(h) = state.hook.lock().unwrap().as_ref() {
        h.set_bindings(prefs.hotkey_bindings());
    }
    // A new push-to-talk shortcut: the resting tooltip names it (a model
    // problem's tooltip stays until the model is fixed).
    if prefs.shortcuts.ptt != old.shortcuts.ptt && model_ready(state) {
        if let Some(t) = app.tray_by_id("main") {
            let _ = t.set_tooltip(Some(prefs.tray_tip()));
        }
    }
    let _ = autostart::set(prefs.launch_at_login);
    let reload = core_adapter::needs_reload(old, &prefs) || !model_ready(state);
    let reload_llm =
        core_adapter::needs_llm_reload(old, &prefs) || llm_wanted_but_down(state, &prefs);
    if let Some(core) = state.core.get() {
        let ad = state.appdata.as_deref();
        if want_local(&prefs) {
            if reload {
                core.load(ModelSpec::from_prefs(&prefs, ad));
            }
            if reload_llm {
                core.load_llm(LlmSpec::from_prefs(&prefs, ad));
            }
            // D33: the Hebrew model loads (or retries, e.g. after its
            // download) next to the default one, never reloading it.
            if core_adapter::needs_language_reload(core, &prefs, ad) {
                core.load_language(LanguageSpec::from_prefs(&prefs, ad));
            }
        } else if core.is_ready() {
            // D24: a model loaded on demand follows the new model choice.
            if core_adapter::needs_reload(old, &prefs) {
                core.load(ModelSpec::from_prefs(&prefs, ad));
            }
            if core_adapter::needs_language_reload(core, &prefs, ad) {
                core.load_language(LanguageSpec::from_prefs(&prefs, ad));
            }
        }
    }
    sync_on_demand(state, &prefs);
    if let Some(h) = &state.history {
        let g = h.lock().unwrap();
        let _ = g.prune(prefs.retention, history::now_ms());
        let _ = g.prune_audio(prefs.retry_audio_keep);
    }
    let pending = {
        let mut s = state.suggestions.lock().unwrap();
        s.data.prune_known(&prefs.dictation_dictionary());
        let _ = s.save();
        s.data.pending.len()
    };
    let _ = app.emit_to(OVERLAY, "overlay:theme", prefs.theme);
    let (old, plugins) = (&old.voice_actions, &prefs.voice_actions);
    if old != plugins {
        credentials::forget_webhook_keys(&*state.creds, old, plugins);
        refresh_debug_secrets(state, &prefs.developer);
    }
    show_suggestion_count(app, pending);
}

/// Native folder / file picker owned by the settings window ("Browse" /
/// "Change" next to model paths). `None` = cancelled. Runs on its own
/// thread so the UI keeps painting while it is open.
#[tauri::command]
async fn pick_path(
    app: AppHandle,
    kind: crate::shell::PickKind,
    title: Option<String>,
    filters: Option<Vec<crate::shell::PickFilter>>,
) -> Result<Option<String>, String> {
    let req = crate::shell::PickRequest::new(kind, title, filters)?;
    let owner = app
        .get_webview_window(SETTINGS)
        .and_then(|w| hwnd_of(&w))
        .map_or(0, |h| h.0 as isize);
    tauri::async_runtime::spawn_blocking(move || crate::shell::pick(owner, req))
        .await
        .map_err(|e| e.to_string())?
}

/// Open a help / download link in the browser: only the allowlisted hosts
/// in `shell::check_external_url` (the app never fetches it itself).
#[tauri::command]
async fn open_external(url: String) -> Result<(), String> {
    crate::shell::check_external_url(&url)?;
    tauri::async_runtime::spawn_blocking(move || crate::shell::open_external(&url))
        .await
        .map_err(|e| e.to_string())?
}

/// Settings pages the overlay may open (its "Fix →" / "Choose a model →"
/// links); anything else is refused.
const OVERLAY_SETTINGS_PAGES: &[&str] = &[
    "settings-speech",
    "settings-cleanup",
    "settings-openrouter",
    "settings-server",
    "settings-own-ai",
    "settings-engines",
];

fn overlay_settings_page(page: Option<&str>) -> Result<&'static str, String> {
    let page = page.unwrap_or_default();
    OVERLAY_SETTINGS_PAGES
        .iter()
        .find(|p| **p == page)
        .copied()
        .ok_or_else(|| format!("unknown settings page {page:?}"))
}

/// ✕ / ✓ clicked on the hands-free pill, or a pill link to a settings
/// page: `open_settings` + `page` shows the settings window and emits
/// `settings:tab` with the page id. `link_rect` + `rect` (CSS px, `null` =
/// no link shown) tells the hover watcher where that link is, so it is
/// clickable while the rest of the canvas stays click-through. `painted` +
/// `seq` acks that the page drew a frame after show number `seq`; `ready`
/// says the page now listens for shows ([`watch_paint`]).
#[tauri::command]
fn overlay_action(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    action: String,
    page: Option<String>,
    rect: Option<crate::overlay::Rect>,
    seq: Option<u64>,
) -> Result<(), String> {
    let input = match action.as_str() {
        "cancel" => Input::Hotkey(hotkeys::HotkeyAction::Cancel),
        "pause" => Input::PauseSpeech { paused: true },
        "resume" => Input::PauseSpeech { paused: false },
        "finish" => Input::Finish,
        "ready" => {
            state.paint.page_ready();
            return Ok(());
        }
        "painted" => return state.paint.ack(seq.ok_or("painted needs seq")?),
        "link_rect" => {
            let rect = rect.map(crate::overlay::accept_link_rect).transpose()?;
            *state.overlay_link.lock().unwrap() = rect;
            return Ok(());
        }
        "open_settings" => {
            let page = overlay_settings_page(page.as_deref())?;
            show_settings(&app);
            let _ = app.emit_to(SETTINGS, "settings:tab", page);
            return Ok(());
        }
        other => return Err(format!("unknown overlay action {other}")),
    };
    if let Some(tx) = state.input.get() {
        let _ = tx.send(input);
    }
    Ok(())
}

/// The Murmur bar's colour scheme (`theme` pref). The overlay is not granted
/// `get_prefs` (it must not see the dictionary, host or history), only
/// this; later changes arrive as `overlay:theme`.
#[tauri::command]
fn overlay_theme(state: tauri::State<'_, AppState>) -> crate::prefs::Theme {
    state.prefs.read().unwrap().theme
}

#[tauri::command]
fn list_microphones() -> Vec<String> {
    capture::list_input_devices()
}

/// Settings → Read aloud: murmur-server's voices (D137), then the
/// installed ones (async: listing them can take a moment, so it runs off
/// the main thread).
#[tauri::command]
async fn list_voices(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<crate::tts::VoiceInfo>, String> {
    use crate::core_api::CoreApi;
    let server = state
        .router
        .get()
        .map(|r| r.server_voices().names)
        .unwrap_or_default();
    let mut all = crate::tts::server_voice_infos(&server);
    all.extend(crate::tts::voices());
    Ok(all)
}

/// D37: Settings → Languages "Keyboard language · now: Hebrew": the
/// language of the foreground window's layout (Settings itself while it
/// is open), `None` when unknown.
#[tauri::command]
fn keyboard_language() -> Option<String> {
    crate::keyboard_language::win::foreground_language().map(String::from)
}

// ---------------------------------------------------------------- autostart

mod autostart {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    /// HKCU\…\Run\Murmur = "<exe>" (per-user, no elevation).
    pub fn set(enabled: bool) -> windows::core::Result<()> {
        unsafe {
            let mut key = HKEY::default();
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
                0,
                KEY_SET_VALUE,
                &mut key,
            )
            .ok()?;
            let r = if enabled {
                let exe = std::env::current_exe().unwrap_or_default();
                let val = format!("\"{}\"", exe.display());
                let wide: Vec<u16> = val.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                RegSetValueExW(key, w!("Murmur"), 0, REG_SZ, Some(bytes)).ok()
            } else {
                let _ = RegDeleteValueW(key, PCWSTR(w!("Murmur").as_ptr()));
                Ok(())
            };
            let _ = RegCloseKey(key);
            r
        }
    }

    /// At startup: when launch at login is on, write the Run value again so
    /// it names this exe. `set` otherwise runs only on a prefs save, so after
    /// a reinstall to another folder (an earlier product
    /// rename moved it) the value kept pointing at a deleted exe and the app
    /// silently stopped starting. Idempotent; never turns it on when off.
    pub fn refresh(enabled: bool) {
        if enabled {
            if let Err(e) = set(true) {
                eprintln!("[autostart] could not refresh the Run value: {e}");
            }
        }
    }
}

// ---------------------------------------------------------------- entry

pub fn run() {
    // Before anything else starts: a second launch only brings this one's
    // window forward and exits (one tray icon, one hook).
    let instance = crate::single_instance::win::claim_or_exit();
    let appdata = std::env::var("APPDATA").ok();
    let path = Prefs::default_path(appdata.as_deref());
    // D240: a restore that waits, before anything opens a store.
    let restored = match crate::backup::apply(&notes::app_dir(appdata.as_deref())) {
        Ok(r) => r,
        Err(e) => return say_half_restored(&e),
    };
    // What a crash left of a save, notes and meetings in it: before the first save.
    let ad = appdata.as_deref();
    let (notes_at, meetings_at) = (notes::default_dir(ad), meetings::store::default_dir(ad));
    for dir in [notes::app_dir(ad), notes_at, meetings_at] {
        murmur_core::files::remove_leftovers(&dir);
    }
    let (mut prefs, outcome) = Prefs::load(&path);
    if let LoadOutcome::Corrupt(bak) = &outcome {
        eprintln!("[prefs] corrupt prefs moved to {}", bak.display());
    }
    let open_window = prefs.opens_window_at_start() || restored.is_some();
    let creds = credentials::system_store();
    let usage_path = crate::cloud::usage_path(appdata.as_deref());
    // D28, once: a D18 provider list becomes the single OpenRouter config,
    // other providers' keys leave Credential Manager (before any router or
    // key load sees them).
    let migrated = crate::cloud::migrate_d28(&mut prefs.developer, &*creds, &usage_path);
    // D121: a saved own AI server needs no consent (older files may lack it).
    let implied = crate::openrouter::imply_own_server_consent(
        &mut prefs.developer.cloud,
        now_unix_ms(),
        credentials::key_state(&*creds, credentials::CUSTOM).set,
    );
    // D177: each function's engine, once, from the old lists.
    let functions = crate::functions::migrate(
        &mut prefs,
        BuildCaps::current(),
        credentials::key_state(&*creds, credentials::OPENROUTER).set,
    );
    if migrated.is_some() || implied || functions {
        if let Err(e) = prefs.save(&path) {
            eprintln!("[cloud] could not save the migrated settings: {e}");
        }
    }
    if restored.as_ref().is_some_and(|r| r.ok) {
        // The restored setting may be off where the entry is there.
        let _ = autostart::set(prefs.launch_at_login);
    }
    autostart::refresh(prefs.launch_at_login);
    let prefs = Arc::new(RwLock::new(prefs));
    let history =
        match crate::history::History::open(&crate::history::default_path(appdata.as_deref())) {
            Ok(h) => Some(Arc::new(Mutex::new(h))),
            Err(e) => {
                eprintln!("[history] disabled: {e}");
                None
            }
        };
    let suggestions = Arc::new(Mutex::new(SuggestionStore::open(&sugg::default_path(
        appdata.as_deref(),
    ))));
    let recent_apps = Arc::new(Mutex::new(RecentAppStore::open(
        &recent_apps::default_path(appdata.as_deref()),
    )));
    let mut stats = InsightsStore::open(&insights::default_path(appdata.as_deref()));
    if !stats.data.backfilled {
        // First run: start from the transcripts already kept. Attempted
        // once only: a later retry would count live-recorded rows twice.
        if let Some(h) = &history {
            match stats.backfill_once(&h.lock().unwrap(), &insights::local_date) {
                Ok(n) => eprintln!("[insights] counted {n} existing transcripts"),
                Err(e) => eprintln!("[insights] backfill: {e}"),
            }
        }
        stats.data.backfilled = true;
        if let Err(e) = stats.save() {
            eprintln!("[insights] {e}");
        }
    }
    let insights_store = Arc::new(Mutex::new(stats));
    // Notes: the pre-Notes Scratchpad file moves into notes\ (once).
    let notes_dir = notes::default_dir(appdata.as_deref());
    match notes::migrate_scratchpad(&notes::app_dir(appdata.as_deref()), &notes_dir) {
        Ok(true) => eprintln!("[notes] moved scratchpad.txt into {}", notes_dir.display()),
        Ok(false) => {}
        Err(e) => eprintln!("[notes] could not move scratchpad.txt: {e}"),
    }
    let debug_path = debug_log::default_path(appdata.as_deref());
    let debug = Arc::new(DebugLog::file(
        debug_path.clone(),
        prefs.read().unwrap().developer.debug_log,
    ));
    debug_log::install(debug.clone());
    if let Some(m) = &migrated {
        // Ids and counts only (never a key).
        debug_log::event(
            "cloud_migrate_d28",
            &format!(
                "removed={} moved_key={} deleted_keys={} key_errors={} cloud_disabled={} model_changed={}",
                m.report.removed.len(),
                m.keys.moved_from.is_some(),
                m.keys.deleted.len(),
                m.keys.errors.len(),
                m.report.cloud_disabled,
                m.report.model_to.is_some()
            ),
        );
    }
    // The model catalogue's cache (public data; fetched only when the
    // OpenRouter page opens or a cloud use is on).
    #[cfg(feature = "cloud")]
    murmur_cloud::catalog::set_default_store(Some(Arc::new(murmur_cloud::CatalogStore::new(
        crate::cloud::catalog_cache_path(appdata.as_deref()),
    ))));

    // The server's team dictionary: the cached copy until the first fetch.
    {
        let dev = prefs.read().unwrap().developer.clone();
        let v = crate::team_dictionary::cached(&dev, &crate::team_dictionary::cache_path(&path));
        prefs.write().unwrap().team_dictionary = crate::team_dictionary::to_dict(&v.entries);
    }

    tauri::Builder::default()
        // No raw keyboard input in our process: likely why the hook missed
        // keys going to our own windows (hotkeys::raw_input).
        .device_event_filter(device_event_filter(raw_input::APP_DEVICE_EVENTS))
        .manage(AppState {
            prefs: prefs.clone(),
            path,
            appdata: appdata.clone(),
            hook: Mutex::new(None),
            core: OnceLock::new(),
            setup_server: SetupServers::default(),
            router: OnceLock::new(),
            dictating: OnceLock::new(),
            controller: OnceLock::new(),
            input: OnceLock::new(),
            overlay_link: Arc::new(Mutex::new(None)),
            history: history.clone(),
            insights: insights_store.clone(),
            suggestions: suggestions.clone(),
            recent_apps: recent_apps.clone(),
            suggest_item: OnceLock::new(),
            creds,
            usage_path,
            debug: debug.clone(),
            debug_path,
            notes: Arc::new(AutoSave::new(
                NoteStore::new(notes_dir),
                notes::SAVE_DEBOUNCE_MS,
            )),
            started: Instant::now(),
            downloads: Arc::new(crate::model_download::Downloads::default()),
            meetings: OnceLock::new(),
            meeting_item: OnceLock::new(),
            meeting_detect: OnceLock::new(),
            overlay_state: Arc::new(Mutex::new(OverlayState::Resting)),
            api_keys: Arc::new(Mutex::new(crate::local_api::KeyStore::open(
                crate::local_api::keys_path(appdata.as_deref()),
            ))),
            #[cfg(feature = "local-api")]
            local_api: OnceLock::new(),
            paint: Arc::new(crate::overlay::PaintWatch::default()),
        })
        .manage(Restore::new(restored))
        .invoke_handler(tauri::generate_handler![
            get_prefs,
            keyboard_language,
            set_prefs,
            list_microphones,
            list_voices,
            get_model_status,
            setup_server_snapshot,
            setup_server_restore,
            setup_ai_server_restore,
            setup_server_forget,
            overlay_action,
            overlay_theme,
            history_list,
            history_delete,
            history_clear,
            history_copy,
            history_retry,
            insights_get,
            insights_reset,
            clipboard_copy,
            note_load,
            note_edit,
            note_flush,
            note_list,
            note_create,
            note_delete,
            note_set_pinned,
            note_export,
            note_open,
            suggestions_list,
            suggestion_accept,
            suggestion_dismiss,
            suggestions_dismiss_many,
            app_style_choices,
            recent_apps_clear,
            dictionary_import,
            dictionary_export,
            dictionary_export_text,
            pick_path,
            open_external,
            model_catalog,
            lid_model_present,
            llm_backend,
            machine_fit,
            whisper_backend,
            model_download_start,
            server_models,
            server_model_download,
            model_import_start,
            model_folder_scan,
            model_folder_import,
            org_view,
            org_connect,
            org_apply,
            org_install_model,
            model_download_cancel,
            model_delete,
            voice_action_try,
            voice_action_template,
            voice_action_test,
            plugins_export,
            plugin_secret_state,
            plugin_secret_set,
            webhook_key_state,
            webhook_key_set,
            webhook_keys_missing,
            plugins_import_preview,
            plugins_import,
            server_plugins,
            server_plugin_add,
            hotkey_capture_start,
            hotkey_capture_stop,
            dev_get,
            dev_validate,
            dev_set,
            dev_test_connection,
            dev_test_session,
            setup_readiness,
            admin_status,
            admin_list_keys,
            admin_create_key,
            admin_revoke_key,
            team_dictionary_refresh,
            team_dictionary_add,
            team_dictionary_remove,
            dev_route_status,
            dev_cloud_set_key,
            dev_cloud_clear_key,
            dev_cloud_set_custom_key,
            dev_cloud_clear_custom_key,
            dev_or_custom_models,
            dev_custom_cleanup_address,
            dev_cloud_usage,
            dev_cloud_reset_usage,
            dev_or_get,
            dev_or_catalog,
            dev_or_catalog_status,
            dev_or_refresh_catalog,
            dev_or_key_info,
            dev_or_set_model,
            dev_or_set_stt,
            dev_or_set_cleanup,
            dev_or_set_custom_cleanup,
            dev_or_set_cleanup_timeouts,
            dev_cleanup_set_engines,
            dev_functions_get,
            dev_function_set,
            whats_new_seen,
            whats_new_notes,
            update_state,
            update_install,
            update_cancel,
            dev_meeting_routes_set,
            dev_or_set_privacy,
            dev_or_set_budget,
            dev_or_ack_notice,
            dev_or_test_stt,
            dev_or_test_cleanup,
            dev_or_cleanup_status,
            debug_log_status,
            debug_log_set,
            debug_log_clear,
            debug_log_open_folder,
            backup_save,
            backup_open,
            backup_cancel,
            backup_restore,
            backup_outcome,
            meeting_state,
            meeting_toggle,
            meeting_list,
            meeting_get,
            meeting_copy,
            meeting_delete,
            meeting_rename,
            meeting_name_speaker,
            meeting_retry,
            meeting_set_language,
            meeting_set_context,
            meeting_summarise,
            meeting_ask,
            meeting_ask_cancel,
            meeting_question_delete,
            summary_prompt_default,
            meeting_prompt_answer,
            meeting_prompt_fit,
            plugin_popup_fit,
            local_api_get,
            local_api_set,
            local_api_create_key,
            local_api_remove_key
        ])
        .on_window_event(|window, event| {
            if window.label() == SETTINGS {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                    // An open setup stays, without Keep: its keys don't.
                    window.state::<AppState>().setup_server.forget();
                    let _ = window.emit("setup:forgotten", ());
                }
            }
            // Save on close: the page sent its last edit already.
            if window.label() == SCRATCHPAD && matches!(event, WindowEvent::Destroyed) {
                let st = window.app_handle().state::<AppState>();
                // Whichever note it showed (one window, one note at a time).
                let notes = st.notes.clone();
                std::thread::spawn(move || log_note_writes(notes.flush_all()));
            }
        })
        .setup(move |app| {
            let _ = MAIN_THREAD.set(std::thread::current().id());
            let handle = app.handle().clone();
            start_team_refresh(&handle);
            let h = handle.clone();
            instance.listen(move || show_settings(&h));

            let (model_item, llm_item) = build_tray(app)?;

            // Overlay.
            if let Some(w) = app.get_webview_window(OVERLAY) {
                make_overlay_passive(&w);
                position_overlay(&w);
                watch_display_changes(&w);
            }

            // Controller + hook.
            let (tx, rx) = mpsc::channel::<Input>();
            let _ = app.state::<AppState>().input.set(tx.clone());
            let overlay_state = app.state::<AppState>().overlay_state.clone();
            spawn_hover_watch(
                handle.clone(),
                overlay_state.clone(),
                app.state::<AppState>().overlay_link.clone(),
            );
            let platform = Arc::new(WinPlatform {
                app: handle.clone(),
                capture: Mutex::new(None),
                ducker: Ducker::spawn(),
                overlay_state,
                tts: crate::tts::Tts::default(),
            });
            let caps = BuildCaps::current();
            let local = start_local_engine(app, &model_item, &llm_item, &prefs, appdata.as_deref());
            let (router, dev) = build_router(app, caps, local, &prefs, appdata.as_deref());
            probe_in_background(&handle);
            // A cloud use is on: keep the catalogue (model paths, prices)
            // current. Never while both uses are off.
            if caps.cloud && (dev.cloud_effective(caps) || dev.cleanup_effective(caps)) {
                refresh_catalog_in_background(&handle, false);
            }
            let start = Instant::now();
            let mut controller = Controller::new(
                platform.clone(),
                router,
                prefs.clone(),
                tx.clone(),
                Box::new(move || start.elapsed().as_millis() as u64),
            );
            if let Some(h) = history.clone() {
                controller = controller.with_history(h);
            }
            // Our own windows (Scratchpad) are style Other and never
            // watched for edits.
            if let Ok(exe) = std::env::current_exe() {
                controller = controller.with_own_exe(&exe.to_string_lossy());
            }
            controller = controller
                .with_insights(insights_store.clone())
                .with_suggestions(suggestions.clone())
                .with_recent_apps(recent_apps.clone())
                .with_debug_log(debug.clone())
                .with_credentials(app.state::<AppState>().creds.clone());
            let pending = suggestions.lock().unwrap().data.pending.len();
            show_suggestion_count(&handle, pending);
            let dictating = controller.dictating_flag();
            let _ = app.state::<AppState>().dictating.set(dictating.clone());
            // D51: a hidden Notetaker starts nothing (no recorder, no
            // resumed transcription, no call detector); its meetings on
            // disk stay as they are.
            if meetings::NOTETAKER_ENABLED {
                // Never cancelled: Esc belongs to a dictation.
                let runner = controller.action_runner(Default::default());
                let m = setup_meetings(&handle, dictating.clone(), runner);
                let _ = app.state::<AppState>().meetings.set(m.clone());
                setup_meeting_detection(&handle, m);
            }
            let _ = app
                .state::<AppState>()
                .controller
                .set(controller.spawn(rx)?);

            #[cfg(feature = "local-api")]
            start_local_api(&handle);
            install_hotkeys(app, &prefs, dictating, tx, start)?;

            spawn_note_saver(handle.clone());
            #[cfg(feature = "tls")]
            start_updates(&handle);
            platform.overlay(&OverlayState::Resting);
            if open_window {
                show_settings(&handle);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build Tauri app")
        .run(|app, event| match event {
            RunEvent::Ready => check_raw_keyboard(),
            // Closing the settings window must not quit the tray app.
            RunEvent::ExitRequested {
                api, code: None, ..
            } => api.prevent_exit(),
            RunEvent::Exit => {
                let st = app.state::<AppState>();
                // Beside the rest: Windows shutting down leaves seconds.
                std::thread::scope(|s| {
                    s.spawn(|| st.keep_dictation());
                    // Quit with the Scratchpad open: its last edits.
                    log_note_writes(st.notes.flush_all());
                    // Nothing listens once the app is gone (D201).
                    crate::local_api::remove_discovery(&crate::local_api::discovery_path(
                        st.appdata.as_deref(),
                    ));
                    // A recording is kept and transcribed next start.
                    if let Some(m) = st.meetings.get() {
                        m.shutdown();
                    }
                });
                st.finish_saves();
            }
            _ => {}
        });
}
/// The tray icon and its menu; returns the model and AI cleanup lines,
/// which the engine's status updates.
fn build_tray(app: &tauri::App) -> tauri::Result<(MenuItem<tauri::Wry>, MenuItem<tauri::Wry>)> {
    let model_item = MenuItem::with_id(app, "model", "Speech model: loading…", true, None::<&str>)?;
    let llm_item = MenuItem::with_id(app, "llm", "AI cleanup: off", true, None::<&str>)?;
    let suggest_item = MenuItem::with_id(
        app,
        "suggestions",
        "No dictionary suggestions",
        false,
        None::<&str>,
    )?;
    let _ = app
        .state::<AppState>()
        .suggest_item
        .set(suggest_item.clone());
    let sep0 = PredefinedMenuItem::separator(app)?;
    let meeting_item = MenuItem::with_id(
        app,
        "meeting",
        "Start meeting recording",
        true,
        None::<&str>,
    )?;
    let _ = app
        .state::<AppState>()
        .meeting_item
        .set(meeting_item.clone());
    let scratch = MenuItem::with_id(app, "scratchpad", "Notes…", true, None::<&str>)?;
    let notes_item = MenuItem::with_id(app, "notes", "Notes…", true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Settings…", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Murmur", true, None::<&str>)?;
    let mut items: Vec<&dyn IsMenuItem<tauri::Wry>> =
        vec![&model_item, &llm_item, &suggest_item, &sep0];
    // D51: no "Start meeting recording" line while it is hidden.
    if meetings::NOTETAKER_ENABLED {
        items.push(&meeting_item);
    }
    items.extend([
        &scratch as &dyn IsMenuItem<tauri::Wry>,
        &notes_item,
        &open,
        &sep,
        &quit,
    ]);
    let menu = Menu::with_items(app, &items)?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip(app.state::<AppState>().prefs.read().unwrap().tray_tip())
        .menu(&menu)
        .on_menu_event(|app, ev| match ev.id.as_ref() {
            "open" | "model" | "llm" => show_settings(app),
            "suggestions" => {
                show_settings(app);
                let _ = app.emit_to(SETTINGS, "settings:tab", "dictionary");
            }
            "meeting" => {
                let h = app.clone();
                let _ = std::thread::Builder::new()
                    .name("murmur-meeting-toggle".into())
                    .spawn(move || toggle_meeting(&h, None));
            }
            "scratchpad" => show_scratchpad(app),
            "notes" => show_notes_window(app, "view=notes".into()),
            "quit" => {
                let app = app.clone();
                std::thread::spawn(move || {
                    app.state::<AppState>().keep_dictation();
                    app.exit(0);
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                show_settings(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok((model_item, llm_item))
}

/// Local engine (client builds): load in the background; the tray notice
/// tracks it. Server-only builds have no model slot.
fn start_local_engine(
    app: &tauri::App,
    model_item: &MenuItem<tauri::Wry>,
    llm_item: &MenuItem<tauri::Wry>,
    prefs: &RwLock<Prefs>,
    appdata: Option<&str>,
) -> Option<Arc<MurmurCoreAdapter>> {
    let handle = app.handle().clone();
    let local = BuildCaps::current().local.then(MurmurCoreAdapter::new);
    if let Some(core) = &local {
        let h = handle.clone();
        let item = model_item.clone();
        core.on_status(move |st| apply_model_status(&h, &item, st));
        let h = handle.clone();
        let item = llm_item.clone();
        core.on_llm_status(move |st| apply_llm_status(&h, &item, st));
        let h = handle.clone();
        core.on_language_status(move |st| {
            let _ = h.emit_to(SETTINGS, "model:hebrew", st);
        });
        let p = prefs.read().unwrap().clone();
        if want_local(&p) {
            core.load(ModelSpec::from_prefs(&p, appdata));
            core.load_language(LanguageSpec::from_prefs(&p, appdata));
            core.load_llm(LlmSpec::from_prefs(&p, appdata));
        } else {
            let _ =
                model_item.set_text("Speech model: loads on demand if the server is unreachable");
        }
        let _ = app.state::<AppState>().core.set(core.clone());
    } else {
        let _ = model_item.set_text("Speech: your murmur-server (no local model)");
        let _ = llm_item.set_text("AI cleanup: on the server");
    }
    local
}

/// Every dictation goes through the router (D17).
fn build_router(
    app: &tauri::App,
    caps: BuildCaps,
    local: Option<Arc<MurmurCoreAdapter>>,
    prefs: &RwLock<Prefs>,
    appdata: Option<&str>,
) -> (Arc<RouterAdapter>, DevSettings) {
    let handle = app.handle().clone();
    let dev = prefs.read().unwrap().developer.clone();
    let (cfg, off) = match router_adapter::router_config(&dev, caps) {
        Ok(cfg) => (cfg, dev.clone()),
        Err(e) => {
            eprintln!("[developer] invalid settings, every function off: {e}");
            debug_log::event("settings", &format!("invalid developer settings: {e}"));
            // D177: nothing runs (never this PC silently) until fixed; the
            // Functions page shows why.
            let off = crate::functions::all_off();
            prefs.write().unwrap().developer.cloud_notice = Some(format!(
                "Your engine settings couldn't be used ({e}), so every function is off."
            ));
            let cfg = router_adapter::router_config(&off, caps).expect("all-off router config");
            (cfg, off)
        }
    };
    let router = RouterAdapter::new(cfg, local, router_adapter::remote_factory());
    router.set_off(&off);
    {
        let p = prefs.read().unwrap();
        router.set_on_demand_with(
            on_demand_spec(&p, appdata),
            LanguageSpec::from_prefs(&p, appdata),
        );
    }
    // D18: the key from Credential Manager, last counters from disk.
    {
        let st = app.state::<AppState>();
        router.load_cloud_keys(&*st.creds);
        refresh_debug_secrets(&st, &dev);
        if router.cloud_capabilities().cloud {
            if let Some(u) = crate::cloud::load_usage(&st.usage_path) {
                router.router().set_cloud_usage(u);
            }
        }
    }
    {
        let h = handle.clone();
        let r = Arc::downgrade(&router);
        router.on_route(move |last| {
            // D138: no S/L badge; C and cloud failures always (C7).
            if last.always_badge() {
                let _ = h.emit_to(OVERLAY, "dictation:route", last.badge());
            }
            if let Some(r) = r.upgrade() {
                if last.engine.as_deref() == Some("cloud")
                    || last.llm_engine.as_deref() == Some("cloud")
                {
                    persist_usage_soon(&h, &r);
                }
                let _ = h.emit_to(SETTINGS, "dev:route", r.route_view());
            }
        });
    }
    let _ = app.state::<AppState>().router.set(router.clone());
    (router, dev)
}

/// The keyboard hook, and the thread that forwards its actions to the
/// controller.
fn install_hotkeys(
    app: &tauri::App,
    prefs: &RwLock<Prefs>,
    dictating: Arc<std::sync::atomic::AtomicBool>,
    tx: mpsc::Sender<Input>,
    start: Instant,
) -> tauri::Result<()> {
    let (hk_tx, hk_rx) = mpsc::channel();
    let bindings = prefs.read().unwrap().hotkey_bindings();
    match hotkeys::win::install(bindings, dictating, hk_tx) {
        Ok(h) => {
            *app.state::<AppState>().hook.lock().unwrap() = Some(h);
        }
        Err(e) => {
            eprintln!("[hotkeys] {e}");
            debug_log::event("hotkeys", &e.to_string());
        }
    }
    std::thread::Builder::new()
        .name("murmur-hotkey-fwd".into())
        .spawn(move || {
            for action in hk_rx {
                // D92: stamped on arrival on the controller's clock
                // (this thread only forwards), so key timing
                // survives a busy controller.
                let at_ms = start.elapsed().as_millis() as u64;
                if tx.send(Input::HotkeyAt { action, at_ms }).is_err() {
                    break;
                }
            }
        })?;

    Ok(())
}

/// Tauri's filter for a [`raw_input::DeviceEvents`] choice.
fn device_event_filter(d: raw_input::DeviceEvents) -> DeviceEventFilter {
    match d {
        raw_input::DeviceEvents::Off => DeviceEventFilter::Always,
        raw_input::DeviceEvents::WhileFocused => DeviceEventFilter::Unfocused,
        raw_input::DeviceEvents::Always => DeviceEventFilter::Never,
    }
}

/// Once the event loop runs: a raw keyboard registration in our process
/// likely keeps the dictation key from working in our own windows; say so
/// in the console and debug logs (hotkeys::raw_input).
fn check_raw_keyboard() {
    if hotkeys::win::raw_keyboard_registered() == Some(true) {
        eprintln!("[hotkeys] {}", raw_input::KEYBOARD_REGISTERED);
        debug_log::event("hotkeys", raw_input::KEYBOARD_REGISTERED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_turns_device_events_off() {
        assert_eq!(
            device_event_filter(raw_input::APP_DEVICE_EVENTS),
            DeviceEventFilter::Always
        );
    }

    #[test]
    fn overlay_may_open_only_the_listed_settings_pages() {
        for p in OVERLAY_SETTINGS_PAGES {
            assert_eq!(overlay_settings_page(Some(p)), Ok(*p));
        }
        assert!(overlay_settings_page(Some("settings-developer")).is_err());
        assert!(overlay_settings_page(Some("")).is_err());
        assert!(overlay_settings_page(None).is_err());
    }

    #[test]
    fn notes_window_url_is_scratchpad_html_with_the_note_in_the_query() {
        // What tauri does with `WebviewUrl::App`: the app URL (on Windows
        // http://tauri.localhost/) joined with the page.
        let base = tauri::Url::parse("http://tauri.localhost/").unwrap();
        let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/dist");
        for query in ["note=scratchpad", "note=n-1731500000000", "view=notes"] {
            let url = base.join(&notes::window_page(query)).unwrap();
            assert_eq!(url.path(), "/scratchpad.html");
            assert_eq!(url.query(), Some(query));
            assert!(
                dist.join(&url.path()[1..]).is_file(),
                "{url} not in ui/dist"
            );
        }
        // The asset protocol drops `?…`; the page's script and styles ship
        // next to it.
        let html = std::fs::read_to_string(dist.join("scratchpad.html")).unwrap();
        for file in [
            "scratchpad.js",
            "scratchpad.css",
            "theme.css",
            "components.css",
        ] {
            assert!(html.contains(&format!("\"{file}\"")), "{file} not linked");
            assert!(dist.join(file).is_file(), "{file} not in ui/dist");
        }
    }

    #[test]
    fn notes_window_starts_in_the_theme_pref() {
        use crate::prefs::Theme as Pref;
        use tauri::window::Color;
        use tauri::Theme::{Dark, Light};
        let dark = Color(0x20, 0x20, 0x20, 0xff);
        let light = Color(0xf5, 0xf4, 0xf0, 0xff);
        // The pref wins over Windows' app mode.
        assert_eq!(notes_window_background(Pref::Light, Some(Dark)), light);
        assert_eq!(notes_window_background(Pref::Dark, Some(Light)), dark);
        assert_eq!(notes_window_theme(Pref::Light), Some(Light));
        assert_eq!(notes_window_theme(Pref::Dark), Some(Dark));
        // `system` follows Windows; dark when it is unknown.
        assert_eq!(notes_window_theme(Pref::System), None);
        assert_eq!(notes_window_background(Pref::System, Some(Light)), light);
        assert_eq!(notes_window_background(Pref::System, Some(Dark)), dark);
        assert_eq!(notes_window_background(Pref::System, None), dark);
    }
}
