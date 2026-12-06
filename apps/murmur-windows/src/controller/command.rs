//! Command Mode: read the selection, run the spoken instruction on it, and
//! check the selection is still there before the answer replaces it.

use super::*;

impl Controller {
    /// Command Mode: read the selection once the chord is up (so a Ctrl+C
    /// fallback is not read as Ctrl+Win+Alt+C), in parallel with the ASR
    /// commit. The result waits in the session for [`Self::run_command`].
    pub(super) fn begin_selection_capture(&self, session: SessionId) {
        let (tx, rx) = std::sync::mpsc::channel();
        // A push-to-talk turned into a command (Ctrl+Win, then Alt) began
        // as a dictation: it becomes a command session here.
        if let Some(i) = self.shared.sessions.lock().unwrap().get_mut(&session) {
            i.command.get_or_insert_with(CommandInfo::default).selection = Some(rx);
        }
        let platform = self.platform.clone();
        let spawned = std::thread::Builder::new()
            .name("murmur-selection".into())
            .spawn(move || {
                platform.wait_shortcut_released();
                let _ = tx.send(platform.capture_selection());
            });
        if let Err(e) = spawned {
            eprintln!("[command] {e}");
        }
    }

    /// Run the spoken instruction on the captured selection (off-thread);
    /// the rewrite comes back as `CommandFinished`, the answer to a
    /// question as `CommandAnswered`. Before a rewrite replaces the
    /// selection the selection is read again: changed (or unreadable)
    /// = nothing is pasted. Cancelled (Esc, the processing timeout) =
    /// nothing is sent back and nothing is pasted.
    pub(super) fn run_command(&self, session: SessionId, instruction: String) {
        let (selection, cancelled) = {
            let mut g = self.shared.sessions.lock().unwrap();
            let Some(i) = g.get_mut(&session) else { return };
            let cancelled = i.cancelled.clone();
            let Some(cmd) = i.command.as_mut() else {
                return;
            };
            cmd.instruction = instruction.clone();
            (cmd.selection.take(), cancelled)
        };
        let core = self.core.clone();
        let shared = self.shared.clone();
        let tx = self.tx.clone();
        let platform = self.platform.clone();
        let voice = self.prefs.read().unwrap().read_aloud_voice.clone();
        std::thread::spawn(move || {
            let selected = match selection {
                Some(rx) => rx
                    .recv_timeout(SELECTION_WAIT)
                    .unwrap_or_else(|_| Err(SELECTION_FAILED.to_string())),
                None => Ok(None),
            };
            let result = selected.and_then(|sel| {
                if cancelled.load(Ordering::SeqCst) {
                    return Err(PASTE_CANCELLED.to_string());
                }
                if let Some(cmd) = shared
                    .sessions
                    .lock()
                    .unwrap()
                    .get_mut(&session)
                    .and_then(|i| i.command.as_mut())
                {
                    cmd.original = sel.clone();
                }
                let r = match core.command(
                    &instruction,
                    sel.as_deref(),
                    murmur_core::command::DEFAULT_TIMEOUT,
                )? {
                    CommandOutput::Text(text) => {
                        selection_unchanged(sel.as_deref(), || platform.capture_selection())
                            .map(|()| CommandOutput::Text(text))
                    }
                    answer => Ok(answer),
                };
                if let (Ok(CommandOutput::Text(text)), Some(cmd)) = (
                    &r,
                    shared
                        .sessions
                        .lock()
                        .unwrap()
                        .get_mut(&session)
                        .and_then(|i| i.command.as_mut()),
                ) {
                    cmd.result = Some(text.clone());
                }
                r.map(|out| (out, sel))
            });
            let _ = tx.send(match result {
                Ok((CommandOutput::Answer(answer), _)) => {
                    Input::CommandAnswered { session, answer }
                }
                // Read aloud speaks the selection itself, never a reply.
                Ok((CommandOutput::Speak { lang }, Some(text))) if !text.trim().is_empty() => {
                    let notice = crate::tts::choose_voice(&platform.voices(), &voice, &lang).1;
                    Input::CommandSpeak {
                        session,
                        text,
                        lang,
                        voice,
                        notice,
                    }
                }
                Ok((CommandOutput::Speak { .. }, _)) => Input::CommandFinished {
                    session,
                    result: Err(crate::dictation::READ_ALOUD_NO_SELECTION.into()),
                },
                Ok((CommandOutput::Text(text), _)) => Input::CommandFinished {
                    session,
                    result: Ok(text),
                },
                Err(e) => Input::CommandFinished {
                    session,
                    result: Err(e),
                },
            });
        });
    }
}

/// Command Mode: the selection could not be read in time.
pub const SELECTION_FAILED: &str = "Couldn't read the selected text";

/// Command Mode: the selection changed while the AI worked.
pub const SELECTION_CHANGED: &str = "Selection changed: text left unchanged";

/// The "paste" outcome of a Command Mode answer: shown, never pasted.
pub const ANSWERED: &str = "answered";
/// History "paste" outcome of a selection read aloud (nothing pasted).
pub const SPOKEN: &str = "spoken";

/// Command Mode, before a rewrite replaces `original` (the selection the
/// command ran on): `read_now` reads the selection again, and anything
/// but the same text (another selection, none, a read error) is
/// [`SELECTION_CHANGED`]. Text generated at the cursor (`original` blank)
/// replaces nothing and is not checked.
pub(super) fn selection_unchanged(
    original: Option<&str>,
    read_now: impl FnOnce() -> Result<Option<String>, String>,
) -> Result<(), String> {
    let Some(original) = original.filter(|s| !s.trim().is_empty()) else {
        return Ok(());
    };
    match read_now() {
        Ok(Some(now)) if now == original => Ok(()),
        _ => Err(SELECTION_CHANGED.to_string()),
    }
}
