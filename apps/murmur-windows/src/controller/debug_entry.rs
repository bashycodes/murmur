//! Debug-log entries and History details of a finished dictation.

use super::*;

/// `PasteFinished` error of a paste dropped by Esc / the timeout before
/// anything was inserted.
pub const PASTE_CANCELLED: &str = "cancelled";

/// Debug-log `insert.outcome` (and error) of a paste outcome.
pub(super) fn paste_insert(r: &Result<(), String>) -> (&'static str, Option<String>) {
    use crate::paste::GuardFailure;
    match r {
        Ok(()) => (outcome::INSERTED, None),
        Err(m) if m == PASTE_CANCELLED => (outcome::CANCELLED, None),
        Err(m) if m == GuardFailure::Moved.message() => (outcome::TARGET_CHANGED, Some(m.clone())),
        Err(m) if m == GuardFailure::Guarded.message() => {
            (outcome::TARGET_PROTECTED, Some(m.clone()))
        }
        Err(m) => (outcome::PASTE_FAILED, Some(m.clone())),
    }
}

/// Debug-log `insert.steps`: the paste plan (`ctrl_v`, `type`, `key Enter`).
pub(super) fn step_names(
    steps: &[crate::paste::Step],
    method: crate::prefs::PasteMethod,
) -> Vec<String> {
    use crate::paste::Step;
    use crate::prefs::PasteMethod;
    steps
        .iter()
        .filter_map(|s| match s {
            Step::Insert { typed: true, .. } => Some("type".to_string()),
            Step::Insert { .. } => Some(
                match method {
                    PasteMethod::CtrlV => "ctrl_v",
                    PasteMethod::ShiftInsert => "shift_insert",
                    PasteMethod::Type => "type",
                }
                .to_string(),
            ),
            Step::Key(k) => Some(format!("key {k:?}")),
            Step::Pause(_) => None,
        })
        .collect()
}

/// History `route` of a result (`pc` / `server` / `cloud`; `None` = unknown).
pub(super) fn result_route(r: &CommitResult) -> Option<String> {
    r.route
        .as_ref()
        .and_then(|x| history::route_label(&x.engine))
        .map(String::from)
}

/// History: the speech model that made `r`: the cloud's own name, the
/// server's (its last hello) or this PC's (prefs).
pub(super) fn speech_model(r: &CommitResult, core: &dyn CoreApi, prefs: &Prefs) -> Option<String> {
    let route = r.route.as_ref()?;
    let lang = r.language.as_deref();
    match route.engine.as_str() {
        "cloud" => route.model.clone(),
        "remote" => core.server_speech_model(lang),
        "local" => crate::core_adapter::local_speech_model(
            prefs,
            std::env::var("APPDATA").ok().as_deref(),
            lang,
        ),
        _ => None,
    }
}

/// D131: the History details of a result made with `level` and `style`
/// (`None` = not a dictation setting, e.g. a command's instruction) by
/// speech model `stt_model`.
pub(super) fn result_details(
    r: &CommitResult,
    level: Option<crate::core_api::CleanupLevel>,
    style: Option<&str>,
    stt_model: Option<String>,
) -> history::Details {
    let route = r.route.as_ref();
    let llm = r.llm.as_ref();
    let engine = route
        .and_then(|x| x.llm_engine.clone())
        .or_else(|| llm?.engine.clone());
    let outcome = crate::core_api::llm_outcome(Some(r));
    history::Details {
        stt_model,
        // The model that ran, its text used or not (`cleanup` says which).
        llm_model: route
            .and_then(|x| x.llm_model.clone())
            .or_else(|| llm?.model.clone()),
        // `<engine>:<outcome>`, e.g. `server:llm_timeout`: a failed or
        // skipped cleanup is visible, not just "no AI text".
        // A timeout keeps how long it waited (`server:llm_timeout:4520`).
        cleanup: outcome
            .map(|o| match o.as_str() {
                "llm_timeout" if r.timings.llm_ms > 0 => format!("{o}:{}", r.timings.llm_ms),
                _ => o,
            })
            .map(|o| match engine {
                Some(e) => format!("{e}:{o}"),
                None => o,
            }),
        level: level
            .and_then(|l| serde_json::to_value(l).ok())
            .and_then(|v| v.as_str().map(String::from)),
        style: style.map(String::from),
        total_ms: (r.timings.total_ms > 0).then_some(r.timings.total_ms as i64),
        error: None,
    }
}

