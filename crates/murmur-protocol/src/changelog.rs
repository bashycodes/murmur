//! CHANGELOG.md's entries as the apps show them: what's new after an update
//! (W27), and what a newer release adds ([`crate::updates::Manifest`]).

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Release {
    pub version: String,
    pub items: Vec<String>,
}

/// The dated releases of a Keep a Changelog file, newest first (Unreleased
/// skipped), each with the entries the users of `app` (`"Windows"`,
/// `"Android"`) care about; releases left with none are skipped.
pub fn releases(md: &str, app: &str, max: usize) -> Vec<Release> {
    let mut out: Vec<Release> = Vec::new();
    let mut cur: Option<Release> = None;
    let mut item: Option<String> = None;
    let finish_item = |cur: &mut Option<Release>, item: &mut Option<String>| {
        if let (Some(r), Some(t)) = (cur.as_mut(), item.take()) {
            r.items.extend(for_app(&t, app));
        }
    };
    for line in md.lines() {
        if let Some(h) = line.strip_prefix("## [") {
            finish_item(&mut cur, &mut item);
            out.extend(cur.take().filter(|r| !r.items.is_empty()));
            let version = h.split(']').next().unwrap_or("");
            if version.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                cur = Some(Release {
                    version: version.to_string(),
                    items: Vec::new(),
                });
            }
        } else if let Some(t) = line.strip_prefix("- ") {
            finish_item(&mut cur, &mut item);
            item = Some(t.trim().to_string());
        } else if let (Some(t), true) = (item.as_mut(), line.starts_with("  ")) {
            t.push(' ');
            t.push_str(line.trim());
        } else {
            finish_item(&mut cur, &mut item);
        }
    }
    finish_item(&mut cur, &mut item);
    out.extend(cur.filter(|r| !r.items.is_empty()));
    out.truncate(max);
    out
}

/// Entry prefixes ("Android: …", "Server: …") of the parts of Murmur.
const PARTS: &[&str] = &[
    "Windows",
    "Android",
    "Server",
    "murmur-server",
    "Docs",
    "CI",
    "Core",
];

/// An entry as plain text, or `None` when it is about another part. By its
/// prefix (the text before the first ':', when short) only:
/// - the app, "Windows and …" / "… and Windows" for Windows, or "Both": kept
///   ("Windows: " itself is dropped);
/// - starting with another of the [`PARTS`]: dropped;
/// - anything else, or no prefix (shared changes like "Plugins: …"): kept.
///
/// Decision ids ("(D193)") are dropped too.
fn for_app(entry: &str, app: &str) -> Option<String> {
    let text: String = entry.chars().filter(|c| !matches!(c, '*' | '`')).collect();
    let mut text = text.trim().to_string();
    if let Some((prefix, rest)) = text.split_once(':').filter(|(p, _)| p.len() <= 40) {
        let prefix = prefix.trim();
        if prefix == app {
            text = rest.trim().to_string();
        } else if prefix.contains(app) || prefix.starts_with("Both") {
            // kept whole: it names the other part too
        } else if PARTS.iter().any(|p| prefix.starts_with(p)) {
            return None;
        }
    }
    let text = drop_decision_ids(&text);
    (!text.is_empty()).then_some(text)
}

/// " (D193)" and " (D85, D121)" go; other brackets stay.
fn drop_decision_ids(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(" (D") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 2..];
        match tail.find(')') {
            Some(j)
                if tail[..j].split(", ").all(|d| {
                    d.len() > 1 && d.starts_with('D') && d[1..].chars().all(|c| c.is_ascii_digit())
                }) =>
            {
                rest = &tail[j + 1..];
            }
            _ => {
                out.push_str(" (");
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MD: &str = "# Changelog\n\nIntro.\n\n## [Unreleased]\n\n- Windows: not out yet.\n\n\
## [3.1.0] - 2027-01-02\n\n### Added\n\n- Windows: a new button in Settings → Engines (D300).\n\
- Android: phone only.\n- Plugins: both apps, with a long line\n  that wraps (see D12 notes).\n\
- **Server**: server only.\n- murmur-server and Windows: both (D1, D2).\n\n\
## [3.0.1] - 2027-01-01\n\n- Android: phone only.\n\n## [3.0.0] - 2026-12-31\n\n- First.\n";

    #[test]
    fn newest_release_first_with_only_windows_entries() {
        let r = releases(MD, "Windows", 6);
        assert_eq!(
            r,
            [
                Release {
                    version: "3.1.0".into(),
                    items: vec![
                        "a new button in Settings → Engines.".into(),
                        "Plugins: both apps, with a long line that wraps (see D12 notes).".into(),
                        "murmur-server and Windows: both.".into(),
                    ],
                },
                Release {
                    version: "3.0.0".into(),
                    items: vec!["First.".into()],
                },
            ]
        );
        assert_eq!(releases(MD, "Windows", 1).len(), 1);
    }

    #[test]
    fn entries_are_kept_or_dropped_by_their_prefix() {
        let md = "## [9.0.0] - 2030-01-01\n\n\
- Windows: kept, prefix dropped.\n\
- **Windows**: bold prefix too.\n\
- Windows and Android: kept whole.\n\
- Android and Windows: kept whole.\n\
- murmur-server and Windows: kept whole.\n\
- Both apps: kept whole.\n\
- Plugins: shared, kept.\n\
- No prefix at all, kept.\n\
- Android: dropped.\n\
- Android Settings, Functions: dropped.\n\
- **Android debug**: dropped.\n\
- Server: dropped.\n\
- **murmur-server**: dropped.\n\
- Docs: dropped.\n\
- CI: dropped.\n\
- Core: dropped.\n";
        assert_eq!(
            releases(md, "Windows", 6)[0].items,
            [
                "kept, prefix dropped.",
                "bold prefix too.",
                "Windows and Android: kept whole.",
                "Android and Windows: kept whole.",
                "murmur-server and Windows: kept whole.",
                "Both apps: kept whole.",
                "Plugins: shared, kept.",
                "No prefix at all, kept.",
            ]
        );
    }

    #[test]
    fn the_same_release_for_android() {
        assert_eq!(
            releases(MD, "Android", 6)[0].items,
            [
                "phone only.",
                "Plugins: both apps, with a long line that wraps (see D12 notes).",
            ]
        );
        let md = "## [9.0.0] - 2030-01-01\n\n- Windows, Meetings: dropped.\n\
- Windows Plugins: dropped.\n- Windows and Android: kept.\n- murmur-server: dropped.\n";
        assert_eq!(
            releases(md, "Android", 1)[0].items,
            ["Windows and Android: kept."]
        );
    }
}
