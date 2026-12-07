//! Which TLS servers Murmur trusts (D162), for every client in the repo:
//! Mozilla's roots (webpki-roots) plus the operating system's store, so a
//! server behind a company or home CA that the device trusts works too.
//!
//! - Windows: the current user's `ROOT` store (it includes the machine's,
//!   Group Policy's and enterprise roots).
//! - Linux: `SSL_CERT_FILE` or the distro's CA bundle.
//! - Android: the app hands over `AndroidCAStore` (system + user-installed
//!   CAs) with [`add_roots`] at start-up; Rust cannot read user CAs itself.
//!
//! shortcut: roots are copied into rustls, not checked by the OS verifier
//! (no OS revocation checks or intermediate fetching); upgrade to
//! rustls-platform-verifier once it is in the offline registry.

use std::sync::{Arc, Mutex, OnceLock};

pub use rustls;
use rustls::pki_types::CertificateDer;

static EXTRA: Mutex<Vec<CertificateDer<'static>>> = Mutex::new(Vec::new());

/// Trust these DER certificates as roots too, for clients built from now
/// on (Android's `AndroidCAStore`; tests).
pub fn add_roots(ders: impl IntoIterator<Item = Vec<u8>>) {
    let mut extra = EXTRA.lock().unwrap_or_else(|e| e.into_inner());
    extra.extend(ders.into_iter().map(CertificateDer::from));
}

/// Mozilla's roots, the OS store's and [`add_roots`]'. Certificates that
/// are not usable as a root are skipped, never fatal.
pub fn root_store() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    roots.add_parsable_certificates(os_roots().iter().cloned());
    roots.add_parsable_certificates(EXTRA.lock().unwrap_or_else(|e| e.into_inner()).clone());
    roots
}

/// rustls (ring) with [`root_store`], no client certificate.
pub fn client_config() -> rustls::ClientConfig {
    rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .with_root_certificates(root_store())
        .with_no_client_auth()
}

/// The one reqwest builder: every HTTP client starts here (checked by
/// tests/one_builder.rs), so all of them trust the same roots.
#[cfg(feature = "reqwest")]
pub fn reqwest_builder() -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .use_preconfigured_tls(client_config())
        .user_agent(concat!("murmur/", env!("CARGO_PKG_VERSION")))
}

/// Whether `e` (or anything in its source chain) is a rejected server
/// certificate: untrusted issuer, wrong name, expired, self-signed.
pub fn is_cert_error(e: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur = Some(e);
    while let Some(e) = cur {
        if let Some(r) = e.downcast_ref::<rustls::Error>() {
            return matches!(
                r,
                rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented
            );
        }
        // io::Error::source() skips the error it wraps; look inside.
        if let Some(inner) = e
            .downcast_ref::<std::io::Error>()
            .and_then(|io| io.get_ref())
        {
            if is_cert_error(inner) {
                return true;
            }
        }
        cur = e.source();
    }
    false
}

/// What the user is told when `host`'s certificate is rejected.
pub fn untrusted_text(host: &str) -> String {
    format!(
        "{host}'s certificate isn't trusted by this device: install the CA \
         certificate that issued it (ask your IT team), then try again"
    )
}

/// The OS store, read once per process.
fn os_roots() -> &'static [CertificateDer<'static>] {
    static ROOTS: OnceLock<Vec<CertificateDer<'static>>> = OnceLock::new();
    ROOTS.get_or_init(load_os_roots)
}

#[cfg(windows)]
fn load_os_roots() -> Vec<CertificateDer<'static>> {
    use windows_sys::Win32::Security::Cryptography::{
        CertCloseStore, CertEnumCertificatesInStore, CertOpenSystemStoreW,
    };
    let name: Vec<u16> = "ROOT\0".encode_utf16().collect();
    let mut out = Vec::new();
    // SAFETY: the store handle is checked and closed; each context is only
    // read (its encoded bytes copied) before the next enum call frees it.
    unsafe {
        let store = CertOpenSystemStoreW(0, name.as_ptr());
        if store.is_null() {
            return out;
        }
        let mut ctx = CertEnumCertificatesInStore(store, std::ptr::null());
        while !ctx.is_null() {
            let c = &*ctx;
            let der = std::slice::from_raw_parts(c.pbCertEncoded, c.cbCertEncoded as usize);
            out.push(CertificateDer::from(der.to_vec()));
            ctx = CertEnumCertificatesInStore(store, ctx);
        }
        CertCloseStore(store, 0);
    }
    out
}

#[cfg(all(unix, not(target_os = "android")))]
fn load_os_roots() -> Vec<CertificateDer<'static>> {
    use rustls::pki_types::pem::PemObject;
    let env = std::env::var_os("SSL_CERT_FILE").map(std::path::PathBuf::from);
    let bundles = [
        "/etc/ssl/certs/ca-certificates.crt", // Debian, Ubuntu, Arch
        "/etc/pki/tls/certs/ca-bundle.crt",   // Fedora, RHEL
        "/etc/ssl/ca-bundle.pem",             // openSUSE
        "/etc/ssl/cert.pem",                  // Alpine, macOS
    ];
    env.into_iter()
        .chain(bundles.iter().map(Into::into))
        .find(|p| p.is_file())
        .and_then(|p| CertificateDer::pem_file_iter(p).ok())
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

#[cfg(not(any(windows, all(unix, not(target_os = "android")))))]
fn load_os_roots() -> Vec<CertificateDer<'static>> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mozilla_roots_are_always_there() {
        assert!(root_store().len() >= webpki_roots::TLS_SERVER_ROOTS.len());
    }

    #[test]
    fn junk_roots_are_skipped_not_fatal() {
        add_roots([b"not a certificate".to_vec()]);
        let _ = client_config();
    }

    #[test]
    fn a_rejected_certificate_is_found_inside_io_errors() {
        let tls = rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer);
        let io = std::io::Error::new(std::io::ErrorKind::InvalidData, tls);
        assert!(is_cert_error(&io));
        assert!(!is_cert_error(&std::io::Error::from(
            std::io::ErrorKind::ConnectionRefused
        )));
    }
}
