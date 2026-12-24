//! AI key sign-in (D220): a person's own AI key, sent once, for a Murmur key
//! of their device.
//!
//! `POST` [`PATH_SIGN_IN`] with a [`SignIn`] body and no `Authorization` →
//! 201 [`crate::admin::CreatedKey`], or an [`crate::admin::AdminError`]:
//! 401 `unauthorized` (the AI server refused the key), 502
//! [`crate::admin::code::AI_SERVER_ERROR`], 503
//! [`crate::admin::code::SIGN_IN_UNAVAILABLE`], 429 `throttled`, 409
//! `too_many`, 404 `not_found` (off).

use serde::{Deserialize, Serialize};

pub const PATH_SIGN_IN: &str = "/v1/sign-in";

/// `POST /v1/sign-in` body. `Debug` shows none of it.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SignIn {
    /// The person's key for the server's AI address (`hello_ok.ai_server`).
    pub ai_key: String,
    /// Which device this is: random, made once by the app and kept private.
    /// Signing in again with it replaces the device's key, so whoever knows
    /// it (and has an AI key) can end this device's access.
    pub device_id: String,
    /// What an admin sees in the key's name, e.g. `Pixel 8`. May be empty.
    pub device_name: String,
}

impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignIn").finish_non_exhaustive()
    }
}

impl SignIn {
    /// Checked by the client before sending and by the server. The message
    /// never quotes a value.
    pub fn check(&self) -> Result<(), &'static str> {
        // What an HTTP header can carry.
        if self.ai_key.is_empty() || !self.ai_key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("the AI key is empty or has a character no key has");
        }
        let id = self.device_id.as_bytes();
        // 22 = 128 random bits in base64url; a UUID is 36.
        if !(22..=128).contains(&id.len())
            || !id
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err("device_id must be 22-128 random characters of A-Z a-z 0-9 _ -");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_and_debug_never_show_a_value() {
        let good = SignIn {
            ai_key: "sk-LEAKCHECK-1".into(),
            device_id: "LEAKCHECK-0123456789-abc".into(),
            device_name: "LEAKCHECK".into(),
        };
        assert_eq!(good.check(), Ok(()));
        assert_eq!(format!("{good:?}"), "SignIn { .. }");
        for key in ["", "sk LEAKCHECK", "sk-LEAKCHECK\r\nX: 1", "sk-LEAKCHECKé"] {
            let bad = SignIn {
                ai_key: key.into(),
                ..good.clone()
            };
            assert!(!bad.check().unwrap_err().contains("LEAKCHECK"));
        }
        for id in ["", "android", "LEAKCHECK 0123456789 abc", &"a".repeat(129)] {
            let bad = SignIn {
                device_id: id.into(),
                ..good.clone()
            };
            assert!(!bad.check().unwrap_err().contains("LEAKCHECK"), "{id}");
        }
    }
}
