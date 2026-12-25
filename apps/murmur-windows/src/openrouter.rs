//! The OpenRouter settings page (D28, `docs/cloud-stt.md`, spec
//! `docs/proposals/openrouter-only-cloud.md` §2.2-§2.6): what the page shows
//! ([`OrView`]) and the validated edits it can make. Pure: no Win32, no
//! network, no key. `app.rs` wraps each edit in a Tauri command that saves
//! prefs.json and hands the new config to the router.
//!
//! Rules the page cannot get around:
//! * a use is switched on only with its **own** consent for openrouter.ai
//!   (STT consent is not cleanup consent, and the reverse);
//! * consent is recorded here, with the host fixed to openrouter.ai and the
//!   time of the call: the page only says "the dialog was accepted";
//! * the key never appears in any view (only [`crate::credentials::KeyState`]).
//!
//! D52: text cleanup can go to the user's own OpenAI-compatible server
//! (LiteLLM, vLLM, Ollama, …) instead ([`apply_custom_cleanup`]). Its
//! consent is bound to the host of the typed base URL: pointing the URL at
//! another host voids it. D85: with a speech model set for the proxy, cloud
//! speech-to-text goes there too, with its own audio consent for that host.
//! D121: on Windows the address the user typed is that consent, for text
//! and audio ([`imply_own_server_consent`]); no dialog asks for it. A saved
//! key stays bound to the host it was typed with ([`bind_custom_key`]).

use crate::credentials::KeyState;
use crate::dev_settings::{full_cleanup_order, BuildCaps, CleanupEngine, DevSettings, Route};
use murmur_router::cloud::{
    custom_server_address, valid_custom_model_id, valid_model_id, CLEANUP_TIMEOUT_RANGE_MS,
    CUSTOM_CLEANUP_TIMEOUT_RANGE_MS, OPENROUTER_HOST,
};
use murmur_router::{CleanupRoute, CleanupStatus, CloudProvider, CloudUsage, Usd};
use serde::{Deserialize, Serialize};

/// D96: the OpenAI-compatible provider (D52, `CloudProvider::LiteLlm`) as
/// Windows names it inside a sentence. "Cloud" means OpenRouter only.
pub const OWN_AI_SERVER: &str = "the AI server";

/// D96: the own AI server by its host, or by name while no host is set.
pub fn own_server_or(host: &str) -> String {
    if host.is_empty() {
        OWN_AI_SERVER.into()
    } else {
        host.into()
    }
}

/// D96: the shared router names the own AI server "LiteLLM (host)" in
/// Command Mode and plugin refusals (`CloudConfig::cleanup_destination`,
/// kept for Android); Windows says "the AI server (host)".
pub fn windows_destination_names(msg: String) -> String {
    let lite = CloudProvider::LiteLlm.label();
    if msg.contains(lite) {
        msg.replace(lite, OWN_AI_SERVER)
    } else {
        msg
    }
}

/// D85: why cloud speech can't be switched on while Speech is on the AI
/// server without a speech model.
pub const LITELLM_NO_STT: &str =
    "The AI server has no speech model. Press Test connection to find one, or pick OpenRouter";

/// Speech-to-text card.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SttView {
    /// Speech's cloud engine can do speech to text (OpenRouter, or the AI
    /// server with a speech model).
    pub available: bool,
    /// D200: who cloud speech goes to, Speech's engine (`openrouter` | `custom`).
    pub provider: CloudProvider,
    /// D85: the proxy's speech model (`""` = none).
    pub custom_model: String,
    pub allow: bool,
    /// Consent for the speech provider: openrouter.ai, or the proxy's
    /// current host (D85).
    pub consent: bool,
    pub consent_at_ms: u64,
    /// `openrouter.ai` or the proxy's host.
    pub consent_host: String,
    /// OpenRouter's speech model.
    pub model: String,
    pub stt_path: String,
    pub language: String,
    pub send_dictionary: bool,
}

/// Text cleanup card, and the D36 cleanup order (AI cleanup page).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CleanupView {
    /// OpenRouter's entry in the cleanup order is on.
    pub allow: bool,
    pub consent: bool,
    pub consent_at_ms: u64,
    /// D36: all three engines in the order tried, with their on/off flags.
    pub engines: Vec<CleanupEngine>,
    pub model: String,
    pub sort: String,
    pub timeout_ms: u64,
    /// `Router::cleanup_status()` (blocked reason, circuit, last call).
    pub status: CleanupStatus,
    /// D200: who the `cloud` cleanup route calls, AI cleanup's engine
    /// (`openrouter` | `custom`). `consent`, `model` and `timeout_ms` above
    /// are OpenRouter's.
    pub provider: CloudProvider,
    pub custom: CustomView,
    /// D126: who runs Command Mode and plugins.
    pub command_route: murmur_router::CommandRoute,
}

/// D52: the user's own OpenAI-compatible cleanup server.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CustomView {
    /// As saved (normalised: `/v1` added when typed without a path).
    pub base_url: String,
    /// Lower-cased host of `base_url` (`""` when empty).
    pub host: String,
    pub model: String,
    pub timeout_ms: u64,
    /// Consent for the current host (a host change voids it).
    pub consent: bool,
    pub consent_host: String,
    pub consent_at_ms: u64,
    /// `http://`: the key and the text cross the network unencrypted.
    pub plain_http: bool,
    /// The optional key (`murmur/cloud/custom`), masked.
    pub key: KeyState,
}

/// `dev_or_get` and every `dev_or_set_*` answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OrView {
    /// This build can reach OpenRouter (feature `cloud`).
    pub supported: bool,
    pub key: KeyState,
    pub privacy: murmur_router::cloud::Privacy,
    pub stt: SttView,
    pub cleanup: CleanupView,
    pub budget: Option<f64>,
    pub usage: crate::cloud::UsageView,
    /// `CatalogStore::status_json` (`source`, `fetched_at_ms`, counts).
    pub catalog: serde_json::Value,
    /// One-time migration notice, until dismissed.
    pub notice: Option<String>,
    pub warnings: Vec<String>,
    /// The saved route order (turning STT on puts `cloud` first; the
    /// Developer tab shows it).
    pub route_order: Vec<Route>,
    /// Picker rows of the selected models (`None` = not in the catalogue,
    /// e.g. a typed id).
    pub stt_model_info: Option<serde_json::Value>,
    pub cleanup_model_info: Option<serde_json::Value>,
}

/// What the page knows besides the settings (router / store state).
pub struct ViewInputs {
    pub caps: BuildCaps,
    pub key: KeyState,
    pub usage: CloudUsage,
    pub cleanup_status: CleanupStatus,
    pub catalog: serde_json::Value,
    pub stt_model_info: Option<serde_json::Value>,
    pub cleanup_model_info: Option<serde_json::Value>,
    /// D52: the custom cleanup server's key, masked.
    pub custom_key: KeyState,
}

