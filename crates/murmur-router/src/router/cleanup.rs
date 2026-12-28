//! Cleanup and command routing: which cleaner runs, and its status.

use super::*;

impl Router {
    /// This build can clean up with provider `p` (D52).
    pub(super) fn cleanup_supported(&self, p: CloudProvider) -> bool {
        match p {
            CloudProvider::OpenRouter => self.cleanup_factory.is_some(),
            CloudProvider::LiteLlm => self.custom_cleanup_factory.is_some(),
        }
    }

    /// D200: the text gate of provider `p`.
    pub(super) fn text_gate(&self, p: CloudProvider) -> &Arc<Gate> {
        match p {
            CloudProvider::OpenRouter => &self.gate,
            CloudProvider::LiteLlm => &self.own_gate,
        }
    }

    /// Cloud text on provider `p` is supported and wanted by `cfg`.
    pub(super) fn cloud_text_on(&self, cfg: &RouterConfig, p: CloudProvider) -> bool {
        self.cleanup_supported(p) && cfg.cloud_text_wanted(p)
    }

    /// AI cleanup's cloud engine is supported and wanted by `cfg`.
    pub(super) fn cloud_cleanup_on(&self, cfg: &RouterConfig) -> bool {
        self.cloud_text_on(cfg, cfg.text_provider(Function::Cleanup))
    }

    /// D126: the cloud config of the provider `command_route` names, set as
    /// its provider whatever the D78 switch says, when this build supports
    /// it; `None` for the cleanup order or this device. The command gate
    /// checks its consent, key, budget and circuit per call. D121: the
    /// user's own AI server needs no consent (the typed address is it), so
    /// its text consent is taken as given for that address, unless a key
    /// is saved (`custom_key_saved`): then the recorded consent stays the
    /// key's binding to the host it was typed with. OpenRouter's consent
    /// is checked as recorded.
    pub(super) fn command_cloud(
        &self,
        cfg: &RouterConfig,
        custom_key_saved: bool,
    ) -> Option<CloudConfig> {
        let (provider, supported) = match cfg.effective_command_route() {
            CommandRoute::OwnServer => (
                CloudProvider::LiteLlm,
                self.custom_cleanup_factory.is_some(),
            ),
            CommandRoute::OpenRouter => (CloudProvider::OpenRouter, self.cleanup_factory.is_some()),
            CommandRoute::Cleanup | CommandRoute::Local => return None,
        };
        if !supported {
            return None;
        }
        let mut cloud = CloudConfig {
            provider,
            ..cfg.cloud.clone()
        };
        let cc = &mut cloud.custom_cleanup;
        if provider == CloudProvider::LiteLlm && !custom_key_saved && !cc.consent_ok() {
            cc.consent_host = cc.host();
            cc.consent_at_ms = 1;
        }
        Some(cloud)
    }

    /// Bring `gate` in line with `cloud` (its provider decides the
    /// factory and the key) and build its cleaner when `wanted`. `built` =
    /// what the gate's cleaner was built for.
    pub(super) fn sync_gate(
        &self,
        gate: &Gate,
        built: &mut Option<(CleanupView, Option<SecretString>)>,
        cloud: &CloudConfig,
        wanted: bool,
        key: Option<SecretString>,
    ) {
        let view = cloud.cleanup_view();
        let custom = !cloud.cleanup_needs_key();
        let key = key.filter(|k| !k.is_empty());
        let mut g = gate.st.lk();
        let view_changed = g.cfg.cleanup_view() != view;
        let key_changed = g.key != key;
        if view_changed || key_changed {
            g.circuit = Circuit::new(true);
            g.epoch += 1;
        }
        g.wanted = wanted;
        g.cfg = cloud.clone();
        g.budget = cloud.monthly_budget_usd;
        g.key = key.clone();
        // OpenRouter needs a key; a custom server may run without one.
        // A custom server without a model yet is not built (D52).
        let now = (cloud.cleanup_ready() && (custom || key.is_some())).then(|| (view, key.clone()));
        if !wanted || now.is_none() {
            g.inner = None;
            *built = None;
        } else if *built != now || g.inner.is_none() {
            g.inner = Some(if custom {
                let f = self
                    .custom_cleanup_factory
                    .as_ref()
                    .expect("custom cleanup factory");
                f(&cloud.custom_cleanup, cloud.cleanup_scope(), key.clone())
            } else {
                let f = self.cleanup_factory.as_ref().expect("cleanup factory");
                f(&cloud.openrouter, key.clone().expect("key"))
            });
            *built = now;
        }
    }

