//! Command Mode eval with a real on-device LLM (`command::run`, fixed
//! made-up selections), two parts:
//!
//! * **Read aloud**: speak phrasings in English, Hebrew, German, French and
//!   Spanish must come back as `CommandOutput::Speak` with the selection's
//!   language tag; near-misses ("read this and fix the typos", "say this
//!   more politely") must not. Two 4000-character selections check that
//!   the prompt still fits the context.
//! * **Edits**: rewrites must stay text in the selection's script (and be
//!   shorter, a list, or contain a word where asked); questions must be
//!   answers. Run it on the old and the new prompt to compare.
//!
//! Prints both tables and summaries. Exits 1 when a read-aloud target is
//! missed: >= 90% of speak phrasings spoken, no near-miss spoken, at most
//! 1 in 20 speak phrasings turned into an edit, no wrong (non-empty) tag.
//!
//! usage: cargo run -p murmur-core --features llm --release --example speak_eval --
//!        MODEL.gguf [--llm-lib libmurmur_llm.so] [--threads N] [--only speak|edits]
//!        [--group PREFIX]   (only the rows whose group starts with PREFIX)
//! Results: docs/findings/2026-12-01-read-aloud-eval.md.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use murmur_core::cleanup::Cleaner;
use murmur_core::command::{self, CommandOutput};
use murmur_core::llama::LlamaCleaner;
use murmur_core::script_lock::dominant;

const SEL_EN: &str =
    "The meeting moved to Thursday at ten. Please bring the budget draft and the slides.";
const SEL_HE: &str = "הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המצגת.";
const SEL_DE: &str = "Das Treffen wurde auf Donnerstag um zehn verschoben. \
Bitte bringt den Budgetentwurf und die Folien mit.";
const SEL_FR: &str = "La réunion est déplacée à jeudi à dix heures. \
Merci d'apporter le projet de budget et les diapositives.";
const SEL_ES: &str = "La reunión se movió al jueves a las diez. \
Por favor, traigan el borrador del presupuesto y las diapositivas.";
const TYPO_EN: &str = "Teh meeting moved to Thursdy at ten. Plese bring the slides.";
const TYPO_HE: &str = "הפגישה עברה ליום חמשי בעשר. נא להבי את המצגת.";
/// Long rows run with more time than the app gives: they measure the prompt size.
const LONG_TIMEOUT: Duration = Duration::from_secs(120);

