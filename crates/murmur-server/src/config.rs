//! `/etc/murmur-server/config.toml` (docs/hybrid-architecture.md §3.2).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use murmur_core::config::ModelConfig;
use serde::Deserialize;

/// `[model] llm_draft` when the config sets none (D69): the cleanup
/// model guesses up to this many tokens ahead from the transcript and
/// checks them in one decode step. On the Murmur server's 4-core CPU this
/// halves the decode time of a long dictation; 0 in the config turns it off.
pub const DEFAULT_LLM_DRAFT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    #[default]
    Token,
    /// Only allowed when every bind address is loopback.
    None,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TlsConfig {
    pub cert: PathBuf,
    pub key: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LogConfig {
    pub level: String,
    /// Print transcripts at debug level. Off by default; startup warns.
    pub log_text: bool,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            level: "info".into(),
            log_text: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub bind: Vec<String>,
    /// The old single token (D38: imported once as the admin key `owner`;
    /// regenerating the file moves that key to the new secret).
    pub token_file: Option<PathBuf>,
    pub auth: AuthMode,
    /// In-process use (tests): the token itself instead of `token_file`.
    /// Without `state_dir`, the keys then live only in memory. It also keeps
    /// the server out of the default state dir
    /// ([`Config::default_state_dir`]), so tests set it with auth off too.
    #[serde(skip)]
    pub token: Option<String>,
    /// Where `keys.json` and `key-usage.json` live (D38). Default:
    /// [`crate::capture::state_dir`] (systemd's `$STATE_DIRECTORY`, else
    /// the XDG state dir); the CLI falls back to `/var/lib/murmur-server`
    /// for a config under `/etc` (see `main.rs`).
    pub state_dir: Option<PathBuf>,
    pub workers: usize,
    pub max_queue: usize,
    pub queue_timeout_ms: u64,
    pub idle_timeout_s: u64,
    pub max_session_s: u64,
    /// TLS handshake and HTTP request-header deadline (S7): a peer that
    /// has not finished its upgrade request by then is dropped.
    pub handshake_timeout_ms: u64,
    /// Open TCP connections, total and per peer IP (S7).
    pub max_connections: usize,
    pub max_connections_per_ip: usize,
    /// `[auth_throttle]`: lock out a peer IP after repeated failed auths
    /// (D112).
    pub auth_throttle: crate::auth_throttle::AuthThrottleConfig,
    /// WebSocket ping interval, and how long a connection may stay silent
    /// (not even a pong) before it is dropped with its session (C5;
    /// protocol.md §1: 15 s / 45 s).
    pub ws_ping_ms: u64,
    pub ws_dead_ms: u64,
    /// LLM cleanup budget per character of the transcript, added to the
    /// session's `llm_timeout_ms` when the client sets no rate of its own
    /// (`SessionConfig::llm_budget_ms`): a long or Hebrew dictation on a
    /// CPU box needs more than a fixed 3 s. 0 = off (fixed budget).
    pub llm_timeout_per_char_ms: u32,
    /// Cap on that scaled budget (≤ the 120 s server limit).
    pub llm_timeout_max_ms: u64,
    pub model: ModelConfig,
    pub tls: Option<TlsConfig>,
    pub log: LogConfig,
    /// `[debug]`: opt-in capture of received audio + results (beta).
    pub debug: crate::capture::DebugConfig,
    /// `[library]`: model files served to clients (D40).
    pub library: crate::library::LibraryConfig,
    /// D121: the OpenAI-compatible AI server (e.g. a LiteLLM proxy) this
    /// server recommends to its clients for AI cleanup, sent as
    /// `hello_ok.ai_server`. Only the address: never a key. Env
    /// `MURMUR_AI_URL` when the config sets none.
    pub ai_url: Option<String>,
    /// D214: the organization setup file (TOML), the settings new apps
    /// start with ([`crate::org_setup`]). Env `MURMUR_ORG_SETUP` when the
    /// config sets none. A missing or broken file never stops the server.
    pub org_setup: Option<PathBuf>,
    /// D224: the plugins file the apps can add plugins from
    /// ([`crate::plugins`]). Env `MURMUR_PLUGINS` when the config sets none.
    /// A missing or broken file never stops the server.
    pub plugins: Option<PathBuf>,
    /// D232: the folder with a release's files that the apps can update from
    /// ([`crate::updates`]). Env `MURMUR_UPDATES` when the config sets none.
    pub updates: Option<PathBuf>,
    /// D220: people sign in with their own key for `ai_url`
    /// ([`crate::sign_in`]). Env `MURMUR_AI_SIGN_IN` when the config doesn't
    /// say; unset = off.
    pub ai_sign_in: Option<bool>,
    /// D234: [`Self::ai_sign_in`] also works when `ai_url` is plain `http://`
    /// at a public address, and people's AI keys then travel there
    /// unencrypted, before their app can ask them about it. Env `MURMUR_AI_SIGN_IN_PLAIN_HTTP` when the config doesn't
    /// say; unset = off.
    pub ai_sign_in_plain_http: Option<bool>,
    /// `[tts]`: the Read aloud voice model (D137); unset = none.
    pub tts: crate::tts::TtsConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: vec![format!("127.0.0.1:{}", murmur_protocol::DEFAULT_PORT)],
            token_file: None,
            auth: AuthMode::Token,
            token: None,
            state_dir: None,
            workers: 1,
            max_queue: 2,
            queue_timeout_ms: 30_000,
            idle_timeout_s: 120,
            max_session_s: 1200,
            handshake_timeout_ms: 10_000,
            max_connections: 64,
            max_connections_per_ip: 16,
            auth_throttle: Default::default(),
            ws_ping_ms: murmur_protocol::WS_PING_S * 1000,
            ws_dead_ms: murmur_protocol::WS_DEAD_S * 1000,
            llm_timeout_per_char_ms: murmur_core::config::DEFAULT_LLM_TIMEOUT_PER_CHAR_MS,
            llm_timeout_max_ms: murmur_core::config::DEFAULT_LLM_TIMEOUT_MAX_MS,
            model: ModelConfig {
                llm_draft: Some(DEFAULT_LLM_DRAFT),
                ..ModelConfig::default()
            },
            tls: None,
            log: LogConfig::default(),
            debug: Default::default(),
            library: Default::default(),
            ai_url: None,
            org_setup: None,
            plugins: None,
            updates: None,
            ai_sign_in: None,
            ai_sign_in_plain_http: None,
            tts: Default::default(),
        }
    }
}