    /// The saved key of `provider`'s cleanup.
    pub(super) fn cleanup_key(st: &State, provider: CloudProvider) -> Option<SecretString> {
        match provider {
            CloudProvider::LiteLlm => st.custom_key_for(&st.cfg.cloud.custom_cleanup.base_url),
            CloudProvider::OpenRouter => st.cloud_key.clone(),
        }
    }

    /// Change only the cleanup part of the config (D28): `allow_cloud_cleanup`,
    /// `cleanup_order` and `cloud.openrouter.cleanup`. Errors as
    /// `RouterConfig::validate`.
    pub fn set_cleanup(
        &self,
        allow: bool,
        order: Vec<CleanupRoute>,
        cleanup: crate::cloud::CleanupConfig,
    ) -> Result<(), RouterError> {
        let mut cfg = self.config();
        cfg.allow_cloud_cleanup = allow;
        cfg.cleanup_order = order;
        cfg.cloud.openrouter.cleanup = cleanup;
        cfg.validate()?;
        self.update_config(cfg);
        Ok(())
    }

    /// Cloud cleanup state for the settings page (D28): whether it is on,
    /// why a call would be refused now, the circuit, model, timeout, the
    /// last call's usage and this month's cleanup cost.
    pub fn cleanup_status(&self) -> CleanupStatus {
        let (cfg, spent, server_down) = {
            let st = self.state.lk();
            let mut u = st.cloud_usage.lk();
            u.roll(&month_of(now_unix_ms()));
            (
                st.cfg.clone(),
                (u.cost_for(crate::cloud::PURPOSE_CLEANUP), u.custom_cost()),
                st.contact.newest.as_ref().is_some_and(|h| !h.ok),
            )
        };
        let p = cfg.text_provider(Function::Cleanup);
        let supported = self.cleanup_supported(p);
        let gate = self.text_gate(p);
        // D200: AI cleanup's engine's settings, not the stored provider's.
        let c = cfg.cloud_as(p);
        CleanupStatus {
            supported,
            enabled: supported && cfg.cloud_text_wanted(p),
            provider: p,
            host: c.cleanup_host(),
            order: cfg.effective_cleanup_order(),
            server_llm: self.server_clean.server_llm(),
            server_circuit: self.server_clean.circuit_status(),
            server_llm_model: (!server_down)
                .then(|| self.server_clean.server_llm_model())
                .flatten(),
            server_ai_url: self.server_clean.server_ai_url(),
            consent: c.cleanup_consent_ok(),
            blocked: supported
                .then(|| gate.not_ready().map(|f| f.as_str().to_string()))
                .flatten(),
            circuit: supported.then(|| gate.circuit_status()),
            model: c.cleanup_model().to_string(),
            timeout_ms: c.cleanup_timeout_ms(),
            last: gate.last(),
            month_cost_usd: crate::Usd(spent.0),
            custom_month_cost_usd: crate::Usd(spent.1),
        }
    }

    /// The pending one-time migration notice (D28 §2.1 rule 3), if any.
    pub fn cloud_notice(&self) -> Option<String> {
        self.state.lk().notice.clone()
    }

    /// The shell showed the notice; it is not returned again.
    pub fn ack_cloud_notice(&self) {
        self.state.lk().notice = None;
    }

