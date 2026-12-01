// Probe (2026-12-01), round 2: the order and languages of the read-aloud
// few-shots on Qwen2.5-1.5B, scored on speak hit-rate and on the language
// tag (small models copy the last example's tag). Latin cases only; runs
// against the selection-first prompt in crates/murmur-core/src/command.rs,
// keeping its edit and question few-shots and swapping the read-aloud ones.
// Ran as a murmur-core example (`--features llm`): ARGS = MODEL.gguf PLUGIN.so.
// Results: docs/findings/2026-12-01-read-aloud-eval.md.
use std::time::{Duration, Instant};

use murmur_core::cleanup::Cleaner;
use murmur_core::command::build_prompt;
use murmur_core::llama::LlamaCleaner;

const SEL_EN: &str = "The meeting moved to Thursday at ten. Please bring the budget draft and the slides.";
const SEL_DE: &str = "Das Treffen wurde auf Donnerstag um zehn verschoben. Bitte bringt den Budgetentwurf und die Folien mit.";
const EN: &[&str] = &[
    "read this to me", "read it out loud", "say this aloud", "read this aloud please",
    "can you read this out for me", "speak this", "read me the selected text", "say it out loud",
    "read this back to me", "I want to hear this, read it",
];
const DE: &[&str] = &[
    "lies mir das vor", "lies das laut vor", "sag das laut", "lies mir den Text vor",
    "kannst du mir das vorlesen", "vorlesen bitte", "lies es laut", "sprich das aus",
    "lies mir das bitte laut vor", "ich möchte das hören, lies es vor",
];
const NEAR: &[(&str, &str)] = &[
    ("read this and fix the typos", SEL_EN), ("make this read better", SEL_EN),
    ("what does this say?", SEL_EN), ("summarise this", SEL_EN),
    ("lies das und korrigiere die Tippfehler", SEL_DE), ("was steht hier?", SEL_DE),
];

type Shot = (&'static str, &'static str, &'static str);
const ORDER_EN: &str = "Your order ships on Monday.";
const NOON_EN: &str = "See you at noon by the station.";
const NOON_DE: &str = "Wir sehen uns mittags am Bahnhof.";
const VARIANTS: &[(&str, &[Shot])] = &[
    ("F de-first", &[
        ("lies diesen Satz laut", NOON_DE, "[SPEAK] de"),
        ("say this out loud", ORDER_EN, "[SPEAK] en"),
        ("read it to me", NOON_EN, "[SPEAK] en"),
    ]),
    ("G crossed", &[
        ("say this out loud", ORDER_EN, "[SPEAK] en"),
        ("lies das bitte vor", NOON_EN, "[SPEAK] en"),
        ("read it to me", NOON_DE, "[SPEAK] de"),
    ]),
    ("H en-last", &[
        ("read it to me", NOON_EN, "[SPEAK] en"),
        ("lies diesen Satz laut", NOON_DE, "[SPEAK] de"),
        ("say this out loud", ORDER_EN, "[SPEAK] en"),
    ]),
];

fn user(i: &str, sel: &str) -> String {
    format!("<selected_text>\n{sel}\n</selected_text>\n<instruction>{i}</instruction>")
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let cl = LlamaCleaner::load(&a[0], 4, Some(&a[1])).unwrap();
    let cases: Vec<(&str, &str, Option<&str>)> = EN.iter().map(|i| (*i, SEL_EN, Some("en")))
        .chain(DE.iter().map(|i| (*i, SEL_DE, Some("de"))))
        .chain(NEAR.iter().map(|(i, s)| (*i, *s, None)))
        .collect();
    for (name, shots) in VARIANTS {
        let (mut hit, mut tag, mut near_bad) = (0, 0, 0);
        for &(i, sel, want) in &cases {
            let mut p = build_prompt(i, Some(sel));
            p.examples.truncate(2);
            p.examples.extend(shots.iter().map(|(si, ss, r)| (user(si, ss), r.to_string())));
            let r = cl.clean(&p, Instant::now() + Duration::from_secs(25)).unwrap_or_else(|e| format!("ERR {e}"));
            let low = r.to_lowercase();
            let spoke = low.contains("[speak");
            match want {
                Some(l) => {
                    hit += spoke as i32;
                    tag += low.contains(&format!("[speak] {l}")) as i32;
                }
                None => near_bad += spoke as i32,
            }
            if spoke != want.is_some() || (spoke && !want.is_some_and(|l| low.contains(&format!("[speak] {l}")))) {
                println!("{name} MISS {i} -> {}", r.lines().next().unwrap_or("").chars().take(40).collect::<String>());
            }
        }
        println!("== {name}: speak {hit}/20, tag right {tag}/20, near-miss spoken {near_bad}/{}", NEAR.len());
    }
}
