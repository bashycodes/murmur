//! "Set up with my organization" (D222), the part both apps share: from a
//! server address and one key to a device that is signed in, and the line for
//! each way a step can fail ([`Failure`]).
//!
//! The person types one key and is never asked which kind it is; the server's
//! answers say. A server with AI key sign-in (D220) swaps an AI key for this
//! device's own Murmur key. A key it refuses there, and any key on a server
//! without sign-in, is tried as a Murmur key an admin handed out.
//!
//! The key goes out last. First the address must answer like a Murmur server,
//! asked without the key ([`AdminClient::offers_sign_in`]), so a typo in the
//! address gives it to nobody. TLS errors stop the request before that. An
//! unencrypted connection is allowed to any address (D111), but to a public
//! one the person is asked first ([`PLAINTEXT`]): the key may be their AI key.
//! The AI server the Murmur server names gets the same question ([`AI_PLAINTEXT`],
//! D234), a second one: its address is known only once the key has gone to the
//! Murmur server. This code never talks to that AI server itself.

use std::net::{IpAddr, ToSocketAddrs};
use std::path::Path;

use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::dictionary::CODE_TOO_MANY;
use murmur_protocol::sign_in::SignIn;
use murmur_protocol::DEFAULT_PORT;
use murmur_router::cloud::{custom_server_address, parse_base_url};
use murmur_router::net::{classify, classify_ip, AddrClass};
use murmur_router::ServerConfig;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::admin::AdminClient;
use crate::org_setup::OrgState;

/// [`AdminError::code`]: the key would cross a public network unencrypted.
/// Nothing was sent. Ask, then call [`connect`] with `plain_ok`.
pub const PLAINTEXT: &str = "plaintext";
/// [`AdminError::code`]: the AI server the Murmur server names, whose address
/// is the message ([`Failure::text`]), would get the key and the text across a
/// public network unencrypted. There is no answer to save, so the app stays as
/// it was. Ask, then call [`connect`] with that address in `ai_ok`.
pub const AI_PLAINTEXT: &str = "ai_plaintext";
/// [`Failure::code`]: the server has no organization setup.
pub const NO_SETUP: &str = "no_setup";
/// [`Failure::code`]: show the folder in `text`; open it only after a yes.
pub const FOLDER: &str = "folder";
/// [`Failure::code`]: the person stopped the download.
pub const CANCELLED: &str = "cancelled";
/// The library has no model of the setup's id. Also while a server that has
/// just started still reads its library.
pub const MODEL_GONE: &str =
    "The server doesn't list the speech model. Try again, or ask its admin.";

/// At least this long to connect: a first contact, often over a VPN.
const CONNECT_TIMEOUT_MS: u64 = 5_000;

/// The one address field, as a host (with the scheme, if typed) and a port;
/// 0 = not a port.
pub fn split_address(typed: &str) -> (&str, u16) {
    let typed = typed.trim().trim_end_matches('/');
    // `host:port`, but not the end of a bare IPv6 address or `https:`.
    match typed.rsplit_once(':') {
        Some((h, p))
            if !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit())
                && (h.ends_with(']') || !h.split("://").last().unwrap_or(h).contains(':')) =>
        {
            (h, p.parse().unwrap_or(0))
        }
        _ => (typed, DEFAULT_PORT),
    }
}

/// [`split_address`] back into what the field shows.
pub fn join_address(host: &str, port: u16) -> String {
    if port == DEFAULT_PORT || host.is_empty() {
        host.into()
    } else if host.matches(':').count() > 1 && !host.contains("://") {
        // An IPv6 address needs brackets before a port.
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// What the person typed. No `Debug`: it holds the key.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct ConnectForm {
    /// `https://murmur.example.com`, with `:port` when it isn't the default.
    pub address: String,
    /// An AI key or a Murmur key; empty = the saved one, on the same server.
    pub key: String,
    /// The certificate's SHA-256, asked for only when it isn't trusted.
    pub fingerprint: String,
    /// The public address the person said yes to without encryption; for any
    /// other `address` it is no yes.
    pub plain_ok: String,
    /// The same for the AI server: the address [`AI_PLAINTEXT`] named.
    pub ai_plain_ok: String,
}

/// The device that signs in.
pub struct Device<'a> {
    /// [`OrgState`]'s file.
    pub state: &'a Path,
    /// A random id, kept only if the device has none yet ([`OrgState::device_id`]).
    pub new_id: String,
    /// Its name for the server's admin; may be empty.
    pub name: String,
    /// The app, as in [`AdminClient::new`].
    pub client: &'a str,
}

