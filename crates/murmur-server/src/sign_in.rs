//! AI key sign-in (`murmur_protocol::sign_in`, D220): `POST /v1/sign-in`
//! swaps a person's own AI key for a Murmur key of their device. Off unless
//! `ai_sign_in` is on and `ai_url` is set.
//!
//! The AI server says whether the key is good, with `GET {ai_url}/models`:
//! an OpenAI-compatible server checks the key there and nothing is billed.
//! That is this server's only outbound call: to that address alone, no
//! redirect, no proxy, [`TIME_LIMIT`] for a whole sign-in, and only the
//! status and headers are read, never the body.
//!
//! The AI key lives in memory for the request only. No log line, error,
//! file or answer holds it, and [`SignIn`]'s `Debug` doesn't either.

use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::post;
use axum::{Extension, Router};
use murmur_protocol::admin::{code, CreatedKey, MAX_ADMIN_BODY_BYTES};
use murmur_protocol::sign_in::{SignIn, PATH_SIGN_IN};
use murmur_router::cloud::{normalize_custom_base_url, parse_base_url, BaseUrl};

use crate::auth_throttle::AuthThrottle;
use crate::config::{gen_token, AuthMode, Config};
use crate::keys::KeyStore;
use crate::{admin, net, AppState};

/// One sign-in's calls to the AI server, together. Below the client's own
/// limit (`murmur_remote::admin::REQUEST_TIMEOUT`, 15 s).
pub const TIME_LIMIT: Duration = Duration::from_secs(8);
/// Sign-ins that may reach the AI server per [`WINDOW`], from everyone
/// together: at most three calls each.
pub const MAX_PER_WINDOW: u32 = 30;
const WINDOW: Duration = Duration::from_secs(60);

/// Why a sign-in got no key. The texts are for the log and `check-config`;
/// none holds a key or anything the AI server wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The AI server refused the key.
    BadKey,
    /// The AI server is down or answered something else.
    AiServer(String),
    /// Signing in is unsafe with this AI server or address.
    Unsafe(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::BadKey => f.write_str("the AI server refused the key"),
            Refused::AiServer(why) | Refused::Unsafe(why) => f.write_str(why),
        }
    }
}

/// The AI server that checks the keys, and the limits on asking it.
pub struct AiSignIn {
    /// `{ai_url}/models`.
    url: String,
    base: BaseUrl,
    /// Failed sign-ins alone. They count in the server's own throttle too
    /// (D112), but there a good Murmur key wipes them, so anyone who has one
    /// could guess AI keys forever.
    throttle: AuthThrottle,
    /// When the current [`WINDOW`] began, and its sign-ins.
    window: Mutex<(Instant, u32)>,
}

impl AiSignIn {
    /// `None` = off; the error = switched on, but it can't work.
    pub fn from_config(cfg: &Config) -> Result<Option<Self>, String> {
        if cfg.ai_sign_in != Some(true) {
            return Ok(None);
        }
        if cfg.auth == AuthMode::None {
            return Err("auth = \"none\": this server has no keys to hand out".into());
        }
        let ai_url = cfg.ai_url.as_deref().ok_or("ai_url is not set")?;
        // As the apps read the same address.
        let root = normalize_custom_base_url(ai_url).map_err(|e| format!("ai_url: {e}"))?;
        Ok(Some(Self {
            base: parse_base_url(&root).map_err(|e| format!("ai_url: {e}"))?,
            url: format!("{root}/models"),
            throttle: AuthThrottle::new(cfg.auth_throttle.clone()),
            window: Mutex::new((Instant::now(), 0)),
        }))
    }

    /// The AI server's host name.
    pub fn host(&self) -> &str {
        &self.base.host
    }

    /// Plain `http://` goes only to this machine, the LAN or a VPN: on the
    /// way through the internet anyone could read the keys, or say yes to
    /// their own. The addresses checked here are the ones connected to.
    fn client(&self) -> Result<reqwest::blocking::Client, Refused> {
        let mut b = murmur_tls::reqwest_builder()
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .no_proxy();
        if !self.base.https {
            let host = self.host();
            let local: Vec<SocketAddr> = (host, self.base.port.unwrap_or(80))
                .to_socket_addrs()
                .map_err(|_| Refused::AiServer("the AI server's name does not resolve".into()))?
                .filter(|a| net::classify(a.ip()).is_local())
                .collect();
            if local.is_empty() {
                return Err(Refused::Unsafe(
                    "ai_url is plain http:// to a public address: use https://".into(),
                ));
            }
            b = b.resolve_to_addrs(host, &local);
        }
        b.build()
            .map_err(|_| Refused::AiServer("could not set up the connection".into()))
    }

