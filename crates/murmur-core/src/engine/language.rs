//! Language ID: which language a session is in, and moving it to that engine.

use super::*;

/// Audio to re-check for speech before language ID gets another look
/// while recording (keeps the VAD scan off every 10 ms tick).
const LID_RECHECK: usize = SAMPLE_RATE / 4;

/// H6 (D34): identify the session's language once [`lid::LID_SAMPLES`] of
/// speech are in (`at_commit`: from whatever speech there is) and move the
/// session to that language's engine when it has a route. True once
/// decided; the session then decodes as if that language were forced.
pub(super) fn identify_language(routes: &AsrRoutes, s: &mut Session, at_commit: bool) -> bool {
    let Some(id) = routes.lid.as_ref() else {
        s.lid.pending = false;
        return true;
    };
    if !at_commit && s.buf.len() < s.lid.checked + LID_RECHECK {
        return false;
    }
    s.lid.checked = s.buf.len();
    let range = match vad::detect(&s.buf) {
        Some(sp) if at_commit => lid::first_window(sp.start..sp.end),
        Some(sp) if s.buf.len() >= sp.start + lid::LID_SAMPLES => {
            sp.start..sp.start + lid::LID_SAMPLES
        }
        // No speech at commit: nothing to decode, the default engine says so.
        None if at_commit => {
            s.lid.pending = false;
            return true;
        }
        _ => return false,
    };
    s.lid.pending = false;
    s.lid.next = range.end;
    let samples = range.len();
    let Some(scores) = score_window(&**id, s, range) else {
        // An identifier error leaves the dictation on the default engine.
        return true;
    };
    let language = lid::choose(&scores, DEFAULT_LANGUAGE);
    let sure = lid::top(&scores, DEFAULT_LANGUAGE) == language;
    s.lid.windows.push(lid::LidWindow { scores, samples });
    route_session(routes, s, language.as_deref(), sure);
    true
}

/// The identifier's scores for `range` of the session's audio, timed into
/// `lid_ms`; `None` on an identifier error.
fn score_window(
    id: &dyn LanguageId,
    s: &mut Session,
    range: Range<usize>,
) -> Option<lid::LidScores> {
    let t = Instant::now();
    let pcm = vad::asr_level(&s.buf[range]);
    let scores = id.scores(&pcm, &s.lid.candidates);
    s.lid.ms += (t.elapsed().as_millis() as u64).max(1);
    scores.ok()
}

/// D106, while recording: after the first window has routed the session,
/// identify the next [`lid::LID_SAMPLES`] of speech once they are in (one
/// window per tick keeps the worker responsive). The answers are used at
/// commit ([`identify_at_commit`]).
pub(super) fn identify_while_recording(routes: &AsrRoutes, s: &mut Session) {
    let Some(id) = routes.lid.as_ref() else {
        return;
    };
    if s.lid.windows.is_empty() {
        return;
    }
    if let Some(range) = lid::window_after(s.lid.next, s.buf.len(), false) {
        s.lid.next = range.end;
        score_speech(&**id, s, range);
    }
}

/// D106, at commit: identify the speech not heard yet (skipping what cannot
/// change the answer) and move the session to the language most of its
/// speech is in ([`lid::choose_whole`]). A move re-decodes what was decoded
/// on the other engine (its pieces' requests no longer match), so it costs
/// time only for dictations that switch. Stops at once when the commit is
/// cancelled (`abort`).
pub(super) fn identify_at_commit(routes: &AsrRoutes, s: &mut Session, abort: &AtomicBool) {
    let Some(id) = routes.lid.as_ref() else {
        return;
    };
    if s.lid.windows.is_empty() {
        return;
    }
    if !score_rest(&**id, s, abort, true) {
        return;
    }
    let now = s.route_language.as_deref().and_then(primary_language);
    let whole = lid::choose_whole(&s.lid.windows, DEFAULT_LANGUAGE);
    // A one-model core never moves the session, so `now` cannot tell
    // whether the whole-dictation answer still wants another model.
    if whole != now || routes.resident.is_some() {
        let sure = lid::top_whole(&s.lid.windows, DEFAULT_LANGUAGE) == whole;
        route_session(routes, s, whole.as_deref(), sure);
    }
}

