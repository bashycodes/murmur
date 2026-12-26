//! "Set up with my organization" (D222): the Murmur server's address and the
//! person's Murmur key, and the app is ready to dictate. Three steps, each its
//! own command (`app/org_page.rs`), so one that fails can be tried again while
//! the ones before it stay done:
//!
//! 1. [`connect`]: check the key, save the server and the AI server it names
//!    (`hello_ok.ai_server`), with the key when that is for both (D237), or
//!    nothing at all when one of them can't be saved (D249); then that AI
//!    server is tested, and a failure is a note.
//! 2. [`apply`]: fetch the organization setup (D214) and make its settings
//!    this person's. Once: later changes on the server reach nobody by
//!    themselves, and [`apply`] runs again only when the person asks.
//! 3. [`install_model`]: the speech model it names, and a Hebrew one of the
//!    same place when Hebrew runs on this PC (D242).
//!
//! What the key is for, when it may be sent and what a failure says is
//! `murmur_remote::org_connect`'s (shared with Android), when a setup applies
//! `murmur_remote::org_setup`'s. The steps reach the app through [`App`], so
//! they run without Tauri in `tests/org_setup.rs`.
//!
//! No consent is given for the person: OpenRouter still asks ([`Applied::ask`]),
//! a download starts only after they saw its size, and a folder is opened only
//! after they saw its name, because opening a network folder sends this PC's
//! sign-in to that computer.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use murmur_core::engines::{Engine, Function};
use murmur_protocol::library::{hebrew_models, LibraryModel};
use murmur_protocol::org_setup::{OrgSetup, SpeechModelSource};
use murmur_remote::library::LibraryClient;
use murmur_remote::org_connect::{self, Connected, MODEL_GONE};
pub use murmur_remote::org_connect::{ConnectForm, Failure, CANCELLED, FOLDER, NO_SETUP};
use murmur_remote::org_setup::{self, OrgState};
use serde::Serialize;

use crate::core_api::CleanupLevel;
use crate::credentials::{self, CredentialStore};
use crate::dev_settings::{BuildCaps, DevForm, DevSettings, ServerSettings};
use crate::functions::{self, Keys};
use crate::model_download::{engine_built, InstalledModel, Progress, State, Stop};
use crate::model_import::{self, FolderPick, SlotView};
use crate::prefs::Prefs;
use crate::server_admin::client_name;
use crate::server_library as library;

/// What the steps need of the running app.
pub trait App {
    fn prefs(&self) -> Prefs;
    /// Save `prefs`, the developer section included, and use them now. When the
    /// file can't be written, [`Self::prefs`] has the new developer section, but
    /// the router still works with the one before.
    fn save(&self, prefs: Prefs) -> Result<(), String>;
    /// The router works with `dev` too, after a [`Self::save`] that failed.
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

/// [`Failure::code`]: the bytes to download (the text), for the person's yes.
pub const SIZE: &str = "size";

/// [`Failure::code`]: connecting failed, and what it had saved by then could not
/// be undone.
pub const HALF_SAVED: &str = "half_saved";

/// The download's id for `Downloads`, whatever model it gets.
pub const JOB_ID: &str = "organization";

/// [`OrgState`]'s file, next to `prefs.json`.
pub fn state_path(appdata: Option<&str>) -> PathBuf {
    Prefs::default_path(appdata).with_file_name("organization.json")
}

/// What the page shows before anything runs.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct View {
    /// The saved server as one address; empty = none.
    pub address: String,
    /// A key for it is saved: none has to be typed.
    pub key_saved: bool,
    /// That server's setup was applied.
    pub applied: bool,
    pub name: String,
}

pub fn view(app: &dyn App) -> View {
    let dev = app.prefs().developer;
    let state = OrgState::load(&state_path(app.appdata().as_deref()));
    View {
        address: org_connect::join_address(&dev.server.host, dev.server.port),
        key_saved: !dev.token().is_empty(),
        applied: crate::server_admin::client(&dev)
            .is_ok_and(|c| !state.applies(&c.server(), false)),
        name: state.name,
    }
}