    /// Whether the AI server takes `key`.
    fn accepts(
        &self,
        client: &reqwest::blocking::Client,
        key: &str,
        deadline: Instant,
    ) -> Result<bool, Refused> {
        let answer = client
            .get(&self.url)
            .bearer_auth(key)
            .timeout(deadline.saturating_duration_since(Instant::now()))
            .send();
        let why = match answer.map(|a| a.status()) {
            Ok(s) if s.is_success() => return Ok(true),
            // 400: how some servers answer a key they don't know.
            Ok(s) if matches!(s.as_u16(), 400 | 401 | 403) => return Ok(false),
            Ok(s) if s.is_redirection() => {
                format!("the AI server answered with a redirect (HTTP {}), which is not followed: set ai_url to the final address", s.as_u16())
            }
            Ok(s) => format!("the AI server answered HTTP {} to GET /models", s.as_u16()),
            Err(e) => match murmur_tls::cert_error_text(&e, self.host()) {
                Some(why) => why,
                None if e.is_timeout() => "the AI server did not answer in time".into(),
                None if e.is_connect() => "could not connect to the AI server".into(),
                None => "the connection to the AI server broke".into(),
            },
        };
        Err(Refused::AiServer(why))
    }

    /// Does the AI server refuse a key made up now? One that doesn't can't
    /// vouch for anybody. `check-config` asks only this.
    fn refuses_made_up_key(
        &self,
        client: &reqwest::blocking::Client,
        deadline: Instant,
    ) -> Result<(), Refused> {
        match self.accepts(client, &format!("sk-{}", gen_token()), deadline)? {
            false => Ok(()),
            true => Err(Refused::Unsafe(
                "the AI server accepts any key: it took one that was made up".into(),
            )),
        }
    }

    /// Is `key` good? Asked before and after a made-up key, on every
    /// sign-in and never remembered: an AI server can start accepting any
    /// key at any time (LiteLLM's `allow_requests_on_db_unavailable`, while
    /// its database is down), and this way a bad key passes only if that
    /// starts, stops and starts again within one sign-in. The real key goes
    /// first because a bad one then costs the AI server one call.
    pub fn check(&self, key: &str) -> Result<(), Refused> {
        let deadline = Instant::now() + TIME_LIMIT;
        let client = self.client()?;
        let good = || match self.accepts(&client, key, deadline)? {
            true => Ok(()),
            false => Err(Refused::BadKey),
        };
        good()?;
        self.refuses_made_up_key(&client, deadline)?;
        good()
    }

    /// Count one sign-in, or how long until the next may run.
    fn take_turn(&self, now: Instant) -> Result<(), Duration> {
        let mut w = self.window.lock().unwrap_or_else(|e| e.into_inner());
        if now >= w.0 + WINDOW {
            *w = (now, 0);
        }
        if w.1 >= MAX_PER_WINDOW {
            return Err(w.0 + WINDOW - now);
        }
        w.1 += 1;
        Ok(())
    }

    /// Check the key and issue the device's. Blocking.
    fn run(&self, state: &AppState, store: &KeyStore, peer: SocketAddr, req: &SignIn) -> Response {
        if let Err(refused) = self.check(&req.ai_key) {
            return match &refused {
                Refused::BadKey => {
                    state.throttle.failed(peer.ip());
                    self.throttle.failed(peer.ip());
                    tracing::info!(%peer, "AI key sign-in: {refused}");
                    admin::error(
                        StatusCode::UNAUTHORIZED,
                        code::UNAUTHORIZED,
                        "the AI server refused this AI key",
                    )
                }
                Refused::AiServer(_) => {
                    tracing::warn!(host = self.host(), "AI key sign-in: {refused}");
                    admin::error(
                        StatusCode::BAD_GATEWAY,
                        code::AI_SERVER_ERROR,
                        "the AI server could not check the key; try again later",
                    )
                }
                Refused::Unsafe(_) => {
                    tracing::error!(host = self.host(), "AI key sign-in can't work: {refused}");
                    admin::error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        code::SIGN_IN_UNAVAILABLE,
                        "sign-in is not working on this server; its log says why",
                    )
                }
            };
        }
        match store.sign_in(&req.device_id, &req.device_name) {
            Ok((k, secret)) => {
                tracing::info!(%peer, key = %k.id, name = %k.name, "AI key sign-in: key issued");
                let key = admin::view_of(store, &k.id, &k.id);
                admin::json(StatusCode::CREATED, &CreatedKey { key, secret })
            }
            Err(e) => admin::key_error(e),
        }
    }
}

