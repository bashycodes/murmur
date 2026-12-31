//! The text pipeline after ASR: spoken rules, the LLM and post-processing.

use super::*;

/// The deterministic spoken-cleanup pass that runs before prompt v2 (with
/// `spoken_cleanup` on). The commit and the LLM prefill-ahead hint both
/// call it, so the hint's transcript is the text the commit prompt starts
/// with and the KV cache reuses it. The hint only knows the forced
/// language: with auto-detect and a non-English dictation it applies the
/// English rules and the reuse stops at the transcript; a whole-utterance
/// snippet runs no LLM, so its hint is unused. Both cost reuse only, never
/// output.
pub(super) fn spoken_rules(
    text: &str,
    cfg: &SessionConfig,
    cat: AppCategory,
    english: bool,
) -> String {
    if english {
        let text = postprocess::spoken::spoken_cleanup_keeping(text, &cfg.dictionary.vocabulary());
        // Numbered lists and email structure without the LLM (the LLM,
        // when it runs, starts from this layout).
        postprocess::spoken::layout(&text, cat)
    } else {
        // D33: English word rules would mangle other languages; only the
        // whitespace tidy is language-neutral.
        postprocess::spoken::tidy_whitespace(text)
    }
}

/// Guard, spoken cleanup, LLM and post-processing on `r.asr_text` (the
/// session's tail of `commit`, and [`refinish`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn finish_text(
    cleaner: Option<&Arc<dyn Cleaner>>,
    cfg: &SessionConfig,
    matcher: &DictMatcher,
    ctx: &FieldContext,
    abort: &Arc<AtomicBool>,
    mut r: CommitResult,
    evidence: hallucination::Evidence,
) -> CommitResult {
    if cfg.hallucination_guard && hallucination::is_hallucination(&r.asr_text, evidence) {
        r.empty_reason = Some("hallucination".into());
        return r;
    }
    let mut ctx = ctx.clone();
    ctx.app_category = postprocess::effective_category(cfg.platform, &ctx);
    let mut text = r.asr_text.clone();
    // D33: the dictation's language as the engine reported it. The
    // English-only rules (spoken cleanup with ITN, layout, the guard's
    // word lists) run only for English or unknown; the cleanup prompt
    // names any other language.
    let language = r.language.clone();
    let english = english_rules(language.as_deref());
    // A whole-utterance snippet trigger is pasted as its expansion; the
    // LLM must not see (or reword) it.
    let snippet = matcher.whole_snippet(&r.asr_text).is_some();
    // D30: with a cloud cleaner active, AI cleanup gets the raw
    // transcript first (no rules pre-pass, no skip); the rules and the
    // on-device LLM below run only when it cannot or its answer is
    // rejected. Without one, nothing here changes.
    let mut local_cleaner = cleaner.cloned();
    let ai = (cleanup::should_run(cfg) && !snippet)
        .then(|| cleaner.and_then(cleanup::ai_split))
        .flatten();
    if let Some((cloud, local)) = ai {
        local_cleaner = local;
        let prompt = cleanup::session_prompt(
            &r.asr_text,
            cfg,
            &ctx,
            cloud.prompt_scope(),
            cleanup::PromptVersion::V6,
            language.as_deref(),
        );
        let engine = cloud.engine();
        let timeout_ms = cloud.budget_ms(cfg.llm_budget_ms(&r.asr_text), &r.asr_text);
        let t = Instant::now();
        let (outcome, usage, detail) = cleanup::run_ai_cleanup_for(
            cloud,
            prompt,
            &r.asr_text,
            Duration::from_millis(timeout_ms),
            language.as_deref(),
        );
        r.timings.llm_ms = t.elapsed().as_millis() as u64;
        if let Some(n) = usage.prompt_counts {
            r.timings.prompt_counts = n;
        }
        r.llm = usage.engine.is_some().then_some(usage);
        match outcome {
            CleanOutcome::Formatted(f) => {
                r.status = CommitStatus::Formatted;
                r.cleanup_route = Some("cloud".into());
                if abort.load(Ordering::SeqCst) {
                    return CommitResult::error("cancelled");
                }
                return post(cfg, matcher, &ctx, r, f);
            }
            CleanOutcome::Fallback(why) => {
                let why = why.as_str();
                r.cloud_fallback = Some(why.clone());
                r.fallback_reason = Some(why);
                r.fallback_detail = detail;
                r.fallback_engine = Some(engine.into());
            }
        }
    }
    let tried_ai = r.cloud_fallback.is_some();
    // D36: a cleaner known to have nothing to run counts as none.
    let local_cleaner = local_cleaner.filter(|c| c.available());
    // D27: the deterministic layer follows `spoken_cleanup` alone.
    // `cleanup_level: none` and `raw_mode` only switch the LLM off
    // (Android sends both when "Clean up with local AI" is off). Verbatim = `spoken_cleanup: false` + none.
    if cfg.spoken_cleanup && !snippet {
        text = spoken_rules(&text, cfg, ctx.app_category, english);
        if text.trim().is_empty() {
            r.empty_reason = Some("only_filler".into());
            return r;
        }
    }
    if (cfg.spoken_cleanup || cfg.cleanup_level != CleanupLevel::None) && !snippet {
        // Parakeet-unified often ends without a period, whisper on a
        // comma; a finished dictation reads as a closed sentence (D25).
        text = postprocess::terminal::close_sentence(&text);
    }
    r.status = CommitStatus::RawTranscript;
    if abort.load(Ordering::SeqCst) {
        return CommitResult::error("cancelled");
    }
    let mut run_llm = cleanup::should_run(cfg) && !snippet;
    // D27's "already clean" skip is for the on-device LLM only (D43): it damages tidy text, a server or cloud
    // model does not. A tidy dictation whose first ready cleaner is the
    // server or the cloud is still cleaned, by the hops that are not
    // on-device (it never falls through to the on-device LLM).
    let mut local_cleaner = local_cleaner;
    if run_llm
        && cfg.llm_skip_clean
        && !cleanup::llm_can_help(&text, ctx.app_category, language.as_deref())
        && !cleanup::dictionary_can_help(&text, &cfg.dictionary)
    {
        if let Some(cl) = local_cleaner.take() {
            local_cleaner = match cleanup::first_ready_engine(&cl) {
                "local" => None,
                _ => cleanup::off_device(&cl),
            };
            if local_cleaner.is_none() {
                run_llm = false;
                r.fallback_reason = Some("llm_skipped_clean".into());
            }
        }
    }
    if let (true, Some(cl)) = (run_llm, &local_cleaner) {
        // D28: a cloud backend narrows what the prompt may carry.
        let prompt = cleanup::session_prompt(
            &text,
            cfg,
            &ctx,
            cl.prompt_scope(),
            cleanup::PromptVersion::V2,
            language.as_deref(),
        );
        // Scaled with the text's length when the session asks (a long
        // dictation decodes more tokens; murmur-server sets the rate).
        let timeout_ms = cl.budget_ms(cfg.llm_budget_ms(&text), &text);
        let t = Instant::now();
        let (outcome, usage) = cleanup::run_cleanup_metered_for(
            cl.clone(),
            prompt,
            &text,
            Duration::from_millis(timeout_ms),
            language.as_deref(),
        );
        // `None` when every backend refused up front (nothing ran).
        if let Some(n) = usage.prompt_counts {
            r.timings.prompt_counts = n;
        }
        r.llm = usage.engine.is_some().then_some(usage);
        match outcome {
            CleanOutcome::Formatted(f) => {
                text = f;
                r.status = CommitStatus::Formatted;
            }
            // D36: refused up front by a cleaner that only now knows it
            // has nothing to run (first contact with a server without an
            // LLM): as if there were no cleaner.
            CleanOutcome::Fallback(_) if r.llm.is_none() && !cl.available() => {}
            CleanOutcome::Fallback(why) => {
                r.fallback_reason = Some(why.as_str());
                r.fallback_engine = Some(cl.engine().into());
            }
        }
        // After a failed AI cleanup this adds to its time.
        r.timings.llm_ms += t.elapsed().as_millis() as u64;
    }
    if tried_ai {
        // D36: the fallback chain may have reached the user's server.
        let by_server = r.llm.as_ref().and_then(|l| l.engine.as_deref()) == Some("server");
        r.cleanup_route = Some(
            match (r.status == CommitStatus::Formatted, by_server) {
                (true, true) => "server",
                (true, false) => "local",
                (false, _) => "rules",
            }
            .into(),
        );
    }
    post(cfg, matcher, &ctx, r, text)
}

