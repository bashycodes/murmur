//! D58: a dictation whose keyboard language changed while it ran is
//! transcribed again in the stop language.

use super::*;

/// D58: what a session whose stop language differs from its start one
/// is transcribed with: the stop config, the recording, and the gate the
/// field snapshot opens.
pub(super) struct Rerun {
    cfg: crate::core_api::SessionConfig,
    audio: Arc<Mutex<Vec<i16>>>,
    context_done: Option<Arc<StartGate>>,
}

/// D58: how long a re-run waits for a field snapshot still running (the
/// start gate is already open then, so it is normally done).
pub(super) const RERUN_CONTEXT_WAIT: Duration = Duration::from_secs(2);

/// Debug log language: `None` (nothing forced) is `"auto"`.
pub(super) fn language_wire(languages: &[String]) -> String {
    languages.first().cloned().unwrap_or_else(|| "auto".into())
}

impl Controller {
    /// D58: reads the keyboard at the stop (the same rule as at the
    /// start, [`apply_keyboard_language`]) and writes it into the
    /// session: `stop_language` always; `language` and `language_source`
    /// when it changed. `Some` when it changed since the start: the
    /// session is then transcribed again in the stop language. Otherwise
    /// the kept re-run audio is dropped (unless Retry keeps it).
    pub(super) fn apply_stop_language(&self, session: SessionId, prefs: &Prefs) -> Option<Rerun> {
        let start = {
            let g = self.shared.sessions.lock().unwrap();
            g.get(&session)?.start_cfg.clone()?
        };
        let mut stop = start.clone();
        stop.languages = prefs.session_config().languages;
        // The replay ends itself: no hands-free endpoint, no preview.
        stop.endpoint_silence_ms = None;
        stop.partial_interval_ms = None;
        let source = apply_keyboard_language(&mut stop, prefs, &*self.platform);
        let mut g = self.shared.sessions.lock().unwrap();
        let i = g.get_mut(&session)?;
        i.stop_language = Some(language_wire(&stop.languages));
        if stop.languages == start.languages {
            // Not needed: let the copy go unless Retry keeps it.
            if i.audio.is_none() {
                if let Some(a) = i.rerun_audio.take() {
                    std::mem::take(&mut *a.lock().unwrap());
                }
            }
            return None;
        }
        let audio = i.rerun_audio.clone()?;
        i.language = stop.languages.first().cloned();
        i.language_source = Some(source);
        Some(Rerun {
            cfg: stop,
            audio,
            context_done: i.context_done.clone(),
        })
    }
}

/// Starts a session with `cfg`, sets `ctx`, pushes `pcm` in 100 ms
/// chunks and commits: History's Retry and D58's re-run. `cancelled` is
/// checked before the start, before every chunk and before the commit; a
/// cancelled replay cancels its session and returns `"cancelled"`. The
/// caller holds `start_lock`, so no dictation starts in between.
pub(super) fn replay_recording(
    core: &dyn CoreApi,
    cfg: crate::core_api::SessionConfig,
    ctx: Option<FieldContext>,
    pcm: &[i16],
    cancelled: &dyn Fn() -> bool,
) -> Result<(Option<crate::core_api::SessionRoute>, CommitResult), String> {
    if cancelled() {
        return Err("cancelled".into());
    }
    let route = core.start_session_info(cfg)?;
    if let Some(ctx) = ctx {
        core.set_context(ctx);
    }
    for chunk in pcm.chunks(1600) {
        if cancelled() {
            core.cancel();
            return Err("cancelled".into());
        }
        core.push_audio(chunk);
    }
    if cancelled() {
        core.cancel();
        return Err("cancelled".into());
    }
    Ok((route, core.commit()))
}

/// D58: the keyboard changed while recording. The start-language session
/// (and its live partials) is dropped, and the whole recording is
/// transcribed again in the stop language, with the same field context,
/// all under `start_lock`; Esc (`cancelled`) stops it at any point.
pub(super) fn rerun_in_stop_language(
    core: &dyn CoreApi,
    shared: &Shared,
    session: SessionId,
    rerun: Rerun,
) -> CommitResult {
    // The field snapshot thread is done with the old session first.
    if let Some(d) = &rerun.context_done {
        let _ = d.wait(RERUN_CONTEXT_WAIT);
    }
    let (cancelled, ctx) = match shared.sessions.lock().unwrap().get(&session) {
        Some(i) => (i.cancelled.clone(), i.context.clone()),
        None => return CommitResult::failed("cancelled"),
    };
    let _serial = shared.start_lock.lock().unwrap();
    core.cancel();
    let pcm = rerun.audio.lock().unwrap().clone();
    let stop = || cancelled.load(Ordering::SeqCst);
    match replay_recording(core, rerun.cfg, ctx, &pcm, &stop) {
        Ok((route, r)) => {
            if let Some(route) = route {
                if let Some(i) = shared.sessions.lock().unwrap().get_mut(&session) {
                    i.route_seen = Some(route);
                }
            }
            r
        }
        Err(m) => CommitResult::failed(m),
    }
}

/// D37: with "Keyboard language" on, the foreground window's layout
/// language replaces `cfg.languages`; an unknown layout leaves them as
/// the prefs say (empty = auto-detect).
pub(super) fn apply_keyboard_language(
    cfg: &mut crate::core_api::SessionConfig,
    prefs: &Prefs,
    platform: &dyn Platform,
) -> crate::keyboard_language::Source {
    let keyboard = if prefs.keyboard_language {
        platform.keyboard_language()
    } else {
        None
    };
    let (languages, source) = crate::keyboard_language::resolve(
        &cfg.languages,
        prefs.keyboard_language,
        keyboard.as_deref(),
    );
    cfg.languages = languages;
    source
}