pub fn view(dev: &DevSettings, i: ViewInputs) -> OrView {
    let or = &dev.cloud.openrouter;
    let budget = dev.cloud.monthly_budget_usd.map(|b| b.0);
    OrView {
        supported: i.caps.cloud,
        privacy: or.privacy.clone(),
        stt: SttView {
            available: dev.offers_stt(),
            provider: dev.speech_provider(),
            custom_model: dev.cloud.custom_cleanup.stt_model.clone(),
            allow: dev.allow_cloud,
            consent: stt_consent_ok(dev),
            consent_at_ms: match dev.speech_provider() {
                CloudProvider::OpenRouter => or.stt.consent_at_ms,
                CloudProvider::LiteLlm => dev.cloud.custom_cleanup.stt_consent_at_ms,
            },
            consent_host: stt_host(dev),
            model: or.stt.model.clone(),
            stt_path: or.stt.stt_path.clone(),
            language: or.stt.language.clone(),
            send_dictionary: or.stt.send_dictionary,
        },
        cleanup: CleanupView {
            allow: dev.cleanup_on(CleanupRoute::Cloud),
            consent: or.cleanup.consent_ok(),
            consent_at_ms: or.cleanup.consent_at_ms,
            engines: dev.cleanup(),
            model: or.cleanup.model.clone(),
            sort: or.cleanup.sort.clone(),
            timeout_ms: or.cleanup.timeout_ms,
            status: i.cleanup_status,
            provider: dev.cleanup_provider(),
            custom: custom_view(&dev.cloud.custom_cleanup, i.custom_key),
            command_route: dev.command_route,
        },
        budget,
        usage: crate::cloud::usage_view(&i.usage, budget),
        catalog: i.catalog,
        notice: dev.cloud_notice.clone(),
        route_order: dev.order(),
        warnings: dev.cloud_warnings(i.caps, i.key.set),
        key: i.key,
        stt_model_info: i.stt_model_info,
        cleanup_model_info: i.cleanup_model_info,
    }
}

/// The speech provider's consent (D85: the proxy's own audio consent).
fn stt_consent_ok(dev: &DevSettings) -> bool {
    let c = &dev.cloud;
    match dev.speech_provider() {
        CloudProvider::OpenRouter => c.openrouter.stt.consent_ok(),
        CloudProvider::LiteLlm => c.custom_cleanup.stt_consent_ok(),
    }
}

/// Where cloud speech goes: `openrouter.ai` or the proxy's host.
fn stt_host(dev: &DevSettings) -> String {
    let c = &dev.cloud;
    match dev.speech_provider() {
        CloudProvider::OpenRouter => OPENROUTER_HOST.into(),
        CloudProvider::LiteLlm => c.custom_cleanup.host(),
    }
}

/// D85: cloud speech stays on only while Speech's cloud engine offers it
/// and its audio consent holds (a new proxy host asks again).
fn keep_speech_consistent(dev: &mut DevSettings) {
    if dev.allow_cloud && (!dev.offers_stt() || !stt_consent_ok(dev)) {
        dev.allow_cloud = false;
    }
}

fn custom_view(cc: &murmur_router::CustomCleanupConfig, key: KeyState) -> CustomView {
    CustomView {
        base_url: cc.base_url.clone(),
        host: cc.host(),
        model: cc.model.clone(),
        timeout_ms: cc.timeout_ms,
        consent: cc.consent_ok(),
        consent_host: cc.consent_host.clone(),
        consent_at_ms: cc.consent_at_ms,
        plain_http: is_plain_http(&cc.base_url),
        key,
    }
}

fn is_plain_http(url: &str) -> bool {
    url.trim_start().to_ascii_lowercase().starts_with("http://")
}

/// D121: the user's own AI server needs no consent on Windows: typing its
/// address with it picked is the consent (as the webhook's URL is, D105).
/// Records text and audio consent for the address's current host. The text
/// consent is also what lets the saved key go to a host (D52), so with a
/// key saved it is never moved here: only a key typed together with an
/// address binds it there ([`bind_custom_key`]). OpenRouter keeps its own
/// consent. `true` when something changed.
pub fn imply_own_server_consent(
    cloud: &mut murmur_router::cloud::CloudConfig,
    now_ms: u64,
    key_saved: bool,
) -> bool {
    let cc = &mut cloud.custom_cleanup;
    let host = cc.host();
    if host.is_empty() {
        return false;
    }
    let mut changed = false;
    if !cc.consent_ok() {
        if key_saved {
            return false;
        }
        cc.consent_host = host.clone();
        cc.consent_at_ms = now_ms.max(1);
        changed = true;
    }
    if !cc.stt_consent_ok() {
        cc.stt_consent_host = host;
        cc.stt_consent_at_ms = now_ms.max(1);
        changed = true;
    }
    changed
}

/// D121: the saved key is for another address; the own AI server is not
/// used until its key is typed (or the saved one cleared).
pub const OWN_KEY_FOR_ANOTHER_ADDRESS: &str =
    "Type this server's API key: the saved one is for another address (or remove it)";

/// D121: a key typed together with `base_url` (and tested there): that
/// address is saved and the key bound to its host, with text and audio
/// consent for it.
pub fn bind_custom_key(dev: &mut DevSettings, base_url: &str, now_ms: u64) -> Result<(), String> {
    let a = custom_server_address(base_url).map_err(|e| format!("Base URL: {e}"))?;
    let mut next = dev.clone();
    let cc = &mut next.cloud.custom_cleanup;
    cc.base_url = a.url;
    cc.consent_host = a.host.clone();
    cc.consent_at_ms = now_ms.max(1);
    cc.stt_consent_host = a.host;
    cc.stt_consent_at_ms = now_ms.max(1);
    check(&next)?;
    *dev = next;
    Ok(())
}

/// A key typed for `base_url` (`store` saves it, for the address it gets) and
/// that address, in `dev`. Saved twice, so that no key is ever allowed at an
/// address it isn't for, and one save that fails or a crash loses none: first
/// the address with no key allowed there, then the key in place of the old
/// one, then the yes for both.
/// A key that can't be stored leaves the old one with its own server (D228).
pub fn save_custom_key(
    mut dev: DevSettings,
    base_url: &str,
    now_ms: u64,
    save: impl Fn(DevSettings) -> Result<(), String>,
    store: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    let was = dev.clone();
    bind_custom_key(&mut dev, base_url, now_ms)?;
    let mut unbound = dev.clone();
    let cc = &mut unbound.cloud.custom_cleanup;
    (cc.consent_host, cc.consent_at_ms) = Default::default();
    (cc.stt_consent_host, cc.stt_consent_at_ms) = Default::default();
    save(unbound)?;
    if let Err(e) = store(&dev.cloud.custom_cleanup.base_url) {
        let _ = save(was); // `e` is what the person can act on
        return Err(e);
    }
    save(dev)
}

/// The saved key is removed (`delete`). Without it the address set up now is
/// the consent again (D121), so a server that needs no key works at once (D228).
pub fn clear_custom_key(
    mut dev: DevSettings,
    now_ms: u64,
    save: impl FnOnce(DevSettings) -> Result<(), String>,
    delete: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    delete()?;
    if imply_own_server_consent(&mut dev.cloud, now_ms, false) {
        save(dev)?;
    }
    Ok(())
}

/// `dev_or_set_stt`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SttForm {
    pub allow: bool,
    /// The consent dialog was accepted just now.
    pub consent: bool,
    pub language: String,
    pub send_dictionary: bool,
    /// `auto` | `transcriptions` | `chat_audio`; empty = keep.
    pub stt_path: String,
}

/// `dev_or_set_cleanup`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CleanupForm {
    pub allow: bool,
    /// The cleanup consent dialog was accepted just now.
    pub consent: bool,
    /// `None` = keep; otherwise the new cleanup order (completed as
    /// [`full_cleanup_order`]; every engine keeps its on/off flag).
    pub order: Option<Vec<CleanupRoute>>,
    /// `latency` | `throughput` | `price` | `""`.
    pub sort: String,
    /// i64 so 0 or 99999 reach validation instead of a parse error.
    pub timeout_ms: i64,
}

