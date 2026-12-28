//! Route selection and session start.

use super::*;

impl Router {
    /// The remote backend for the current server config, built with the
    /// adaptive connect timeout (D24): the configured value, raised to
    /// `rtt × 6` (1.5-10 s) after a probe of this server measured its RTT.
    pub(super) fn remote_for(&self, st: &mut State) -> Arc<dyn Backend> {
        let good = st.contact.good.as_ref();
        let rtt = good.and_then(|h| h.rtt_ms).map(|r| r.median);
        let timeout = effective_connect_timeout_ms(st.cfg.server.connect_timeout_ms, rtt);
        if let Some((c, t, b)) = &st.remote {
            if *c == st.cfg.server && *t == timeout {
                return b.clone();
            }
        }
        let f = self.remote_factory.as_ref().expect("remote factory");
        let mut eff = st.cfg.server.clone();
        eff.connect_timeout_ms = timeout;
        let b = f(&eff);
        st.remote = Some((st.cfg.server.clone(), timeout, b.clone()));
        // The server cleanup hop talks through the same backend (one warm
        // connection); a rebuilt one replaces it there too.
        let mut g = self.server_clean.st.lk();
        if g.backend.is_some() {
            g.backend = Some(b.clone());
        }
        b
    }

    pub(super) fn cloud_for(&self, st: &mut State, gate: CloudGate) -> Arc<dyn Backend> {
        let view = gate.view();
        if let Some((c, b)) = &st.cloud {
            if *c == view {
                return b.clone();
            }
        }
        let b = match gate {
            CloudGate::OpenRouter(o, key) => {
                let f = self.cloud_factory.as_ref().expect("cloud factory");
                f(&o, key)
            }
            CloudGate::LiteLlm(c, key) => {
                let f = self
                    .custom_stt_factory
                    .as_ref()
                    .expect("custom stt factory");
                f(&c, key)
            }
        };
        // The cloud STT backend runs a client-side pipeline: it cleans with
        // the same plan as the local engine (D28 §2.5 table).
        b.install_cleanup(st.cleanup_plan.clone());
        st.cloud = Some((view, b.clone()));
        b
    }

    /// The engine `id` failed a dictation. `n`: when that exchange started;
    /// `None` = noticed just now. `hello`: the server's own.
    pub(super) fn note_failure(
        &self,
        id: &Ident,
        n: Option<u64>,
        e: &BackendError,
        hello: Option<murmur_protocol::HelloOk>,
    ) {
        let mut st = self.state.lk();
        match (id.route, &id.server) {
            (Route::Server, Some(server)) => {
                let n = n.unwrap_or_else(|| st.next_contact());
                self.server_failed(&mut st, server, n, e, hello);
            }
            (Route::Cloud, _) => {
                st.cloud_circuit
                    .record(e.kind, e.retry_after_s, Instant::now());
            }
            _ => {}
        }
    }

    /// D171: speech to text's one route, as a list of at most one. An
    /// explicit `functions.speech` wins over the toggles and the order,
    /// even when this build can't run it (the start then fails naming it);
    /// otherwise the first allowed route that is set up (the server has an
    /// address, the cloud passes its consent/key/budget gate), else the
    /// first allowed one, so its failure names it.
    ///
    /// [`crate::RouterConfig::engine`] for speech is the config-only view of
    /// this (no keys, no build capabilities), used for the D167 migration.
    pub(super) fn routes(&self, st: &State) -> Vec<Route> {
        let f = if st.cfg.meetings {
            Function::Meetings
        } else {
            Function::Speech
        };
        self.routes_for(st, f)
    }

    /// [`Self::routes`] for speech function `f` (D173: Meetings and Hebrew
    /// speech have their own explicit engine; Hebrew speech without one
    /// takes speech to text's explicit one, then the order).
    pub(super) fn routes_for(&self, st: &State, f: Function) -> Vec<Route> {
        let fns = &st.cfg.functions;
        let explicit = match f {
            Function::HebrewSpeech => fns.get(f).or(fns.get(Function::Speech)),
            _ => fns.get(f),
        };
        if let Some(e) = explicit {
            return match e {
                Engine::Device => vec![Route::Client],
                Engine::Server => vec![Route::Server],
                Engine::OwnAi | Engine::OpenRouter => vec![Route::Cloud],
                Engine::Off => Vec::new(),
            };
        }
        // D178: chosen functions are the only truth; no list to fall back to.
        if !fns.is_empty() {
            return Vec::new();
        }
        let all = self.ranked_routes(st);
        let set_up = |r: &&Route| match r {
            Route::Server => st.cfg.server.is_configured(),
            Route::Cloud => st.cloud_check().is_ok(),
            Route::Client => true,
        };
        all.iter()
            .find(set_up)
            .or(all.first())
            .copied()
            .into_iter()
            .collect()
    }

