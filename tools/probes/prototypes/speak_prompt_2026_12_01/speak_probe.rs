// Probe (2026-12-01): few-shot / turn-order variants for the read-aloud
// marker on Qwen2.5-1.5B, one model load for all variants. Written against
// the prompt before the change it informed (instruction first, then the
// selection; `swap` reorders it), so it no longer reproduces as is. Ran as
// a murmur-core example (`--features llm`). Variant D, reordered by
// speak_probe_tags.rs (variant H), became the prompt in
// crates/murmur-core/src/command.rs; the eval tool is the
// murmur-core `speak_eval` example. Results:
// docs/findings/2026-12-01-read-aloud-eval.md.
use std::time::{Duration, Instant};

use murmur_core::cleanup::Cleaner;
use murmur_core::command::build_prompt;
use murmur_core::llama::LlamaCleaner;

const SEL_EN: &str = "The meeting moved to Thursday at ten. Please bring the budget draft and the slides.";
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
    ("de", SEL_DE, "lies das und korrigiere die Tippfehler", false),
    ("de", SEL_DE, "was steht hier?", false),
    ("de", SEL_DE, "übersetze das ins Englische", false),
    ("de", SEL_DE, "fass das zusammen", false),
];

fn swap(u: &str) -> String {
    let end = u.find("</instruction>").unwrap() + "</instruction>".len();
    let (ins, rest) = u.split_at(end);
    format!("{}\n{}", rest.trim_start_matches('\n'), ins)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let cl = LlamaCleaner::load(&a[0], 4, Some(&a[1])).unwrap();
    let ex = |i: &str, sel: &str, r: &str| (format!("<instruction>{i}</instruction>\n<selected_text>\n{sel}\n</selected_text>"), r.to_string());
    for v in ["D", "E"] {
        let (mut hit, mut near_bad, mut tot) = (0, 0, 0);
        for &(lang, sel, i, want) in CASES {
            let mut p = build_prompt(i, Some(sel));
            let rw = p.examples[0].clone();
            let lock = if lang == "he" { format!("\n{}", p.user.lines().last().unwrap()) } else { String::new() };
            let exl = |i: &str, sel: &str, r: &str| { let mut e = ex(i, sel, r); e.0.push_str(&lock); e };
            p.examples = if lang == "he" {
                let mut v2 = vec![rw, exl("על מה זה?", "המשלוח שלך יוצא ביום שני.", "[ANSWER] כתוב שהמשלוח שלך יישלח ביום שני."), exl("תקריא בקול את הטקסט", "נתראה בצהריים ליד התחנה.", "[SPEAK] he")];
                if v == "E" { v2.push(exl("תקריא לי בבקשה", "הארוחה מוכנה בשמונה.", "[SPEAK] he")); }
                v2
            } else {
                vec![rw,
                    ex("what is this about?", "Your order ships on Monday.", "[ANSWER] It says your order will be shipped on Monday."),
                    ex("say this out loud", "Your order ships on Monday.", "[SPEAK] en"),
                    ex("read it to me", "See you at noon by the station.", "[SPEAK] en"),
                    ex("lies diesen Satz laut", "Wir sehen uns mittags am Bahnhof.", "[SPEAK] de")]
            };
            p.user = swap(&p.user);
            for e in &mut p.examples { e.0 = swap(&e.0); }
            let r = cl.clean(&p, Instant::now() + Duration::from_secs(25)).unwrap_or_else(|e| format!("ERR {e}"));
            let spoke = r.to_lowercase().contains("[speak");
            if want { tot += 1; hit += spoke as i32; } else if spoke { near_bad += 1; }
            if spoke != want { println!("{v} MISS {lang} {i} -> {}", r.lines().next().unwrap_or("").chars().take(50).collect::<String>()); }
        }
        println!("== {v}: speak {hit}/{tot}, near-miss spoken {near_bad}");
    }
}
