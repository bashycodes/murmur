//! The engines model (D167): every function (speech to text, AI cleanup,
//! commands, …) runs on exactly one engine. There is no fallback list: an
//! engine that can't run makes the function fail with a sentence naming it
//! ([`unavailable`]).
//!
//! An explicit choice lives in [`Functions`]; a function without one takes
//! the first switched-on, set-up entry of its old ranked list (the
//! migration, done by whoever owns that list: `murmur_router::RouterConfig`
//! for the router's functions).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

/// A place a function can run. Credentials stay where each one is stored
/// today (the server token, the own AI server's and OpenRouter's keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// This phone or PC: its own speech model, AI model or voices.
    Device,
    /// The user's murmur-server.
    Server,
    /// The user's own OpenAI-compatible server (LiteLLM; `custom` in the
    /// cloud config, D52).
    OwnAi,
    /// OpenRouter.
    #[serde(rename = "openrouter")]
    OpenRouter,
}

impl Engine {
    /// The engine in a sentence; `device` is what the shell calls itself
    /// ("this phone", "this PC").
    pub fn name(self, device: &str) -> String {
        match self {
            Engine::Device => device.to_string(),
            Engine::Server => "your server".into(),
            Engine::OwnAi => "your own AI server".into(),
            Engine::OpenRouter => "OpenRouter".into(),
        }
    }

    /// One of the two cloud engines (they send text or audio off the
    /// user's own machines, or to the user's own AI server).
    pub fn is_cloud(self) -> bool {
        matches!(self, Engine::OwnAi | Engine::OpenRouter)
    }
}

/// Something the app does that needs an engine. Not every function exists
/// on both apps (Hebrew speech and Calls are Android's, Meetings and
/// Summaries Windows').
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Function {
    Speech,
    HebrewSpeech,
    Meetings,
    Cleanup,
    Commands,
    Translate,
    ReadAloud,
    Summaries,
    Calls,
}

impl Function {
    pub const ALL: [Function; 9] = [
        Function::Speech,
        Function::HebrewSpeech,
        Function::Meetings,
        Function::Cleanup,
        Function::Commands,
        Function::Translate,
        Function::ReadAloud,
        Function::Summaries,
        Function::Calls,
    ];

    /// The function's name in the UI.
    pub fn title(self) -> &'static str {
        match self {
            Function::Speech => "Speech to text",
            Function::HebrewSpeech => "Hebrew speech",
            Function::Meetings => "Meetings",
            Function::Cleanup => "AI cleanup",
            Function::Commands => "Commands and plugins",
            Function::Translate => "Translate",
            Function::ReadAloud => "Read aloud",
            Function::Summaries => "Summaries",
            Function::Calls => "Calls",
        }
    }

    /// `e` can run this function at all. Calls stay on the device (D46);
    /// commands never go to murmur-server (it has no command request).
    pub fn allows(self, e: Engine) -> bool {
        match self {
            Function::Calls => e == Engine::Device,
            Function::Commands => e != Engine::Server,
            _ => true,
        }
    }
}

/// The user's explicit engine per function (D167). A function missing here
/// takes its migrated engine. On the wire a map `{"cleanup": "server"}`;
/// an unknown function or engine (a newer build's) is dropped on load, so
/// it never makes the whole config unreadable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Functions(pub BTreeMap<Function, Engine>);

impl Functions {
    pub fn get(&self, f: Function) -> Option<Engine> {
        self.0.get(&f).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The first choice a function can't use, as a sentence.
    pub fn validate(&self) -> Result<(), String> {
        match self.0.iter().find(|(f, e)| !f.allows(**e)) {
            Some((f, e)) => Err(format!(
                "{} can't run on {}.",
                f.title(),
                e.name("this device")
            )),
            None => Ok(()),
        }
    }
}

impl<'de> Deserialize<'de> for Functions {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = BTreeMap::<String, String>::deserialize(d)?;
        let parse = |s: &String| serde_json::Value::String(s.clone());
        Ok(Self(
            raw.iter()
                .filter_map(|(f, e)| {
                    Some((
                        serde_json::from_value(parse(f)).ok()?,
                        serde_json::from_value(parse(e)).ok()?,
                    ))
                })
                .collect(),
        ))
    }
}

/// The failure of a function whose engine can't run (`why` = "can't be
/// reached", "isn't set up", …): "AI cleanup is set to your server, which
/// can't be reached." No other engine is tried (D167).
pub fn unavailable(f: Function, e: Engine, device: &str, why: &str) -> String {
    format!("{} is set to {}, which {why}.", f.title(), e.name(device))
}

/// D173: the engine a text function's cleaner runs on: its `engine()`
/// (`local` / `server` / `cloud`) and, for the cloud, its `destination()`
/// (OpenRouter, else the user's own AI server).
pub fn of_cleaner(c: &dyn crate::cleanup::Cleaner) -> Engine {
    match c.engine() {
        "local" => Engine::Device,
        "server" => Engine::Server,
        _ => match c.destination() {
            Some(d) if !d.starts_with("OpenRouter") => Engine::OwnAi,
            _ => Engine::OpenRouter,
        },
    }
}