    /// Can this build run route `r` at all?
    pub(super) fn buildable(&self, st: &State, r: Route) -> bool {
        match r {
            Route::Server => self.remote_factory.is_some(),
            Route::Client => st.local_capable,
            Route::Cloud => self.cloud_supported(&st.cfg),
        }
    }

    /// Routes this build + the user toggles allow, in the user's order.
    pub(super) fn ranked_routes(&self, st: &State) -> Vec<Route> {
        let server_eff = self.remote_factory.is_some() && st.cfg.allow_server;
        let client_eff = st.local_capable && st.cfg.allow_client;
        let cloud_eff = self.cloud_supported(&st.cfg) && st.cfg.allow_cloud;
        let list = if st.cfg.order.is_empty() {
            // Legacy D17 policy: never the cloud.
            match st.cfg.prefer {
                Prefer::Client => vec![Route::Client, Route::Server],
                _ => vec![Route::Server, Route::Client],
            }
        } else {
            st.cfg.order.clone()
        };
        list.into_iter()
            .filter(|r| match r {
                Route::Server => server_eff,
                Route::Client => client_eff,
                Route::Cloud => cloud_eff,
            })
            .collect()
    }

    /// Is the endpoint `id` still allowed by the *current* config, toggles,
    /// consent and key? Checked before every fallback hop / replay and when
    /// the config or a key changes mid-session.
    /// `session` = the session's config (D173: its speech function).
    pub(super) fn ident_allowed(
        &self,
        st: &mut State,
        id: &Ident,
        session: &SessionConfig,
    ) -> bool {
        // The session's speech engine, or a route the toggles allow (D55's
        // local start runs on the client whatever the engine is).
        let f = st.cfg.speech_function(session);
        if !self.routes_for(st, f).contains(&id.route)
            && !self.ranked_routes(st).contains(&id.route)
        {
            return false;
        }
        match id.route {
            Route::Client => true,
            Route::Server => id.server.as_ref() == Some(&st.cfg.server) && !st.circuit.sticky,
            Route::Cloud => {
                !st.cloud_circuit.sticky
                    && match (st.cloud_check(), id.cloud.as_ref()) {
                        (Ok(g), Some(c)) => g.view() == *c,
                        _ => false,
                    }
            }
        }
    }

    /// The config or a key changed: drop fallback hops that are no longer
    /// allowed and leave a server/cloud engine that is no longer allowed
    /// right away (its audio is replayed to the next allowed route).
    pub(super) fn recheck_active(&self) {
        let mut g = self.session();
        let Some(a) = g.as_mut() else { return };
        let current_ok = {
            let mut st = self.state.lk();
            a.fallbacks
                .retain(|h| self.ident_allowed(&mut st, &h.ident, &a.cfg));
            // A running server session keeps going (the user's own
            // machine; the config applies from the next session), but a
            // third-party cloud upload stops now.
            a.engine.is_none()
                || a.kind != EngineKind::Cloud
                || self.ident_allowed(&mut st, &a.ident, &a.cfg)
        };
        if !current_ok {
            self.begin_switch(
                a,
                BackendError::new(Failure::CloudNotConfigured, "cloud turned off mid-session"),
            );
        }
        if a.fallbacks.is_empty() && a.switching.is_none() {
            a.buffer = None;
        }
    }