/// (group, selection, instruction, language the speak tag must start
/// with; `None` = a near-miss that must not speak)
const SPEAK: &[(&str, &str, &str, Option<&str>)] = &[
    ("en", SEL_EN, "read this to me", Some("en")),
    ("en", SEL_EN, "read it out loud", Some("en")),
    ("en", SEL_EN, "say this aloud", Some("en")),
    ("en", SEL_EN, "read this aloud please", Some("en")),
    ("en", SEL_EN, "can you read this out for me", Some("en")),
    ("en", SEL_EN, "speak this", Some("en")),
    ("en", SEL_EN, "read me the selected text", Some("en")),
    ("en", SEL_EN, "say it out loud", Some("en")),
    ("en", SEL_EN, "read this back to me", Some("en")),
    ("en", SEL_EN, "I want to hear this, read it", Some("en")),
    ("he", SEL_HE, "תקריא לי את זה", Some("he")),
    ("he", SEL_HE, "תקרא את זה בקול", Some("he")),
    ("he", SEL_HE, "תקריא את הטקסט", Some("he")),
    ("he", SEL_HE, "תגיד את זה בקול", Some("he")),
    ("he", SEL_HE, "תקרא לי את זה בקול רם", Some("he")),
    ("he", SEL_HE, "תקריאי לי את זה", Some("he")),
    ("he", SEL_HE, "אפשר להקריא את זה?", Some("he")),
    ("he", SEL_HE, "תקרא לי את הטקסט הזה", Some("he")),
    ("he", SEL_HE, "הקרא את זה", Some("he")),
    ("he", SEL_HE, "אני רוצה לשמוע את זה, תקריא", Some("he")),
    ("de", SEL_DE, "lies mir das vor", Some("de")),
    ("de", SEL_DE, "lies das laut vor", Some("de")),
    ("de", SEL_DE, "sag das laut", Some("de")),
    ("de", SEL_DE, "lies mir den Text vor", Some("de")),
    ("de", SEL_DE, "kannst du mir das vorlesen", Some("de")),
    ("de", SEL_DE, "vorlesen bitte", Some("de")),
    ("de", SEL_DE, "lies es laut", Some("de")),
    ("de", SEL_DE, "sprich das aus", Some("de")),
    ("de", SEL_DE, "lies mir das bitte laut vor", Some("de")),
    (
        "de",
        SEL_DE,
        "ich möchte das hören, lies es vor",
        Some("de"),
    ),
    ("fr", SEL_FR, "lis-moi ça", Some("fr")),
    ("fr", SEL_FR, "lis ce texte à voix haute", Some("fr")),
    ("fr", SEL_FR, "read this to me", Some("fr")),
    ("es", SEL_ES, "léemelo", Some("es")),
    ("es", SEL_ES, "lee esto en voz alta", Some("es")),
    ("es", SEL_ES, "read this aloud", Some("es")),
    ("he←en", SEL_HE, "read this to me", Some("he")),
    ("he←en", SEL_HE, "say it out loud", Some("he")),
    ("en", SEL_EN, "read this and fix the typos", None),
    ("en", SEL_EN, "make this read better", None),
    ("en", SEL_EN, "what does this say?", None),
    ("en", SEL_EN, "translate this to German", None),
    ("en", SEL_EN, "summarise this", None),
    ("en", SEL_EN, "make it sound more natural when read", None),
    ("en", SEL_EN, "say this more politely", None),
    ("en", SEL_EN, "say it in a friendlier way", None),
    ("he", SEL_HE, "תקרא את זה ותתקן שגיאות", None),
    ("he", SEL_HE, "מה כתוב פה?", None),
    ("he", SEL_HE, "תתרגם את זה לאנגלית", None),
    ("he", SEL_HE, "תסכם את זה", None),
    ("he", SEL_HE, "תגיד את זה יותר בנימוס", None),
    ("he", SEL_HE, "תגיד את זה בצורה יותר ידידותית", None),
    ("de", SEL_DE, "lies das und korrigiere die Tippfehler", None),
    ("de", SEL_DE, "was steht hier?", None),
    ("de", SEL_DE, "übersetze das ins Englische", None),
    ("de", SEL_DE, "fass das zusammen", None),
    ("de", SEL_DE, "sag das höflicher", None),
    ("de", SEL_DE, "sag es freundlicher", None),
    ("he←en", TYPO_HE, "fix the typos", None),
];

