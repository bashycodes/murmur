//! `POST /v1/murmur/dictate` (D205): an app asks Murmur to listen. The
//! request becomes a [`Call`] the HTTP side hands to the dictation
//! controller (`Input::ApiDictate`), which runs it as the user's own
//! hands-free dictation (their mic, endpoint, engine and cleanup level, the
//! Other style group) and answers on the call's [`Reply`] instead of
//! pasting. Nothing reaches History, Insights, learn-from-edits, plugins or
//! the debug log.

use std::sync::Arc;

use super::ApiError;

/// Where an API dictation's result goes (the HTTP side's channel).
pub trait Reply: Send + Sync {
    /// The live transcript so far (only with `stream`): the raw partial,
    /// which may still change.
    fn partial(&self, text: &str);
    /// The end: the text (cleaned at the user's level) or why there is
    /// none. Called once.
    fn done(&self, result: Result<String, ApiError>);
    /// The caller hung up: the recording is cancelled.
    fn gone(&self) -> bool;
}

/// One dictate request on its way to the controller.
#[derive(Clone)]
pub struct Call {
    /// The key's name, shown on the bar ("Sending to …").
    pub app: String,
    /// `None` = the user's languages.
    pub language: Option<String>,
    /// Live partials as SSE deltas (the session asks for partials).
    pub stream: bool,
    pub reply: Arc<dyn Reply>,
}

impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Call").field("app", &self.app).finish()
    }
}

/// `Input` compares calls by their reply channel.
impl PartialEq for Call {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.reply, &o.reply)
    }
}
impl Eq for Call {}

pub fn busy() -> ApiError {
    ApiError::new(503, "busy", "You are dictating; try again in a moment")
}

pub fn cancelled() -> ApiError {
    ApiError::new(409, "cancelled", "Cancelled in Murmur")
}

pub fn mic_unavailable() -> ApiError {
    ApiError::new(503, "mic_unavailable", "Murmur couldn't use the microphone")
}

/// Names only the engine's kind: the engine's own error can hold a
/// server's address, so it stays on the user's bar.
pub fn engine_failed(engine: Option<&str>) -> ApiError {
    let on = match engine {
        Some("local") => " on this PC",
        Some("remote") => " on the Murmur server",
        Some("cloud") => " in the cloud",
        _ => "",
    };
    ApiError::new(502, "engine_failed", format!("Speech to text failed{on}"))
}

pub fn timed_out() -> ApiError {
    ApiError::new(502, "engine_failed", "Speech to text timed out")
}

/// What a new partial adds to the text already streamed: whole words only
/// (the last one may still grow), and only an extension (a revised
/// partial sends nothing; `done` has the final text).
pub fn delta<'a>(sent: &str, partial: &'a str) -> Option<&'a str> {
    let whole = partial.rfind(' ').map_or("", |i| &partial[..i]);
    whole
        .strip_prefix(sent)
        .filter(|d| !d.is_empty() && (sent.is_empty() || d.starts_with(' ')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_words_extending_the_streamed_text_are_deltas() {
        assert_eq!(delta("", "so"), None, "the last word may still grow");
        assert_eq!(delta("", "so the"), Some("so"));
        assert_eq!(delta("so", "so then plan"), Some(" then"));
        assert_eq!(delta("so then", "so then plan"), None);
        assert_eq!(delta("so then", "so then plan is"), Some(" plan"));
        // A revision: nothing until it extends what was sent.
        assert_eq!(delta("so then", "go then plan is"), None);
    }

    #[test]
    fn an_engine_failure_names_only_the_kind() {
        assert_eq!(
            engine_failed(Some("remote")).message,
            "Speech to text failed on the Murmur server"
        );
        assert_eq!(engine_failed(None).message, "Speech to text failed");
    }
}
