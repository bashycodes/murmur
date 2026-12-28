//! Handing a session to another backend with its buffered audio: the D24
//! on-demand load of this device's engine, and leaving a cloud upload the
//! config no longer allows. D171: nothing falls back to another engine.

use super::*;

impl Router {
    /// The current backend failed: continue on the next allowed one in
    /// the chain with the buffered audio, or die. The new backend's
    /// connect + replay run on a helper thread; audio pushed
    /// meanwhile is buffered and handed over on install.
    pub(super) fn begin_switch(&self, a: &mut Active, e: BackendError) {
        if let Some(r) = a.engine.take() {
            r.cancel();
        }
        // The primary's failure explains the route; later hops keep it.
        if !a.switched {
            a.route.fallback = Some(e.kind.as_str().into());
            a.switched = true;
        }
        // S5: never replay to a route the current config no longer allows.
        let hops: VecDeque<Hop> = {
            let mut st = self.state.lk();
            std::mem::take(&mut a.fallbacks)
                .into_iter()
                .filter(|h| self.ident_allowed(&mut st, &h.ident, &a.cfg))
                .collect()
        };
        let f = self.state.lk().cfg.speech_function(&a.cfg);
        if hops.is_empty() {
            let why = speech_error(&self.state.lk().cfg, f, a.kind, &e);
            a.dead = Some(format!("server_unavailable: {why}"));
            a.buffer = None;
            return;
        }
        self.spawn_switch(f, a, hops, e);
    }

