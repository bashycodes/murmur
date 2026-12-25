//! App updates from the server, the client's side (D232): the signed
//! manifest, the check of its signature, and the download of a file it names.
//!
//! [`verify`] is the only way from the server's answer to a [`Manifest`]: the
//! answer itself, and the hash in it, prove nothing. The public key is built
//! into the app ([`UpdateKey::built_in`]). No setting, variable or build
//! option names another one; a caller's tests pass the key they made. Without
//! a built-in key there are no updates.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use base64::Engine;
use murmur_protocol::library::LibraryFile;
use murmur_protocol::updates::{
    parse_version, update_file_path, Manifest, SignedUpdate, MAX_UPDATE_BYTES, PATH_UPDATES,
};
use ring::signature::{UnparsedPublicKey, ED25519};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::SubjectPublicKeyInfoDer;
use sha2::{Digest, Sha256};

use crate::library::{hex, io_err, net, unless, ErrorKind, LibraryClient, LibraryError};

/// All the time the manifest may take: one that comes a byte at a time never
/// looks stalled.
const MANIFEST_TIME: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// The release key's public half, as `openssl pkey -pubout` writes it, or
/// a note that there is none yet (docs/versioning.md §8).
const BUILT_IN: &str = include_str!("../update-key.pem");

/// What comes before the 32 bytes of an Ed25519 key in its DER (RFC 8410).
const ED25519_DER: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// The public key a manifest's signature is checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateKey([u8; 32]);

impl UpdateKey {
    /// This build's key; `None` = the feature is off in this build.
    pub fn built_in() -> Option<Self> {
        Self::from_pem(BUILT_IN)
    }

    /// An Ed25519 `PUBLIC KEY` in PEM.
    pub fn from_pem(pem: &str) -> Option<Self> {
        let der = SubjectPublicKeyInfoDer::from_pem_slice(pem.as_bytes()).ok()?;
        let key = der.as_ref().strip_prefix(&ED25519_DER)?;
        Some(Self(key.try_into().ok()?))
    }
}

/// The manifest, if `key` signed exactly these bytes and their form is right.
pub fn verify(u: &SignedUpdate, key: &UpdateKey) -> Result<Manifest, String> {
    let sig = base64::engine::general_purpose::STANDARD
        .decode(&u.signature)
        .map_err(|_| "the signature is not base64")?;
    UnparsedPublicKey::new(&ED25519, key.0)
        .verify(u.manifest.as_bytes(), &sig)
        .map_err(|_| "the signature is not by Murmur's release key")?;
    u.form()
}

/// What `u` has for this app: the manifest and its file for `platform`, when
/// `key` signed it and it is newer than `current`. `Err` = [`verify`]'s.
pub fn newer(
    u: &SignedUpdate,
    key: &UpdateKey,
    current: &str,
    platform: &str,
) -> Result<Option<(Manifest, LibraryFile)>, String> {
    let m = verify(u, key)?;
    if parse_version(&m.version) <= parse_version(current) {
        return Ok(None);
    }
    let file = m.files.iter().find(|f| f.platform == platform);
    let file = file.map(|f| f.file.clone());
    Ok(file.map(|f| (m, f)))
}

/// Copy the downloaded `file` at `src` to `out`, checking the very bytes that
/// go out. After an `Err` whoever reads `out` must throw away what it got.
pub fn copy_checked(
    src: &Path,
    file: &LibraryFile,
    out: &mut dyn Write,
) -> Result<(), LibraryError> {
    let read = |e| io_err("read the file", e);
    let src = std::fs::File::open(src).map_err(read)?;
    // One byte more than signed is enough to see that it is another file.
    let mut src = src.take(file.size.saturating_add(1));
    let (mut hash, mut n) = (Sha256::new(), 0);
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let got = src.read(&mut buf).map_err(read)?;
        if got == 0 {
            break;
        }
        hash.update(&buf[..got]);
        n += got as u64;
        out.write_all(&buf[..got])
            .map_err(|e| io_err("hand the file over", e))?;
    }
    if n != file.size || hex(&hash.finalize()) != file.sha256 {
        return Err(LibraryError::new(ErrorKind::Mismatch, CHANGED));
    }
    Ok(())
}

