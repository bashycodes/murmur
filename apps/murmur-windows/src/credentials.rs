//! The OpenRouter API key at rest (D18 §8.1 / D28, invariant C3).
//!
//! Keys live only in the OS secure store and in Rust memory: never in
//! `prefs.json`, Tauri events, logs or crash text. On Windows the store is
//! Credential Manager, one generic credential named
//! `murmur/cloud/openrouter` (D28: OpenRouter is the only cloud
//! provider; [`apply_migration`] moves / deletes the D18 per-provider
//! entries `murmur/cloud/<id>` once) (`CRED_PERSIST_LOCAL_MACHINE`: this
//! user on this PC, not roamed). Other hosts (the Linux test/CI build) use
//! [`MemoryStore`], the keyring stand-in the tests run against.
//!
//! The webview only ever sees [`KeyState`] (set / not set + `••••` and the
//! last 4 characters), never the key after it was entered.

use murmur_core::actions::VoiceActions;
use murmur_router::cloud::{custom_server_address, key_may_go, CustomCleanupConfig};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Credential Manager target name of a provider's key; a plugin secret's
/// id (`plugin/<VAR>`, [`plugin_secret_id`]) is `murmur/plugin/<VAR>`, a
/// webhook key's (D256) `murmur/plugin/webhook/<plugin id>`.
pub fn target_name(provider_id: &str) -> String {
    if provider_id.starts_with("plugin/") {
        return format!("murmur/{provider_id}");
    }
    format!("murmur/cloud/{provider_id}")
}

/// D197: the secrets a plugin template's script reads from an environment
/// variable, by template id. Their values live only in Credential Manager
/// (one per variable, shared by the plugins of that template), never in
/// the plugin JSON or the plugins file.
const PLUGIN_SECRETS: &[(&str, &str)] = &[("ticktick", "TICKTICK_TOKEN")];

/// The secret variables of `template`'s script.
pub fn template_secrets(template: &str) -> impl Iterator<Item = &'static str> + '_ {
    PLUGIN_SECRETS
        .iter()
        .filter(move |(t, _)| *t == template)
        .map(|(_, v)| *v)
}

/// `name` is a plugin secret variable (the page may only touch those).
pub fn is_plugin_secret(name: &str) -> bool {
    PLUGIN_SECRETS.iter().any(|(_, v)| *v == name)
}

/// The store id of plugin secret `name`.
pub fn plugin_secret_id(name: &str) -> String {
    format!("plugin/{name}")
}

/// Saved plugin secret `name`, or `None`.
pub fn plugin_secret(store: &dyn CredentialStore, name: &str) -> Option<String> {
    let v = store.get(&plugin_secret_id(name)).ok().flatten()?;
    (!v.is_empty()).then_some(v)
}

/// What the page may know about plugin secret `name`; unknown names refused.
pub fn plugin_secret_state(store: &dyn CredentialStore, name: &str) -> Result<KeyState, String> {
    if !is_plugin_secret(name) {
        return Err("unknown plugin secret".into());
    }
    Ok(key_state(store, &plugin_secret_id(name)))
}

/// Save plugin secret `name` (`""` or blanks = delete it, so its variable
/// applies again); unknown names refused.
pub fn set_plugin_secret(
    store: &dyn CredentialStore,
    name: &str,
    value: &str,
) -> Result<KeyState, String> {
    if !is_plugin_secret(name) {
        return Err("unknown plugin secret".into());
    }
    let id = plugin_secret_id(name);
    if value.trim().is_empty() {
        store.delete(&id)?;
    } else {
        let v = normalize_key(value).map_err(|e| e.replace("API key", "Token"))?;
        store.set(&id, &v)?;
    }
    Ok(key_state(store, &id))
}

/// Every saved plugin secret (for the debug log's scrub list).
pub fn plugin_secrets(store: &dyn CredentialStore) -> Vec<String> {
    PLUGIN_SECRETS
        .iter()
        .filter_map(|(_, v)| plugin_secret(store, v))
        .collect()
}

/// D256: the store id of the key plugin `id`'s webhook sends in a header.
fn webhook_key_id(id: &str) -> String {
    format!("plugin/webhook/{id}")
}

/// Plugin `id`'s webhook key and the address it was entered for (D228).
pub fn webhook_key(store: &dyn CredentialStore, id: &str) -> Option<(String, String)> {
    let k = decode(&store.get(&webhook_key_id(id)).ok().flatten()?);
    Some((k.key, k.bound?.0))
}

