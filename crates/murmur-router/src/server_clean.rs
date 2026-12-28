//! Server cleanup hop (D36): the configured murmur-server's LLM as one
//! [`Cleaner`] of the cleanup chain, through the remote backend's text-only
//! `clean` request. No network code here: the backend does the talking.
//!
//! Refuses fast ([`CleanError::Unavailable`]) when server cleanup is off or
//! not configured, its circuit is open, the server is known to have no LLM,
//! or the prompt carries no [`CleanPrompt::source`] to send, so the chain
//! moves on at once.
//!
//! "Known to have no LLM" comes from the backend's last `hello_ok`, which is
//! only renewed by a new connection. A "no" is therefore believed for the
//! health TTL (`server.health_ttl_s`) only: after it (or as soon as the
//! hello names another server build) it is stale, the hop is tried again
//! and one background `warm` re-reads the hello. A server that has `clean`
//! costs nothing extra.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use murmur_core::asr::AbortFlag;
use murmur_core::cleanup::{CleanError, CleanPrompt, CleanUsage, Cleaner, PromptScope};

use crate::router::{Circuit, LockExt};
use crate::{Backend, CircuitStatus, Failure};

pub(crate) struct ServerCleanState {
    /// The remote backend of the current server config; `None` = server
    /// cleanup is not wanted (not in the order, no server, no remote
    /// support in this build).
    pub backend: Option<Arc<dyn Backend>>,
    pub circuit: Circuit,
    /// Bumped when the server config changes: results of calls started
    /// before do not touch the new circuit.
    pub epoch: u64,
    /// How long a hello without `clean` is believed (`server.health_ttl_s`).
    pub ttl: Duration,
    /// Time source of the "no clean" expiry (tests fake it).
    pub now: Clock,
    /// Since when the current server build is known to have no `clean`.
    no_clean: Option<NoClean>,
    /// A background re-probe is running.
    probing: bool,
    /// Bumped whenever `no_clean` is cleared: the hello may be a new one.
    renewed: u64,
}

/// The time source of [`ServerClean`]'s "no clean" expiry.
pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

struct NoClean {
    /// `hello_ok.server`, e.g. `"murmur-server 0.12.0"`.
    build: String,
    since: Instant,
}

pub(crate) struct ServerClean {
    pub st: Arc<Mutex<ServerCleanState>>,
}

fn unavailable(why: &str) -> CleanError {
    CleanError::Unavailable(why.into())
}

impl ServerClean {
    pub fn new() -> Self {
        Self {
            st: Arc::new(Mutex::new(ServerCleanState {
                backend: None,
                circuit: Circuit::new(false),
                epoch: 0,
                ttl: Duration::from_secs(crate::ServerConfig::default().health_ttl_s),
                now: Arc::new(Instant::now),
                no_clean: None,
                probing: false,
                renewed: 0,
            })),
        }
    }

    pub fn backend(&self) -> Option<Arc<dyn Backend>> {
        self.st.lk().backend.clone()
    }

    /// Would a call be tried now? `hello` unknown or a stale "no clean"
    /// counts as yes (the call connects and finds out).
    pub fn ready(&self) -> bool {
        let b = {
            let st = self.st.lk();
            let Some(b) = st.backend.clone() else {
                return false;
            };
            if st.circuit.is_open(Instant::now()) {
                return false;
            }
            b
        };
        self.llm(&b) != Some(false)
    }

    /// `Some(has clean)` once the backend has seen a `hello_ok`; `None`
    /// also while a "no" is stale and being re-checked.
    pub fn server_llm(&self) -> Option<bool> {
        let b = self.backend()?;
        self.llm(&b)
    }

    /// D98: the cleanup model the server's last hello names (its title,
    /// else its id); `None` before a hello or from an older server.
    pub fn server_llm_model(&self) -> Option<String> {
        let m = self.backend()?.server_hello()?.models.cleanup?;
        m.name().map(str::to_owned)
    }

