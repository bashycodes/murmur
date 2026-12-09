//! Read aloud with a server's voice, chunk by chunk. D173: that server is
//! Read aloud's one engine; when it fails the reading ends with a sentence
//! naming it (this PC's voice reads only what the server can't: another
//! language).

use super::*;

/// One chunk from a server voice.
pub(super) enum Chunk {
    Audio(Vec<u8>),
    /// Not for the server's voice (this language): this PC reads it.
    Here(String),
    /// The server failed (or is gone): the reading ends with this
    /// sentence naming it (D173).
    Failed(String),
}

pub(super) type Fetch = Arc<dyn Fn(&str) -> Chunk + Send + Sync>;

/// Read aloud with a server's voice (the own AI server's, or
/// murmur-server's, D137), one sentence chunk
/// (`murmur_core::read_aloud::chunks`) per request: chunk `n + 1` is
/// fetched while chunk `n` plays, and they play in order. A chunk that
/// fails, or whose audio won't play, ends the reading with the sentence
/// naming the engine (D173: no other voice takes over). A new turn (Esc,
/// another read) drops what arrives and asks for nothing more.
pub(super) struct OwnVoiceReading {
    pub(super) platform: Arc<dyn Platform>,
    /// `Controller::speech_turn`: (turn, paused).
    pub(super) turns: Arc<Mutex<(u64, bool)>>,
    pub(super) turn: u64,
    pub(super) fetch: Fetch,
    /// Audio began to play (the card stops "Generating…"): passed to the
    /// first chunk's voice only.
    pub(super) started: Started,
    /// The engine, for a failure ([`read_aloud_failed`]).
    pub(super) engine: Engine,
}

/// D173: Read aloud's engine failed; `why` as in `engines::why`.
pub(super) fn read_aloud_failed(e: Engine, why: &str) -> String {
    murmur_core::engines::unavailable(Function::ReadAloud, e, "this PC", why)
}

/// A server voice's answer for one chunk ([`Chunk::Failed`] names `e`).
pub(super) fn chunk(e: Engine, r: Option<Result<Vec<u8>, String>>) -> Chunk {
    match r {
        Some(Ok(a)) => Chunk::Audio(a),
        Some(Err(why)) => Chunk::Failed(read_aloud_failed(e, &format!("failed ({why})"))),
        None => Chunk::Failed(read_aloud_failed(e, "isn't set up")),
    }
}

/// A `SpeechStarted` shared by every voice a reading may hand it to.
pub(super) type Started = Arc<dyn Fn() + Send + Sync>;

pub(super) fn boxed(f: Started) -> SpeechStarted {
    Box::new(move || f())
}

/// Nothing to tell: a later chunk starting.
pub(super) fn quiet() -> SpeechStarted {
    Box::new(|| {})
}

impl OwnVoiceReading {
    pub(super) fn live(&self) -> bool {
        self.turns.lock().unwrap().0 == self.turn
    }

    /// Blocking: run it on its own thread.
    pub(super) fn run(self, text: String, voice: String, rate: f64, done: SpeechDone) {
        let mut parts = murmur_core::read_aloud::chunks(&text);
        if parts.is_empty() {
            parts.push(text.clone());
        }
        let n = parts.len();
        // Rendezvous: the fetcher hands chunk `i` over only once chunk
        // `i - 1` ended, so it is never more than one ahead.
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let (fetch, turns, turn) = (self.fetch.clone(), self.turns.clone(), self.turn);
        let to_fetch = parts.clone();
        std::thread::spawn(move || {
            for part in to_fetch {
                if turns.lock().unwrap().0 != turn {
                    return;
                }
                let chunk = fetch(&part);
                let failed = matches!(chunk, Chunk::Failed(_));
                if tx.send(chunk).is_err() || failed {
                    return;
                }
            }
        });
        for (i, chunk) in rx.iter().enumerate() {
            let here = matches!(chunk, Chunk::Here(_));
            let end_rx = {
                let t = self.turns.lock().unwrap();
                if t.0 != self.turn {
                    return; // stopped, or another read began
                }
                let (end_tx, end_rx) = std::sync::mpsc::channel();
                let end: SpeechDone = Box::new(move |r| {
                    let _ = end_tx.send(r);
                });
                let started = if i == 0 {
                    boxed(self.started.clone())
                } else {
                    quiet()
                };
                match chunk {
                    Chunk::Audio(audio) => self.platform.play_audio(audio, started, end),
                    Chunk::Here(l) => self
                        .platform
                        .speak(&parts[i], &l, &voice, rate, started, end),
                    Chunk::Failed(why) => return done(Err(why)),
                }
                if t.1 {
                    self.platform.pause_speech(true);
                }
                end_rx
            };
            // Stop never calls the player's done: check the turn now and then.
            let ended = loop {
                match end_rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(r) => break r,
                    Err(RecvTimeoutError::Timeout) if self.live() => {}
                    Err(_) => return,
                }
            };
            if !self.live() {
                return;
            }
            match ended {
                Err(e) if here => return done(Err(e)),
                Err(e) => {
                    return done(Err(read_aloud_failed(
                        self.engine,
                        &format!("sent audio that won't play ({e})"),
                    )))
                }
                Ok(()) if i + 1 == n => return done(Ok(())),
                Ok(()) => {}
            }
        }
    }
}