    pub(super) fn start_routes(
        &self,
        st: &mut State,
        cfg: SessionConfig,
        diag: &mut RouteDiag,
        local_only: bool,
    ) -> (Active, Result<bool, RouterError>) {
        if let Err(e) = st.cfg.validate_order() {
            return (Active::dead(cfg, e.to_string(), None), Err(e));
        }
        let f = st.cfg.speech_function(&cfg);
        let mut routes = self.routes_for(st, f);
        if local_only {
            // D55: the phone's engine, whatever speech to text is set to.
            routes = self.ranked_routes(st);
            routes.retain(|r| *r == Route::Client);
            if routes.is_empty() {
                return (
                    Active::dead(cfg, RouterError::LocalNotReady.to_string(), None),
                    Err(RouterError::LocalNotReady),
                );
            }
        }
        if routes.is_empty() && !st.cfg.functions.is_empty() {
            // D178: speech is off or not chosen: name it, not "disabled".
            let msg = st.cfg.no_engine(f);
            return (
                Active::dead(cfg, msg.clone(), None),
                Err(RouterError::ServerUnavailable(msg)),
            );
        }
        if routes.is_empty() {
            return (
                Active::dead(cfg, RouterError::NoEngineEnabled.to_string(), None),
                Err(RouterError::NoEngineEnabled),
            );
        }
        if let Some(r) = routes.iter().copied().find(|r| !self.buildable(st, *r)) {
            // An explicit engine this build lacks: name it, never "disabled".
            let e = speech_engine(&st.cfg, r.engine());
            let msg = speech_failed(f, e, "isn't part of this app");
            return (
                Active::dead(cfg, msg.clone(), None),
                Err(RouterError::ServerUnavailable(msg)),
            );
        }
        let server_cleans = self.server_cleans(st);
        let rcfg = remote_cfg(&cfg, server_cleans);
        let mut route = RouteInfo::default();
        // Last non-local failure (engine, error) for the error path.
        let mut last_fail: Option<(EngineKind, BackendError)> = None;
        for r in routes.iter().copied() {
            let kind = r.engine();
            if r == Route::Client {
                // D24: a cold engine is loaded on demand.
                if let Some(z) = st.cold_local() {
                    let cause = last_fail.map(|(_, e)| e).unwrap_or_else(|| {
                        BackendError::new(Failure::LocalNotReady, "local model not loaded")
                    });
                    let remote = (rcfg, server_cleans);
                    let a = self.start_cold(f, cfg, remote, route, z, cause);
                    return (a, Ok(false));
                }
            }
            let tried = match r {
                Route::Client => match st.warm_local() {
                    Some(l) => match l.start_session(&cfg) {
                        Ok(i) => Try::Started(l, i.queued),
                        Err(e) => {
                            // A broken local engine is final, as in D17.
                            let why = format!("failed ({})", e.message);
                            let msg = speech_failed(f, Engine::Device, &why);
                            route.engine = EngineKind::Local.as_str().into();
                            return (
                                Active::dead(cfg, msg.clone(), Some(route)),
                                Err(RouterError::ServerUnavailable(msg)),
                            );
                        }
                    },
                    None => Try::Skip(BackendError::new(
                        Failure::LocalNotReady,
                        "local model not loaded",
                    )),
                },
                Route::Server => {
                    route.server = Some(st.cfg.server.addr());
                    self.try_server(st, &rcfg, &mut diag.connect_ms)
                }
                Route::Cloud => self.try_cloud(st, &cfg, &mut route),
            };
            match tried {
                Try::Started(backend, queued) => {
                    route.engine = kind.as_str().into();
                    if kind != EngineKind::Cloud {
                        route.provider = None;
                        route.model = None;
                    }
                    let ident = Ident {
                        route: r,
                        cloud: (r == Route::Cloud)
                            .then(|| st.cloud.as_ref().map(|(p, _)| p.clone()))
                            .flatten(),
                        server: (r == Route::Server).then(|| st.cfg.server.clone()),
                    };
                    let mut a = Active::live(cfg, backend, kind, route);
                    a.ident = ident;
                    // `try_server` drew the last number, under this lock.
                    a.contact = st.contacts;
                    a.remote_cfg = rcfg;
                    a.server_cleans = server_cleans;
                    return (a, Ok(queued));
                }
                Try::Skip(e) => {
                    route.fallback.get_or_insert_with(|| e.kind.as_str().into());
                    if kind != EngineKind::Local {
                        last_fail = Some((kind, e));
                    }
                }
            }
        }
        // Nothing started.
        let Some((kind, e)) = last_fail else {
            // Only local routes, none ready.
            return (
                Active::dead(cfg, RouterError::LocalNotReady.to_string(), None),
                Err(RouterError::LocalNotReady),
            );
        };
        route.engine = kind.as_str().into();
        route.fallback = Some(e.kind.as_str().into());
        let err = if e.kind == Failure::ServerNotConfigured {
            RouterError::ServerNotConfigured
        } else if e.kind == Failure::Throttled {
            RouterError::Throttled {
                message: e.message.clone(),
                retry_after_s: e.retry_after_s,
            }
        } else {
            // D171: the one engine failed; nothing else is tried.
            RouterError::ServerUnavailable(speech_error(&st.cfg, f, kind, &e))
        };
        let msg = err.to_string();
        (Active::dead(cfg, msg, Some(route)), Err(err))
    }