    /// Start the failover to `hops` on a helper thread; `f` = the speech
    /// function a failure names (D173).
    pub(super) fn spawn_switch(
        &self,
        f: Function,
        a: &mut Active,
        hops: VecDeque<Hop>,
        e: BackendError,
    ) {
        let snapshot = a.buffer.clone().unwrap_or_default();
        if a.buffer.is_none() {
            a.buffer = Some(Vec::new());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let next = hops.front().map(|h| (h.kind, h.ident.clone()));
        let lazy = hops.front().and_then(|h| h.lazy.clone());
        let (tx, rx) = mpsc::channel();
        let (cfg, ctx, c2, cause) = (a.cfg.clone(), a.last_ctx.clone(), cancel.clone(), e.clone());
        let rcfg = a.remote_cfg.clone();
        std::thread::Builder::new()
            .name("murmur-router-failover".into())
            .spawn(move || {
                let cfgs = (&cfg, &rcfg);
                let done = run_switch(f, hops, snapshot, cfgs, ctx.as_ref(), &c2, &cause);
                if let Err(mpsc::SendError(done)) = tx.send(done) {
                    // The session is gone (cancel / commit cancelled).
                    if let Some(h) = done.started {
                        h.backend.cancel();
                    }
                }
            })
            .expect("spawn failover thread");
        a.switching = Some(Switch {
            rx,
            tail: Vec::new(),
            cancel,
            next,
            cause: e,
            lazy,
        });
    }

    /// Install a finished failover (`block`: wait for it).
    pub(super) fn poll_switch(&self, a: &mut Active, block: bool) {
        let Some(sw) = a.switching.as_ref() else {
            return;
        };
        let done = if block {
            sw.rx.recv().ok()
        } else {
            match sw.rx.try_recv() {
                Ok(d) => Some(d),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            }
        };
        let sw = a.switching.take().unwrap();
        let Some(done) = done else {
            a.dead = Some(format!("server_unavailable: {}; failover failed", sw.cause));
            return;
        };
        self.install_switch(a, sw, done);
    }

    /// Wait for a failover, giving up when `cancelled` (false then).
    pub(super) fn wait_switch(&self, a: &mut Active, cancelled: &AtomicBool) -> bool {
        while a.switching.is_some() {
            if cancelled.load(Ordering::SeqCst) {
                return false;
            }
            let sw = a.switching.as_ref().unwrap();
            match sw.rx.recv_timeout(Duration::from_millis(20)) {
                Ok(done) => {
                    let sw = a.switching.take().unwrap();
                    self.install_switch(a, sw, done);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let sw = a.switching.take().unwrap();
                    a.dead = Some(format!("server_unavailable: {}; failover failed", sw.cause));
                }
            }
        }
        true
    }

    pub(super) fn install_switch(&self, a: &mut Active, sw: Switch, done: SwitchDone) {
        if let Some(n) = &done.load {
            a.diag.local_cold = true;
            a.diag.local_load_ms = Some(n.ms);
            a.diag.local_load_error = n.error.clone();
        }
        for (id, e) in &done.failures {
            self.note_failure(id, None, e, None);
        }
        a.fallbacks = done.rest;
        let Some(hop) = done.started else {
            a.dead = done
                .dead
                .or_else(|| Some(format!("server_unavailable: {}", sw.cause)));
            a.buffer = None;
            return;
        };
        // S5 at replay time: the config may have changed while connecting.
        if !self.ident_allowed(&mut self.state.lk(), &hop.ident, &a.cfg) {
            hop.backend.cancel();
            let cause =
                BackendError::new(Failure::CloudNotConfigured, "route turned off mid-session");
            return self.begin_switch(a, cause);
        }
        // Audio that arrived while the helper connected and replayed.
        let tail = sw.tail;
        let mut ok = true;
        for chunk in tail.chunks(murmur_protocol::RECOMMENDED_FRAME_SAMPLES * 10) {
            ok &= hop.backend.push_audio(chunk);
        }
        if let Some(ctx) = &a.last_ctx {
            hop.backend.set_context(ctx);
        }
        if hop.kind == EngineKind::Remote {
            let st = self.state.lk();
            a.route.server.get_or_insert_with(|| st.cfg.server.addr());
        }
        if hop.kind != EngineKind::Cloud {
            a.route.provider = None;
            a.route.model = None;
        } else if let Some(v) = &hop.ident.cloud {
            a.route.provider = Some(v.provider_id().into());
            a.route.model = Some(v.model());
        }
        a.route.engine = hop.kind.as_str().into();
        // Local never fails over: no buffer to keep.
        if hop.kind == EngineKind::Local || a.fallbacks.is_empty() {
            a.fallbacks.clear();
            a.buffer = None;
        }
        a.engine = Some(hop.backend);
        a.kind = hop.kind;
        a.ident = hop.ident;
        if !ok && a.kind != EngineKind::Local {
            let e = BackendError::new(Failure::Disconnected, "audio not accepted after failover");
            self.note_failure(&a.ident, None, &e, None);
            self.begin_switch(a, e);
        }
    }
}

/// The failover itself (helper thread): start the next usable hop, replay
/// the buffer into it (checking every push), set the last context.
/// `cfgs`: (the session config, what the server route gets, D36).
fn run_switch(
    f: Function,
    mut hops: VecDeque<Hop>,
    buf: Vec<i16>,
    cfgs: (&SessionConfig, &SessionConfig),
    ctx: Option<&FieldContext>,
    cancel: &AtomicBool,
    e: &BackendError,
) -> SwitchDone {
    let mut failures = Vec::new();
    let mut load: Option<LoadNote> = None;
    let dead = |m: String, failures, hops, load| SwitchDone {
        started: None,
        rest: hops,
        failures,
        dead: Some(m),
        load,
    };
    while let Some(hop) = hops.pop_front() {
        if cancel.load(Ordering::SeqCst) {
            return dead("cancelled".into(), failures, hops, load);
        }
        if let Some(z) = hop.lazy.as_ref().filter(|z| !z.ready()) {
            // D24: load the on-device engine now (the audio waits in the buffer).
            let (r, note) = z.ensure();
            if note.is_some() {
                load = note;
            }
            if let Err(err) = r {
                if hops.is_empty() {
                    let why = format!("couldn't load its speech model ({err})");
                    return dead(
                        format!(
                            "server_unavailable: {}",
                            speech_failed(f, Engine::Device, &why)
                        ),
                        failures,
                        hops,
                        load,
                    );
                }
                continue;
            }
            if cancel.load(Ordering::SeqCst) {
                return dead("cancelled".into(), failures, hops, load);
            }
        }
        if hop.kind == EngineKind::Local && !hop.backend.ready() {
            if hops.is_empty() {
                let why = murmur_core::engines::why("local_not_ready").unwrap_or_default();
                return dead(
                    format!(
                        "server_unavailable: {}",
                        speech_failed(f, Engine::Device, why)
                    ),
                    failures,
                    hops,
                    load,
                );
            }
            continue;
        }
        let mut cfg = if hop.kind == EngineKind::Remote {
            cfgs.1.clone()
        } else {
            cfgs.0.clone()
        };
        cfg.ring_capacity_samples = cfg.ring_capacity_samples.max(buf.len() + REPLAY_HEADROOM);
        match hop.backend.start_session(&cfg) {
            Ok(_) => {}
            Err(le) if hop.kind == EngineKind::Local => {
                let why = format!("failed ({})", le.message);
                return dead(
                    format!(
                        "server_unavailable: {}",
                        speech_failed(f, Engine::Device, &why)
                    ),
                    failures,
                    hops,
                    load,
                );
            }
            Err(le) => {
                failures.push((hop.ident, le));
                continue;
            }
        }
        let mut replayed = true;
        for chunk in buf.chunks(murmur_protocol::RECOMMENDED_FRAME_SAMPLES * 10) {
            if !hop.backend.push_audio(chunk) && hop.kind != EngineKind::Local {
                replayed = false;
                break;
            }
        }
        if !replayed {
            hop.backend.cancel();
            let e = BackendError::new(Failure::Disconnected, "audio not accepted after failover");
            failures.push((hop.ident, e));
            continue;
        }
        if let Some(ctx) = ctx {
            hop.backend.set_context(ctx);
        }
        if cancel.load(Ordering::SeqCst) {
            hop.backend.cancel();
            return dead("cancelled".into(), failures, hops, load);
        }
        return SwitchDone {
            started: Some(hop),
            rest: hops,
            failures,
            dead: None,
            load,
        };
    }
    dead(format!("server_unavailable: {e}"), failures, hops, load)
}
