//! Settings, scratchpad and notes windows, and the overlay's
//! click-through and hover handling.

use super::*;

pub(super) fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(SETTINGS) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Show the Scratchpad (the Quick note), creating the window if it is closed.
pub(super) fn show_scratchpad(app: &AppHandle) {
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
pub(super) fn post_to_main_thread(app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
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
pub(super) static MAIN_THREAD: OnceLock<std::thread::ThreadId> = OnceLock::new();

/// The notes window's WebView theme: the app's `theme` pref when it is
/// set, else `None` (follow Windows). The page follows it through
/// `prefers-color-scheme`.
pub(super) fn notes_window_theme(pref: crate::prefs::Theme) -> Option<tauri::Theme> {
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
pub(super) fn notes_window_background(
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
pub(super) fn show_notes_window(app: &AppHandle, query: String) {
    post_to_main_thread(app, move |h| build_or_show_notes_window(h, &query));
}

pub(super) fn build_or_show_notes_window(h: &AppHandle, query: &str) {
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
pub(super) fn focus_notes_window(w: &WebviewWindow) {
    let front = hwnd_of(w).is_some_and(crate::foreground::win::bring_to_front);
    if !front {
        debug_log::event("scratchpad", "the notes window did not come to the front");
    }
}

/// Never take focus from the app being dictated into; never show in
/// Alt+Tab; click-through.
pub(super) fn make_overlay_passive(w: &WebviewWindow) {
    if let Some(h) = hwnd_of(w) {
        set_overlay_style(h, true);
    }
}

/// The overlay's extended style: passive (never activated, not in
/// Alt+Tab, topmost, layered) and click-through (`WS_EX_TRANSPARENT`) when
/// `click_through`. Not tao's `set_ignore_cursor_events`: the bar is shown
/// with raw Win32 (`apply_overlay`), so tao still thinks it hidden and its
/// style update ends in `ShowWindow(SW_HIDE)` — the bar (and the reading
/// card's Pause / Stop) vanished as the cursor reached a button; it also
/// rewrote the style without `WS_EX_NOACTIVATE`. `WS_EX_LAYERED` is set
/// once with the rest and never cleared (a window that newly gets it is
/// not drawn until its layered attributes are set); only
/// `WS_EX_TRANSPARENT` toggles. One lock: setup and the hover thread both
/// read-modify-write the style.
pub(super) fn set_overlay_style(h: HWND, click_through: bool) {
    static STYLE: Mutex<()> = Mutex::new(());
    let _one = STYLE.lock().unwrap();
    let passive =
        (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0 | WS_EX_LAYERED.0) as isize;
    let through = WS_EX_TRANSPARENT.0 as isize;
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) | passive;
        let ex = if click_through {
            ex | through
        } else {
            ex & !through
        };
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
    }
}

/// Click-through except while the cursor is over the locked pill or the
/// bubble's settings link, so the hands-free ✕/✓ and "Fix →" are clickable
/// but the transparent canvas never eats clicks.
pub(super) fn spawn_hover_watch(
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
                if want != ignoring {
                    if let Some(h) = hwnd_of(&w) {
                        set_overlay_style(h, want);
                        ignoring = want;
                    }
                }
            }
        });
}