    /// D121: the AI server the server's last hello recommends; `None`
    /// before a hello, from an older server, or when it names none.
    pub fn server_ai_url(&self) -> Option<String> {
        Some(self.backend()?.server_hello()?.ai_server).filter(|u| !u.is_empty())
    }

    /// The last hello's answer, with a "no" expiring after the TTL or when
    /// the server build changes. A stale "no" starts one background
    /// re-probe and reads as unknown.
    fn llm(&self, b: &Arc<dyn Backend>) -> Option<bool> {
        // The backend's own lock: taken before ours, never inside it. So the
        // hello can be renewed between the two: read it again then, or an
        // old "no" would count as a new one.
        let (h, mut st) = loop {
            let seen = self.st.lk().renewed;
            let h = b.server_hello()?;
            let st = self.st.lk();
            if st.renewed == seen {
                break (h, st);
            }
        };
        if h.features
            .iter()
            .any(|f| f == murmur_protocol::FEATURE_CLEAN)
        {
            if st.no_clean.take().is_some() {
                st.renewed += 1;
            }
            return Some(true);
        }
        let now = (st.now)();
        let fresh = match &st.no_clean {
            Some(n) if n.build == h.server => now.saturating_duration_since(n.since) < st.ttl,
            _ => {
                st.no_clean = Some(NoClean {
                    build: h.server,
                    since: now,
                });
                true
            }
        };
        if fresh {
            return Some(false);
        }
        if !st.probing {
            st.probing = true;
            let (shared, b2, epoch) = (self.st.clone(), b.clone(), st.epoch);
            let spawned = std::thread::Builder::new()
                .name("server-clean-recheck".into())
                .spawn(move || {
                    // Reconnects when the old connection is gone (the
                    // server restarted), which renews the hello.
                    let _ = b2.warm();
                    let mut g = shared.lk();
                    g.probing = false;
                    g.renewed += 1;
                    if g.epoch == epoch {
                        g.no_clean = None;
                    }
                });
            if spawned.is_err() {
                st.probing = false;
            }
        }
        None
    }

    pub fn circuit_status(&self) -> Option<CircuitStatus> {
        let st = self.st.lk();
        st.backend
            .as_ref()
            .map(|_| st.circuit.status(Instant::now()))
    }

    pub fn reset_circuit(&self) {
        self.st.lk().circuit = Circuit::new(false);
    }

    /// The server let this key in (D254): a refused key or a lockout no
    /// longer holds. A back-off stays: it is about the cleanup itself.
    pub fn server_answered(&self) {
        let mut st = self.st.lk();
        if st.circuit.sticky || st.circuit.reason == Some(Failure::Throttled) {
            st.circuit = Circuit::new(false);
        }
    }

    fn settle(&self, epoch: u64, f: Option<(Failure, Option<u64>)>) {
        let mut st = self.st.lk();
        if st.epoch != epoch {
            return;
        }
        // The call read a current hello: a "no" counts from now.
        st.no_clean = None;
        st.renewed += 1;
        match f {
            None => {
                if !st.circuit.sticky {
                    st.circuit = Circuit::new(false);
                }
            }
            Some((f, after)) => {
                st.circuit.record(f, after, Instant::now());
            }
        }
    }
}

impl Cleaner for ServerClean {
    fn clean(&self, prompt: &CleanPrompt, deadline: Instant) -> Result<String, CleanError> {
        self.clean_metered(prompt, deadline, &AbortFlag::default())
            .0
    }

    fn clean_cancellable(
        &self,
        prompt: &CleanPrompt,
        deadline: Instant,
        cancel: &AbortFlag,
    ) -> Result<String, CleanError> {
        self.clean_metered(prompt, deadline, cancel).0
    }