/// Is `to` the `saved` server, so that its saved key may go there? Also when
/// only `https://` was added, but not when it was taken away.
fn same_server(to: &ServerConfig, saved: &ServerConfig) -> bool {
    to.host.eq_ignore_ascii_case(&saved.host) && to.port == saved.port && (to.tls || !saved.tls)
}

/// The id of `device` for the server at `to`. A sign-in ends the key of the
/// same id (D220), so each address has its own, also when two are the same
/// server: only a sign-in at the saved address ends the saved key (D234).
fn id_at(device: &str, to: &ServerConfig) -> String {
    let at = to.addr().to_ascii_lowercase();
    format!("{:x}", Sha256::digest(format!("{device} {} {at}", to.tls)))
}

/// Step 1 (D222): sign in at `to`, the typed address as the app read it. The
/// key and the certificate pin of the `saved` server count only when `to` is
/// that server; `to` leaves with the pin to save. `saved_ai` is the address of
/// the app's AI server now: it isn't asked about again.
pub fn sign_in(
    f: &ConnectForm,
    to: &mut ServerConfig,
    saved: &ServerConfig,
    saved_ai: &str,
    me: Device,
) -> Result<Connected, Failure> {
    to.token.clear();
    if same_server(to, saved) {
        to.token = saved.token.clone();
        if to.tls_pin_sha256.is_none() {
            to.tls_pin_sha256 = saved.tls_pin_sha256.clone();
        }
    }
    let typed = match f.key.trim() {
        "" if to.token.is_empty() => return Err(Failure::new("", "Type your key.")),
        "" => None,
        key => {
            let mut req = SignIn {
                ai_key: key.into(),
                device_id: OrgState::device_id(me.state, me.new_id)?,
                device_name: me.name,
            };
            // Before it is hashed: after that nobody can tell a bad id.
            req.check()
                .map_err(|m| AdminError::new(code::BAD_REQUEST, m))?;
            req.device_id = id_at(&req.device_id, to);
            Some(req)
        }
    };
    let plain_ok = !f.plain_ok.is_empty() && f.plain_ok == f.address;
    let ai_ok = [f.ai_plain_ok.as_str(), saved_ai];
    Ok(connect(to, me.client, typed.as_ref(), plain_ok, &ai_ok)?)
}

/// A signed-in device. No `Debug`: it holds the key.
pub struct Connected {
    /// The Murmur key to save.
    pub token: String,
    /// The typed key is the person's AI key, for [`Self::ai_server`].
    pub ai_key: bool,
    /// The organization's AI server, when the server names one, as apps save
    /// the address (`custom_server_address`); the error is a line that says
    /// why this device doesn't use it.
    pub ai_server: Option<Result<String, &'static str>>,
}

impl Connected {
    /// The line about the organization's AI server; empty = the server names
    /// none.
    pub fn ai_line(&self) -> String {
        let url = match &self.ai_server {
            None => return String::new(),
            Some(Err(why)) => return (*why).into(),
            Some(Ok(url)) => url,
        };
        let a = parse_base_url(url);
        a.map_or(String::new(), |a| {
            let plain = if a.https { "" } else { ", unencrypted" };
            format!("AI server: {}{plain}", a.host)
        })
    }
}

/// Sign this device in on `cfg`'s server with the `typed` key, or without one
/// check the key saved in `cfg.token`. A saved admin key stays the device's
/// key, unless the typed one is an admin key too: nothing else on the device
/// can manage the server's keys. `typed.device_id` must stay the same on each
/// try. `plain_ok`: the person said yes to this public address unencrypted.
/// `ai_ok`: the AI servers that need no such yes any more.
pub fn connect(
    cfg: &ServerConfig,
    client: &str,
    typed: Option<&SignIn>,
    plain_ok: bool,
    ai_ok: &[&str],
) -> Result<Connected, AdminError> {
    let public = |ip| !classify_ip(ip).plaintext_ok();
    connect_with(cfg, client, typed, plain_ok, ai_ok, public)
}

