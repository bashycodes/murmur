//! Read aloud with a server's voice, chunk by chunk, falling back to the
//! system voice.

use super::*;

/// One chunk from a server voice.
pub(super) enum Chunk {
    Audio(Vec<u8>),
    /// Not for the server's voice (this language): this PC reads it.
    Here(String),
    /// The server failed (or is gone): this PC reads the rest.
    Failed,
}

pub(super) type Fetch = Arc<dyn Fn(&str) -> Chunk + Send + Sync>;

/// Read aloud with a server's voice (the own AI server's, or
/// murmur-server's, D137), one sentence chunk
/// (`murmur_core::read_aloud::chunks`) per request: chunk `n + 1` is
/// fetched while chunk `n` plays, and they play in order. With nothing
/// played yet (the first chunk failed, or its audio won't play) the system
/// voice reads the whole text; a later failure ends the reading with its
/// error. A new turn (Esc, another read) drops what arrives and asks for
/// nothing more.
pub(super) struct OwnVoiceReading {
    pub(super) platform: Arc<dyn Platform>,
    /// `Controller::speech_turn`: (turn, paused).
    pub(super) turns: Arc<Mutex<(u64, bool)>>,
    pub(super) turn: u64,
    pub(super) fetch: Fetch,
    /// Audio began to play (the card stops "Generating…"): passed to the
    /// first chunk's voice only.
    pub(super) started: Started,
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
    pub(super) fn run(
        self,
        text: String,
        lang: String,
        voice: String,
        rate: f64,
        done: SpeechDone,
    ) {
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
                let failed = matches!(chunk, Chunk::Failed);
                if tx.send(chunk).is_err() || failed {
                    return;
                }
            }
        });
        // This PC's voice reads chunk `i` onwards (all of it from the start).
        let rest = |i: usize, done: SpeechDone| {
            let (rest, started) = if i == 0 {
                (text.clone(), boxed(self.started.clone()))
            } else {
                (parts[i..].join(" "), quiet())
            };
            self.platform
                .speak(&rest, &lang, &voice, rate, started, done)
        };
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
                    Chunk::Failed => {
                        rest(i, done);
                        if t.1 {
                            self.platform.pause_speech(true);
                        }
                        return;
                    }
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
                Err(_) => return rest(i, done),
                Ok(()) if i + 1 == n => return done(Ok(())),
                Ok(()) => {}
            }
        }
    }
}