/// What the page may know about plugin `id`'s key: set only for `url`.
pub fn webhook_key_state(store: &dyn CredentialStore, id: &str, url: &str) -> KeyState {
    let key = webhook_key(store, id).filter(|(_, at)| at == url.trim());
    let masked = key.map(|(k, _)| mask(&k)).unwrap_or_default();
    KeyState {
        set: !masked.is_empty(),
        masked,
    }
}

/// Save plugin `id`'s webhook key for the address `url`, in one value.
pub fn set_webhook_key(
    store: &dyn CredentialStore,
    id: &str,
    url: &str,
    key: &str,
) -> Result<KeyState, String> {
    crate::webhook::check_url_with_key(url, "key")?;
    let key = crate::webhook::clean_key(key)?;
    let bound = (url.trim().to_string(), "webhook".to_string());
    store.set(&webhook_key_id(id), &encode(&key, &bound))?;
    Ok(webhook_key_state(store, id, url))
}

/// The names of the plugins whose webhook has no key for its address, off
/// ones too.
pub fn missing_webhook_keys(store: &dyn CredentialStore, va: &VoiceActions) -> Vec<String> {
    let needs = |a: &&murmur_core::actions::Action| {
        a.webhook_key()
            .is_some_and(|(url, _)| !webhook_key_state(store, &a.id, url).set)
    };
    let missing = va.items.iter().filter(needs);
    missing.map(|a| a.name.trim().to_string()).collect()
}

/// A key typed in the plugin editor and not saved, for its Test run; `Debug`
/// doesn't show it.
#[derive(Clone, PartialEq, Eq)]
pub struct TypedKey(pub String);

impl std::fmt::Debug for TypedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TypedKey")
    }
}

/// After a save: a plugin that is gone or sends no key any more loses its key.
pub fn forget_webhook_keys(store: &dyn CredentialStore, old: &VoiceActions, new: &VoiceActions) {
    let keeps = |id: &str| {
        let now = new.items.iter().find(|a| a.id == id);
        now.is_some_and(|a| a.webhook_key().is_some())
    };
    for a in old.items.iter().filter(|a| a.webhook_key().is_some()) {
        if !keeps(&a.id) {
            let _ = store.delete(&webhook_key_id(&a.id));
        }
    }
}

/// Secure storage for provider keys, keyed by provider id.
pub trait CredentialStore: Send + Sync {
    /// The stored key, `None` when there is none.
    fn get(&self, provider_id: &str) -> Result<Option<String>, String>;
    fn set(&self, provider_id: &str, key: &str) -> Result<(), String>;
    /// Removing a key that does not exist is not an error.
    fn delete(&self, provider_id: &str) -> Result<(), String>;
}

/// In-memory store: the Linux stand-in for Credential Manager (tests, CI).
/// Keyed by [`target_name`] so it mirrors what Windows stores.
#[derive(Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<String, String>>,
}

impl MemoryStore {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Target names currently stored (tests).
    pub fn targets(&self) -> Vec<String> {
        let mut v: Vec<String> = self.map.lock().unwrap().keys().cloned().collect();
        v.sort();
        v
    }
}

impl CredentialStore for MemoryStore {
    fn get(&self, provider_id: &str) -> Result<Option<String>, String> {
        Ok(self
            .map
            .lock()
            .unwrap()
            .get(&target_name(provider_id))
            .cloned())
    }
    fn set(&self, provider_id: &str, key: &str) -> Result<(), String> {
        self.map
            .lock()
            .unwrap()
            .insert(target_name(provider_id), key.to_string());
        Ok(())
    }
    fn delete(&self, provider_id: &str) -> Result<(), String> {
        self.map.lock().unwrap().remove(&target_name(provider_id));
        Ok(())
    }
}

/// The store the app uses: Credential Manager on Windows, memory elsewhere.
pub fn system_store() -> Arc<dyn CredentialStore> {
    #[cfg(windows)]
    {
        Arc::new(win::WindowsCredentialStore)
    }
    #[cfg(not(windows))]
    {
        MemoryStore::new()
    }
}

/// What the Developer page may know about a key.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct KeyState {
    pub set: bool,
    /// `••••` + last 4 characters (`""` when not set). Keys of 8 characters
    /// or fewer show only the dots.
    pub masked: String,
}

