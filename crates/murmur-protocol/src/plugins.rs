//! Plugins from the server v1 (D224): a plugins file (D155,
//! `murmur_core::plugins_file`) the server's admin offers to every signed-in
//! app. A catalogue: each person picks what to add, nothing installs itself.
//!
//! | Method + path | Request | Answer |
//! |---|---|---|
//! | `GET` [`PATH_PLUGINS`] (any key) | `If-None-Match` optional | 200 the plugins file + `ETag`, or 304 |
//!
//! Same transport, key, errors ([`crate::admin::AdminError`]) and D112
//! throttle as the admin API. 404 `not_found` = no plugins file, `auth_off` =
//! a server without keys, no error body = an older server; 500
//! `server_error` = a broken file the server never had a good version of.
//!
//! The server refuses more than [`read`] does (`murmur_server::plugins`), but
//! an app shows this text to a person who decides by it, so it checks too.

use murmur_core::actions::VoiceActions;
use murmur_core::plugins_file;
use serde_json::Value;

/// The server's plugins, for any active key (`GET`, conditional with `ETag`).
pub const PATH_PLUGINS: &str = "/v1/plugins";

/// Unicode's invisible direction marks: they can make a name or an address
/// read as another one.
fn turns_text(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whether a text in `v`, entry names included, is `bad`.
fn any_text(v: &Value, bad: &dyn Fn(&str) -> bool) -> bool {
    match v {
        Value::String(s) => bad(s),
        Value::Array(a) => a.iter().any(|v| any_text(v, bad)),
        Value::Object(o) => o.iter().any(|(k, v)| bad(k) || any_text(v, bad)),
        _ => false,
    }
}

/// The plugins of a plugins file, as JSON.
pub fn items(doc: &Value) -> &[Value] {
    let items = doc["voice_actions"]["items"].as_array();
    items.map_or(&[], Vec::as_slice)
}

/// Where `doc` has a `bad` text: `plugin 2` (its place, never its name: a key
/// may be pasted anywhere) or `the file`.
pub fn place(doc: &Value, bad: &dyn Fn(&str) -> bool) -> Option<String> {
    let at = items(doc).iter().position(|a| any_text(a, bad));
    at.map(|i| format!("plugin {}", i + 1))
        .or_else(|| any_text(doc, bad).then(|| "the file".into()))
}

/// Refuses text that doesn't show as it is. The reason holds nothing from
/// `doc`.
pub fn check_text(doc: &Value) -> Result<(), String> {
    let hidden = |s: &str| {
        let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t');
        s.chars().any(|c| turns_text(c) || odd(c))
    };
    if let Some(at) = place(doc, &hidden) {
        return Err(format!(
            "{at} has invisible characters: type that text again"
        ));
    }
    let lines = |a: &Value| {
        let long = |k: &str| a[k].as_str().is_some_and(|s| s.contains(char::is_control));
        long("name") || long("use_when")
    };
    match items(doc).iter().position(lines) {
        Some(i) => Err(format!(
            "plugin {}: the name and \"Use when\" must be one line each",
            i + 1
        )),
        None => Ok(()),
    }
}

/// The plugins a server sent, or why an app can't use them.
pub fn read(doc: &Value) -> Result<VoiceActions, String> {
    check_text(doc)?;
    plugins_file::read(&doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(plugin: Value) -> Value {
        json!({"format": "murmur-plugins", "version": 1, "voice_actions": {"v": 1, "items": [
            {"id": "va_0", "name": "First", "trigger": {"kind": "hold"}, "entry": ["s"],
             "steps": [{"id": "s", "kind": "paste"}]},
            plugin,
        ]}})
    }

    fn hook(name: &str, url: &str) -> Value {
        json!({"id": "va_1", "name": name, "trigger": {"kind": "hold", "chord": ""}, "entry": ["s"],
               "steps": [{"id": "s", "kind": "webhook", "url": url, "next": []}]})
    }

    #[test]
    fn hidden_characters_are_refused_wherever_they_are() {
        let marks = "\u{061c}\u{200e}\u{200f}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}\u{1b}\u{0}";
        for c in marks.chars() {
            for doc in [
                file(hook(&format!("No{c}tes"), "https://hooks.example.com/in")),
                file(hook("Notes", &format!("https://hooks.example.com/{c}in"))),
            ] {
                let e = read(&doc).unwrap_err();
                assert!(e.starts_with("plugin 2 has invisible"), "{e}");
            }
        }
        let mut doc = file(hook("Notes", "https://hooks.example.com/in"));
        assert_eq!(read(&doc).unwrap().items.len(), 2);
        doc["voice_actions"]["items"][1]["use_when"] = "One.\nTwo.".into();
        assert!(read(&doc).unwrap_err().contains("one line"));
        // Hebrew itself, and lines in what the AI reads, are fine.
        let mut ok = file(hook(
            "\u{05e4}\u{05ea}\u{05e7}",
            "https://hooks.example.com/in",
        ));
        ok["voice_actions"]["items"][1]["steps"][0]["body"] = "{\n\t\"a\": \"{{text}}\"\n}".into();
        assert_eq!(read(&ok).unwrap().items.len(), 2);
    }

    #[test]
    fn a_newer_file_says_to_update() {
        let mut doc = file(hook("Notes", "https://hooks.example.com/in"));
        doc["version"] = 2.into();
        assert!(read(&doc).unwrap_err().contains("Update Murmur"));
    }
}
