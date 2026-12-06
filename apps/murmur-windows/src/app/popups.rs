//! Small corner windows: the "Record this meeting?" prompt and the plugin
//! popup.

use super::*;

pub(super) const MEETING_PROMPT: &str = "meeting-prompt";
/// The prompt's width in logical px; its height is the page's
/// (`meeting_prompt_fit`), 132 until the page has measured itself.
pub(super) const MEETING_PROMPT_WIDTH: f64 = 360.0;

/// "Record this meeting?" (`meeting-prompt.html?app=Zoom`): a small
/// always-on-top window at the bottom right of the work area that never
/// takes focus from the call. `None` closes it. Through
/// [`post_to_main_thread`], so a main-thread caller cannot deadlock it.
pub(super) fn show_meeting_prompt(app: &AppHandle, which: Option<meetings::detect::App>) {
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
pub(super) fn position_corner(w: &WebviewWindow) {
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
pub(super) fn meeting_prompt_fit(window: WebviewWindow, height: f64) {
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

pub(super) const PLUGIN_POPUP: &str = "plugin-popup";
/// The pop-up's width in logical px; its height is the page's
/// (`plugin_popup_fit`), 160 until the page has measured itself.
pub(super) const PLUGIN_POPUP_WIDTH: f64 = 420.0;

/// A plugin's "Show in a pop-up" output (D135): `plugin-popup.html` with
/// `text`, focused (so Esc and Copy work) and always on top in the bottom
/// right corner, like the meeting prompt. A newer result replaces an open
/// one. The text goes in as an init script, never in the URL.
pub(super) fn show_plugin_popup(app: &AppHandle, text: &str) {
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
pub(super) fn plugin_popup_fit(window: WebviewWindow, height: f64) {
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
