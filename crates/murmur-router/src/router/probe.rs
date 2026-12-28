//! Health probes and route status.

use super::*;

impl State {
    /// The server failed a dictation or pre-warm: opens the circuit and is
    /// the newest thing known about the server.
    pub(super) fn server_failed(&mut self, e: &BackendError, now: Instant) {
        if self.circuit.record(e.kind, e.retry_after_s, now) {
            let mut h = HealthReport::failed(EngineKind::Remote, e);
            h.server = Some(self.cfg.server.addr());
            self.contact = Some(h);
        }
    }

    /// The server finished a dictation. After a failure this is news, and it
    /// may have come back with other models: its `hello` says which.
    pub(super) fn server_answered(&mut self, hello: Option<murmur_protocol::HelloOk>) {
        if self.contact.is_none() && self.health.as_ref().is_none_or(|h| h.ok) {
            return;
        }
        self.contact = hello.map(|h| HealthReport {
            server: Some(self.cfg.server.addr()),
            ..HealthReport::from_hello(h)
        });
    }
}

impl Router {
    /// Blocking health probe of the configured server (Developer "Test
    /// connection"). Never panics; failures come back in the report.
    pub fn probe_server(&self) -> HealthReport {
        let (server, backend) = {
            let mut st = self.state.lk();
            let server = st.cfg.server.clone();
            if self.remote_factory.is_none() {
                return HealthReport::failed(
                    EngineKind::Remote,
                    &BackendError::new(
                        Failure::ServerNotConfigured,
                        "this build has no server support",
                    ),
                );
            }
            if !server.is_configured() {
                return HealthReport::failed(
                    EngineKind::Remote,
                    &BackendError::new(Failure::ServerNotConfigured, "no server host set"),
                );
            }
            (server, self.remote_for(&mut st))
        };
        let mut h = backend.probe();
        h.server.get_or_insert_with(|| server.addr());
        let mut st = self.state.lk();
        if st.cfg.server == server {
            if h.ok {
                st.circuit = Circuit::new(false);
            } else if let Some(k) = h.error.as_deref().and_then(failure_from_str) {
                st.circuit.record(k, h.retry_after_s, Instant::now());
            }
            st.health = Some(h.clone());
            st.contact = None;
        }
        h
    }

    /// Blocking probe of an arbitrary (unsaved) server config, e.g. the
    /// Developer form before Save. Does not touch router state.
    pub fn probe_config(&self, server: &ServerConfig) -> HealthReport {
        match &self.remote_factory {
            None => HealthReport::failed(
                EngineKind::Remote,
                &BackendError::new(
                    Failure::ServerNotConfigured,
                    "this build has no server support",
                ),
            ),
            Some(_) if !server.is_configured() => HealthReport::failed(
                EngineKind::Remote,
                &BackendError::new(Failure::ServerNotConfigured, "no server host set"),
            ),
            Some(f) => {
                let mut h = f(server).probe();
                h.server.get_or_insert_with(|| server.addr());
                h
            }
        }
    }

    /// Developer "Test" (D18/D28): transcribe the bundled test clip with
    /// an (unsaved) OpenRouter config. `key: None` = the stored key.
    /// Blocking; never panics. Does not need consent (the clip is
    /// public-domain audio, not the user's). A success with the saved STT
    /// settings closes the cloud circuit.
    pub fn probe_cloud(&self, o: &OpenRouterConfig, key: Option<SecretString>) -> HealthReport {
        let fail = |k: Failure, m: &str| {
            let mut h = HealthReport::failed(EngineKind::Cloud, &BackendError::new(k, m));
            h.provider = Some(OPENROUTER_ID.into());
            h.model = Some(o.stt.model.clone());
            h
        };
        let Some(f) = &self.cloud_factory else {
            return fail(
                Failure::CloudNotConfigured,
                "this build has no cloud support",
            );
        };
        if let Err(e) = o.validate() {
            return fail(Failure::CloudNotConfigured, &e);
        }
        let typed = key.filter(|k| !k.is_empty());
        let key = typed.or_else(|| self.state.lk().cloud_key.clone());
        let Some(key) = key.filter(|k| !k.is_empty()) else {
            return fail(Failure::CloudNotConfigured, "no API key");
        };
        let mut h = f(o, key).probe();
        h.engine = EngineKind::Cloud;
        h.provider.get_or_insert_with(|| OPENROUTER_ID.into());
        h.model.get_or_insert_with(|| o.stt.model.clone());
        self.note_probe(&or_view(o), &h);
        h
    }