/// The line for a file that isn't the signed one.
pub const CHANGED: &str = "The file isn't the signed one, so nothing was installed.";

/// Why a click on Update failed, in one line to show. `e` itself is for the log.
pub fn explain(e: &LibraryError) -> String {
    match e.kind {
        ErrorKind::Auth => "The Murmur server refused your key.".into(),
        ErrorKind::Mismatch => CHANGED.into(),
        ErrorKind::NotFound => "The Murmur server no longer has this version.".into(),
        ErrorKind::Io => "The update couldn't be saved. Is there enough space?".into(),
        _ => "The Murmur server can't be reached.".into(),
    }
}

impl LibraryClient {
    /// The server's app update (`GET /v1/updates`), **not** verified.
    /// [`ErrorKind::NotFound`] = none, or a server older than the feature;
    /// any other error says nothing about updates (a proxy's 502 or its page).
    pub fn update(&self, cancel: &dyn Fn() -> bool) -> Result<SignedUpdate, LibraryError> {
        let read = self.read(PATH_UPDATES, "app update", MAX_UPDATE_BYTES as usize);
        let body = self.rt.block_on(unless(cancel, async {
            let whole = tokio::time::timeout(MANIFEST_TIME, read).await;
            whole.map_err(|_| net("the app update takes too long"))?
        }))?;
        serde_json::from_slice(&body)
            .map_err(|e| LibraryError::new(ErrorKind::Protocol, format!("bad app update: {e}")))
    }

    /// [`LibraryClient::download`] for `file` of a verified manifest. A
    /// cancelled one keeps `part`, to go on with.
    pub fn download_update(
        &self,
        file: &LibraryFile,
        dest: &Path,
        part: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), LibraryError> {
        let path = update_file_path(&file.name);
        self.download_path(&path, file, dest, part, progress, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Empty (off) or a whole key: never one that silently reads as "off".
    #[test]
    fn the_built_in_key_is_a_note_or_a_key() {
        assert_eq!(
            UpdateKey::built_in().is_some(),
            BUILT_IN.contains("-----BEGIN")
        );
        assert!(!BUILT_IN.contains("PRIVATE"));
    }

    /// A server that sends its answer a byte at a time.
    #[test]
    fn a_manifest_that_never_ends_is_given_up_and_can_be_cancelled() {
        use std::io::Write;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let cfg = murmur_router::ServerConfig {
            host: "127.0.0.1".into(),
            port: l.local_addr().unwrap().port(),
            ..Default::default()
        };
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 9999\r\n\r\n");
                while s.write_all(b"x").is_ok() {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        let c = LibraryClient::new(cfg, "test").unwrap();
        let t0 = std::time::Instant::now();
        assert_eq!(c.update(&|| false).unwrap_err().kind, ErrorKind::Network);
        assert_eq!(c.update(&|| true).unwrap_err().kind, ErrorKind::Cancelled);
        assert!(t0.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn only_an_ed25519_public_key_is_one() {
        use base64::engine::general_purpose::STANDARD;
        let pem = |der: &[u8], label: &str| {
            let b = STANDARD.encode(der);
            format!("-----BEGIN {label}-----\n{b}\n-----END {label}-----\n")
        };
        let der = [&ED25519_DER[..], &[7; 32]].concat();
        let key = UpdateKey::from_pem(&pem(&der, "PUBLIC KEY"));
        assert_eq!(key, Some(UpdateKey([7; 32])));
        assert_eq!(UpdateKey::from_pem(&pem(&der, "PRIVATE KEY")), None);
        assert_eq!(UpdateKey::from_pem(&pem(&der[..43], "PUBLIC KEY")), None);
        assert_eq!(UpdateKey::from_pem(&pem(&[1; 44], "PUBLIC KEY")), None);
        assert_eq!(UpdateKey::from_pem(""), None);
    }
}
