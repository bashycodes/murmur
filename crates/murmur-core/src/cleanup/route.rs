//! Cleaners that wrap other cleaners: primary + fallback, and the ordered chain.

use super::*;

/// D30: (cloud AI cleanup, on-device LLM for the fallback pipeline).
pub type AiParts = (Arc<dyn Cleaner>, Option<Arc<dyn Cleaner>>);

/// Minimum time left before the deadline for [`RoutedCleaner`] to try its
/// fallback after a fast failure of the primary (D28 §2.5).
pub const MIN_FALLBACK_MS: u64 = 800;

/// Primary + optional fallback cleaner (D28 §2.5; no network code). The
/// fallback runs only when the primary fails *fast*
/// ([`CleanError::Unavailable`]) and at least `min_fallback_ms` remain. A
/// timeout, a backend error or an empty answer is final: the core then
/// uses the deterministic text, as with a single cleaner.
pub struct RoutedCleaner {
    pub primary: Arc<dyn Cleaner>,
    pub fallback: Option<Arc<dyn Cleaner>>,
    pub min_fallback_ms: u64,
}

impl RoutedCleaner {
    pub fn new(primary: Arc<dyn Cleaner>, fallback: Option<Arc<dyn Cleaner>>) -> Self {
        Self {
            primary,
            fallback,
            min_fallback_ms: MIN_FALLBACK_MS,
        }
    }
}

impl Cleaner for RoutedCleaner {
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
        cancel: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        let (r, u) = failed_by(
            &*self.primary,
            self.primary.clean_metered(prompt, deadline, cancel),
        );
        let Err(CleanError::Unavailable(_)) = &r else {
            return (r, u);
        };
        let Some(fb) = &self.fallback else {
            return (r, u);
        };
        let left = deadline.saturating_duration_since(Instant::now());
        if left < Duration::from_millis(self.min_fallback_ms) || cancel.is_set() {
            return (r, u);
        }
        failed_by(&**fb, fb.clean_metered(prompt, deadline, cancel))
    }

    fn prefill(&self, prompt: &CleanPrompt) {
        self.primary.prefill(prompt);
        if let Some(f) = &self.fallback {
            f.prefill(prompt);
        }
    }

    fn cancel_prefill(&self) {
        self.primary.cancel_prefill();
        if let Some(f) = &self.fallback {
            f.cancel_prefill();
        }
    }

    fn info_json(&self) -> Option<String> {
        self.primary
            .info_json()
            .or_else(|| self.fallback.as_ref().and_then(|f| f.info_json()))
    }

    fn prompt_scope(&self) -> PromptScope {
        let p = self.primary.prompt_scope();
        match &self.fallback {
            Some(f) => p.intersect(f.prompt_scope()),
            None => p,
        }
    }

    fn engine(&self) -> &'static str {
        self.primary.engine()
    }

    fn model(&self) -> Option<String> {
        self.primary.model()
    }

    fn destination(&self) -> Option<String> {
        self.primary.destination()
    }

    fn timeout_ms(&self) -> Option<u64> {
        self.primary.timeout_ms()
    }

    fn estimate_cost_usd(&self, prompt: &CleanPrompt) -> Option<f64> {
        self.primary.estimate_cost_usd(prompt)
    }

    fn ai_parts(&self) -> Option<AiParts> {
        (self.primary.engine() == "cloud").then(|| (self.primary.clone(), self.fallback.clone()))
    }
}

/// D173: an error from hop `c` names `c` (or the hop inside it that
/// failed, when `c` is itself a chain).
fn failed_by(
    c: &dyn Cleaner,
    (r, mut u): (Result<String, CleanError>, CleanUsage),
) -> (Result<String, CleanError>, CleanUsage) {
    if r.is_err() && u.failed_by.is_none() {
        u.failed_by = Some(FailedBy::of(c));
    }
    (r, u)
}

/// D30: split the active cleaner into (cloud AI cleanup, on-device LLM for
/// the fallback pipeline). `None` when no cloud backend is involved: the
/// core then runs today's pipeline (fallback rules, local LLM) unchanged.
/// A bare cloud cleaner gives (itself, `None`): on failure the fallback
/// rules alone.
pub fn ai_split(cl: &Arc<dyn Cleaner>) -> Option<AiParts> {
    if let Some(p) = cl.ai_parts() {
        return Some(p);
    }
    (cl.engine() == "cloud").then(|| (cl.clone(), None))
}