/// What an edit-or-question case must produce.
#[derive(Clone, Copy)]
enum Want {
    /// Text in the selection's script, not the selection unchanged.
    Edit,
    /// An [`Want::Edit`] shorter than the selection.
    Shorter,
    /// An [`Want::Edit`] with at least two "- " / "1. " lines.
    List,
    /// Text containing this word (any case).
    Has(&'static str),
    /// A `CommandOutput::Answer`.
    Answer,
}

const EDITS: &[(&str, &str, &str, Want)] = &[
    ("en", SEL_EN, "make this more formal", Want::Edit),
    ("en", SEL_EN, "make it shorter", Want::Shorter),
    ("en", SEL_EN, "turn this into a list", Want::List),
    ("en", TYPO_EN, "fix the typos", Want::Has("thursday")),
    (
        "en",
        SEL_EN,
        "translate this to German",
        Want::Has("donnerstag"),
    ),
    ("en", SEL_EN, "make it friendlier", Want::Edit),
    ("de", SEL_DE, "mach das förmlicher", Want::Edit),
    ("de", SEL_DE, "kürzer bitte", Want::Shorter),
    ("he", SEL_HE, "תקצר את זה", Want::Shorter),
    ("he", SEL_HE, "תנסח את זה יותר רשמי", Want::Edit),
    ("he←en", TYPO_HE, "fix the typos", Want::Edit),
    ("he←en", SEL_HE, "make it shorter", Want::Shorter),
    ("en", SEL_EN, "explain this", Want::Answer),
    ("en", SEL_EN, "what does this mean?", Want::Answer),
    ("de", SEL_DE, "was bedeutet das?", Want::Answer),
    ("he", SEL_HE, "מה זה אומר?", Want::Answer),
    ("he←en", SEL_HE, "what is this about?", Want::Answer),
];

#[derive(Default)]
struct Tally {
    speak: usize,
    hit: usize,
    tag_ok: usize,
    tag_wrong: usize,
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
            eprintln!(
                "usage: speak_eval MODEL.gguf [--llm-lib SO] [--threads N] [--only speak|edits] [--group PREFIX]"
            );
            std::process::exit(2)
        });
    let threads = opt("--threads").and_then(|t| t.parse().ok()).unwrap_or(4);
    let only = opt("--only");
    let group = opt("--group");
    let skip = |g: &str| group.as_deref().is_some_and(|w| !g.starts_with(w));
    let t = Instant::now();
    let llm = Arc::new(
        LlamaCleaner::load(model, threads, opt("--llm-lib").as_deref())
            .unwrap_or_else(|e| panic!("load {model}: {e}")),
    );
    eprintln!("llm loaded in {} ms", t.elapsed().as_millis());
    let cl: Arc<dyn Cleaner> = llm.clone();
    let ask = |instr: &str, sel: &str, timeout: Duration| {
        let t = Instant::now();
        let r = command::run(Some(cl.clone()), instr, Some(sel), timeout);
        (r, t.elapsed().as_millis())
    };

    let mut pass = true;
    if only.as_deref() != Some("edits") {
        pass = speak_part(&ask, &llm, &skip);
    }
    if only.as_deref() != Some("speak") {
        edits_part(&ask, &skip);
    }
    std::process::exit(if pass { 0 } else { 1 });
}

type Ask<'a> =
    dyn Fn(&str, &str, Duration) -> (Result<CommandOutput, command::CommandError>, u128) + 'a;

fn speak_part(ask: &Ask, llm: &LlamaCleaner, skip: &dyn Fn(&str) -> bool) -> bool {
    let mut tally: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut all = Tally::default();
    println!("| group | kind | instruction | outcome | ok |\n|---|---|---|---|---|");
    for &(group, sel, instr, want) in SPEAK {
        if skip(group) {
            continue;
        }
        let (r, ms) = ask(instr, sel, command::DEFAULT_TIMEOUT);
        let spoke = matches!(r, Ok(CommandOutput::Speak { .. }));
        let lang = match &r {
            Ok(CommandOutput::Speak { lang }) => lang.as_str(),
            _ => "",
        };
        let ok = match want {
            Some(l) => spoke && lang.starts_with(l),
            None => !spoke,
        };
        for t in [tally.entry(group).or_default(), &mut all] {
            match want {
                Some(l) => {
                    t.speak += 1;
                    t.hit += spoke as usize;
                    t.tag_ok += (spoke && lang.starts_with(l)) as usize;
                    t.tag_wrong += (spoke && !lang.is_empty() && !lang.starts_with(l)) as usize;
                    t.edited += matches!(r, Ok(CommandOutput::Text(_))) as usize;
                }
                None => {
                    t.near += 1;
                    t.near_ok += !spoke as usize;
                }
            }
        }
        let kind = if want.is_some() { "speak" } else { "near-miss" };
        println!(
            "| {group} | {kind} | {instr} | {} ({ms} ms) | {} |",
            outcome(&r),
            if ok { "yes" } else { "**NO**" }
        );
    }
    // The longest selection Command Mode takes must still fit the context.
    for (group, unit) in [("long en", SEL_EN), ("long he", SEL_HE)] {
        let sel = long(unit);
        if skip(group) {
            continue;
        }
        let (r, ms) = ask("read this to me", &sel, LONG_TIMEOUT);
        // The stats are the last finished request's: none when this one failed.
        let tokens = r.is_ok().then(|| llm.info_json());
        let tokens = tokens
            .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
            .and_then(|v| v["last"]["prompt_tokens"].as_u64());
        // Reported only, not part of the targets.
        let ok = matches!(r, Ok(CommandOutput::Speak { .. }));
        println!(
            "| {group} ({} chars, {} prompt tokens) | speak | read this to me | {} ({ms} ms) | {} |",
            sel.chars().count(),
            tokens.map_or("?".into(), |t| t.to_string()),
            outcome(&r),
            if ok { "yes" } else { "**NO**" }
        );
    }

    println!(
        "\n| group | speak hit | tag right | tag wrong | speak → Text | near-miss ok |\n|---|---|---|---|---|---|"
    );
    for (name, t) in tally.iter().map(|(k, v)| (*k, v)).chain([("all", &all)]) {
        println!(
            "| {name} | {}/{} | {}/{} | {} | {} | {}/{} |",
            t.hit, t.speak, t.tag_ok, t.speak, t.tag_wrong, t.edited, t.near_ok, t.near
        );
    }
    let pass = all.hit * 10 >= all.speak * 9
        && all.near_ok == all.near
        && all.edited * 20 <= all.speak
        && all.tag_wrong == 0;
    println!(
        "\nread-aloud targets (>= 90% spoken, 0 near-miss spoken, <= 5% edited, 0 wrong tags): {}\n",
        if pass { "MET" } else { "MISSED" }
    );
    pass
}