pub fn mask(key: &str) -> String {
    let n = key.chars().count();
    if n == 0 {
        return String::new();
    }
    if n <= 8 {
        return "••••".into();
    }
    let tail: String = key.chars().skip(n - 4).collect();
    format!("••••{tail}")
}

pub fn key_state(store: &dyn CredentialStore, provider_id: &str) -> KeyState {
    match store.get(provider_id) {
        Ok(Some(raw)) if !decode(&raw).key.is_empty() => KeyState {
            set: true,
            masked: mask(&decode(&raw).key),
        },
        _ => KeyState {
            set: false,
            masked: String::new(),
        },
    }
}

/// A key as typed/pasted: trimmed; must be one line of printable ASCII
/// (every provider issues such keys; this also keeps CR/LF out of headers).
pub fn normalize_key(raw: &str) -> Result<String, String> {
    let k = raw.trim();
    if k.is_empty() {
        return Err("Enter an API key".into());
    }
    if !k.bytes().all(|b| (0x21..0x7f).contains(&b)) {
        return Err("API key must be one line without spaces".into());
    }
    if k.len() > 512 {
        return Err("API key is too long".into());
    }
    Ok(k.to_string())
}

// ------------------------------------------------ host + adapter binding

/// The id of the one OpenRouter key (D28): Credential Manager
/// `murmur/cloud/openrouter`.
pub const OPENROUTER: &str = murmur_router::cloud::OPENROUTER_ID;

/// A stored key and the endpoint it was saved for: the host
/// and adapter. D28: the only binding is `(openrouter.ai, openrouter)`;
/// a key bound to anything else is never handed out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredKey {
    pub key: String,
    /// `(host, adapter)`; `None` = a key stored before bindings existed.
    pub bound: Option<(String, String)>,
}

const BOUND_V1: &str = "murmur-bound-v1\n";

/// The binding of the OpenRouter key.
pub fn openrouter_binding() -> (String, String) {
    (
        murmur_router::cloud::OPENROUTER_HOST.to_string(),
        "openrouter".to_string(),
    )
}

/// Credential blob: `murmur-bound-v1\n<host>\n<adapter>\n<key>`.
pub fn encode(key: &str, bound: &(String, String)) -> String {
    format!("{BOUND_V1}{}\n{}\n{key}", bound.0, bound.1)
}

pub fn decode(raw: &str) -> StoredKey {
    if let Some(rest) = raw.strip_prefix(BOUND_V1) {
        let mut it = rest.splitn(3, '\n');
        if let (Some(h), Some(a), Some(k)) = (it.next(), it.next(), it.next()) {
            return StoredKey {
                key: k.to_string(),
                bound: Some((h.to_string(), a.to_string())),
            };
        }
    }
    StoredKey {
        key: raw.to_string(),
        bound: None,
    }
}

/// Save the OpenRouter key (bound to openrouter.ai + the openrouter adapter).
pub fn store_openrouter_key(store: &dyn CredentialStore, key: &str) -> Result<(), String> {
    store.set(OPENROUTER, &encode(key, &openrouter_binding()))
}

/// The OpenRouter key to hand the router, or `None`. A legacy (unbound)
/// key under `openrouter` is bound on the way; a key bound to any other
/// host or adapter is deleted (never sent to openrouter.ai).
pub fn openrouter_key(store: &dyn CredentialStore) -> Option<String> {
    let raw = store.get(OPENROUTER).ok().flatten()?;
    let sk = decode(&raw);
    if sk.key.is_empty() {
        return None;
    }
    match &sk.bound {
        Some(b) if *b == openrouter_binding() => Some(sk.key),
        Some(_) => {
            let _ = store.delete(OPENROUTER);
            None
        }
        None => {
            let _ = store_openrouter_key(store, &sk.key);
            Some(sk.key)
        }
    }
}

/// D52: the id of the optional key for the user's own OpenAI-compatible
/// cleanup server: Credential Manager `murmur/cloud/custom`. Stored with the
/// address it was saved for, and never sent to another server (D228). One
/// from before that has none: the router then calls only a server whose host
/// the user consented to.
pub const CUSTOM: &str = murmur_router::cloud::CUSTOM_CLEANUP_ID;