/// `dev_or_set_custom_cleanup` (D52): the AI server's fields, saved together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CustomCleanupForm {
    /// As typed; `""` = not set yet (Custom is then saved but not used).
    pub base_url: String,
    pub model: String,
    /// i64 so 0 or 99999 reach validation instead of a parse error.
    pub timeout_ms: i64,
    /// D85: the proxy's speech model; `None` = keep, `""` = none.
    pub stt_model: Option<String>,
    /// D121: a key is saved in Credential Manager, but not for this address
    /// (set by the command, never by the page): typing it is then no consent.
    #[serde(skip)]
    pub key_withheld: bool,
}

/// `dev_or_set_cleanup_timeouts`: the AI cleanup page's one "Give up after",
/// as each cloud provider's own limit (each within its range).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CleanupTimeoutsForm {
    /// i64 so 0 or 99999 reach validation instead of a parse error.
    pub openrouter_ms: i64,
    pub custom_ms: i64,
}

/// Only the two cloud cleanup time limits: the custom
/// server's address and model, the switches and every consent are kept.
pub fn apply_cleanup_timeouts(
    dev: &mut DevSettings,
    f: &CleanupTimeoutsForm,
) -> Result<(), String> {
    for ((lo, hi), ms) in [
        (CLEANUP_TIMEOUT_RANGE_MS, f.openrouter_ms),
        (CUSTOM_CLEANUP_TIMEOUT_RANGE_MS, f.custom_ms),
    ] {
        if !(lo as i64..=hi as i64).contains(&ms) {
            return Err(format!("Cleanup time limit must be {lo}-{hi} ms"));
        }
    }
    let mut next = dev.clone();
    next.cloud.openrouter.cleanup.timeout_ms = f.openrouter_ms as u64;
    next.cloud.custom_cleanup.timeout_ms = f.custom_ms as u64;
    check(&next)?;
    *dev = next;
    Ok(())
}

/// `""` or an ISO-639-1/-3 code (`en`, `de`, `yue`).
fn normalize_language(raw: &str) -> Result<String, String> {
    let l = raw.trim().to_ascii_lowercase();
    if l.is_empty() || ((2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase())) {
        Ok(l)
    } else {
        Err("Language must be a 2-letter code like en or de (empty = automatic)".into())
    }
}

fn check(dev: &DevSettings) -> Result<(), String> {
    dev.cloud.validate()
}

/// Speech-to-text card: toggle (with consent), language, dictionary,
/// path. Turning it on puts `cloud` first in the route order (the user can
/// reorder under Developer → Engines).
pub fn apply_stt(dev: &mut DevSettings, f: &SttForm, now_ms: u64) -> Result<(), String> {
    let mut next = dev.clone();
    let stt = &mut next.cloud.openrouter.stt;
    stt.language = normalize_language(&f.language)?;
    stt.send_dictionary = f.send_dictionary;
    if !f.stt_path.is_empty() {
        stt.stt_path = f.stt_path.clone();
    }
    let speech = next.speech_provider();
    let stt = &mut next.cloud.openrouter.stt;
    // D121: the dialog is OpenRouter's only. The own server's audio consent
    // comes with its address or key (the router sends the saved key with it).
    if f.consent && speech == CloudProvider::OpenRouter {
        stt.consent_host = OPENROUTER_HOST.into();
        stt.consent_at_ms = now_ms.max(1);
    }
    if f.allow && !next.offers_stt() {
        return Err(LITELLM_NO_STT.into());
    }
    if f.allow && !stt_consent_ok(&next) {
        return Err(match speech {
            CloudProvider::OpenRouter => {
                "Accept sending audio to OpenRouter before turning this on".into()
            }
            CloudProvider::LiteLlm => OWN_KEY_FOR_ANOTHER_ADDRESS.into(),
        });
    }
    // D177: with speech decided on Functions this card records consent and
    // options only; the route is that page's (a pick there turns it on).
    if !dev.speech_decided() {
        if f.allow && !dev.allow_cloud {
            let mut order: Vec<Route> = vec![Route::Cloud];
            order.extend(next.order().into_iter().filter(|r| *r != Route::Cloud));
            next.route_order = order;
        }
        next.allow_cloud = f.allow;
    }
    check(&next)?;
    *dev = next;
    Ok(())
}

/// Text cleanup card: toggle (with its own consent: OpenRouter's flag in
/// the cleanup order), order, sort, timeout and the three "send …"
/// switches. Turning OpenRouter on keeps its place in the order.
pub fn apply_cleanup(dev: &mut DevSettings, f: &CleanupForm, now_ms: u64) -> Result<(), String> {
    let mut next = dev.clone();
    let c = &mut next.cloud.openrouter.cleanup;
    let (lo, hi) = CLEANUP_TIMEOUT_RANGE_MS;
    if !(lo as i64..=hi as i64).contains(&f.timeout_ms) {
        return Err(format!("Cleanup time limit must be {lo}-{hi} ms"));
    }
    c.timeout_ms = f.timeout_ms as u64;
    c.sort = f.sort.trim().to_string();
    // D121: the dialog is OpenRouter's only; the own AI server's consent
    // comes with its address (`apply_custom_cleanup`, `bind_custom_key`).
    if f.consent {
        record_cleanup_consent(&mut next.cloud, now_ms);
    }
    // A custom server without its address or model is switched on unused.
    let c = next.cleanup_cloud();
    if f.allow && c.cleanup_ready() && !c.cleanup_consent_ok() {
        return Err(consent_missing(&c, "turning this on"));
    }
    if let Some(order) = &f.order {
        reorder_cleanup(&mut next, order);
    }
    next.set_cleanup_on(CleanupRoute::Cloud, f.allow);
    check(&next)?;
    *dev = next;
    Ok(())
}

/// OpenRouter's cleanup consent (D121: the own AI server's comes with its
/// address or key, [`imply_own_server_consent`], [`bind_custom_key`]).
fn record_cleanup_consent(cloud: &mut murmur_router::cloud::CloudConfig, now_ms: u64) {
    cloud.openrouter.cleanup.consent_host = OPENROUTER_HOST.into();
    cloud.openrouter.cleanup.consent_at_ms = now_ms.max(1);
}

/// Why cleanup can't go to AI cleanup's ready engine yet: OpenRouter's consent, or
/// (D121) the own AI server's key typed for another address.
fn consent_missing(cloud: &murmur_router::cloud::CloudConfig, doing: &str) -> String {
    match cloud.provider {
        CloudProvider::OpenRouter => format!("Accept sending text to OpenRouter before {doing}"),
        CloudProvider::LiteLlm => OWN_KEY_FOR_ANOTHER_ADDRESS.into(),
    }
}

