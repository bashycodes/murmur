//! Config, keys, cloud usage and capabilities.

use super::*;

impl Router {
    /// Takes effect at the next `start_session`, except: the
    /// live session's fallback hops that the new config no longer allows
    /// are dropped, and a live cloud session that is no longer allowed
    /// switches to the next allowed route at once. A changed server config
    /// drops the cached remote backend and resets the circuit; changed STT
    /// settings do the same for the cloud route, changed cleanup settings
    /// for the cleanup circuit.
    ///
    /// D28: a schema-1 cloud config is migrated in memory first
    /// (`RouterConfig::migrate_d28`; the shell should persist its own
    /// migrated copy and move/delete keys, see `nativeMigrateCloud`), so a
    /// removed provider is never used.
    pub fn update_config(&self, cfg: RouterConfig) {
        let mut cfg = cfg;
        let rep = cfg.migrate_d28();
        let mut st = self.state.lk();
        self.note_migration(&mut st, &rep);
        if st.cfg.server != cfg.server {
            st.remote = None;
            st.circuit = Circuit::new(false);
            st.health = None;
            st.contact = None;
            self.server_clean.reset_circuit();
        }
        if stt_view(&st.cfg) != stt_view(&cfg) {
            st.cloud = None;
            st.cloud_circuit = Circuit::new(true);
        }
        st.cfg = cfg;
        self.refresh_cleanup(&mut st);
        drop(st);
        self.recheck_active();
    }

    pub(super) fn note_migration(&self, st: &mut State, rep: &MigrationReport) {
        if !rep.migrated {
            return;
        }
        if let Some(from) = &rep.key_from {
            if !st.key_aliases.contains(from) {
                st.key_aliases.push(from.clone());
            }
        }
        if rep.notice.is_some() {
            st.notice = rep.notice.clone();
        }
        st.cloud_usage.lk().migrate_d28(rep);
        st.migration = Some(rep.clone());
    }

    /// Set (or with `None` forget) the OpenRouter API key. Keys only ever
    /// enter the router here: never through config JSON, and nothing the
    /// router returns contains them. A changed key resets both cloud
    /// circuits (auth/quota failures are retried). D28: `provider_id` must
    /// be `"openrouter"` (or the legacy id of the migrated OpenRouter
    /// entry); any other id is ignored, so a removed provider's key never
    /// enters the router. The key is only ever sent to openrouter.ai.
    ///
    /// D52: `provider_id == "custom"` sets the optional key of the custom
    /// cleanup server instead; it is only ever sent to that server's host
    /// and never used for speech-to-text.
    pub fn set_cloud_key(&self, provider_id: &str, key: Option<SecretString>) {
        if provider_id == CUSTOM_CLEANUP_ID {
            return self.set_custom_key(key, None);
        }
        let mut st = self.state.lk();
        if provider_id != OPENROUTER_ID && !st.key_aliases.iter().any(|a| a == provider_id) {
            return;
        }
        let key = key.filter(|k| !k.is_empty());
        if st.cloud_key != key {
            st.cloud_key = key;
            st.cloud = None;
            st.cloud_circuit = Circuit::new(true);
        }
        self.refresh_cleanup(&mut st);
        drop(st);
        self.recheck_active();
    }

    /// [`Self::set_cloud_key`] for the custom server, with the address the key
    /// was saved for (D228): no other server gets it, whatever the settings
    /// say and whichever of the two changes first. `None` = the shell
    /// doesn't say, so the recorded consent alone decides (D121).
    pub fn set_custom_key(&self, key: Option<SecretString>, saved_for: Option<&str>) {
        let mut st = self.state.lk();
        let key = key.filter(|k| !k.is_empty());
        let from = saved_for.map(str::to_string);
        // D85: the proxy's key is its speech key too.
        let speech = st.cfg.speech_provider() == CloudProvider::LiteLlm;
        if (&st.custom_key, &st.custom_key_from) != (&key, &from) && speech {
            st.cloud = None;
            st.cloud_circuit = Circuit::new(true);
        }
        st.custom_key = key;
        st.custom_key_from = from;
        self.refresh_cleanup(&mut st);
        drop(st);
        if speech {
            self.recheck_active();
        }
    }