    /// D24: speech to text runs on this device and its engine is not
    /// loaded. The session goes live at once: audio is buffered while a
    /// helper thread loads the engine, then it is replayed; if the load
    /// fails, the session fails naming this device (for speech function
    /// `f`). `remote`: the server route's config and whether it cleans (D36).
    pub(super) fn start_cold(
        &self,
        f: Function,
        cfg: SessionConfig,
        remote: (SessionConfig, bool),
        mut route: RouteInfo,
        z: Arc<LazyLocal>,
        cause: BackendError,
    ) -> Active {
        route.engine = EngineKind::Local.as_str().into();
        // Loading this device's model is not a fallback: no History badge.
        route.fallback = None;
        route.provider = None;
        route.model = None;
        let hops = VecDeque::from([Hop {
            kind: EngineKind::Local,
            backend: z.clone() as Arc<dyn Backend>,
            ident: Ident::local(),
            lazy: Some(z),
        }]);
        let mut a = Active::dead(cfg, String::new(), Some(route));
        (a.remote_cfg, a.server_cleans) = remote;
        a.dead = None;
        a.switched = true;
        a.diag.local_cold = true;
        a.buffer = Some(Vec::new());
        self.spawn_switch(f, &mut a, hops, cause);
        a
    }

    /// `connect_ms`: set to the time spent connecting + starting, when the
    /// server was actually tried.
    pub(super) fn try_server(
        &self,
        st: &mut State,
        cfg: &SessionConfig,
        connect_ms: &mut Option<u32>,
    ) -> Try {
        if !st.cfg.server.is_configured() {
            return Try::Skip(BackendError::new(
                Failure::ServerNotConfigured,
                "no server host set",
            ));
        }
        // D112: the server locked this address out; even with no fallback
        // a start inside the lockout would only be refused again.
        if let Some(left) = st.circuit.throttled_left(Instant::now()) {
            return Try::Skip(BackendError::throttled(Some(left)));
        }
        // Auth/proto failures are not retried until the config changes,
        // even without a fallback.
        if st.circuit.sticky {
            let kind = st
                .circuit
                .why(Instant::now())
                .unwrap_or(Failure::AuthFailed);
            return Try::Skip(BackendError::new(
                kind,
                "not retried until the server settings change",
            ));
        }
        let n = st.next_contact();
        let remote = self.remote_for(st);
        let t0 = Instant::now();
        let started = remote.start_session(cfg);
        *connect_ms = Some(t0.elapsed().as_millis().min(u32::MAX as u128) as u32);
        match started {
            Ok(i) => Try::Started(remote, i.queued),
            Err(e) => {
                let server = st.cfg.server.clone();
                self.server_failed(st, &server, n, &e, None);
                Try::Skip(e)
            }
        }
    }

    pub(super) fn try_cloud(
        &self,
        st: &mut State,
        cfg: &SessionConfig,
        route: &mut RouteInfo,
    ) -> Try {
        let gate = match st.cloud_check() {
            Ok(x) => x,
            Err(e) => return Try::Skip(e),
        };
        let view = gate.view();
        route.provider = Some(view.provider_id().into());
        route.model = Some(view.model());
        if st.cloud_circuit.sticky {
            let kind = st
                .cloud_circuit
                .why(Instant::now())
                .unwrap_or(Failure::AuthFailed);
            return Try::Skip(BackendError::new(
                kind,
                "not retried until the cloud key or provider changes",
            ));
        }
        let cloud = self.cloud_for(st, gate);
        match cloud.start_session(cfg) {
            Ok(i) => Try::Started(cloud, i.queued),
            Err(e) => Try::Skip(e),
        }
    }
}
