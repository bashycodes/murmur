//! Showing and placing the Murmur bar.
//!
//! The bar sometimes did not appear while dictating, with several monitors
//! and with the laptop screen alone. So every show re-places it on the
//! active monitor's current work area (monitors, docking, DPI and a taskbar
//! that appeared after autostart all change that) and re-asserts topmost; a
//! display, work-area or DPI change re-places a bar that is up. A fresh show
//! is logged and watched until the page paints.

use super::*;

/// After a show, the page has [`PAINT_NUDGE`] to ack a painted frame before
/// the window is told to repaint, and [`PAINT_WARN`] before the state is
/// re-sent; [`PAINT_RESEND_WAIT`] later the outcome of that is logged.
pub(super) const PAINT_NUDGE: Duration = Duration::from_millis(150);
pub(super) const PAINT_WARN: Duration = Duration::from_millis(500);
pub(super) const PAINT_RESEND_WAIT: Duration = Duration::from_millis(500);
/// Most windows above the bar the z-order check looks at.
pub(super) const ZORDER_WALK_MAX: usize = 1024;

pub(super) fn overlay_hwnd(app: &AppHandle) -> Option<HWND> {
    app.get_webview_window(OVERLAY).as_ref().and_then(hwnd_of)
}

pub(super) fn px_rect(r: RECT) -> crate::overlay::PxRect {
    crate::overlay::PxRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

/// The monitor under the cursor, else the foreground window's, else the
/// primary.
pub(super) fn active_monitor() -> HMONITOR {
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
pub(super) fn monitor_area(m: HMONITOR) -> (crate::overlay::PxRect, f64) {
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

pub(super) fn window_rect(h: HWND) -> crate::overlay::PxRect {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    px_rect(r)
}

pub(super) fn is_topmost(h: HWND) -> bool {
    let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) };
    ex & WS_EX_TOPMOST.0 as isize != 0
}

/// Hidden by DWM although "visible" (a suspended Store app, another
/// virtual desktop): it draws nothing.
pub(super) fn is_cloaked(h: HWND) -> bool {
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
pub(super) fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The class of a visible topmost window above the bar in z-order that
/// overlaps `pill`, if one does.
pub(super) fn topmost_cover(h: HWND, pill: crate::overlay::PxRect) -> Option<String> {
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
pub(super) fn place_overlay(h: HWND, m: HMONITOR, show: bool) -> (crate::overlay::PxRect, f64) {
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
pub(super) fn position_overlay(w: &WebviewWindow) {
    if let Some(h) = hwnd_of(w) {
        let primary = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
        place_overlay(h, primary, false);
    }
}

/// Should the bar be up ([`crate::overlay::bar_wanted`]).
pub(super) fn overlay_wanted(app: &AppHandle) -> bool {
    let st = app.state::<AppState>();
    let recording = st.meetings.get().is_some_and(|m| m.is_recording());
    let state = st.overlay_state.lock().unwrap().clone();
    crate::overlay::bar_wanted(&state, recording)
}

/// Bring the bar in line with the current state. It runs on the UI thread
/// (queued from any other thread, at once when called on it) and decides
/// from the state when it runs, not when it was asked. So a caller that
/// looked earlier (the meeting indicator) cannot hide a bar a dictation has
/// shown since. `new_dictation`: move it to the active monitor and re-raise
/// it even if it is already up.
pub(super) fn sync_overlay(app: &AppHandle, new_dictation: bool) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || apply_overlay(&h, new_dictation));
}

pub(super) fn apply_overlay(app: &AppHandle, new_dictation: bool) {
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
pub(super) static OVERLAY_APP: OnceLock<AppHandle> = OnceLock::new();

/// Re-place the bar when monitors change (WM_DISPLAYCHANGE), the work area
/// changes (a taskbar moved, resized or appeared: WM_SETTINGCHANGE with
/// SPI_SETWORKAREA) or the bar's DPI changes (WM_DPICHANGED). Must run on
/// the UI thread, which owns the window.
pub(super) fn watch_display_changes(w: &WebviewWindow) {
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
pub(super) fn redraw_overlay(app: &AppHandle) {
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
pub(super) fn watch_paint(app: &AppHandle) {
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