impl Config {
    pub fn from_toml(s: &str) -> Result<Self, String> {
        let mut c: Self = toml::from_str(s).map_err(|e| e.to_string())?;
        c.model.llm_draft.get_or_insert(DEFAULT_LLM_DRAFT);
        Ok(c)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_toml(&s)
    }

    /// `ai_url` when the config sets none: the `MURMUR_AI_URL` variable
    /// (D121). An empty value is none.
    pub fn apply_ai_url_env(&mut self, env: Option<String>) {
        if self.ai_url.is_none() {
            self.ai_url = env.filter(|u| !u.trim().is_empty());
        }
    }

    /// `org_setup` when the config sets none: the `MURMUR_ORG_SETUP`
    /// variable (D214). An empty value is none.
    pub fn apply_org_setup_env(&mut self, env: Option<String>) {
        if self.org_setup.is_none() {
            self.org_setup = env.filter(|p| !p.trim().is_empty()).map(PathBuf::from);
        }
    }

    /// `plugins` when the config sets none: the `MURMUR_PLUGINS` variable
    /// (D224). An empty value is none.
    pub fn apply_plugins_env(&mut self, env: Option<String>) {
        if self.plugins.is_none() {
            self.plugins = env.filter(|p| !p.trim().is_empty()).map(PathBuf::from);
        }
    }

    /// `updates` when the config sets none: the `MURMUR_UPDATES` variable
    /// (D232). An empty value is none.
    pub fn apply_updates_env(&mut self, env: Option<String>) {
        if self.updates.is_none() {
            self.updates = env.filter(|p| !p.trim().is_empty()).map(PathBuf::from);
        }
    }

