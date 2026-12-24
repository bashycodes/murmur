//! "Set up with my organization" (D222): the Murmur server's address and one
//! key, and the app is ready to dictate. Three steps, each its own command
//! (`app/org_page.rs`), so one that fails can be tried again while the ones
//! before it stay done:
//!
//! 1. [`connect`]: sign in, save the server, and with an AI key the AI server
//!    too, whose address the Murmur server names (`hello_ok.ai_server`).
//! 2. [`apply`]: fetch the organization setup (D214) and make its settings
//!    this person's. Once: later changes on the server reach nobody by
//!    themselves, and [`apply`] runs again only when the person asks.
//! 3. [`install_model`]: the speech model it names.
//!
//! Which key it is, when it may be sent and what a failure says is
//! `murmur_remote::org_connect`'s (shared with Android), when a setup applies
//! `murmur_remote::org_setup`'s. The steps reach the app through [`App`], so
//! they run without Tauri in `tests/org_setup.rs`.
//!
//! No consent is given for the person: OpenRouter still asks ([`Applied::ask`]),
//! and a folder is opened only after they saw its name, because opening a
//! network folder sends this PC's sign-in to that computer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use murmur_core::engines::{Engine, Function};
use murmur_protocol::org_setup::{OrgSetup, SpeechModelSource};
use murmur_protocol::sign_in::SignIn;
use murmur_remote::library::LibraryClient;
use murmur_remote::org_connect::{self, MODEL_GONE};
pub use murmur_remote::org_connect::{Failure, CANCELLED, FOLDER, NO_SETUP};
use murmur_remote::org_setup::{self, OrgState};
use serde::{Deserialize, Serialize};

use crate::core_api::CleanupLevel;
use crate::credentials::{self, CredentialStore};
use crate::dev_settings::{BuildCaps, DevForm, DevSettings, ServerSettings};
use crate::functions::{self, Keys};
use crate::model_download::{engine_built, Progress, Stop};
use crate::model_import::{self, FolderPick, SlotView};
use crate::prefs::{AsrEngineChoice, Prefs};
use crate::server_admin::client_name;
use crate::server_library as library;

/// What the steps need of the running app.
pub trait App {
    fn prefs(&self) -> Prefs;
    /// Save `prefs`, the developer section included, and use them now.
    fn save(&self, prefs: Prefs) -> Result<(), String>;
    fn creds(&self) -> &dyn CredentialStore;
    /// The saved keys changed: use them now.
    fn keys_changed(&self);
    fn appdata(&self) -> Option<String>;
}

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

/// [`connect`]'s input. No `Debug`: it holds the key.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct ConnectForm {
    /// `https://murmur.example.com`, with `:port` when it isn't the default.
    pub address: String,
    /// An AI key or a Murmur key; empty = the saved one, on the same server.
    pub key: String,
    /// The certificate's SHA-256, asked for only when it isn't trusted.
    pub fingerprint: String,
    /// The public address the person said yes to without encryption; for any
    /// other `address` it is no yes.
    pub plain_ok: String,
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
    let mut server = new.server;
    if server.tls_pin_sha256.is_empty() && same_server(&server, &dev.server) {
        server.tls_pin_sha256 = dev.server.tls_pin_sha256.clone();
    }
    Ok(server)
}

/// Is `to` the saved server, so that its saved key may go there? Also when
/// only `https://` was added, but not when it was taken away.
fn same_server(to: &ServerSettings, saved: &ServerSettings) -> bool {
    to.bare_host().eq_ignore_ascii_case(saved.bare_host())
        && to.port == saved.port
        && (to.tls() || !saved.tls())
}

/// This device's id for the server: made once and saved before it is first
/// sent, so every later sign-in, also after one that failed, is the same
/// device to the server (D220).
fn device_id(path: &Path) -> Result<String, String> {
    let mut state = OrgState::load(path);
    if state.device_id.is_empty() {
        let mut b = [0u8; 16];
        getrandom::getrandom(&mut b).map_err(|e| format!("No randomness: {e}"))?;
        state.device_id = b.iter().map(|b| format!("{b:02x}")).collect();
        save_state(&state, path)?;
    }
    Ok(state.device_id)
}

