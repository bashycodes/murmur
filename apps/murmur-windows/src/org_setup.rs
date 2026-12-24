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
//! Which key it is and when it may be sent is `murmur_remote::org_connect`'s
//! (shared with Android), what is remembered `murmur_remote::org_setup`'s.
//! The steps reach the app through [`App`], so they run without Tauri in
//! `tests/org_setup.rs`.
//!
//! No consent is given for the person: OpenRouter still asks ([`Applied::ask`]),
//! and a folder is opened only after they saw its name, because opening a
//! network folder sends this PC's sign-in to that computer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use murmur_core::engines::{Engine, Function};
use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::org_setup::{OrgSetup, SpeechModelSource};
use murmur_protocol::sign_in::SignIn;
use murmur_remote::library::{ErrorKind, LibraryClient, LibraryError};
use murmur_remote::org_connect::{self, line};
use murmur_remote::org_setup::OrgState;
use serde::{Deserialize, Serialize};

use crate::core_api::CleanupLevel;
use crate::credentials::{self, CredentialStore};
use crate::dev_settings::{BuildCaps, DevForm, DevSettings, ServerSettings, DEFAULT_PORT};
use crate::functions::{self, Keys};
use crate::model_download::{engine_built, Progress, Stop};
use crate::model_import::{self, FolderPick, SlotView};
use crate::prefs::{AsrEngineChoice, Prefs};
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

/// Why a step stopped: one line for the person, and for the page a code
/// (`murmur_protocol::admin::code`, `org_connect::PLAINTEXT` or one below).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub code: String,
    pub text: String,
}

/// The server has no organization setup.
pub const NO_SETUP: &str = "no_setup";
/// Show the folder in `text`; open it only after a yes.
pub const FOLDER: &str = "folder";
/// The download's id for `Downloads`, whatever model it gets.
pub const JOB_ID: &str = "organization";
/// The person stopped the download.
pub const CANCELLED: &str = "cancelled";

impl Failure {
    fn new(code: &str, text: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            text: text.into(),
        }
    }
}

impl From<AdminError> for Failure {
    fn from(e: AdminError) -> Self {
        Self::new(&e.code, line(&e))
    }
}

/// This PC's own errors (a full disk, a refused setting).
impl From<String> for Failure {
    fn from(e: String) -> Self {
        Self::new("", e)
    }
}

fn lib_err(e: LibraryError) -> Failure {
    let code = match e.kind {
        ErrorKind::Network => code::CONNECT_FAILED,
        ErrorKind::Auth => code::UNAUTHORIZED,
        ErrorKind::Throttled => code::THROTTLED,
        _ => {
            return Failure::new(
                "",
                format!("The speech model isn't available: {}", e.message),
            )
        }
    };
    let e = AdminError {
        retry_after_s: e.retry_after_s,
        ..AdminError::new(code, "")
    };
    e.into()
}

fn client_name() -> String {
    format!("murmur-windows {}", murmur_build_info::FULL)
}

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
    let host = dev.server.host.clone();
    let port = dev.server.port;
    View {
        address: match port {
            DEFAULT_PORT => host.clone(),
            // An IPv6 address needs brackets before a port.
            _ if host.matches(':').count() > 1 && !host.contains("://") => {
                format!("[{host}]:{port}")
            }
            _ if host.is_empty() => host.clone(),
            _ => format!("{host}:{port}"),
        },
        key_saved: !dev.token().is_empty(),
        applied: !host.is_empty() && state.applied == server_id(&dev),
        name: state.name,
    }
}

/// `host:port` of the saved server, as [`OrgState::applied`] has it.
fn server_id(dev: &DevSettings) -> String {
    crate::server_admin::client(dev)
        .map(|c| c.server())
        .unwrap_or_default()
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
    /// The person said yes to a public address without encryption.
    pub plain_ok: bool,
}

