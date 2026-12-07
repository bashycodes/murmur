//! Which TLS servers Murmur trusts (D162), for every client in the repo:
//! Mozilla's roots (webpki-roots) plus the operating system's store, so a
//! server behind a company or home CA that the device trusts works too.
//!
//! - Windows: the current user's `ROOT` store (it includes the machine's,
//!   Group Policy's and enterprise roots), minus anything in `Disallowed`.
//!   A root's EKU restrictions in the store are not carried over.
//! - Linux: `SSL_CERT_FILE` or the distro's CA bundle.
//! - Android: the app hands over `AndroidCAStore` (system + user-installed
//!   CAs) with [`add_roots`] from a background thread at start-up; Rust
//!   cannot read user CAs itself. Until it arrives (at most
//!   [`ROOTS_WAIT`]) a client build waits for it.
//!
//! shortcut: roots are copied into rustls, not checked by the OS verifier
//! (no OS revocation checks or intermediate fetching); upgrade to
//! rustls-platform-verifier once it is in the offline registry.

use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

pub use rustls;
use rustls::pki_types::CertificateDer;

/// Roots from [`add_roots`], and whether the app's hand-over is still due
/// (Android only: the app sends `AndroidCAStore` once, off the main thread).
struct Extra {
    roots: Vec<CertificateDer<'static>>,
    pending: bool,
}

static EXTRA: Mutex<Extra> = Mutex::new(Extra {
    roots: Vec::new(),
    pending: cfg!(target_os = "android"),
});
static ARRIVED: Condvar = Condvar::new();

/// How long a client build waits for the app's roots (Android).
pub const ROOTS_WAIT: Duration = Duration::from_secs(3);

/// Trust these DER certificates as roots too, for clients built from now
/// on (Android's `AndroidCAStore`, possibly empty; tests).
pub fn add_roots(ders: impl IntoIterator<Item = Vec<u8>>) {
    let mut extra = EXTRA.lock().unwrap_or_else(|e| e.into_inner());
    extra
        .roots
        .extend(ders.into_iter().map(CertificateDer::from));
    extra.pending = false;
    ARRIVED.notify_all();
}

fn extra_roots() -> Vec<CertificateDer<'static>> {
    let extra = EXTRA.lock().unwrap_or_else(|e| e.into_inner());
    let (extra, _) = ARRIVED
        .wait_timeout_while(extra, ROOTS_WAIT, |x| x.pending)
        .unwrap_or_else(|e| e.into_inner());
    extra.roots.clone()
}

/// Mozilla's roots, the OS store's and [`add_roots`]'. Certificates that
/// are not usable as a root are skipped, never fatal.
pub fn root_store() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    roots.add_parsable_certificates(os_roots().iter().cloned());
    roots.add_parsable_certificates(extra_roots());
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

/// What the user is told when `e` (or anything in its source chain) is a
/// rejected server certificate from `host`; `None` for any other error.
/// Names the cause when rustls gives it; the install-a-CA hint only for an
/// unknown issuer.
pub fn cert_error_text(e: &(dyn std::error::Error + 'static), host: &str) -> Option<String> {
    use rustls::CertificateError as C;
    let why = match cert_error(e)? {
        rustls::Error::InvalidCertificate(C::UnknownIssuer) => {
            "isn't trusted by this device: install the CA certificate that issued it \
             (ask your IT team), then try again"
        }
        rustls::Error::InvalidCertificate(
            C::Expired | C::ExpiredContext { .. } | C::NotValidYet | C::NotValidYetContext { .. },
        ) => "has expired or is not valid yet (check the server's certificate and this device's clock)",
        rustls::Error::InvalidCertificate(C::NotValidForName | C::NotValidForNameContext { .. }) => {
            "was issued for another name: use the address the certificate names"
        }
        _ => "was rejected (not trusted by this device, expired, or issued for another name)",
    };
    Some(format!("{host}'s certificate {why}"))
}

fn cert_error<'a>(e: &'a (dyn std::error::Error + 'static)) -> Option<&'a rustls::Error> {
    let mut cur = Some(e);
    while let Some(e) = cur {
        if let Some(r) = e.downcast_ref::<rustls::Error>() {
            return matches!(
                r,
                rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented
            )
            .then_some(r);
        }
        // io::Error::source() skips the error it wraps; look inside.
        if let Some(r) = e
            .downcast_ref::<std::io::Error>()
            .and_then(|io| io.get_ref())
            .and_then(|inner| cert_error(inner))
        {
            return Some(r);
        }
        cur = e.source();
    }
    None
}

/// The OS store, read once per process.
fn os_roots() -> &'static [CertificateDer<'static>] {
    static ROOTS: OnceLock<Vec<CertificateDer<'static>>> = OnceLock::new();
    ROOTS.get_or_init(load_os_roots)
}

#[cfg(windows)]
fn load_os_roots() -> Vec<CertificateDer<'static>> {
    let disallowed = store_certs("Disallowed");
    store_certs("ROOT")
        .into_iter()
        .filter(|c| !disallowed.contains(c))
        .collect()
}

/// Every certificate in the current user's `name` store (which includes
/// the machine's store of that name).
#[cfg(windows)]
fn store_certs(name: &str) -> Vec<CertificateDer<'static>> {
    use windows_sys::Win32::Security::Cryptography::{
        CertCloseStore, CertEnumCertificatesInStore, CertOpenSystemStoreW,
    };
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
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
    fn a_rejected_certificate_is_found_inside_io_errors_and_named_by_cause() {
        use rustls::CertificateError as C;
        let text = |c: C| {
            let io = std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                rustls::Error::InvalidCertificate(c),
            );
            cert_error_text(&io, "ai.example.com").unwrap()
        };
        assert_eq!(
            text(C::UnknownIssuer),
            "ai.example.com's certificate isn't trusted by this device: install the CA \
             certificate that issued it (ask your IT team), then try again"
        );
        assert!(text(C::Expired).contains("has expired"));
        assert!(text(C::NotValidForName).contains("issued for another name"));
        let other = text(C::BadSignature);
        assert!(
            other.contains("was rejected") && !other.contains("install"),
            "{other}"
        );
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        assert_eq!(cert_error_text(&refused, "x"), None);
    }

    #[test]
    fn a_pending_handover_releases_waiters() {
        EXTRA.lock().unwrap().pending = true;
        let t = std::thread::spawn(|| {
            let start = std::time::Instant::now();
            let _ = root_store();
            start.elapsed()
        });
        std::thread::sleep(Duration::from_millis(100));
        add_roots([]);
        assert!(t.join().unwrap() < ROOTS_WAIT, "waited for the timeout");
    }
}