/// The engine (`"local"` | `"server"` | `"cloud"`) that would clean first
/// with `cl`: a chain's first hop that is [`Cleaner::ready`] (its first
/// hop when none is), a single backend's own [`Cleaner::engine`].
pub fn first_ready_engine(cl: &Arc<dyn Cleaner>) -> &'static str {
    match cl.chain_hops() {
        Some(hops) => hops
            .iter()
            .find(|h| h.ready())
            .or(hops.first())
            .map_or(cl.engine(), first_ready_engine),
        None => cl.engine(),
    }
}

/// `cl` without its on-device hops (engine `"local"`), or `None` when
/// nothing else is left. Owner decision 2026-11-02 (D43): D27's "already
/// clean" skip is for the on-device LLM only, so a tidy dictation still
/// goes to the server / cloud, but never falls through to the on-device
/// LLM when they fail.
pub fn off_device(cl: &Arc<dyn Cleaner>) -> Option<Arc<dyn Cleaner>> {
    match cl.chain_hops() {
        Some(hops) => ChainCleaner::build(hops.iter().filter_map(off_device).collect()),
        None => (cl.engine() != "local").then(|| cl.clone()),
    }
}

/// D90: `cl` with its on-device hops (engine `"local"`) moved after the
/// others, keeping each group's order: the server and the cloud are tried
/// first, the on-device LLM only when they cannot answer. A single backend
/// is returned as it is; a chain keeps its `min_fallback_ms`.
pub fn off_device_first(cl: &Arc<dyn Cleaner>) -> Arc<dyn Cleaner> {
    let (Some(hops), Some(min_fallback_ms)) = (cl.chain_hops(), cl.chain_min_fallback_ms()) else {
        return cl.clone();
    };
    let (local, other): (Vec<_>, Vec<_>) =
        hops.iter().cloned().partition(|h| h.engine() == "local");
    Arc::new(ChainCleaner {
        hops: other.into_iter().chain(local).collect(),
        min_fallback_ms,
    })
}

/// D36: the user's cleanup order as one cleaner: hops (on-device LLM,
/// own server, cloud) tried in order. A hop that fails — refused up front
/// ([`CleanError::Unavailable`]), an error, or no answer within its share
/// of the time — hands over to the next while at least
/// `min_fallback_ms` are left. An answer is final and used as given, as
/// with a single cleaner.
///
/// Time: the core gives the chain [`Cleaner::budget_ms`] = the sum of the
/// hops' budgets; each hop but the last gets its own budget, the last
/// whatever is left. Prompt: built with the union of the hops' scopes and
/// rebuilt from [`CleanPrompt::source`] for a hop with a narrower one; a
/// hop whose scope does not cover the prompt is skipped when there is no
/// source to rebuild from (nothing it may not see is ever sent).
pub struct ChainCleaner {
    hops: Vec<Arc<dyn Cleaner>>,
    pub min_fallback_ms: u64,
}

impl ChainCleaner {
    pub fn new(hops: Vec<Arc<dyn Cleaner>>) -> Self {
        Self {
            hops,
            min_fallback_ms: MIN_FALLBACK_MS,
        }
    }

    /// No hop: `None`; one hop: that cleaner itself; more: a chain.
    pub fn build(mut hops: Vec<Arc<dyn Cleaner>>) -> Option<Arc<dyn Cleaner>> {
        match hops.len() {
            0 => None,
            1 => hops.pop(),
            _ => Some(Arc::new(Self::new(hops))),
        }
    }

    pub fn hops(&self) -> &[Arc<dyn Cleaner>] {
        &self.hops
    }

    /// The prompt `hop` may get, or `None` when it would see more than
    /// its scope allows and there is no source to narrow it from.
    fn prompt_for(&self, hop: &Arc<dyn Cleaner>, p: &CleanPrompt) -> Option<CleanPrompt> {
        let want = hop.prompt_scope();
        match &p.source {
            Some(src) if want.covers(src.scope) => Some(p.clone()),
            Some(src) => Some(src.prompt_for(want)),
            None if want.covers(self.prompt_scope()) => Some(p.clone()),
            None => None,
        }
    }
}