fn save_state(state: &OrgState, path: &Path) -> Result<(), String> {
    let saved = state.save(path);
    saved.map_err(|e| format!("Murmur can't save its settings: {e}"))
}

/// Step 1: sign in, then save the server and its key; with an AI key also the
/// AI server and that key, where both are kept today (D121). Answers a line
/// about the organization's AI server; empty = the server names none.
pub fn connect(app: &dyn App, f: &ConnectForm, now_ms: u64) -> Result<String, Failure> {
    let dev = app.prefs().developer;
    let server = server_of(&dev, f)?;
    let saved = if same_server(&server, &dev.server) {
        dev.token()
    } else {
        String::new()
    };
    let key = f.key.trim();
    if key.is_empty() && saved.is_empty() {
        return Err(Failure::new("", "Type your key."));
    }
    let typed = match key {
        "" => None,
        key => Some(SignIn {
            ai_key: key.into(),
            device_id: device_id(&state_path(app.appdata().as_deref()))?,
            device_name: std::env::var("COMPUTERNAME").unwrap_or_default(),
        }),
    };
    let to = DevSettings {
        server: server.clone(),
        ..dev
    };
    let mut cfg = crate::router_adapter::server_config(&to, "")?;
    cfg.token = saved;
    let plain_ok = !f.plain_ok.is_empty() && f.plain_ok == f.address;
    let c = org_connect::connect(&cfg, &client_name(), typed.as_ref(), plain_ok)?;

    // Read again: the server took its time, and the page may have saved.
    let mut p = app.prefs();
    p.developer.server = server;
    p.developer.token_dpapi = crate::secrets::protect(&c.token)?;
    let said = match c.ai_server {
        None => String::new(),
        Some(Err(why)) => why.into(),
        Some(Ok(url)) => {
            let a = murmur_router::cloud::custom_server_address(&url)?;
            let plain = if a.url.starts_with("https:") {
                ""
            } else {
                ", unencrypted"
            };
            let said = format!("AI server: {}{plain}", a.host);
            if c.ai_key {
                // Saved twice, so that no key is ever allowed at an address
                // it isn't for, and one save that fails or a crash loses
                // none: first the address with no key allowed there, then the
                // key in place of the old one, then the yes for both.
                let cc = &mut p.developer.cloud.custom_cleanup;
                cc.base_url = a.url;
                (cc.consent_host, cc.consent_at_ms) = Default::default();
                (cc.stt_consent_host, cc.stt_consent_at_ms) = Default::default();
                app.save(p)?;
                credentials::store_custom_key(app.creds(), key)?;
                app.keys_changed();
                p = app.prefs();
                crate::openrouter::bind_custom_key(&mut p.developer, &url, now_ms)?;
            } else {
                // The person's AI key, if any, stays bound to the host it was
                // typed for: at another one it is asked for, never sent (D121).
                let key_saved = credentials::key_state(app.creds(), credentials::CUSTOM).set;
                let cloud = &mut p.developer.cloud;
                let cc = &mut cloud.custom_cleanup;
                cc.move_to(a);
                if key_saved && !cc.consent_ok() {
                    // An older yes to audio alone would take the key along.
                    (cc.stt_consent_host, cc.stt_consent_at_ms) = Default::default();
                }
                crate::openrouter::imply_own_server_consent(cloud, now_ms, key_saved);
            }
            said
        }
    };
    app.save(p)?;
    Ok(said)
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
    let now = state.applies(&client.server(), again);
    let setup = match org_setup::fetch(&client) {
        // Applied, and gone from the server since.
        Err(e) if !now && e.code == NO_SETUP => OrgSetup::default(),
        r => r?,
    };

    let mut p = app.prefs();
    let keys = Keys {
        openrouter: credentials::key_state(app.creds(), credentials::OPENROUTER).set,
        custom: credentials::key_state(app.creds(), credentials::CUSTOM).set,
    };
    let mut done = apply_to(&mut p, BuildCaps::current(), keys, &setup, now_ms);
    if now {
        state.set_applied(&client.server(), &setup);
        app.save(p)?;
        save_state(&state, &path)?;
    }
    done.model = state.model_pending;
    if !done.model {
        done.notes.extend(no_model(app));
    }
    Ok(done)
}

