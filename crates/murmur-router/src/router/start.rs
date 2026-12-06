//! Route selection and session start.

use super::*;

impl Router {
    /// The remote backend for the current server config, built with the
    /// adaptive connect timeout (D24): the configured value, raised to
    /// `rtt × 6` (1.5-10 s) after a probe of this server measured its RTT.
    pub(super) fn remote_for(&self, st: &mut State) -> Arc<dyn Backend> {
        let rtt = st
            .health
            .as_ref()
            .filter(|h| h.ok && h.server.as_deref() == Some(st.cfg.server.addr().as_str()))
            .and_then(|h| h.rtt_ms)
            .map(|r| r.median);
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

    pub(super) fn note_failure(&self, kind: EngineKind, f: Failure, retry_after_s: Option<u64>) {
        let mut st = self.state.lk();
        let now = Instant::now();
        match kind {
            EngineKind::Remote => st.circuit.record(f, retry_after_s, now),
            EngineKind::Cloud => st.cloud_circuit.record(f, retry_after_s, now),
            _ => {}
        }
    }

    /// Routes this build + the user toggles allow, in order.
    pub(super) fn routes(&self, st: &State) -> Vec<Route> {
        let server_eff = self.remote_factory.is_some() && st.cfg.allow_server;
        let client_eff = st.local_capable && st.cfg.allow_client;
        let cloud_eff = self.cloud_supported(&st.cfg.cloud) && st.cfg.allow_cloud;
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

    /// Is some route after `i` likely to serve the session (a ready local
    /// engine, a closed-circuit server, or a closed-circuit cloud that has
    /// a provider, consent, key and budget)? Open circuits are only
    /// honoured when it is (an unusable cloud is no fallback, review C10).
    pub(super) fn viable_after(&self, st: &State, routes: &[Route], i: usize) -> bool {
        self.viable_after_with(st, routes, i, true)
    }

    /// `cold`: whether a local engine that must first be loaded on demand
    /// counts (D24: yes for an unreachable server; no for a merely busy
    /// one, where waiting for a worker beats loading a model).
    pub(super) fn viable_after_with(
        &self,
        st: &State,
        routes: &[Route],
        i: usize,
        cold: bool,
    ) -> bool {
        let now = Instant::now();
        routes[i + 1..].iter().any(|r| match r {
            Route::Client => st.warm_local().is_some() || (cold && st.lazy.is_some()),
            Route::Server => st.cfg.server.is_configured() && !st.circuit.is_open(now),
            Route::Cloud => !st.cloud_circuit.is_open(now) && st.cloud_check().is_ok(),
        })
    }

    /// Resolve route `r` to a backend for the fallback chain (no network).
    pub(super) fn hop(&self, st: &mut State, r: Route) -> Option<Hop> {
        let mut ident = Ident::local();
        ident.route = r;
        let mut lazy = None;
        let (kind, backend) = match r {
            Route::Client => match (st.warm_local(), st.cold_local()) {
                (Some(l), _) => (EngineKind::Local, l),
                (None, Some(z)) => {
                    lazy = Some(z.clone());
                    (EngineKind::Local, z as Arc<dyn Backend>)
                }
                (None, None) => (EngineKind::Local, st.local.clone()?),
            },
            Route::Server => {
                if !st.cfg.server.is_configured() || st.circuit.sticky {
                    return None;
                }
                ident.server = Some(st.cfg.server.clone());
                (EngineKind::Remote, self.remote_for(st))
            }
            Route::Cloud => {
                if st.cloud_circuit.sticky {
                    return None;
                }
                let gate = st.cloud_check().ok()?;
                ident.cloud = Some(gate.view());
                (EngineKind::Cloud, self.cloud_for(st, gate))
            }
        };
        Some(Hop {
            kind,
            backend,
            ident,
            lazy,
        })
    }

    /// Is the endpoint `id` still allowed by the *current* config, toggles,
    /// consent and key? Checked before every fallback hop / replay and when
    /// the config or a key changes mid-session (review S5).
    pub(super) fn ident_allowed(&self, st: &mut State, id: &Ident) -> bool {
        if !self.routes(st).contains(&id.route) {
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
                .retain(|h| self.ident_allowed(&mut st, &h.ident));
            // A running server session keeps going (the user's own
            // machine; the config applies from the next session), but a
            // third-party cloud upload stops now.
            a.engine.is_none()
                || a.kind != EngineKind::Cloud
                || self.ident_allowed(&mut st, &a.ident)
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
        let mut routes = self.routes(st);
        if local_only {
            routes.retain(|r| *r == Route::Client);
            if routes.is_empty() {
                return (
                    Active::dead(cfg, RouterError::LocalNotReady.to_string(), None),
                    Err(RouterError::LocalNotReady),
                );
            }
        }
        if routes.is_empty() {
            return (
                Active::dead(cfg, RouterError::NoEngineEnabled.to_string(), None),
                Err(RouterError::NoEngineEnabled),
            );
        }
        let server_cleans = self.server_cleans(st);
        let rcfg = remote_cfg(&cfg, server_cleans);
        let mut route = RouteInfo::default();
        // Last non-local failure (engine, error, index) for the error path.
        let mut last_fail: Option<(EngineKind, BackendError, usize)> = None;
        let mut local_not_ready = false;
        // The client route is first but cold: the later routes are tried
        // before loading it (client-first semantics, D17); if none starts,
        // it is loaded on demand (D24).
        let mut cold_pending = false;
        for (i, r) in routes.iter().copied().enumerate() {
            let kind = r.engine();
            if r == Route::Client {
                if let Some(z) = st.cold_local() {
                    if i == 0 && routes.len() > 1 {
                        cold_pending = true;
                        route
                            .fallback
                            .get_or_insert_with(|| Failure::LocalNotReady.as_str().into());
                        continue;
                    }
                    let cause = last_fail.map(|(_, e, _)| e).unwrap_or_else(|| {
                        BackendError::new(Failure::LocalNotReady, "local model not loaded")
                    });
                    let remote = (rcfg, server_cleans);
                    let a = self.start_cold(st, cfg, remote, route, z, &routes[i + 1..], cause);
                    return (a, Ok(false));
                }
            }
            let tried = match r {
                Route::Client => match st.warm_local() {
                    Some(l) => match l.start_session(&cfg) {
                        Ok(i) => Try::Started(l, i.queued),
                        Err(e) => {
                            // A broken local engine is final, as in D17.
                            let msg = format!("local engine: {}", e.message);
                            route.engine = EngineKind::Local.as_str().into();
                            return (
                                Active::dead(cfg, msg.clone(), Some(route)),
                                Err(RouterError::ServerUnavailable(msg)),
                            );
                        }
                    },
                    None => {
                        local_not_ready = true;
                        Try::Skip(BackendError::new(
                            Failure::LocalNotReady,
                            "local model not loaded",
                        ))
                    }
                },
                Route::Server => {
                    route.server = Some(st.cfg.server.addr());
                    self.try_server(st, &rcfg, &routes, i, &mut diag.connect_ms)
                }
                Route::Cloud => self.try_cloud(st, &cfg, &routes, i, &mut route),
            };
            match tried {
                Try::Started(backend, queued) => {
                    route.engine = kind.as_str().into();
                    if kind != EngineKind::Cloud {
                        route.provider = None;
                        route.model = None;
                    }
                    let mut fallbacks: VecDeque<Hop> = VecDeque::new();
                    if kind != EngineKind::Local {
                        for r in &routes[i + 1..] {
                            if let Some(h) = self.hop(st, *r) {
                                fallbacks.push_back(h);
                            }
                        }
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
                    a.remote_cfg = rcfg;
                    a.server_cleans = server_cleans;
                    if !fallbacks.is_empty() {
                        a.buffer = Some(Vec::new());
                    }
                    a.fallbacks = fallbacks;
                    return (a, Ok(queued));
                }
                Try::Skip(e) => {
                    route.fallback.get_or_insert_with(|| e.kind.as_str().into());
                    if kind != EngineKind::Local {
                        last_fail = Some((kind, e, i));
                    }
                }
            }
        }
        // Nothing started.
        if cold_pending {
            if let Some(z) = st.cold_local() {
                let cause = last_fail.map(|(_, e, _)| e).unwrap_or_else(|| {
                    BackendError::new(Failure::LocalNotReady, "local model not loaded")
                });
                let remote = (rcfg, server_cleans);
                let a = self.start_cold(st, cfg, remote, route, z, &[], cause);
                return (a, Ok(false));
            }
        }
        let Some((kind, e, i)) = last_fail else {
            // Only local routes, none ready.
            return (
                Active::dead(cfg, RouterError::LocalNotReady.to_string(), None),
                Err(RouterError::LocalNotReady),
            );
        };
        route.engine = kind.as_str().into();
        route.fallback = Some(e.kind.as_str().into());
        let local_after = routes[i + 1..].contains(&Route::Client) && st.local.is_some();
        let err = if local_after && local_not_ready {
            RouterError::ServerUnavailable(format!("{e}; local model not ready"))
        } else if kind == EngineKind::Cloud
            && matches!(
                e.kind,
                Failure::CloudNotConfigured | Failure::BudgetExceeded
            )
            && routes.iter().all(|r| *r == Route::Cloud)
        {
            // The only listed route is the cloud and it is not usable.
            RouterError::NoEngineEnabled
        } else if e.kind == Failure::ServerNotConfigured {
            RouterError::ServerNotConfigured
        } else if e.kind == Failure::Throttled {
            RouterError::Throttled {
                message: e.message.clone(),
                retry_after_s: e.retry_after_s,
            }
        } else {
            RouterError::ServerUnavailable(e.to_string())
        };
        let msg = match &err {
            RouterError::NoEngineEnabled => format!("{err} ({e})"),
            _ => err.to_string(),
        };
        (Active::dead(cfg, msg, Some(route)), Err(err))
    }

    /// D24: no warm local engine, and the routes before the client did not
    /// start. The session goes live at once on the client route: audio is
    /// buffered while a helper thread loads the on-device engine, then it
    /// is replayed (the same machinery as a mid-session failover). The
    /// routes after the client stay fallbacks if the load fails.
    /// `remote`: the server route's config and whether it cleans (D36).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn start_cold(
        &self,
        st: &mut State,
        cfg: SessionConfig,
        remote: (SessionConfig, bool),
        mut route: RouteInfo,
        z: Arc<LazyLocal>,
        later: &[Route],
        cause: BackendError,
    ) -> Active {
        route.engine = EngineKind::Local.as_str().into();
        route
            .fallback
            .get_or_insert_with(|| cause.kind.as_str().into());
        route.provider = None;
        route.model = None;
        let mut hops = VecDeque::from([Hop {
            kind: EngineKind::Local,
            backend: z.clone() as Arc<dyn Backend>,
            ident: Ident::local(),
            lazy: Some(z),
        }]);
        for r in later {
            if let Some(h) = self.hop(st, *r) {
                hops.push_back(h);
            }
        }
        let mut a = Active::dead(cfg, String::new(), Some(route));
        (a.remote_cfg, a.server_cleans) = remote;
        a.dead = None;
        a.switched = true;
        a.diag.local_cold = true;
        a.buffer = Some(Vec::new());
        self.spawn_switch(&mut a, hops, cause);
        a
    }

    /// `connect_ms`: set to the time spent connecting + starting, when the
    /// server was actually tried.
    pub(super) fn try_server(
        &self,
        st: &mut State,
        cfg: &SessionConfig,
        routes: &[Route],
        i: usize,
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
        let viable = self.viable_after(st, routes, i);
        if viable && st.circuit.is_open(Instant::now()) {
            return Try::Skip(BackendError::new(Failure::CircuitOpen, "circuit open"));
        }
        // Auth/proto failures are not retried until the config changes,
        // even without a fallback.
        if st.circuit.sticky {
            let kind = st.circuit.reason.unwrap_or(Failure::AuthFailed);
            return Try::Skip(BackendError::new(
                kind,
                "not retried until the server settings change",
            ));
        }
        let remote = self.remote_for(st);
        let t0 = Instant::now();
        let started = remote.start_session(cfg);
        *connect_ms = Some(t0.elapsed().as_millis().min(u32::MAX as u128) as u32);
        match started {
            Ok(info) if info.queued && self.viable_after_with(st, routes, i, false) => {
                remote.cancel();
                Try::Skip(BackendError::new(
                    Failure::Busy,
                    "server queued the session",
                ))
            }
            Ok(i) => Try::Started(remote, i.queued),
            Err(e) => {
                st.circuit.record(e.kind, e.retry_after_s, Instant::now());
                Try::Skip(e)
            }
        }
    }

    pub(super) fn try_cloud(
        &self,
        st: &mut State,
        cfg: &SessionConfig,
        routes: &[Route],
        i: usize,
        route: &mut RouteInfo,
    ) -> Try {
        let gate = match st.cloud_check() {
            Ok(x) => x,
            Err(e) => return Try::Skip(e),
        };
        let view = gate.view();
        route.provider = Some(view.provider_id().into());
        route.model = Some(view.model());
        if st.cloud_circuit.is_open(Instant::now()) && self.viable_after(st, routes, i) {
            return Try::Skip(BackendError::new(
                Failure::CircuitOpen,
                "cloud circuit open",
            ));
        }
        if st.cloud_circuit.sticky {
            let kind = st.cloud_circuit.reason.unwrap_or(Failure::AuthFailed);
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
