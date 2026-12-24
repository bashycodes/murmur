//! Tauri entry point (built only with `--features app`).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    // The hidden speaker-label process (D223): ahead of everything the app is.
    if let Some(code) = murmur_windows::speaker_model::run_as_child() {
        std::process::exit(code);
    }
    murmur_windows::app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("murmur-windows is the Windows shell; build it on Windows (see README.md).");
    std::process::exit(1);
}
