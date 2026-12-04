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
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_SETTINGCHANGE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST,
};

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
    /// Setup re-run (D95): the server as saved when setup opened.
    setup_server: Mutex<Option<crate::dev_settings::ServerSnapshot>>,
    /// Every dictation goes through this (D17, invariant I1).
    router: OnceLock<Arc<RouterAdapter>>,
    /// Controller's "dictation running" flag (Test session must not race it).
    dictating: OnceLock<Arc<std::sync::atomic::AtomicBool>>,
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
    notes: Arc<Mutex<AutoSave>>,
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
    /// Did the bar's page paint after a show (`overlay_action` ready /
    /// painted).
    paint: Arc<crate::overlay::PaintWatch>,
}

fn hwnd_of(w: &WebviewWindow) -> Option<HWND> {
    w.hwnd().ok().map(|h| HWND(h.0 as _))
}

// ---------------------------------------------------------------- platform

struct WinPlatform {
    app: AppHandle,
    capture: Mutex<Option<Capture>>,
    ducker: Ducker,
    /// Last state sent to the pill (the hover watcher reads it).
    overlay_state: Arc<Mutex<OverlayState>>,
    /// Read aloud: the system voice.
    tts: crate::tts::Tts,
}

impl Platform for WinPlatform {
    fn play(&self, s: Sound) {
        crate::sounds::win::play(s);
    }

    fn duck(&self) {
        self.ducker.duck(0.0);
    }

    fn unduck(&self) {
        self.ducker.restore();
    }

    fn snapshot_context(&self) -> Option<RawSnapshot> {
        uia::snapshot(Duration::from_millis(300), true)
    }

    fn start_capture(&self, device: Option<String>, sink: AudioSink) -> Result<(), String> {
        self.start_capture_reporting(device, sink, Box::new(|_| {}))
    }

    fn start_capture_reporting(
        &self,
        device: Option<String>,
        sink: AudioSink,
        on_error: crate::controller::CaptureError,
    ) -> Result<(), String> {
        let c = Capture::start(device, sink, Arc::from(on_error))?;
        *self.capture.lock().unwrap() = Some(c);
        Ok(())
    }

    fn stop_capture(&self) {
        if let Some(c) = self.capture.lock().unwrap().take() {
            c.stop();
        }
    }

    fn paste(&self, text: &str, prefs: &Prefs) -> Result<(), String> {
        paste::win::paste(text, &PasteOptions::from_prefs(prefs))
    }

    fn overlay(&self, st: &OverlayState) {
        let new_dictation = {
            let mut cur = self.overlay_state.lock().unwrap();
            let started = crate::overlay::starts_dictation(&cur, st);
            *cur = st.clone();
            started
        };
        // The state goes to the page before the window is shown, so the
        // page has laid it out by the time the window is up.
        let _ = self.app.emit_to(OVERLAY, "dictation:status", st);
        // D75: setup's "try it" step shows listening / working / why it
        // failed in the window the user is looking at, not only on the pill.
        let _ = self.app.emit_to(SETTINGS, "dictation:status", st);
        sync_overlay(&self.app, new_dictation);
    }

    fn level(&self, level: f32) {
        let _ = self.app.emit_to(OVERLAY, "audio:level", level);
    }

    fn max_duration_warning(&self, remaining_ms: u64) {
        let _ = self
            .app
            .emit_to(OVERLAY, "dictation:max-warning", remaining_ms);
    }

    fn preview(&self, text: &str) {
        let _ = self.app.emit_to(OVERLAY, "dictation:preview", text);
    }

    fn live_route(&self, label: Option<&crate::core_api::LiveRouteLabel>) {
        let _ = self.app.emit_to(OVERLAY, "dictation:live-route", label);
    }

    fn send_key(&self, key: crate::core_api::PasteKey) -> Result<(), String> {
        use crate::core_api::PasteKey;
        use crate::input::{vk, Stroke};
        let code = match key {
            PasteKey::Enter => vk::RETURN,
            PasteKey::Tab => vk::TAB,
            PasteKey::Break => return Ok(()),
        };
        let s = [Stroke::down(code), Stroke::up(code)];
        if crate::input::win::send(&s) == s.len() {
            Ok(())
        } else {
            Err(format!("could not send {key:?}"))
        }
    }

    fn copy_text(&self, text: &str) -> Result<(), String> {
        paste::win::copy_text(text)
    }

    fn keyboard_language(&self) -> Option<String> {
        crate::keyboard_language::win::foreground_language().map(String::from)
    }

    fn keyboard_languages(&self) -> Vec<String> {
        crate::keyboard_language::win::installed_languages()
    }

    fn engine_badge(&self, badge: &crate::router_adapter::Badge) {
        let _ = self.app.emit_to(OVERLAY, "dictation:route", Some(badge));
    }

    fn speak(
        &self,
        text: &str,
        lang: &str,
        voice: &str,
        rate: f64,
        done: crate::controller::SpeechDone,
    ) {
        self.tts.speak(text, lang, voice, rate, done);
    }

    fn play_audio(&self, audio: Vec<u8>, done: crate::controller::SpeechDone) {
        self.tts.play_audio(audio, done);
    }

    fn voices(&self) -> Vec<crate::tts::VoiceInfo> {
        crate::tts::voices()
    }

    fn stop_speech(&self) {
        self.tts.stop();
    }

    fn pause_speech(&self, paused: bool) {
        self.tts.pause(paused);
    }

    fn focus_target(&self) -> Option<paste::FocusTarget> {
        use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let (hwnd, exe, _) = uia::foreground_app();
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        Some(paste::FocusTarget {
            hwnd: hwnd.0 as usize,
            pid,
            exe: crate::context::exe_name(&exe),
        })
    }

    fn focused_is_password(&self) -> Option<bool> {
        uia::focused_is_password(Duration::from_millis(300))
    }

    fn wait_shortcut_released(&self) {
        paste::win::wait_modifiers_released(Duration::from_millis(1000));
    }

    fn capture_selection(&self) -> Result<Option<String>, String> {
        // UIA first (no clipboard traffic); Ctrl+C only when the control has
        // no TextPattern or UIA hangs. Bounded well under SELECTION_WAIT.
        crate::context::resolve_selection(
            uia::selection(Duration::from_millis(800)),
            paste::win::copy_selection,
        )
    }

    fn field_reader(&self) -> Option<Box<dyn crate::learn::FieldReader>> {
        uia::field_reader().map(|r| Box::new(r) as Box<dyn crate::learn::FieldReader>)
    }

    fn toggle_meeting(&self) {
        // Read the app in front now (the user is in the call), start or
        // stop off the controller thread (opening the devices takes time).
        let own = std::env::current_exe()
            .map(|e| crate::context::exe_name(&e.to_string_lossy()))
            .unwrap_or_default();
        let front = self
            .focus_target()
            .and_then(|t| meetings::front_app(&t.exe, &own));
        let h = self.app.clone();
        let _ = std::thread::Builder::new()
            .name("murmur-meeting-toggle".into())
            .spawn(move || toggle_meeting(&h, front));
    }

    fn history_changed(&self) {
        let _ = self.app.emit_to(SETTINGS, "history:changed", ());
    }

    fn retry_finished(&self, row: i64, result: &Result<(), String>) {
        let _ = self.app.emit_to(
            SETTINGS,
            "history:retry",
            serde_json::json!({ "id": row, "error": result.as_ref().err() }),
        );
    }

    fn action_steps(
        &self,
        action: &str,
        steps: &[crate::voice_actions::StepResult],
        retry: bool,
        spoken: bool,
    ) {
        let _ = self.app.emit_to(
            SETTINGS,
            "voice-action:steps",
            crate::voice_actions::steps_payload(action, steps, retry, spoken),
        );
    }

    fn show_popup(&self, text: &str) {
        show_plugin_popup(&self.app, text);
    }

    fn insights_changed(&self) {
        let _ = self.app.emit_to(SETTINGS, "insights:changed", ());
    }

    fn suggestions_changed(&self, pending: usize) {
        show_suggestion_count(&self.app, pending);
    }

    fn open_scratchpad(&self) {
        show_scratchpad(&self.app);
    }

    fn view_changes(&self, row: Option<i64>) {
        show_settings(&self.app);
        let _ = self.app.emit_to(SETTINGS, "transforms:view", row);
    }