/// The line for speech to text on this PC without its model.
fn no_model(app: &dyn App) -> Option<String> {
    let (p, appdata) = (app.prefs(), app.appdata());
    let model = match p.asr_engine {
        AsrEngineChoice::Whisper => p.resolved_model_path(appdata.as_deref()),
        AsrEngineChoice::Parakeet => p.resolved_parakeet_dir(appdata.as_deref()),
    };
    let on_pc = p.developer.functions.get(Function::Speech) == Some(Engine::Device);
    (on_pc && !model.exists())
        .then(|| "No speech model yet. Add one in Settings → Speech to text.".into())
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

/// Step 3: get the speech model the setup names now. Again after a failure
/// goes on where a download stopped; files that are already here are only
/// checked. `folder`: the one the person saw and said yes to. Answers what is
/// still to do, when the setup no longer names a model.
pub fn install_model(
    app: &dyn App,
    folder: &str,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Progress),
) -> Result<Option<String>, Failure> {
    let appdata = app.appdata();
    let path = state_path(appdata.as_deref());
    let mut state = OrgState::load(&path);
    if !state.model_pending {
        return Ok(None);
    }
    let dev = app.prefs().developer;
    let source = org_setup::fetch(&crate::server_admin::client(&dev)?)?.speech_model_source;
    let dir = crate::core_adapter::models_dir(appdata.as_deref());
    let stopped = |s: Stop| match s {
        Stop::Cancelled => Failure::new(CANCELLED, "Stopped."),
        Stop::Failed(m) => Failure::new("", format!("The speech model isn't installed: {m}")),
    };
    type Use = Box<dyn FnOnce(&mut Prefs)>;
    let use_it: Use = match source {
        None => {
            state.model_pending = false;
            save_state(&state, &path)?;
            return Ok(no_model(app));
        }
        Some(SpeechModelSource::Folder(f)) if f != folder => return Err(Failure::new(FOLDER, f)),
        Some(SpeechModelSource::Folder(f)) => {
            let folder = Path::new(&f);
            let pick = pick_all(folder, &dir, cancel)?;
            let done =
                model_import::import_folder(folder, &dir, pick, cancel, emit).map_err(stopped)?;
            if done.view.cancelled {
                return Err(stopped(Stop::Cancelled));
            }
            if let Some(e) = done.errors().into_iter().next() {
                return Err(stopped(Stop::Failed(e)));
            }
            Box::new(move |p| done.use_models(p, &dir))
        }
        Some(SpeechModelSource::Library(id)) => {
            let cfg = crate::router_adapter::server_config(&dev, &dev.token())?;
            let client = LibraryClient::new(cfg.clone(), &client_name())?;
            let models = client.list()?.models;
            let Some(m) = models.iter().find(|m| m.id == id) else {
                return Err(Failure::new("", MODEL_GONE));
            };
            let unusable = |e| Failure::new("", format!("Ask your admin for another model: {e}."));
            let plan = library::plan(m, &engine_built).map_err(unusable)?;
            match plan.catalogue {
                Some(e) => {
                    let from = library::Origin::Server(cfg);
                    let no_hf = || Err("downloads come from the Murmur server".to_string());
                    library::download_catalogue(
                        e,
                        &dir,
                        &from,
                        &client_name(),
                        &no_hf,
                        cancel,
                        emit,
                    )
                    .map_err(stopped)?;
                    Box::new(move |p| e.apply_to(p, &dir))
                }
                None => {
                    let to = library::install_custom(&client, m, &plan, &dir, cancel, emit)
                        .map_err(stopped)?;
                    Box::new(move |p| library::apply(plan.slot, &to, p))
                }
            }
        }
    };
    let mut p = app.prefs();
    use_it(&mut p);
    app.save(p)?;
    state.model_pending = false;
    save_state(&state, &path)?;
    Ok(None)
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
