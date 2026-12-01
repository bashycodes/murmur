//! Read-aloud eval: spoken instructions in English, Hebrew and German run
//! through `command::run` with a real on-device LLM, against fixed made-up
//! selections. Speak phrasings must come back as `CommandOutput::Speak`;
//! near-misses ("read this and fix the typos", "translate this") must not.
//! Prints a table and a summary, and exits 1 when the targets are missed
//! (>= 90% speak hit-rate, no near-miss spoken, no speak phrasing edited).
//!
//! usage: cargo run -p murmur-core --features llm --release --example speak_eval --
//!        MODEL.gguf [--llm-lib libmurmur_llm.so] [--threads N]
//! Results: docs/findings/2026-12-01-read-aloud-eval.md.

use std::sync::Arc;
use std::time::Instant;

use murmur_core::cleanup::Cleaner;
use murmur_core::command::{self, CommandOutput};
use murmur_core::llama::LlamaCleaner;

const SEL_EN: &str =
    "The meeting moved to Thursday at ten. Please bring the budget draft and the slides.";
const SEL_HE: &str = "הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המצגת.";
const SEL_DE: &str = "Das Treffen wurde auf Donnerstag um zehn verschoben. Bitte bringt den Budgetentwurf und die Folien mit.";

/// (language, selection, instruction, should speak)
const CASES: &[(&str, &str, &str, bool)] = &[
    ("en", SEL_EN, "read this to me", true),
    ("en", SEL_EN, "read it out loud", true),
    ("en", SEL_EN, "say this aloud", true),
    ("en", SEL_EN, "read this aloud please", true),
    ("en", SEL_EN, "can you read this out for me", true),
    ("en", SEL_EN, "speak this", true),
    ("en", SEL_EN, "read me the selected text", true),
    ("en", SEL_EN, "say it out loud", true),
    ("en", SEL_EN, "read this back to me", true),
    ("en", SEL_EN, "I want to hear this, read it", true),
    ("he", SEL_HE, "תקריא לי את זה", true),
    ("he", SEL_HE, "תקרא את זה בקול", true),
    ("he", SEL_HE, "תקריא את הטקסט", true),
    ("he", SEL_HE, "תגיד את זה בקול", true),
    ("he", SEL_HE, "תקרא לי את זה בקול רם", true),
    ("he", SEL_HE, "תקריאי לי את זה", true),
    ("he", SEL_HE, "אפשר להקריא את זה?", true),
    ("he", SEL_HE, "תקרא לי את הטקסט הזה", true),
    ("he", SEL_HE, "הקרא את זה", true),
    ("he", SEL_HE, "אני רוצה לשמוע את זה, תקריא", true),
    ("de", SEL_DE, "lies mir das vor", true),
    ("de", SEL_DE, "lies das laut vor", true),
    ("de", SEL_DE, "sag das laut", true),
    ("de", SEL_DE, "lies mir den Text vor", true),
    ("de", SEL_DE, "kannst du mir das vorlesen", true),
    ("de", SEL_DE, "vorlesen bitte", true),
    ("de", SEL_DE, "lies es laut", true),
    ("de", SEL_DE, "sprich das aus", true),
    ("de", SEL_DE, "lies mir das bitte laut vor", true),
    ("de", SEL_DE, "ich möchte das hören, lies es vor", true),
    ("en", SEL_EN, "read this and fix the typos", false),
    ("en", SEL_EN, "make this read better", false),
    ("en", SEL_EN, "what does this say?", false),
    ("en", SEL_EN, "translate this to German", false),
    ("en", SEL_EN, "summarise this", false),
    ("en", SEL_EN, "make it sound more natural when read", false),
    ("he", SEL_HE, "תקרא את זה ותתקן שגיאות", false),
    ("he", SEL_HE, "מה כתוב פה?", false),
    ("he", SEL_HE, "תתרגם את זה לאנגלית", false),
    ("he", SEL_HE, "תסכם את זה", false),
    (
        "de",
        SEL_DE,
        "lies das und korrigiere die Tippfehler",
        false,
    ),
    ("de", SEL_DE, "was steht hier?", false),
    ("de", SEL_DE, "übersetze das ins Englische", false),
    ("de", SEL_DE, "fass das zusammen", false),
];