    /// Legacy (D18) form: the key of a schema-1 provider entry. D28: only an
    /// `adapter == "openrouter"` entry pointing at openrouter.ai sets the
    /// OpenRouter key; any other entry's key is ignored. Kept so shells
    /// migrate at their own pace; new code calls `set_cloud_key("openrouter", …)`.
    pub fn set_cloud_key_for(&self, p: &crate::CloudProviderConfig, key: Option<SecretString>) {
        let host = p.host();
        if p.adapter == "openrouter" && (host.is_empty() || host == crate::cloud::OPENROUTER_HOST) {
            self.set_cloud_key(OPENROUTER_ID, key);
        }
    }

    /// Run `f` with the OpenRouter key (or `None`), for murmur-cloud calls
    /// to openrouter.ai that are not dictations: the model catalogue's
    /// account filter and the key-info page (`nativeCloudKeyInfo`). The
    /// key is lent, never returned (D28).
    pub fn with_cloud_key<R>(&self, f: impl FnOnce(Option<&SecretString>) -> R) -> R {
        let key = self.state.lk().cloud_key.clone();
        f(key.as_ref().filter(|k| !k.is_empty()))
    }

    /// Run `f` with the custom cleanup server's saved key (D52), for calls
    /// to `base_url` that are not dictations (the settings page's model
    /// list, "Test connection", "Test cleanup"). The key is lent only when
    /// `base_url` is the server it was saved for (D228), or, when the shell
    /// didn't say, its host is the consented one
    /// ([`crate::cloud::CustomCleanupConfig::saved_key_allowed_for`]); else `f` gets
    /// `None`, so a URL typed into the page never receives it.
    pub fn with_custom_cleanup_key<R>(
        &self,
        base_url: &str,
        f: impl FnOnce(Option<&SecretString>) -> R,
    ) -> R {
        let key = {
            let st = self.state.lk();
            // The address the key was saved for says more than a consent.
            let allowed = st.custom_key_from.is_some()
                || st.cfg.cloud.custom_cleanup.saved_key_allowed_for(base_url);
            allowed.then(|| st.custom_key_for(base_url)).flatten()
        };
        f(key.as_ref())
    }

    /// Read aloud through the user's own AI server: its API root and the
    /// key to send, or `None` (the AI provider is not the own server, this
    /// build has no own-server support, no usable address, or a saved key
    /// bound to another host). D121 as for commands: no consent asked, the typed
    /// address is it, except that a saved key goes only to the host it was
    /// tested on. Never OpenRouter.
    pub fn own_server_speech(&self) -> Option<(String, Option<SecretString>)> {
        let st = self.state.lk();
        // A leftover address must not get the text while Read aloud runs
        // elsewhere (D200: its own engine; no choice = the D78 provider).
        let chosen = match st.cfg.functions.get(Function::ReadAloud) {
            Some(e) => e == Engine::OwnAi,
            None => st.cfg.cloud.provider == CloudProvider::LiteLlm,
        };
        if !chosen || self.custom_cleanup_factory.is_none() {
            return None;
        }
        let c = &st.cfg.cloud.custom_cleanup;
        let base = c.api_base().ok()?;
        if c.host().eq_ignore_ascii_case(crate::cloud::OPENROUTER_HOST) {
            return None;
        }
        if st.custom_key.is_none() {
            return Some((base, None));
        }
        let key = st.custom_key_for(&base).filter(|_| c.consent_ok())?;
        Some((base, Some(key)))
    }

    /// Whether a key is set for `provider_id` (`"openrouter"` or its
    /// migrated legacy id).
    pub fn has_cloud_key(&self, provider_id: &str) -> bool {
        let st = self.state.lk();
        if provider_id == CUSTOM_CLEANUP_ID {
            return st.custom_key.as_ref().is_some_and(|k| !k.is_empty());
        }
        (provider_id == OPENROUTER_ID || st.key_aliases.iter().any(|a| a == provider_id))
            && st.cloud_key.as_ref().is_some_and(|k| !k.is_empty())
    }

