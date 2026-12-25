//! The engines model (D167): every function (speech to text, AI cleanup,
//! commands, …) runs on exactly one engine. There is no fallback list: an
//! engine that can't run makes the function fail with a sentence naming it
//! ([`unavailable`]).
//!
//! An explicit choice lives in [`Functions`]. Without any choice (an empty
//! map, a shell that has no Functions page yet) a function takes the first
//! switched-on, set-up entry of its old ranked list (the migration, done
//! by whoever owns that list: `murmur_router::RouterConfig` for the
//! router's functions). D178: once the map has any choice it is the only
//! truth: a function missing from it, or [`Engine::Off`], has no engine
//! and fails naming that ([`no_engine`]); nothing falls back to the lists.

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
    /// D178: the user turned the function off (AI cleanup: none; any other:
    /// it fails with [`no_engine`]). Never a place anything runs.
    Off,
}

impl Engine {
    /// The engine in a sentence; `device` is what the shell calls itself
    /// ("this phone", "this PC").
    pub fn name(self, device: &str) -> String {
        match self {
            Engine::Device => device.to_string(),
            Engine::Server => "the Murmur server".into(),
            Engine::OwnAi => "the AI server".into(),
            Engine::OpenRouter => "OpenRouter".into(),
            Engine::Off => "no engine".into(),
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

    /// D178: `f` is set to [`Engine::Off`], or has no choice once others do.
    /// AI cleanup that is off just doesn't clean.
    pub fn off_in(self, fns: &Functions) -> bool {
        match fns.get(self) {
            Some(e) => e == Engine::Off,
            None => !fns.is_empty(),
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

/// D178: the failure of a function with no engine ([`Function::off_in`]):
/// "Translate has no engine chosen. Pick one in Settings › Functions."
pub fn no_engine(f: Function) -> String {
    format!(
        "{} has no engine chosen. Pick one in Settings › Functions.",
        f.title()
    )
}

/// D178: the failure of a function on OpenRouter without its own OK (the
/// phone asks per function; the router is sent it as off, see
/// `RouterConfig::functions_unconsented`).
pub fn needs_consent(f: Function) -> String {
    format!(
        "{} needs your OK to send to OpenRouter — pick OpenRouter again in Settings › Functions.",
        f.title()
    )
}

/// The failure of a function whose engine can't run (`why` = "can't be
/// reached", "isn't set up", …): "AI cleanup is set to the Murmur server, which
/// can't be reached." No other engine is tried (D167).
pub fn unavailable(f: Function, e: Engine, device: &str, why: &str) -> String {
    format!("{} is set to {}, which {why}.", f.title(), e.name(device))
}

/// What a text function's failure calls this machine: Windows' "this
/// PC", Android's (and every other build's) "this device", as the router's
/// speech failures do.
pub const THIS_DEVICE: &str = if cfg!(windows) {
    "this PC"
} else {
    "this device"
};

/// D173: the name of the engine that failed: `local` / `server` /
/// `cloud`, and for the cloud its destination (OpenRouter, else the user's
/// own AI server). A cloud that doesn't say where it sends is "the cloud",
/// never a guess.
pub fn failed_name(by: &crate::cleanup::FailedBy) -> String {
    match by.engine {
        "local" => Engine::Device.name(THIS_DEVICE),
        "server" => Engine::Server.name(THIS_DEVICE),
        _ => match by.destination.as_deref() {
            Some(d) if d.starts_with("OpenRouter") => Engine::OpenRouter.name(THIS_DEVICE),
            Some(_) => Engine::OwnAi.name(THIS_DEVICE),
            None => "the cloud".into(),
        },
    }
}

/// D173: text function `f` failed with `msg` (a failure code or a
/// message): "Translate is set to the Murmur server, which can't be reached."
/// The engine is the hop that failed (`usage.failed_by`), else the
/// cleaner `c` called. A message that already names its engine (a router
/// refusal) is kept as it is.
pub fn text_failed(
    f: Function,
    c: &dyn crate::cleanup::Cleaner,
    usage: &crate::cleanup::CleanUsage,
    msg: &str,
) -> String {
    if msg.contains(" is set to ") || msg.contains(" needs your OK ") {
        return msg.to_string();
    }
    let why = why(msg)
        .map(str::to_string)
        .unwrap_or_else(|| format!("failed ({msg})"));
    let by = usage
        .failed_by
        .clone()
        .unwrap_or_else(|| crate::cleanup::FailedBy::of(c));
    format!("{} is set to {}, which {why}.", f.title(), failed_name(&by))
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
        "server_no_question" => "is too old to answer questions",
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
        assert_eq!(
            f.validate().unwrap_err(),
            "Calls can't run on the Murmur server."
        );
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

    use crate::cleanup::{ChainCleaner, CleanError, CleanPrompt, CleanUsage, Cleaner, FailedBy};
    use std::sync::Arc;

    /// A hop that fails with `msg`: its engine and destination.
    struct Named(&'static str, Option<&'static str>, &'static str);
    impl Cleaner for Named {
        fn clean(&self, _: &CleanPrompt, _: std::time::Instant) -> Result<String, CleanError> {
            Err(CleanError::Backend(self.2.into()))
        }
        fn engine(&self) -> &'static str {
            self.0
        }
        fn destination(&self) -> Option<String> {
            self.1.map(str::to_string)
        }
    }

    fn fails(c: Named, m: &str) -> String {
        text_failed(Function::Translate, &c, &CleanUsage::default(), m)
    }

    #[test]
    fn a_text_failure_names_the_cleaners_engine() {
        assert_eq!(
            fails(Named("server", None, ""), "connect_failed"),
            "Translate is set to the Murmur server, which can't be reached."
        );
        assert_eq!(
            fails(Named("cloud", Some("LiteLLM (10.0.0.5)"), ""), "HTTP 500"),
            "Translate is set to the AI server, which failed (HTTP 500)."
        );
        assert_eq!(
            fails(Named("cloud", Some("OpenRouter"), ""), "auth_failed"),
            "Translate is set to OpenRouter, which refused the key."
        );
        assert_eq!(
            fails(Named("cloud", None, ""), "auth_failed"),
            "Translate is set to the cloud, which refused the key.",
            "an unknown cloud is never called OpenRouter"
        );
        assert_eq!(
            fails(Named("local", None, ""), "timeout"),
            format!("Translate is set to {THIS_DEVICE}, which took too long.")
        );
        let named = "AI cleanup is set to the Murmur server, which can't be reached.";
        assert_eq!(fails(Named("server", None, ""), named), named);
    }

    /// The chain's error and the engine named are the same hop's.
    fn chain_failure(hops: Vec<Arc<dyn Cleaner>>) -> String {
        let chain = ChainCleaner::build(hops).unwrap();
        let p = CleanPrompt {
            system: String::new(),
            examples: Vec::new(),
            user: String::new(),
            transcript: "x".into(),
            source: None,
            counts: Default::default(),
        };
        let (r, u) = chain.clean_metered(
            &p,
            std::time::Instant::now() + std::time::Duration::from_secs(5),
            &Default::default(),
        );
        text_failed(Function::Translate, &*chain, &u, r.unwrap_err().code())
    }

    #[test]
    fn a_chain_names_the_hop_that_failed() {
        assert_eq!(
            chain_failure(vec![
                Arc::new(Named("cloud", Some("LiteLLM (10.0.0.5)"), "HTTP 502")),
                Arc::new(Named("local", None, "model crashed")),
            ]),
            format!("Translate is set to {THIS_DEVICE}, which failed (model crashed).")
        );
        assert_eq!(
            chain_failure(vec![
                Arc::new(Named("server", None, "connect_failed")),
                Arc::new(Named("cloud", Some("LiteLLM (10.0.0.5)"), "HTTP 502")),
            ]),
            "Translate is set to the AI server, which failed (HTTP 502)."
        );
        // D167's one engine: the own AI server first and failing is named,
        // never OpenRouter and never the device behind it.
        let one = crate::cleanup::FirstAvailable::build(vec![
            Arc::new(Named("cloud", Some("LiteLLM"), "HTTP 502")) as Arc<dyn Cleaner>,
            Arc::new(Named("local", None, "unused")),
        ])
        .unwrap();
        let p = CleanPrompt {
            system: String::new(),
            examples: Vec::new(),
            user: String::new(),
            transcript: "x".into(),
            source: None,
            counts: Default::default(),
        };
        let (r, u) = one.clean_metered(
            &p,
            std::time::Instant::now() + std::time::Duration::from_secs(5),
            &Default::default(),
        );
        assert_eq!(
            text_failed(Function::Translate, &*one, &u, r.unwrap_err().code()),
            "Translate is set to the AI server, which failed (HTTP 502)."
        );
        let by = FailedBy {
            engine: "cloud",
            destination: Some("LiteLLM".into()),
        };
        let u = CleanUsage {
            failed_by: Some(by),
            ..Default::default()
        };
        assert_eq!(
            text_failed(
                Function::Commands,
                &Named("cloud", Some("OpenRouter"), ""),
                &u,
                "HTTP 500"
            ),
            "Commands and plugins is set to the AI server, which failed (HTTP 500).",
            "the hop that failed, not the cleaner called"
        );
    }
}