/// Save the custom cleanup server's key for the server at `base_url`.
pub fn store_custom_key(
    store: &dyn CredentialStore,
    key: &str,
    base_url: &str,
) -> Result<(), String> {
    store.set(CUSTOM, &encode(key, &(base_url.into(), CUSTOM.into())))
}

/// The custom cleanup server's key, or `None` (the key is optional: LiteLLM
/// without a master key, Ollama, vLLM), and the address it was saved for.
pub fn custom_key_and_address(store: &dyn CredentialStore) -> Option<(String, Option<String>)> {
    let sk = decode(&store.get(CUSTOM).ok().flatten()?);
    (!sk.key.is_empty()).then(|| (sk.key, sk.bound.map(|b| b.0)))
}

/// [`custom_key_and_address`]'s key.
pub fn custom_key(store: &dyn CredentialStore) -> Option<String> {
    custom_key_and_address(store).map(|k| k.0)
}

/// [`custom_key`] for a call to `url` (D228), by the router's rule: the address
/// it was saved for decides. One saved before that has none and goes only where
/// `cfg`'s consent still holds with `url` as its address.
pub fn custom_key_to(
    store: &dyn CredentialStore,
    cfg: &CustomCleanupConfig,
    url: &str,
) -> Option<String> {
    let (key, saved_for) = custom_key_and_address(store)?;
    let goes = match saved_for {
        Some(from) => key_may_go(&from, url),
        None => custom_server_address(url).is_ok_and(|a| {
            let mut cfg = cfg.clone();
            cfg.move_to(a);
            cfg.saved_key_allowed_for(url)
        }),
    };
    goes.then_some(key)
}

/// D52: the key the settings page's "Load models" and "Test connection" send
/// to `base_url`: a key typed into the field (it goes where the user points
/// it), else the saved one if it may go there ([`custom_key_to`]).
pub fn custom_key_for(
    typed: Option<&str>,
    store: &dyn CredentialStore,
    cfg: &CustomCleanupConfig,
    base_url: &str,
) -> Result<Option<String>, String> {
    match typed.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => normalize_key(k).map(Some),
        None => Ok(custom_key_to(store, cfg, base_url)),
    }
}

/// A key is saved, but not for `base_url`: the page must ask for that server's
/// key or say so, never call it without the key it expects.
pub fn saved_custom_key_withheld(
    store: &dyn CredentialStore,
    cfg: &CustomCleanupConfig,
    base_url: &str,
) -> bool {
    custom_key(store).is_some() && custom_key_to(store, cfg, base_url).is_none()
}

/// What a D28 migration did to the key store.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyMigration {
    /// The kept OpenRouter key moved from this id to `openrouter`.
    pub moved_from: Option<String>,
    /// Ids whose key was deleted (other providers; a kept entry's key that
    /// was bound to another host).
    pub deleted: Vec<String>,
    /// Store errors (ids only, never a key).
    pub errors: Vec<String>,
}

/// Apply `RouterConfig::migrate_d28`'s report to Credential Manager: move
/// `murmur/cloud/<key_from>` to `murmur/cloud/openrouter` (only if
/// that key was saved for openrouter.ai: bound to it, or a legacy unbound
/// key of an entry whose base URL was openrouter.ai, `legacy_host`), and
/// delete every `delete_keys` entry. Idempotent.
pub fn apply_migration(
    store: &dyn CredentialStore,
    report: &murmur_router::MigrationReport,
    legacy_host: &dyn Fn(&str) -> Option<String>,
) -> KeyMigration {
    let mut out = KeyMigration::default();
    let del = |id: &str, out: &mut KeyMigration| match store.delete(id) {
        Ok(()) => out.deleted.push(id.to_string()),
        Err(_) => out.errors.push(id.to_string()),
    };
    if let Some(from) = report.key_from.as_deref().filter(|f| *f != OPENROUTER) {
        match store.get(from) {
            Ok(Some(raw)) => {
                let sk = decode(&raw);
                let for_openrouter = match &sk.bound {
                    Some(b) => *b == openrouter_binding(),
                    None => {
                        legacy_host(from).as_deref() == Some(murmur_router::cloud::OPENROUTER_HOST)
                    }
                };
                if for_openrouter && !sk.key.is_empty() {
                    if store_openrouter_key(store, &sk.key).is_ok() {
                        out.moved_from = Some(from.to_string());
                        del(from, &mut out);
                        out.deleted.retain(|d| d != from);
                    } else {
                        out.errors.push(from.to_string());
                    }
                } else {
                    del(from, &mut out);
                }
            }
            Ok(None) => {}
            Err(_) => out.errors.push(from.to_string()),
        }
    }
    for id in &report.delete_keys {
        if id != OPENROUTER {
            del(id, &mut out);
        }
    }
    out
}

