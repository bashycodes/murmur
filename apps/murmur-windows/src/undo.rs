//! Several saves that belong together, or none of them (D249): the settings
//! file and the AI server key's place in Credential Manager can't be written in
//! one go, so what was there comes back when one of them fails.

use std::cell::Cell;
use std::path::Path;

use crate::credentials::{self, CredentialStore};
use crate::dev_settings::DevSettings;
use crate::prefs::Prefs;

/// The running app, for what saves more than one thing.
pub trait App {
    fn prefs(&self) -> Prefs;
    /// Save `prefs`, the developer section included (Settings › Engines saves
    /// only that one), and use them now. When the file can't be written, either [`Self::prefs`] or the router may have the
    /// new developer section already.
    fn save(&self, prefs: Prefs) -> Result<(), String>;
    /// After a [`Self::save`] that failed: [`Self::prefs`] and the router both
    /// have the developer section `dev`.
    fn use_unsaved(&self, dev: &DevSettings);
    fn creds(&self) -> &dyn CredentialStore;
    /// The saved keys changed: use them now.
    fn keys_changed(&self);
    fn appdata(&self) -> Option<String>;
    /// Free bytes on the drive of `dir`; `None` = not known.
    fn free_disk(&self, dir: &Path) -> Option<u64> {
        crate::machine_fit::free_disk(dir)
    }
}

/// A save that failed.
#[derive(Debug)]
pub struct NotSaved {
    /// Why, for the person.
    pub line: String,
    /// What was saved by then could not all be undone; `line` says so.
    pub half: bool,
}

/// `save`, or everything as it was. `save` sets its flag once a new AI server
/// key is stored.
pub fn or_undo(
    app: &dyn App,
    save: impl FnOnce(&Cell<bool>) -> Result<(), String>,
) -> Result<(), NotSaved> {
    let before = Before::of(app);
    save(&before.key_replaced).map_err(|e| before.put_back(app, e))
}

/// Settings › Engines and setup: the `key` typed for the AI server at
/// `base_url`, and that address.
pub fn save_ai_key(app: &dyn App, base_url: &str, key: &str, now_ms: u64) -> Result<(), NotSaved> {
    or_undo(app, |key_replaced| {
        store_ai_key(app, &app.prefs(), base_url, key, now_ms, key_replaced)
    })
}

/// [`save_ai_key`] in the settings `p`, for [`or_undo`].
pub fn store_ai_key(
    app: &dyn App,
    p: &Prefs,
    base_url: &str,
    key: &str,
    now_ms: u64,
    key_replaced: &Cell<bool>,
) -> Result<(), String> {
    crate::openrouter::save_custom_key(
        p.developer.clone(),
        base_url,
        now_ms,
        |developer| {
            app.save(Prefs {
                developer,
                ..p.clone()
            })
        },
        |at| {
            credentials::store_custom_key(app.creds(), key, at)?;
            key_replaced.set(true);
            app.keys_changed();
            Ok(())
        },
    )
}

/// What was saved before, for when one of several saves fails (D249). No
/// `Debug`: it holds keys.
struct Before {
    developer: DevSettings,
    /// The AI server key as it is stored; an error = it can't be read.
    ai_key: Result<Option<String>, String>,
    prefs_file: Option<Vec<u8>>,
    /// The new AI server key is stored in place of `ai_key`.
    key_replaced: Cell<bool>,
}

impl Before {
    fn of(app: &dyn App) -> Self {
        Self {
            developer: app.prefs().developer,
            ai_key: app.creds().get(credentials::CUSTOM),
            prefs_file: prefs_file(app),
            key_replaced: Cell::new(false),
        }
    }

    /// Everything as it was, after the save that failed with `e`.
    fn put_back(self, app: &dyn App, e: String) -> NotSaved {
        // The settings first: the old key may have no address of its own, and
        // these allow it at the new one. The new key has one (D228).
        let old = Prefs {
            developer: self.developer.clone(),
            ..app.prefs()
        };
        let settings = app.save(old).is_ok() || {
            app.use_unsaved(&self.developer);
            // On a full disk the old file may never have been replaced.
            prefs_file(app) == self.prefs_file
        };
        let key = !self.key_replaced.get() || {
            let done = match self.ai_key {
                Ok(Some(key)) => app.creds().set(credentials::CUSTOM, &key),
                Ok(None) => app.creds().delete(credentials::CUSTOM),
                Err(e) => Err(e),
            };
            app.keys_changed();
            done.is_ok()
        };
        if settings && key {
            return NotSaved {
                line: e,
                half: false,
            };
        }
        NotSaved {
            line: format!("{e}. Not everything could be put back. Try again."),
            half: true,
        }
    }
}

fn prefs_file(app: &dyn App) -> Option<Vec<u8>> {
    std::fs::read(Prefs::default_path(app.appdata().as_deref())).ok()
}