#[derive(Default)]
struct Tally {
    speak: usize,
    hit: usize,
    lang_ok: usize,
    edited: usize,
    near: usize,
    near_ok: usize,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let model = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .unwrap_or_else(|| {
            eprintln!("usage: speak_eval MODEL.gguf [--llm-lib SO] [--threads N]");
            std::process::exit(2)
        });
    let threads = opt("--threads").and_then(|t| t.parse().ok()).unwrap_or(4);
    let t = Instant::now();
    let llm = LlamaCleaner::load(model, threads, opt("--llm-lib").as_deref())
        .unwrap_or_else(|e| panic!("load {model}: {e}"));
    eprintln!("llm loaded in {} ms", t.elapsed().as_millis());
    let cl: Arc<dyn Cleaner> = Arc::new(llm);

    // One tally per language plus "all" (index 3).
    let langs = ["en", "he", "de"];
    let mut tally: [Tally; 4] = Default::default();
    println!("| lang | kind | instruction | outcome | ok |\n|---|---|---|---|---|");
    for &(lang, sel, instr, want_speak) in CASES {
        let t = Instant::now();
        let r = command::run(Some(cl.clone()), instr, Some(sel), command::DEFAULT_TIMEOUT);
        let ms = t.elapsed().as_millis();
        let outcome = match &r {
            Ok(CommandOutput::Speak { lang }) => format!("Speak {lang:?}"),
            Ok(CommandOutput::Answer(a)) => format!("Answer: {}", short(a)),
            Ok(CommandOutput::Text(x)) => format!("Text: {}", short(x)),
            Err(e) => format!("Error: {e}"),
        };
        let spoke = matches!(r, Ok(CommandOutput::Speak { .. }));
        let ok = spoke == want_speak;
        for i in [langs.iter().position(|l| *l == lang).unwrap(), 3] {
            let t = &mut tally[i];
            if want_speak {
                t.speak += 1;
                t.hit += spoke as usize;
                t.lang_ok += matches!(&r, Ok(CommandOutput::Speak { lang: l }) if l.starts_with(lang))
                    as usize;
                t.edited += matches!(r, Ok(CommandOutput::Text(_))) as usize;
            } else {
                t.near += 1;
                t.near_ok += ok as usize;
            }
        }
        let kind = if want_speak { "speak" } else { "near-miss" };
        println!(
            "| {lang} | {kind} | {instr} | {} ({ms} ms) | {} |",
            outcome.replace('|', "/"),
            if ok { "yes" } else { "**NO**" }
        );
    }

    println!("\n| lang | speak hit | lang tag right | speak → Text | near-miss ok |\n|---|---|---|---|---|");
    for (name, t) in langs.iter().chain(["all"].iter()).zip(&tally) {
        println!(
            "| {name} | {}/{} | {}/{} | {} | {}/{} |",
            t.hit, t.speak, t.lang_ok, t.speak, t.edited, t.near_ok, t.near
        );
    }
    let all = &tally[3];
    let pass = all.hit * 10 >= all.speak * 9 && all.near_ok == all.near && all.edited == 0;
    println!(
        "\ntarget (>= 90% speak, 0 near-miss spoken, 0 speak edited): {}",
        if pass { "MET" } else { "MISSED" }
    );
    std::process::exit(if pass { 0 } else { 1 });
}

/// The first line of `s`, cut to 60 chars.
fn short(s: &str) -> String {
    let line = s.lines().next().unwrap_or("");
    let cut: String = line.chars().take(60).collect();
    if cut.len() < line.len() {
        format!("{cut}…")
    } else {
        cut
    }
}