/// One typed address as the server's settings.
fn server_of(dev: &DevSettings, f: &ConnectForm) -> Result<ServerSettings, String> {
    let (host, port) = org_connect::split_address(&f.address);
    if host.is_empty() {
        return Err("Type your organization's server address.".into());
    }
    let form = DevForm {
        host: host.into(),
        port: port.into(),
        tls_pin_sha256: f.fingerprint.clone(),
        ..DevForm::from_settings(dev, "")
    };
    let checked = form.validate(BuildCaps::current());
    let (new, _) =
        checked.map_err(|e| e.into_iter().next().map_or(String::new(), |e| e.message))?;
    Ok(new.server)
}

/// What step 1 says about the organization's AI server; empty = nothing.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct AiServer {
    /// Which one the Murmur server names.
    pub line: String,
    /// It doesn't work with the key just saved for it.
    pub note: String,
}

/// Step 1: check the key, then save the server and its key; when the key is for
/// the AI server too, also that one with it, where both are kept today (D121).
pub fn connect(app: &dyn App, f: &ConnectForm, now_ms: u64) -> Result<AiServer, Failure> {
    let dev = app.prefs().developer;
    let mut server = server_of(&dev, f)?;
    let mut saved = crate::router_adapter::server_config(&dev, &dev.token())?;
    // Also the pin of a plain address, which has no use for it there.
    saved.tls_pin_sha256 = Some(dev.server.tls_pin_sha256.clone()).filter(|p| !p.is_empty());
    let saved_ai = dev.cloud.custom_cleanup.base_url.clone();
    let to = DevSettings {
        server: server.clone(),
        ..dev
    };
    let mut to = crate::router_adapter::server_config(&to, "")?;
    let ai_key_saved = credentials::key_state(app.creds(), credentials::CUSTOM).set;
    let me = client_name();
    let c = org_connect::connect_form(f, &mut to, &saved, &saved_ai, ai_key_saved, &me)?;
    server.tls_pin_sha256 = to.tls_pin_sha256.unwrap_or_default();

    // Read again: the server took its time, and the page may have saved.
    let before = Before::of(app);
    let mut p = app.prefs();
    p.developer.server = server;
    p.developer.token_dpapi = crate::secrets::protect(&c.token)?;
    let mut said = AiServer {
        line: c.ai_line(),
        note: String::new(),
    };
    save_connected(app, p, &c, now_ms, &before.key_replaced)
        .map_err(|e| before.put_back(app, e))?;
    if let (Some(Ok(url)), Some(key)) = (c.ai_server, c.ai_key) {
        said.note = test_ai(&url, key);
    }
    Ok(said)
}

/// Step 1's saves: `p` with the new Murmur server, and what `c` says about the
/// AI server. `key_replaced`: set once the new AI server key is stored.
fn save_connected(
    app: &dyn App,
    mut p: Prefs,
    c: &Connected,
    now_ms: u64,
    key_replaced: &Cell<bool>,
) -> Result<(), String> {
    let Some(Ok(url)) = &c.ai_server else {
        return app.save(p);
    };
    if let Some(key) = &c.ai_key {
        return crate::openrouter::save_custom_key(
            p.developer.clone(),
            url,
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
        );
    }
    let a = murmur_router::cloud::custom_server_address(url)?;
    // The person's own key for it, if any, stays bound to the host it
    // was typed for: at another one it is asked for, never sent (D121).
    let key_saved = credentials::key_state(app.creds(), credentials::CUSTOM).set;
    let cloud = &mut p.developer.cloud;
    let cc = &mut cloud.custom_cleanup;
    cc.move_to(a);
    if key_saved && !cc.consent_ok() {
        // An older yes to audio alone would take the key along.
        (cc.stt_consent_host, cc.stt_consent_at_ms) = Default::default();
    }
    crate::openrouter::imply_own_server_consent(cloud, now_ms, key_saved);
    app.save(p)
}

/// What step 1 replaces, for when one of its saves fails (D249). No `Debug`: it
/// holds keys.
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
    fn put_back(self, app: &dyn App, e: String) -> Failure {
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
            return e.into();
        }
        let line = format!("{e}. Not everything could be put back. Try again.");
        Failure::new(HALF_SAVED, line)
    }
}

fn prefs_file(app: &dyn App) -> Option<Vec<u8>> {
    std::fs::read(Prefs::default_path(app.appdata().as_deref())).ok()
}