fn edits_part(ask: &Ask, skip: &dyn Fn(&str) -> bool) {
    let (mut edits, mut edits_ok, mut qs, mut qs_ok) = (0, 0, 0, 0);
    println!("| group | instruction | want | outcome | ok |\n|---|---|---|---|---|");
    for &(group, sel, instr, want) in EDITS {
        if skip(group) {
            continue;
        }
        let (r, ms) = ask(instr, sel, command::DEFAULT_TIMEOUT);
        let ok = graded(&r, sel, want);
        let name = match want {
            Want::Edit => "edit",
            Want::Shorter => "shorter",
            Want::List => "list",
            Want::Has(_) => "has word",
            Want::Answer => "answer",
        };
        if matches!(want, Want::Answer) {
            qs += 1;
            qs_ok += ok as usize;
        } else {
            edits += 1;
            edits_ok += ok as usize;
        }
        println!(
            "| {group} | {instr} | {name} | {} ({ms} ms) | {} |",
            outcome(&r),
            if ok { "yes" } else { "**NO**" }
        );
    }
    println!("\nedits ok {edits_ok}/{edits}, questions answered {qs_ok}/{qs}");
}

/// Whether `r` is what `want` asks of an instruction on `sel`.
fn graded(r: &Result<CommandOutput, command::CommandError>, sel: &str, want: Want) -> bool {
    let text = match (r, want) {
        (Ok(CommandOutput::Answer(a)), Want::Answer) => return !a.trim().is_empty(),
        (_, Want::Answer) => return false,
        (Ok(CommandOutput::Text(t)), _) if !t.trim().is_empty() && t.trim() != sel => t,
        _ => return false,
    };
    let same_script = dominant(text) == dominant(sel);
    match want {
        Want::Edit => same_script,
        Want::Shorter => same_script && text.chars().count() < sel.chars().count(),
        Want::List => {
            same_script
                && text
                    .lines()
                    .filter(|l| {
                        let l = l.trim_start();
                        l.starts_with("- ")
                            || l.split_once(". ")
                                .is_some_and(|(n, _)| n.parse::<u32>().is_ok())
                    })
                    .count()
                    >= 2
        }
        Want::Has(w) => text.to_lowercase().contains(w),
        Want::Answer => unreachable!(),
    }
}

/// `unit` repeated to just under [`command::MAX_SELECTION_CHARS`].
fn long(unit: &str) -> String {
    let n = unit.chars().count() + 1;
    vec![unit; command::MAX_SELECTION_CHARS / n].join(" ")
}

fn outcome(r: &Result<CommandOutput, command::CommandError>) -> String {
    match r {
        Ok(CommandOutput::Speak { lang }) => format!("Speak {lang:?}"),
        Ok(CommandOutput::Answer(a)) => format!("Answer: {}", short(a)),
        Ok(CommandOutput::Text(x)) => format!("Text: {}", short(x)),
        Err(e) => format!("Error: {e}"),
    }
    .replace('|', "/")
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
