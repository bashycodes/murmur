//! "Set up with my organization" (D222), the part both apps share: from a
//! server address and one key to a device that is signed in.
//!
//! The person types one key and is never asked which kind it is; the server's
//! answers say. A server with AI key sign-in (D220) swaps an AI key for this
//! device's own Murmur key. A key it refuses there, and any key on a server
//! without sign-in, is tried as a Murmur key an admin handed out.
//!
//! The key goes out last. First the address must answer like a Murmur server,
//! asked without the key ([`AdminClient::offers_sign_in`]), so a typo in the
//! address gives it to nobody. TLS errors stop the request before that. An
//! unencrypted connection is allowed (D111), but if the address is a public
//! one the person is asked first ([`PLAINTEXT`]).

use std::net::ToSocketAddrs;

use murmur_protocol::admin::{code, AdminError};
use murmur_protocol::dictionary::CODE_TOO_MANY;
use murmur_protocol::sign_in::SignIn;
use murmur_router::net::{classify, classify_ip, AddrClass};
use murmur_router::ServerConfig;

use crate::admin::AdminClient;

/// [`AdminError::code`]: the key would cross a public network unencrypted.
/// Nothing was sent. Ask, then call [`connect`] with `plain_ok`.
pub const PLAINTEXT: &str = "plaintext";

/// At least this long to connect: a first contact, often over a VPN.
const CONNECT_TIMEOUT_MS: u64 = 5_000;

/// A signed-in device. No `Debug`: it holds the key.
pub struct Connected {
    /// The Murmur key to save.
    pub token: String,
    /// The typed key is the person's AI key, for [`Self::ai_server`].
    pub ai_key: bool,
    /// The organization's AI server, when the server names one this device
    /// can use.
    pub ai_server: Option<String>,
}

/// Sign this device in on `cfg`'s server with the `typed` key, or without one
/// check the key saved in `cfg.token`. `typed.device_id` must stay the same on
/// each try. [`line`] is the text for an error.
pub fn connect(
    cfg: &ServerConfig,
    client: &str,
    typed: Option<&SignIn>,
    plain_ok: bool,
) -> Result<Connected, AdminError> {
    let mut cfg = cfg.clone();
    cfg.connect_timeout_ms = cfg.connect_timeout_ms.max(CONNECT_TIMEOUT_MS);
    let mut ai_key = false;
    if let Some(req) = typed {
        req.check()
            .map_err(|m| AdminError::new(code::BAD_REQUEST, m))?;
        if !plain_ok && plain_and_public(&cfg) {
            return Err(AdminError::new(PLAINTEXT, "not encrypted"));
        }
        let c = AdminClient::new(cfg.clone(), client);
        cfg.token = req.ai_key.clone();
        if c.offers_sign_in()? {
            match c.sign_in(req) {
                Ok(k) => (cfg.token, ai_key) = (k.secret, true),
                // Not an AI key, then. Any other error says nothing about it.
                Err(e) if e.code == code::UNAUTHORIZED => {}
                Err(e) => return Err(e),
            }
        }
    }
    let c = AdminClient::new(cfg.clone(), client);
    c.whoami()?;
    let ai_server = c.health()?.ai_server;
    Ok(Connected {
        ai_server: Some(ai_server).filter(|u| usable(u, &cfg)),
        token: cfg.token,
        ai_key,
    })
}

/// No TLS, and the name leads to an address outside this machine, the LAN and
/// VPNs. A name that doesn't resolve is the connection's own error.
fn plain_and_public(cfg: &ServerConfig) -> bool {
    let host = murmur_router::net::bare_host(&cfg.host);
    !cfg.tls
        && (host, cfg.port)
            .to_socket_addrs()
            .is_ok_and(|mut a| a.any(|a| !classify_ip(a.ip()).plaintext_ok()))
}

/// An address like `http://localhost:4000` is the server's own machine: here
/// it would hand the AI key to whatever listens on this device.
fn usable(ai_server: &str, cfg: &ServerConfig) -> bool {
    murmur_router::cloud::custom_server_address(ai_server).is_ok_and(|a| {
        classify(&a.host) != AddrClass::Loopback || classify(&cfg.host) == AddrClass::Loopback
    })
}

/// One plain line for an error of this flow, saying what to do.
pub fn line(e: &AdminError) -> String {
    match e.code.as_str() {
        code::CONNECT_FAILED => "Can't reach this server. Check the address and your connection.",
        code::CERT_UNTRUSTED => {
            "This device doesn't trust the server's certificate. Ask your admin for its fingerprint."
        }
        code::CERT_MISMATCH => {
            "The server's certificate has another fingerprint. Don't go on; ask your admin."
        }
        PLAINTEXT => "Not encrypted: others on the way could read your key. Try https:// first.",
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
