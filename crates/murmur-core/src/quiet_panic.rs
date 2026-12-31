//! Panics in code that holds dictated text. What is logged and returned is
//! where the panic was, never its message, which can quote the dictation
//! (`str` slicing prints the whole string).

use std::cell::Cell;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard, Once};

/// How `CommitResult.error` starts after a panic; the place follows. For the
/// debug log: a shell shows its own sentence instead.
pub const INTERNAL_ERROR: &str = "dictation failed: internal error";

thread_local! {
    /// This thread is inside [`quietly`].
    static QUIET: Cell<bool> = const { Cell::new(false) };
    /// `file:line:column` of this thread's last panic in there.
    static PLACE: Cell<Option<String>> = const { Cell::new(None) };
}

/// Run `f`; a panic in it becomes an error that names the place. The caller
/// answers for what `f` was changing. Threads `f` starts are not covered.
pub(crate) fn quietly<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    install_hook();
    let outer = QUIET.replace(true);
    let r = catch_unwind(AssertUnwindSafe(f));
    QUIET.set(outer);
    r.map_err(|_| {
        let place = PLACE.take();
        let place = place.as_deref().unwrap_or("an unknown place");
        format!("{INTERNAL_ERROR} at {place}")
    })
}

/// Log the place of a panic inside [`quietly`] instead of its message. All
/// other panics keep the hook that was there.
fn install_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !QUIET.get() {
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

/// Lock `m`, also after a panic while it was held: for state that the next
/// use sets anew, where a poisoned lock would fail every later dictation.
pub(crate) fn relock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_held_during_a_panic_can_be_taken_again() {
        let m = Mutex::new(1);
        let r = quietly(|| {
            let mut v = m.lock().unwrap();
            *v = 2;
            panic!("while holding the lock");
        });
        assert!(r.is_err() && m.is_poisoned());
        assert_eq!(*relock(&m), 2);
    }
}