#[cfg(windows)]
mod win {
    use super::{target_name, CredentialStore};
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_FLAGS,
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    pub struct WindowsCredentialStore;

    fn not_found(e: &windows::core::Error) -> bool {
        e.code() == ERROR_NOT_FOUND.to_hresult()
    }

    impl CredentialStore for WindowsCredentialStore {
        fn get(&self, provider_id: &str) -> Result<Option<String>, String> {
            let target = HSTRING::from(target_name(provider_id));
            let mut p: *mut CREDENTIALW = std::ptr::null_mut();
            unsafe {
                if let Err(e) = CredReadW(&target, CRED_TYPE_GENERIC, 0, &mut p) {
                    return if not_found(&e) {
                        Ok(None)
                    } else {
                        Err(format!("Credential Manager read failed ({})", e.code()))
                    };
                }
                let c = &*p;
                let blob =
                    std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
                        .to_vec();
                CredFree(p as *const _);
                String::from_utf8(blob)
                    .map(Some)
                    .map_err(|_| "stored key is not UTF-8".to_string())
            }
        }

        fn set(&self, provider_id: &str, key: &str) -> Result<(), String> {
            let mut target: Vec<u16> = target_name(provider_id)
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let mut user: Vec<u16> = "murmur".encode_utf16().chain(Some(0)).collect();
            let mut blob = key.as_bytes().to_vec();
            let cred = CREDENTIALW {
                Flags: CRED_FLAGS(0),
                Type: CRED_TYPE_GENERIC,
                TargetName: PWSTR(target.as_mut_ptr()),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                UserName: PWSTR(user.as_mut_ptr()),
                ..Default::default()
            };
            let r = unsafe { CredWriteW(&cred, 0) };
            // Wipe our copy of the key bytes.
            for b in blob.iter_mut() {
                unsafe { std::ptr::write_volatile(b, 0) };
            }
            r.map_err(|e| format!("Credential Manager write failed ({})", e.code()))
        }