    /// D85: the Speech page's "Test" on the LiteLLM proxy: transcribe the
    /// bundled public-domain clip with `c` (its address and `stt_model`).
    /// `key: None` = the saved proxy key, which only goes to a host the
    /// user agreed to send text or audio to. Blocking; never panics; no
    /// consent needed (the clip is not the user's audio).
    pub fn probe_custom_stt(
        &self,
        c: &CustomCleanupConfig,
        key: Option<SecretString>,
    ) -> HealthReport {
        let fail = |k: Failure, m: &str| {
            let mut h = HealthReport::failed(EngineKind::Cloud, &BackendError::new(k, m));
            h.provider = Some(CUSTOM_CLEANUP_ID.into());
            h.model = Some(c.stt_model.trim().to_string());
            h
        };
        let Some(f) = &self.custom_stt_factory else {
            return fail(
                Failure::CloudNotConfigured,
                "this build has no cloud support",
            );
        };
        if let Err(e) = c.validate() {
            return fail(Failure::CloudNotConfigured, &e);
        }
        if !c.stt_ready() {
            return fail(
                Failure::CloudNotConfigured,
                "no proxy address or speech model set",
            );
        }
        let key = key.filter(|k| !k.is_empty()).or_else(|| {
            (c.consent_ok() || c.stt_consent_ok())
                .then(|| self.state.lk().custom_key_for(&c.base_url))
                .flatten()
        });
        let mut h = f(c, key).probe();
        h.engine = EngineKind::Cloud;
        h.provider = Some(CUSTOM_CLEANUP_ID.into());
        h.model
            .get_or_insert_with(|| c.stt_model.trim().to_string());
        self.note_probe(&litellm_view(c), &h);
        h
    }

    /// A probe of the saved speech settings closes the cloud circuit on
    /// success and records a failure otherwise.
    pub(super) fn note_probe(&self, view: &SttView, h: &HealthReport) {
        let mut st = self.state.lk();
        if stt_view(&st.cfg) == *view {
            if h.ok {
                st.cloud_circuit = Circuit::new(true);
            } else if let Some(k) = h.error.as_deref().and_then(failure_from_str) {
                st.cloud_circuit.record_failure(k, Instant::now());
            }
        }
    }

    /// D75: the dictation routes a start would walk right now, in order,
    /// each with the reason a start would skip it *without trying* (no
    /// server host, a sticky circuit,
    /// missing cloud consent/key/budget, no local engine). Read-only and
    /// no network: a route with `skip: None` would be tried, and a server
    /// may still fail to answer. A cold local engine with an on-demand
    /// loader (D24) counts as triable.
    pub fn route_checks(&self) -> Vec<RouteCheck> {
        let st = self.state.lk();
        if st.cfg.validate_order().is_err() {
            return Vec::new();
        }
        let routes = self.routes(&st);
        let now = Instant::now();
        routes
            .iter()
            .map(|r| {
                let skip = match r {
                    _ if !self.buildable(&st, *r) => Some(BackendError::new(
                        Failure::Error,
                        "this app can't run this engine",
                    )),
                    Route::Client => (st.warm_local().is_none() && st.lazy.is_none()).then(|| {
                        BackendError::new(Failure::LocalNotReady, "local model not loaded")
                    }),
                    Route::Server => {
                        if !st.cfg.server.is_configured() {
                            Some(BackendError::new(
                                Failure::ServerNotConfigured,
                                "no server host set",
                            ))
                        } else if let Some(left) = st.circuit.throttled_left(now) {
                            Some(BackendError::throttled(Some(left)))
                        } else if st.circuit.sticky {
                            Some(BackendError::new(
                                st.circuit.reason.unwrap_or(Failure::CircuitOpen),
                                "paused after recent failures",
                            ))
                        } else {
                            None
                        }
                    }
                    Route::Cloud => {
                        if st.cloud_circuit.sticky {
                            Some(BackendError::new(Failure::CircuitOpen, "circuit open"))
                        } else {
                            st.cloud_check().err()
                        }
                    }
                };
                RouteCheck {
                    kind: r.engine(),
                    skip,
                }
            })
            .collect()
    }

    pub fn route_status(&self) -> RouteStatus {
        let st = self.state.lk();
        let now = Instant::now();
        RouteStatus {
            last: st.last_route.clone(),
            circuit: st.circuit.status(now),
            health: st.contact.clone().or_else(|| st.health.clone()),
            last_diag: st.last_diag.clone(),
            cloud_circuit: self
                .cloud_factory
                .is_some()
                .then(|| st.cloud_circuit.status(now)),
            cleanup_circuit: (self.cleanup_factory.is_some()
                || self.custom_cleanup_factory.is_some())
            .then(|| {
                self.text_gate(st.cfg.text_provider(Function::Cleanup))
                    .circuit_status()
            }),
        }
    }

    /// Close the circuit breakers (Developer "Reset circuit").
    pub fn reset_circuit(&self) {
        let mut st = self.state.lk();
        st.circuit = Circuit::new(false);
        st.cloud_circuit = Circuit::new(true);
        self.gate.reset_circuit();
        self.own_gate.reset_circuit();
        self.command_gate.reset_circuit();
        self.server_clean.reset_circuit();
    }
}