/// [`connect`]; `public` judges the AI server's addresses.
fn connect_with(
    cfg: &ServerConfig,
    client: &str,
    typed: Option<&SignIn>,
    plain_ok: bool,
    ai_ok: &[&str],
    public: impl Fn(IpAddr) -> bool,
) -> Result<Connected, AdminError> {
    let mut cfg = cfg.clone();
    cfg.connect_timeout_ms = cfg.connect_timeout_ms.max(CONNECT_TIMEOUT_MS);
    let with = |token: &str| {
        let mut cfg = cfg.clone();
        cfg.token = token.into();
        let c = AdminClient::new(cfg, client);
        if plain_ok {
            c
        } else {
            c.encrypted_outside()
        }
    };
    let ai_server = |c: &AdminClient| -> Result<_, AdminError> {
        let named = c.health()?.ai_server;
        if named.is_empty() {
            return Ok(None);
        }
        let ai = check_ai(&named, &cfg, &public);
        let ok = |url: &str| {
            let same = |ok: &&str| custom_server_address(ok).is_ok_and(|a| a.url == url);
            ai_ok.iter().any(same)
        };
        match ai {
            Ok((url, true)) if !ok(&url) => Err(AdminError::new(AI_PLAINTEXT, url)),
            ai => Ok(Some(ai.map(|(url, _)| url))),
        }
    };
    let (mut token, mut ai_key, mut admin_here) = (cfg.token.clone(), false, false);
    let mut ai = None;
    if let Some(req) = typed {
        req.check()
            .map_err(|m| AdminError::new(code::BAD_REQUEST, m))?;
        let c = with(&cfg.token);
        let offers = c.offers_sign_in()?;
        if !cfg.token.is_empty() {
            admin_here = match c.whoami() {
                Ok(w) => {
                    // Asked before signing in again, which would end the saved
                    // key: after a Cancel it must still work.
                    ai = Some(ai_server(&c)?);
                    w.admin
                }
                Err(e) if e.code == code::UNAUTHORIZED => false,
                Err(e) => return Err(e),
            };
        }
        token = req.ai_key.clone();
        if offers {
            match c.sign_in(req) {
                Ok(k) => (token, ai_key) = (k.secret, true),
                // Not an AI key, then. Any other error says nothing about it.
                Err(e) if e.code == code::UNAUTHORIZED => {}
                Err(e) => return Err(e),
            }
        }
    }
    let c = with(&token);
    // A key just signed in is no admin's, and at this address it has ended the
    // saved one: from here on an error would leave the app with a dead key.
    let admin = !ai_key && c.whoami()?.admin;
    if !admin && admin_here {
        token = cfg.token.clone();
    }
    Ok(Connected {
        ai_server: match ai {
            Some(ai) => ai,
            None => ai_server(&c)?,
        },
        token,
        ai_key,
    })
}

/// The AI server the Murmur server names, as apps save its address, and
/// whether the person is asked first: it is plain `http://` and one of the
/// addresses its name has is `public`. An address like `http://localhost:4000`
/// is the server's own machine: here it would hand the key to whatever listens
/// on this device, so nobody is asked about that one.
fn check_ai(
    ai_server: &str,
    cfg: &ServerConfig,
    public: impl Fn(IpAddr) -> bool,
) -> Result<(String, bool), &'static str> {
    let bad = "The AI server's address doesn't work. Tell your admin.";
    let only_there = "The AI server's address only works on the server. Tell your admin.";
    let url = custom_server_address(ai_server).map_err(|_| bad)?.url;
    let a = parse_base_url(&url).map_err(|_| bad)?;
    if classify(&a.host) == AddrClass::Loopback && classify(&cfg.host) != AddrClass::Loopback {
        return Err(only_there);
    }
    let mut ask = false;
    if !a.https {
        let at = (a.host.as_str(), a.port.unwrap_or(80)).to_socket_addrs();
        for at in at.map_err(|_| bad)? {
            // 0.0.0.0 reaches this device, like localhost.
            if at.ip().to_canonical().is_unspecified() {
                return Err(only_there);
            }
            ask |= public(at.ip());
        }
    }
    Ok((url, ask))
}