/// Score the speech not heard yet, stopping early once it cannot change the
/// vote when `until_decided`. False without speech or when cancelled.
fn score_rest(
    id: &dyn LanguageId,
    s: &mut Session,
    abort: &AtomicBool,
    until_decided: bool,
) -> bool {
    let Some(speech) = vad::detect(&s.buf) else {
        return false;
    };
    loop {
        if abort.load(Ordering::SeqCst) {
            return false;
        }
        let remaining = speech.end.saturating_sub(s.lid.next);
        if until_decided && lid::decided_without(&s.lid.windows, DEFAULT_LANGUAGE, remaining) {
            return true;
        }
        let Some(range) = lid::window_after(s.lid.next, speech.end, true) else {
            return true;
        };
        s.lid.next = range.end;
        score_speech(id, s, range);
    }
}

/// D219, when the session's model wrote nothing for its speech: move the
/// session to the language heard most among those another model serves
/// (noisy speech is often heard as English, and an English model can write
/// nothing at all for Hebrew). False = none was heard in any window: noise,
/// for which that other model may make up a word.
pub(super) fn try_other_language(routes: &AsrRoutes, s: &mut Session, abort: &AtomicBool) -> bool {
    let Some(id) = routes.lid.as_ref() else {
        return false;
    };
    if s.lid.windows.is_empty() || !score_rest(&**id, s, abort, false) {
        return false;
    }
    let other = lid::heard(&s.lid.windows, DEFAULT_LANGUAGE)
        .into_iter()
        .find(|l| match &routes.resident {
            Some(r) => r.wanted(l.as_deref()).is_some(),
            None => {
                let route = l.as_deref().and_then(|l| routes.route(l));
                route.map(|(k, _)| k) != s.route_language.as_ref()
            }
        });
    let Some(language) = other else {
        return false;
    };
    route_session(routes, s, language.as_deref(), true);
    true
}

/// Score `range` as one more window when it holds speech.
fn score_speech(id: &dyn LanguageId, s: &mut Session, range: Range<usize>) {
    if vad::detect(&s.buf[range.clone()]).is_none() {
        return;
    }
    let samples = range.len();
    if let Some(scores) = score_window(id, s, range) {
        s.lid.windows.push(lid::LidWindow { scores, samples });
    }
}

/// Decode the session on `language`'s route, or on the default engine
/// (`None`, or a language without a route), as if that language were
/// forced; the default restores the session's own languages.
///
/// D119: on a one-model core, a language the loaded model does not serve
/// leaves the session on it and records the wanted language instead.
///
/// `sure`: worth a reload and a re-run on a one-model core, which never
/// moves the session (it has no other engine): `language` is also the
/// identifier's most likely answer (D119), or the loaded model wrote
/// nothing (D219).
fn route_session(routes: &AsrRoutes, s: &mut Session, language: Option<&str>, sure: bool) {
    if let Some(r) = &routes.resident {
        s.lid.wanted = r.wanted(language).filter(|_| sure);
        return;
    }
    let (engine, key) = match language.and_then(|l| routes.route(l)) {
        Some((k, e)) => (e.clone(), Some(k.clone())),
        None => (routes.default.clone(), None),
    };
    if key == s.route_language && Arc::ptr_eq(&engine, &s.asr) {
        return;
    }
    let was_segmentable = s.asr.segmentable();
    s.asr = engine;
    s.cfg.languages = match &key {
        Some(k) => vec![k.clone()],
        None => s.lid.own_languages.clone(),
    };
    s.route_language = key;
    if s.asr.segmentable() != was_segmentable {
        // Rebuild the listeners over the audio so far; pieces decoded on
        // the other engine are redone at commit (their requests differ).
        let (mut seg, mut track) = listeners(&s.cfg, &*s.asr);
        if let Some(sg) = seg.as_mut() {
            sg.push(&s.buf);
        }
        if let Some(t) = track.as_mut() {
            for &v in &s.buf {
                t.sample(v);
            }
        }
        (s.seg, s.track) = (seg, track);
    }
}