/// D52 AI server card: base URL (normalised and stored as normalised),
/// model id (free text), timeout, and consent for the typed URL's host
/// (D121). Until its address and model are set the router skips it
/// ([`murmur_router::cloud::CustomCleanupConfig::ready`]).
pub fn apply_custom_cleanup(
    dev: &mut DevSettings,
    f: &CustomCleanupForm,
    now_ms: u64,
) -> Result<(), String> {
    let mut next = dev.clone();
    let cc = &mut next.cloud.custom_cleanup;
    if let Some(m) = &f.stt_model {
        let m = m.trim();
        if !m.is_empty() && !valid_custom_model_id(m) {
            return Err("Speech model id: up to 256 characters, no spaces".into());
        }
        cc.stt_model = m.to_string();
    }
    let url = f.base_url.trim();
    if url.is_empty() {
        cc.base_url.clear();
    } else {
        // The yes for this host ends when its `https://` does (D222).
        cc.move_to(custom_server_address(url).map_err(|e| format!("Base URL: {e}"))?);
    }
    let model = f.model.trim();
    if !model.is_empty() && !valid_custom_model_id(model) {
        return Err("Model id: up to 256 characters, no spaces".into());
    }
    cc.model = model.to_string();
    let (lo, hi) = CUSTOM_CLEANUP_TIMEOUT_RANGE_MS;
    if !(lo as i64..=hi as i64).contains(&f.timeout_ms) {
        return Err(format!("Cleanup time limit must be {lo}-{hi} ms"));
    }
    cc.timeout_ms = f.timeout_ms as u64;
    imply_own_server_consent(&mut next.cloud, now_ms, f.key_withheld);
    // D85: a proxy without a speech model or a new proxy host turns cloud
    // speech on it off.
    keep_speech_consistent(&mut next);
    // A custom server without its address or model yet is saved but not
    // used (the router skips it).
    let c = next.cleanup_cloud();
    if !c.provider.is_openrouter()
        && next.cleanup_on(CleanupRoute::Cloud)
        && c.cleanup_ready()
        && !c.cleanup_consent_ok()
    {
        return Err(consent_missing(&c, "using it"));
    }
    check(&next)?;
    *dev = next;
    Ok(())
}

/// D52 `dev_custom_cleanup_address`: [`murmur_router::cloud::custom_server_address`]
/// plus `model_ok`, the JSON `murmur_ffi::json_api::custom_cleanup_address`
/// gives Android.
pub fn custom_address(base_url: &str, model: &str) -> serde_json::Value {
    let model_ok = valid_custom_model_id(model.trim());
    match custom_server_address(base_url) {
        Ok(a) => serde_json::json!({"url": a.url, "host": a.host, "model_ok": model_ok}),
        Err(e) => serde_json::json!({"error": "bad_base_url", "message": e, "model_ok": model_ok}),
    }
}

/// `order` (completed as [`full_cleanup_order`]) with each engine's flag kept.
fn reorder_cleanup(dev: &mut DevSettings, order: &[CleanupRoute]) {
    let now = dev.cleanup();
    dev.cleanup_engines = full_cleanup_order(order)
        .into_iter()
        .map(|route| CleanupEngine {
            route,
            enabled: now.iter().any(|e| e.route == route && e.enabled),
        })
        .collect();
}

/// D36 cleanup order (AI cleanup page): the order of `engines` and the
/// on/off flags of this PC and the Murmur server. OpenRouter keeps its flag: it
/// is switched with its consent ([`apply_cleanup`]).
pub fn apply_cleanup_engines(
    dev: &mut DevSettings,
    engines: &[CleanupEngine],
) -> Result<(), String> {
    let mut next = dev.clone();
    let order: Vec<CleanupRoute> = engines.iter().map(|e| e.route).collect();
    reorder_cleanup(&mut next, &order);
    for e in engines {
        if e.route != CleanupRoute::Cloud {
            next.set_cleanup_on(e.route, e.enabled);
        }
    }
    check(&next)?;
    *dev = next;
    Ok(())
}

/// Privacy (shared by both uses): zero-retention endpoints only, and
/// providers that do not collect data.
pub fn apply_privacy(
    dev: &mut DevSettings,
    zdr: bool,
    data_collection: &str,
) -> Result<(), String> {
    let mut next = dev.clone();
    next.cloud.openrouter.privacy.zdr = zdr;
    next.cloud.openrouter.privacy.data_collection = data_collection.to_string();
    check(&next)?;
    *dev = next;
    Ok(())
}

/// Monthly budget for both uses (`None` = no limit).
pub fn apply_budget(dev: &mut DevSettings, budget: Option<f64>) -> Result<(), String> {
    if let Some(b) = budget {
        if !(b.is_finite() && (0.0..=100_000.0).contains(&b)) {
            return Err("Budget must be an amount from 0 to 100000 USD".into());
        }
    }
    dev.cloud.monthly_budget_usd = budget.map(Usd);
    Ok(())
}

/// The model of one use (`stt` / `cleanup`), from the picker or typed.
/// Any OpenRouter-shaped id is accepted (models newer than the catalogue,
/// `:nitro` variants).
pub fn apply_model(dev: &mut DevSettings, purpose: &str, model: &str) -> Result<(), String> {
    let m = model.trim();
    if !valid_model_id(m) {
        return Err(format!(
            "\"{m}\" is not an OpenRouter model id (like openai/whisper-large-v3-turbo)"
        ));
    }
    let mut next = dev.clone();
    match purpose {
        "stt" => next.cloud.openrouter.stt.model = m.into(),
        "cleanup" => next.cloud.openrouter.cleanup.model = m.into(),
        p => return Err(format!("unknown use {p:?}")),
    }
    check(&next)?;
    *dev = next;
    Ok(())
}

/// The notice was shown and dismissed.
pub fn ack_notice(dev: &mut DevSettings) {
    dev.cloud_notice = None;
}