/// Why a step stopped: one line for the person, and for the page a code
/// ([`murmur_protocol::admin::code`], or one of this module's; empty = none).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub code: String,
    pub text: String,
}

impl Failure {
    pub fn new(code: &str, text: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            text: text.into(),
        }
    }
}

impl From<AdminError> for Failure {
    fn from(e: AdminError) -> Self {
        Self::new(&e.code, line(&e))
    }
}

/// The device's own errors (a full disk, a refused setting).
impl From<String> for Failure {
    fn from(e: String) -> Self {
        Self::new("", e)
    }
}

#[cfg(feature = "library")]
impl From<crate::library::LibraryError> for Failure {
    fn from(e: crate::library::LibraryError) -> Self {
        use crate::library::ErrorKind;
        let code = match e.kind {
            ErrorKind::Network => code::CONNECT_FAILED,
            ErrorKind::Auth => code::UNAUTHORIZED,
            ErrorKind::Throttled => code::THROTTLED,
            _ => {
                let why = format!("The speech model isn't available: {}", e.message);
                return Self::new("", why);
            }
        };
        let e = AdminError {
            retry_after_s: e.retry_after_s,
            ..AdminError::new(code, "")
        };
        e.into()
    }
}

/// One plain line for an error of this flow, saying what to do; for
/// [`AI_PLAINTEXT`] the address.
pub fn line(e: &AdminError) -> String {
    match e.code.as_str() {
        code::CONNECT_FAILED => "Can't reach this server. Check the address and your connection.",
        code::CERT_UNTRUSTED => {
            "This device doesn't trust the server's certificate. Ask your admin for its fingerprint."
        }
        code::CERT_MISMATCH => {
            "The server's certificate has another fingerprint. Don't go on; ask your admin."
        }
        PLAINTEXT => {
            "Not encrypted: others on the way could read your key. Use an https:// address if you can."
        }
        // The page asks about it.
        AI_PLAINTEXT => return e.message.clone(),
        code::UNSUPPORTED => {
            "No Murmur server answers here, or it's too old. Check the address."
        }
        code::BAD_REQUEST => "That doesn't look like a key. Paste it again, without spaces.",
        code::UNAUTHORIZED => "The server refused this key. Check it and try again.",
        code::THROTTLED => {
            return match e.retry_after_s {
                Some(n) => format!("Too many tries. Try again in {} s.", n.max(1)),
                None => "Too many tries. Try again in a minute.".into(),
            }
        }
        code::AI_SERVER_ERROR => {
            "The AI server isn't answering, so your key can't be checked. Try again later."
        }
        code::SIGN_IN_UNAVAILABLE => "Sign-in isn't working on this server. Tell its admin.",
        CODE_TOO_MANY => "This server has too many devices. Ask its admin to remove some.",
        code::NOT_FOUND | code::AUTH_OFF => "This server has no organization setup yet.",
        _ => "The server had a problem. Try again, or tell its admin.",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_field_holds_the_scheme_the_host_and_the_port() {
        for (typed, host, port) in [
            ("murmur.example.lan", "murmur.example.lan", DEFAULT_PORT),
            (
                " https://murmur.example.lan/ ",
                "https://murmur.example.lan",
                DEFAULT_PORT,
            ),
            ("192.0.2.7:8080", "192.0.2.7", 8080),
            (
                "wss://murmur.example.lan:443",
                "wss://murmur.example.lan",
                443,
            ),
            ("2001:db8::7", "2001:db8::7", DEFAULT_PORT),
            ("[2001:db8::7]:8080", "[2001:db8::7]", 8080),
            ("host:70000", "host", 0),
            ("https://", "https:", DEFAULT_PORT),
        ] {
            assert_eq!(split_address(typed), (host, port), "{typed}");
        }
        for (host, port, shown) in [
            ("", 8080, ""),
            (
                "https://murmur.example.lan",
                DEFAULT_PORT,
                "https://murmur.example.lan",
            ),
            (
                "https://murmur.example.lan",
                8080,
                "https://murmur.example.lan:8080",
            ),
            ("2001:db8::7", 8080, "[2001:db8::7]:8080"),
        ] {
            assert_eq!(join_address(host, port), shown);
        }
    }

    /// Android's twin, `HostRules.sameServer`, answers the same table.
    #[test]
    fn a_murmur_key_goes_only_to_the_server_it_was_saved_for() {
        // As both apps read the Host field; `None` = they refuse it.
        let server = |host: &serde_json::Value, port: &serde_json::Value| {
            let host = host.as_str().unwrap().trim().trim_end_matches('/');
            let (scheme, bare) = host.split_once("://").unwrap_or(("", host));
            Some(ServerConfig {
                host: murmur_router::net::validate_host(bare).ok()?,
                port: port.as_u64().unwrap() as u16,
                tls: ["https", "wss"].contains(&scheme.to_lowercase().as_str()),
                ..Default::default()
            })
        };
        let t: serde_json::Value = serde_json::from_str(include_str!(
            "../../murmur-router/fixtures/rules/key_addresses.json"
        ))
        .unwrap();
        for row in t["murmur_server"].as_array().unwrap() {
            let saved = server(&row[0], &row[1]).unwrap();
            let goes = server(&row[2], &row[3]).is_some_and(|to| same_server(&to, &saved));
            assert_eq!(goes, row[4], "{row}");
        }
    }

    #[test]
    fn an_ai_server_the_key_must_not_go_to_says_why() {
        for (url, murmur, why) in [
            ("https://203.0.113.5", "10.0.0.2", ""),
            ("http://10.0.0.5:4000", "10.0.0.2", ""),
            ("http://localhost:4000", "127.0.0.1", ""),
            // Asked about, not refused.
            ("http://203.0.113.5:4000", "10.0.0.2", "ask"),
            ("http://[2001:db8::7]:4000", "127.0.0.1", "ask"),
            (
                "http://0.0.0.0:4000",
                "127.0.0.1",
                "only works on the server",
            ),
            (
                "http://[::ffff:0.0.0.0]:4000",
                "10.0.0.2",
                "only works on the server",
            ),
            (
                "http://user:pw@203.0.113.5:4000",
                "10.0.0.2",
                "doesn't work",
            ),
            ("ftp://203.0.113.5", "10.0.0.2", "doesn't work"),
            (
                "http://localhost:4000",
                "10.0.0.2",
                "only works on the server",
            ),
            (
                "https://127.0.0.1:4000",
                "10.0.0.2",
                "only works on the server",
            ),
            ("http://ai.invalid:4000", "10.0.0.2", "doesn't work"),
            ("not an address", "10.0.0.2", "doesn't work"),
        ] {
            let cfg = ServerConfig {
                host: murmur.into(),
                ..Default::default()
            };
            match check_ai(url, &cfg, |ip| !classify_ip(ip).plaintext_ok()) {
                Ok((u, ask)) => assert!(
                    why == if ask { "ask" } else { "" } && u == format!("{url}/v1"),
                    "{url} from {murmur}: {u}"
                ),
                Err(e) => assert!(
                    !why.is_empty() && e.contains(why) && e.len() <= 90,
                    "{url} from {murmur}: {e}"
                ),
            }
        }
    }

    /// An AI server that knows one key, and how many requests it got.
    fn ai_server(key: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let (mut c, mut b) = (c.unwrap(), [0u8; 4096]);
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let n = c.read(&mut b).unwrap();
                let good = String::from_utf8_lossy(&b[..n]).contains(&format!("Bearer {key}\r\n"));
                let status = if good { "200 OK" } else { "401 Unauthorized" };
                let _ = write!(
                    c,
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
        });
        (url, count)
    }

    #[test]
    fn a_device_has_one_id_for_each_address() {
        let id = |host: &str, port, tls| {
            let to = ServerConfig {
                host: host.into(),
                port,
                tls,
                ..Default::default()
            };
            id_at("synthetic-device-id-0001", &to)
        };
        let here = id("murmur.example.lan", 7313, false);
        assert_eq!(here.len(), 64);
        assert_eq!(id("Murmur.Example.LAN", 7313, false), here);
        assert_ne!(id("murmur.example.lan", 7313, true), here);
        assert_ne!(id("murmur.example.lan", 7314, false), here);
        assert_ne!(id("192.0.2.7", 7313, false), here);
        let to = ServerConfig::default();
        assert_ne!(
            id_at("another", &to),
            id_at("synthetic-device-id-0001", &to)
        );
    }

    /// Against a real murmur-server and AI server, both on this machine: the
    /// AI server's address counts as public here.
    #[test]
    fn a_public_ai_server_waits_for_its_own_yes() {
        use murmur_core::config::{AsrBackend, ModelConfig};
        const ADMIN: &str = "test-token-0123456789abcdef";
        const KEY: &str = "sk-synthetic-good";
        let (ai, count) = ai_server(KEY);
        let count = || count.load(std::sync::atomic::Ordering::SeqCst);
        let mut server = murmur_server::Config {
            token: Some(ADMIN.into()),
            ai_url: Some(format!("{ai}/")),
            ai_sign_in: Some(true),
            model: ModelConfig {
                asr_backend: AsrBackend::Mock { text: "x".into() },
                ..Default::default()
            },
            ..Default::default()
        };
        let d = tempfile::tempdir().unwrap();
        // The default is this machine's own library.
        server.library.dir = Some(d.path().into());
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let server = rt.block_on(async {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            murmur_server::serve(server, vec![l]).await.unwrap()
        });
        let cfg = |token: &str| ServerConfig {
            host: "127.0.0.1".into(),
            port: server.addr().port(),
            token: token.into(),
            ..Default::default()
        };
        let typed = |key: &str| SignIn {
            ai_key: key.into(),
            device_id: "synthetic-device-id-0001".into(),
            device_name: "Test PC".into(),
        };
        let go = |saved: &str, key: Option<&str>, ai_ok: &[&str]| {
            let key = key.map(typed);
            connect_with(&cfg(saved), "test", key.as_ref(), false, ai_ok, |_| true)
        };
        let asks = |r: Result<Connected, AdminError>| {
            let e = r.err().expect("asks");
            assert_eq!(
                (e.code.as_str(), &e.message),
                (AI_PLAINTEXT, &format!("{ai}/v1"))
            );
        };

        // With a Murmur key, typed or saved, the AI server hears nothing.
        asks(go("", Some(ADMIN), &["", ""]));
        asks(go(ADMIN, None, &["", ""]));
        assert_eq!(count(), 0);
        // With an AI key only what the Murmur server asks it (D220).
        asks(go("", Some(KEY), &["", ""]));
        assert_eq!(count(), 3);

        // The yes to another address is none for this one.
        let port = ai.rsplit_once(':').unwrap().1;
        for other in [
            "http://127.0.0.1:1",
            "http://127.0.0.1",
            &format!("http://127.0.0.2:{port}"),
            &format!("https://127.0.0.1:{port}"),
            &format!("{ai}/v2"),
        ] {
            asks(go(ADMIN, None, &[other, ""]));
        }

        // With it, or when the app has this AI server already, setup goes on.
        let ok = |r: Result<Connected, AdminError>| {
            let c = r.unwrap_or_else(|e| panic!("{e:?}"));
            assert_eq!(c.ai_server, Some(Ok(format!("{ai}/v1"))));
            c
        };
        ok(go(ADMIN, None, &["", &ai]));
        ok(go("", Some(ADMIN), &[&format!("{ai}/v1"), ""]));
        let phone = ok(go("", Some(KEY), &[&format!("{ai}/v1"), ""]));
        assert!(phone.ai_key);

        // Signing in again would end this key: the question comes first.
        let before = count();
        asks(go(&phone.token, Some(KEY), &["", ""]));
        assert_eq!(count(), before);
        ok(go(&phone.token, None, &["", &ai]));
        server.kill();
    }
}