    /// Bring the cleanup gate in line with the config, key and factory,
    /// and (re)install the cleanup plan on every in-process engine (local,
    /// on-demand local, cloud STT). Never on the server route.
    pub(super) fn refresh_cleanup(&self, st: &mut State) {
        // D200: one text gate per cloud engine.
        for p in [CloudProvider::OpenRouter, CloudProvider::LiteLlm] {
            let wanted = self.cloud_text_on(&st.cfg, p);
            let key = Self::cleanup_key(st, p);
            let slot = match p {
                CloudProvider::OpenRouter => &mut st.cleanup_built,
                CloudProvider::LiteLlm => &mut st.own_built,
            };
            let mut built = slot.take();
            self.sync_gate(
                self.text_gate(p),
                &mut built,
                &st.cfg.cloud_as(p),
                wanted,
                key,
            );
            match p {
                CloudProvider::OpenRouter => st.cleanup_built = built,
                CloudProvider::LiteLlm => st.own_built = built,
            }
        }
        let wanted = self.cloud_cleanup_on(&st.cfg);
        let cloud = st.cfg.cloud_as(st.cfg.text_provider(Function::Cleanup));
        let command = self.command_cloud(&st.cfg, st.custom_key.is_some());
        let key = command
            .as_ref()
            .and_then(|c| Self::cleanup_key(st, c.provider));
        let mut built = st.command_built.take();
        let cmd_cloud = command.clone().unwrap_or_else(|| cloud.clone());
        self.sync_gate(
            &self.command_gate,
            &mut built,
            &cmd_cloud,
            command.is_some(),
            key,
        );
        st.command_built = built;
        self.refresh_server_clean(st);
        st.cleanup_plan = Some(self.plan(&st.cfg, false));
        // D167: a cloud entry that isn't set up is skipped, like AI
        // cleanup's (`RouterConfig::engine`).
        let cloud_set_up = cloud.cleanup_ready();
        // `effective_cleanup_order`, so an explicit D167 cleanup engine counts.
        let legacy: Vec<CleanupRoute> = st
            .cfg
            .effective_cleanup_order()
            .into_iter()
            .filter(|r| *r != CleanupRoute::Server)
            .filter(|r| *r != CleanupRoute::Cloud || cloud_set_up)
            .collect();
        st.command_plan = match st.cfg.effective_command_route() {
            _ if st.cfg.commands_off() => None,
            CommandRoute::Cleanup => wanted.then(|| self.legacy_plan(&legacy, cloud.provider)),
            CommandRoute::Local => Some(Arc::new(|base| base) as CleanupPlan),
            CommandRoute::OwnServer | CommandRoute::OpenRouter => {
                // Not set up (no address / model): nothing to run on.
                let gate = command
                    .as_ref()
                    .is_some_and(|c| c.cleanup_ready())
                    .then(|| self.command_gate.clone() as Arc<dyn Cleaner>);
                Some(Arc::new(move |_| gate.clone()) as CleanupPlan)
            }
        };
        let plan = st.cleanup_plan.clone();
        for b in [
            st.local.clone(),
            st.lazy.clone().map(|z| z as Arc<dyn Backend>),
            st.cloud.as_ref().map(|(_, b)| b.clone()),
        ]
        .into_iter()
        .flatten()
        {
            if b.kind() != EngineKind::Remote {
                b.install_cleanup(plan.clone());
            }
        }
    }