    /// `ai_sign_in` and `ai_sign_in_plain_http` when the config doesn't say:
    /// the `MURMUR_AI_SIGN_IN` (D220) and `MURMUR_AI_SIGN_IN_PLAIN_HTTP`
    /// (D234) variables. Anything but a clear yes is off.
    pub fn apply_ai_sign_in_env(&mut self, sign_in: Option<String>, plain_http: Option<String>) {
        let yes = |v: String| {
            let v = v.trim();
            ["1", "true", "yes", "on"]
                .iter()
                .any(|y| v.eq_ignore_ascii_case(y))
        };
        self.ai_sign_in = self.ai_sign_in.or(sign_in.map(yes));
        self.ai_sign_in_plain_http = self.ai_sign_in_plain_http.or(plain_http.map(yes));
    }

    /// `[model] whisper_lib` when the config sets none: `whisper_lib_env`
    /// (the `MURMUR_WHISPER_LIB` variable, which the CUDA image sets to its
    /// `libmurmur_whisper_cuda.so`, D84). An empty value is no plugin.
    pub fn apply_whisper_lib_env(&mut self, whisper_lib_env: Option<String>) {
        if self.model.whisper_lib.is_none() {
            self.model.whisper_lib = whisper_lib_env.filter(|p| !p.trim().is_empty());
        }
    }

    /// The server's per-session audio cap (`max_session_s` at 16 kHz).
    pub fn max_session_samples(&self) -> usize {
        (self.max_session_s as usize).saturating_mul(murmur_core::config::SAMPLE_RATE)
    }

    pub fn bind_addrs(&self) -> Result<Vec<SocketAddr>, String> {
        if self.bind.is_empty() {
            return Err("bind: at least one address".into());
        }
        self.bind
            .iter()
            .map(|b| b.parse().map_err(|e| format!("bind {b:?}: {e}")))
            .collect()
    }

    /// The bind addresses reachable beyond loopback/LAN/VPN: a wildcard
    /// (`0.0.0.0`, `::`) or public address. Served with or without `[tls]`
    /// (D111); listed in the startup log.
    pub fn wide_binds(&self) -> Result<Vec<SocketAddr>, String> {
        Ok(self
            .bind_addrs()?
            .into_iter()
            .filter(|a| !crate::net::classify(a.ip()).is_local())
            .collect())
    }

    /// `auth = "none"` is only allowed when every bind address is loopback.
    /// Returns whether auth is on.
    fn auth_on(&self) -> Result<bool, String> {
        if self.auth == AuthMode::None {
            let addrs = self.bind_addrs()?;
            if addrs.iter().all(|a| a.ip().is_loopback()) {
                return Ok(false);
            }
            return Err(
                "auth = \"none\" is only allowed when every bind address is loopback".into(),
            );
        }
        Ok(true)
    }

    /// The old single token (`token`, else `token_file`), if configured;
    /// `None` too when auth is off.
    pub fn resolve_token(&self) -> Result<Option<String>, String> {
        if !self.auth_on()? {
            return Ok(None);
        }
        let t = match (&self.token, &self.token_file) {
            (Some(t), _) => t.clone(),
            (None, Some(p)) => std::fs::read_to_string(p)
                .map_err(|e| format!("token_file {}: {e}", p.display()))?
                .trim()
                .to_string(),
            (None, None) => return Ok(None),
        };
        if t.len() < murmur_protocol::MIN_TOKEN_LEN {
            return Err(format!(
                "token shorter than {} characters",
                murmur_protocol::MIN_TOKEN_LEN
            ));
        }
        Ok(Some(t))
    }

    /// The default state dir ([`crate::capture::state_dir`]); none for a
    /// server given its `token` in the process (tests), because the folder
    /// may be a real server's. A real server never has that token: neither a
    /// config file nor the command line can set it.
    pub fn default_state_dir(&self) -> Option<PathBuf> {
        match self.token {
            Some(_) => None,
            None => crate::capture::state_dir(),
        }
    }