/// D173: text function `f` failed on cleaner `c` with `msg` (a failure
/// code or a message): "Translate is set to your server, which can't be
/// reached." A message that already names its engine (a router refusal)
/// is kept as it is.
pub fn text_failed(f: Function, c: &dyn crate::cleanup::Cleaner, msg: &str) -> String {
    if msg.contains(" is set to ") {
        return msg.to_string();
    }
    let why = why(msg)
        .map(str::to_string)
        .unwrap_or_else(|| format!("failed ({msg})"));
    unavailable(f, of_cleaner(c), "this device", &why)
}

/// The `why` of [`unavailable`] for a router failure code
/// (`murmur_router::Failure`, `CommitResult.fallback_reason`); `None` for a
/// code without a sentence (the caller says "failed" with its detail).
pub fn why(code: &str) -> Option<&'static str> {
    Some(match code {
        "connect_failed" | "disconnected" | "circuit_open" => "can't be reached",
        "timeout" => "took too long",
        "busy" => "is busy",
        "auth_failed" => "refused the key",
        "proto_mismatch" => "runs an incompatible version",
        "server_not_configured" | "cloud_not_configured" | "cloud_cleanup_not_configured" => {
            "isn't set up"
        }
        "local_not_ready" => "has no model loaded",
        "budget_exceeded" => "has used up its monthly budget",
        "quota_exceeded" => "is out of credits",
        "cert_untrusted" => "has a certificate this device doesn't trust",
        "no_private_route" => "has no zero-retention provider for this model",
        "provider_error" => "returned an error",
        "server_no_llm" => "has no AI model",
        "server_no_summary" => "is too old to write summaries",
        "server_no_translate" => "is too old to translate",
        "cloud_consent_required" => "needs your consent first",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_round_trip_and_drop_unknown_entries() {
        let f: Functions = serde_json::from_str(
            r#"{"cleanup":"server","commands":"openrouter","telepathy":"device","speech":"quantum"}"#,
        )
        .unwrap();
        assert_eq!(f.get(Function::Cleanup), Some(Engine::Server));
        assert_eq!(f.get(Function::Commands), Some(Engine::OpenRouter));
        assert_eq!(f.0.len(), 2);
        assert_eq!(
            serde_json::to_string(&f).unwrap(),
            r#"{"cleanup":"server","commands":"openrouter"}"#
        );
    }

    #[test]
    fn calls_stay_on_the_device_and_commands_off_the_server() {
        let f = Functions([(Function::Calls, Engine::Server)].into());
        assert_eq!(f.validate().unwrap_err(), "Calls can't run on your server.");
        let f = Functions([(Function::Commands, Engine::Server)].into());
        assert!(f.validate().is_err());
        let f = Functions([(Function::Cleanup, Engine::Server)].into());
        assert!(f.validate().is_ok());
    }

    #[test]
    fn the_failure_names_function_and_engine() {
        assert_eq!(
            unavailable(
                Function::Cleanup,
                Engine::Device,
                "this phone",
                "has no AI model loaded"
            ),
            "AI cleanup is set to this phone, which has no AI model loaded."
        );
        assert_eq!(why("connect_failed"), Some("can't be reached"));
        assert_eq!(why("auth_failed"), Some("refused the key"));
        assert_eq!(why("error"), None);
    }

    struct Named(&'static str, Option<&'static str>);
    impl crate::cleanup::Cleaner for Named {
        fn clean(
            &self,
            _: &crate::cleanup::CleanPrompt,
            _: std::time::Instant,
        ) -> Result<String, crate::cleanup::CleanError> {
            Err(crate::cleanup::CleanError::Unavailable("x".into()))
        }
        fn engine(&self) -> &'static str {
            self.0
        }
        fn destination(&self) -> Option<String> {
            self.1.map(str::to_string)
        }
    }

    #[test]
    fn a_text_failure_names_the_cleaners_engine() {
        let f = |c: Named, m| text_failed(Function::Translate, &c, m);
        assert_eq!(
            f(Named("server", None), "connect_failed"),
            "Translate is set to your server, which can't be reached."
        );
        assert_eq!(
            f(Named("cloud", Some("LiteLLM (10.0.0.5)")), "HTTP 500"),
            "Translate is set to your own AI server, which failed (HTTP 500)."
        );
        assert_eq!(
            f(Named("cloud", Some("OpenRouter")), "auth_failed"),
            "Translate is set to OpenRouter, which refused the key."
        );
        assert_eq!(
            f(Named("local", None), "timeout"),
            "Translate is set to this device, which took too long."
        );
        let named = "AI cleanup is set to your server, which can't be reached.";
        assert_eq!(f(Named("server", None), named), named);
    }
}