/// Run one chain hop until `hop_deadline`, on its own thread when that is
/// before the chain's deadline (the core only enforces the latter).
fn run_hop(
    hop: &Arc<dyn Cleaner>,
    prompt: CleanPrompt,
    hop_deadline: Instant,
    deadline: Instant,
    cancel: &AbortFlag,
) -> (Result<String, CleanError>, CleanUsage) {
    if hop_deadline >= deadline {
        return hop.clean_metered(&prompt, deadline, cancel);
    }
    let flag = Arc::new(AtomicBool::new(false));
    let hop_cancel = AbortFlag(Some(flag.clone()));
    let pending = CleanUsage {
        engine: Some(hop.engine().into()),
        model: hop.model(),
        ..Default::default()
    };
    let (tx, rx) = mpsc::channel();
    let h = hop.clone();
    std::thread::spawn(move || {
        if let Ok(r) = quietly(|| h.clean_metered(&prompt, hop_deadline, &hop_cancel)) {
            let _ = tx.send(r);
        }
    });
    loop {
        let left = hop_deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(r) => return r,
            Err(mpsc::RecvTimeoutError::Timeout) if !left.is_zero() && !cancel.is_set() => {}
            Err(_) => {
                flag.store(true, Ordering::Relaxed);
                return (Err(CleanError::Backend("timeout".into())), pending);
            }
        }
    }
}

impl Cleaner for ChainCleaner {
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
        cancel: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        let session_ms = prompt
            .source
            .as_ref()
            .map(|s| s.timeout_ms)
            .filter(|&ms| ms > 0);
        let mut last = (
            Err(CleanError::Unavailable("no_cleaner".into())),
            CleanUsage::default(),
        );
        for (i, hop) in self.hops.iter().enumerate() {
            let now = Instant::now();
            if cancel.is_set() {
                break;
            }
            if i > 0
                && deadline.saturating_duration_since(now)
                    < Duration::from_millis(self.min_fallback_ms)
            {
                break;
            }
            let Some(p) = self.prompt_for(hop, prompt) else {
                last = (
                    Err(CleanError::Unavailable("prompt_scope".into())),
                    CleanUsage::default(),
                );
                continue;
            };
            let hop_deadline = match session_ms {
                Some(ms) if i + 1 < self.hops.len() => {
                    let text = prompt.source.as_ref().map_or("", |s| s.text.as_str());
                    (now + Duration::from_millis(hop.budget_ms(ms, text))).min(deadline)
                }
                _ => deadline,
            };
            let n = p.counts;
            let mut r = failed_by(&**hop, run_hop(hop, p, hop_deadline, deadline, cancel));
            // This hop's own prompt, which may be narrower than the chain's.
            r.1.note_prompt_counts(n);
            if r.0.is_ok() {
                return r;
            }
            // A refusal reports no usage: keep the last hop that ran, but
            // the error (and who failed, D173) is this hop's.
            if r.1.engine.is_some() || last.1.engine.is_none() {
                last = r;
            } else {
                last.0 = r.0;
                last.1.failed_by = r.1.failed_by;
            }
        }
        last
    }

    fn prefill(&self, prompt: &CleanPrompt) {
        for h in &self.hops {
            if let Some(p) = self.prompt_for(h, prompt) {
                h.prefill(&p);
            }
        }
    }

    fn cancel_prefill(&self) {
        for h in &self.hops {
            h.cancel_prefill();
        }
    }

    fn info_json(&self) -> Option<String> {
        self.hops.iter().find_map(|h| h.info_json())
    }

    fn prompt_scope(&self) -> PromptScope {
        self.hops
            .iter()
            .fold(PromptScope::MINIMAL, |a, h| a.union(h.prompt_scope()))
    }

    fn engine(&self) -> &'static str {
        self.hops.first().map_or("local", |h| h.engine())
    }

    fn destination(&self) -> Option<String> {
        self.hops.first().and_then(|h| h.destination())
    }

    fn model(&self) -> Option<String> {
        self.hops.first().and_then(|h| h.model())
    }

    fn budget_ms(&self, session_ms: u64, text: &str) -> u64 {
        self.hops
            .iter()
            .map(|h| h.budget_ms(session_ms, text))
            .sum()
    }

    fn available(&self) -> bool {
        self.hops.iter().any(|h| h.available())
    }

    fn ready(&self) -> bool {
        self.hops.iter().any(|h| h.ready())
    }

    fn chain_hops(&self) -> Option<&[Arc<dyn Cleaner>]> {
        Some(&self.hops)
    }

    fn chain_min_fallback_ms(&self) -> Option<u64> {
        Some(self.min_fallback_ms)
    }

    /// Cloud first → D30 (AI cleanup on the raw transcript, the hops after
    /// it as the fallback). "First" passes over leading server hops that
    /// would refuse up front ([`Cleaner::ready`]): with the server down,
    /// order server → cloud is cloud-first in practice, and the D27
    /// "already clean" skip (meant for the on-device LLM) must not keep the
    /// cloud from seeing the dictation.
    /// An on-device hop is never passed over.
    fn ai_parts(&self) -> Option<AiParts> {
        let i = self
            .hops
            .iter()
            .position(|h| h.engine() == "cloud" || h.engine() == "local" || h.ready())?;
        let first = &self.hops[i];
        (first.engine() == "cloud").then(|| {
            (
                first.clone(),
                ChainCleaner::build(self.hops[i + 1..].to_vec()),
            )
        })
    }
}

