//! `POST /v1/murmur/dictate` (D205): Murmur listens with the user's mic and
//! answers with the text. The request goes to the dictation controller as a
//! [`Call`]; it answers on a channel this side reads.

use std::sync::Mutex;

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use super::*;
use crate::local_api::dictate::{busy, delta, Call, Reply};

/// Hands a call to the dictation controller (`Input::ApiDictate`). A call
/// it drops unanswered ends the request with `server_error`.
pub type Dictate = Arc<dyn Fn(Call) + Send + Sync>;

/// The body is a few fields; anything larger is not a dictate request.
const MAX_BODY: usize = 64 * 1024;

enum Ev {
    Delta(String),
    Done(Result<String, ApiError>),
}

struct Chan {
    tx: UnboundedSender<Ev>,
    /// The words already sent as deltas.
    sent: Mutex<String>,
}

impl Reply for Chan {
    fn partial(&self, text: &str) {
        let mut sent = self.sent.lock().unwrap();
        if let Some(d) = delta(&sent, text).map(str::to_string) {
            sent.push_str(&d);
            let _ = self.tx.send(Ev::Delta(d));
        }
    }
    fn done(&self, result: Result<String, ApiError>) {
        let _ = self.tx.send(Ev::Done(result));
    }
    fn gone(&self) -> bool {
        self.tx.is_closed()
    }
}

pub(super) async fn dictate(
    State(ctx): State<Arc<Ctx>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (stream, mut rx) = match start(&ctx, &headers, body).await {
        Ok(s) => s,
        Err(e) => return error(e),
    };
    if stream {
        return sse(rx);
    }
    // Dropping `rx` (the caller hung up) cancels the recording.
    loop {
        match rx.recv().await {
            Some(Ev::Done(Ok(text))) => {
                return json(StatusCode::OK, serde_json::json!({ "text": text }))
            }
            Some(Ev::Done(Err(e))) => return error(e),
            Some(Ev::Delta(_)) => {}
            None => return error(stopped()),
        }
    }
}

/// Checks the request and hands the call to the controller.
async fn start(
    ctx: &Arc<Ctx>,
    headers: &HeaderMap,
    body: Body,
) -> Result<(bool, UnboundedReceiver<Ev>), ApiError> {
    let id = admit(ctx, headers)?;
    let bad = |m: &str| ApiError::new(400, "bad_request", m);
    let bytes = axum::body::to_bytes(body, MAX_BODY)
        .await
        .map_err(|_| bad("The body is too large"))?;
    // Both fields are optional, and so is the body; `model` and any other
    // field are ignored.
    let v: serde_json::Value = if bytes.iter().all(u8::is_ascii_whitespace) {
        serde_json::json!({})
    } else {
        serde_json::from_slice(&bytes).map_err(|_| bad("Send a JSON object"))?
    };
    if !v.is_object() {
        return Err(bad("Send a JSON object"));
    }
    let language = match &v["language"] {
        serde_json::Value::Null => None,
        serde_json::Value::String(l) => parse_language(l)?,
        _ => return Err(bad("language must be a string")),
    };
    let stream = match &v["stream"] {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        _ => return Err(bad("stream must be true or false")),
    };
    speech_on(&ctx.shared.prefs.read().unwrap())?;
    // A real 503 + Retry-After before a stream starts; the controller
    // checks again (a dictation may start meanwhile).
    if ctx.shared.dictating.load(Ordering::SeqCst) {
        return Err(busy());
    }
    let app = ctx
        .shared
        .keys
        .lock()
        .unwrap()
        .views()
        .into_iter()
        .find(|k| k.id == id)
        .map(|k| k.name)
        .unwrap_or_default();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let reply = Arc::new(Chan {
        tx,
        sent: Mutex::default(),
    });
    (ctx.shared.dictate)(Call {
        app,
        language,
        stream,
        reply,
    });
    Ok((stream, rx))
}

/// OpenAI's transcription events: a `transcript.text.delta` per new whole
/// word of the live transcript, then `transcript.text.done` with the
/// cleaned text (or an `error` event).
fn sse(rx: UnboundedReceiver<Ev>) -> Response {
    let events = futures_util::stream::unfold(Some(rx), |rx| async move {
        let mut rx = rx?;
        let (ev, more) = match rx.recv().await {
            Some(Ev::Delta(d)) => (
                serde_json::json!({ "type": "transcript.text.delta", "delta": d }),
                true,
            ),
            Some(Ev::Done(Ok(text))) => (
                serde_json::json!({ "type": "transcript.text.done", "text": text }),
                false,
            ),
            Some(Ev::Done(Err(e))) => (error_event(e), false),
            None => (error_event(stopped()), false),
        };
        Some((
            Ok::<_, Infallible>(Event::default().data(ev.to_string())),
            more.then_some(rx),
        ))
    });
    // A short ping: a write is how a hang-up is noticed while the user talks.
    Sse::new(events)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(2))
                .text("ping"),
        )
        .into_response()
}