        fn delete(&self, provider_id: &str) -> Result<(), String> {
            let target = HSTRING::from(target_name(provider_id));
            match unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, 0) } {
                Ok(()) => Ok(()),
                Err(e) if not_found(&e) => Ok(()),
                Err(e) => Err(format!("Credential Manager delete failed ({})", e.code())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_secrets_have_their_own_target_and_template() {
        let s = MemoryStore::new();
        assert_eq!(plugin_secret(&*s, "TICKTICK_TOKEN"), None);
        s.set(&plugin_secret_id("TICKTICK_TOKEN"), "tok_synthetic")
            .unwrap();
        assert_eq!(s.targets(), vec!["murmur/plugin/TICKTICK_TOKEN"]);
        assert_eq!(
            plugin_secret(&*s, "TICKTICK_TOKEN").as_deref(),
            Some("tok_synthetic")
        );
        assert_eq!(plugin_secrets(&*s), vec!["tok_synthetic"]);
        assert_eq!(
            template_secrets("ticktick").collect::<Vec<_>>(),
            ["TICKTICK_TOKEN"]
        );
        assert_eq!(template_secrets("notes").count(), 0);
        assert!(is_plugin_secret("TICKTICK_TOKEN") && !is_plugin_secret("PATH"));
    }

    fn hook(id: &str, key_header: &str) -> VoiceActions {
        serde_json::from_value(serde_json::json!({"items": [{
            "id": id, "name": "Hook", "trigger": {"kind": "hold"}, "entry": ["s"],
            "steps": [{"id": "s", "kind": "webhook", "url": "https://hooks.example.com/in", "key_header": key_header}],
        }]}))
        .unwrap()
    }

    #[test]
    fn a_webhook_key_stays_with_its_address_and_goes_with_its_plugin() {
        let s = MemoryStore::new();
        let url = "https://hooks.example.com/in";
        let k = set_webhook_key(&*s, "va_1", &format!(" {url} "), " s3cret-k3y-9876 ").unwrap();
        assert_eq!(k.masked, "••••9876");
        assert_eq!(s.targets(), ["murmur/plugin/webhook/va_1"]);
        assert_eq!(
            webhook_key(&*s, "va_1"),
            Some(("s3cret-k3y-9876".into(), url.into()))
        );
        assert!(webhook_key_state(&*s, "va_1", url).set);
        assert!(!webhook_key_state(&*s, "va_1", "https://hooks.example.com/other").set);
        assert!(set_webhook_key(&*s, "va_1", "http://hooks.example.com/in", "k").is_err());
        assert!(set_webhook_key(&*s, "va_1", url, "two\nlines").is_err());

        let with = hook("va_1", "X-Api-Key");
        forget_webhook_keys(&*s, &with, &with);
        assert!(webhook_key(&*s, "va_1").is_some());
        forget_webhook_keys(&*s, &with, &hook("va_1", ""));
        assert_eq!(webhook_key(&*s, "va_1"), None);
        set_webhook_key(&*s, "va_1", url, "s3cret-k3y-9876").unwrap();
        forget_webhook_keys(&*s, &with, &hook("va_2", "X-Api-Key"));
        assert!(s.targets().is_empty());
    }

    #[test]
    fn set_plugin_secret_refuses_unknown_names_and_empty_deletes() {
        let s = MemoryStore::new();
        assert!(set_plugin_secret(&*s, "PATH", "x").is_err());
        assert!(plugin_secret_state(&*s, "OPENROUTER").is_err());
        assert!(s.targets().is_empty());
        let k = set_plugin_secret(&*s, "TICKTICK_TOKEN", " tok_synthetic_1234 ").unwrap();
        assert!(k.set && k.masked == "••••1234");
        assert!(set_plugin_secret(&*s, "TICKTICK_TOKEN", "two words").is_err());
        let k = set_plugin_secret(&*s, "TICKTICK_TOKEN", "  ").unwrap();
        assert!(!k.set && plugin_secret(&*s, "TICKTICK_TOKEN").is_none());
        assert!(s.targets().is_empty());
    }

    #[test]
    fn memory_store_is_a_keyring_stand_in() {
        let s = MemoryStore::new();
        assert_eq!(s.get("legacy-1").unwrap(), None);
        s.set("legacy-1", "sk-0123456789abcdef").unwrap();
        assert_eq!(
            s.get("legacy-1").unwrap().as_deref(),
            Some("sk-0123456789abcdef")
        );
        assert_eq!(s.targets(), vec!["murmur/cloud/legacy-1".to_string()]);
        s.set("legacy-1", "sk-other-key-000000").unwrap();
        assert_eq!(
            s.get("legacy-1").unwrap().as_deref(),
            Some("sk-other-key-000000")
        );
        s.delete("legacy-1").unwrap();
        s.delete("legacy-1").unwrap(); // idempotent
        assert_eq!(s.get("legacy-1").unwrap(), None);
        assert!(s.targets().is_empty());
    }

    #[test]
    fn masking_shows_at_most_the_last_four() {
        assert_eq!(mask(""), "");
        assert_eq!(mask("short"), "••••");
        assert_eq!(mask("sk-or-v1-0123456789abcdef"), "••••cdef");
        let s = MemoryStore::new();
        assert_eq!(key_state(&*s, "x").masked, "");
        s.set("x", "sk-LEAKCHECK-0123456789").unwrap();
        let ks = key_state(&*s, "x");
        assert!(ks.set);
        assert!(!ks.masked.contains("LEAKCHECK"));
    }

    #[test]
    fn keys_are_one_printable_line() {
        assert_eq!(normalize_key("  sk-abc \n").unwrap(), "sk-abc");
        assert!(normalize_key("").is_err());
        assert!(normalize_key("sk abc").is_err());
        assert!(normalize_key("sk-a\r\nX-Evil: 1").is_err());
        assert!(normalize_key("ключ").is_err());
    }

    #[test]
    fn the_custom_key_is_its_own_optional_entry() {
        let s = MemoryStore::new();
        assert_eq!(custom_key(&*s), None);
        store_openrouter_key(&*s, "sk-or-v1-abcdefgh1234").unwrap();
        assert_eq!(custom_key(&*s), None, "the OpenRouter key is not it");
        store_custom_key(
            &*s,
            "sk-litellm-LEAKCHECK-0001",
            "https://ai.example.lan/v1",
        )
        .unwrap();
        assert_eq!(
            custom_key(&*s).as_deref(),
            Some("sk-litellm-LEAKCHECK-0001")
        );
        let cfg = consented("https://ai.example.lan/v1");
        assert!(custom_key_to(&*s, &cfg, "https://ai.example.lan:8443").is_some());
        assert_eq!(custom_key_to(&*s, &cfg, "https://old.example.lan"), None);
        assert!(s.targets().contains(&"murmur/cloud/custom".to_string()));
        assert_eq!(key_state(&*s, CUSTOM).masked, "••••0001");
        assert_eq!(
            openrouter_key(&*s).as_deref(),
            Some("sk-or-v1-abcdefgh1234")
        );
        s.delete(CUSTOM).unwrap();
        assert_eq!(custom_key(&*s), None);
        assert!(!key_state(&*s, CUSTOM).set);
    }

    #[test]
    fn the_openrouter_key_is_bound_to_openrouter_ai() {
        let s = MemoryStore::new();
        store_openrouter_key(&*s, "sk-or-v1-abcdefgh1234").unwrap();
        let raw = s.get(OPENROUTER).unwrap().unwrap();
        assert_eq!(
            decode(&raw),
            StoredKey {
                key: "sk-or-v1-abcdefgh1234".into(),
                bound: Some(("openrouter.ai".into(), "openrouter".into()))
            }
        );
        assert_eq!(s.targets(), vec!["murmur/cloud/openrouter".to_string()]);
        assert_eq!(key_state(&*s, OPENROUTER).masked, "••••1234");
        assert_eq!(
            openrouter_key(&*s).as_deref(),
            Some("sk-or-v1-abcdefgh1234")
        );
    }

    #[test]
    fn a_key_bound_elsewhere_is_never_handed_out() {
        let s = MemoryStore::new();
        s.set(
            OPENROUTER,
            &encode(
                "sk-abcdefgh1234",
                &("stt.example.net".into(), "openai_compat".into()),
            ),
        )
        .unwrap();
        assert_eq!(openrouter_key(&*s), None);
        assert_eq!(s.get(OPENROUTER).unwrap(), None, "and deleted");
    }

    #[test]
    fn a_legacy_unbound_key_is_bound_on_first_use() {
        let s = MemoryStore::new();
        s.set(OPENROUTER, "sk-or-legacy12345").unwrap();
        assert_eq!(openrouter_key(&*s).as_deref(), Some("sk-or-legacy12345"));
        assert!(decode(&s.get(OPENROUTER).unwrap().unwrap()).bound.is_some());
    }

    fn report(from: Option<&str>, delete: &[&str]) -> murmur_router::MigrationReport {
        murmur_router::MigrationReport {
            migrated: true,
            key_from: from.map(str::to_string),
            key_to: from.map(|_| OPENROUTER.to_string()),
            delete_keys: delete.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn migration_moves_the_openrouter_key_and_deletes_the_rest() {
        let s = MemoryStore::new();
        s.set(
            "openrouter-1",
            &encode(
                "sk-or-v1-LEAKCHECK-0001",
                &("openrouter.ai".into(), "openrouter".into()),
            ),
        )
        .unwrap();
        s.set(
            "legacy-1",
            &encode(
                "sk-LEAKCHECK-0002",
                &("stt.example.net".into(), "openai_compat".into()),
            ),
        )
        .unwrap();
        let m = apply_migration(&*s, &report(Some("openrouter-1"), &["legacy-1"]), &|_| None);
        assert_eq!(m.moved_from.as_deref(), Some("openrouter-1"));
        assert_eq!(m.deleted, vec!["legacy-1".to_string()]);
        assert_eq!(s.targets(), vec!["murmur/cloud/openrouter".to_string()]);
        assert_eq!(
            openrouter_key(&*s).as_deref(),
            Some("sk-or-v1-LEAKCHECK-0001")
        );
        // Idempotent: a second run changes nothing.
        let again = apply_migration(&*s, &report(Some("openrouter-1"), &["legacy-1"]), &|_| None);
        assert_eq!(again.moved_from, None);
        assert_eq!(
            openrouter_key(&*s).as_deref(),
            Some("sk-or-v1-LEAKCHECK-0001")
        );
    }

    #[test]
    fn migration_never_moves_a_key_saved_for_another_host() {
        // An openrouter-adapter entry whose base URL was edited to another
        // host: its key belongs to that host, not to openrouter.ai.
        let s = MemoryStore::new();
        s.set(
            "openrouter-1",
            &encode(
                "sk-LEAKCHECK-other",
                &("or.example.net".into(), "openrouter".into()),
            ),
        )
        .unwrap();
        let m = apply_migration(&*s, &report(Some("openrouter-1"), &[]), &|_| None);
        assert_eq!(m.moved_from, None);
        assert!(s.targets().is_empty(), "{:?}", s.targets());
        // A legacy unbound key moves only if its entry pointed at openrouter.ai.
        s.set("openrouter-2", "sk-or-legacy-0003").unwrap();
        let host = |id: &str| (id == "openrouter-2").then(|| "openrouter.ai".to_string());
        let m = apply_migration(&*s, &report(Some("openrouter-2"), &[]), &host);
        assert_eq!(m.moved_from.as_deref(), Some("openrouter-2"));
        assert_eq!(openrouter_key(&*s).as_deref(), Some("sk-or-legacy-0003"));
        s.set("openrouter-3", "sk-legacy-elsewhere").unwrap();
        let m = apply_migration(&*s, &report(Some("openrouter-3"), &[]), &|_| None);
        assert_eq!(m.moved_from, None);
        assert_eq!(s.get("openrouter-3").unwrap(), None);
    }

    /// The settings with `url` as the AI server and the yes for it.
    fn consented(url: &str) -> CustomCleanupConfig {
        let a = custom_server_address(url).unwrap();
        CustomCleanupConfig {
            base_url: a.url,
            consent_host: a.host,
            consent_at_ms: 1,
            ..Default::default()
        }
    }

    /// A key from before D228 has no address of its own.
    #[test]
    fn an_old_custom_key_goes_to_the_consented_host_only() {
        let s = MemoryStore::new();
        s.set(CUSTOM, "sk-saved-LEAKCHECK").unwrap();
        let cfg = consented("http://10.0.0.5:4000");
        let pick = |typed: Option<&str>, url: &str| custom_key_for(typed, &*s, &cfg, url);
        // A typed key wins and goes wherever the user points it.
        assert_eq!(
            pick(Some(" sk-typed "), "http://elsewhere.example").unwrap(),
            Some("sk-typed".into())
        );
        // The saved key: consented host only.
        assert_eq!(
            pick(None, "http://10.0.0.5:4000/v1").unwrap(),
            Some("sk-saved-LEAKCHECK".into())
        );
        assert_eq!(
            pick(Some("  "), "http://10.0.0.5:9000").unwrap().as_deref(),
            Some("sk-saved-LEAKCHECK")
        );
        assert_eq!(pick(None, "http://attacker.example:4000").unwrap(), None);
        assert_eq!(pick(None, "http://10.0.0.6:4000").unwrap(), None);
        assert_eq!(pick(None, "not a url").unwrap(), None);
        let unconsented = CustomCleanupConfig {
            consent_at_ms: 0,
            ..cfg.clone()
        };
        assert_eq!(
            custom_key_for(None, &*s, &unconsented, "http://10.0.0.5:4000").unwrap(),
            None
        );
        assert!(pick(Some("two words"), "http://10.0.0.5:4000").is_err());
    }

    /// D222, D228: `https://` changed to `http://` is another server, and the
    /// page is told, not left with a call without the key.
    #[test]
    fn a_saved_custom_key_is_withheld_from_its_host_without_https() {
        let (tls, plain) = ("https://ai.example.lan/v1", "http://ai.example.lan/v1");
        for bound in [true, false] {
            let s = MemoryStore::new();
            let save = |at: &str| match bound {
                true => store_custom_key(&*s, "sk-saved-LEAKCHECK", at),
                false => s.set(CUSTOM, "sk-saved-LEAKCHECK"),
            };
            assert!(!saved_custom_key_withheld(&*s, &consented(tls), plain));
            save(tls).unwrap();
            assert_eq!(custom_key_to(&*s, &consented(tls), plain), None);
            assert!(saved_custom_key_withheld(&*s, &consented(tls), plain));
            // The other way nothing is typed.
            save(plain).unwrap();
            assert!(custom_key_to(&*s, &consented(plain), tls).is_some());
            assert!(!saved_custom_key_withheld(&*s, &consented(plain), tls));
        }
    }
}
