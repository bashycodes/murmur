//! App updates from the server (D232): the admin copies a release's files
//! into a folder, the server hands them to the apps.
//!
//! * `GET /v1/updates` → [`SignedUpdate`], the folder's `update.json` as it
//!   is (bearer auth, like `/v1/models`).
//! * `GET /v1/updates/files/{name}` → a file the manifest names; HTTP `Range`
//!   as for a model file. [`update_file_path`] builds the path.
//!
//! The signature covers the exact bytes of [`SignedUpdate::manifest`], so the
//! manifest travels as text. [`SignedUpdate::form`] reads it and checks only
//! its form, not the signature: `murmur_remote::updates::verify` does, and
//! an app acts on nothing else. Unknown fields are ignored.

use serde::{Deserialize, Serialize};

use crate::changelog::releases;
use crate::library::{is_safe_name, LibraryFile};

pub const PATH_UPDATES: &str = "/v1/updates";

/// The signed manifest's name, in a release and in the server's folder.
pub const UPDATE_FILE: &str = "update.json";

/// Largest [`UPDATE_FILE`] served and read.
pub const MAX_UPDATE_BYTES: u64 = 256 * 1024;

/// [`UpdateFile::platform`] of the Windows installer.
pub const WINDOWS_X64: &str = "windows-x64";

/// [`UpdateFile::platform`] of the Android app's one APK (D123): arm64-v8a,
/// signed with the fixed debug key (D56). Another flavour, ABI or key would
/// be another platform: an app compares the whole name.
pub const ANDROID_ARM64: &str = "android-arm64";

/// `update.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedUpdate {
    /// A [`Manifest`] as JSON text.
    pub manifest: String,
    /// Ed25519 over the bytes of `manifest`, base64.
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// `MAJOR.MINOR.PATCH`.
    pub version: String,
    /// The release's CHANGELOG section (Markdown).
    pub notes: String,
    pub files: Vec<UpdateFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateFile {
    /// Which app it is for ([`WINDOWS_X64`], [`ANDROID_ARM64`]); an app
    /// skips the others.
    pub platform: String,
    #[serde(flatten)]
    pub file: LibraryFile,
}

impl Manifest {
    /// What the release adds for the users of `app` (`"Windows"`,
    /// `"Android"`), one plain text per entry.
    pub fn notes_for(&self, app: &str) -> Vec<String> {
        releases(&format!("## [{}]\n{}", self.version, self.notes), app, 1)
            .into_iter()
            .flat_map(|r| r.items)
            .collect()
    }
}

impl SignedUpdate {
    /// The manifest, when its form is right. **Not** proof of who wrote it.
    pub fn form(&self) -> Result<Manifest, String> {
        let m: Manifest =
            serde_json::from_str(&self.manifest).map_err(|e| format!("manifest: {e}"))?;
        if parse_version(&m.version).is_none() {
            return Err("manifest: version is not MAJOR.MINOR.PATCH".into());
        }
        if m.files.is_empty() {
            return Err("manifest: no files".into());
        }
        for UpdateFile { file: f, .. } in &m.files {
            if !is_safe_name(&f.name) || f.name == UPDATE_FILE {
                return Err(format!("manifest: file name {:?} is not allowed", f.name));
            }
            let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
            if f.sha256.len() != 64 || !f.sha256.bytes().all(hex) {
                return Err(format!("manifest: {}: bad sha256", f.name));
            }
        }
        Ok(m)
    }
}

/// `2.7.0` → `(2, 7, 0)`; anything else (a suffix, a sign, `02`) → `None`.
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.split('.').map(|p| {
        let n: u32 = p.parse().ok()?;
        (n.to_string() == p).then_some(n)
    });
    let v = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(v)
}

/// The download path of a file the manifest names.
pub fn update_file_path(name: &str) -> String {
    format!("{PATH_UPDATES}/files/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn signed(manifest: Value) -> SignedUpdate {
        SignedUpdate {
            manifest: manifest.to_string(),
            signature: String::new(),
        }
    }

    fn manifest(name: &str) -> Value {
        json!({"version": "2.7.0", "notes": "- New.", "files": [
            {"platform": WINDOWS_X64, "name": name, "size": 3, "sha256": "a".repeat(64)},
            {"platform": "from-the-future", "name": "other.bin", "size": 1, "sha256": "b".repeat(64), "x": 1}]})
    }

    #[test]
    fn a_manifest_holds_files_of_several_platforms() {
        let m = signed(manifest("Murmur_2.7.0_x64-setup.exe"))
            .form()
            .unwrap();
        assert_eq!(m.files.len(), 2);
        assert_eq!(m.files[0].file.name, "Murmur_2.7.0_x64-setup.exe");
        // It is written the way it is read.
        let text = serde_json::to_value(&m).unwrap();
        assert_eq!(text["files"][0]["sha256"], "a".repeat(64));
    }

    #[test]
    fn each_app_gets_its_own_notes() {
        let mut m = manifest("a.exe");
        m["notes"] = "### Added\n\n- Windows: a.\n- Android: b.\n- Both apps: c.".into();
        let m = signed(m).form().unwrap();
        assert_eq!(m.notes_for("Windows"), ["a.", "Both apps: c."]);
        assert_eq!(m.notes_for("Android"), ["b.", "Both apps: c."]);
    }

    #[test]
    fn names_that_could_leave_the_folder_are_refused() {
        for bad in [
            "",
            "..",
            "../x.exe",
            "a/b.exe",
            "a\\b.exe",
            "C:x.exe",
            ".hidden",
            "a b.exe",
            "/etc/passwd",
            UPDATE_FILE,
        ] {
            let e = signed(manifest(bad)).form().unwrap_err();
            assert!(e.contains("file name"), "{bad:?}: {e}");
        }
    }

    #[test]
    fn a_malformed_manifest_is_refused() {
        let with = |k: &str, v: Value| {
            let mut m = manifest("a.exe");
            m[k] = v;
            signed(m)
        };
        for v in [
            "",
            "2.7",
            "2.7.0.1",
            "v2.7.0",
            "2.7.0-rc.1",
            "2.07.0",
            "+2.7.0",
            "2.7.-1",
        ] {
            assert!(with("version", v.into()).form().is_err(), "{v:?}");
        }
        assert!(with("files", json!([])).form().is_err());
        let mut m = manifest("a.exe");
        m["files"][0]["sha256"] = "A".repeat(64).into();
        assert!(signed(m).form().is_err());
        let not_json = SignedUpdate {
            manifest: "{".into(),
            signature: String::new(),
        };
        assert!(not_json.form().is_err());
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(parse_version("2.10.0") > parse_version("2.9.9"));
        assert_eq!(parse_version("2.7.0"), Some((2, 7, 0)));
        assert_eq!(update_file_path("a.exe"), "/v1/updates/files/a.exe");
    }
}
