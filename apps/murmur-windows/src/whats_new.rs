//! What's new (W27): the release notes of CHANGELOG.md, read at build
//! time, newest release first, cut to what this app shows.

use murmur_protocol::changelog::releases;
pub use murmur_protocol::changelog::Release;

/// The newest releases of CHANGELOG.md, cut by build.rs (never the whole
/// file: old entries name libraries the exe is checked never to contain).
const CHANGELOG: &str = include_str!(concat!(env!("OUT_DIR"), "/changelog-recent.md"));

/// Releases the dialog shows (the newest, then the older ones folded).
const MAX_RELEASES: usize = 4;

/// The bundled CHANGELOG's releases.
pub fn notes() -> Vec<Release> {
    releases(CHANGELOG, "Windows", MAX_RELEASES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_notes_carry_no_tts_library_marker() {
        // tools/checks/no-tts-libs.sh greps the exe for these (D80).
        for m in ["espeak-ng", "espeak_", "piper_phonemize", "phontab"] {
            assert!(!CHANGELOG.contains(m), "embedded notes contain {m}");
        }
        assert!(
            CHANGELOG.matches("\n## [").count() <= 7,
            "only the newest releases"
        );
    }

    #[test]
    fn the_bundled_changelog_has_notes() {
        let n = notes();
        assert!(!n.is_empty() && n.len() <= MAX_RELEASES);
        assert!(n.iter().all(|r| !r.items.is_empty()));
    }
}
