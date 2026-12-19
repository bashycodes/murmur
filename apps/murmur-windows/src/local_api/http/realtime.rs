//! Live transcription over WebSocket (D204): OpenAI's realtime
//! transcription subset at `GET /v1/realtime?intent=transcription`.
//!
//! * The upgrade passes the same gate as every route (Host, switch, key,
//!   rate) and takes the one job slot for the socket's whole life.
//! * Each turn (audio up to the caller's `input_audio_buffer.commit`) is
//!   one ordinary dictation on the socket's own engine: `start_session`,
//!   `push_audio`, `partial` (live deltas), `commit` (the final text after
//!   the user's cleanup level). `turn_detection` is always null.
//! * The user starting their own dictation ends the socket with an `error`
//!   `preempted`: the user always wins. So do turning the API off and
//!   removing the socket's key.
//! * Bounded: a small command queue (a busy engine stops the socket being
//!   read), an idle limit and a whole-session limit ([`Limits`]).
//! * Audio and text are never logged nor kept in History.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use base64::Engine as _;
use murmur_core::audio::Resampler;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;

use super::{admit, error, error_event, stopped, Busy, Ctx};
use crate::core_api::{CommitStatus, CoreApi, FieldContext};
use crate::local_api::{parse_language, random_chars, session_config, speech_on, ApiError};
use crate::prefs::Prefs;

/// Largest client message: about 20 s of 24 kHz audio in base64.
pub const MAX_MESSAGE: usize = 1 << 20;
/// Client events waiting for the engine. When full the socket is not read
/// (TCP pushes back on the caller), so memory stays bounded.
const QUEUE: usize = 16;

/// How long a socket may last.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// No audio, commit or engine work for this long closes it.
    pub idle: Duration,
    /// Closed after this long whatever it does, so no app holds the one
    /// job slot for ever.
    pub session: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            idle: Duration::from_secs(60),
            session: Duration::from_secs(30 * 60),
        }
    }
}
/// OpenAI's floor for a commit: 100 ms of audio.
const MIN_TURN: usize = 1600;
/// How often the socket looks at the user's dictation and the idle time.
const TICK: Duration = Duration::from_millis(100);
/// How often an open turn's live text is read between appends.
const LIVE: Duration = Duration::from_millis(200);

pub(super) async fn socket(
    State(ctx): State<Arc<Ctx>>,
    headers: HeaderMap,
    uri: Uri,
    ws: WebSocketUpgrade,
) -> Response {
    match open(&ctx, &headers, &uri).await {
        Err(e) => error(e),
        Ok((core, prefs, busy, key)) => ws
            .max_message_size(MAX_MESSAGE)
            .max_frame_size(MAX_MESSAGE)
            .on_upgrade(move |s| run(s, ctx, core, prefs, busy, key)),
    }
}

