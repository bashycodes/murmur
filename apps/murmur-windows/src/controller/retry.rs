//! History "Retry": re-run a kept recording with today's settings.

use super::*;

/// The recording of a history row is no longer kept.
pub const RETRY_GONE: &str = "The recording of this dictation is no longer kept";
/// Retry refused while a dictation runs (the engine serves one at a time).
pub const RETRY_BUSY: &str = "Finish the dictation first, then retry";

/// A second retry while one runs.
pub const RETRY_RUNNING: &str = "A retry is already running";
/// The retry heard nothing this time.
pub const RETRY_EMPTY: &str = "No speech found in the recording with these settings";

/// `history_audio.bucket` of a style bucket.
pub(super) fn bucket_name(b: crate::core_api::StyleBucket) -> &'static str {
    use crate::core_api::StyleBucket;
    match b {
        StyleBucket::Personal => "personal",
        StyleBucket::Work => "work",
        StyleBucket::Email => "email",
        StyleBucket::Code => "code",
        StyleBucket::Other => "other",
    }
}

/// The field context a retry of `e` runs with: the original app (and its
/// built-in style bucket, `bucket`), with today's "Style per app" on top.
/// No field text: it is never kept.
pub(super) fn retry_context(
    e: &history::Entry,
    bucket: Option<&str>,
    prefs: &Prefs,
    own_exe: Option<&str>,
) -> FieldContext {
    use crate::core_api::{AppKind, StyleBucket};
    let url = e.url.as_deref();
    let mut ctx = FieldContext {
        app_id: e.app.clone(),
        url_host: e.url.clone(),
        app_kind: crate::context::app_kind(&e.app, url),
        app_category: match bucket {
            Some("personal") => StyleBucket::Personal,
            Some("work") => StyleBucket::Work,
            Some("email") => StyleBucket::Email,
            Some("code") => StyleBucket::Code,
            Some(_) => StyleBucket::Other,
            None => crate::context::classify(&e.app, url, ""),
        },
        ..FieldContext::default()
    };
    if own_exe == Some(e.app.as_str()) {
        ctx.app_kind = AppKind::Other;
        ctx.app_category = StyleBucket::Other;
    } else {
        crate::context::apply_bucket_override(&mut ctx, &prefs.app_buckets);
    }
    ctx
}

impl Controller {
    /// History "Retry": re-run row `row`'s kept recording through the
    /// whole pipeline with the settings active now (route, engine, model,
    /// language, dictionary, style, AI cleanup, auto-apply transform) and
    /// the row's original app for the style. The result becomes the row's
    /// newest version; nothing is pasted. One at a time, never during a
    /// dictation: a dictation started meanwhile waits for it (start_lock).
    pub(super) fn retry(&self, row: i64) {
        let done = |r: Result<(), String>| self.platform.retry_finished(row, &r);
        let Some(h) = self.history.clone() else {
            return done(Err("history is unavailable".into()));
        };
        if self.machine.is_active() {
            return done(Err(RETRY_BUSY.into()));
        }
        if self.shared.retrying.swap(true, Ordering::SeqCst) {
            return done(Err(RETRY_RUNNING.into()));
        }
        let core = self.core.clone();
        let shared = self.shared.clone();
        let platform = self.platform.clone();
        let prefs = self.prefs.clone();
        let insights = self.insights.clone();
        let own_exe = self.own_exe.clone();
        let debug = self.debug.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-retry".into())
            .spawn(move || {
                let r = {
                    let _serial = shared.start_lock.lock().unwrap();
                    run_retry(&*core, &h, &prefs, row, own_exe.as_deref(), &*platform)
                };
                shared.retrying.store(false, Ordering::SeqCst);
                match &r {
                    Ok(change) => {
                        if let Some(s) = &insights {
                            let mut s = s.lock().unwrap();
                            let c = change;
                            let routes = (c.routes.0.as_deref(), c.routes.1.as_deref());
                            s.retried(c.day, c.old, c.new, &c.app, routes);
                            if let Err(e) = s.save() {
                                eprintln!("[insights] {e}");
                            }
                            drop(s);
                            platform.insights_changed();
                        }
                        platform.history_changed();
                    }
                    Err(e) => {
                        if let Some(d) = &debug {
                            d.event("retry", e);
                        }
                    }
                }
                platform.retry_finished(row, &r.map(|_| ()));
            });
        if let Err(e) = spawned {
            self.shared.retrying.store(false, Ordering::SeqCst);
            done(Err(e.to_string()));
        }
    }
}

/// Insights change of a retry: the row's day, old and new words and routes.
pub(super) struct RetryWords {
    day: murmur_core::insights::LocalDate,
    old: i64,
    new: i64,
    app: String,
    routes: (Option<String>, Option<String>),
}

/// The retry itself (worker thread, under `start_lock`).
pub(super) fn run_retry(
    core: &dyn CoreApi,
    h: &Mutex<History>,
    prefs: &RwLock<Prefs>,
    row: i64,
    own_exe: Option<&str>,
    platform: &dyn Platform,
) -> Result<RetryWords, String> {
    let (entry, rec) = {
        let g = h.lock().unwrap();
        let e = g.get(row).map_err(|e| e.to_string())?;
        let a = g.audio(row).map_err(|e| e.to_string())?;
        match (e, a) {
            (Some(e), Some(a)) if !e.command => (e, a),
            _ => return Err(RETRY_GONE.into()),
        }
    };
    let prefs = prefs.read().unwrap().clone();
    // D37: today's keyboard language too ("the settings active now").
    let mut cfg = prefs.session_config_for(crate::dictation::Mode::Ptt);
    apply_keyboard_language(&mut cfg, &prefs, platform);
    let ctx = Some(retry_context(
        &entry,
        rec.bucket.as_deref(),
        &prefs,
        own_exe,
    ));
    let (level, style) = (
        cfg.cleanup_level,
        crate::context::style_for(&cfg.styles, ctx.as_ref()).to_string(),
    );
    let (_, r) = replay_recording(core, cfg, ctx, &rec.pcm, &|| false)?;
    match r.status {
        CommitStatus::Error => {
            return Err(r.error.unwrap_or_else(|| "Retry failed".into()));
        }
        CommitStatus::Empty => return Err(RETRY_EMPTY.into()),
        CommitStatus::Formatted | CommitStatus::RawTranscript => {}
    }
    let plain = r.plain();
    // Auto-apply, as a dictation would run it now (a failure = skipped).
    let transform = prefs.transforms.auto_apply_item().and_then(|item| {
        core.transform(
            &item.transform.instruction,
            &plain,
            murmur_core::transform::Source::Dictation,
            murmur_core::transform::AUTO_APPLY_TIMEOUT,
        )
        .ok()
        .map(|t| (item.transform.name.clone(), crate::paste::plain_text(&t)))
    });
    let retried = history::Retried {
        raw: r.asr_text.clone(),
        formatted: (r.status == CommitStatus::Formatted).then(|| plain.clone()),
        transform,
        lang: r.language.clone(),
        route: result_route(&r),
        details: result_details(
            &r,
            Some(level),
            Some(&style),
            speech_model(&r, core, &prefs),
        ),
    };
    let applied = h
        .lock()
        .unwrap()
        .apply_retry(row, &retried, history::now_ms())
        .map_err(|e| e.to_string())?;
    let Some((_, old)) = applied else {
        return Err(RETRY_GONE.into());
    };
    Ok(RetryWords {
        day: crate::insights::local_date(old.ts),
        old: old.words,
        new: history::word_count(&plain),
        app: old.app,
        routes: (old.route, retried.route),
    })
}
