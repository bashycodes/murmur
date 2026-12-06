//! Tidying the LLM's answer: think blocks, wrappers and list markup.

use super::*;

/// LLM HTML lists -> plain-text lines (`1.` / `- `).
pub fn lists_to_plain(s: &str) -> String {
    let re = regex::Regex::new(r"(?s)<(ol|ul)>(.*?)</(?:ol|ul)>").unwrap();
    let li = regex::Regex::new(r"(?s)<li>(.*?)</li>").unwrap();
    re.replace_all(s, |c: &regex::Captures| {
        let ordered = &c[1] == "ol";
        li.captures_iter(&c[2])
            .enumerate()
            .map(|(i, m)| {
                let item = m[1].trim();
                if ordered {
                    format!("{}. {item}", i + 1)
                } else {
                    format!("- {item}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
    .into_owned()
}

/// Labels small instruct models like to put before the answer, and the
/// commentary they put after it. The prompt asks for "only the cleaned text";
/// this enforces it instead of trusting the model.
static PREAMBLE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?i)^\s*(?:(?:sure|okay|ok)[,!.]?\s*)?(?:here(?: is|'s| are)\b[^:\n]{0,60}:|(?:cleaned(?:[- ]up)?|corrected|formatted|rewritten|final)(?: text| version| transcript)?\s*:|output\s*:|answer\s*:)\s*",
    )
    .unwrap()
});
static POSTAMBLE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?is)\n\s*\n\s*(?:\(?note|explanation|changes(?: made)?)\b\s*[:\-].*$")
        .unwrap()
});

/// A raw model answer without its leading reasoning. Only reasoning at the
/// start goes, so a `<think>` tag the text itself has (HTML or prompt text
/// in a Command Mode selection) survives:
/// - `<think>…</think>` blocks at the start (after whitespace), as many as
///   there are;
/// - a `<think>` at the start that never closes (cut off by the token cap
///   or the deadline): the whole answer is reasoning;
/// - everything up to the first `</think>` when no `<think>` comes before
///   it (Qwen3, QwQ and R1 templates open the block in the prompt).
///
/// Servers that pass reasoning through as text (a custom server or LiteLLM
/// in front of a reasoning model) put it in the answer; OpenRouter is asked
/// not to (`include_reasoning: false`), and stripping there too is
/// harmless. Used by every path that takes a model answer as text:
/// dictation cleanup ([`unwrap_output`]), Command Mode and summaries
/// (`command::sanitize`), and the custom-server and OpenRouter "Test
/// cleanup" text.
pub fn strip_think(s: &str) -> &str {
    const OPEN: &str = "<think>";
    const CLOSE: &str = "</think>";
    // ASCII lowercasing keeps byte offsets, so indices map back onto `s`.
    let lower = s.to_ascii_lowercase();
    let mut at = match lower.find(CLOSE) {
        Some(i) if !lower[..i].contains(OPEN) => i + CLOSE.len(),
        _ => 0,
    };
    loop {
        let rest = &lower[at..];
        let lead = rest.len() - rest.trim_start().len();
        if !rest[lead..].starts_with(OPEN) {
            return &s[at..];
        }
        match rest[lead..].find(CLOSE) {
            Some(i) => at += lead + i + CLOSE.len(),
            None => return "",
        }
    }
}

/// Strip preamble/commentary, then one layer of wrapping quotes or guillemets.
pub fn unwrap_output(s: &str) -> String {
    unwrap_output_inner(s, false, None)
}

/// [`unwrap_output`] for an answer to `input`: when the speaker quoted the
/// whole dictation ("quote unquote the bus was on time" → `"The bus was on
/// time."`, or a transcript the rules already wrote that way), the
/// wrapping double quotes are the answer, not packaging, and stay.
/// Likewise a lead-in the speaker dictated ("here's a list for the party
/// cups plates ..." → "Here's a list for the party:" + list) is the
/// answer, not a label, and stays.
pub fn unwrap_output_for(s: &str, input: &str) -> String {
    let t = input.trim_start();
    let quoted = t.starts_with(['"', '\u{201c}'])
        || crate::postprocess::spoken::spoken_cleanup(t).starts_with('"');
    unwrap_output_inner(s, quoted, Some(input))
}

/// Lowercase words (letters, digits, apostrophes) of `s`, for comparing a
/// label in the answer with the start of the dictation.
fn plain_words(s: &str) -> Vec<String> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('\u{2019}', "'"))
        .collect()
}

fn unwrap_output_inner(s: &str, keep_quotes: bool, input: Option<&str>) -> String {
    let s = strip_think(s);
    let t = POSTAMBLE.replace(s.trim(), "");
    let dictated = |m: &str| {
        let label = plain_words(m);
        input.is_some_and(|i| !label.is_empty() && plain_words(i).starts_with(&label))
    };
    let t = match PREAMBLE.find(&t) {
        Some(m) if !dictated(m.as_str()) => PREAMBLE.replace(&t, "").into_owned(),
        _ => t.into_owned(),
    };
    let mut t = t.trim();
    for (open, close) in [('"', '"'), ('\u{ab}', '\u{bb}'), ('\u{201c}', '\u{201d}')] {
        if keep_quotes && open != '\u{ab}' {
            continue;
        }
        if let Some(x) = t.strip_prefix(open).and_then(|x| x.strip_suffix(close)) {
            if !x.contains(close) {
                t = x;
                break;
            }
        }
    }
    t.trim().to_string()
}

static HTML_LIST_AFTER_TEXT: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"([^\s])[ \t]*(?:\r?\n[ \t]*)*(<(?:ol|ul)>)").unwrap());
static LIST_ITEM: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^\s*(?:\d+[.)]|[-*\u{2022}])\s").unwrap());

/// D30: an HTML list after text always starts after one blank line
/// ("intro:\n \n<ol>", "intro: <ol>" → "intro:\n\n<ol>"), before
/// [`lists_to_plain`]. Prompt v4c asks for the blank line; Llama-3.3-70B
/// still wrote it on 3 lists out of 5 (benchmark § Prompt v4c).
pub fn blank_line_before_html_lists(s: &str) -> String {
    HTML_LIST_AFTER_TEXT.replace_all(s, "$1\n\n$2").into_owned()
}

/// D30: a plain list (`1.` / `-` items) right under an intro line ending in
/// ":" gets one blank line in between; whitespace-only lines become empty.
/// Other lines are untouched.
pub fn blank_line_before_lists(s: &str) -> String {
    let lines: Vec<&str> = s
        .split('\n')
        .map(|l| if l.trim().is_empty() { "" } else { l })
        .collect();
    let mut out: Vec<&str> = Vec::with_capacity(lines.len() + 1);
    for (i, l) in lines.iter().enumerate() {
        if i > 0 && LIST_ITEM.is_match(l) && lines[i - 1].trim_end().ends_with(':') {
            out.push("");
        }
        out.push(l);
    }
    out.join("\n")
}
