//! D246: why a dictation failed, as its History row keeps it. It follows
//! the phone's words where it has them (`FailReason` in `Retry.kt`, D241). Only sentences written
//! here or by the router are kept: an engine's or a server's own words can
//! hold an address, a path, a key or dictated text.

/// A dictation that got no result in time.
pub const TIMEOUT: &str = "It took too long.";
/// D248: Murmur was quit, updated or shut down before the dictation was done.
pub const CLOSED: &str = "Murmur was closed before the text was ready.";
const OTHER: &str = "The speech engine stopped with an error.";
const NOT_READY: &str = "On-device speech model is not ready.";
const NO_ENGINE: &str = "Speech to text has no engine chosen. Pick one in Settings › Functions.";

/// How this app's own error texts begin, and what the row says for them.
const KNOWN: [(&str, &str); 15] = [
    (CLOSED, CLOSED),
    ("dictation start timed out", TIMEOUT),
    (
        "Too many wrong keys",
        "Too many wrong keys from this address.",
    ),
    (crate::audio::MIC_FAILED, "The microphone stopped working."),
    (
        "Speech model not found",
        "The speech model is missing on this PC.",
    ),
    (
        "Speech model failed to load",
        "The speech model on this PC didn't load.",
    ),
    (
        "Speech model is still loading",
        "The speech model took too long to load.",
    ),
    ("Speech model is not loaded", NOT_READY),
    ("Speech model on this PC is not loaded", NOT_READY),
    ("Dictation disabled", NO_ENGINE),
    ("Speech to text is off", NO_ENGINE),
    (
        "Server unreachable (no server address set",
        "No server configured — set it up in Settings → Engines.",
    ),
    (
        crate::router_adapter::SERVER_UNREACHABLE,
        "The Murmur server can't be reached.",
    ),
    ("Cloud STT failed", "Cloud speech to text failed."),
    (
        "Murmur server settings are invalid",
        "The engine settings aren't valid.",
    ),
];

/// What the user is told for the error `message`: as it is, but where in the
/// code an internal error was is for the debug log only.
pub fn shown(message: String) -> String {
    if message.contains(murmur_core::INTERNAL_ERROR) {
        return OTHER.into();
    }
    message
}

/// The reason to keep for the error `message`; a reason stays as it is.
pub fn of(message: &str) -> String {
    let m = message.trim();
    let m = m.strip_prefix("server_unavailable: ").unwrap_or(m);
    // The router's sentence naming the engine (D171, D178), without the
    // detail in brackets.
    let router = ["Speech to text ", "Hebrew speech "].iter().any(|f| {
        m.strip_prefix(f).is_some_and(|rest| {
            ["is set to ", "has no engine ", "needs your OK "]
                .iter()
                .any(|s| rest.starts_with(s))
        })
    });
    if router {
        let own = m.split('(').next().unwrap_or_default().trim();
        return format!("{}.", own.trim_end_matches('.'));
    }
    KNOWN
        .iter()
        .find(|(start, says)| m.starts_with(start) || m == *says)
        .map_or(OTHER, |(_, says)| says)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use murmur_core::engines::{needs_consent, no_engine, unavailable, Engine, Function};

    #[test]
    fn the_routers_sentence_is_kept_without_its_detail() {
        for s in [
            unavailable(
                Function::Speech,
                Engine::Server,
                "this device",
                "can't be reached",
            ),
            unavailable(
                Function::Speech,
                Engine::OpenRouter,
                "this device",
                "refused the key",
            ),
            unavailable(
                Function::Speech,
                Engine::OwnAi,
                "this device",
                "took too long",
            ),
            no_engine(Function::Speech),
            needs_consent(Function::Speech),
        ] {
            assert_eq!(of(&s), s);
            assert_eq!(of(&format!("server_unavailable: {s}")), s);
        }
        assert_eq!(no_engine(Function::Speech), NO_ENGINE);
        assert_eq!(
            of("Speech to text is set to this device, which couldn't load its speech model (Speech model not found: C:\\models\\sam\\x.bin. Choose one in Settings.)."),
            "Speech to text is set to this device, which couldn't load its speech model."
        );
    }

    #[test]
    fn this_apps_own_errors_have_a_sentence_each() {
        use crate::core_adapter::ModelStatus;
        let path = || "C:\\models\\x.bin".to_string();
        let missing = ModelStatus::Missing {
            path: path(),
            engine: "whisper".into(),
        };
        let failed = ModelStatus::Failed {
            path: path(),
            message: "bad magic".into(),
        };
        let loading = ModelStatus::Loading { path: path() };
        let locked = murmur_router::throttled_text(Some(42));
        for (m, want) in [
            (
                missing.problem().unwrap(),
                "The speech model is missing on this PC.",
            ),
            (
                failed.problem().unwrap(),
                "The speech model on this PC didn't load.",
            ),
            (
                loading.problem().unwrap(),
                "The speech model took too long to load.",
            ),
            ("Speech model is not loaded".into(), NOT_READY),
            (locked, "Too many wrong keys from this address."),
            (crate::dev_settings::NO_ENGINE_MSG.into(), NO_ENGINE),
            (
                crate::cloud::failure_message("budget_exceeded", None),
                "Cloud speech to text failed.",
            ),
            ("dictation start timed out".into(), TIMEOUT),
            (String::new(), OTHER),
        ] {
            assert_eq!(of(&m), want, "{m}");
        }
    }

    /// A restored or older row's reason goes through [`of`] again.
    #[test]
    fn a_reason_stays_itself() {
        for (_, says) in KNOWN {
            assert_eq!(of(says), says);
        }
        assert_eq!(of(OTHER), OTHER);
    }

    #[test]
    fn no_keys_addresses_or_dictated_text() {
        let secret = "https://user:sk-synthetic@box.example said (call the florist)";
        let starts = KNOWN.iter().map(|(start, _)| format!("{start}: {secret}"));
        let sentence = "Speech to text is set to the Murmur server, which failed";
        for m in starts.chain([
            secret.to_string(),
            format!("error: {secret}"),
            format!("model not found: {secret}"),
            format!("{sentence} ({secret})."),
            format!("server_unavailable: {sentence} ({secret})."),
        ]) {
            let r = of(&m);
            for bad in ["sk-", "user", "example", "florist", "("] {
                assert!(!r.contains(bad), "{m} -> {r}");
            }
        }
    }
}
