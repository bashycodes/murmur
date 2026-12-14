//! The Win32 [`Platform`] the controller drives: capture, paste, sounds,
//! overlay state and the tray's suggestion count.

use super::*;

pub(super) struct WinPlatform {
    pub(super) app: AppHandle,
    pub(super) capture: Mutex<Option<Capture>>,
    pub(super) ducker: Ducker,
    /// Last state sent to the pill (the hover watcher reads it).
    pub(super) overlay_state: Arc<Mutex<OverlayState>>,
    /// Read aloud: the system voice.
    pub(super) tts: crate::tts::Tts,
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

    fn api_app(&self, name: &str) {
        let _ = self.app.emit_to(OVERLAY, "dictation:api-app", name);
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
        started: crate::controller::SpeechStarted,
        done: crate::controller::SpeechDone,
    ) {
        self.tts.speak(text, lang, voice, rate, started, done);
    }

    fn play_audio(
        &self,
        audio: Vec<u8>,
        started: crate::controller::SpeechStarted,
        done: crate::controller::SpeechDone,
    ) {
        self.tts.play_audio(audio, started, done);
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

    fn selection_seen(&self) -> bool {
        // D190: UIA alone, short: a control without TextPattern (or a slow
        // one) reads as nothing selected, so the hold stays a dictation.
        matches!(
            uia::selection(Duration::from_millis(300)),
            Some(crate::context::UiaSelection::Text(t)) if !t.trim().is_empty()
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

    fn save_prefs(&self) {
        let st = self.app.state::<AppState>();
        let prefs = st.prefs.read().unwrap().clone();
        if let Err(e) = prefs.save(&st.path) {
            eprintln!("[prefs] {e}");
        }
    }

    fn suggestions_changed(&self, pending: usize) {
        show_suggestion_count(&self.app, pending);
    }

    fn open_scratchpad(&self) {
        show_scratchpad(&self.app);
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
pub(super) fn show_suggestion_count(app: &AppHandle, pending: usize) {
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