    /// This month's cloud counters (the shell persists them).
    pub fn cloud_usage(&self) -> CloudUsage {
        let st = self.state.lk();
        let mut u = st.cloud_usage.lk();
        u.roll(&month_of(now_unix_ms()));
        u.clone()
    }

    /// Restore persisted counters at startup; counters of another month are
    /// dropped.
    pub fn set_cloud_usage(&self, mut usage: CloudUsage) {
        usage.roll(&month_of(now_unix_ms()));
        let st = self.state.lk();
        // Counters persisted before D28 carry the old provider ids.
        if let Some(rep) = &st.migration {
            usage.migrate_d28(rep);
        }
        *st.cloud_usage.lk() = usage;
    }

    /// Developer "Reset counters".
    pub fn reset_cloud_usage(&self) {
        let st = self.state.lk();
        *st.cloud_usage.lk() = CloudUsage {
            month: month_of(now_unix_ms()),
            providers: Vec::new(),
        };
    }

    /// The shell (re)loaded (or unloaded) its local models. Also drops the
    /// cached cloud backend, which shares the local LLM cleaner, so the next
    /// cloud session is built with the current one.
    pub fn set_local(&self, local: Option<Arc<dyn Backend>>) {
        let mut st = self.state.lk();
        st.cloud = None;
        if local.is_some() {
            st.local_capable = true;
        }
        st.local = local;
        self.refresh_cleanup(&mut st);
    }

    /// D137: the Read aloud voices the configured server offers, the
    /// default first: from the warm connection's last hello, else the last
    /// successful probe of that server; empty = none known (no server, not
    /// reached yet, or no voice model).
    pub fn server_tts_voices(&self) -> ServerVoices {
        let (backend, probed) = {
            let st = self.state.lk();
            if !st.cfg.server.is_configured() {
                return ServerVoices::default();
            }
            let addr = st.cfg.server.addr();
            let backend = st
                .remote
                .as_ref()
                .filter(|(c, _, _)| *c == st.cfg.server)
                .map(|(_, _, b)| b.clone());
            let probed = st
                .health
                .as_ref()
                .filter(|h| h.ok && h.server.as_deref() == Some(addr.as_str()))
                .map(|h| ServerVoices::of(&h.models));
            (backend, probed)
        };
        // The backend's own lock: taken after ours is released.
        match backend.and_then(|b| b.server_hello()) {
            Some(h) if h.features.iter().any(|f| f == murmur_protocol::FEATURE_TTS) => {
                ServerVoices::of(&h.models)
            }
            Some(_) => ServerVoices::default(),
            None => probed.unwrap_or_default(),
        }
    }

    /// History: the speech model the configured server's last hello names
    /// for `language` (else its default one); `None` before any hello.
    pub fn server_speech_model(&self, language: Option<&str>) -> Option<String> {
        let backend = {
            let st = self.state.lk();
            st.remote
                .as_ref()
                .filter(|(c, _, _)| *c == st.cfg.server)
                .map(|(_, _, b)| b.clone())
        };
        // The backend's own lock: taken after ours is released.
        let h = backend?.server_hello()?;
        let named = language
            .and_then(|l| h.models.languages.get(l))
            .or(h.models.speech.as_ref())
            .and_then(|m| m.name().map(str::to_owned));
        named.or_else(|| Some(h.asr_model).filter(|m| !m.is_empty()))
    }

    pub fn config(&self) -> RouterConfig {
        self.state.lk().cfg.clone()
    }

    pub fn capabilities(&self) -> Capabilities {
        let st = self.state.lk();
        Capabilities {
            local: st.local_capable,
            remote: self.remote_factory.is_some(),
            asr_engines: st.asr_engines.clone(),
            llm: st.llm,
            proto: murmur_protocol::PROTO_MAX,
            core_version: murmur_core::VERSION.into(),
        }
    }

    /// Cloud STT support of this build (D18).
    pub fn cloud_capabilities(&self) -> CloudCapabilities {
        let st = self.state.lk();
        let cloud = self.cloud_factory.is_some();
        CloudCapabilities {
            cloud,
            adapters: if cloud {
                st.cloud_adapters.clone()
            } else {
                Vec::new()
            },
        }
    }
}