/// The settings page's connection test, on the AI server at `url` with the `key`
/// just saved for it: a line when it fails.
fn test_ai(url: &str, key: String) -> String {
    #[cfg(feature = "cloud")]
    {
        use murmur_cloud::custom::{describe, list_models};
        let key = murmur_router::SecretString::new(key);
        let r = list_models(url, Some(&key), std::time::Duration::from_secs(8));
        let note = r.err().map(|e| org_connect::ai_note(&describe(&e)));
        note.unwrap_or_default()
    }
    #[cfg(not(feature = "cloud"))]
    {
        let _ = (url, key);
        String::new()
    }
}

/// What the person still has to do after step 2.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Applied {
    /// A line each.
    pub notes: Vec<String>,
    /// Functions the setup puts on OpenRouter: each waits for a yes.
    pub ask: Vec<Function>,
    /// Step 3 has something to do.
    pub model: bool,
}

/// Step 2: the organization's settings become this person's. With `again`
/// false a setup that was applied before changes nothing, whatever the server
/// or the person changed since; it only says what is still to do.
pub fn apply(app: &dyn App, again: bool, now_ms: u64) -> Result<Applied, Failure> {
    let path = state_path(app.appdata().as_deref());
    let client = crate::server_admin::client(&app.prefs().developer)?;
    let mut state = OrgState::load(&path);
    let (setup, now) = org_setup::next(&client, &state, again)?;

    let mut p = app.prefs();
    let keys = Keys {
        openrouter: credentials::key_state(app.creds(), credentials::OPENROUTER).set,
        custom: credentials::key_state(app.creds(), credentials::CUSTOM).set,
    };
    let mut done = apply_to(&mut p, BuildCaps::current(), keys, &setup, now_ms);
    if now {
        state.set_applied(&client.server(), &setup);
        app.save(p)?;
        state.save(&path)?;
    }
    done.model = state.model_pending;
    if !done.model {
        done.notes.extend(model_note(app));
    }
    Ok(done)
}

/// What the models on this PC still lack for the settings.
fn model_note(app: &dyn App) -> Option<String> {
    let (p, appdata) = (app.prefs(), app.appdata());
    let appdata = appdata.as_deref();
    let line = p.no_speech_model(appdata);
    let line = line.or_else(|| p.no_hebrew_model(appdata));
    line.or_else(|| p.no_language_id(appdata)).map(Into::into)
}

/// Step 3's end.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Installed {
    /// False: the setup no longer names a model.
    pub model: bool,
    /// What the person still has to do, a line.
    pub note: Option<String>,
}

/// Each entry of `s` in its setting. A missing entry leaves its setting alone.
fn apply_to(p: &mut Prefs, caps: BuildCaps, keys: Keys, s: &OrgSetup, now_ms: u64) -> Applied {
    let mut done = Applied::default();
    // First every function gets a choice, from the settings as they were:
    // once one has, the others would count as off (D178), and the setup may
    // name only one.
    functions::migrate(p, caps, keys.openrouter);
    if let Some(l) = &s.languages {
        p.languages = l.clone();
        p.keyboard_language = false;
    }
    if let Some(l) = s.cleanup_level {
        use murmur_core::config::CleanupLevel as L;
        p.raw_mode = false;
        p.cleanup_level = match l {
            L::None => CleanupLevel::None,
            L::Light => CleanupLevel::Light,
            L::Medium => CleanupLevel::Medium,
            L::High => CleanupLevel::High,
        };
    }
    if let Some(t) = &s.summary_prompt {
        p.summary_prompt = t.clone();
    }
    let ai = &mut p.developer.cloud.custom_cleanup;
    if let Some(m) = &s.ai.chat_model {
        ai.model = m.clone();
    }
    if let Some(m) = &s.ai.speech_model {
        ai.stt_model = m.clone();
    }
    if let Some(ms) = s.ai.timeout_ms {
        ai.timeout_ms = ms;
    }
    if let Some(m) = &s.ai.voice_model {
        if p.read_aloud_server_model != *m {
            // The voice was the old model's.
            p.read_aloud_server_voice.clear();
        }
        p.read_aloud_server_model = m.clone();
    }

    let runs = |f, e| {
        functions::WINDOWS.contains(&f) && (e == Engine::Off || functions::offered(caps, f, e))
    };
    let (mut no_key, mut no_ai) = (Vec::new(), Vec::new());
    for (f, e) in s.engine_changes(&p.developer.functions, runs) {
        match functions::set(p, caps, keys, f, e, "", now_ms) {
            Ok(()) => {}
            Err(_) if e == Engine::OpenRouter && keys.openrouter => done.ask.push(f),
            Err(_) if e == Engine::OpenRouter => no_key.push(f.title()),
            Err(_) => no_ai.push(f.title()),
        }
    }
    if !no_key.is_empty() {
        let what = no_key.join(", ");
        done.notes.push(format!(
            "Add an OpenRouter key in Settings → Engines for: {what}."
        ));
    }
    let ai = &p.developer.cloud.custom_cleanup;
    if !no_ai.is_empty() {
        let what = no_ai.join(", ");
        let why = if ai.base_url.is_empty() {
            "The server names no AI server this PC can use"
        } else {
            "The setup names no AI model"
        };
        done.notes
            .push(format!("{why}. Ask your admin; not set up yet: {what}."));
    }
    let on_ai = |f: &Function| p.developer.functions.get(*f) == Some(Engine::OwnAi);
    if functions::WINDOWS.iter().any(on_ai)
        && !(keys.custom && ai.saved_key_allowed_for(&ai.base_url))
    {
        done.notes
            .push("If your AI server needs a key, add it in Settings → Engines.".into());
    }
    done
}

