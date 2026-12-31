//! What a caught panic on the worker thread may say: where it was, never
//! its message, which can quote the dictation (`str` slicing prints the
//! whole string).

use std::cell::Cell;
use std::io::Write;
use std::sync::Once;

/// The worker thread's name, by which the panic hook knows it.
pub(super) const WORKER_THREAD: &str = "murmur-core-worker";

thread_local! {
    /// `file:line:column` of this worker's last panic.
    static PLACE: Cell<Option<String>> = const { Cell::new(None) };
}

/// On worker threads, log the place of a panic instead of its message.
/// Other threads keep the hook that was there.
pub(super) fn install_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().name() != Some(WORKER_THREAD) {
                return before(info);
            }
            let place = info.location().map(ToString::to_string);
            // Not `eprintln!`: it panics when stderr is closed.
            let _ = writeln!(
                std::io::stderr(),
                "ERROR murmur-core: a dictation panicked at {} (message left out: it can quote the dictation)",
                place.as_deref().unwrap_or("an unknown place")
            );
            PLACE.set(place);
        }));
    });
}

/// `CommitResult.error` for the panic this thread just caught.
pub(super) fn error_text() -> String {
    let place = PLACE.take();
    format!(
        "dictation failed: internal error at {}",
        place.as_deref().unwrap_or("an unknown place")
    )
}