    fn clean_metered(
        &self,
        prompt: &CleanPrompt,
        deadline: Instant,
        _cancel: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        let none = CleanUsage::default();
        let Some(src) = prompt.source.as_ref() else {
            return (Err(unavailable("no_source")), none);
        };
        let (backend, epoch) = {
            let st = self.st.lk();
            let Some(b) = st.backend.clone() else {
                return (
                    Err(unavailable(Failure::ServerNotConfigured.as_str())),
                    none,
                );
            };
            if st.circuit.is_open(Instant::now()) {
                return (Err(unavailable(Failure::CircuitOpen.as_str())), none);
            }
            (b, st.epoch)
        };
        if self.llm(&backend) == Some(false) {
            return (Err(unavailable("server_no_llm")), none);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return (Err(CleanError::Backend("timeout".into())), none);
        }
        let mut req = (**src).clone();
        req.timeout_ms = (left.as_millis() as u64).max(1);
        let usage = |model: Option<String>| CleanUsage {
            engine: Some("server".into()),
            model: model.or_else(|| self.server_llm_model()),
            ..Default::default()
        };
        match backend.clean_text(&req, deadline) {
            Ok(c) => {
                let mut u = usage(c.model.clone());
                // D216, D221: an older server ignored the user's summary
                // prompt, or the meeting's context.
                let hello = backend.server_hello().unwrap_or_default();
                let reads = |feature: &str| hello.features.iter().any(|f| f == feature);
                u.prompt_ignored =
                    req.summary_prompt.is_some() && !reads(murmur_protocol::FEATURE_SUMMARY_PROMPT);
                u.context_ignored = req.summary_context.is_some()
                    && !reads(murmur_protocol::FEATURE_SUMMARY_CONTEXT);
                match (c.text, c.error) {
                    (Some(t), _) => {
                        self.settle(epoch, None);
                        (Ok(t), u)
                    }
                    (None, e) => {
                        let e = e.unwrap_or_else(|| "server_error".into());
                        // The server answered: the connection is fine.
                        self.settle(epoch, None);
                        match e.as_str() {
                            "no_llm" => (Err(unavailable("server_no_llm")), none),
                            // D53: an older server without meeting tasks.
                            "no_summary" => (Err(unavailable("server_no_summary")), none),
                            // D229: an older server without questions.
                            "no_question" => (Err(unavailable("server_no_question")), none),
                            // D90: an older server without the translate task.
                            "no_translate" => (Err(unavailable("server_no_translate")), none),
                            "busy" | "too_large" => (Err(unavailable(&e)), none),
                            "llm_timeout" => (Err(CleanError::Backend("timeout".into())), u),
                            _ => (Err(CleanError::Backend(e)), u),
                        }
                    }
                }
            }
            Err(e) => {
                self.settle(epoch, Some((e.kind, e.retry_after_s)));
                let err = match e.kind {
                    Failure::Timeout | Failure::Disconnected => {
                        CleanError::Backend(e.kind.as_str().into())
                    }
                    k => unavailable(k.as_str()),
                };
                let u = match err {
                    CleanError::Backend(_) => usage(None),
                    CleanError::Unavailable(_) => none,
                };
                (Err(err), u)
            }
        }
    }

    /// The user's own machine: it may see everything the on-device LLM does.
    fn prompt_scope(&self) -> PromptScope {
        PromptScope::FULL
    }

    fn engine(&self) -> &'static str {
        "server"
    }

    /// Known to have no LLM (or switched off): the core skips the step.
    fn available(&self) -> bool {
        self.backend().is_some_and(|b| self.llm(&b) != Some(false))
    }

    /// Circuit closed too: an open circuit refuses at once, so a chain
    /// with the cloud after this hop is cloud-first in practice (D30).
    fn ready(&self) -> bool {
        ServerClean::ready(self)
    }

    /// The model the server's hello names, so a call that timed out (no
    /// answer to name one) still says which model it waited for.
    fn model(&self) -> Option<String> {
        self.server_llm_model()
    }
}