/// Everything refused as a plain HTTP error, before the upgrade.
async fn open(
    ctx: &Arc<Ctx>,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<(Arc<dyn CoreApi>, Prefs, Busy, String), ApiError> {
    let key = admit(ctx, headers)?;
    if !uri
        .query()
        .is_some_and(|q| q.split('&').any(|p| p == "intent=transcription"))
    {
        return Err(ApiError::new(
            400,
            "bad_request",
            "Only ?intent=transcription is served",
        ));
    }
    if ctx.shared.dictating.load(Ordering::SeqCst) {
        return Err(preempted());
    }
    let prefs = ctx.shared.prefs.read().unwrap().clone();
    speech_on(&prefs)?;
    let busy = Busy::take(ctx)?;
    let factory = ctx.shared.engine.clone();
    let core = tokio::task::spawn_blocking(move || factory())
        .await
        .map_err(|_| stopped())?
        .map_err(|m| ApiError::new(502, "engine_failed", m))?;
    Ok((core, prefs, busy, key))
}

fn preempted() -> ApiError {
    ApiError::new(409, "preempted", "The user is dictating")
}

fn bad(m: impl Into<String>) -> ApiError {
    ApiError::new(400, "bad_request", m)
}

/// The socket: client events go to the worker that owns the engine, its
/// events come back here, and a tick watches the user, the switch, the
/// key and the limits.
async fn run(
    mut ws: WebSocket,
    ctx: Arc<Ctx>,
    core: Arc<dyn CoreApi>,
    prefs: Prefs,
    busy: Busy,
    key: String,
) {
    let (out, mut events) = tokio::sync::mpsc::unbounded_channel();
    let (cmds, rx) = mpsc::sync_channel(QUEUE);
    let stop = Arc::new(AtomicBool::new(false));
    // Set while a commit runs: a long cleanup is not idleness.
    let working = Arc::new(AtomicBool::new(false));
    let (c2, s2, w2) = (core.clone(), stop.clone(), working.clone());
    tokio::task::spawn_blocking(move || {
        // The slot is freed when the last engine call returns, not before.
        let _busy = busy;
        Turns::new(c2, &prefs, out).run(rx, &s2, &w2);
    });
    let limits = ctx.shared.realtime;
    let mut tick = tokio::time::interval(TICK);
    let started = tokio::time::Instant::now();
    let mut last = started;
    // A command the full queue couldn't take; the socket isn't read meanwhile.
    let mut pending: Option<Cmd> = None;
    let mut n = 0u64;
    let end = loop {
        let ev = tokio::select! {
            m = ws.recv(), if pending.is_none() => match m {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break None,
                Some(Ok(Message::Text(t))) => match parse(&t) {
                    Ok(c) => {
                        if matches!(c, Cmd::Append(_) | Cmd::Commit) {
                            last = tokio::time::Instant::now();
                        }
                        if let Err(mpsc::TrySendError::Full(c)) = cmds.try_send(c) {
                            pending = Some(c);
                        }
                        continue;
                    }
                    Err(e) => error_event(e),
                },
                Some(Ok(Message::Binary(_))) => error_event(bad("Send JSON events as text messages")),
                Some(Ok(_)) => continue,
            },
            Some(ev) = events.recv() => {
                last = tokio::time::Instant::now();
                ev
            }
            _ = tick.tick() => {
                if let Some(c) = pending.take() {
                    if let Err(mpsc::TrySendError::Full(c)) = cmds.try_send(c) {
                        pending = Some(c);
                    }
                }
                if let Some(e) = ended(&ctx, &key) {
                    break Some(e);
                }
                if started.elapsed() >= limits.session {
                    break Some(ApiError::new(408, "session_expired", "The session reached its time limit"));
                }
                // Waiting on a busy engine is not the caller's idleness, nor
                // is an engine event not yet sent: select! may pick this tick
                // over a ready `completed`, and the worker emits before it
                // clears `working`.
                let waiting =
                    working.load(Ordering::SeqCst) || pending.is_some() || !events.is_empty();
                if !waiting && last.elapsed() >= limits.idle {
                    break Some(ApiError::new(408, "idle_timeout", "No audio or commit for too long"));
                }
                continue;
            }
        };
        if send(&mut ws, ev, &mut n).await.is_err() {
            break None;
        }
    };
    stop.store(true, Ordering::SeqCst);
    drop(cmds);
    // Stops a commit in flight; the worker then ends and frees the slot.
    core.cancel();
    if let Some(e) = end {
        let _ = send(&mut ws, error_event(e), &mut n).await;
        let _ = ws.send(Message::Close(None)).await;
    }
}

/// Why an open socket must end now: the user dictates, the API was turned
/// off, or the socket's key was removed.
fn ended(ctx: &Ctx, key: &str) -> Option<ApiError> {
    if ctx.shared.dictating.load(Ordering::SeqCst) {
        Some(preempted())
    } else if !ctx.shared.prefs.read().unwrap().local_api.on {
        Some(ApiError::new(
            503,
            "api_off",
            "The local API was turned off in Murmur",
        ))
    } else if !ctx.shared.keys.lock().unwrap().contains(key) {
        Some(ApiError::new(
            401,
            "invalid_api_key",
            "The key was removed in Murmur",
        ))
    } else {
        None
    }
}

/// Sends a server event with its `event_id`.
async fn send(ws: &mut WebSocket, mut ev: Value, n: &mut u64) -> Result<(), axum::Error> {
    *n += 1;
    ev["event_id"] = format!("event_{n}").into();
    ws.send(Message::Text(ev.to_string().into())).await
}

#[derive(Debug, PartialEq)]
enum Cmd {
    /// `session.update`: the audio rate and the language (`Some(None)` =
    /// the user's), each `None` when not given.
    Update {
        rate: Option<u32>,
        language: Option<Option<String>>,
    },
    /// Raw PCM16 bytes (an odd byte waits for the next append).
    Append(Vec<u8>),
    Commit,
    Clear,
}

/// A client event. Only OpenAI's current session shape
/// (`session.audio.input.…`) is read, not the beta one.
fn parse(t: &str) -> Result<Cmd, ApiError> {
    let v: Value = serde_json::from_str(t).map_err(|_| bad("Each message must be a JSON event"))?;
    match v["type"].as_str().unwrap_or("") {
        "session.update" => session_update(&v["session"]),
        "input_audio_buffer.append" => {
            let b = base64::engine::general_purpose::STANDARD
                .decode(v["audio"].as_str().unwrap_or(""))
                .map_err(|_| bad("audio must be base64 PCM16"))?;
            Ok(Cmd::Append(b))
        }
        "input_audio_buffer.commit" => Ok(Cmd::Commit),
        "input_audio_buffer.clear" => Ok(Cmd::Clear),
        t => Err(bad(format!("Unsupported event type '{t}'"))),
    }
}

fn session_update(s: &Value) -> Result<Cmd, ApiError> {
    let input = &s["audio"]["input"];
    let unsupported = || {
        ApiError::new(
            400,
            "unsupported_format",
            "Audio must be PCM16 at 24000 or 16000 Hz",
        )
    };
    let rate = match &input["format"] {
        Value::Null => None,
        f if f["type"] == "audio/pcm" => Some(f["rate"].as_u64().unwrap_or(24_000)),
        _ => return Err(unsupported()),
    };
    if rate.is_some_and(|r| r != 24_000 && r != 16_000) {
        return Err(unsupported());
    }
    let language = match &input["transcription"]["language"] {
        Value::Null => None,
        l => Some(parse_language(l.as_str().unwrap_or("?"))?),
    };
    if !input["turn_detection"].is_null() {
        return Err(bad("turn_detection must be null: commit each turn"));
    }
    Ok(Cmd::Update {
        rate: rate.map(|r| r as u32),
        language,
    })
}

/// The open turn.
struct Turn {
    item: String,
    samples: usize,
    /// The live text already sent as deltas.
    sent: String,
    /// Over the cap: further audio is dropped until the commit.
    full: bool,
}

/// The worker: owns the engine and turns client commands into events.
/// Blocking (a commit runs the user's whole pipeline).
struct Turns {
    core: Arc<dyn CoreApi>,
    prefs: Prefs,
    out: UnboundedSender<Value>,
    id: String,
    rate: u32,
    language: Option<String>,
    resampler: Resampler,
    /// The odd last byte of an append, first byte of the next.
    odd: Option<u8>,
    turn: Option<Turn>,
    count: u32,
    last_item: Option<String>,
    /// Samples a turn may hold: the user's own longest dictation.
    cap: usize,
}

impl Turns {
    fn new(core: Arc<dyn CoreApi>, prefs: &Prefs, out: UnboundedSender<Value>) -> Turns {
        Turns {
            core,
            out,
            id: format!("sess_{}", random_chars(16).unwrap_or_default()),
            rate: 24_000,
            language: None,
            resampler: Resampler::new(24_000),
            odd: None,
            turn: None,
            count: 0,
            last_item: None,
            cap: prefs.policy().max_samples() as usize,
            prefs: prefs.clone(),
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Cmd>, stop: &AtomicBool, working: &AtomicBool) {
        self.emit(json!({ "type": "session.created", "session": self.session() }));
        while !stop.load(Ordering::SeqCst) {
            match rx.recv_timeout(LIVE) {
                Ok(Cmd::Commit) => {
                    working.store(true, Ordering::SeqCst);
                    self.commit();
                    working.store(false, Ordering::SeqCst);
                }
                Ok(c) => self.handle(c),
                Err(mpsc::RecvTimeoutError::Timeout) => self.live(),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if self.turn.is_some() {
            self.core.cancel();
        }
    }

    fn emit(&self, ev: Value) {
        let _ = self.out.send(ev);
    }

    fn session(&self) -> Value {
        json!({
            "type": "transcription", "object": "realtime.transcription_session", "id": self.id,
            "audio": { "input": {
                "format": { "type": "audio/pcm", "rate": self.rate },
                "transcription": { "model": "murmur", "language": self.language },
                "turn_detection": null,
            }},
        })
    }

    fn handle(&mut self, c: Cmd) {
        match c {
            Cmd::Update { rate, language } => {
                // Both apply from the next turn.
                if let Some(r) = rate {
                    self.rate = r;
                }
                if let Some(l) = language {
                    self.language = l;
                }
                self.emit(json!({ "type": "session.updated", "session": self.session() }));
            }
            Cmd::Append(b) => self.append(b),
            Cmd::Commit => self.commit(),
            Cmd::Clear => {
                if self.turn.take().is_some() {
                    self.core.cancel();
                }
                self.odd = None;
                self.emit(json!({ "type": "input_audio_buffer.cleared" }));
            }
        }
    }

    fn append(&mut self, mut bytes: Vec<u8>) {
        if let Some(b) = self.odd.take() {
            bytes.insert(0, b);
        }
        if bytes.len() % 2 == 1 {
            self.odd = bytes.pop();
        }
        let pcm: Vec<i16> = bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        if self.turn.is_none() {
            self.resampler = Resampler::new(self.rate);
            let mut cfg = session_config(&self.prefs, self.language.as_deref(), None, self.cap);
            // Live text even when the user's own preview is off: it is what
            // the caller opened a socket for.
            cfg.partial_interval_ms = cfg.partial_interval_ms.or(Some(1000));
            if let Err(m) = self.core.start_session(cfg) {
                self.emit(error_event(ApiError::new(502, "engine_failed", m)));
                return;
            }
            self.core.set_context(FieldContext::default());
            self.count += 1;
            self.turn = Some(Turn {
                item: format!("item_{}_{}", &self.id[5..], self.count),
                samples: 0,
                sent: String::new(),
                full: false,
            });
        }
        let mut out = Vec::with_capacity(pcm.len());
        self.resampler.push(&pcm, &mut out);
        let t = self.turn.as_mut().expect("opened above");
        if t.samples + out.len() > self.cap {
            if !t.full {
                t.full = true;
                let s = self.cap / 16_000;
                let most = if s >= 60 {
                    format!("{} min", s / 60)
                } else {
                    format!("{s} s")
                };
                self.emit(error_event(ApiError::new(
                    400,
                    "too_large",
                    format!("A turn holds up to {most} of audio: commit it"),
                )));
            }
            return;
        }
        t.samples += out.len();
        self.core.push_audio(&out);
        self.live();
    }

    /// A delta when the live text grew. A revised live text sends nothing;
    /// the completed transcript is the authority.
    fn live(&mut self) {
        let Some(t) = self.turn.as_mut() else { return };
        let Some(now) = self.core.partial() else {
            return;
        };
        if let Some(d) = now.strip_prefix(t.sent.as_str()).filter(|d| !d.is_empty()) {
            let ev = json!({
                "type": "conversation.item.input_audio_transcription.delta",
                "item_id": t.item, "content_index": 0, "delta": d,
            });
            t.sent = now;
            self.emit(ev);
        }
    }

    fn commit(&mut self) {
        self.odd = None;
        let t = match self.turn.take() {
            Some(t) if t.samples >= MIN_TURN => t,
            t => {
                if t.is_some() {
                    self.core.cancel();
                }
                self.emit(error_event(ApiError::new(
                    400,
                    "input_audio_buffer_commit_empty",
                    "Commit needs at least 100 ms of audio",
                )));
                return;
            }
        };
        self.emit(json!({
            "type": "input_audio_buffer.committed",
            "item_id": t.item, "previous_item_id": self.last_item,
        }));
        let r = self.core.commit();
        self.emit(if r.status == CommitStatus::Error {
            let e = ApiError::new(
                502,
                "engine_failed",
                r.error.unwrap_or_else(|| "The engine failed".into()),
            );
            let mut err = error_event(e)["error"].take();
            err["param"] = Value::Null;
            json!({
                "type": "conversation.item.input_audio_transcription.failed",
                "item_id": t.item, "content_index": 0, "error": err,
            })
        } else {
            json!({
                "type": "conversation.item.input_audio_transcription.completed",
                // The dictation's trailing paste space is not text.
                "item_id": t.item, "content_index": 0, "transcript": r.plain().trim(),
            })
        });
        self.last_item = Some(t.item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_events_parse() {
        let b64 = base64::engine::general_purpose::STANDARD.encode([1u8, 0, 0xFF, 0xFF]);
        assert_eq!(
            parse(&format!(
                r#"{{"type":"input_audio_buffer.append","audio":"{b64}"}}"#
            ))
            .unwrap(),
            Cmd::Append(vec![1, 0, 0xFF, 0xFF])
        );
        assert_eq!(
            parse(r#"{"type":"input_audio_buffer.commit"}"#).unwrap(),
            Cmd::Commit
        );
        let ga = r#"{"type":"session.update","session":{"type":"transcription","audio":{"input":{"format":{"type":"audio/pcm","rate":16000},"transcription":{"model":"gpt-4o-transcribe","language":"EN"},"turn_detection":null}}}}"#;
        assert_eq!(
            parse(ga).unwrap(),
            Cmd::Update {
                rate: Some(16_000),
                language: Some(Some("en".into()))
            }
        );
        let code = |t: &str| parse(t).unwrap_err().code;
        // The beta event is not served.
        assert_eq!(
            code(r#"{"type":"transcription_session.update","session":{}}"#),
            "bad_request"
        );
        assert_eq!(
            code(
                r#"{"type":"session.update","session":{"audio":{"input":{"format":{"type":"audio/pcmu"}}}}}"#
            ),
            "unsupported_format"
        );
        assert_eq!(
            code(
                r#"{"type":"session.update","session":{"audio":{"input":{"format":{"type":"audio/pcm","rate":48000}}}}}"#
            ),
            "unsupported_format"
        );
        assert_eq!(
            code(
                r#"{"type":"session.update","session":{"audio":{"input":{"turn_detection":{"type":"server_vad"}}}}}"#
            ),
            "bad_request"
        );
        assert_eq!(
            code(r#"{"type":"input_audio_buffer.append","audio":"%%"}"#),
            "bad_request"
        );
        assert_eq!(code(r#"{"type":"response.create"}"#), "bad_request");
        assert_eq!(code("not json"), "bad_request");
    }
}
