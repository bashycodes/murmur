//! The webhook sink of a voice action (D105): the dictation is POSTed as
//! JSON to the URL the action holds. The code is shared with Android:
//! `murmur_router::webhook` (check, redaction, body, failure text) and
//! `murmur_cloud::webhook::post` (the `webhook` feature).

pub use murmur_router::webhook::{
    body, check_url_with_key, clean_key, key_to_send, redact, Failure,
};

/// Webhooks need network code: not in the client-only (`local,app`) build.
pub const CAN_WEBHOOK: bool = cfg!(feature = "webhook");

/// Overlay text after a successful send.
pub const SENT: &str = "Sent to webhook";
/// Overlay text when Esc came too late: the request had already gone out.
pub const ALREADY_SENT: &str = "Already sent to webhook";

/// A send as the action's report has it: a 2xx is done, anything else
/// fails with the pill's text (`Webhook failed (HTTP 500)`).
pub fn outcome(r: Result<u16, Failure>) -> crate::voice_actions::Outcome {
    use crate::voice_actions::Outcome;
    match murmur_router::webhook::outcome(r) {
        Ok(()) => Outcome::Done,
        Err(text) => Outcome::Failed(text),
    }
}

/// POST `body` (JSON) to `url`, with a key header: `Ok(status)` on a 2xx answer.
#[cfg(feature = "webhook")]
pub use murmur_cloud::webhook::post;

/// Without the `webhook` feature there is no network code to send with.
#[cfg(not(feature = "webhook"))]
pub fn post(_url: &str, _body: &str, _key: Option<(&str, &str)>) -> Result<u16, Failure> {
    Err(Failure::Other("this build cannot send to a webhook".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_name_the_http_status() {
        use crate::voice_actions::Outcome;
        assert_eq!(
            outcome(Err(Failure::Status(503))),
            Outcome::Failed("Webhook failed (HTTP 503)".into())
        );
        assert_eq!(
            outcome(Err(Failure::Other("could not connect".into()))),
            Outcome::Failed("Webhook failed: could not connect".into())
        );
        assert_eq!(outcome(Ok(204)), Outcome::Done);
    }
}