/// The sentence "Test" sends for cleanup (never the user's text).
#[cfg(feature = "cloud")]
pub const CLEANUP_SAMPLE: &str = murmur_cloud::custom::TEST_SAMPLE;
#[cfg(not(feature = "cloud"))]
pub const CLEANUP_SAMPLE: &str =
    "um so i think we should uh meet on tuesday no wait wednesday at three";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::*;
    use murmur_core::engines::{Engine, Function};

    #[test]
    fn d96_refusals_name_the_own_ai_server_not_litellm() {
        assert_eq!(
            windows_destination_names("would send the selection to LiteLLM: x".into()),
            "would send the selection to the AI server: x"
        );
        let or = "Command Mode would send the selection to OpenRouter: x".to_string();
        assert_eq!(windows_destination_names(or.clone()), or);
        assert_eq!(own_server_or(""), "the AI server");
        assert_eq!(own_server_or("10.0.0.5"), "10.0.0.5");
    }

    const ALL: BuildCaps = BuildCaps {
        local: true,
        remote: true,
        cloud: true,
    };

    fn dev() -> DevSettings {
        DevSettings::for_build(ALL)
    }

    fn stt(allow: bool, consent: bool) -> SttForm {
        SttForm {
            allow,
            consent,
            send_dictionary: true,
            ..Default::default()
        }
    }

    fn cleanup(allow: bool, consent: bool) -> CleanupForm {
        CleanupForm {
            allow,
            consent,
            timeout_ms: 2500,
            sort: "latency".into(),
            ..Default::default()
        }
    }

    #[test]
    fn stt_needs_its_consent_and_records_it_for_openrouter() {
        let mut d = dev();
        assert!(apply_stt(&mut d, &stt(true, false), 10).is_err());
        assert!(!d.allow_cloud, "refused = unchanged");
        apply_stt(&mut d, &stt(true, true), 10).unwrap();
        let s = &d.cloud.openrouter.stt;
        assert!(d.allow_cloud && s.consent_ok());
        assert_eq!(
            (s.consent_host.as_str(), s.consent_at_ms),
            ("openrouter.ai", 10)
        );
        assert_eq!(
            d.route_order[0],
            Route::Cloud,
            "turning it on puts cloud first"
        );
        // Off and on again: the recorded consent still counts.
        apply_stt(&mut d, &stt(false, false), 20).unwrap();
        assert!(!d.allow_cloud && d.cloud.openrouter.stt.consent_ok());
        apply_stt(&mut d, &stt(true, false), 30).unwrap();
        assert_eq!(d.cloud.openrouter.stt.consent_at_ms, 10);
    }

    #[test]
    fn the_two_consents_are_independent() {
        let mut d = dev();
        apply_stt(&mut d, &stt(true, true), 10).unwrap();
        assert!(!d.cloud.openrouter.cleanup.consent_ok());
        assert!(
            apply_cleanup(&mut d, &cleanup(true, false), 11).is_err(),
            "STT consent does not cover text"
        );
        assert!(!d.cleanup_on(CleanupRoute::Cloud));
        let mut e = dev();
        apply_cleanup(&mut e, &cleanup(true, true), 12).unwrap();
        assert!(e.cleanup_on(CleanupRoute::Cloud) && !e.allow_cloud);
        assert!(
            !e.cloud.openrouter.stt.consent_ok(),
            "cleanup consent does not cover audio"
        );
        assert!(apply_stt(&mut e, &stt(true, false), 13).is_err());
    }

    #[test]
    fn cleanup_order_defaults_and_validation() {
        use CleanupRoute::{Cloud, Local, Server};
        let routes = |d: &DevSettings| d.cleanup().iter().map(|e| e.route).collect::<Vec<_>>();
        let mut d = dev();
        apply_cleanup(&mut d, &cleanup(true, true), 1).unwrap();
        assert_eq!(
            routes(&d),
            vec![Local, Server, Cloud],
            "turning it on keeps its place"
        );
        assert!(d.cleanup().iter().all(|e| e.enabled));
        let mut f = cleanup(true, false);
        f.order = Some(vec![Cloud, Local, Cloud]);
        apply_cleanup(&mut d, &f, 2).unwrap();
        assert_eq!(
            routes(&d),
            vec![Cloud, Local, Server],
            "server after this PC"
        );
        assert!(d.cleanup_effective(ALL));
        apply_cleanup(&mut d, &cleanup(false, false), 2).unwrap();
        assert_eq!(
            routes(&d),
            vec![Cloud, Local, Server],
            "off keeps its place"
        );
        assert!(!d.cleanup_on(Cloud) && !d.cleanup_effective(ALL));
        apply_cleanup(&mut d, &cleanup(true, false), 2).unwrap();
        for bad in [0, 799, 8001] {
            let mut f = cleanup(true, false);
            f.timeout_ms = bad;
            assert!(apply_cleanup(&mut d, &f, 3).is_err(), "{bad}");
        }
        let mut f = cleanup(true, false);
        f.sort = "fastest".into();
        assert!(apply_cleanup(&mut d, &f, 3).is_err());
    }

    #[test]
    fn the_cleanup_order_page_moves_engines_but_not_the_cloud_switch() {
        use CleanupRoute::{Cloud, Local, Server};
        let e = |route, enabled| CleanupEngine { route, enabled };
        let mut d = dev();
        apply_cleanup_engines(&mut d, &[e(Server, false), e(Cloud, true), e(Local, true)]).unwrap();
        assert_eq!(
            d.cleanup(),
            vec![e(Server, false), e(Cloud, false), e(Local, true)],
            "OpenRouter needs its consent: its flag is not this page's"
        );
        apply_cleanup(&mut d, &cleanup(true, true), 5).unwrap();
        apply_cleanup_engines(&mut d, &[e(Local, true), e(Cloud, false)]).unwrap();
        assert_eq!(
            d.cleanup(),
            vec![e(Local, true), e(Server, false), e(Cloud, true)],
            "a short list is completed; flags are kept"
        );
    }

    /// D138: no context switches. With cloud cleanup on (and its consent)
    /// the text around the cursor goes with the dictation.
    #[test]
    fn cloud_cleanup_sends_the_cursor_context() {
        use murmur_core::cleanup::{CleanRequest, PromptScope, PromptVersion};
        use murmur_core::config::FieldContext;
        let req = CleanRequest {
            text: "meet on thursday".into(),
            ctx: FieldContext {
                before: "CURSORBEFORE".into(),
                selected: "CURSORSELECTED".into(),
                after: "CURSORAFTER".into(),
                app_id: "secret.exe".into(),
                ..Default::default()
            },
            prompt: PromptVersion::V6,
            // What this PC read; the provider's scope narrows it.
            scope: PromptScope::FULL,
            ..Default::default()
        };
        let mut d = dev();
        apply_cleanup(&mut d, &cleanup(true, true), 1).unwrap();
        assert!(d.cleanup_on(CleanupRoute::Cloud) && d.cleanup_effective(ALL));
        let p = req.prompt_for(d.cloud.openrouter.cleanup.scope());
        for x in [
            "meet on thursday",
            "CURSORBEFORE",
            "CURSORSELECTED",
            "CURSORAFTER",
        ] {
            assert!(p.user.contains(x), "{x} missing: {}", p.user);
        }
        assert!(!p.user.contains("secret.exe"), "the app name never goes");
    }

    #[test]
    fn models_privacy_budget_language() {
        let mut d = dev();
        apply_model(&mut d, "stt", " elevenlabs/scribe-v2 ").unwrap();
        assert_eq!(d.cloud.openrouter.stt.model, "elevenlabs/scribe-v2");
        apply_model(&mut d, "cleanup", "meta-llama/llama-3.1-8b-instruct:nitro").unwrap();
        for bad in ["", "Has Spaces", "x:", "https://evil.example/model"] {
            assert!(apply_model(&mut d, "stt", bad).is_err(), "{bad}");
        }
        assert!(apply_model(&mut d, "tts", "a/b").is_err());
        apply_privacy(&mut d, false, "allow").unwrap();
        assert!(!d.cloud.openrouter.privacy.zdr);
        assert!(!d.cloud.openrouter.privacy.data_collection_deny());
        assert!(apply_privacy(&mut d, true, "maybe").is_err());
        apply_budget(&mut d, Some(5.0)).unwrap();
        assert_eq!(d.cloud.monthly_budget_usd, Some(Usd(5.0)));
        assert!(apply_budget(&mut d, Some(-1.0)).is_err());
        assert!(apply_budget(&mut d, Some(f64::NAN)).is_err());
        apply_budget(&mut d, None).unwrap();
        let mut f = stt(false, false);
        f.language = " DE ".into();
        apply_stt(&mut d, &f, 1).unwrap();
        assert_eq!(d.cloud.openrouter.stt.language, "de");
        f.language = "german".into();
        assert!(apply_stt(&mut d, &f, 1).is_err());
        f.language = String::new();
        f.stt_path = "carrier_pigeon".into();
        assert!(apply_stt(&mut d, &f, 1).is_err());
    }

    #[test]
    fn the_view_never_holds_a_key_and_shows_the_notice() {
        let mut d = dev();
        d.cloud_notice = Some("Cloud speech-to-text now uses OpenRouter only.".into());
        let v = view(
            &d,
            ViewInputs {
                caps: ALL,
                key: KeyState {
                    set: true,
                    masked: "••••cdef".into(),
                },
                usage: CloudUsage::default(),
                cleanup_status: CleanupStatus::default(),
                catalog: serde_json::json!({"source": "Baked"}),
                stt_model_info: None,
                cleanup_model_info: None,
                custom_key: KeyState {
                    set: false,
                    masked: String::new(),
                },
            },
        );
        let j = serde_json::to_value(&v).unwrap();
        assert_eq!(j["cleanup"]["provider"], "openrouter");
        assert_eq!(j["cleanup"]["custom"]["base_url"], "");
        assert_eq!(j["cleanup"]["custom"]["key"]["set"], false);
        assert_eq!(
            j["key"],
            serde_json::json!({"set": true, "masked": "••••cdef"})
        );
        assert_eq!(j["stt"]["model"], "openai/whisper-large-v3-turbo");
        assert_eq!(j["cleanup"]["model"], "meta-llama/llama-3.3-70b-instruct");
        assert_eq!(
            j["cleanup"]["engines"],
            serde_json::json!([
                {"route": "local", "enabled": true},
                {"route": "server", "enabled": true},
                {"route": "cloud", "enabled": false}
            ])
        );
        assert_eq!(j["cleanup"]["allow"], false);
        assert_eq!(
            j["privacy"],
            serde_json::json!({"zdr": true, "data_collection": "deny"})
        );
        assert!(v.notice.is_some());
        ack_notice(&mut d);
        assert_eq!(d.cloud_notice, None);
    }

    /// `key_withheld`: a key is in Credential Manager for another address (D121).
    fn custom(url: &str, model: &str, key_withheld: bool) -> CustomCleanupForm {
        CustomCleanupForm {
            base_url: url.into(),
            model: model.into(),
            timeout_ms: 4000,
            stt_model: None,
            key_withheld,
        }
    }

    /// `f` chosen on the AI server (Settings → Functions).
    fn on_own_ai(d: &mut DevSettings, f: Function) {
        d.functions.0.insert(f, Engine::OwnAi);
    }

    #[test]
    fn litellm_with_a_speech_model_offers_cloud_speech_without_a_dialog() {
        // D85: the proxy has a speech model: speech can go there. D121: the
        // typed address is the consent, for audio too.
        let mut d = dev();
        apply_stt(&mut d, &stt(true, true), 7).unwrap();
        on_own_ai(&mut d, Function::Speech);
        let mut f = custom("http://10.0.0.5:4000", "local-cleanup", false);
        f.stt_model = Some("local-whisper".into());
        apply_custom_cleanup(&mut d, &f, 8).unwrap();
        let v = view(&d, inputs());
        assert!(v.stt.available);
        assert_eq!(v.stt.provider, CloudProvider::LiteLlm);
        assert_eq!(v.stt.custom_model, "local-whisper");
        assert!(v.stt.consent, "no audio dialog for the own AI server");
        assert_eq!(v.stt.consent_host, "10.0.0.5");
        apply_stt(&mut d, &stt(true, false), 10).unwrap();
        assert!(d.allow_cloud);
        assert!(d.cloud.custom_cleanup.stt_consent_ok());
        assert_eq!(d.speech_provider(), CloudProvider::LiteLlm);
        // Another host: the consent follows the typed address.
        let mut f2 = custom("http://10.0.0.6:4000", "local-cleanup", false);
        f2.stt_model = None;
        apply_custom_cleanup(&mut d, &f2, 11).unwrap();
        assert_eq!(d.cloud.custom_cleanup.stt_model, "local-whisper", "kept");
        assert_eq!(d.cloud.custom_cleanup.stt_consent_host, "10.0.0.6");
        assert!(d.allow_cloud);
        // No speech model: "not available".
        let mut f3 = custom("http://10.0.0.6:4000", "local-cleanup", false);
        f3.stt_model = Some(String::new());
        apply_custom_cleanup(&mut d, &f3, 13).unwrap();
        assert!(!d.allow_cloud);
        assert!(!view(&d, inputs()).stt.available);
        assert_eq!(
            apply_stt(&mut d, &stt(true, true), 14),
            Err(LITELLM_NO_STT.into())
        );
        let mut bad = custom("http://10.0.0.6:4000", "local-cleanup", false);
        bad.stt_model = Some("has space".into());
        assert!(apply_custom_cleanup(&mut d, &bad, 15).is_err());
    }

    /// D200: the AI server is its own engine: saving it never turns
    /// OpenRouter speech off.
    #[test]
    fn the_ai_server_leaves_openrouter_speech_alone() {
        let mut d = dev();
        apply_stt(&mut d, &stt(true, true), 7).unwrap();
        assert!(d.allow_cloud);
        apply_custom_cleanup(
            &mut d,
            &custom("http://10.0.0.5:4000", "local-cleanup", false),
            8,
        )
        .unwrap();
        assert!(d.allow_cloud);
        let v = view(&d, inputs());
        assert!(v.stt.available);
        assert_eq!(v.stt.provider, CloudProvider::OpenRouter);
        assert!(d.cloud.custom_cleanup.consent_ok(), "implied");
    }

    fn inputs() -> ViewInputs {
        ViewInputs {
            caps: ALL,
            key: no_key(),
            usage: CloudUsage::default(),
            cleanup_status: CleanupStatus::default(),
            catalog: serde_json::json!({}),
            stt_model_info: None,
            cleanup_model_info: None,
            custom_key: no_key(),
        }
    }

    fn no_key() -> KeyState {
        KeyState {
            set: false,
            masked: String::new(),
        }
    }

    #[test]
    fn a_saved_key_goes_only_to_the_host_it_was_typed_with() {
        // D121: a recommended (or newly typed) address with a key saved for
        // another host: Test sends no key there, and the address is no
        // consent for it. A key typed with the new address binds it there.
        let a = "http://100.64.0.99:4100/v1";
        let b = "http://ai.example.lan:4000";
        let s = MemoryStore::new();
        store_custom_key(&*s, "sk-saved-LEAKCHECK", a).unwrap();
        let mut d = dev();
        on_own_ai(&mut d, Function::Cleanup);
        d.set_cleanup_on(CleanupRoute::Cloud, true);
        bind_custom_key(&mut d, a, 7).unwrap();
        apply_custom_cleanup(&mut d, &custom(a, "m", false), 8).unwrap();
        let cc = &d.cloud.custom_cleanup;
        assert_eq!(
            custom_key_for(None, &*s, cc, a).unwrap(),
            Some("sk-saved-LEAKCHECK".into())
        );
        // Test of the other address with no key typed: withheld, none sent.
        assert!(saved_custom_key_withheld(&*s, cc, b));
        assert_eq!(custom_key_for(None, &*s, cc, b).unwrap(), None);
        // Saving that address with the key saved: refused while it cleans,
        // the key's host unchanged.
        let e = apply_custom_cleanup(&mut d, &custom(b, "m", true), 9).unwrap_err();
        assert_eq!(e, OWN_KEY_FOR_ANOTHER_ADDRESS);
        assert_eq!(d.cloud.custom_cleanup.consent_host, "100.64.0.99");
        let mut off = d.clone();
        off.set_cleanup_on(CleanupRoute::Cloud, false);
        apply_custom_cleanup(&mut off, &custom(b, "m", true), 9).unwrap();
        assert_eq!(off.cloud.custom_cleanup.consent_host, "100.64.0.99");
        assert!(!imply_own_server_consent(&mut off.cloud, 10, true));
        // A typed key goes with its own test; once it answers, bound to b.
        assert_eq!(
            custom_key_for(Some("sk-typed"), &*s, &d.cloud.custom_cleanup, b).unwrap(),
            Some("sk-typed".into())
        );
        bind_custom_key(&mut d, b, 11).unwrap();
        store_custom_key(&*s, "sk-typed", b).unwrap();
        let cc = &d.cloud.custom_cleanup;
        assert!(!saved_custom_key_withheld(&*s, cc, b));
        assert!(cc.consent_ok() && cc.stt_consent_ok());
        assert!(saved_custom_key_withheld(&*s, cc, a));
        assert!(bind_custom_key(&mut d, "not a url", 12).is_err());
    }

    /// D222, D228: the same host without `https://` is another server: its
    /// address is saved, but with no yes there the router says that it "has no
    /// key saved" instead of sending the text without one.
    #[test]
    fn a_saved_key_ends_with_https_and_is_back_with_it() {
        let (tls, plain) = ("https://ai.example.lan", "http://ai.example.lan");
        let cases = [(tls, plain), (plain, tls)];
        for (bound, (from, to)) in [true, false]
            .into_iter()
            .flat_map(|b| cases.map(|c| (b, c)))
        {
            let s = MemoryStore::new();
            match bound {
                true => store_custom_key(&*s, "sk-saved-LEAKCHECK", from).unwrap(),
                false => s.set(CUSTOM, "sk-saved-LEAKCHECK").unwrap(),
            }
            let mut d = dev();
            bind_custom_key(&mut d, from, 7).unwrap();
            // As `dev_or_set_custom_cleanup` saves it.
            let set = |d: &mut DevSettings, url: &str| {
                let held = saved_custom_key_withheld(&*s, &d.cloud.custom_cleanup, url);
                apply_custom_cleanup(d, &custom(url, "m", held), 8)
            };
            let works = |d: &DevSettings| {
                let cc = &d.cloud.custom_cleanup;
                (
                    cc.consent_ok(),
                    custom_key_to(&*s, cc, &cc.base_url).is_some(),
                )
            };
            set(&mut d, from).unwrap();
            assert_eq!(works(&d), (true, true), "{from}");
            let mut cleaning = d.clone();
            on_own_ai(&mut cleaning, Function::Cleanup);
            cleaning.set_cleanup_on(CleanupRoute::Cloud, true);

            set(&mut d, to).unwrap();
            if to == plain {
                assert_eq!(works(&d), (false, false), "bound: {bound}");
                // While it cleans, the address is refused, like another host's.
                let e = set(&mut cleaning, to).unwrap_err();
                assert_eq!(e, OWN_KEY_FOR_ANOTHER_ADDRESS);
            } else {
                assert_eq!(works(&d), (true, true), "nothing to type");
                set(&mut cleaning, to).unwrap();
            }
            // A key whose address is known works again when that is back.
            if bound {
                set(&mut d, from).unwrap();
                assert_eq!(works(&d), (true, true), "{from} again");
            }
        }
    }

    /// D228: B was saved while the key saved is A's, so B has no yes yet.
    #[test]
    fn a_keyless_server_works_once_the_old_key_is_removed() {
        let mut d = dev();
        bind_custom_key(&mut d, "https://old.example.lan", 7).unwrap();
        let b = custom("http://10.0.0.5:4000", "m", true);
        apply_custom_cleanup(&mut d, &b, 8).unwrap();
        assert!(!d.cloud.custom_cleanup.consent_ok());

        let deleted = std::cell::Cell::new(false);
        let saved = std::cell::RefCell::new(None);
        let save = |d| {
            assert!(deleted.get(), "no yes for B while A's key is there");
            *saved.borrow_mut() = Some(d);
            Ok(())
        };
        let full = |_| panic!("nothing changed");
        assert!(clear_custom_key(d.clone(), 9, full, || Err("locked".into())).is_err());
        clear_custom_key(d, 9, save, || {
            deleted.set(true);
            Ok(())
        })
        .unwrap();
        let d = saved.take().expect("saved");
        assert!(d.cloud.custom_cleanup.consent_ok() && d.cloud.custom_cleanup.stt_consent_ok());
        // Nothing to say yes to: nothing saved.
        clear_custom_key(d, 10, full, || Ok(())).unwrap();
    }

    #[test]
    fn a_new_key_and_the_old_one_never_meet_the_others_address() {
        let (old_at, new_at) = ("https://old.example.lan", "http://10.0.0.5:4000");
        for full in [false, true] {
            let mut d = dev();
            bind_custom_key(&mut d, old_at, 7).unwrap();
            let on_disk = std::cell::RefCell::new((d.clone(), "old"));
            let check = || {
                let (d, key) = &*on_disk.borrow();
                let elsewhere = if *key == "old" { new_at } else { old_at };
                let cc = &d.cloud.custom_cleanup;
                assert!(!cc.saved_key_allowed_for(elsewhere), "{key}: {cc:?}");
            };
            let save = |d| {
                on_disk.borrow_mut().0 = d;
                check();
                Ok(())
            };
            let store = |at: &str| {
                assert_eq!(at, "http://10.0.0.5:4000/v1");
                if full {
                    return Err("the disk is full".into());
                }
                on_disk.borrow_mut().1 = "new";
                check();
                Ok(())
            };
            let r = save_custom_key(d, new_at, 8, save, store);
            assert_eq!(r.is_err(), full);
            // The key that is there works where it belongs.
            let at = if full { old_at } else { new_at };
            let cc = &on_disk.borrow().0.cloud.custom_cleanup;
            assert!(
                cc.saved_key_allowed_for(at) && cc.stt_consent_ok(),
                "{cc:?}"
            );
        }
    }

    #[test]
    fn custom_address_is_the_router_normaliser() {
        let v = custom_address("http://[2001:DB8::0:1]:4000/", "m-1");
        assert_eq!(v["url"], "http://[2001:db8::1]:4000/v1");
        assert_eq!(v["host"], "2001:db8::1");
        assert_eq!(v["model_ok"], true);
        let v = custom_address("http://x/v1?k=1", "two words");
        assert_eq!(v["error"], "bad_base_url");
        assert_eq!(v["model_ok"], false);
    }

    #[test]
    fn the_ai_server_is_saved_and_used_once_ready() {
        // Owner report (1.1.2): address typed, no model yet: saved, and the
        // router skips it until ready.
        let mut d = dev();
        on_own_ai(&mut d, Function::Cleanup);
        apply_custom_cleanup(&mut d, &custom("", "", false), 5).unwrap();
        assert!(!d.cleanup_cloud().cleanup_ready());
        apply_custom_cleanup(&mut d, &custom("http://10.0.0.5:4000", "", false), 5).unwrap();
        assert_eq!(d.cloud.custom_cleanup.base_url, "http://10.0.0.5:4000/v1");
        assert!(!d.cleanup_cloud().cleanup_ready());
        apply_custom_cleanup(
            &mut d,
            &custom("http://10.0.0.5:4000/v1", "gpt-4o-mini", false),
            5,
        )
        .unwrap();
        assert!(d.cleanup_cloud().cleanup_ready() && d.cleanup_cloud().cleanup_consent_ok());
        assert_eq!(
            d.cloud.provider,
            CloudProvider::OpenRouter,
            "legacy field untouched"
        );
    }

    #[test]
    fn custom_urls_are_normalised_and_checked() {
        let mut d = dev();
        for (typed, saved) in [
            ("  http://10.0.0.5:4000  ", "http://10.0.0.5:4000/v1"),
            ("https://llm.example.test/", "https://llm.example.test/v1"),
            (
                "https://llm.example.test/api/v1/",
                "https://llm.example.test/api/v1",
            ),
        ] {
            apply_custom_cleanup(&mut d, &custom(typed, "m", false), 5).unwrap();
            assert_eq!(d.cloud.custom_cleanup.base_url, saved, "{typed}");
        }
        for bad in [
            "ftp://llm.example.test",
            "llm.example.test:4000",
            "https://user:pw@llm.example.test",
            "https://llm.example.test/v1?x=1",
        ] {
            let e = apply_custom_cleanup(&mut d, &custom(bad, "m", false), 5);
            assert!(e.unwrap_err().starts_with("Base URL"), "{bad}");
        }
        assert_eq!(
            d.cloud.custom_cleanup.base_url,
            "https://llm.example.test/api/v1"
        );
        let mut f = custom("http://10.0.0.5:4000", "m", false);
        for t in [0, 799, 30_001] {
            f.timeout_ms = t;
            assert!(apply_custom_cleanup(&mut d, &f, 5).is_err(), "{t}");
        }
        f.timeout_ms = 30_000;
        apply_custom_cleanup(&mut d, &f, 5).unwrap();
        assert_eq!(d.cloud.custom_cleanup.timeout_ms, 30_000);
    }

    #[test]
    fn cleanup_timeouts_change_only_the_two_limits() {
        let mut d = dev();
        apply_custom_cleanup(&mut d, &custom("http://10.0.0.5:4000", "m", false), 5).unwrap();
        let before = d.clone();
        for (or, cu) in [(799, 4000), (8001, 4000), (2500, 799), (2500, 30_001)] {
            let f = CleanupTimeoutsForm {
                openrouter_ms: or,
                custom_ms: cu,
            };
            assert!(apply_cleanup_timeouts(&mut d, &f).is_err(), "{or} {cu}");
        }
        assert_eq!(d, before);
        let f = CleanupTimeoutsForm {
            openrouter_ms: 8000,
            custom_ms: 15_000,
        };
        apply_cleanup_timeouts(&mut d, &f).unwrap();
        let mut want = before;
        want.cloud.openrouter.cleanup.timeout_ms = 8000;
        want.cloud.custom_cleanup.timeout_ms = 15_000;
        assert_eq!(d, want);
    }

    #[test]
    fn custom_model_ids_are_free_text() {
        let mut d = dev();
        for id in ["gpt-4o", "Qwen/Qwen2.5-7B-Instruct", "ollama/llama3:8b"] {
            apply_custom_cleanup(&mut d, &custom("http://10.0.0.5:4000", id, false), 5).unwrap();
            assert_eq!(
                d.cloud.custom_cleanup.model, id,
                "case and punctuation kept"
            );
        }
        for bad in ["two words", "tab\there", &"x".repeat(257)] {
            assert!(
                apply_custom_cleanup(&mut d, &custom("http://10.0.0.5:4000", bad, false), 5)
                    .is_err()
            );
        }
    }

    #[test]
    fn own_server_consent_follows_the_typed_host() {
        // D121: no dialog; the typed address is the consent, bound to its
        // host (the saved key goes only there).
        let mut d = dev();
        apply_cleanup(&mut d, &cleanup(true, true), 10).unwrap();
        apply_custom_cleanup(&mut d, &custom("http://10.0.0.5:4000", "m", false), 20).unwrap();
        let cc = &d.cloud.custom_cleanup;
        assert_eq!(
            (cc.consent_host.as_str(), cc.consent_at_ms),
            ("10.0.0.5", 20)
        );
        assert!(
            d.cloud.openrouter.cleanup.consent_ok(),
            "OpenRouter's is kept"
        );
        // Same host, other port/path: the consent is not re-dated.
        apply_custom_cleanup(
            &mut d,
            &custom("http://10.0.0.5:8000/api/v1", "m", false),
            30,
        )
        .unwrap();
        assert_eq!(d.cloud.custom_cleanup.consent_at_ms, 20);
        // Another host: the consent moves with it.
        apply_custom_cleanup(&mut d, &custom("https://llm.example.test", "m", false), 40).unwrap();
        assert_eq!(d.cloud.custom_cleanup.consent_host, "llm.example.test");
        assert_eq!(
            d.cloud.openrouter.cleanup.consent_at_ms, 10,
            "custom consent never re-dates OpenRouter's"
        );
        // A file saved before D121 without consent loads as consented.
        let mut old = d.clone();
        old.cloud.custom_cleanup.consent_host.clear();
        old.cloud.custom_cleanup.consent_at_ms = 0;
        old.cloud.custom_cleanup.stt_consent_host.clear();
        let mut keyed = old.clone();
        assert!(imply_own_server_consent(&mut old.cloud, 50, false));
        let cc = &old.cloud.custom_cleanup;
        assert!(cc.consent_ok() && cc.stt_consent_ok());
        assert!(!imply_own_server_consent(&mut old.cloud, 60, false), "once");
        // With a key saved the address is no consent: the key is retyped.
        assert!(!imply_own_server_consent(&mut keyed.cloud, 50, true));
        assert!(!keyed.cloud.custom_cleanup.consent_ok());
    }

    #[test]
    fn the_openrouter_path_is_unchanged() {
        let mut d = dev();
        apply_custom_cleanup(&mut d, &custom("http://10.0.0.5:4000", "m", false), 5).unwrap();
        let e = apply_cleanup(&mut d, &cleanup(true, false), 10).unwrap_err();
        assert_eq!(
            e,
            "Accept sending text to OpenRouter before turning this on"
        );
        apply_cleanup(&mut d, &cleanup(true, true), 10).unwrap();
        let c = &d.cloud.openrouter.cleanup;
        assert_eq!(
            (c.consent_host.as_str(), c.consent_at_ms),
            (OPENROUTER_HOST, 10)
        );
        assert!(d.cleanup_on(CleanupRoute::Cloud));
        assert_eq!(
            d.cleanup_cloud().cleanup_model(),
            "meta-llama/llama-3.3-70b-instruct"
        );
    }

    #[test]
    fn the_custom_view_flags_plain_http_and_never_holds_the_key() {
        let mut d = dev();
        apply_custom_cleanup(&mut d, &custom("http://10.0.0.5:4000", "m", false), 5).unwrap();
        let v = custom_view(
            &d.cloud.custom_cleanup,
            KeyState {
                set: true,
                masked: "••••0001".into(),
            },
        );
        assert!(v.plain_http && v.consent);
        assert_eq!(v.host, "10.0.0.5");
        let j = serde_json::to_string(&v).unwrap();
        assert!(j.contains("••••0001") && !j.contains("sk-"));
        // Another host with the key saved: not consented (D121), so with
        // cleanup off it is saved and the view says so.
        d.set_cleanup_on(CleanupRoute::Cloud, false);
        apply_custom_cleanup(&mut d, &custom("https://llm.example.test", "m", true), 5).unwrap();
        let v = custom_view(&d.cloud.custom_cleanup, v.key);
        assert!(!v.plain_http && !v.consent);
    }
}