/// D167: one engine per function. Of `cands` (in the user's order), the
/// first that is set up ([`Cleaner::available`]: a server known to have no
/// AI model is not) does everything; when it fails nothing else is tried.
/// Picked per call, so a server's "no model" learnt at first contact
/// counts. None set up: the first, which then refuses with its own reason.
pub struct FirstAvailable {
    cands: Vec<Arc<dyn Cleaner>>,
}

impl FirstAvailable {
    /// No candidate: `None`; one: that cleaner itself.
    pub fn build(mut cands: Vec<Arc<dyn Cleaner>>) -> Option<Arc<dyn Cleaner>> {
        match cands.len() {
            0 => None,
            1 => cands.pop(),
            _ => Some(Arc::new(Self { cands })),
        }
    }

    fn pick(&self) -> &Arc<dyn Cleaner> {
        self.cands
            .iter()
            .find(|c| c.available())
            .unwrap_or(&self.cands[0])
    }
}

impl Cleaner for FirstAvailable {
    fn clean(&self, prompt: &CleanPrompt, deadline: Instant) -> Result<String, CleanError> {
        self.pick().clean(prompt, deadline)
    }

    fn clean_cancellable(
        &self,
        prompt: &CleanPrompt,
        deadline: Instant,
        cancel: &AbortFlag,
    ) -> Result<String, CleanError> {
        self.pick().clean_cancellable(prompt, deadline, cancel)
    }

    fn clean_metered(
        &self,
        prompt: &CleanPrompt,
        deadline: Instant,
        cancel: &AbortFlag,
    ) -> (Result<String, CleanError>, CleanUsage) {
        self.pick().clean_metered(prompt, deadline, cancel)
    }

    fn prefill(&self, prompt: &CleanPrompt) {
        self.pick().prefill(prompt)
    }

    fn cancel_prefill(&self) {
        self.pick().cancel_prefill()
    }

    fn info_json(&self) -> Option<String> {
        self.pick().info_json()
    }

    fn prompt_scope(&self) -> PromptScope {
        self.pick().prompt_scope()
    }

    fn engine(&self) -> &'static str {
        self.pick().engine()
    }

    fn model(&self) -> Option<String> {
        self.pick().model()
    }

    fn destination(&self) -> Option<String> {
        self.pick().destination()
    }

    fn timeout_ms(&self) -> Option<u64> {
        self.pick().timeout_ms()
    }

    fn budget_ms(&self, session_ms: u64, text: &str) -> u64 {
        self.pick().budget_ms(session_ms, text)
    }

    fn estimate_cost_usd(&self, prompt: &CleanPrompt) -> Option<f64> {
        self.pick().estimate_cost_usd(prompt)
    }

    fn ai_parts(&self) -> Option<AiParts> {
        ai_split(self.pick())
    }

    fn available(&self) -> bool {
        self.cands.iter().any(|c| c.available())
    }

    fn ready(&self) -> bool {
        self.pick().ready()
    }
}