/// One typed address as the server's settings.
fn server_of(dev: &DevSettings, f: &ConnectForm) -> Result<ServerSettings, String> {
    let typed = f.address.trim().trim_end_matches('/');
    if typed.is_empty() {
        return Err("Type your organization's server address.".into());
    }
    // `host:port`, but not the end of a bare IPv6 address or `https:`.
    let (host, port) = match typed.rsplit_once(':') {
        Some((h, p))
            if !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit())
                && (h.ends_with(']') || !h.split("://").last().unwrap_or(h).contains(':')) =>
        {
            (h, p.parse().unwrap_or(0))
        }
        _ => (typed, DEFAULT_PORT.into()),
    };
    let form = DevForm {
        host: host.into(),
        port,
        tls_pin_sha256: f.fingerprint.clone(),
        ..DevForm::from_settings(dev, "")
    };
    let checked = form.validate(BuildCaps::current());
    let (new, _) =
        checked.map_err(|e| e.into_iter().next().map_or(String::new(), |e| e.message))?;
    let mut server = new.server;
    let old = &dev.server;
    if server.tls_pin_sha256.is_empty() && (&server.host, server.port) == (&old.host, old.port) {
        server.tls_pin_sha256 = old.tls_pin_sha256.clone();
    }
    Ok(server)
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
/// AI server and that key, where both are kept today (D121).
pub fn connect(app: &dyn App, f: &ConnectForm, now_ms: u64) -> Result<(), Failure> {
    let dev = app.prefs().developer;
    let server = server_of(&dev, f)?;
    let same = (&server.host, server.port) == (&dev.server.host, dev.server.port);
    let saved = if same { dev.token() } else { String::new() };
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
    let c = org_connect::connect(&cfg, &client_name(), typed.as_ref(), f.plain_ok)?;

    // Read again: the server took its time, and the page may have saved.
    let mut p = app.prefs();
    p.developer.server = server;
    p.developer.token_dpapi = crate::secrets::protect(&c.token)?;
    let key_saved = credentials::key_state(app.creds(), credentials::CUSTOM).set;
    match &c.ai_server {
        Some(url) if c.ai_key => {
            crate::openrouter::bind_custom_key(&mut p.developer, url, now_ms)?;
            // Gone before its new address is used: it may be another server's.
            app.creds().delete(credentials::CUSTOM)?;
            app.keys_changed();
        }
        // The person's AI key, if any, stays bound to the host it was typed
        // for: at another one it is asked for, never sent (D121).
        Some(url) => {
            let a = murmur_router::cloud::custom_server_address(url)?;
            let cloud = &mut p.developer.cloud;
            cloud.custom_cleanup.base_url = a.url;
            crate::openrouter::imply_own_server_consent(cloud, now_ms, key_saved);
        }
        None => {}
    }
    app.save(p)?;
    if c.ai_key && c.ai_server.is_some() {
        credentials::store_custom_key(app.creds(), key)?;
        app.keys_changed();
    }
    Ok(())
}

/// What step 2 did.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Applied {
    /// The organization's name; empty = it has none.
    pub name: String,
    /// What the person still has to do, a line each.
    pub notes: Vec<String>,
    /// Functions the setup puts on OpenRouter: each waits for a yes.
    pub ask: Vec<Function>,
    /// Step 3 has something to do.
    pub model: bool,
}

