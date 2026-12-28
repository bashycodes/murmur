//! Commit: deadlines, cleanup budget, finishing a remote result.

use super::*;

impl Router {
    pub(super) fn commit_active(
        &self,
        a: &mut Active,
        rx: &mpsc::Receiver<CommitMsg>,
        tx: &mpsc::Sender<CommitMsg>,
        cancelled: &AtomicBool,
    ) -> CommitResult {
        let cancelled_result = |a: &Active| error_result("cancelled", Some(a.route.clone()));
        loop {
            if cancelled.load(Ordering::SeqCst) {
                return cancelled_result(a);
            }
            if a.switching.is_some() && !self.wait_switch(a, cancelled) {
                return cancelled_result(a);
            }
            if let Some(msg) = a.dead.clone() {
                return error_result(msg, Some(a.route.clone()));
            }
            let engine = a.engine.clone().expect("live session has an engine");
            let deadline = if a.kind == EngineKind::Local {
                far_deadline()
            } else {
                if let Some(e) = a.relevant_failure(engine.session_failure()) {
                    let e = normalize_mid_session(e);
                    self.note_failure(&a.ident, Some(a.contact), &e, engine.server_hello());
                    self.begin_switch(a, e);
                    continue;
                }
                let audio_ms = a.samples * 1000 / SAMPLE_RATE as u64;
                self.commit_deadline(a.kind, audio_ms, &a.cfg)
            };
            // The engine commits on a helper thread so `cancel()` can stop
            // the wait (and tell the engine) at any time.
            if let Some(c) = self
                .committing
                .lk()
                .as_mut()
                .filter(|c| std::ptr::eq(Arc::as_ptr(&c.cancelled), cancelled))
            {
                c.engine = Some(engine.clone());
            }
            if cancelled.load(Ordering::SeqCst) {
                engine.cancel();
                return cancelled_result(a);
            }
            let n = self.state.lk().next_contact();
            let (e2, tx2) = (engine.clone(), tx.clone());
            std::thread::Builder::new()
                .name("murmur-router-commit".into())
                .spawn(move || {
                    let _ = tx2.send(CommitMsg::Done(Box::new(e2.commit(deadline))));
                })
                .expect("spawn commit thread");
            let out = match rx.recv() {
                Ok(CommitMsg::Done(r)) => *r,
                Ok(CommitMsg::Cancelled) | Err(_) => return cancelled_result(a),
            };
            if cancelled.load(Ordering::SeqCst) {
                return cancelled_result(a);
            }
            if a.kind == EngineKind::Local {
                return finish(out, &a.route);
            }
            match out {
                Ok(r) => return self.finish_remote(a, n, r),
                Err(e) => {
                    // `begin_switch` cancels the failed session.
                    self.note_failure(&a.ident, Some(n), &e, engine.server_hello());
                    self.begin_switch(a, e);
                }
            }
        }
    }

    pub(super) fn commit_deadline(
        &self,
        kind: EngineKind,
        audio_ms: u64,
        cfg: &SessionConfig,
    ) -> Instant {
        let st = self.state.lk();
        let ms = match kind {
            EngineKind::Cloud => {
                let base = st.cloud.as_ref().map_or(6000, |(v, _)| v.timeout_base_ms());
                // D28: the cloud cleanup has its own timeout.
                // D36: the whole cleanup chain may run (one budget per
                // engine in the order).
                let llm = self.cleanup_budget_ms(&st, cfg.llm_timeout_ms);
                let d = Duration::from_millis(base + audio_ms / 2 + llm);
                return Instant::now() + d.min(CLOUD_DEADLINE_MAX);
            }
            _ => st.cfg.server.commit_timeout_base_ms + audio_ms * 3 / 10 + cfg.llm_timeout_ms,
        };
        Instant::now() + Duration::from_millis(ms)
    }

    /// Time the cleanup chain may take: one `session_ms` per on-device /
    /// server hop, the cloud cleanup timeout for the cloud (D36).
    pub(super) fn cleanup_budget_ms(&self, st: &State, session_ms: u64) -> u64 {
        let cloud = self.cloud_cleanup_on(&st.cfg);
        let server = self.server_clean.backend().is_some();
        let ms: u64 = st
            .cfg
            .effective_cleanup_order()
            .iter()
            .map(|r| match r {
                CleanupRoute::Local => session_ms,
                CleanupRoute::Server if server => session_ms,
                CleanupRoute::Cloud if cloud => st
                    .cfg
                    .cloud_as(st.cfg.text_provider(Function::Cleanup))
                    .cleanup_timeout_ms(),
                _ => 0,
            })
            .sum();
        ms.max(session_ms)
    }

    /// A remote/cloud backend produced the (final) result. D36: a server
    /// result is re-cleaned on the client when another engine comes first
    /// in the cleanup order, or the server could not clean it. `n`: when the
    /// commit started.
    pub(super) fn finish_remote(&self, a: &Active, n: u64, mut r: CommitResult) -> CommitResult {
        let mut engine = if a.kind == EngineKind::Remote {
            "server"
        } else {
            "local"
        };
        if a.kind == EngineKind::Remote {
            if let Some(cl) = self.refinish_cleaner(a, &r) {
                let ctx = a.last_ctx.clone().unwrap_or_default();
                // Keeps the server's route info (taken below).
                r = murmur_core::refinish(&a.cfg, &ctx, cl, r);
                engine = "local";
            }
        }
        // The backend's own lock: taken before the router's.
        let hello = a.engine.as_ref().and_then(|b| b.server_hello());
        let mut st = self.state.lk();
        let mut route = a.route.clone();
        let rr = r.route.take();
        match a.kind {
            EngineKind::Cloud => {
                // Success closes a half-open circuit.
                if !st.cloud_circuit.sticky {
                    st.cloud_circuit = Circuit::new(true);
                }
                if let Some(rr) = rr {
                    route.provider = rr.provider.or(route.provider);
                    route.model = rr.model.or(route.model);
                    route.billed_audio_ms = rr.billed_audio_ms;
                    route.cost_usd = rr.cost_usd;
                    route.cost_estimated = rr.cost_estimated;
                }
                if let (Some(id), Some(ms)) = (route.provider.clone(), route.billed_audio_ms) {
                    let mut u = st.cloud_usage.lk();
                    u.roll(&month_of(now_unix_ms()));
                    u.record(
                        &id,
                        ms,
                        route.cost_usd,
                        route.cost_estimated.unwrap_or(false),
                    );
                }
            }
            _ => {
                if let Some(server) = &a.ident.server {
                    self.server_answered(&mut st, server, n, hello);
                }
                if let Some(rr) = rr {
                    route.rtt_ms = rr.rtt_ms.or(route.rtt_ms);
                    route.queue_ms = rr.queue_ms.or(route.queue_ms);
                    route.server_core = rr.server_core.or(route.server_core);
                    route.server = rr.server.or(route.server);
                }
            }
        }
        llm_into_route(&r, &mut route, engine);
        r.route = Some(route);
        r
    }
}