/// Post-processing (dictionary, cursor fitting, style, paste plan) on the
/// cleaned `text`.
fn post(
    cfg: &SessionConfig,
    matcher: &DictMatcher,
    ctx: &FieldContext,
    mut r: CommitResult,
    text: String,
) -> CommitResult {
    let t = Instant::now();
    let ai = r.status == CommitStatus::Formatted;
    let post = postprocess::apply_with(&text, &r.asr_text, cfg, ctx, matcher, ai);
    r.timings.postprocess_ms = t.elapsed().as_millis() as u64;
    r.segments = paste::segments(&post.text, post.press_enter);
    r.plain_text = paste::plain_text(&post.text);
    r.final_text = post.text;
    r.press_enter = post.press_enter;
    r
}

/// D36: run the text half of a commit again on the client: spoken cleanup,
/// AI cleanup with `cleaner` (`None` = the deterministic text) and
/// post-processing, from `r.asr_text`. For a result that a server
/// transcribed without its own LLM (`cleanup_level: none`) while the
/// user's cleanup order picks another engine. ASR, the hallucination guard
/// and the timings of the server's work are kept; an `EMPTY` or `ERROR`
/// result, or one with no transcript, comes back unchanged. A panic in here
/// is an `ERROR` result, as on the worker.
pub fn refinish(
    cfg: &SessionConfig,
    ctx: &FieldContext,
    cleaner: Option<Arc<dyn Cleaner>>,
    r: CommitResult,
) -> CommitResult {
    if matches!(r.status, CommitStatus::Empty | CommitStatus::Error) || r.asr_text.is_empty() {
        return r;
    }
    let (timings, route) = (r.timings.clone(), r.route.clone());
    quietly(|| refinish_text(cfg, ctx, cleaner, r)).unwrap_or_else(|why| CommitResult {
        timings,
        route,
        ..CommitResult::error(why)
    })
}

fn refinish_text(
    cfg: &SessionConfig,
    ctx: &FieldContext,
    cleaner: Option<Arc<dyn Cleaner>>,
    mut r: CommitResult,
) -> CommitResult {
    let t = Instant::now();
    let mut cfg = cfg.clone();
    // The server already judged the transcript.
    cfg.hallucination_guard = false;
    let matcher = DictMatcher::new(&cfg.dictionary.entries, &[]);
    r.status = CommitStatus::RawTranscript;
    r.fallback_reason = None;
    r.llm = None;
    r.cleanup_route = None;
    r.cloud_fallback = None;
    r.fallback_detail = None;
    r.fallback_engine = None;
    r.empty_reason = None;
    let server_llm_ms = r.timings.llm_ms;
    r.timings.llm_ms = 0;
    let abort = Arc::new(AtomicBool::new(false));
    let evidence = hallucination::Evidence::default();
    let mut r = finish_text(cleaner.as_ref(), &cfg, &matcher, ctx, &abort, r, evidence);
    r.timings.llm_ms += server_llm_ms;
    r.timings.total_ms += t.elapsed().as_millis() as u64;
    r
}