/// Step 2: the organization's settings become this person's. With `again`
/// false a setup that was applied before is left alone, whatever the server
/// or the person changed since.
pub fn apply(app: &dyn App, again: bool, now_ms: u64) -> Result<Applied, Failure> {
    let path = state_path(app.appdata().as_deref());
    let client = crate::server_admin::client(&app.prefs().developer)?;
    let mut state = OrgState::load(&path);
    if state.applied == client.server() && !again {
        return Ok(Applied {
            name: state.name,
            model: state.speech_model.is_some(),
            ..Applied::default()
        });
    }
    let doc = client.org_setup(None).map_err(|e| match e.code.as_str() {
        // No file, no keys, or a server from before D214.
        code::NOT_FOUND | code::AUTH_OFF | code::UNSUPPORTED => {
            Failure::new(NO_SETUP, line(&AdminError::new(code::NOT_FOUND, "")))
        }
        _ => e.into(),
    })?;
    let doc = doc.map(|(doc, _)| doc).unwrap_or_default();
    let (setup, _) = OrgSetup::read(&doc);

    let mut p = app.prefs();
    let keys = Keys {
        openrouter: credentials::key_state(app.creds(), credentials::OPENROUTER).set,
        custom: credentials::key_state(app.creds(), credentials::CUSTOM).set,
    };
    let mut done = apply_to(&mut p, BuildCaps::current(), keys, &setup, now_ms);
    state.set_applied(&client.server(), &setup);
    done.model = state.speech_model.is_some();
    let appdata = app.appdata();
    let model = match p.asr_engine {
        AsrEngineChoice::Whisper => p.resolved_model_path(appdata.as_deref()),
        AsrEngineChoice::Parakeet => p.resolved_parakeet_dir(appdata.as_deref()),
    };
    let on_pc = p.developer.functions.get(Function::Speech) == Some(Engine::Device);
    if on_pc && !done.model && !model.exists() {
        done.notes
            .push("No speech model yet. Add one in Settings → Speech to text.".into());
    }
    app.save(p)?;
    save_state(&state, &path)?;
    Ok(done)
}

/// Each entry of `s` in its setting. A missing entry leaves its setting alone.
fn apply_to(p: &mut Prefs, caps: BuildCaps, keys: Keys, s: &OrgSetup, now_ms: u64) -> Applied {
    let mut done = Applied {
        name: s.name.clone().unwrap_or_default(),
        ..Applied::default()
    };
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
            "The server names no AI server"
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

/// Step 3: get the speech model the setup names. Again after a failure goes on
/// where a download stopped; files that are already here are only checked.
/// `open_folder`: the person saw the folder's name and said yes.
pub fn install_model(
    app: &dyn App,
    open_folder: bool,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    let appdata = app.appdata();
    let path = state_path(appdata.as_deref());
    let mut state = OrgState::load(&path);
    let dir = crate::core_adapter::models_dir(appdata.as_deref());
    let stopped = |s: Stop| match s {
        Stop::Cancelled => Failure::new(CANCELLED, "Stopped."),
        Stop::Failed(m) => Failure::new("", format!("The speech model isn't installed: {m}")),
    };
    type Use = Box<dyn FnOnce(&mut Prefs)>;
    let use_it: Use = match &state.speech_model {
        None => return Ok(()),
        Some(SpeechModelSource::Folder(f)) if !open_folder => {
            return Err(Failure::new(FOLDER, f.clone()))
        }
        Some(SpeechModelSource::Folder(f)) => {
            let folder = Path::new(f);
            let pick = pick_all(folder, &dir, cancel)?;
            let mut done =
                model_import::import_folder(folder, &dir, pick, cancel, emit).map_err(stopped)?;
            if done.view.cancelled {
                return Err(stopped(Stop::Cancelled));
            }
            if let Some(e) = done.errors().into_iter().next() {
                return Err(stopped(Stop::Failed(e)));
            }
            Box::new(move |p| done.apply(p, &dir, appdata.as_deref()))
        }
        Some(SpeechModelSource::Library(id)) => {
            let dev = app.prefs().developer;
            let cfg = crate::router_adapter::server_config(&dev, &dev.token())?;
            let client = LibraryClient::new(cfg.clone(), &client_name()).map_err(lib_err)?;
            let models = client.list().map_err(lib_err)?.models;
            let Some(m) = models.iter().find(|m| m.id == *id) else {
                // Also while a server that has just started reads its library.
                let gone = "The server doesn't list the speech model. Try again, or ask its admin.";
                return Err(Failure::new("", gone));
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
    // A folder import may switch to "Detect automatically"; the languages are
    // the setup's, or the person's.
    let languages = (p.languages.clone(), p.keyboard_language);
    use_it(&mut p);
    (p.languages, p.keyboard_language) = languages;
    app.save(p)?;
    state.speech_model = None;
    save_state(&state, &path)?;
    Ok(())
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