    fn open_new_note(&self) -> bool {
        let st = self.app.state::<AppState>();
        let created = st.notes.lock().unwrap().create();
        let id = match created {
            Ok(id) => id,
            Err(e) => {
                eprintln!("[notes] new note: {e}");
                debug_log::event("notes", &format!("new note: {e}"));
                return false;
            }
        };
        show_notes_window(&self.app, format!("note={id}"));
        // The dictation pastes only into the window it started in (S13), so
        // start it once the note window is in front.
        let deadline = Instant::now() + Duration::from_millis(2000);
        while Instant::now() < deadline {
            let front = self
                .app
                .get_webview_window(SCRATCHPAD)
                .is_some_and(|w| w.is_focused().unwrap_or(false));
            if front {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        eprintln!("[notes] the new note's window did not come to the front");
        false
    }
}

/// Non-intrusive notice: a tray line (and a Settings badge via the event);
/// no toast, no focus change. Accepting happens in Settings → Dictionary.
fn show_suggestion_count(app: &AppHandle, pending: usize) {
    let state = app.state::<AppState>();
    if let Some(item) = state.suggest_item.get() {
        let text = match pending {
            0 => "No dictionary suggestions".to_string(),
            1 => "1 dictionary suggestion…".to_string(),
            n => format!("{n} dictionary suggestions…"),
        };
        let _ = item.set_text(text);
        let _ = item.set_enabled(pending > 0);
    }
    let _ = app.emit_to(SETTINGS, "suggestions:changed", pending);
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

#[tauri::command]
fn set_prefs(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    prefs: Prefs,
) -> Result<(), String> {
    save_prefs(&app, &state, prefs)
}

/// Validate, save and apply new prefs (reloads the model when its choice
/// changed). `set_prefs` and a finished model download use it.
fn save_prefs(app: &AppHandle, state: &AppState, mut prefs: Prefs) -> Result<(), String> {
    // The Developer tab saves its own section (dev_set); a General/AI save
    // from a page loaded earlier must not roll it back.
    prefs.developer = state.prefs.read().unwrap().developer.clone();
    // Whatever the page sent, what is saved now is the current schema.
    prefs.prefs_rev = crate::prefs::PREFS_REV;
    prefs.dictionary = crate::dictionary::normalize(prefs.dictionary);
    prefs.transforms.normalize();
    // Rev 10: a page or an older build may still send D105's webhook fields.
    prefs.take_legacy_webhook();
    prefs.validate()?;
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    if let Some(h) = state.hook.lock().unwrap().as_ref() {
        h.set_bindings(prefs.hotkey_bindings());
    }
    // A new push-to-talk shortcut: the resting tooltip names it (a model
    // problem's tooltip stays until the model is fixed).
    if prefs.shortcuts.ptt != state.prefs.read().unwrap().shortcuts.ptt && model_ready(state) {
        if let Some(t) = app.tray_by_id("main") {
            let _ = t.set_tooltip(Some(prefs.tray_tip()));
        }
    }
    let _ = autostart::set(prefs.launch_at_login);
    let (reload, reload_llm) = {
        let old = state.prefs.read().unwrap();
        (
            core_adapter::needs_reload(&old, &prefs) || !model_ready(state),
            core_adapter::needs_llm_reload(&old, &prefs) || llm_wanted_but_down(state, &prefs),
        )
    };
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
            if core_adapter::needs_reload(&state.prefs.read().unwrap(), &prefs) {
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
    let always_changed =
        prefs.show_murmur_bar_always != state.prefs.read().unwrap().show_murmur_bar_always;
    put_prefs(state, prefs);
    if always_changed {
        sync_overlay(app, false);
    }
    show_suggestion_count(app, pending);
    Ok(())
}

// ------------------------------------------------- history tab

fn history_db(state: &AppState) -> Result<&Arc<Mutex<History>>, String> {
    state
        .history
        .as_ref()
        .ok_or_else(|| "history is unavailable (see the log)".to_string())
}

#[tauri::command]
fn history_list(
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
fn history_retry(state: tauri::State<'_, AppState>, id: i64) -> Result<(), String> {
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
fn history_delete(state: tauri::State<'_, AppState>, id: i64) -> Result<bool, String> {
    history_db(&state)?
        .lock()
        .unwrap()
        .delete(id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn history_clear(state: tauri::State<'_, AppState>) -> Result<usize, String> {
    history_db(&state)?
        .lock()
        .unwrap()
        .clear()
        .map_err(|e| e.to_string())
}

// ------------------------------------------------- insights tab

#[tauri::command]
fn insights_get(state: tauri::State<'_, AppState>) -> insights::View {
    let today = insights::local_date(history::now_ms());
    state.insights.lock().unwrap().view(today)
}

/// Clear every count (History is untouched and is not re-added).
#[tauri::command]
fn insights_reset(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mut s = state.insights.lock().unwrap();
    s.reset();
    s.save().map_err(|e| e.to_string())
}

/// Row text: the raw ASR text ("undo AI edit") or what was inserted.
fn history_text(state: &AppState, id: i64, raw: bool) -> Result<String, String> {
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
fn history_copy(state: tauri::State<'_, AppState>, id: i64, raw: bool) -> Result<(), String> {
    paste::win::copy_text(&history_text(&state, id, raw)?)
}

#[tauri::command]
fn clipboard_copy(text: String) -> Result<(), String> {
    paste::win::copy_text(&text)
}

// ------------------------------------------------- meetings (Notetaker, D45)

/// The microphone (the user's pick) and WASAPI loopback of the default
/// playback device. No loopback (no playback device, driver refuses) is
/// not fatal: the meeting records the microphone only, with a warning.
struct WinSources {
    prefs: Arc<RwLock<Prefs>>,
}

impl meetings::AudioSources for WinSources {
    fn start(
        &self,
        mic: meetings::record::Sink,
        system: meetings::record::Sink,
        on_error: meetings::OnError,
    ) -> Result<Box<dyn Send>, String> {
        let device = self.prefs.read().unwrap().microphone.clone();
        let e = on_error.clone();
        let mic = Capture::start(device, mic, Arc::new(move |m| e(m)))?;
        let e = on_error.clone();
        let sys = match Capture::start_loopback(system, Arc::new(move |m| e(m))) {
            Ok(c) => Some(c),
            Err(err) => {
                on_error(format!(
                    "Recording your microphone only: system audio is unavailable ({err})"
                ));
                None
            }
        };
        Ok(Box::new((mic, sys)))
    }
}

/// Never wait longer than this for a dictation before running the next
/// meeting chunk anyway.
const MEETING_MAX_YIELD: Duration = Duration::from_secs(600);

/// Build the Notetaker: its jobs run on their own router and on-device
/// slot (the meeting route order, D47), yield to a running dictation,
/// and see the user's languages and dictionary.
fn setup_meetings(app: &AppHandle, dictating: Arc<std::sync::atomic::AtomicBool>) -> Arc<Meetings> {
    let st = app.state::<AppState>();
    let prefs = st.prefs.clone();
    let appdata = st.appdata.clone();
    let creds = st.creds.clone();
    let summary_busy = dictating.clone();
    let p = prefs.clone();
    let engine: meetings::EngineFactory = Arc::new(move || {
        let prefs = p.read().unwrap().clone();
        // D47: the meeting route order, not dictation's.
        let plan = router_adapter::meeting_plan(&prefs.developer, BuildCaps::current())?;
        let local = plan.local.then(|| router_adapter::MeetingLocal {
            spec: ModelSpec::from_prefs(&prefs, appdata.as_deref()).background(),
            lang: LanguageSpec::from_prefs(&prefs, appdata.as_deref()),
            warm: plan.warm,
        });
        let e = router_adapter::MeetingEngine::new(
            plan.cfg,
            local,
            router_adapter::remote_factory(),
            Some(&*creds),
        );
        Ok(Arc::new(meetings::YieldToDictation::new(
            e,
            dictating.clone(),
            MEETING_MAX_YIELD,
        ))
            as Arc<
                dyn murmur_router::meeting::ChunkTranscriber + Send + Sync,
            >)
    });
    let p = prefs.clone();
    let mono_start = Instant::now();
    let m = Arc::new(Meetings::new(meetings::Options {
        dir: meetings::store::default_dir(st.appdata.as_deref()),
        sources: Arc::new(WinSources {
            prefs: prefs.clone(),
        }),
        engine,
        session: Arc::new(move || meetings::session_config(&p.read().unwrap())),
        wall: Arc::new(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        }),
        mono: Arc::new(move || mono_start.elapsed().as_millis() as u64),
        params: Default::default(),
        keep_audio: meetings::store::KEEP_AUDIO,
        summaries: Some(meetings::Summaries {
            engine: summary_engine(app),
            options: murmur_core::summary::Options {
                yield_to: Some(summary_busy),
                max_yield: MEETING_MAX_YIELD,
                ..Default::default()
            },
        }),
    }));
    let h = app.clone();
    m.on_change(move |v| show_meeting_view(&h, v));
    m.recover();
    m
}

/// How long a summary job waits for this PC's AI model to finish loading
/// (right after the app starts) before running without it.
const SUMMARY_LLM_WAIT: Duration = Duration::from_secs(120);

/// D53: a meeting summary runs on the dictation's AI cleanup order (this
/// PC's LLM shared with dictation, which pre-empts it; the server; the
/// cloud under its consent), read when the job starts.
fn summary_engine(app: &AppHandle) -> meetings::SummaryEngine {
    let h = app.clone();
    Arc::new(move || {
        h.state::<AppState>()
            .router
            .get()
            .and_then(|r| r.summary_cleaner(SUMMARY_LLM_WAIT))
    })
}

/// The recording indicator: tray line + tooltip, the pill's chip, and the
/// Meetings page.
fn show_meeting_view(app: &AppHandle, v: &meetings::View) {
    let st = app.state::<AppState>();
    let recording = v.recording.is_some();
    if let Some(item) = st.meeting_item.get() {
        let _ = item.set_text(if recording {
            "■ Stop meeting recording"
        } else {
            "Start meeting recording"
        });
    }
    if let Some(t) = app.tray_by_id("main") {
        let _ = t.set_tooltip(Some(if recording {
            "Murmur — recording a meeting".to_string()
        } else {
            st.prefs.read().unwrap().tray_tip()
        }));
    }
    // The pill carries the chip, so it shows while recording even when
    // the resting pill is hidden. Decided on the UI thread from the state
    // at that moment, like the controller's shows: deciding here and
    // hiding later could hide a bar a dictation had just shown.
    let _ = app.emit_to(OVERLAY, "meeting:recording", v.recording.as_ref());
    sync_overlay(app, false);
    let _ = app.emit_to(SETTINGS, "meetings:changed", v);
}

fn toggle_meeting(app: &AppHandle, front: Option<String>) {
    let st = app.state::<AppState>();
    let Some(m) = st.meetings.get() else { return };
    if let Err(e) = m.toggle(front) {
        eprintln!("[meetings] {e}");
        show_settings(app);
        let _ = app.emit_to(SETTINGS, "settings:tab", "meetings");
    }
}

// ------------------------------------------- meeting detection (D48)

/// [`meetings::detect::AutoDetect`]'s side in the shell: the Notetaker
/// records, the prompt is a small window above the taskbar.
struct DetectHost {
    app: AppHandle,
    meetings: Arc<Meetings>,
}

impl meetings::detect::Host for DetectHost {
    fn recording(&self) -> Option<String> {
        self.meetings.view().recording.map(|r| r.id)
    }

    fn start(&self, app: meetings::detect::App) -> Result<String, String> {
        self.meetings.start(Some(app.label().to_string()))
    }

    fn stop(&self, id: &str) -> Result<(), String> {
        if self.recording().as_deref() != Some(id) {
            return Err("that recording already stopped".into());
        }
        self.meetings.stop().map(|_| ())
    }

    fn prompt(&self, app: Option<meetings::detect::App>) {
        show_meeting_prompt(&self.app, app);
    }

    fn log(&self, what: &str) {
        eprintln!("[meeting-detect] {what}");
        debug_log::event("meeting-detect", what);
    }
}

/// Watch for Zoom / Webex / Jabber calls while the setting is on.
fn setup_meeting_detection(app: &AppHandle, m: Arc<Meetings>) {
    let st = app.state::<AppState>();
    let host = Arc::new(DetectHost {
        app: app.clone(),
        meetings: m,
    });
    let auto = Arc::new(meetings::detect::AutoDetect::new(
        host,
        meetings::detect::Tuning::default(),
    ));
    let _ = st.meeting_detect.set(auto.clone());
    let prefs = st.prefs.clone();
    meetings::detect::spawn_watcher(
        auto,
        Box::new(meetings::detect::win::WinProbe),
        Arc::new(move || prefs.read().unwrap().meeting_detection),
    );
}

const MEETING_PROMPT: &str = "meeting-prompt";
/// The prompt's width in logical px; its height is the page's
/// (`meeting_prompt_fit`), 132 until the page has measured itself.
const MEETING_PROMPT_WIDTH: f64 = 360.0;

/// "Record this meeting?" (`meeting-prompt.html?app=Zoom`): a small
/// always-on-top window at the bottom right of the work area that never
/// takes focus from the call. `None` closes it. Through
/// [`post_to_main_thread`], so a main-thread caller cannot deadlock it.
fn show_meeting_prompt(app: &AppHandle, which: Option<meetings::detect::App>) {
    post_to_main_thread(app, move |h| {
        if let Some(w) = h.get_webview_window(MEETING_PROMPT) {
            let _ = w.destroy();
        }
        let Some(which) = which else { return };
        let page = format!("meeting-prompt.html?app={}", which.label());
        let built = WebviewWindowBuilder::new(h, MEETING_PROMPT, WebviewUrl::App(page.into()))
            .title("Record this meeting? — Murmur")
            .inner_size(MEETING_PROMPT_WIDTH, 132.0)
            .resizable(false)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .visible(false)
            .build();
        match built {
            Ok(w) => {
                if let Some(hw) = hwnd_of(&w) {
                    unsafe {
                        let ex = GetWindowLongPtrW(hw, GWL_EXSTYLE);
                        let add =
                            (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
                        SetWindowLongPtrW(hw, GWL_EXSTYLE, ex | add);
                    }
                }
                position_corner(&w);
                if let Some(hw) = hwnd_of(&w) {
                    unsafe {
                        let _ = ShowWindow(hw, SW_SHOWNOACTIVATE);
                    }
                }
            }
            Err(e) => {
                eprintln!("[meeting-detect] prompt: {e}");
                debug_log::event("meeting-detect", &format!("prompt: {e}"));
            }
        }
    });
}

/// Bottom right of the primary work area, 16 px from its edges.
fn position_corner(w: &WebviewWindow) {
    let mut wa = RECT::default();
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut wa as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    if let (true, Ok(size)) = (ok, w.outer_size()) {
        let gap = (16.0 * w.scale_factor().unwrap_or(1.0)).round() as i32;
        let x = wa.right - size.width as i32 - gap;
        let y = wa.bottom - size.height as i32 - gap;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
}

/// The prompt page's measured height (CSS px = logical px): the window
/// takes it, so text and buttons fit at any display scale or font, and
/// moves back into the corner. Clamped, so a bad value can't cover the screen.
#[tauri::command]
fn meeting_prompt_fit(window: WebviewWindow, height: f64) {
    if window.label() != MEETING_PROMPT || !height.is_finite() {
        return;
    }
    let height = height.clamp(80.0, 400.0);
    post_to_main_thread(window.app_handle(), move |h| {
        if let Some(w) = h.get_webview_window(MEETING_PROMPT) {
            let _ = w.set_size(LogicalSize::new(MEETING_PROMPT_WIDTH, height));
            position_corner(&w);
        }
    });
}

const PLUGIN_POPUP: &str = "plugin-popup";
/// The pop-up's width in logical px; its height is the page's
/// (`plugin_popup_fit`), 160 until the page has measured itself.
const PLUGIN_POPUP_WIDTH: f64 = 420.0;

/// A plugin's "Show in a pop-up" output (D135): `plugin-popup.html` with
/// `text`, focused (so Esc and Copy work) and always on top in the bottom
/// right corner, like the meeting prompt. A newer result replaces an open
/// one. The text goes in as an init script, never in the URL.
fn show_plugin_popup(app: &AppHandle, text: &str) {
    let init = format!(
        "window.__MURMUR_POPUP__ = {};",
        serde_json::Value::String(text.to_string())
    );
    post_to_main_thread(app, move |h| {
        if let Some(w) = h.get_webview_window(PLUGIN_POPUP) {
            let _ = w.destroy();
        }
        let built =
            WebviewWindowBuilder::new(h, PLUGIN_POPUP, WebviewUrl::App("plugin-popup.html".into()))
                .title("Plugin result — Murmur")
                .initialization_script(&init)
                .inner_size(PLUGIN_POPUP_WIDTH, 160.0)
                .resizable(false)
                .decorations(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .visible(false)
                .build();
        match built {
            Ok(w) => {
                position_corner(&w);
                let _ = w.show();
                let _ = w.set_focus();
            }
            Err(e) => debug_log::event("plugin-popup", &e.to_string()),
        }
    });
}

/// The pop-up page's measured height: the window takes it (clamped, so
/// long text scrolls inside instead of covering the screen) and moves back
/// into the corner.
#[tauri::command]
fn plugin_popup_fit(window: WebviewWindow, height: f64) {
    if window.label() != PLUGIN_POPUP || !height.is_finite() {
        return;
    }
    let height = height.clamp(96.0, 480.0);
    post_to_main_thread(window.app_handle(), move |h| {
        if let Some(w) = h.get_webview_window(PLUGIN_POPUP) {
            let _ = w.set_size(LogicalSize::new(PLUGIN_POPUP_WIDTH, height));
            position_corner(&w);
        }
    });
}

/// The prompt's buttons (and its timeout = `false`). Recording starts off
/// the main thread (opening the devices takes time).
#[tauri::command]
fn meeting_prompt_answer(state: tauri::State<'_, AppState>, record: bool) {
    if let Some(d) = state.meeting_detect.get() {
        let d = d.clone();
        let _ = std::thread::Builder::new()
            .name("murmur-meeting-answer".into())
            .spawn(move || d.answer(record));
    }
}

fn meetings_of(state: &AppState) -> Result<&Arc<Meetings>, String> {
    if !meetings::NOTETAKER_ENABLED {
        return Err(meetings::NOTETAKER_OFF_MSG.to_string());
    }
    state
        .meetings
        .get()
        .ok_or_else(|| "meetings are not ready yet".to_string())
}

#[tauri::command]
fn meeting_state(state: tauri::State<'_, AppState>) -> Result<meetings::View, String> {
    Ok(meetings_of(&state)?.view())
}

/// Start / stop from the Meetings page (no app in front to name).
#[tauri::command]
async fn meeting_toggle(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    let m = meetings_of(&state)?.clone();
    tauri::async_runtime::spawn_blocking(move || m.toggle(None))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn meeting_list(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<meetings::store::MeetingMeta>, String> {
    Ok(meetings_of(&state)?.list())
}

#[tauri::command]
fn meeting_get(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<meetings::store::Meeting, String> {
    meetings_of(&state)?
        .get(&id)
        .ok_or_else(|| "this meeting no longer exists".to_string())
}

/// The transcript as "[m:ss] Me: …" lines, on the clipboard.
#[tauri::command]
fn meeting_copy(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    paste::win::copy_text(&meetings_of(&state)?.text(&id)?)
}

#[tauri::command]
fn meeting_delete(state: tauri::State<'_, AppState>, id: String) -> Result<bool, String> {
    meetings_of(&state)?.delete(&id)
}

#[tauri::command]
fn meeting_retry(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    meetings_of(&state)?.retry(&id)
}

/// D53 Regenerate: make the meeting's summary again.
#[tauri::command]
fn meeting_summarise(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    meetings_of(&state)?.summarise(&id)
}

// ------------------------------------------------- scratchpad (notes)

fn notes_now(state: &AppState) -> u64 {
    state.started.elapsed().as_millis() as u64
}

/// The note's text (an edit not yet written included); `""` if never saved.
#[tauri::command]
fn note_load(state: tauri::State<'_, AppState>, id: String) -> Result<String, String> {
    state.notes.lock().unwrap().load(&id)
}

/// Every change of the editor; written after a pause (`notes::SAVE_DEBOUNCE_MS`).
#[tauri::command]
fn note_edit(state: tauri::State<'_, AppState>, id: String, text: String) -> Result<(), String> {
    let now = notes_now(&state);
    state.notes.lock().unwrap().edit(&id, &text, now)
}

/// Write the note now (the page is going away).
#[tauri::command]
fn note_flush(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    state.notes.lock().unwrap().flush(&id).unwrap_or(Ok(()))
}

/// The Notes list (content search; pinned first, then newest).
#[tauri::command]
fn note_list(
    state: tauri::State<'_, AppState>,
    query: String,
) -> Result<Vec<notes::NoteMeta>, String> {
    state.notes.lock().unwrap().list(&query)
}

/// A new empty note; returns its id (the page then opens it).
#[tauri::command]
fn note_create(state: tauri::State<'_, AppState>) -> Result<String, String> {
    state.notes.lock().unwrap().create()
}

/// The page asked first (second click on Delete).
#[tauri::command]
fn note_delete(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    state.notes.lock().unwrap().delete(&id)
}

#[tauri::command]
fn note_set_pinned(
    state: tauri::State<'_, AppState>,
    id: String,
    pinned: bool,
) -> Result<(), String> {
    state.notes.lock().unwrap().set_pinned(&id, pinned)
}

/// Write the note to Downloads as `<title>.txt` / `.md`; returns the path.
#[tauri::command]
fn note_export(
    state: tauri::State<'_, AppState>,
    id: String,
    ext: String,
) -> Result<String, String> {
    let dir = downloads_dir()?;
    let path = state.notes.lock().unwrap().export(&id, &ext, &dir)?;
    Ok(path.display().to_string())
}

/// The app window's Scratchpad page: show `id` in the notes window (an
/// unknown id opens an empty editor, as `note=<id>` always has).
#[tauri::command]
fn note_open(app: AppHandle, id: String) -> Result<(), String> {
    if !notes::valid_id(&id) {
        return Err(format!("\"{id}\" is not a note id"));
    }
    show_notes_window(&app, format!("note={id}"));
    Ok(())
}

fn log_note_writes(results: Vec<(String, Result<(), String>)>) {
    for (id, r) in results {
        if let Err(e) = r {
            eprintln!("[notes] {id}: {e}");
            debug_log::event("notes", &format!("{id}: {e}"));
        }
    }
}

/// Writes debounced note edits (a quarter-second tick is plenty for 750 ms).
fn spawn_note_saver(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("murmur-notes".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_millis(250));
            let st = app.state::<AppState>();
            let now = notes_now(&st);
            let done = st.notes.lock().unwrap().tick(now);
            log_note_writes(done);
        });
    if let Err(e) = spawned {
        eprintln!("[notes] {e}");
    }
}

// ------------------------------------------------- style per app

/// Recent apps + the built-in exe → group mapping (Writing style table).
#[tauri::command]
fn app_style_choices(state: tauri::State<'_, AppState>) -> recent_apps::StyleChoices {
    recent_apps::style_choices(&state.recent_apps.lock().unwrap().data)
}

#[tauri::command]
fn recent_apps_clear(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mut r = state.recent_apps.lock().unwrap();
    r.data.clear();
    r.save().map_err(|e| e.to_string())
}

// ------------------------------------------------- dictionary tab

#[tauri::command]
fn suggestions_list(state: tauri::State<'_, AppState>) -> Vec<sugg::Suggestion> {
    state.suggestions.lock().unwrap().data.pending.clone()
}

/// Explicit accept: the only way a learned word reaches the dictionary.
#[tauri::command]
fn suggestion_accept(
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
fn suggestion_dismiss(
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

/// Parse an exchange file the UI read and merge it into `entries` (not
/// saved until the user presses Save).
#[tauri::command]
fn dictionary_import(
    entries: Vec<crate::prefs::DictEntry>,
    json: String,
    replace: bool,
) -> Result<crate::dictionary::MergeReport, String> {
    crate::dictionary::import(&entries, &json, replace)
}

/// `%USERPROFILE%\Downloads` (else Documents, else the profile folder).
fn downloads_dir() -> Result<PathBuf, String> {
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
fn dictionary_export(entries: Vec<crate::prefs::DictEntry>) -> Result<String, String> {
    let dir = downloads_dir()?;
    let path = dir.join("murmur-dictionary.json");
    std::fs::write(&path, crate::dictionary::export(&entries)).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

#[tauri::command]
fn dictionary_export_text(entries: Vec<crate::prefs::DictEntry>) -> String {
    crate::dictionary::export(&entries)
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

/// Whether the language-ID model (D34) is on disk: Settings warns when
/// "Detect automatically" has a Hebrew model but no language ID.
#[tauri::command]
fn lid_model_present(state: tauri::State<'_, AppState>) -> bool {
    state
        .prefs
        .read()
        .unwrap()
        .lid_model_present(state.appdata.as_deref())
}

/// The speech and AI cleanup models this build can download (D31), with
/// where each is saved and whether it is already there. With a server set
/// and "Download from" on Your server (D41/D79) they come from its library
/// (`from_server`; the UI marks the ones `server_models` lacks).
#[tauri::command]
fn model_catalog(state: tauri::State<'_, AppState>) -> Vec<crate::model_download::CatalogView> {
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
fn download_origin(state: &AppState) -> crate::server_library::Origin {
    let source = state.prefs.read().unwrap().model_source;
    crate::server_library::Origin::of(configured_server(state), source)
}

/// The saved server, when one is set (only builds that talk to servers).
#[cfg(feature = "remote")]
fn configured_server(state: &AppState) -> Option<murmur_router::ServerConfig> {
    let dev = state.prefs.read().unwrap().developer.clone();
    router_adapter::server_config(&dev, &dev.token())
        .ok()
        .filter(|s| s.is_configured())
}

/// `User-Agent` of the model library client.
#[cfg(feature = "remote")]
fn library_client_name() -> String {
    format!("murmur-windows {}", murmur_build_info::FULL)
}

/// Settings: the configured server's model library (D41), each model with
/// its slot (or why it can't be used), size and whether it is installed /
/// in use. `configured: false` without a server.
#[tauri::command]
async fn server_models(app: AppHandle) -> Result<serde_json::Value, String> {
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
            let listed = murmur_remote::library::LibraryClient::new(cfg, &library_client_name())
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
async fn server_model_download(app: AppHandle, id: String) -> Result<(), String> {
    #[cfg(feature = "remote")]
    {
        use crate::server_library as sl;
        let state = app.state::<AppState>();
        let cfg = configured_server(&state).ok_or("no server is set")?;
        let (client, model, plan) = tauri::async_runtime::spawn_blocking(move || {
            let c = murmur_remote::library::LibraryClient::new(cfg, &library_client_name())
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

/// The cleanup plugin path set in prefs (`llm_lib_path`), if any.
fn llm_lib(state: &AppState) -> Option<String> {
    state
        .prefs
        .read()
        .unwrap()
        .llm_lib_path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
}

/// Where local AI cleanup would run: the plugin's probe (cached), or "no
/// local engine" in a server-only build. Blocking on the first call.
fn probe_llm(lib: Option<&str>) -> core_adapter::LlmBackendView {
    if !cfg!(feature = "local-engine") {
        return core_adapter::LlmBackendView::from_probe(Err(
            murmur_core::llama::LlamaLoadError::Backend("this build has no local engine".into()),
        ));
    }
    core_adapter::llm_backend_probe(lib)
}

/// Where whisper would run: the plugin's probe (cached), or "no local
/// engine" in a server-only build. Blocking on the first call.
fn probe_whisper() -> core_adapter::LlmBackendView {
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
async fn whisper_backend() -> Result<core_adapter::LlmBackendView, String> {
    tauri::async_runtime::spawn_blocking(probe_whisper)
        .await
        .map_err(|e| e.to_string())
}

/// Where local AI cleanup would run (GPU or CPU), for Settings → AI
/// cleanup's model recommendation. Loads the plugin on first use (cached),
/// so the page asks only when it shows the cleanup models.
#[tauri::command]
async fn llm_backend(
    state: tauri::State<'_, AppState>,
) -> Result<core_adapter::LlmBackendView, String> {
    let lib = llm_lib(&state);
    tauri::async_runtime::spawn_blocking(move || probe_llm(lib.as_deref()))
        .await
        .map_err(|e| e.to_string())
}

/// This PC against the machine-class table (D117): RAM, free disk on the
/// models folder and the two GPU probes above (cached after the first ask),
/// so setup and Settings recommend the same models and say which fit.
#[tauri::command]
async fn machine_fit(
    state: tauri::State<'_, AppState>,
) -> Result<crate::machine_fit::MachineView, String> {
    let dir = core_adapter::models_dir(state.appdata.as_deref());
    let lib = llm_lib(&state);
    tauri::async_runtime::spawn_blocking(move || {
        use crate::machine_fit::{free_disk, ram, view, Probe};
        let llm = probe_llm(lib.as_deref());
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
/// "Download from" is Your server (D41/D79: its copy must match the
/// built-in pins; never Hugging Face then), else from Hugging Face.
/// Progress arrives as `model:download` events; on `done` the prefs point
/// the local engine at it and it loads. `auto_detect` (setup's folder
/// checklist): with English, Hebrew and language detection all there once
/// it is done, the language becomes "Detect automatically", as after the
/// checklist's own import (`model_import::auto_detect_when_ready`).
#[tauri::command]
fn model_download_start(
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
                &library_client_name(),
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
fn hugging_face_fetch() -> Result<Box<dyn crate::model_download::Fetch + Send>, String> {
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
fn model_import_start(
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
static FOLDER_SCAN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Payload of `model:folder-scan`: the file a folder scan is reading to
/// tell which model it is (relative to the picked folder).
#[derive(Clone, serde::Serialize)]
struct FolderScanTick {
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
async fn model_folder_scan(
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
async fn model_folder_import(
    app: AppHandle,
    path: String,
    pick: crate::model_import::FolderPick,
) -> Result<crate::model_import::FolderImportView, String> {
    use crate::model_download::{Progress, State};
    use crate::model_import::FOLDER_JOB_ID;
    let src = picked_path(&path)?;
    let state = app.state::<AppState>();
    let cancel = state.downloads.begin(FOLDER_JOB_ID)?;
    let appdata = state.appdata.clone();
    let dir = core_adapter::models_dir(appdata.as_deref());
    let job = {
        let (app, dir) = (app.clone(), dir.clone());
        tauri::async_runtime::spawn_blocking(move || {
            crate::model_import::import_folder(&src, &dir, pick, &cancel, &mut |p| {
                let _ = app.emit_to(SETTINGS, "model:download", p);
            })
        })
    };
    let r = job.await;
    state.downloads.finish(FOLDER_JOB_ID);
    let (state_end, error, view) = match r {
        Err(e) => (State::Error, Some(e.to_string()), None),
        Ok(Err(crate::model_download::Stop::Cancelled)) => (State::Cancelled, None, None),
        Ok(Err(crate::model_download::Stop::Failed(e))) => (State::Error, Some(e), None),
        Ok(Ok(mut done)) => {
            let mut saved = Ok(());
            if done.any() {
                let mut prefs = state.prefs.read().unwrap().clone();
                done.apply(&mut prefs, &dir, appdata.as_deref());
                saved = save_prefs(&app, &state, prefs);
            }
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
fn picked_path(path: &str) -> Result<std::path::PathBuf, String> {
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
fn spawn_model_job<F, A>(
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
                let mut prefs = st.prefs.read().unwrap().clone();
                apply(&mut prefs, &path, &dir);
                match save_prefs(&app, &st, prefs) {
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
fn model_download_cancel(state: tauri::State<'_, AppState>, id: String) -> bool {
    state.downloads.cancel(&id)
}

// ------------------------------------------------- shortcut recording

/// How long "press the keys" waits for a chord before giving up.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);
/// The latest recording; a timed-out older one must not stop it.
static CAPTURE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Payload of `hotkey:capture`: "done" (with `chord`), "cancelled" (Esc)
/// or "timeout".
#[derive(Clone, serde::Serialize)]
struct CaptureResult {
    state: &'static str,
    chord: Option<String>,
}

/// Settings' Change button: record the next chord the user holds and
/// releases, through the keyboard hook (the webview can't tell Right Alt
/// from AltGr and never sees Win), and emit it as `hotkey:capture`.
/// Hotkeys don't fire meanwhile; the page saves the chord as if typed.
#[tauri::command]
fn hotkey_capture_start(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    use crate::hotkeys::capture::RecordStep;
    use std::sync::atomic::Ordering;
    let (tx, rx) = mpsc::channel();
    match state.hook.lock().unwrap().as_ref() {
        Some(h) => h.start_capture(tx),
        None => return Err("The keyboard hook is not running: type the shortcut instead.".into()),
    }
    let gen = CAPTURE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::Builder::new()
        .name("murmur-hotkey-capture".into())
        .spawn(move || {
            let (state, chord) = match rx.recv_timeout(CAPTURE_TIMEOUT) {
                Ok(RecordStep::Done(c)) => ("done", Some(c.to_string())),
                Ok(_) => ("cancelled", None),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if CAPTURE_GEN.load(Ordering::SeqCst) == gen {
                        if let Some(h) = app.state::<AppState>().hook.lock().unwrap().as_ref() {
                            h.stop_capture();
                        }
                    }
                    ("timeout", None)
                }
                // Stopped by the page, or replaced by a newer recording.
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            };
            let _ = app.emit("hotkey:capture", CaptureResult { state, chord });
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The page left recording (its window lost focus, or Cancel): hotkeys
/// work again.
#[tauri::command]
fn hotkey_capture_stop(state: tauri::State<'_, AppState>) {
    if let Some(h) = state.hook.lock().unwrap().as_ref() {
        h.stop_capture();
    }
}

/// Delete a downloaded AI cleanup model (Settings → AI cleanup). When the
/// prefs use it, local cleanup is turned off first so the engine lets go of
/// the file; the formatting rules keep working. Speech models are not
/// deleted from the app.
#[tauri::command]
fn model_delete(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let entry = crate::model_download::entry(&id).ok_or_else(|| format!("unknown model {id}"))?;
    if !entry.is_llm() {
        return Err("only AI cleanup models can be deleted here".into());
    }
    if state.downloads.running().as_deref() == Some(entry.id) {
        return Err("this model is downloading; cancel it first".into());
    }
    let ad = state.appdata.as_deref();
    let dir = core_adapter::models_dir(ad);
    let mut prefs = state.prefs.read().unwrap().clone();
    if entry.forget_in(&mut prefs, &dir, ad) {
        save_prefs(&app, &state, prefs)?;
    }
    entry.delete(&dir)
}

// ------------------------------------------------- transforms page

/// "Reset to defaults": the built-in transforms come back, custom ones
/// stay. Returns the saved prefs for the page to adopt.
#[tauri::command]
fn transforms_reset(state: tauri::State<'_, AppState>) -> Result<Prefs, String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.transforms.reset_builtins();
    prefs.validate()?;
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    if let Some(h) = state.hook.lock().unwrap().as_ref() {
        h.set_bindings(prefs.hotkey_bindings());
    }
    put_prefs(&state, prefs.clone());
    Ok(prefs)
}

/// "Try on sample text": run transform `id` on `text` typed in the page, with the
/// same route and privacy gate as a selection (the text is the user's,
/// like a selection). Nothing is pasted or recorded.
#[tauri::command]
async fn transform_try(app: AppHandle, id: String, text: String) -> Result<String, String> {
    let state = app.state::<AppState>();
    let instruction = state
        .prefs
        .read()
        .unwrap()
        .transforms
        .find(&id)
        .map(|i| i.transform.instruction.clone())
        .ok_or("that transform no longer exists")?;
    let router = state.router.get().cloned().ok_or("AI is not ready yet")?;
    tauri::async_runtime::spawn_blocking(move || {
        use crate::core_api::CoreApi;
        router.transform(
            &instruction,
            &text,
            murmur_core::transform::Source::Selection,
            murmur_core::transform::SELECTION_TIMEOUT,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A gallery card's starter script: copied to `%APPDATA%\Murmur\actions`
/// once (never overwritten); its full path for the editor.
#[tauri::command]
fn voice_action_template(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<String, String> {
    let dir = crate::action_templates::dir(state.appdata.as_deref());
    crate::action_templates::install(&dir, &name).map(|p| p.display().to_string())
}

/// The voice action editor's AI step "Preview": the fields `prompt` reads
/// out of `text` typed in the page, on the route a dictation would use.
/// Nothing is sent or recorded. A non-JSON answer is shown as it came.
#[tauri::command]
async fn voice_action_try(
    app: AppHandle,
    prompt: String,
    fields: Vec<murmur_core::actions::Field>,
    text: String,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    crate::voice_actions::check_try(&prompt, &fields, &text)?;
    let state = app.state::<AppState>();
    let router = state.router.get().cloned().ok_or("AI is not ready yet")?;
    tauri::async_runtime::spawn_blocking(move || {
        use crate::core_api::CoreApi;
        router
            .interpret(
                &prompt,
                &fields,
                &text,
                murmur_core::actions::INTERPRET_TIMEOUT,
            )
            .map_err(|e| {
                let m = crate::openrouter::windows_destination_names(e.to_string());
                match e {
                    murmur_core::actions::InterpretError::NotJson { raw } => {
                        format!("{m}. It answered: {raw}")
                    }
                    _ => m,
                }
            })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The plugin editor's Test run: run saved action `id` on typed
/// `text` (no speech-to-text or cleanup), or retry its step `step` on
/// `text`; `dry_run` stops before the sinks. Returns at once;
/// `voice-action:steps` {id, steps, retry} reports the steps.
#[tauri::command]
fn voice_action_test(
    state: tauri::State<'_, AppState>,
    id: String,
    text: String,
    dry_run: bool,
    step: Option<String>,
) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("Type some sample text".into());
    }
    let tx = state.input.get().ok_or("dictation is not running yet")?;
    tx.send(Input::ActionTest {
        id,
        text,
        dry_run,
        step,
    })
    .map_err(|_| "dictation is not running".to_string())
}

fn model_ready(state: &AppState) -> bool {
    state.core.get().is_some_and(|c| c.status().is_ready())
}

/// Saving again retries a failed LLM load (e.g. after copying the file in).
fn llm_wanted_but_down(state: &AppState, prefs: &Prefs) -> bool {
    prefs.llm_enabled
        && state
            .core
            .get()
            .is_some_and(|c| c.llm_status().problem().is_some())
}

#[derive(serde::Serialize)]
struct ModelInfo {
    status: ModelStatus,
    /// The Hebrew model (D33 route); `null` = none chosen.
    hebrew: Option<ModelStatus>,
    default_path: String,
    default_parakeet_dir: String,
    models_dir: String,
    llm: LlmStatus,
    default_llm_path: String,
    llm_plugin: &'static str,
}

#[tauri::command]
fn get_model_status(state: tauri::State<'_, AppState>) -> ModelInfo {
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
        llm_plugin: core_adapter::llm_plugin_file(),
    }
}

/// Settings pages the overlay may open (its "Fix →" / "Choose a model →"
/// links); anything else is refused.
const OVERLAY_SETTINGS_PAGES: &[&str] = &[
    "settings-speech",
    "settings-cleanup",
    "settings-openrouter",
    "settings-server",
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
/// `get_prefs` (review S18: it sees no dictionary, host or history), only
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
    let server = state
        .router
        .get()
        .map(|r| r.router().server_tts_voices().names)
        .unwrap_or_default();
    let mut all = crate::tts::server_voice_infos(&server);
    all.extend(crate::tts::voices());
    Ok(all)
}

// ------------------------------------------------- developer tab (D17 §5)

/// Load the on-device models? Only when the build has them, the client
/// route is allowed, and it may be needed soon: always when it is primary,
/// and as a warm fallback behind the server unless `keep_local_warm` is off.
fn want_local(prefs: &Prefs) -> bool {
    let caps = BuildCaps::current();
    let d = &prefs.developer;
    let (srv, cli) = d.effective(caps);
    cli && (d.keep_local_warm || !srv || d.prefer() == crate::dev_settings::Route::Client)
}

/// D24 never-fail fallback: the model the router loads on demand when the
/// client route is allowed but not kept warm (`keep_local_warm` off), so an
/// unreachable server never fails a dictation. `None` when the slot is
/// loaded at startup anyway, or the client route is off.
fn on_demand_spec(prefs: &Prefs, appdata: Option<&str>) -> Option<ModelSpec> {
    let (_, cli) = prefs.developer.effective(BuildCaps::current());
    (cli && !want_local(prefs)).then(|| ModelSpec::from_prefs(prefs, appdata))
}

fn sync_on_demand(state: &AppState, prefs: &Prefs) {
    if let Some(r) = state.router.get() {
        let ad = state.appdata.as_deref();
        r.set_on_demand_with(
            on_demand_spec(prefs, ad),
            LanguageSpec::from_prefs(prefs, ad),
        );
    }
}

/// Load local models now if the settings want them and nothing is loaded
/// (e.g. Allow client was just turned on). Never reloads a loaded model.
fn ensure_local(state: &AppState, prefs: &Prefs) {
    let Some(core) = state.core.get() else { return };
    if !want_local(prefs) {
        return;
    }
    let ad = state.appdata.as_deref();
    // A slot that never started a load is `Idle`.
    if matches!(core.status(), ModelStatus::Idle { .. }) {
        core.load(ModelSpec::from_prefs(prefs, ad));
        core.load_language(LanguageSpec::from_prefs(prefs, ad));
        core.load_llm(LlmSpec::from_prefs(prefs, ad));
    }
}

#[derive(serde::Serialize)]
struct DevCheck {
    errors: Vec<FieldError>,
    warnings: Vec<String>,
}

fn dev_check(form: &DevForm, saved: &DevSettings, creds: &dyn CredentialStore) -> DevCheck {
    let caps = BuildCaps::current();
    match form.validate(caps) {
        Ok((s, token)) => {
            let mut s2 = s.clone();
            s2.keep_cloud(saved);
            s2.token_dpapi = if token.is_empty() {
                String::new()
            } else {
                "set".into()
            };
            // The router's own validation must agree (it is the gate).
            let errors = match router_adapter::server_config(&s, &token) {
                Ok(_) => Vec::new(),
                Err(m) => vec![FieldError {
                    field: "host",
                    message: m,
                }],
            };
            let mut warnings = s2.warnings(caps);
            warnings.extend(s2.cloud_warnings(
                caps,
                credentials::key_state(creds, credentials::OPENROUTER).set,
            ));
            DevCheck { errors, warnings }
        }
        Err(errors) => DevCheck {
            errors,
            warnings: Vec::new(),
        },
    }
}

#[derive(serde::Serialize)]
struct DevView {
    form: DevForm,
    caps: BuildCaps,
    capabilities: murmur_router::Capabilities,
    visible: bool,
    /// D26: product version (`0.2.0`), commit (`abc1234[-dirty]`), both (`0.2.0+abc1234`).
    version: &'static str,
    build: &'static str,
    full: &'static str,
    check: DevCheck,
    route: Option<RouteView>,
    /// D47: the meeting transcription order (Speech to text → Meetings).
    meetings: MeetingOrderView,
}

#[derive(serde::Serialize)]
struct MeetingOrderView {
    routes: Vec<crate::dev_settings::MeetingRoute>,
    /// Never edited: the list is dictation's order and switches.
    follows_dictation: bool,
}

fn dev_view(state: &AppState) -> DevView {
    let caps = BuildCaps::current();
    let dev = state.prefs.read().unwrap().developer.clone();
    // S18: the decrypted token never goes to the webview.
    let form = DevForm::for_page(&dev);
    let router = state.router.get();
    DevView {
        check: dev_check(&form.with_token(&dev), &dev, &*state.creds),
        form,
        caps,
        capabilities: router
            .map(|r| r.router().capabilities())
            .unwrap_or_else(|| murmur_router::Capabilities {
                local: caps.local,
                remote: caps.remote,
                asr_engines: Vec::new(),
                llm: false,
                proto: 0,
                core_version: String::new(),
            }),
        visible: dev.tab_visible(caps),
        version: murmur_build_info::VERSION,
        build: murmur_build_info::BUILD,
        full: murmur_build_info::FULL,
        route: router.map(|r| r.route_view()),
        meetings: MeetingOrderView {
            routes: dev.meeting_order(),
            follows_dictation: dev.meeting_follows_dictation(),
        },
    }
}

/// Save developer settings: validate → DPAPI the token → prefs.json →
/// `router.update_config` (next session) → probe in the background.
/// The OpenRouter settings are not part of the form: they are kept as
/// stored (the OpenRouter page saves them with [`save_cloud`]).
fn save_dev(app: &AppHandle, state: &AppState, mut dev: DevSettings) -> Result<(), String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    // Its own toggle (debug_log_set) owns it; a form save keeps it.
    dev.debug_log = prefs.developer.debug_log;
    dev.keep_cloud(&prefs.developer);
    let before = prefs.clone();
    prefs.developer = dev;
    if let Some(r) = state.router.get() {
        r.apply(&prefs.developer)?;
    }
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    // Parakeet decoding lives here and changes the recognizer set.
    if core_adapter::needs_reload(&before, &prefs) && want_local(&prefs) {
        if let Some(core) = state.core.get() {
            core.load(ModelSpec::from_prefs(&prefs, state.appdata.as_deref()));
        }
    }
    ensure_local(state, &prefs);
    sync_on_demand(state, &prefs);
    refresh_debug_secrets(state, &prefs.developer);
    put_prefs(state, prefs);
    probe_in_background(app);
    // Another server (or none) has another team dictionary.
    start_team_refresh(app);
    Ok(())
}

/// The server token and the OpenRouter key, so the debug log can scrub
/// them out of any error text (memory only).
fn refresh_debug_secrets(state: &AppState, dev: &DevSettings) {
    let mut secrets = vec![dev.token()];
    if let Some(k) = credentials::openrouter_key(&*state.creds) {
        secrets.push(k);
    }
    if let Some(k) = credentials::custom_key(&*state.creds) {
        secrets.push(k);
    }
    secrets.retain(|s| !s.is_empty());
    state.debug.set_secrets(secrets);
}

// ------------------------------------------------------------ debug log

#[derive(serde::Serialize)]
struct DebugLogView {
    enabled: bool,
    /// Lines in `dictations.jsonl` (`None` = unreadable).
    count: Option<usize>,
    path: String,
    stats: debug_log::Stats,
}

fn debug_view(state: &AppState) -> DebugLogView {
    DebugLogView {
        enabled: state.debug.is_enabled(),
        count: state.debug.count(),
        path: state.debug_path.display().to_string(),
        stats: state.debug.stats(),
    }
}

#[tauri::command]
fn debug_log_status(state: tauri::State<'_, AppState>) -> DebugLogView {
    debug_view(&state)
}

/// The Developer toggle: saved at once (prefs.json `developer.debug_log`).
#[tauri::command]
fn debug_log_set(state: tauri::State<'_, AppState>, enabled: bool) -> Result<DebugLogView, String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.developer.debug_log = enabled;
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    put_prefs(&state, prefs);
    state.debug.set_enabled(enabled);
    Ok(debug_view(&state))
}

#[tauri::command]
fn debug_log_clear(state: tauri::State<'_, AppState>) -> Result<DebugLogView, String> {
    state.debug.clear()?;
    Ok(debug_view(&state))
}

#[tauri::command]
fn debug_log_open_folder(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let dir = state
        .debug_path
        .parent()
        .ok_or("no log folder")?
        .to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::process::Command::new("explorer.exe")
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Refresh "Server info" off the UI thread when a server is configured.
fn probe_in_background(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(r) = state.router.get().cloned() else {
        return;
    };
    let dev = state.prefs.read().unwrap().developer.clone();
    let (srv, _) = dev.effective(BuildCaps::current());
    if !srv || dev.server.host.is_empty() {
        let _ = app.emit_to(SETTINGS, "dev:route", r.route_view());
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("murmur-probe".into())
        .spawn(move || {
            let report = r.router().probe_server();
            if !report.ok {
                debug_log::event(
                    "server",
                    &format!(
                        "probe {}: {} {}",
                        report.server.as_deref().unwrap_or("?"),
                        report.error.as_deref().unwrap_or("failed"),
                        report.message.as_deref().unwrap_or("")
                    ),
                );
            }
            let _ = app.emit_to(SETTINGS, "dev:route", r.route_view());
        });
}

#[tauri::command]
fn dev_get(state: tauri::State<'_, AppState>) -> DevView {
    dev_view(&state)
}

#[tauri::command]
fn dev_validate(state: tauri::State<'_, AppState>, form: DevForm) -> DevCheck {
    let saved = state.prefs.read().unwrap().developer.clone();
    dev_check(&form.with_token(&saved), &saved, &*state.creds)
}

#[tauri::command]
fn dev_set(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: DevForm,
) -> Result<DevView, Vec<FieldError>> {
    let saved = state.prefs.read().unwrap().developer.clone();
    let (mut dev, token) = form.with_token(&saved).validate(BuildCaps::current())?;
    let as_error = |m: String| {
        vec![FieldError {
            field: "host",
            message: m,
        }]
    };
    router_adapter::server_config(&dev, &token).map_err(as_error)?;
    dev.token_dpapi = crate::secrets::protect(&token).map_err(|m| {
        vec![FieldError {
            field: "token",
            message: m,
        }]
    })?;
    save_dev(&app, &state, dev).map_err(as_error)?;
    Ok(dev_view(&state))
}

/// Setup re-run (D95): remember the saved server (address and token).
#[tauri::command]
fn setup_server_snapshot(state: tauri::State<'_, AppState>) {
    let snap = crate::dev_settings::ServerSnapshot::of(&state.prefs.read().unwrap().developer);
    *state.setup_server.lock().unwrap() = Some(snap);
}

/// Setup re-run "Keep my old setup" (D95): save the server remembered by
/// [`setup_server_snapshot`] again. The token is never sent to the page.
#[tauri::command]
fn setup_server_restore(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<DevView, String> {
    let snap = state
        .setup_server
        .lock()
        .unwrap()
        .clone()
        .ok_or("Nothing to put back: setup was not opened again.")?;
    let dev = snap.restore(&state.prefs.read().unwrap().developer);
    save_dev(&app, &state, dev)?;
    Ok(dev_view(&state))
}

/// Probe the form's (unsaved) server; blocking, so async = off the UI thread.
#[tauri::command]
async fn dev_test_connection(
    app: AppHandle,
    form: DevForm,
) -> Result<murmur_router::HealthReport, String> {
    let saved = app
        .state::<AppState>()
        .prefs
        .read()
        .unwrap()
        .developer
        .clone();
    let (dev, token) = form
        .with_token(&saved)
        .validate(BuildCaps::current())
        .map_err(|e| {
            e.into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
    let server = router_adapter::server_config(&dev, &token)?;
    let state = app.state::<AppState>();
    let router = state.router.get().cloned().ok_or("router not ready")?;
    tauri::async_runtime::spawn_blocking(move || router.router().probe_config(&server))
        .await
        .map_err(|e| e.to_string())
}

/// D39 Users & keys: run `f` on the saved server's admin client, off the
/// UI thread (each call is one HTTP request).
async fn with_admin<T: Send + 'static>(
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
async fn admin_status(app: AppHandle) -> crate::server_admin::AdminStatus {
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
async fn admin_list_keys(app: AppHandle) -> Result<murmur_protocol::admin::KeyList, String> {
    with_admin(&app, |a| a.list()).await
}

/// The answer carries the new key's secret: shown once by the page, never
/// logged or stored here.
#[tauri::command]
async fn admin_create_key(
    app: AppHandle,
    name: String,
    admin: bool,
) -> Result<murmur_protocol::admin::CreatedKey, String> {
    with_admin(&app, move |a| a.create(&name, admin)).await
}

#[tauri::command]
async fn admin_revoke_key(
    app: AppHandle,
    id: String,
) -> Result<murmur_protocol::admin::RevokedKey, String> {
    with_admin(&app, move |a| a.revoke(&id)).await
}

// ------------------------------------------------- team dictionary

fn team_cache(app: &AppHandle) -> (DevSettings, PathBuf) {
    let state = app.state::<AppState>();
    let dev = state.prefs.read().unwrap().developer.clone();
    (dev, crate::team_dictionary::cache_path(&state.path))
}

/// Use `view`'s list for dictation from now on, unless the saved server
/// or key changed since it was fetched (`team_dictionary::apply`). Under
/// the prefs write lock; every other prefs write goes through
/// [`put_prefs`], which keeps the team list, so neither loses the other.
fn apply_team(app: &AppHandle, view: &crate::team_dictionary::TeamView) {
    let state = app.state::<AppState>();
    let mut p = state.prefs.write().unwrap();
    crate::team_dictionary::apply(&mut p, view);
}

/// Replace the in-memory prefs with `prefs`, keeping the team dictionary
/// in place (it is the server's, applied only by [`apply_team`]): a
/// read-clone-modify-write never rolls back a list applied meanwhile.
fn put_prefs(state: &AppState, mut prefs: Prefs) {
    let mut g = state.prefs.write().unwrap();
    prefs.team_dictionary = std::mem::take(&mut g.team_dictionary);
    *g = prefs;
}

/// Fetch the saved server's team dictionary (blocking, off the UI thread)
/// and use it. App start, a saved server change and Settings opening
/// (`team_dictionary_refresh`) call it.
fn refresh_team_in_background(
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
fn start_team_refresh(app: &AppHandle) {
    std::mem::drop(refresh_team_in_background(app));
}

/// Settings opened, or the Dictionary page: the team list, fetched again
/// when it changed on the server (the cached copy when offline).
#[tauri::command]
async fn team_dictionary_refresh(app: AppHandle) -> crate::team_dictionary::TeamView {
    refresh_team_in_background(&app).await.unwrap_or_default()
}

/// Users & keys (admin key): add an entry or replace the one with that word.
#[tauri::command]
async fn team_dictionary_add(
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
async fn team_dictionary_remove(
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

/// D37: Settings → Languages "Keyboard language · now: Hebrew": the
/// language of the foreground window's layout (Settings itself while it
/// is open), `None` when unknown.
#[tauri::command]
fn keyboard_language() -> Option<String> {
    crate::keyboard_language::win::foreground_language().map(String::from)
}

#[tauri::command]
async fn dev_test_session(app: AppHandle) -> Result<SessionTest, String> {
    let state = app.state::<AppState>();
    if state
        .dictating
        .get()
        .is_some_and(|d| d.load(std::sync::atomic::Ordering::Relaxed))
    {
        return Err("a dictation is running".into());
    }
    let router = state.router.get().cloned().ok_or("router not ready")?;
    let cfg = state.prefs.read().unwrap().session_config();
    let r = tauri::async_runtime::spawn_blocking(move || router.test_session(cfg))
        .await
        .map_err(|e| e.to_string())?;
    if let Some(router) = state.router.get() {
        let _ = app.emit_to(SETTINGS, "dev:route", router.route_view());
    }
    Ok(r)
}

/// D75: can a dictation start now, and if not why (setup's last step).
/// Probes a configured server, so off the UI thread.
#[tauri::command]
async fn setup_readiness(app: AppHandle) -> Result<Readiness, String> {
    let router = app
        .state::<AppState>()
        .router
        .get()
        .cloned()
        .ok_or("The app is still starting. Wait a moment and try again.")?;
    tauri::async_runtime::spawn_blocking(move || router.readiness())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn dev_route_status(state: tauri::State<'_, AppState>) -> Option<RouteView> {
    state.router.get().map(|r| r.route_view())
}

#[tauri::command]
fn dev_reset_circuit(state: tauri::State<'_, AppState>) -> Option<RouteView> {
    let r = state.router.get()?;
    r.router().reset_circuit();
    Some(r.route_view())
}

#[tauri::command]
fn dev_reset_defaults(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<DevView, String> {
    let unlocked = state.prefs.read().unwrap().developer.dev_unlocked;
    let dev = DevSettings {
        dev_unlocked: unlocked,
        ..DevSettings::default()
    };
    save_dev(&app, &state, dev)?;
    Ok(dev_view(&state))
}

/// 7 taps on the version row (client-only builds) / the Lock button.
#[tauri::command]
fn dev_unlock(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    unlocked: bool,
) -> Result<DevView, String> {
    let mut dev = state.prefs.read().unwrap().developer.clone();
    dev.dev_unlocked = unlocked;
    save_dev(&app, &state, dev)?;
    Ok(dev_view(&state))
}

// ---------------------------------------------- OpenRouter (D18 / D28)
//
// One page (`crate::openrouter`): key, privacy, speech-to-text, text
// cleanup, usage. Every edit is validated in `crate::openrouter`, saved to
// prefs.json and handed to the router at once. The key is only ever in
// Credential Manager and the router (never returned to the page).

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Save the OpenRouter part of the settings and apply it. A use that was
/// just switched on refreshes the model catalogue (openrouter-only-cloud.md §2.2 "When").
fn save_cloud(app: &AppHandle, state: &AppState, dev: DevSettings) -> Result<(), String> {
    let caps = BuildCaps::current();
    let mut prefs = state.prefs.read().unwrap().clone();
    let was = (
        prefs.developer.cloud_effective(caps),
        prefs.developer.cleanup_effective(caps),
    );
    prefs.developer = dev;
    if let Some(r) = state.router.get() {
        r.apply(&prefs.developer)?;
    }
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    let now = (
        prefs.developer.cloud_effective(caps),
        prefs.developer.cleanup_effective(caps),
    );
    put_prefs(state, prefs);
    if (now.0 && !was.0) || (now.1 && !was.1) {
        refresh_catalog_in_background(app, false);
    }
    Ok(())
}

fn edit_cloud(
    app: &AppHandle,
    state: &AppState,
    f: impl FnOnce(&mut DevSettings) -> Result<(), String>,
) -> Result<crate::openrouter::OrView, String> {
    let mut dev = state.prefs.read().unwrap().developer.clone();
    f(&mut dev)?;
    save_cloud(app, state, dev)?;
    Ok(or_view(state))
}

/// `{source, fetched_at_ms, snapshot_date, models, stt, cleanup}`.
fn catalog_status() -> serde_json::Value {
    #[cfg(feature = "cloud")]
    if let Some(s) = murmur_cloud::catalog::default_store() {
        return serde_json::from_str(&s.status_json()).unwrap_or_default();
    }
    serde_json::Value::Null
}

/// The picker row of one model (`None` = not in the catalogue).
fn model_row(purpose: &str, id: &str) -> Option<serde_json::Value> {
    #[cfg(feature = "cloud")]
    {
        let store = murmur_cloud::catalog::default_store()?;
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(&store.search_json(purpose, id, r#"{"zdr_only":false}"#)).ok()?;
        rows.into_iter().find(|r| r["id"] == id)
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = (purpose, id);
        None
    }
}

fn or_view(state: &AppState) -> crate::openrouter::OrView {
    let dev = state.prefs.read().unwrap().developer.clone();
    let router = state.router.get();
    let or = &dev.cloud.openrouter;
    crate::openrouter::view(
        &dev,
        crate::openrouter::ViewInputs {
            caps: BuildCaps::current(),
            key: credentials::key_state(&*state.creds, credentials::OPENROUTER),
            usage: router.map(|r| r.cloud_usage()).unwrap_or_default(),
            cleanup_status: router
                .map(|r| r.router().cleanup_status())
                .unwrap_or_default(),
            catalog: catalog_status(),
            stt_model_info: model_row("stt", &or.stt.model),
            cleanup_model_info: model_row("cleanup", &or.cleanup.model),
            custom_key: credentials::key_state(&*state.creds, credentials::CUSTOM),
        },
    )
}

/// Blocking (≤ 10 s): refresh the catalogue unless the cache is fresh (or
/// `force`); with a stored key the account's privacy filter applies. Sends
/// no user data. Returns the status, plus `error` (a code) on failure.
fn refresh_catalog(router: &RouterAdapter, force: bool) -> serde_json::Value {
    #[cfg(feature = "cloud")]
    {
        let Some(store) = murmur_cloud::catalog::default_store() else {
            return serde_json::json!({"error": "cloud_not_configured"});
        };
        let t0 = Instant::now();
        let err = router
            .router()
            .with_cloud_key(|k| store.refresh(k, force).err());
        let mut v: serde_json::Value =
            serde_json::from_str(&store.status_json()).unwrap_or_default();
        let ms = t0.elapsed().as_millis();
        debug_log::event(
            "cloud_catalog_refresh",
            &format!(
                "source={} models={} ms={ms}{}",
                v["source"].as_str().unwrap_or("?"),
                v["models"],
                err.as_ref()
                    .map(|e| format!(" error={}", e.code()))
                    .unwrap_or_default()
            ),
        );
        if let (Some(e), Some(o)) = (err, v.as_object_mut()) {
            o.insert("error".into(), e.code().into());
        }
        v
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = (router, force);
        serde_json::json!({"error": "cloud_not_configured"})
    }
}

fn refresh_catalog_in_background(app: &AppHandle, force: bool) {
    let Some(r) = app.state::<AppState>().router.get().cloned() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("murmur-or-catalog".into())
        .spawn(move || {
            let _ = refresh_catalog(&r, force);
        });
}

#[tauri::command]
fn dev_or_get(state: tauri::State<'_, AppState>) -> crate::openrouter::OrView {
    or_view(&state)
}

/// Picker rows from memory / cache / the baked list (never the network).
/// `filters` = `{zdr_only, fast_only, free_only, stt_path}`.
#[tauri::command]
fn dev_or_catalog(purpose: String, query: String, filters: serde_json::Value) -> serde_json::Value {
    #[cfg(feature = "cloud")]
    if let Some(s) = murmur_cloud::catalog::default_store() {
        return serde_json::from_str(&s.search_json(&purpose, &query, &filters.to_string()))
            .unwrap_or_else(|_| serde_json::json!([]));
    }
    let _ = (purpose, query, filters);
    serde_json::json!([])
}

#[tauri::command]
fn dev_or_catalog_status() -> serde_json::Value {
    catalog_status()
}

/// "Refresh models" / the page opening (blocking: off the UI thread).
#[tauri::command]
async fn dev_or_refresh_catalog(app: AppHandle, force: bool) -> Result<serde_json::Value, String> {
    let router = app
        .state::<AppState>()
        .router
        .get()
        .cloned()
        .ok_or("router not ready")?;
    tauri::async_runtime::spawn_blocking(move || refresh_catalog(&router, force))
        .await
        .map_err(|e| e.to_string())
}

/// "Check key": `GET /api/v1/key` with the stored key → credit limit,
/// remaining, monthly usage (never the key), or `{error: code}`.
#[tauri::command]
async fn dev_or_key_info(app: AppHandle) -> Result<serde_json::Value, String> {
    let router = app
        .state::<AppState>()
        .router
        .get()
        .cloned()
        .ok_or("router not ready")?;
    tauri::async_runtime::spawn_blocking(move || key_info(&router))
        .await
        .map_err(|e| e.to_string())
}

fn key_info(router: &RouterAdapter) -> serde_json::Value {
    #[cfg(feature = "cloud")]
    {
        router.router().with_cloud_key(|k| match k {
            None => serde_json::json!({"error": "cloud_not_configured"}),
            Some(k) => match murmur_cloud::keyinfo::fetch(k) {
                Ok(i) => {
                    debug_log::event(
                        "cloud_key_info",
                        &format!(
                            "limit_remaining={:?} usage_monthly={:?}",
                            i.limit_remaining, i.usage_monthly
                        ),
                    );
                    let mut v = serde_json::to_value(&i).unwrap_or_default();
                    if let Some(o) = v.as_object_mut() {
                        o.insert("warn_no_limit".into(), i.warn_no_limit().into());
                    }
                    v
                }
                Err(e) => {
                    debug_log::event("cloud_key_info", &format!("error={}", e.code()));
                    serde_json::json!({"error": e.code()})
                }
            },
        })
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = router;
        serde_json::json!({"error": "cloud_not_configured"})
    }
}

#[tauri::command]
fn dev_or_set_model(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    purpose: String,
    model: String,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_model(d, &purpose, &model)
    })
}

#[tauri::command]
fn dev_or_set_stt(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: crate::openrouter::SttForm,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_stt(d, &form, now_unix_ms())
    })
}

#[tauri::command]
fn dev_or_set_cleanup(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: crate::openrouter::CleanupForm,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_cleanup(d, &form, now_unix_ms())
    })
}

/// D52: the cleanup provider selector and the custom server's base URL,
/// model and time limit (D121: the typed host is the consent unless a key is
/// saved for another one).
#[tauri::command]
fn dev_or_set_custom_cleanup(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    mut form: crate::openrouter::CustomCleanupForm,
) -> Result<crate::openrouter::OrView, String> {
    form.key_saved = credentials::key_state(&*state.creds, credentials::CUSTOM).set;
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_custom_cleanup(d, &form, now_unix_ms())
    })
}

/// AI cleanup → Advanced → Give up after: both cloud limits, nothing else.
#[tauri::command]
fn dev_or_set_cleanup_timeouts(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    form: crate::openrouter::CleanupTimeoutsForm,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_cleanup_timeouts(d, &form)
    })
}

/// D36: the cleanup order on the AI cleanup page (order + this PC / your
/// server switches; OpenRouter's switch is `dev_or_set_cleanup`'s). In
/// every build: the answer's `cleanup.engines` is what the page shows.
/// D47: the meeting transcription order and its switches. Dictation's
/// router is not touched; the next meeting job builds its engine from it.
#[tauri::command]
fn dev_meeting_routes_set(
    state: tauri::State<'_, AppState>,
    routes: Vec<crate::dev_settings::MeetingRoute>,
) -> Result<DevView, String> {
    let mut prefs = state.prefs.read().unwrap().clone();
    prefs.developer.set_meeting_order(&routes)?;
    prefs.save(&state.path).map_err(|e| e.to_string())?;
    put_prefs(&state, prefs);
    Ok(dev_view(&state))
}

#[tauri::command]
fn dev_cleanup_set_engines(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    engines: Vec<crate::dev_settings::CleanupEngine>,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_cleanup_engines(d, &engines)
    })
}

/// D126: who runs Command Mode and transforms (AI cleanup page).
#[tauri::command]
fn dev_command_route_set(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    route: murmur_router::CommandRoute,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_command_route(d, route)
    })
}

#[tauri::command]
fn dev_or_set_privacy(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    zdr: bool,
    data_collection: String,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| {
        crate::openrouter::apply_privacy(d, zdr, &data_collection)
    })
}

#[tauri::command]
fn dev_or_set_budget(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    budget: Option<f64>,
) -> Result<crate::openrouter::OrView, String> {
    edit_cloud(&app, &state, |d| crate::openrouter::apply_budget(d, budget))
}

/// The one-time migration notice was read.
#[tauri::command]
fn dev_or_ack_notice(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<crate::openrouter::OrView, String> {
    if let Some(r) = state.router.get() {
        r.router().ack_cloud_notice();
    }
    edit_cloud(&app, &state, |d| {
        crate::openrouter::ack_notice(d);
        Ok(())
    })
}

/// STT "Test": the bundled 3 s public-domain clip through the saved
/// speech-to-text settings; `key` = an OpenRouter key typed but not saved
/// yet (`None` = the stored one). D85: on the LiteLLM proxy when it is the
/// speech provider, with its saved key. Needs no consent (not the user's
/// audio).
#[tauri::command]
async fn dev_or_test_stt(
    app: AppHandle,
    key: Option<String>,
) -> Result<murmur_router::HealthReport, String> {
    let state = app.state::<AppState>();
    let router = state.router.get().cloned().ok_or("router not ready")?;
    let cloud = state.prefs.read().unwrap().developer.cloud.clone();
    let key = match key.as_deref().map(str::trim) {
        Some(k) if !k.is_empty() => Some(murmur_router::SecretString::new(
            credentials::normalize_key(k)?,
        )),
        _ => None,
    };
    // D85: the proxy when it is the speech provider (the OpenRouter key
    // field's text is never sent there).
    let litellm = cloud.speech_provider() == murmur_router::CloudProvider::LiteLlm;
    tauri::async_runtime::spawn_blocking(move || {
        if litellm {
            router
                .router()
                .probe_custom_stt(&cloud.custom_cleanup, None)
        } else {
            router.router().probe_cloud(&cloud.openrouter, key)
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Cleanup "Test" result (a fixed sample sentence, never user text).
#[derive(serde::Serialize, Default)]
struct CleanupTest {
    ok: bool,
    text: Option<String>,
    error: Option<String>,
    message: Option<String>,
    latency_ms: Option<u32>,
    cost_usd: Option<f64>,
    model: String,
}

/// "Test cleanup" on the selected provider (D52): OpenRouter with its key,
/// or the custom server with its optional key (the saved one only for the
/// consented host). Never the OpenRouter key on a custom server.
#[tauri::command]
async fn dev_or_test_cleanup(app: AppHandle) -> Result<CleanupTest, String> {
    let state = app.state::<AppState>();
    let router = state.router.get().cloned().ok_or("router not ready")?;
    let cloud = state.prefs.read().unwrap().developer.cloud.clone();
    if !cloud.provider.is_openrouter() {
        let cc = cloud.custom_cleanup;
        let key = credentials::custom_key_for(
            None,
            || credentials::custom_key(&*state.creds),
            &cc,
            &cc.base_url,
        )?;
        return tauri::async_runtime::spawn_blocking(move || test_custom_cleanup(&cc, key))
            .await
            .map_err(|e| e.to_string());
    }
    let cfg = cloud.openrouter;
    tauri::async_runtime::spawn_blocking(move || test_cleanup(&router, &cfg))
        .await
        .map_err(|e| e.to_string())
}

fn test_custom_cleanup(
    cc: &murmur_router::cloud::CustomCleanupConfig,
    key: Option<String>,
) -> CleanupTest {
    #[cfg(feature = "cloud")]
    {
        let t = murmur_cloud::custom::test_cleanup(cc, key.map(murmur_router::SecretString::new));
        CleanupTest {
            ok: t.ok,
            text: t.text,
            error: t.error,
            message: t.message,
            latency_ms: t.latency_ms,
            cost_usd: t.cost_usd,
            model: t.model,
        }
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = key;
        CleanupTest {
            error: Some("cloud_not_configured".into()),
            model: cc.model.clone(),
            ..Default::default()
        }
    }
}

fn test_cleanup(router: &RouterAdapter, cfg: &murmur_router::OpenRouterConfig) -> CleanupTest {
    let model = cfg.cleanup.model.clone();
    #[cfg(feature = "cloud")]
    {
        use murmur_core::cleanup::Cleaner;
        let Some(key) = router.router().with_cloud_key(|k| k.cloned()) else {
            return CleanupTest {
                error: Some("cloud_not_configured".into()),
                message: Some("save an OpenRouter key first".into()),
                model,
                ..Default::default()
            };
        };
        let c = murmur_cloud::OpenRouterCleaner::new(cfg.into(), key);
        let prompt = murmur_core::cleanup::build_prompt(
            crate::openrouter::CLEANUP_SAMPLE,
            murmur_core::config::CleanupLevel::Light,
            murmur_core::config::Style::default(),
            &murmur_core::config::FieldContext::default(),
            &murmur_core::dictionary::Dictionary::default(),
        );
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_millis(cfg.cleanup.timeout_ms.max(800) * 2);
        let r = c.clean(&prompt, deadline);
        let call = c.last_call().unwrap_or_default();
        let latency_ms = Some(t0.elapsed().as_millis() as u32);
        match r {
            Ok(text) => CleanupTest {
                ok: true,
                text: Some(murmur_core::cleanup::strip_think(&text).trim().into()),
                latency_ms,
                cost_usd: call.cost_usd,
                model,
                ..Default::default()
            },
            Err(e) => CleanupTest {
                error: Some(
                    call.error
                        .map(str::to_string)
                        .unwrap_or_else(|| e.code().to_string()),
                ),
                latency_ms,
                model,
                ..Default::default()
            },
        }
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = router;
        CleanupTest {
            error: Some("cloud_not_configured".into()),
            model,
            ..Default::default()
        }
    }
}

#[tauri::command]
fn dev_or_cleanup_status(state: tauri::State<'_, AppState>) -> murmur_router::CleanupStatus {
    state
        .router
        .get()
        .map(|r| r.router().cleanup_status())
        .unwrap_or_default()
}

/// Save the OpenRouter key: Credential Manager (bound to openrouter.ai),
/// then the router. Never echoed back; the page gets `KeyState` only.
#[tauri::command]
fn dev_cloud_set_key(state: tauri::State<'_, AppState>, key: String) -> Result<KeyState, String> {
    let key = credentials::normalize_key(&key)?;
    credentials::store_openrouter_key(&*state.creds, &key)?;
    if let Some(r) = state.router.get() {
        r.load_cloud_keys(&*state.creds);
    }
    let dev = state.prefs.read().unwrap().developer.clone();
    refresh_debug_secrets(&state, &dev);
    Ok(credentials::key_state(
        &*state.creds,
        credentials::OPENROUTER,
    ))
}

#[tauri::command]
fn dev_cloud_clear_key(state: tauri::State<'_, AppState>) -> Result<KeyState, String> {
    state.creds.delete(credentials::OPENROUTER)?;
    if let Some(r) = state.router.get() {
        r.router().set_cloud_key(credentials::OPENROUTER, None);
    }
    Ok(credentials::key_state(
        &*state.creds,
        credentials::OPENROUTER,
    ))
}

/// D52: save the custom cleanup server's optional key (Credential Manager
/// `murmur/cloud/custom`), then the router. Never echoed back.
#[tauri::command]
fn dev_cloud_set_custom_key(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    key: String,
    base_url: String,
) -> Result<KeyState, String> {
    let key = credentials::normalize_key(&key)?;
    // D121: the key goes only to the address it was typed (and tested) with.
    edit_cloud(&app, &state, |d| {
        crate::openrouter::bind_custom_key(d, &base_url, now_unix_ms())
    })?;
    credentials::store_custom_key(&*state.creds, &key)?;
    if let Some(r) = state.router.get() {
        r.load_cloud_keys(&*state.creds);
    }
    let dev = state.prefs.read().unwrap().developer.clone();
    refresh_debug_secrets(&state, &dev);
    Ok(credentials::key_state(&*state.creds, credentials::CUSTOM))
}

#[tauri::command]
fn dev_cloud_clear_custom_key(state: tauri::State<'_, AppState>) -> Result<KeyState, String> {
    state.creds.delete(credentials::CUSTOM)?;
    if let Some(r) = state.router.get() {
        r.router().set_cloud_key(credentials::CUSTOM, None);
    }
    Ok(credentials::key_state(&*state.creds, credentials::CUSTOM))
}

/// D52 "Load models" / "Test connection": `GET {base_url}/models` with the
/// typed key, else the saved one only when `base_url`'s host is the
/// consented one ([`credentials::custom_key_for`]), else none. A saved key
/// held back is `{error: "consent_needed"}`, not a keyless call: the page
/// asks for this server's key (D121), it never moves the saved one.
/// `murmur_cloud::custom::models_with_speech_json`: `{models,
/// speech_models}` (D85) or `{error, message}` (a code and a line that
/// never holds the URL or the key).
#[tauri::command]
async fn dev_or_custom_models(
    app: AppHandle,
    base_url: String,
    key: Option<String>,
) -> Result<serde_json::Value, String> {
    let state = app.state::<AppState>();
    let typed = key.as_deref().is_some_and(|k| !k.trim().is_empty());
    let has_saved = credentials::key_state(&*state.creds, credentials::CUSTOM).set;
    let cc = state
        .prefs
        .read()
        .unwrap()
        .developer
        .cloud
        .custom_cleanup
        .clone();
    if credentials::saved_custom_key_withheld(typed, has_saved, &cc, &base_url) {
        // Calling without the key would only get a 401 that hides why.
        return Ok(serde_json::json!({
            "error": "consent_needed",
            "message": "the saved key is for another address",
        }));
    }
    let key = credentials::custom_key_for(
        key.as_deref(),
        || credentials::custom_key(&*state.creds),
        &cc,
        &base_url,
    )?;
    tauri::async_runtime::spawn_blocking(move || custom_models(&base_url, key))
        .await
        .map_err(|e| e.to_string())
}

fn custom_models(base_url: &str, key: Option<String>) -> serde_json::Value {
    #[cfg(feature = "cloud")]
    {
        let key = key.map(murmur_router::SecretString::new);
        // D85: with the speech models among them.
        murmur_cloud::custom::models_with_speech_json(
            base_url,
            key.as_ref(),
            Duration::from_secs(8),
        )
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = (base_url, key);
        serde_json::json!({"error": "cloud_not_configured", "message": "not in this build"})
    }
}

/// D52: the custom server address as the router normalises it —
/// `{url, host, model_ok}` or `{error: "bad_base_url", message, model_ok}`
/// (same JSON as Android's `nativeCustomCleanupAddress`). The page uses it
/// for the shown URL and the consent-host decision; it never parses URLs.
#[tauri::command]
fn dev_custom_cleanup_address(base_url: String, model: String) -> serde_json::Value {
    crate::openrouter::custom_address(&base_url, &model)
}

#[tauri::command]
fn dev_cloud_usage(state: tauri::State<'_, AppState>) -> crate::cloud::UsageView {
    or_view(&state).usage
}

#[tauri::command]
fn dev_cloud_reset_usage(state: tauri::State<'_, AppState>) -> crate::cloud::UsageView {
    if let Some(r) = state.router.get() {
        r.router().reset_cloud_usage();
        persist_usage(&state, r);
    }
    dev_cloud_usage(state)
}

fn persist_usage(state: &AppState, r: &RouterAdapter) {
    if !r.cloud_capabilities().cloud {
        return;
    }
    if let Err(e) = crate::cloud::save_usage(&state.usage_path, &r.cloud_usage()) {
        eprintln!("[cloud] could not save usage: {e}");
        debug_log::event("cloud", &format!("could not save usage: {e}"));
    }
}

// ---------------------------------------------------------------- windows

fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(SETTINGS) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Show the Scratchpad (the Quick note), creating the window if it is closed.
fn show_scratchpad(app: &AppHandle) {
    show_notes_window(app, format!("note={}", notes::SCRATCHPAD));
}

/// Run `f` on the main thread from the event loop, never inline. Use it
/// for anything that builds a webview window: `run_on_main_thread` runs its
/// closure at once when the caller is already on the main thread, and a
/// sync command is, inside the calling window's WebView2 request callback.
/// Building a WebView2 there waits on a callback WebView2 never delivers
/// re-entrantly (the deadlock tauri documents for sync commands): the
/// Scratchpad window stayed `about:blank` and the event loop stopped (dead
/// ✕, no typing). From the main thread it posts from a worker task, which
/// always goes through the loop; from any other thread it posts directly,
/// keeping that thread's calls in order (a meeting prompt's show, then its
/// close).
fn post_to_main_thread(app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
    let h = app.clone();
    let task = move || f(&h);
    let on_main = MAIN_THREAD
        .get()
        .is_none_or(|t| *t == std::thread::current().id());
    if on_main {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = app.run_on_main_thread(task);
        });
    } else {
        let _ = app.run_on_main_thread(task);
    }
}

/// The event loop's thread (set in `setup`), for [`post_to_main_thread`].
static MAIN_THREAD: OnceLock<std::thread::ThreadId> = OnceLock::new();

/// The notes window's WebView theme: the app's `theme` pref when it is
/// set, else `None` (follow Windows). The page follows it through
/// `prefers-color-scheme`.
fn notes_window_theme(pref: crate::prefs::Theme) -> Option<tauri::Theme> {
    match pref {
        crate::prefs::Theme::Light => Some(tauri::Theme::Light),
        crate::prefs::Theme::Dark => Some(tauri::Theme::Dark),
        crate::prefs::Theme::System => None,
    }
}

/// The notes window's first-frame colour: the page's `--background-tertiary`
/// in the app's `theme` pref (`system` = `windows`, Windows' app mode; dark
/// when unknown), so the window never flashes white before scratchpad.css
/// applies.
fn notes_window_background(
    pref: crate::prefs::Theme,
    windows: Option<tauri::Theme>,
) -> tauri::window::Color {
    match notes_window_theme(pref).or(windows) {
        Some(tauri::Theme::Light) => tauri::window::Color(0xf5, 0xf4, 0xf0, 0xff),
        _ => tauri::window::Color(0x20, 0x20, 0x20, 0xff),
    }
}

/// Show the notes window on `notes::window_page(query)` (`note=<id>` = that
/// note in the editor, `view=notes` = the Notes list), creating it if it is
/// closed and navigating it if it shows something else (the page flushes
/// its note on the way out). Called from sync commands, so it goes through
/// [`post_to_main_thread`].
fn show_notes_window(app: &AppHandle, query: String) {
    post_to_main_thread(app, move |h| build_or_show_notes_window(h, &query));
}

fn build_or_show_notes_window(h: &AppHandle, query: &str) {
    let page = notes::window_page(query);
    if let Some(w) = h.get_webview_window(SCRATCHPAD) {
        if let Ok(cur) = w.url() {
            if cur.query() != Some(query) {
                if let Ok(url) = cur.join(&page) {
                    let _ = w.navigate(url);
                }
            }
        }
        let _ = w.show();
        let _ = w.unminimize();
        focus_notes_window(&w);
        return;
    }
    let pref = h.state::<AppState>().prefs.read().unwrap().theme;
    let windows = h.get_webview_window(SETTINGS).and_then(|w| w.theme().ok());
    let built = WebviewWindowBuilder::new(h, SCRATCHPAD, WebviewUrl::App(page.into()))
        .title("Notes — Murmur")
        .inner_size(520.0, 560.0)
        .min_inner_size(320.0, 240.0)
        .theme(notes_window_theme(pref))
        .background_color(notes_window_background(pref, windows))
        .center()
        .focused(true)
        .build();
    match built {
        Ok(w) => focus_notes_window(&w),
        Err(e) => {
            eprintln!("[scratchpad] {e}");
            debug_log::event("scratchpad", &e.to_string());
        }
    }
}

/// Put the notes window in front with the keyboard focus. `.focused(true)`
/// and `set_focus` only ask Windows, which refuses while another app holds
/// the foreground (the new-note shortcut from another app): the window
/// then opened behind it and typing went elsewhere. The page puts the caret
/// in the editor once the note loads.
fn focus_notes_window(w: &WebviewWindow) {
    let front = hwnd_of(w).is_some_and(crate::foreground::win::bring_to_front);
    if !front {
        debug_log::event("scratchpad", "the notes window did not come to the front");
    }
}

/// Never take focus from the app being dictated into; never show in
/// Alt+Tab; click-through.
fn make_overlay_passive(w: &WebviewWindow) {
    let _ = w.set_ignore_cursor_events(true);
    if let Some(h) = hwnd_of(w) {
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let add = (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | add);
        }
    }
}

/// Click-through except while the cursor is over the locked pill or the
/// bubble's settings link, so the hands-free ✕/✓ and "Fix →" are clickable
/// but the transparent canvas never eats clicks.
fn spawn_hover_watch(
    app: AppHandle,
    state: Arc<Mutex<OverlayState>>,
    link: Arc<Mutex<Option<crate::overlay::Rect>>>,
) {
    let _ = std::thread::Builder::new()
        .name("murmur-overlay-hover".into())
        .spawn(move || {
            let mut ignoring = true;
            loop {
                std::thread::sleep(Duration::from_millis(30));
                let st = state.lock().unwrap().clone();
                let link = *link.lock().unwrap();
                if st != OverlayState::ActiveLocked && link.is_none() && ignoring {
                    continue;
                }
                let Some(w) = app.get_webview_window(OVERLAY) else {
                    continue;
                };
                // A hidden overlay has no link to click, whatever the page said last.
                let link = link.filter(|_| w.is_visible().unwrap_or(false));
                let want = match hwnd_of(&w) {
                    Some(h) if st == OverlayState::ActiveLocked || link.is_some() => {
                        let mut r = RECT::default();
                        let mut p = POINT::default();
                        let ok = unsafe {
                            GetWindowRect(h, &mut r).is_ok() && GetCursorPos(&mut p).is_ok()
                        };
                        !ok || crate::overlay::click_through(
                            &st,
                            crate::overlay::Rect {
                                left: r.left as f64,
                                top: r.top as f64,
                                right: r.right as f64,
                                bottom: r.bottom as f64,
                            },
                            w.scale_factor().unwrap_or(1.0),
                            (p.x as f64, p.y as f64),
                            link,
                        )
                    }
                    _ => true,
                };
                if want != ignoring && w.set_ignore_cursor_events(want).is_ok() {
                    ignoring = want;
                }
            }
        });
}

// ------------------------------------------------------- bar show / place
//
// The bar sometimes did not appear while dictating, with several monitors
// and with the laptop screen alone. So every show re-places it on the
// active monitor's current work area (monitors, docking, DPI and a taskbar
// that appeared after autostart all change that) and re-asserts topmost; a
// display, work-area or DPI change re-places a bar that is up. A fresh show
// is logged and watched until the page paints.

/// After a show, the page has [`PAINT_NUDGE`] to ack a painted frame before
/// the window is told to repaint, and [`PAINT_WARN`] before the state is
/// re-sent; [`PAINT_RESEND_WAIT`] later the outcome of that is logged.
const PAINT_NUDGE: Duration = Duration::from_millis(150);
const PAINT_WARN: Duration = Duration::from_millis(500);
const PAINT_RESEND_WAIT: Duration = Duration::from_millis(500);
/// Most windows above the bar the z-order check looks at.
const ZORDER_WALK_MAX: usize = 1024;

fn overlay_hwnd(app: &AppHandle) -> Option<HWND> {
    app.get_webview_window(OVERLAY).as_ref().and_then(hwnd_of)
}

fn px_rect(r: RECT) -> crate::overlay::PxRect {
    crate::overlay::PxRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

/// The monitor under the cursor, else the foreground window's, else the
/// primary.
fn active_monitor() -> HMONITOR {
    unsafe {
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_ok() {
            let m = MonitorFromPoint(p, MONITOR_DEFAULTTONULL);
            if !m.is_invalid() {
                return m;
            }
        }
        let fg = GetForegroundWindow();
        if !fg.is_invalid() {
            let m = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
            if !m.is_invalid() {
                return m;
            }
        }
        MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
    }
}

/// Current work area and DPI scale of `m` (primary work area at 100 % if
/// the monitor is gone).
fn monitor_area(m: HMONITOR) -> (crate::overlay::PxRect, f64) {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(m, &mut mi).as_bool() {
            let (mut dx, mut dy) = (0u32, 0u32);
            let dpi = match GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) {
                Ok(()) => dx,
                Err(_) => 0,
            };
            return (px_rect(mi.rcWork), crate::overlay::scale_for_dpi(dpi));
        }
        let mut wa = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut wa as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        (px_rect(wa), 1.0)
    }
}

fn window_rect(h: HWND) -> crate::overlay::PxRect {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    px_rect(r)
}

fn is_topmost(h: HWND) -> bool {
    let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) };
    ex & WS_EX_TOPMOST.0 as isize != 0
}

/// Hidden by DWM although "visible" (a suspended Store app, another
/// virtual desktop): it draws nothing.
fn is_cloaked(h: HWND) -> bool {
    let mut cloaked = 0u32;
    let got = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
    };
    got.is_ok() && cloaked != 0
}

/// Window class name (never the title, which can hold the user's text).
fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The class of a visible topmost window above the bar in z-order that
/// overlaps `pill`, if one does.
fn topmost_cover(h: HWND, pill: crate::overlay::PxRect) -> Option<String> {
    let mut cur = h;
    for _ in 0..ZORDER_WALK_MAX {
        cur = unsafe { GetWindow(cur, GW_HWNDPREV) }.ok()?;
        let shown = unsafe { IsWindowVisible(cur) }.as_bool();
        if shown && is_topmost(cur) && !is_cloaked(cur) && window_rect(cur).intersects(&pill) {
            return Some(class_name(cur));
        }
    }
    None
}

/// Move the bar to its rect on monitor `m`, topmost, without activating it
/// (`show`: and show it). Moving onto a monitor with another DPI makes the
/// window resize itself (WM_DPICHANGED), so the rect is checked and set
/// once more; a miss after that is logged. Returns the work area and scale
/// used.
fn place_overlay(h: HWND, m: HMONITOR, show: bool) -> (crate::overlay::PxRect, f64) {
    let (work, scale) = monitor_area(m);
    let want = crate::overlay::bar_rect(work, scale);
    let flags = if show {
        SWP_NOACTIVATE | SWP_SHOWWINDOW
    } else {
        SWP_NOACTIVATE
    };
    let mut got = want;
    for _ in 0..2 {
        let _ = unsafe {
            SetWindowPos(
                h,
                HWND_TOPMOST,
                want.left,
                want.top,
                want.width(),
                want.height(),
                flags,
            )
        };
        got = window_rect(h);
        if got == want {
            return (work, scale);
        }
    }
    let r = |r: crate::overlay::PxRect| format!("{},{},{},{}", r.left, r.top, r.right, r.bottom);
    let msg = format!(
        "placement missed: want {} got {} scale={scale:.2}",
        r(want),
        r(got)
    );
    eprintln!("[overlay] {msg}");
    debug_log::event("overlay_warn", &msg);
    (work, scale)
}

/// Startup: bottom centre of the primary monitor, still hidden.
fn position_overlay(w: &WebviewWindow) {
    if let Some(h) = hwnd_of(w) {
        let primary = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
        place_overlay(h, primary, false);
    }
}

/// Should the bar be up ([`crate::overlay::bar_wanted`]).
fn overlay_wanted(app: &AppHandle) -> bool {
    let st = app.state::<AppState>();
    let always = st.prefs.read().unwrap().show_murmur_bar_always;
    let recording = st.meetings.get().is_some_and(|m| m.is_recording());
    let state = st.overlay_state.lock().unwrap().clone();
    crate::overlay::bar_wanted(&state, always, recording)
}

/// Bring the bar in line with the current state. It runs on the UI thread
/// (queued from any other thread, at once when called on it) and decides
/// from the state when it runs, not when it was asked. So a caller that
/// looked earlier (the meeting indicator) cannot hide a bar a dictation has
/// shown since. `new_dictation`: move it to the active monitor and re-raise
/// it even if it is already up.
fn sync_overlay(app: &AppHandle, new_dictation: bool) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || apply_overlay(&h, new_dictation));
}

fn apply_overlay(app: &AppHandle, new_dictation: bool) {
    let Some(h) = overlay_hwnd(app) else {
        return;
    };
    let was_visible = unsafe { IsWindowVisible(h) }.as_bool();
    if !overlay_wanted(app) {
        if was_visible {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
        return;
    }
    // A fresh show follows the user; a bar that is up stays on its monitor
    // but takes that monitor's current work area and DPI.
    let fresh = new_dictation || !was_visible;
    let monitor = if fresh {
        active_monitor()
    } else {
        unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY) }
    };
    let (work, scale) = place_overlay(h, monitor, true);
    if !fresh {
        return;
    }
    let rect = window_rect(h);
    let check = crate::overlay::ShowCheck {
        visible: unsafe { IsWindowVisible(h) }.as_bool(),
        topmost: is_topmost(h),
        covered_by: topmost_cover(h, crate::overlay::pill_screen_rect(rect, scale)),
        rect,
        work,
        scale,
    };
    debug_log::event("overlay", &check.line());
    if let Some(problem) = check.problem() {
        eprintln!("[overlay] {problem}: {}", check.line());
        debug_log::event("overlay_warn", problem);
    }
    watch_paint(app);
}

/// The app handle for [`display_change_proc`] (a plain Win32 callback).
static OVERLAY_APP: OnceLock<AppHandle> = OnceLock::new();

/// Re-place the bar when monitors change (WM_DISPLAYCHANGE), the work area
/// changes (a taskbar moved, resized or appeared: WM_SETTINGCHANGE with
/// SPI_SETWORKAREA) or the bar's DPI changes (WM_DPICHANGED). Must run on
/// the UI thread, which owns the window.
fn watch_display_changes(w: &WebviewWindow) {
    let _ = OVERLAY_APP.set(w.app_handle().clone());
    if let Some(h) = hwnd_of(w) {
        unsafe {
            let _ = SetWindowSubclass(h, Some(display_change_proc), 1, 0);
        }
    }
}

unsafe extern "system" fn display_change_proc(
    h: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let changed = match msg {
        WM_DISPLAYCHANGE | WM_DPICHANGED => true,
        WM_SETTINGCHANGE => wparam.0 == SPI_SETWORKAREA.0 as usize,
        _ => false,
    };
    let result = DefSubclassProc(h, msg, wparam, lparam);
    if changed {
        if let Some(app) = OVERLAY_APP.get().cloned() {
            // From another thread, so the re-place is queued behind this
            // message (and the window's own DPI resize) instead of nesting
            // inside it.
            let _ = std::thread::Builder::new()
                .name("murmur-overlay-display".into())
                .spawn(move || sync_overlay(&app, false));
        }
    }
    result
}

/// Repaint the bar's window and its WebView2 child now.
fn redraw_overlay(app: &AppHandle) {
    if let Some(h) = overlay_hwnd(app) {
        unsafe {
            let _ = RedrawWindow(
                h,
                None,
                HRGN::default(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        }
    }
}

/// Number this show and tell the page (`overlay:shown`); it acks with
/// `overlay_action` painted once a frame is drawn. A hidden WebView2 can be
/// slow to repaint after the window is shown, which leaves a blank (and
/// so invisible) bar: no ack within [`PAINT_NUDGE`] → repaint the window;
/// none within [`PAINT_WARN`] → warn and re-send the state once. Not
/// watched before the page listens ([`crate::overlay::PaintWatch`]).
fn watch_paint(app: &AppHandle) {
    let paint = app.state::<AppState>().paint.clone();
    let Some(seq) = paint.begin() else {
        return;
    };
    let _ = app.emit_to(OVERLAY, "overlay:shown", seq);
    let app = app.clone();
    let waiting = move |app: &AppHandle| paint.waiting(seq) && overlay_wanted(app);
    let _ = std::thread::Builder::new()
        .name("murmur-overlay-paint".into())
        .spawn(move || {
            std::thread::sleep(PAINT_NUDGE);
            if !waiting(&app) {
                return;
            }
            debug_log::event(
                "overlay",
                &format!("show {seq}: no painted ack yet; repainting"),
            );
            let h = app.clone();
            let _ = app.run_on_main_thread(move || redraw_overlay(&h));
            std::thread::sleep(PAINT_WARN - PAINT_NUDGE);
            if !waiting(&app) {
                return;
            }
            let msg = format!(
                "show {seq}: no painted ack {} ms after show; re-sending the state",
                PAINT_WARN.as_millis()
            );
            eprintln!("[overlay] {msg}");
            debug_log::event("overlay_warn", &msg);
            let cur = app
                .state::<AppState>()
                .overlay_state
                .lock()
                .unwrap()
                .clone();
            let _ = app.emit_to(OVERLAY, "dictation:status", &cur);
            let _ = app.emit_to(OVERLAY, "overlay:shown", seq);
            std::thread::sleep(PAINT_RESEND_WAIT);
            let outcome = if waiting(&app) {
                "still no painted ack after re-send"
            } else {
                "painted (or superseded) after re-send"
            };
            debug_log::event("overlay", &format!("show {seq}: {outcome}"));
        });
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
    let (mut prefs, outcome) = Prefs::load(&path);
    if let LoadOutcome::Corrupt(bak) = &outcome {
        eprintln!("[prefs] corrupt prefs moved to {}", bak.display());
    }
    let open_window = prefs.opens_window_at_start();
    let creds = credentials::system_store();
    let usage_path = crate::cloud::usage_path(appdata.as_deref());
    // D28, once: a D18 provider list becomes the single OpenRouter config,
    // other providers' keys leave Credential Manager (before any router or
    // key load sees them).
    let migrated = crate::cloud::migrate_d28(&mut prefs.developer, &*creds, &usage_path);
    // D78: one Cloud provider at a time (LiteLLM has no cloud speech here).
    let one_provider = prefs.developer.one_cloud_provider();
    // D121: a saved own AI server needs no consent (older files may lack it).
    let implied = crate::openrouter::imply_own_server_consent(
        &mut prefs.developer.cloud,
        now_unix_ms(),
        credentials::key_state(&*creds, credentials::CUSTOM).set,
    );
    if migrated.is_some() || one_provider || implied {
        if let Err(e) = prefs.save(&path) {
            eprintln!("[cloud] could not save the migrated settings: {e}");
        }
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
            setup_server: Mutex::new(None),
            router: OnceLock::new(),
            dictating: OnceLock::new(),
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
            notes: Arc::new(Mutex::new(AutoSave::new(
                NoteStore::new(notes_dir),
                notes::SAVE_DEBOUNCE_MS,
            ))),
            started: Instant::now(),
            downloads: Arc::new(crate::model_download::Downloads::default()),
            meetings: OnceLock::new(),
            meeting_item: OnceLock::new(),
            meeting_detect: OnceLock::new(),
            overlay_state: Arc::new(Mutex::new(OverlayState::Resting)),
            paint: Arc::new(crate::overlay::PaintWatch::default()),
        })
        .invoke_handler(tauri::generate_handler![
            get_prefs,
            keyboard_language,
            set_prefs,
            list_microphones,
            list_voices,
            get_model_status,
            setup_server_snapshot,
            setup_server_restore,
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
            model_download_cancel,
            model_delete,
            transforms_reset,
            transform_try,
            voice_action_try,
            voice_action_template,
            voice_action_test,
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
            dev_reset_circuit,
            dev_reset_defaults,
            dev_unlock,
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
            dev_command_route_set,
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
            meeting_state,
            meeting_toggle,
            meeting_list,
            meeting_get,
            meeting_copy,
            meeting_delete,
            meeting_retry,
            meeting_summarise,
            meeting_prompt_answer,
            meeting_prompt_fit,
            plugin_popup_fit
        ])
        .on_window_event(|window, event| {
            if window.label() == SETTINGS {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            // Save on close: the page sent its last edit already.
            if window.label() == SCRATCHPAD && matches!(event, WindowEvent::Destroyed) {
                let st = window.app_handle().state::<AppState>();
                // Whichever note it showed (one window, one note at a time).
                log_note_writes(st.notes.lock().unwrap().flush_all());
            }
        })
        .setup(move |app| {
            let _ = MAIN_THREAD.set(std::thread::current().id());
            let handle = app.handle().clone();
            start_team_refresh(&handle);
            let h = handle.clone();
            instance.listen(move || show_settings(&h));

            // Tray.
            let model_item =
                MenuItem::with_id(app, "model", "Speech model: loading…", true, None::<&str>)?;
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
            let scratch = MenuItem::with_id(app, "scratchpad", "Scratchpad…", true, None::<&str>)?;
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
                    "quit" => app.exit(0),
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
            // Local engine (client builds): load in the background; the
            // tray notice tracks it. Server-only builds have no model slot.
            let caps = BuildCaps::current();
            let local = caps.local.then(MurmurCoreAdapter::new);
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
                    core.load(ModelSpec::from_prefs(&p, appdata.as_deref()));
                    core.load_language(LanguageSpec::from_prefs(&p, appdata.as_deref()));
                    core.load_llm(LlmSpec::from_prefs(&p, appdata.as_deref()));
                } else {
                    let _ = model_item
                        .set_text("Speech model: loads on demand if the server is unreachable");
                }
                let _ = app.state::<AppState>().core.set(core.clone());
            } else {
                let _ = model_item.set_text("Speech: your murmur-server (no local model)");
                let _ = llm_item.set_text("AI cleanup: on the server");
            }
            // Every dictation goes through the router (D17).
            let dev = prefs.read().unwrap().developer.clone();
            let cfg = router_adapter::router_config(&dev, caps).unwrap_or_else(|e| {
                eprintln!("[developer] invalid settings, using defaults: {e}");
                debug_log::event("settings", &format!("invalid developer settings: {e}"));
                router_adapter::router_config(&DevSettings::default(), caps)
                    .expect("default router config")
            });
            let router = RouterAdapter::new(cfg, local, router_adapter::remote_factory());
            {
                let p = prefs.read().unwrap();
                router.set_on_demand_with(
                    on_demand_spec(&p, appdata.as_deref()),
                    LanguageSpec::from_prefs(&p, appdata.as_deref()),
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
                let p = prefs.clone();
                let r = Arc::downgrade(&router);
                router.on_route(move |last| {
                    // S/L only when asked for; C and cloud failures always (C7).
                    if p.read().unwrap().developer.show_engine_badge || last.always_badge() {
                        let _ = h.emit_to(OVERLAY, "dictation:route", last.badge());
                    }
                    if let Some(r) = r.upgrade() {
                        if last.engine.as_deref() == Some("cloud")
                            || last.llm_engine.as_deref() == Some("cloud")
                        {
                            persist_usage(&h.state::<AppState>(), &r);
                        }
                        let _ = h.emit_to(SETTINGS, "dev:route", r.route_view());
                    }
                });
            }
            let _ = app.state::<AppState>().router.set(router.clone());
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
                .with_debug_log(debug.clone());
            let pending = suggestions.lock().unwrap().data.pending.len();
            show_suggestion_count(&handle, pending);
            let dictating = controller.dictating_flag();
            let _ = app.state::<AppState>().dictating.set(dictating.clone());
            // D51: a hidden Notetaker starts nothing (no recorder, no
            // resumed transcription, no call detector); its meetings on
            // disk stay as they are.
            if meetings::NOTETAKER_ENABLED {
                let m = setup_meetings(&handle, dictating.clone());
                let _ = app.state::<AppState>().meetings.set(m.clone());
                setup_meeting_detection(&handle, m);
            }
            std::thread::Builder::new()
                .name("murmur-controller".into())
                .spawn(move || controller.run(rx))?;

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

            spawn_note_saver(handle.clone());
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
                if let Some(r) = st.router.get() {
                    persist_usage(&st, r);
                }
                // Quit with the Scratchpad open: its last edits.
                log_note_writes(st.notes.lock().unwrap().flush_all());
                // A recording is kept and transcribed next start.
                if let Some(m) = st.meetings.get() {
                    m.shutdown();
                }
            }
            _ => {}
        });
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