/// Step 3: get the speech models the setup asks for now, each in use as soon as
/// it is here. Again after a failure goes on where a download stopped; files
/// that are already here are only checked. `folder` and `bytes`: the folder and
/// the download's size the person saw and said yes to.
pub fn install_model(
    app: &dyn App,
    folder: &str,
    bytes: u64,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Progress),
) -> Result<Installed, Failure> {
    let appdata = app.appdata();
    let path = state_path(appdata.as_deref());
    let dev = app.prefs().developer;
    let client = crate::server_admin::client(&dev)?;
    let Some((source, setup)) = org_setup::pending_model(&client, &path)? else {
        return Ok(Installed {
            model: false,
            note: model_note(app),
        });
    };
    let dir = crate::core_adapter::models_dir(appdata.as_deref());
    let stopped = |s: Stop| match s {
        Stop::Cancelled => Failure::new(CANCELLED, "Stopped."),
        Stop::Failed(m) => Failure::new("", format!("The speech model isn't installed: {m}")),
    };
    let use_it = |f: &dyn Fn(&mut Prefs)| {
        let mut p = app.prefs();
        f(&mut p);
        app.save(p)
    };
    match source {
        SpeechModelSource::Folder(f) if f != folder => return Err(Failure::new(FOLDER, f)),
        SpeechModelSource::Folder(f) => {
            let folder = Path::new(&f);
            let pick = pick_all(folder, &dir, cancel)?;
            let done =
                model_import::import_folder(folder, &dir, pick, cancel, emit).map_err(stopped)?;
            // Also when the other one failed.
            use_it(&|p| done.use_models(p, &dir))?;
            if done.view.cancelled {
                return Err(stopped(Stop::Cancelled));
            }
            if let Some(e) = done.errors().into_iter().next() {
                return Err(stopped(Stop::Failed(e)));
            }
        }
        SpeechModelSource::Library(id) => {
            let cfg = crate::router_adapter::server_config(&dev, &dev.token())?;
            let client = LibraryClient::new(cfg.clone(), &client_name())?;
            let all = client.list()?.models;
            let get = from_library(app, &setup, &id, &all, &dir)?;
            let wrong: Vec<_> = get
                .iter()
                .flat_map(|(m, p)| library::wrong(m, p, &all, &dir))
                .collect();
            let left = || -> u64 {
                let each = get
                    .iter()
                    .map(|(m, p)| library::left(m, p, &all, &dir, &wrong));
                each.sum()
            };
            let to_get = left();
            let room = to_get + murmur_core::model_fit::DISK_MARGIN;
            if let Some(free) = app.free_disk(&dir).filter(|f| to_get > 0 && *f < room) {
                let mb = |b: u64| b.div_ceil(1_000_000);
                let line = format!(
                    "Not enough free space: the speech models need {} MB, {} MB are free.",
                    mb(room),
                    free / 1_000_000
                );
                return Err(Failure::new("", line));
            }
            if to_get > bytes {
                return Err(Failure::new(SIZE, to_get.to_string()));
            }
            // One progress over all of them, of what the person said yes to:
            // what is here already isn't in it, what an earlier try got is.
            let mut received = 0;
            let mut emit = |p: Progress| {
                received = received.max(bytes.saturating_sub(left()));
                emit(Progress {
                    received,
                    total: bytes,
                    ..p
                })
            };
            for (m, plan) in &get {
                let progress_id = match plan.catalogue {
                    Some(e) => {
                        let from = library::Origin::Server(cfg.clone());
                        let no_hf = || Err("downloads come from the Murmur server".to_string());
                        library::download_catalogue(
                            e,
                            &dir,
                            &from,
                            &client_name(),
                            &no_hf,
                            cancel,
                            &mut emit,
                        )
                        .map_err(stopped)?;
                        use_it(&|p| e.apply_to(p, &dir))?;
                        e.id.to_string()
                    }
                    None => {
                        let to = library::install_custom(&client, m, plan, &dir, cancel, &mut emit)
                            .map_err(stopped)?;
                        use_it(&|p| library::apply(plan.slot, &to, p))?;
                        library::progress_id(&m.id)
                    }
                };
                // The model lists show it as done now, whatever the next one does.
                // The bytes are `emit`'s.
                emit(Progress {
                    id: progress_id,
                    received: 0,
                    total: 0,
                    state: State::Done,
                    error: None,
                    path: None,
                });
            }
        }
    }
    org_setup::model_installed(&path)?;
    Ok(Installed {
        model: true,
        note: model_note(app),
    })
}