    /// Where this server keeps its files: `state_dir`, else the default state dir.
    pub fn keys_dir(&self) -> Option<PathBuf> {
        self.state_dir.clone().or_else(|| self.default_state_dir())
    }

    /// Check the auth rules without writing anything: auth needs a token
    /// to import or an existing keys file.
    pub fn check_auth(&self) -> Result<(), String> {
        if self.resolve_token()?.is_some() || !self.auth_on()? {
            return Ok(());
        }
        match self.keys_dir() {
            Some(d) if d.join(crate::keys::KEYS_FILE).is_file() => Ok(()),
            _ => Err(NO_KEYS.into()),
        }
    }

    /// Open the key store (`None` = auth off). An in-process `token`
    /// without `state_dir` gives an in-memory store; otherwise the store
    /// lives in [`Config::keys_dir`] and imports the token file.
    pub fn open_keys(&self) -> Result<Option<crate::keys::KeyStore>, String> {
        use crate::keys::KeyStore;
        let token = self.resolve_token()?;
        if !self.auth_on()? {
            return Ok(None);
        }
        if let (Some(t), None, None) = (&self.token, &self.state_dir, &self.token_file) {
            return Ok(Some(KeyStore::in_memory(t)));
        }
        let dir = self.keys_dir().ok_or(
            "no state directory for the keys file (set state_dir in the config)".to_string(),
        )?;
        if token.is_none() && !dir.join(crate::keys::KEYS_FILE).is_file() {
            return Err(NO_KEYS.into());
        }
        if let Some(d) = &self.state_dir {
            if !d.is_absolute() {
                return Err(format!("state_dir {} must be absolute", d.display()));
            }
        }
        KeyStore::open(&dir, token.as_deref()).map(Some)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.check_auth()?;
        // Parse check only: every `bind` entry must be a socket address. Any
        // address is allowed (D111), so the list itself is not inspected.
        self.bind_addrs()?;
        if self.workers == 0 {
            return Err("workers must be >= 1".into());
        }
        if self.max_connections == 0 || self.max_connections_per_ip == 0 {
            return Err("max_connections and max_connections_per_ip must be >= 1".into());
        }
        self.debug.validate(self.keys_dir())?;
        if let Some(u) = &self.ai_url {
            check_ai_url(u)?;
        }
        if let Some(p) = self.org_setup.as_ref().filter(|p| !p.is_absolute()) {
            return Err(format!("org_setup {} must be absolute", p.display()));
        }
        if let Some(p) = self.plugins.as_ref().filter(|p| !p.is_absolute()) {
            return Err(format!("plugins {} must be absolute", p.display()));
        }
        if let Some(d) = self.updates.as_ref().filter(|d| !d.is_absolute()) {
            return Err(format!("updates {} must be absolute", d.display()));
        }
        if let Some(d) = self.library.dir.as_ref().filter(|d| !d.is_absolute()) {
            return Err(format!("[library] dir {} must be absolute", d.display()));
        }
        if let Some(p) = &self.tts.path {
            if !cfg!(feature = "tts") {
                return Err("[tts] path set but built without the `tts` feature".into());
            }
            if !p.join("tts.json").is_file() {
                return Err(format!(
                    "[tts] path {}: no tts.json (tools/fetch-models.sh --supertonic)",
                    p.display()
                ));
            }
        }
        if let Some(t) = &self.tls {
            if !cfg!(feature = "tls") {
                return Err("[tls] set but built without the `tls` feature".into());
            }
            if !t.cert.is_file() || !t.key.is_file() {
                return Err("[tls] cert and key must be existing files".into());
            }
        }
        Ok(())
    }
}

/// D121: `ai_url` is a plain http(s) address. A `user:pass@` part, a query
/// or a fragment is refused: any of them could hand a credential (a key in
/// `?api_key=`) to every client.
fn check_ai_url(u: &str) -> Result<(), String> {
    let lower = u.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or("ai_url must start with http:// or https://")?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('@')
        || rest.contains(['?', '#'])
        || u.trim().contains(char::is_whitespace)
    {
        return Err("ai_url must be an address like http://ai.example.lan:4000, without a user name, password, key or query".into());
    }
    Ok(())
}

