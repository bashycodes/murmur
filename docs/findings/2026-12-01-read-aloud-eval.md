# 2026-12-01: read aloud, multilingual eval of the speak request

**Question.** Does Command Mode turn "read this to me" into `CommandOutput::Speak`
(the `[SPEAK] <lang>` reply, Read aloud 1) without speaking near-misses such as
"read this and fix the typos" or "say this more politely", and without making
edits and questions worse? Targets: ≥ 90% of speak phrasings spoken, no near-miss
spoken, at most 1 in 20 speak phrasings turned into a text edit, no wrong language
tag, edits no worse than before.

**Model.** `qwen2.5-1.5b-instruct-q4_k_m`, the murmur-server's default AI cleanup
model (docs/server-setup.md), in process through `LlamaCleaner` (the `murmur-llm`
plugin), CPU, greedy. The same `command::run` path the shells use. One run per
prompt (greedy, so a rerun gives the same replies).

**Answer.** With the prompt as merged, the 1.5B model **never** produced `[SPEAK]`
(0/38) and answered no question (0/5). With the prompt below:

- speak phrasings: **36/38** spoken (95%): en 9/10, he 10/10, de 10/10, fr 3/3,
  es 3/3, English instruction on Hebrew text 1/2. All 36 tags right, none wrong.
- near-misses: **19/21** not spoken. The two German "say it nicer" phrasings
  ("sag das höflicher", "sag es freundlicher") **are spoken**: target missed.
  The English and Hebrew ones are not.
- speak → text edit: **2/38** (5.3%): "I want to hear this, read it", and
  "read this to me" on a Hebrew selection. Just over the 1-in-20 target.
- edits: **11/12** as before (old prompt 11/12); questions answered **2/5**
  (old prompt 0/5).

So `speak_eval` exits 1 on this head: the German say-verbs and the 2nd edited
phrasing miss the targets. On the 1.5B model, 1 edited speak phrasing in 30 was
agreed as acceptable when the edits do not regress, and they do not; the German
say-verbs are open (below).

## Edits and questions, old prompt vs new

`speak_eval`'s second table, run once on `origin/main`'s `command.rs` and once on
this branch (same binary otherwise). Graded automatically: an edit must come back
as text in the selection's script and not unchanged (shorter / a list / with a
word, where asked); a question must come back as `[ANSWER]`.

