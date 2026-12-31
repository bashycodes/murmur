//! Several saves that belong together, or none of them (D249): the settings
//! file and the AI server key's place in Credential Manager can't be written in
//! one go, so what was there comes back when one of them fails.

use std::cell::Cell;
use std::path::Path;
use std::sync::Mutex;

use crate::credentials::{self, CredentialStore};
use crate::dev_settings::{DevSettings, ServerSnapshot};
use crate::openrouter::CustomCleanupForm;
use crate::prefs::Prefs;
use murmur_router::CustomCleanupConfig;

/// An edit of the settings in use as it is saved, so it undoes no other save.
pub type Edit<'a> = &'a mut dyn FnMut(&mut Prefs);

/// The running app, for what saves more than one thing.
pub trait App {
    fn prefs(&self) -> Prefs;
    /// Save the settings with `edit`, the developer section included, and use
    /// them now. When the file can't be written, the router may have the new
    /// developer section already.
    fn save(&self, edit: Edit<'_>) -> Result<(), String>;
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
/// key is stored or the old one is removed.
pub fn or_undo(
    app: &dyn App,
    save: impl FnOnce(&Cell<bool>) -> Result<(), String>,
) -> Result<(), NotSaved> {
    let before = Before::of(app);
    save(&before.key_replaced).map_err(|e| before.put_back(app, e))
}

/// Settings › Engines: the `key` typed for the AI server at
/// `base_url`, and that address.
pub fn save_ai_key(app: &dyn App, base_url: &str, key: &str, now_ms: u64) -> Result<(), NotSaved> {
    or_undo(app, |key_replaced| {
        let dev = app.prefs().developer;
        store_ai_key(app, dev, base_url, key, now_ms, key_replaced)
    })
}

/// The AI server's fields, and the `key` typed with them (setup). They go into
/// the same saves as the key: a later one that failed could leave an old key
/// that has no address of its own with a yes for the new server.
pub fn save_ai_server(
    app: &dyn App,
    form: &CustomCleanupForm,
    key: Option<&str>,
    now_ms: u64,
) -> Result<(), NotSaved> {
    // Outside the undo: a form that is refused writes nothing.
    let dev = with_ai_server(app, form, key.is_some(), now_ms)
        .map_err(|line| NotSaved { line, half: false })?;
    or_undo(app, |key_replaced| match key {
        Some(key) => store_ai_key(app, dev, &form.base_url, key, now_ms, key_replaced),
        None => app.save(&mut |p| p.developer = dev.clone()),
    })
}

/// The developer section in use with the AI server's fields from `form`.
fn with_ai_server(
    app: &dyn App,
    form: &CustomCleanupForm,
    key_typed: bool,
    now_ms: u64,
) -> Result<DevSettings, String> {
    let mut dev = app.prefs().developer;
    let mut form = form.clone();
    if key_typed {
        // Refuses an empty address, which the form alone may have.
        crate::openrouter::bind_custom_key(&mut dev, &form.base_url, now_ms)?;
    } else {
        let cc = &dev.cloud.custom_cleanup;
        form.key_withheld = credentials::saved_custom_key_withheld(app.creds(), cc, &form.base_url);
    }
    crate::openrouter::apply_custom_cleanup(&mut dev, &form, now_ms)?;
    Ok(dev)
}

/// The saved AI server key is removed.
pub fn clear_ai_key(app: &dyn App, now_ms: u64) -> Result<(), NotSaved> {
    or_undo(app, |key_replaced| {
        crate::openrouter::clear_custom_key(
            app.prefs().developer,
            now_ms,
            |dev| app.save(&mut |p| p.developer = dev.clone()),
            || {
                app.creds().delete(credentials::CUSTOM)?;
                key_replaced.set(true);
                app.keys_changed();
                Ok(())
            },
        )
    })
}

/// Setup re-run (D95, D253): both servers as saved when setup opened, only
/// while it is open.
#[derive(Default)]
pub struct SetupServers(Mutex<Option<(ServerSnapshot, AiServerSnapshot)>>);

impl SetupServers {
    /// An error = nothing is remembered, an earlier run's servers neither.
    pub fn remember(&self, app: &dyn App) -> Result<(), String> {
        let mut kept = self.0.lock().unwrap();
        *kept = None;
        let ai = AiServerSnapshot::of(app)?;
        *kept = Some((ServerSnapshot::of(&app.prefs().developer), ai));
        Ok(())
    }

    /// Setup closed: the keys leave the memory.
    pub fn forget(&self) {
        *self.0.lock().unwrap() = None;
    }

    pub fn get(&self) -> Result<(ServerSnapshot, AiServerSnapshot), String> {
        let kept = self.0.lock().unwrap().clone();
        kept.ok_or("Your old servers are no longer remembered.".into())
    }
}

/// Setup re-run (D253): the AI server when setup opened, for "Keep my old
/// setup": its address, models, consents and key. No `Debug`: it holds a key.
#[derive(Clone)]
pub struct AiServerSnapshot {
    custom: CustomCleanupConfig,
    /// As it is stored.
    key: Option<String>,
}

impl AiServerSnapshot {
    /// An error = the key can't be read, so it couldn't be put back.
    pub fn of(app: &dyn App) -> Result<Self, String> {
        Ok(Self {
            custom: app.prefs().developer.cloud.custom_cleanup,
            key: app.creds().get(credentials::CUSTOM)?,
        })
    }

    /// All of it again, or none. The settings first: the run's key was saved
    /// with its address and goes to no other, but the old one may have none and
    /// goes where the settings allow (D228).
    pub fn restore(&self, app: &dyn App) -> Result<(), NotSaved> {
        let stored = app
            .creds()
            .get(credentials::CUSTOM)
            .map_err(|line| NotSaved { line, half: false })?;
        or_undo(app, |key_replaced| {
            app.save(&mut |p| p.developer.cloud.custom_cleanup = self.custom.clone())?;
            if stored == self.key {
                return Ok(());
            }
            match &self.key {
                Some(raw) => app.creds().set(credentials::CUSTOM, raw)?,
                None => app.creds().delete(credentials::CUSTOM)?,
            }
            key_replaced.set(true);
            app.keys_changed();
            Ok(())
        })
    }
}

/// [`save_ai_key`] in the developer section `dev`, for [`or_undo`].
pub fn store_ai_key(
    app: &dyn App,
    dev: DevSettings,
    base_url: &str,
    key: &str,
    now_ms: u64,
    key_replaced: &Cell<bool>,
) -> Result<(), String> {
    crate::openrouter::save_custom_key(
        dev,
        base_url,
        now_ms,
        |dev| app.save(&mut |p| p.developer = dev.clone()),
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
    /// `ai_key` is no longer stored: a new one is in its place, or none.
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
        let old = app.save(&mut |p| p.developer = self.developer.clone());
        let settings = old.is_ok() || {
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