    /// Point the server cleanup hop at the remote backend of the current
    /// server config, or switch it off (D36): wanted when `server` is in
    /// the cleanup order, a server is configured and this build has remote
    /// support.
    pub(super) fn refresh_server_clean(&self, st: &mut State) {
        // Explicitly listed only: an empty (pre-D36) order never sends
        // text to the server outside its own sessions.
        let wanted = self.remote_factory.is_some()
            && st.cfg.server.is_configured()
            && (st.cfg.chosen_for_text(Engine::Server)
                || !st.cfg.cleanup_pre_d36()
                    && st
                        .cfg
                        .effective_cleanup_order()
                        .contains(&CleanupRoute::Server));
        let backend = wanted.then(|| self.remote_for(st));
        let mut g = self.server_clean.st.lk();
        g.ttl = Duration::from_secs(st.cfg.server.health_ttl_s);
        let same = match (&g.backend, &backend) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            g.epoch += 1;
        }
        g.backend = backend;
    }

    /// The dictation cleaner for an engine with built-in cleaner `base`.
    /// D167: one engine, the first of the cleanup order that is set up
    /// ([`FirstAvailable`]): the on-device LLM (`base`, when loaded), the
    /// server (configured and not known to lack an AI model) or the cloud
    /// gate (allowed, and the own AI server has its address and model).
    /// When it fails, nothing else is tried. With `skip_server` (the server
    /// was meant to clean this server-route dictation and could not) the
    /// server is an [`EngineUnavailable`] naming it. Nothing set up but a
    /// `base` loaded: [`NoCleanup`] (the user switched the on-device LLM
    /// off too). The pre-D36 empty order keeps its chain.
    pub(super) fn plan(&self, cfg: &crate::RouterConfig, skip_server: bool) -> CleanupPlan {
        self.plan_for(
            cfg,
            skip_server,
            Function::Cleanup,
            cfg.effective_cleanup_order(),
        )
    }

    /// [`Self::plan`] for text function `f` over `order` (D90:
    /// translation's, the device last). D178: `f` explicitly on a cloud
    /// engine that isn't set up fails naming it, never skipped.
    fn plan_for(
        &self,
        cfg: &crate::RouterConfig,
        skip_server: bool,
        f: Function,
        order: Vec<CleanupRoute>,
    ) -> CleanupPlan {
        // D178: off for want of its OpenRouter OK: fail saying so, not silently raw.
        if cfg.functions_unconsented.contains(&f) {
            let u = EngineUnavailable::with(Engine::OpenRouter, cfg.no_engine(f));
            return Arc::new(move |_| Some(u.clone()));
        }
        // D200: `f`'s own cloud engine.
        let p = cfg.text_provider(f);
        let cloud = cfg.cloud_as(p);
        let chosen = cfg.functions.get(f).filter(|e| e.is_cloud());
        let fails = |why| chosen.map(|e| EngineUnavailable::named(f, e, why));
        let gate = (self.cloud_text_on(cfg, p) && cloud.cleanup_ready())
            .then(|| self.text_gate(p).clone() as Arc<dyn Cleaner>);
        let gate = if chosen.is_some() && cloud.key_elsewhere() {
            fails("has no key saved")
        } else {
            gate.or_else(|| fails("isn't set up"))
        };
        let backend = self.server_clean.backend().is_some();
        let server: Option<Arc<dyn Cleaner>> = match skip_server {
            false => backend.then(|| self.server_clean.clone() as Arc<dyn Cleaner>),
            true => (backend && self.server_clean.server_llm() != Some(false))
                .then(|| EngineUnavailable::cleaner(Engine::Server)),
        };
        let pre_d36 = cfg.cleanup_pre_d36();
        Arc::new(move |base: Option<Arc<dyn Cleaner>>| {
            let hops: Vec<Arc<dyn Cleaner>> = order
                .iter()
                .filter_map(|r| match r {
                    CleanupRoute::Local => base.clone(),
                    CleanupRoute::Server if pre_d36 && skip_server => None,
                    CleanupRoute::Server => server.clone(),
                    CleanupRoute::Cloud => gate.clone(),
                })
                .collect();
            let one = if pre_d36 {
                ChainCleaner::build(hops)
            } else {
                FirstAvailable::build(hops)
            };
            one.or_else(|| {
                base.is_some()
                    .then(|| Arc::new(NoCleanup) as Arc<dyn Cleaner>)
            })
        })
    }

    /// Does the server clean the dictations it transcribes (D36)? Yes when
    /// it is the first engine in the cleanup order that is available now
    /// (on-device LLM loaded; cloud cleanup allowed and not refused;
    /// server cleanup wanted with a closed circuit and an LLM, or not yet
    /// known). Then a server-route session is one pass; otherwise the
    /// server skips its LLM and the client cleans the transcript.
    pub(super) fn server_cleans(&self, st: &State) -> bool {
        if st.cfg.cleanup_pre_d36() {
            // Pre-D36: the server cleans its own sessions.
            return true;
        }
        // D167: only when the server is AI cleanup's engine.
        let local = st.warm_local().and_then(|l| l.llm_cleaner()).is_some();
        let server_ai = self.server_clean.server_llm() != Some(false);
        st.cfg.engine_now(Function::Cleanup, local, server_ai) == Some(Engine::Server)
            && self.server_clean.ready()
    }

    /// The cleaner that re-cleans a server-route result on the client
    /// (D36), or `None` when the server's own result stands: the server
    /// cleaned (or skipped an already clean text), or there is nothing to
    /// clean. When the server was meant to clean but could not (no LLM,
    /// timeout, error) the rest of the order (without the server) cleans.
    pub(super) fn refinish_cleaner(
        &self,
        a: &Active,
        r: &CommitResult,
    ) -> Option<Option<Arc<dyn Cleaner>>> {
        if a.cfg.cleanup_level == CleanupLevel::None
            || matches!(r.status, CommitStatus::Empty | CommitStatus::Error)
        {
            return None;
        }
        if a.server_cleans
            && (r.status == CommitStatus::Formatted
                || r.fallback_reason.as_deref() == Some("llm_skipped_clean"))
        {
            return None;
        }
        let (cfg, base) = {
            let st = self.state.lk();
            (
                st.cfg.clone(),
                st.warm_local().and_then(|l| l.llm_cleaner()),
            )
        };
        if cfg.cleanup_pre_d36() {
            // Pre-D36: the server's result stands.
            return None;
        }
        Some(self.plan(&cfg, a.server_cleans)(base))
    }

    /// Command Mode's cleaner for `order` (D28 §2.5, local/cloud only).
    /// D167: one engine, the first of `order` that can run: the on-device
    /// LLM when `base` is loaded (`None` here: the caller uses `base`),
    /// else the cloud gate. A cloud that fails is not followed by `base`.
    pub(super) fn legacy_plan(&self, order: &[CleanupRoute], p: CloudProvider) -> CleanupPlan {
        let gate: Arc<dyn Cleaner> = self.text_gate(p).clone();
        let order = order.to_vec();
        Arc::new(move |base: Option<Arc<dyn Cleaner>>| {
            let first = order
                .iter()
                .find(|r| **r == CleanupRoute::Cloud || base.is_some());
            (first == Some(&CleanupRoute::Cloud)).then(|| gate.clone())
        })
    }

    /// The cleaner a one-off LLM request outside a dictation should use
    /// (Command Mode, `murmur_core::command`): the same route as dictation
    /// cleanup. `base` is the shell's on-device LLM, if loaded. With cloud
    /// cleanup wanted (consent, key, `cloud` in `cleanup_order`) this is
    /// the cleanup plan applied to `base`, so the gate's consent, budget
    /// and circuit checks apply per call; otherwise `base` alone. D126: with
    /// `command_route` set to one engine, that engine alone (`None` when it
    /// can't run; [`Self::command_unavailable`] says why), never another.
    pub fn command_cleaner(&self, base: Option<Arc<dyn Cleaner>>) -> Option<Arc<dyn Cleaner>> {
        let (plan, route, off) = {
            let st = self.state.lk();
            (
                st.command_plan.clone(),
                st.cfg.effective_command_route(),
                st.cfg.commands_off(),
            )
        };
        match plan {
            _ if off => None,
            Some(p) if route != CommandRoute::Cleanup => p(base),
            Some(p) => p(base.clone()).or(base),
            None => base,
        }
    }

    /// D126: why the engine `command_route` names can't run a command now,
    /// as a sentence for the shell's bar; `None` when it can (or the route
    /// is the cleanup order). `local` = the shell's on-device LLM is loaded
    /// or loading; `this_device` = what the shell calls it ("this PC"). A
    /// refusal the gate decides per call (circuit, budget) is left to the
    /// call.
    pub fn command_unavailable(&self, local: bool, this_device: &str) -> Option<String> {
        let (cfg, custom_key_saved) = {
            let st = self.state.lk();
            (st.cfg.clone(), st.custom_key.is_some())
        };
        if cfg.commands_off() {
            return Some(cfg.no_engine(Function::Commands));
        }
        let name = match cfg.effective_command_route() {
            CommandRoute::Cleanup => return None,
            CommandRoute::Local if local => return None,
            CommandRoute::Local => {
                return Some(format!(
                    "Commands and transforms are set to the AI model on {this_device}, which isn't on. {CHOOSE_ANOTHER}"
                ))
            }
            CommandRoute::OwnServer => "the AI server",
            CommandRoute::OpenRouter => "OpenRouter",
        };
        let Some(cloud) = self.command_cloud(&cfg, custom_key_saved) else {
            return Some(format!(
                "Commands and transforms are set to {name}, which this build can't reach. {CHOOSE_ANOTHER}"
            ));
        };
        let why = if !cloud.cleanup_ready() {
            "isn't set up"
        } else if cloud.key_elsewhere() {
            "has no key saved"
        } else if !cloud.cleanup_consent_ok() {
            "has no permission to get your text yet"
        } else if self.command_gate.not_ready() == Some(Failure::CloudCleanupNotConfigured) {
            // Only a missing OpenRouter key is left.
            "has no key saved"
        } else {
            return None;
        };
        Some(format!(
            "Commands and transforms are set to {name}, which {why}. {CHOOSE_ANOTHER}"
        ))
    }

    /// D53: the user's cleanup order as one cleaner for a long text task
    /// outside a dictation (meeting summaries, `murmur_core::summary`): the
    /// on-device LLM `base` (when loaded and listed), the server (when
    /// listed and configured) and the cloud gate (when listed and allowed,
    /// with its consent, key, budget and circuit checked per call), in
    /// the order the user set; switched-off entries are left out. `None` =
    /// nothing to run on. Unlike [`Self::command_cleaner`] the server is
    /// included.
    pub fn cleanup_cleaner(&self, base: Option<Arc<dyn Cleaner>>) -> Option<Arc<dyn Cleaner>> {
        self.function_cleaner(Function::Cleanup, base)
    }

    /// D171: [`Self::cleanup_cleaner`] for the text function `f`
    /// (summaries, translate): its explicit engine, else its order
    /// ([`RouterConfig::function_order`]).
    pub fn function_cleaner(
        &self,
        f: Function,
        base: Option<Arc<dyn Cleaner>>,
    ) -> Option<Arc<dyn Cleaner>> {
        let cfg = self.state.lk().cfg.clone();
        let cl = self.plan_for(&cfg, false, f, cfg.function_order(f))(base)?;
        // Everything off but a loaded on-device model: no engine.
        cl.available().then_some(cl)
    }

    /// D90: translation (`murmur_core::translate::run`) for a shell whose
    /// local engine the router owns (Android `nativeTranslate`): the
    /// dictation cleanup route ([`Self::cleanup_cleaner`]: the order the
    /// user set, server included, every hop with its own consent, budget
    /// and circuit checks), which `translate::run` tries with the server and
    /// cloud first. The on-device LLM is the warm local engine's; a cold
    /// on-demand engine (D24) is loaded only when nothing else could
    /// answer. Blocking (LLM calls bounded by `timeout`, plus a possible
    /// model load). `dictionary` = the user's, for the terms the prompt
    /// names (D64).
    pub fn translate(
        &self,
        req: &murmur_core::translate::Request,
        timeout: std::time::Duration,
    ) -> Result<murmur_core::translate::Translation, murmur_core::translate::TranslateError> {
        let cfg = self.state.lk().cfg.clone();
        if Function::Translate.off_in(&cfg.functions) {
            return Err(murmur_core::translate::TranslateError::Engine(
                cfg.no_engine(Function::Translate),
            ));
        }
        let plan = self.plan_for(
            &cfg,
            false,
            Function::Translate,
            cfg.function_order(Function::Translate),
        );
        let route = |b| plan(b).filter(|c| c.available());
        let base = self.one_off_llm(&req.text, route);
        murmur_core::translate::run(route(base), req, timeout)
    }

    /// The on-device LLM for a one-off request outside a dictation
    /// (Command Mode, translation): the warm local engine's; a cold
    /// on-demand engine (D24) is loaded only when `route(None)` (the route
    /// without it) has nothing to run on and there is `input` to work on.
    pub(super) fn one_off_llm(
        &self,
        input: &str,
        route: impl Fn(Option<Arc<dyn Cleaner>>) -> Option<Arc<dyn Cleaner>>,
    ) -> Option<Arc<dyn Cleaner>> {
        let (warm, cold) = {
            let st = self.state.lk();
            (st.warm_local(), st.cold_local())
        };
        let base = warm.and_then(|l| l.llm_cleaner());
        if base.is_some() || route(None).is_some() || input.trim().is_empty() {
            return base;
        }
        cold.and_then(|z| z.ensure().0.ok().and_then(|l| l.llm_cleaner()))
    }

    /// Load 3: hold the warm local engine's on-device LLM for the next
    /// local load (`MurmurCore::keep_llm`), before the shell frees this
    /// router for a language switch. Whether there was one.
    pub fn keep_llm(&self) -> bool {
        let local = self.state.lk().warm_local();
        local.is_some_and(|l| l.keep_llm())
    }

    /// Command Mode (`murmur_core::command::run`) for a shell whose local
    /// engine the router owns (Android, `nativeCommand`): the base LLM is
    /// the warm local engine's on-device model, then [`Self::command_cleaner`]
    /// applies the cleanup route (cloud first / local first, consent,
    /// budget). A
    /// cold on-demand engine (D24) is loaded only when nothing else could
    /// answer. The server route never runs commands. D126: an engine
    /// `command_route` names that can't run is [`Self::command_unavailable`]'s
    /// sentence (`this_device` = what the shell calls itself, "this phone"),
    /// never another engine. Blocking (LLM call, bounded by `timeout`, plus
    /// a possible model load).
    pub fn command(
        &self,
        instruction: &str,
        selected: Option<&str>,
        timeout: std::time::Duration,
        this_device: &str,
    ) -> Result<murmur_core::command::CommandOutput, murmur_core::command::CommandError> {
        let base = self.one_off_llm(instruction, |b| self.command_cleaner(b));
        if let Some(why) = self.command_unavailable(base.is_some(), this_device) {
            return Err(murmur_core::command::CommandError::Unavailable(why));
        }
        murmur_core::command::run(self.command_cleaner(base), instruction, selected, timeout)
    }

    /// A plugin's AI step (`murmur_core::actions::run_interpret`) on the
    /// same engine as [`Self::command`] (D128, like Windows' transforms'
    /// route): a chosen engine that can't run is
    /// `InterpretError::Unavailable` with [`Self::command_unavailable`]'s
    /// sentence, never another engine. Blocking (≤ `timeout` plus a
    /// possible model load).
    pub fn interpret(
        &self,
        instruction: &str,
        fields: &[murmur_core::actions::Field],
        today: murmur_core::insights::LocalDate,
        text: &str,
        timeout: std::time::Duration,
        this_device: &str,
    ) -> Result<serde_json::Map<String, serde_json::Value>, murmur_core::actions::InterpretError>
    {
        let base = self.one_off_llm(text, |b| self.command_cleaner(b));
        if let Some(why) = self.command_unavailable(base.is_some(), this_device) {
            return Err(murmur_core::actions::InterpretError::Unavailable(why));
        }
        murmur_core::actions::run_interpret(
            self.command_cleaner(base),
            instruction,
            fields,
            today,
            text,
            timeout,
        )
    }
}