/// `check-config`'s line. Asks the AI server about a made-up key.
pub fn state(cfg: &Config) -> String {
    let probe = |s: &AiSignIn| s.refuses_made_up_key(&s.client()?, Instant::now() + TIME_LIMIT);
    match AiSignIn::from_config(cfg) {
        Ok(None) => "off".into(),
        Ok(Some(s)) => match probe(&s) {
            Ok(()) => format!("on, keys checked by {}", s.host()),
            Err(why) => format!("on, but it can't work: {why}"),
        },
        Err(why) => format!("on, but it can't work: {why}"),
    }
}

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route(PATH_SIGN_IN, post(handler))
}

async fn handler(
    State(state): State<Arc<AppState>>,
    Extension(ConnectInfo(peer)): Extension<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (Some(s), Some(store)) = (state.sign_in.clone(), state.keys.clone()) else {
        return admin::error(
            StatusCode::NOT_FOUND,
            code::NOT_FOUND,
            "this server has no sign-in with an AI key",
        );
    };
    let locked = state.throttle.check(peer.ip());
    if let Err(wait) = locked.and_then(|()| s.throttle.check(peer.ip())) {
        return admin::locked_out(wait);
    }
    let bad = |m| admin::error(StatusCode::BAD_REQUEST, code::BAD_REQUEST, m);
    // A web page may post any other type to a server on its reader's network
    // without asking first; for this one the browser asks, and gets no yes.
    let json = |v: &header::HeaderValue| v.as_bytes().starts_with(b"application/json");
    if !headers.get(header::CONTENT_TYPE).is_some_and(json) {
        return bad("send it with Content-Type: application/json");
    }
    // Nobody has proved anything yet: a slow or large body is cut off.
    let limit = Duration::from_millis(state.cfg.handshake_timeout_ms.max(1));
    let body = tokio::time::timeout(limit, axum::body::to_bytes(body, MAX_ADMIN_BODY_BYTES)).await;
    let req = match body.map(|b| b.map(|b| serde_json::from_slice::<SignIn>(&b))) {
        Ok(Ok(Ok(req))) => req,
        // Not the parser's text: it can quote the key.
        _ => return bad("expected a small JSON object with ai_key and device_id"),
    };
    if let Err(m) = req.check() {
        return bad(m);
    }
    if let Err(wait) = s.take_turn(Instant::now()) {
        return admin::throttled(wait, "too many people are signing in; try again later");
    }
    // On its own thread to the end, so a client that hangs up early is still
    // counted.
    tokio::task::spawn_blocking(move || s.run(&state, &store, peer, &req))
        .await
        .unwrap_or_else(|_| {
            admin::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                code::SERVER_ERROR,
                "the server could not finish the sign-in",
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(ai_url: Option<&str>) -> Config {
        Config {
            ai_sign_in: Some(true),
            ai_url: ai_url.map(String::from),
            ..Config::default()
        }
    }

    #[test]
    fn off_or_unable_without_an_address_or_keys() {
        assert!(matches!(
            AiSignIn::from_config(&Config::default()),
            Ok(None)
        ));
        assert_eq!(state(&Config::default()), "off");
        assert!(state(&cfg(None)).contains("ai_url is not set"));
        let c = Config {
            auth: AuthMode::None,
            ..cfg(Some("http://127.0.0.1:1"))
        };
        assert!(state(&c).contains("no keys to hand out"));
        let s = AiSignIn::from_config(&cfg(Some("https://ai.example.lan/")));
        assert_eq!(
            s.unwrap().unwrap().url,
            "https://ai.example.lan/v1/models",
            "the apps' rule for a bare address"
        );
    }

    #[test]
    fn plain_http_never_leaves_the_private_network() {
        // TEST-NET-3: nothing is sent, so this is immediate.
        let s = AiSignIn::from_config(&cfg(Some("http://203.0.113.5:4000")))
            .unwrap()
            .unwrap();
        let t0 = Instant::now();
        let e = s.check("sk-LEAKCHECK-a").unwrap_err();
        assert!(matches!(&e, Refused::Unsafe(m) if m.contains("https://")));
        assert!(t0.elapsed() < Duration::from_secs(1));
        for local in ["http://127.0.0.1:4000", "http://10.0.0.5", "http://[::1]:4"] {
            let s = AiSignIn::from_config(&cfg(Some(local))).unwrap().unwrap();
            assert!(s.client().is_ok(), "{local}");
        }
    }

    #[test]
    fn the_ai_server_gets_a_bounded_number_of_sign_ins() {
        let s = AiSignIn::from_config(&cfg(Some("http://127.0.0.1:1")))
            .unwrap()
            .unwrap();
        let t = Instant::now();
        for _ in 0..MAX_PER_WINDOW {
            assert_eq!(s.take_turn(t), Ok(()));
        }
        let later = t + Duration::from_secs(20);
        let wait = s.take_turn(later).unwrap_err();
        assert!(wait <= Duration::from_secs(40), "{wait:?}");
        assert!(s.take_turn(later + wait).is_ok());
    }
}