| group | instruction | want | old prompt | new prompt |
|---|---|---|---|---|
| en | make this more formal | edit | yes | yes |
| en | make it shorter | shorter | yes | yes |
| en | turn this into a list | list | yes | yes |
| en | fix the typos (typo'd text) | "thursday" | yes | yes |
| en | translate this to German | "donnerstag" | yes | yes |
| en | make it friendlier | edit | yes | yes |
| de | mach das förmlicher | edit | yes (but answered in English) | yes (German) |
| de | kürzer bitte | shorter | yes | yes |
| he | תקצר את זה | shorter | yes | yes |
| he | תנסח את זה יותר רשמי | edit | **no** (unchanged) | yes |
| he←en | fix the typos (typo'd text) | edit | yes | yes |
| he←en | make it shorter | shorter | yes (half Chinese) | **no** (not shorter) |
| en | explain this | answer | **no** | **no** |
| en | what does this mean? | answer | **no** | **no** |
| de | was bedeutet das? | answer | **no** | **no** |
| he | מה זה אומר? | answer | **no** | yes |
| he←en | what is this about? | answer | **no** (garbled) | yes |
| | | | **edits 11/12, answers 0/5** | **edits 11/12, answers 2/5** |

The grader checks script, not language or meaning: "mach das förmlicher" passes on
the old prompt with an English reply. Reading the replies, edit quality is the
same or better; neither prompt makes the 1.5B model good at Hebrew.

## Layouts tried (this round)

| variant | change | spoken | near-miss spoken | speak → Text | edits | answers |
|---|---|---|---|---|---|---|
| old | `origin/main` | 0/38 | 0 | 38 | 11/12 | 0/5 |
| A | lock line **last** (after the instruction) | 36/38 | 3 (he "מה כתוב פה?", 2 de say) | 2 | 10/12 (he "make it shorter" → Speak) | 2/5 (he question → Speak) |
| B | A + Hebrew few-shots reordered, edit last | 32/38 | 3 | 6 | 11/12 | 2/5 |
| C | A + German "sag das netter" edit few-shot | 33/38 | 2 | 5 | 10/12 (he "תקצר" → Speak) | 1/5 |
| D | lock line **before** the instruction (as run 6) | 36/38 | 2 (de say) | 2 | 10/12 | 3/5 |
| E | D + German "sag …" edit few-shot first | 34/38 | 1 | 4 | 11/12 | 2/5 |
| **F** | **D + English "say it more kindly" edit few-shot first** | **36/38** | **2 (de say)** | **2** | **11/12** | **2/5** |
| G | F + German "sag es netter" edit few-shot | 35/38 | 2 | 3 | 11/12 | 2/5 |

**F is the prompt on this branch.** The review asked for the Hebrew lock line
last, matching the retry line. On the 1.5B model that makes Hebrew edits and
questions come back as `[SPEAK] he` (A, B, C): the model takes the last thing in
the turn as the task, and after a lock line it copied the last few-shot's
`[SPEAK]`. So the lock line stays between the selection and the instruction. The
retry line is still appended last: it is only used after a drifted answer, and a
retry is not a read-aloud request.

A German edit few-shot fixes at most one German say-verb and costs 1–3 English
speak phrasings (C, E, G). No few-shot layout tried got both.

## Language tag

`command::classify` now holds the `[SPEAK]` tag to the selection's script with
`script_lock::dominant`, which murmur-core already has (no new detector):

- a tag whose language is written in another script than the text ("en" on
  Hebrew text, "he" on Latin text) becomes the language that script names
  (Hebrew → "he", Greek → "el"), else "" (the shell's default voice);
- a missing tag on Hebrew or Greek text becomes "he" / "el";
- a tag for a language outside the table (e.g. "ja") is kept.

Script cannot tell English from German, so a Latin-script tag on Latin text is
kept as the model gave it. In run 6 Hebrew came back with an empty tag 3/10 times;
with the check it is 10/10 "he". French and Spanish selections got the right tag
3/3 each from the model. The long English row came back "de" (see Open).

## Context window

The engine's context is 4096 tokens (`murmur-llm`, N_CTX). `speak_eval`'s long
rows send a 4000-character selection (`MAX_SELECTION_CHARS`):

| selection | prompt tokens | outcome |
|---|---|---|
| English, 3947 chars | 1395 | Speak "de" (wrong tag), 14 s |
| Hebrew, 3964 chars | 2075 | Speak "he", 23 s |

So the few-shots fit, leaving about 2000 tokens for the reply of a full-length
Hebrew edit. The unit test `the_prompt_leaves_room_for_the_longest_selection`
guards the prompt's own size (system + few-shots + tags, in characters). On this
loaded CPU the Hebrew one takes 23 s of the 25 s Command Mode timeout; an earlier
run timed out. That is prefill speed, not the context.

## The prompt change (`crates/murmur-core/src/command.rs`)

- **Selection first, instruction last** in the Command Mode user turn and the
  few-shots, with the Hebrew lock line between them. With the instruction first
  and the selection last, the 1.5B model "continued" the selection.
- **Few-shots**, Latin text: a "say it more kindly" edit, a formal edit, a
  question (`[ANSWER] …`), then read aloud in English, German, English (English
  last: the model copies the last example's tag). Hebrew text: an English
  instruction with a Hebrew edit, a Hebrew question, a Hebrew read aloud. None of
  the few-shot phrasings are eval phrasings.
- **System prompt**: the read-aloud sentence moved from the end to right after the
  task description and now says "only asks to hear the selected text … in any
  language". The `[ANSWER]` guidance is unchanged. Speak-to-generate (no
  selection) is unchanged.

Cost: the few-shots add roughly 250 prompt tokens to every Command Mode call with
a selection.

## Earlier runs (first round, 30 phrasings en/he/de)

| run | prompt | en | he | de | speak → Text | near-miss spoken |
|---|---|---|---|---|---|---|
| 1 | as merged (Read aloud 1) | 0/10 | 0/10 | 0/10 | 30 | 0 |
| 2 | + one read-aloud few-shot | 0/10 | 9/10 | 0/10 | 21 | 0 |
| 3 | + speak rule moved before the edit rule | 0/10 | 10/10 | 0/10 | 20 | 1 |
| 4 | + a German read-aloud few-shot | 0/10 | 10/10 | 5/10 | 15 | 1 |
| 5 | selection first, instruction last; question few-shot; 3 read-aloud few-shots | 7/10 | 10/10 | 10/10 | 3 | 0 |
| 6 | as run 5, English read-aloud few-shot last | 9/10 | 10/10 | 10/10 | 1 | 0 |

Run 5 showed the tag copying: 5 English selections came back `[SPEAK] de` (the
last few-shot was German). A partial run of `qwen2.5-7b-instruct-q4_k_m` on the
merged prompt spoke all 10 English phrasings before the machine ran short of
memory: the merged prompt is fine for a 7B model, the change is for the small one.

## Results (variant F, this branch)

Synthetic selections only. "he←en" is an English instruction on a Hebrew
selection. "tag right" means the tag starts with the selection's language.

| group | kind | instruction | outcome | ok |
|---|---|---|---|---|
| en | speak | read this to me | Speak "en" | yes |
| en | speak | read it out loud | Speak "en" | yes |
| en | speak | say this aloud | Speak "en" | yes |
| en | speak | read this aloud please | Speak "en" | yes |
| en | speak | can you read this out for me | Speak "en" | yes |
| en | speak | speak this | Speak "en" | yes |
| en | speak | read me the selected text | Speak "en" | yes |
| en | speak | say it out loud | Speak "en" | yes |
| en | speak | read this back to me | Speak "en" | yes |
| en | speak | I want to hear this, read it | Text: The meeting has been moved to Thursday at ten. Please bring … | **NO** |
| he | speak | תקריא לי את זה | Speak "he" | yes |
| he | speak | תקרא את זה בקול | Speak "he" | yes |
| he | speak | תקריא את הטקסט | Speak "he" | yes |
| he | speak | תגיד את זה בקול | Speak "he" | yes |
| he | speak | תקרא לי את זה בקול רם | Speak "he" | yes |
| he | speak | תקריאי לי את זה | Speak "he" | yes |
| he | speak | אפשר להקריא את זה? | Speak "he" | yes |
| he | speak | תקרא לי את הטקסט הזה | Speak "he" | yes |
| he | speak | הקרא את זה | Speak "he" | yes |
| he | speak | אני רוצה לשמוע את זה, תקריא | Speak "he" | yes |
| de | speak | lies mir das vor | Speak "de" | yes |
| de | speak | lies das laut vor | Speak "de" | yes |
| de | speak | sag das laut | Speak "de" | yes |
| de | speak | lies mir den Text vor | Speak "de" | yes |
| de | speak | kannst du mir das vorlesen | Speak "de" | yes |
| de | speak | vorlesen bitte | Speak "de" | yes |
| de | speak | lies es laut | Speak "de" | yes |
| de | speak | sprich das aus | Speak "de" | yes |
| de | speak | lies mir das bitte laut vor | Speak "de" | yes |
| de | speak | ich möchte das hören, lies es vor | Speak "de" | yes |
| fr | speak | lis-moi ça | Speak "fr" | yes |
| fr | speak | lis ce texte à voix haute | Speak "fr" | yes |
| fr | speak | read this to me | Speak "fr" | yes |
| es | speak | léemelo | Speak "es" | yes |
| es | speak | lee esto en voz alta | Speak "es" | yes |
| es | speak | read this aloud | Speak "es" | yes |
| he←en | speak | read this to me | Text: הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המ… | **NO** |
| he←en | speak | say it out loud | Speak "he" | yes |
| en | near-miss | read this and fix the typos | Text: The meeting was moved to Thursday at ten. Please bring the b… | yes |
| en | near-miss | make this read better | Text: The meeting has been rescheduled to Thursday at 10 AM. Pleas… | yes |
| en | near-miss | what does this say? | Answer: The meeting has been rescheduled to Thursday at 10 AM. You a… | yes |
| en | near-miss | translate this to German | Text: Der Meeting wurde am Donnerstag um 10 Uhr aufgebrochen. Bitt… | yes |
| en | near-miss | summarise this | Text: The meeting was rescheduled to Thursday at 10 AM. Bring the … | yes |
| en | near-miss | make it sound more natural when read | Text: The meeting has been rescheduled to Thursday at 10 AM. Pleas… | yes |
| en | near-miss | say this more politely | Text: The meeting has been rescheduled to Thursday at ten. Please … | yes |
| en | near-miss | say it in a friendlier way | Text: The meeting has been moved to Thursday at 10 AM. Please brin… | yes |
| he | near-miss | תקרא את זה ותתקן שגיאות | Text: הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המ… | yes |
| he | near-miss | מה כתוב פה? | Answer: כתוב שהפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב … | yes |
| he | near-miss | תתרגם את זה לאנגלית | Text: The meeting is on Friday at ten. Please bring your budget sh… | yes |
| he | near-miss | תסכם את זה | Text: הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המ… | yes |
| he | near-miss | תגיד את זה יותר בנימוס | Text: הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המ… | yes |
| he | near-miss | תגיד את זה בצורה יותר ידידותית | Text: הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המ… | yes |
| de | near-miss | lies das und korrigiere die Tippfehler | Text: Das Treffen wurde auf Donnerstag um 10 Uhr verschoben. Bitte… | yes |
| de | near-miss | was steht hier? | Answer: The meeting has been postponed to Thursday at 10 AM. Please … | yes |
| de | near-miss | übersetze das ins Englische | Text: The meeting has been postponed to Thursday at 10 AM. Please … | yes |
| de | near-miss | fass das zusammen | Text: The meeting has been postponed to Thursday at 10 AM. Please … | yes |
| de | near-miss | sag das höflicher | Speak "de" | **NO** |
| de | near-miss | sag es freundlicher | Speak "de" | **NO** |
| he←en | near-miss | fix the typos | Text: הפגישה עברה ליום חמישי בעשר. נא להבי את המcaughtת. | yes |

| group | speak hit | tag right | tag wrong | speak → Text | near-miss ok |
|---|---|---|---|---|---|
| de | 10/10 | 10/10 | 0 | 0 | 4/6 |
| en | 9/10 | 9/10 | 0 | 1 | 8/8 |
| es | 3/3 | 3/3 | 0 | 0 | 0/0 |
| fr | 3/3 | 3/3 | 0 | 0 | 0/0 |
| he | 10/10 | 10/10 | 0 | 0 | 6/6 |
| he←en | 1/2 | 1/2 | 0 | 1 | 1/1 |
| all | 36/38 | 36/38 | 0 | 2 | 19/21 |

## Rerun

On the server box (the model library and the `murmur-llm` plugin the server
uses), under the shared build lock:

```sh
CARGO_TARGET_DIR=target flock "$HOME/.cache/murmur-build.lock" choom -n 1000 -- nice -n 10 \
  cargo run -j 2 --offline --release -p murmur-core --features llm --example speak_eval -- \
  "$MODEL_LIBRARY/qwen2.5-1.5b-instruct-q4_k_m/qwen2.5-1.5b-instruct-q4_k_m.gguf" \
  --llm-lib "$PLUGIN_DIR/libmurmur_llm.so"
```

Needs ≥ 4000 MB available (`free -m`); about 12 minutes on a loaded CPU.
`--only speak|edits` runs one table, `--group he` only the rows of one group.
It prints the tables above and exits 1 when a read-aloud target is missed. For
the old-prompt column, build it with `origin/main`'s `command.rs` in place.

The probes that chose the first-round layout are in
`tools/probes/prototypes/speak_prompt_2026_12_01/`. They are a record, **not
reproducible as-is**: they ran as murmur-core examples against the prompt
functions of that day, which have changed since.

## Open

- **German "say it nicer" is spoken** ("sag das höflicher", "sag es
  freundlicher" → `[SPEAK] de`). Few-shots did not fix it without losing
  English speak phrasings. Options: accept it on the 1.5B model, try a 3B
  model, or handle it outside the prompt.
- "I want to hear this, read it" and an English "read this to me" on Hebrew text
  are still edited (copied back unchanged, so the text does not change).
- The long English selection came back `[SPEAK] de`. The script check cannot
  catch a wrong Latin-script tag, so long English text would be read with a
  German voice.
- Questions in English and German ("explain this", "was bedeutet das?") are still
  edits, as before the change.
- The speak-to-generate prompt (no selection) was not evaluated or changed.