/// The debug line of a session (schema: [`crate::debug_log::Entry`]).
pub(super) fn debug_entry(i: &SessionInfo, insert: &str, error: Option<String>) -> Entry {
    use crate::debug_log::{failure_code, REDACTED};
    let r = i.result.as_ref();
    let route = r.and_then(|r| r.route.as_ref());
    let seen = i.route_seen.as_ref();
    let error = error.or_else(|| r.and_then(|r| r.error.clone()));
    let password = i.password_at_start == Some(true) || insert == outcome::TARGET_PROTECTED;
    let redact = |s: String| if password { REDACTED.to_string() } else { s };
    let nonempty = |s: &String| (!s.is_empty()).then(|| redact(s.clone()));
    let target = i
        .target
        .as_ref()
        .map(|t| t.exe.clone())
        .or_else(|| i.context.as_ref().map(|c| c.app_id.clone()))
        .filter(|t| !t.is_empty());
    Entry {
        ts: String::new(),
        app_version: String::new(),
        build: String::new(),
        mode: (!i.mode.is_empty()).then(|| i.mode.to_string()),
        route: route
            .map(|x| x.engine.clone())
            .or_else(|| seen.map(|x| x.engine.as_str().to_string())),
        fallback: route
            .and_then(|x| x.fallback.clone())
            .or_else(|| seen.and_then(|x| x.fallback.clone()))
            .or_else(|| error.as_deref().and_then(failure_code)),
        rtt_ms: route.and_then(|x| x.rtt_ms),
        audio_ms: Some(
            r.map(|r| r.timings.audio_ms)
                .filter(|ms| *ms > 0)
                .unwrap_or(i.samples.load(Ordering::Relaxed) / 16),
        ),
        endpoint_wait_ms: i.endpoint_wait_ms,
        asr_ms: r.map(|r| r.timings.asr_ms),
        wait_ms: r.map(|r| r.timings.wait_ms),
        segments: r.map(|r| r.timings.segments),
        pre_asr_ms: r.map(|r| r.timings.pre_asr_ms),
        client_ms: route.and_then(|x| x.client_ms),
        post_ms: r.map(|r| r.timings.total_ms.saturating_sub(r.timings.asr_ms)),
        total_ms: r.map(|r| r.timings.total_ms),
        perceived_ms: i.released.map(|t| t.elapsed().as_millis() as u64),
        target: target.map(redact),
        insert: Insert {
            outcome: insert.to_string(),
            steps: if password {
                Vec::new()
            } else {
                i.steps.clone()
            },
        },
        raw: r.and_then(|r| nonempty(&r.asr_text)),
        text: r.and_then(|r| nonempty(&r.plain_text)),
        error,
        stack: None,
        style: r
            .is_some()
            .then(|| crate::context::style_for(&i.styles, i.context.as_ref()).to_string()),
        llm: crate::core_api::llm_outcome(r),
        llm_engine: route
            .and_then(|x| x.llm_engine.clone())
            .or_else(|| r.and_then(|r| r.llm.as_ref()?.engine.clone())),
        llm_model: route
            .and_then(|x| x.llm_model.clone())
            .or_else(|| r.and_then(|r| r.llm.as_ref()?.model.clone())),
        llm_cost_usd: route
            .and_then(|x| x.llm_cost_usd)
            .or_else(|| r.and_then(|r| r.llm.as_ref()?.cost_usd)),
        llm_ttft_ms: r.and_then(|r| r.llm.as_ref()?.ttft_ms),
        llm_generation_id: r.and_then(|r| r.llm.as_ref()?.generation_id.clone()),
        cleanup_route: route.and_then(|x| x.cleanup_route.clone()),
        cloud_fallback: route.and_then(|x| x.cloud_fallback.clone()),
        // Redacted with `text`.
        fallback_detail: route.and_then(|x| x.fallback_detail.clone()).map(redact),
        stt_model: route
            .filter(|x| x.engine == "cloud")
            .and_then(|x| x.model.clone()),
        stt_cost_usd: route
            .filter(|x| x.engine == "cloud")
            .and_then(|x| x.cost_usd),
        language: i.language.clone(),
        language_source: i.language_source.map(|s| s.as_str().to_string()),
        start_language: i.start_language.clone(),
        stop_language: i.stop_language.clone(),
    }
}
