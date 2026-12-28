//! Health probes and route status.

use super::*;

impl State {
    /// The order number of a contact starting now.
    pub(super) fn next_contact(&mut self) -> u64 {
        self.contacts += 1;
        self.contacts
    }
}

impl Router {
    /// D254: every contact with a server ends up here. `n` = when it started
    /// ([`State::next_contact`]): an answer to an older question changes
    /// nothing, nor does one from a server (or key) no longer saved (false).
    fn contact(&self, st: &mut State, server: &ServerConfig, n: u64, mut h: HealthReport) -> bool {
        if !st.cfg.server.same_server(server) || n < st.contact.seq {
            return false;
        }
        h.server.get_or_insert_with(|| server.addr());
        if h.ok {
            st.circuit = Circuit::new(false);
            self.server_clean.server_answered();
            if h.rtt_ms.is_none() {
                h.rtt_ms = st.contact.good.as_ref().and_then(|g| g.rtt_ms);
            }
            st.contact.good = Some(h.clone());
        } else {
            let now = Instant::now();
            if let Some(k) = h.error.as_deref().and_then(failure_from_str) {
                st.circuit.record(k, h.retry_after_s, now);
            }
            // The server's lockout (D112) outlasts another failure.
            h.retry_after_s = st.circuit.throttled_left(now).or(h.retry_after_s);
        }
        st.contact.newest = Some(h);
        st.contact.seq = n;
        true
    }

    /// The server answered a dictation or pre-warm; `hello`: what it said
    /// about itself (else its last good answer still describes it).
    pub(super) fn server_answered(
        &self,
        st: &mut State,
        server: &ServerConfig,
        n: u64,
        hello: Option<murmur_protocol::HelloOk>,
    ) {
        let h = match (hello, &st.contact.good) {
            (Some(h), _) => HealthReport::from_hello(h),
            (None, Some(g)) => HealthReport {
                checked_at_ms: now_unix_ms(),
                ..g.clone()
            },
            (None, None) => HealthReport {
                ok: true,
                engine: EngineKind::Remote,
                checked_at_ms: now_unix_ms(),
                ..Default::default()
            },
        };
        self.contact(st, server, n, h);
    }

    /// A dictation or pre-warm failed. A busy server is up; a cancelled
    /// dictation or one the server refused for itself says nothing about it.
    /// True: it is the newest thing known, and a failure of the server.
    pub(super) fn server_failed(
        &self,
        st: &mut State,
        server: &ServerConfig,
        n: u64,
        e: &BackendError,
        hello: Option<murmur_protocol::HelloOk>,
    ) -> bool {
        match e.kind {
            Failure::Busy => {
                self.server_answered(st, server, n, hello);
                false
            }
            Failure::Error => false,
            _ => self.contact(st, server, n, HealthReport::failed(EngineKind::Remote, e)),
        }
    }
}

impl Router {
    /// Blocking health probe of the configured server (Developer "Test
    /// connection"). Never panics; failures come back in the report.
    pub fn probe_server(&self) -> HealthReport {
        let (server, backend, n) = {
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
            let n = st.next_contact();
            (server, self.remote_for(&mut st), n)
        };
        let mut h = backend.probe();
        h.server.get_or_insert_with(|| server.addr());
        self.contact(&mut self.state.lk(), &server, n, h.clone());
        h
    }

    /// Blocking probe of an arbitrary (unsaved) server config, e.g. the
    /// Developer form before Save. A contact with the saved server (D254)
    /// only when it is that one, reached with other timeouts.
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
                let n = self.state.lk().next_contact();
                let mut h = f(server).probe();
                h.server.get_or_insert_with(|| server.addr());
                self.contact(&mut self.state.lk(), server, n, h.clone());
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
                                st.circuit.why(now).unwrap_or(Failure::CircuitOpen),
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
            health: st.contact.newest.clone(),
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