/// What to get from the server's library (`all`): the model `id` the setup names
/// and, when Hebrew runs on this PC, the first of the library's Hebrew models
/// that it can run (D242). A Hebrew model that is here already stays the one.
/// With several languages, also what tells Hebrew from the others.
fn from_library<'a>(
    app: &dyn App,
    setup: &OrgSetup,
    id: &str,
    all: &'a [LibraryModel],
    dir: &Path,
) -> Result<Vec<(&'a LibraryModel, library::Plan)>, Failure> {
    let plan = |m| library::plan(m, &engine_built);
    let Some(named) = all.iter().find(|m| m.id == id) else {
        return Err(Failure::new("", MODEL_GONE));
    };
    let unusable = |e| Failure::new("", format!("Ask your admin for another model: {e}."));
    let mut get = vec![(named, plan(named).map_err(unusable)?)];
    // Hebrew runs where speech to text does: no engine of its own here.
    if !setup.hebrew_on_device(Function::Speech) {
        return Ok(get);
    }
    let (p, appdata) = (app.prefs(), app.appdata());
    let appdata = appdata.as_deref();
    let here = p.hebrew_model_present(appdata);
    if !get[0].1.slot.is_hebrew() {
        let hebrew = hebrew_models(all)
            .into_iter()
            .filter_map(|m| Some((m, plan(m).ok()?)))
            .find(|(m, to)| {
                !here || library::in_use(to.slot, &library::target(m, to, dir), &p, appdata)
            });
        get.extend(hebrew);
    }
    let several = setup.languages.iter().flatten().count() > 1;
    let hebrew = here || get.iter().any(|(_, p)| p.slot.is_hebrew());
    if several && hebrew && !p.lid_model_present(appdata) {
        // A catalogue model brings it along.
        if !get.iter().any(|(m, p)| library::brings_extras(m, p, all)) {
            let mut plans = all.iter().filter_map(|m| Some((m, plan(m).ok()?)));
            get.extend(plans.find(|(_, p)| p.slot == library::Slot::Lid));
        }
    }
    Ok(get)
}

/// Every model setup can use in `folder`, or why it can't be used.
fn pick_all(folder: &Path, dir: &Path, cancel: &AtomicBool) -> Result<FolderPick, Failure> {
    let stop = || cancel.load(Ordering::SeqCst);
    let scan = model_import::scan_folder(folder, dir, &mut |_| {}, &stop).map_err(|_| {
        if stop() {
            return Failure::new(CANCELLED, "Stopped.");
        }
        let shut = "Can't open this folder. Check your connection, or ask your admin.";
        Failure::new("", shut)
    })?;
    let mut pick = FolderPick::default();
    for (k, row) in scan.rows.iter() {
        match row {
            SlotView::Found { .. } => *pick.get_mut(k) = true,
            SlotView::Problem { title, message } => {
                let bad = format!("Ask your admin to check {title}: {message}");
                return Err(Failure::new("", bad));
            }
            SlotView::Missing => {}
        }
    }
    if pick.english || pick.hebrew {
        Ok(pick)
    } else {
        let none = "There is no speech model in this folder. Ask your admin.";
        Err(Failure::new("", none))
    }
}