const NO_KEYS: &str = "no keys: set token_file (`murmur-server gen-token --out PATH`) or add one with `murmur-server keys add <name> --admin`";

/// 32 random bytes, base64url without padding (43 chars).
pub fn gen_token() -> String {
    use base64::Engine;
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).expect("OS randomness");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Write a new token to `path` with mode 0600 (refuses to overwrite).
pub fn write_token(path: &Path) -> Result<String, String> {
    let t = gen_token();
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    use std::io::Write;
    let mut f = o
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(format!("{t}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D121: `ai_url` parses, the env fills it only when unset, and an
    /// address carrying a credential or another scheme is refused.
    #[test]
    fn ai_url_parses_falls_back_to_env_and_refuses_credentials() {
        let c = Config::from_toml("ai_url = \"http://ai.example.lan:4000\"\n").unwrap();
        assert_eq!(c.ai_url.as_deref(), Some("http://ai.example.lan:4000"));
        let mut c2 = c.clone();
        c2.apply_ai_url_env(Some("https://other.example".into()));
        assert_eq!(c2.ai_url, c.ai_url, "the config wins over the env");

        let mut e = Config::default();
        e.apply_ai_url_env(Some(" ".into()));
        assert_eq!(e.ai_url, None);
        e.apply_ai_url_env(Some("https://ai.example.lan/v1".into()));
        assert_eq!(e.ai_url.as_deref(), Some("https://ai.example.lan/v1"));

        for ok in [
            "http://ai.example.lan:4000",
            "https://ai.example.lan/v1",
            "HTTP://10.0.0.5:4000",
        ] {
            assert!(check_ai_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "ai.example.lan:4000",
            "ftp://ai.example.lan",
            "http://user:secret@ai.example.lan",
            "http://sk-abc@ai.example.lan/v1",
            "http://",
            "http://ai example",
            "http://ai.example.lan:4000/v1?api_key=sk-abc",
            "http://ai.example.lan:4000#sk-abc",
            "http://ai.example.lan?",
        ] {
            assert!(check_ai_url(bad).is_err(), "{bad}");
        }
        // An in-process token: validate must not depend on this host's keys file.
        let c = Config {
            ai_url: Some("http://k:v@ai.example.lan".into()),
            token: Some("0123456789abcdef".into()),
            ..Config::default()
        };
        assert!(c.validate().unwrap_err().contains("ai_url"));
    }

    #[test]
    fn org_setup_falls_back_to_env_and_must_be_absolute() {
        let mut c = Config::from_toml("org_setup = \"/srv/a.toml\"\n").unwrap();
        c.apply_org_setup_env(Some("/srv/b.toml".into()));
        assert_eq!(c.org_setup.as_deref(), Some(Path::new("/srv/a.toml")));
        let mut c = Config {
            token: Some("0123456789abcdef".into()),
            ..Config::default()
        };
        c.apply_org_setup_env(Some(" ".into()));
        assert_eq!(c.org_setup, None);
        c.apply_org_setup_env(Some("b.toml".into()));
        assert!(c.validate().unwrap_err().contains("org_setup"));
    }

    #[test]
    fn plugins_fall_back_to_env_and_must_be_absolute() {
        let mut c = Config::from_toml("plugins = \"/srv/a.json\"\n").unwrap();
        c.apply_plugins_env(Some("/srv/b.json".into()));
        assert_eq!(c.plugins.as_deref(), Some(Path::new("/srv/a.json")));
        let mut c = Config {
            token: Some("0123456789abcdef".into()),
            ..Config::default()
        };
        c.apply_plugins_env(Some(" ".into()));
        assert_eq!(c.plugins, None);
        c.apply_plugins_env(Some("b.json".into()));
        assert!(c.validate().unwrap_err().contains("plugins"));
    }

    #[test]
    fn updates_fall_back_to_env_and_must_be_absolute() {
        let mut c = Config::from_toml("updates = \"/srv/a\"\n").unwrap();
        c.apply_updates_env(Some("/srv/b".into()));
        assert_eq!(c.updates.as_deref(), Some(Path::new("/srv/a")));
        let mut c = Config {
            token: Some("0123456789abcdef".into()),
            ..Config::default()
        };
        c.apply_updates_env(Some(" ".into()));
        assert_eq!(c.updates, None);
        c.apply_updates_env(Some("b".into()));
        assert!(c.validate().unwrap_err().contains("updates"));
    }

    #[test]
    fn ai_sign_in_is_off_unless_the_config_or_the_env_says_yes() {
        let with = |toml: &str, env: Option<&str>| {
            let mut c = Config::from_toml(toml).unwrap();
            c.apply_ai_sign_in_env(env.map(String::from), None);
            assert_ne!(c.ai_sign_in_plain_http, Some(true), "a setting of its own");
            c.ai_sign_in == Some(true)
        };
        for (env, on) in [
            (None, false),
            (Some(""), false),
            (Some("0"), false),
            (Some("yep"), false),
            (Some(" 1 "), true),
            (Some("True"), true),
        ] {
            assert_eq!(with("", env), on, "{env:?}");
            assert!(with("ai_sign_in = true\n", env), "the config wins");
            assert!(!with("ai_sign_in = false\n", env), "the config wins");
        }
    }

    #[test]
    fn plain_http_sign_in_is_off_unless_the_config_or_the_env_says_yes() {
        let with = |toml: &str, env: Option<&str>| {
            let mut c = Config::from_toml(toml).unwrap();
            c.apply_ai_sign_in_env(None, env.map(String::from));
            assert_ne!(c.ai_sign_in, Some(true), "a setting of its own");
            c.ai_sign_in_plain_http == Some(true)
        };
        assert!(!with("", None) && !with("", Some("")) && !with("", Some("0")));
        assert!(with("", Some("1")));
        assert!(with("ai_sign_in_plain_http = true\n", Some("0")));
        assert!(!with("ai_sign_in_plain_http = false\n", Some("1")));
    }

    #[test]
    fn auth_throttle_is_optional_with_defaults() {
        let c = Config::from_toml("").unwrap();
        assert_eq!(c.auth_throttle.max_failures, 10);
        assert_eq!(c.auth_throttle.lockout_secs, 30);
        assert!(c.auth_throttle.exempt_loopback);
        let c = Config::from_toml("[auth_throttle]\nmax_failures = 5\n").unwrap();
        assert_eq!(c.auth_throttle.max_failures, 5);
        assert_eq!(c.auth_throttle.lockout_secs, 30);
        assert!(
            c.auth_throttle.exempt_loopback,
            "not settable from the file"
        );
        assert!(
            Config::from_toml("[auth_throttle]\nexempt_loopback = false\n")
                .is_ok_and(|c| c.auth_throttle.exempt_loopback)
        );
    }

    #[test]
    fn whisper_lib_comes_from_the_config_else_the_environment() {
        let mut c = Config::from_toml("auth = \"none\"\n").unwrap();
        assert_eq!(c.model.whisper_lib, None, "no plugin unless asked for");
        c.apply_whisper_lib_env(Some(" ".into()));
        assert_eq!(c.model.whisper_lib, None, "an empty variable is no plugin");
        c.apply_whisper_lib_env(Some("/opt/lib/libmurmur_whisper_cuda.so".into()));
        assert_eq!(
            c.model.whisper_lib.as_deref(),
            Some("/opt/lib/libmurmur_whisper_cuda.so")
        );
        let mut c =
            Config::from_toml("auth = \"none\"\n[model]\nwhisper_lib = \"/m/own.so\"\n").unwrap();
        c.apply_whisper_lib_env(Some("/opt/lib/libmurmur_whisper_cuda.so".into()));
        assert_eq!(c.model.whisper_lib.as_deref(), Some("/m/own.so"));
    }

    #[test]
    fn example_config_parses() {
        let s = include_str!("../dist/config.example.toml");
        let c = Config::from_toml(s).unwrap();
        assert_eq!(c.workers, 1);
        assert_eq!(c.model.threads, 4);
        assert!(!c.log.log_text);
        assert!(!c.debug.capture, "capture is off unless asked for");
        assert_eq!((c.debug.max_files, c.debug.max_age_h), (30, 72));
    }

    #[test]
    fn colleague_bundle_config_parses() {
        // tools/colleague-bundle.sh ships this as the bundle's config.toml.
        let s = include_str!("../../../tools/bundle/server-config.toml");
        let c = Config::from_toml(s).unwrap();
        assert_eq!(
            c.model.asr_backend,
            murmur_core::config::AsrBackend::Parakeet
        );
        assert!(c.model.llm_path.is_some() && c.model.lid_path.is_some());
        let he = &c.model.languages["he"];
        assert_eq!(
            he.asr_backend,
            murmur_core::config::AsrBackend::SherpaOnline
        );
        assert!(!c.log.log_text);
    }

    #[test]
    fn example_hebrew_block_parses_when_uncommented() {
        // The commented `[model.languages.he]` block of the example config,
        // uncommented up to its alternative, must be valid as shipped.
        let s = include_str!("../dist/config.example.toml");
        let mut out = String::new();
        let mut on = false;
        for l in s.lines() {
            if l.starts_with("# [model.languages.he]") {
                on = true;
            } else if l.starts_with("# Alternative") || l.starts_with("# [tls]") {
                on = false;
            }
            match l.strip_prefix("# ").filter(|_| on) {
                Some(u) => out.push_str(u),
                None => out.push_str(l),
            }
            out.push('\n');
        }
        let c = Config::from_toml(&out).unwrap();
        assert_eq!(
            c.model.asr_backend,
            murmur_core::config::AsrBackend::Parakeet
        );
        let he = &c.model.languages["he"];
        assert_eq!(
            he.asr_backend,
            murmur_core::config::AsrBackend::SherpaOnline
        );
        assert!(he.asr_path.ends_with("/zipformer2-66m-streaming-he-int8"));
        assert_eq!(he.threads, Some(4));
        assert_eq!(c.model.language_route(Some("he-IL")), Some("he"));
        assert_eq!(c.model.language_route(Some("auto")), None);
        assert!(Config::from_toml(s).unwrap().model.languages.is_empty());
    }

    #[test]
    fn cleanup_drafting_is_on_unless_the_config_turns_it_off() {
        assert_eq!(Config::default().model.llm_draft, Some(DEFAULT_LLM_DRAFT));
        let c = Config::from_toml("[model]\nasr_path = \"m\"\n").unwrap();
        assert_eq!(c.model.llm_draft, Some(DEFAULT_LLM_DRAFT));
        assert_eq!(
            Config::from_toml("").unwrap().model.llm_draft,
            Some(DEFAULT_LLM_DRAFT)
        );
        let off = Config::from_toml("[model]\nllm_draft = 0\n").unwrap();
        assert_eq!(off.model.llm_draft, Some(0));
    }

    #[test]
    fn debug_section_parses_and_validates() {
        let ok = "auth = \"none\"\n[debug]\ncapture = true\nmax_files = 5\nmax_age_h = 24\ndir = \"/var/lib/murmur-server/debug\"\n";
        let c = Config::from_toml(ok).unwrap();
        assert!(c.debug.capture);
        assert_eq!((c.debug.max_files, c.debug.max_age_h), (5, 24));
        assert!(c.validate().is_ok());
        let c = Config::from_toml("auth = \"none\"\n[debug]\nmax_files = 0\n").unwrap();
        assert!(c.validate().unwrap_err().contains("max_files"));
        // The setting the admin wrote, not the one that defaults to it.
        let relative = "auth = \"none\"\nstate_dir = \"state\"\n[debug]\ncapture = true\n";
        let c = Config::from_toml(relative).unwrap();
        assert_eq!(
            c.validate().unwrap_err(),
            "state_dir state must be absolute"
        );
        assert!(
            Config::from_toml("[debug]\ncaptur = true\n").is_err(),
            "a misspelt key is an error, not a silent no-op"
        );
    }

    #[test]
    fn mock_model_in_toml() {
        let c = Config::from_toml(
            "auth = \"none\"\n[model]\nasr_engine = { mock = { text = \"hi\" } }\n",
        )
        .unwrap();
        assert!(matches!(
            c.model.asr_backend,
            murmur_core::config::AsrBackend::Mock { .. }
        ));
        assert_eq!(c.resolve_token().unwrap(), None);
    }

    #[test]
    fn hebrew_zipformer_route_in_toml() {
        let c = Config::from_toml(
            "auth = \"none\"\n[model]\nasr_engine = \"parakeet\"\nasr_path = \"/m/en\"\n\
             [model.languages.he]\nasr_backend = \"zipformer\"\nasr_path = \"/m/zip-he\"\n",
        )
        .unwrap();
        let he = &c.model.languages["he"];
        assert_eq!(
            he.asr_backend,
            murmur_core::config::AsrBackend::SherpaOnline
        );
        assert_eq!(he.asr_path, "/m/zip-he");
    }

    #[test]
    fn auth_none_needs_loopback_only() {
        let c =
            Config::from_toml("auth = \"none\"\nbind = [\"127.0.0.1:1\", \"100.64.0.10:7313\"]")
                .unwrap();
        assert!(c.resolve_token().is_err());
        let c = Config::from_toml("bind = [\"[::1]:7313\"]\nauth = \"none\"").unwrap();
        assert!(c.resolve_token().is_ok());
    }

    #[test]
    fn wildcard_and_public_binds_need_no_tls() {
        // D111: plain ws:// on any bind; `wide_binds` only lists them.
        for bind in ["0.0.0.0:7313", "[::]:7313", "203.0.113.5:7313"] {
            let mut c = Config::from_toml(&format!("bind = [\"{bind}\"]")).unwrap();
            // An in-process token: validate must not depend on this host's keys file.
            c.token = Some("0123456789abcdef".into());
            assert!(c.tls.is_none());
            assert!(c.validate().is_ok(), "{bind}");
            assert_eq!(c.wide_binds().unwrap().len(), 1, "{bind}");
        }
        assert!(Config::default().wide_binds().unwrap().is_empty());
    }

    #[test]
    fn token_required_and_long_enough() {
        let d = tempfile::tempdir().unwrap();
        let c = Config {
            state_dir: Some(d.path().into()),
            ..Default::default()
        };
        assert!(c.check_auth().unwrap_err().contains("keys add"));
        assert!(c.open_keys().is_err(), "no token and no keys file");
        let c = Config {
            token: Some("short".into()),
            ..Default::default()
        };
        assert!(c.resolve_token().is_err());
        let c = Config {
            token: Some("0123456789abcdef".into()),
            ..Default::default()
        };
        assert_eq!(c.resolve_token().unwrap().unwrap(), "0123456789abcdef");
    }

    #[test]
    fn keys_file_alone_is_enough_and_token_lives_in_memory_in_process() {
        let d = tempfile::tempdir().unwrap();
        crate::keys::KeyStore::open(d.path(), None)
            .unwrap()
            .add("phone", false)
            .unwrap();
        let c = Config {
            state_dir: Some(d.path().into()),
            ..Default::default()
        };
        assert!(c.check_auth().is_ok());
        assert_eq!(c.open_keys().unwrap().unwrap().active(), 1);
        // An in-process token without state_dir never touches the disk.
        let c = Config {
            token: Some("0123456789abcdef".into()),
            ..Default::default()
        };
        assert!(c.open_keys().unwrap().unwrap().keys_path().is_none());
        let c = Config::from_toml("auth = \"none\"").unwrap();
        assert!(c.open_keys().unwrap().is_none());
    }

    #[test]
    fn gen_token_is_43_chars_and_written_0600() {
        let t = gen_token();
        assert_eq!(t.len(), 43);
        assert_ne!(t, gen_token());
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("token");
        let w = write_token(&p).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap().trim(), w);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(write_token(&p).is_err(), "never overwrites");
        let c = Config {
            token_file: Some(p),
            ..Default::default()
        };
        assert_eq!(c.resolve_token().unwrap().unwrap(), w);
    }
}
