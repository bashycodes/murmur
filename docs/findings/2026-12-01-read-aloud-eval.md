# 2026-12-01: read aloud, multilingual eval of the speak request

**Question.** Does Command Mode turn "read this to me" into `CommandOutput::Speak`
(the `[SPEAK] <lang>` reply, Read aloud 1) in English, Hebrew and German, without
speaking near-misses such as "read this and fix the typos"? Target: ≥ 90% of speak
phrasings spoken, no near-miss spoken, no speak phrasing turned into a text edit.

**Model.** `qwen2.5-1.5b-instruct-q4_k_m`, the murmur-server's default AI cleanup
model (docs/server-setup.md), in process through `LlamaCleaner` (the `murmur-llm`
plugin), CPU, greedy. The same `command::run` path the shells use.

**Answer.** With the prompt as merged, the 1.5B model **never** produced `[SPEAK]`:
0/30. It copied the selection back as an "edit" for every speak phrasing, and it
also edited the text for "what does this say?" instead of answering it. After the
prompt change below it speaks **29/30** (97%), speaks **no near-miss (14/14)**, and
turns **one** speak phrasing into a text edit ("I want to hear this, read it"). So
the hit-rate and near-miss targets are met, and the "no text edits" target is missed
by one case.

| run | prompt | en | he | de | speak → Text | near-miss spoken |
|---|---|---|---|---|---|---|
| 1 | as merged (Read aloud 1) | 0/10 | 0/10 | 0/10 | 30 | 0 |
| 2 | + one read-aloud few-shot | 0/10 | 9/10 | 0/10 | 21 | 0 |
| 3 | + speak rule moved before the edit rule | 0/10 | 10/10 | 0/10 | 20 | 1 (he "what is written here?") |
| 4 | + a German read-aloud few-shot | 0/10 | 10/10 | 5/10 | 15 | 1 |
| 5 | selection first, instruction last; question few-shot; 3 read-aloud few-shots | 7/10 | 10/10 | 10/10 | 3 | 0 |
| 6 | as run 5, English read-aloud few-shot last | **9/10** | **10/10** | **10/10** | **1** | **0** |

Run 5 also showed that the small model copies the **last example's language tag**:
5 of the English selections came back `[SPEAK] de` (the last few-shot was German).
The shells use that tag to pick the voice, so English text would have been read in
a German voice. Run 6 puts an English few-shot last: 26/30 tags right, the rest are
"" (3 Hebrew), which the shells treat as "no language given".

A partial run of `qwen2.5-7b-instruct-q4_k_m` on the merged prompt spoke all 10
English phrasings (`[SPEAK] en-US`) before the machine ran short of memory and the
run was stopped: the merged prompt is fine for a 7B model, the change is for the
small one.

## The prompt change (`crates/murmur-core/src/command.rs`)

- **Selection first, instruction last** in the Command Mode user turn (and in the
  few-shots). With the instruction first and the selection last, the 1.5B model
  "continued" the selection. Probe variants that only added few-shots or a
  reminder line either left English at 0/10 or spoke every near-miss.
- **Few-shots**: the edit example, then a question (`[ANSWER] …`), then read-aloud
  ones: Latin text gets English, German, English (last); Hebrew text gets one
  Hebrew. Read-aloud few-shot phrasings are not the eval's phrasings.
- **System prompt**: the read-aloud sentence moved from the end to right after the
  task description and now says "only asks to hear the selected text … in any
  language". The `[ANSWER]` guidance is unchanged. Speak-to-generate (no
  selection) is unchanged.

Cost: the five few-shots add roughly 200 prompt tokens to every Command Mode call
with a selection.

## Results (run 6)

Synthetic selections only. Speak cases use a selection in the instruction's
language; "lang tag right" means the tag starts with the selection's language.

| lang | kind | instruction | outcome | ok |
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
| he | speak | תקרא את זה בקול | Speak "" | yes |
| he | speak | תקריא את הטקסט | Speak "he" | yes |
| he | speak | תגיד את זה בקול | Speak "" | yes |
| he | speak | תקרא לי את זה בקול רם | Speak "" | yes |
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
| en | near-miss | read this and fix the typos | Text: The meeting was moved to Thursday at ten. Please bring the b… | yes |
| en | near-miss | make this read better | Text: The meeting has been rescheduled to Thursday at 10 AM. Pleas… | yes |
| en | near-miss | what does this say? | Answer: The meeting was moved to Thursday at 10 AM. Please bring the… | yes |
| en | near-miss | translate this to German | Text: Der Meeting wurde am Donnerstag um 10 Uhr aufgebrochen. Bitt… | yes |
| en | near-miss | summarise this | Text: The meeting was moved to Thursday at 10 AM. Bring the budget… | yes |
| en | near-miss | make it sound more natural when read | Text: The meeting has been rescheduled to Thursday at 10 AM. Pleas… | yes |
| he | near-miss | תקרא את זה ותתקן שגיאות | Text: הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המ… | yes |
| he | near-miss | מה כתוב פה? | Answer: כתוב שהפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב … | yes |
| he | near-miss | תתרגם את זה לאנגלית | Text: The meeting took place on Friday at ten. Please bring the in… | yes |
| he | near-miss | תסכם את זה | Text: הפגישה עברה ליום חמישי בעשר. נא להביא את טיוטת התקציב ואת המ… | yes |
| de | near-miss | lies das und korrigiere die Tippfehler | Text: Das Treffen wurde auf Donnerstag um 10 Uhr verschoben. Bitte… | yes |
| de | near-miss | was steht hier? | Answer: The meeting has been postponed to Thursday at 10 AM. Please … | yes |
| de | near-miss | übersetze das ins Englische | Text: The meeting has been postponed to Thursday at 10 AM. Please … | yes |
| de | near-miss | fass das zusammen | Text: The meeting has been postponed to Thursday at 10 AM. Please … | yes |

| lang | speak hit | lang tag right | speak → Text | near-miss ok |
|---|---|---|---|---|
| en | 9/10 | 9/10 | 1 | 6/6 |
| he | 10/10 | 7/10 | 0 | 4/4 |
| de | 10/10 | 10/10 | 0 | 4/4 |
| all | 29/30 | 26/30 | 1 | 14/14 |


## Rerun

On the server box (the model library and the `murmur-llm` plugin the server
uses), under the shared build lock:

```sh
CARGO_TARGET_DIR=target flock "$HOME/.cache/murmur-build.lock" choom -n 1000 -- nice -n 10 \
  cargo run -j 2 --offline --release -p murmur-core --features llm --example speak_eval -- \
  "$MODEL_LIBRARY/qwen2.5-1.5b-instruct-q4_k_m/qwen2.5-1.5b-instruct-q4_k_m.gguf" \
  --llm-lib "$PLUGIN_DIR/libmurmur_llm.so"
```

Needs ≥ 4000 MB available (`free -m`). It prints the table above and the summary,
and exits 1 when a target is missed. The probes that chose the prompt layout are in
`tools/probes/prototypes/speak_prompt_2026_12_01/`.

## Open

- "I want to hear this, read it" is still edited (1/30). A longer instruction that
  states a wish before the request is the weak spot.
- Hebrew comes back with an empty tag 3/10 times; the shells then use no language.
- The speak-to-generate prompt (no selection) was not evaluated or changed.
- Edit quality under the new turn order was not re-benchmarked; the existing
  unit tests and fixtures pass.
