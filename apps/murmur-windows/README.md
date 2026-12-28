# murmur-windows — Windows shell of Murmur (self-hosted dictation)

Tauri 2 tray app: hold **Right Alt** to dictate, **Ctrl+Win+Space** (or double-tap
Right Alt) for hands-free, **Ctrl+Win+Alt** for [Command Mode](#command-mode)
(rewrite the selected text by voice), **Esc** to cancel, **Shift+Alt+Z** to
paste the last transcript again, **Shift+Alt+X** to copy it. Text is pasted
into the focused app.
Speech-to-text runs either on this PC (the real `crates/murmur-core`: whisper.cpp
or Parakeet) or on **your own** `murmur-server` over your LAN or a VPN (hybrid mode,
`docs/hybrid-architecture.md`, D17). Every dictation goes through
`murmur_router::Router` (`src/router_adapter.rs`). Nothing reaches a third party
unless you opt in to **OpenRouter** (D28) or your own OpenAI-compatible
AI server: two separate engines, each picked per function on Settings →
Functions; speech-to-text and text cleanup are separate opt-ins
(`docs/cloud-stt.md`; both off by default). A client-only build contains no
network code at all.

## Shortcuts

Settings → Shortcuts takes keys joined with `+`: Ctrl, Win, Alt,
Shift, Space, Esc, A–Z, 0–9, F1–F24, Enter, Tab. At most 3 keys, at least one
modifier. Esc always cancels a dictation; it is not a setting (D138).

`Ctrl`, `Alt` and `Shift` match either side. `Left Ctrl` / `Right Ctrl`,
`Left Alt` / `Right Alt` and `Left Shift` / `Right Shift` match only that
side (also typed `LCtrl`, `RAlt`, `right-alt`; `AltGr` = `Right Alt`).
Settings shows them as `Right Alt` etc. A key can't be named with and
without its side in one shortcut (`Alt+Right Alt`).

Push-to-talk is **Right Alt alone** by default (D57; Ctrl+Win
through 1.1.2: an install that still had Ctrl+Win moves to Right Alt once at
the first start, a shortcut you picked stays). It starts at key-down like
any push-to-talk key; Left Alt and Alt+Tab don't start dictation. While
Right Alt is the push-to-talk key, the hook swallows it: its down, repeats
and up, and on AltGr layouts the fake Left Ctrl (scan code 0x21D) Windows
sends with it, in either release order. So no app sees Right Alt: no menu
bar takes focus, no Ctrl is left stuck, and **Right Alt no longer types
AltGr letters; type them with Left Ctrl+Left Alt** (untouched by the hook).
Another key pressed during the hold (Right Alt+E, Right Alt+Tab) cancels
the dictation and reaches the app as the plain key (e, Tab). Windows'
key state never sees a swallowed key, so the stuck-key check skips it: it
ends on its own key-up (a key-up is swallowed exactly when its key-down
was, also across a settings change), a hook re-install, or the dictation's
time limit. Changing the shortcuts mid-hold cancels that dictation. A key
already held when the hook starts (or a shortcut recording begins) is left
alone until it is released: it starts nothing, and its key-up reaches the
app. Ctrl+Win+Alt (Command) with Right Alt as its Alt is a command, never
a dictation; holding Right Alt, then adding Ctrl+Win, turns the dictation
into a command. With any other push-to-talk shortcut Right Alt passes
through as before, and AltGr's fake Left Ctrl is ignored for shortcuts, so
a shortcut that needs Ctrl never fires on AltGr alone.

## Notes

Tray → **Notes…** (or the optional *Open Notes* shortcut, unset by
default, Settings → Shortcuts) opens the Quick note (id
`scratchpad`). Dictate into it like any app: the transcript is pasted at the
caret, style bucket *Other*. Learn-from-edits never watches our own windows
and they are not recorded as recent apps. The text is written 750 ms after
the last change, when the window closes and on Quit (`AutoSave` debounce).
*Copy all*, *Clear* / *Undo clear*, word count, *Export .txt / .md*.

Tray → **Notes…** shows the list in the same window (`scratchpad.html?view=notes`;
a note's editor is `scratchpad.html?note=<id>`, ← *All notes* goes back).
It is a view of the Scratchpad window rather than a Settings tab so notes can
be opened and dictated into with Settings closed, and so only that window
holds the `note_*` commands. Rows: title (first line), updated time, word
count, *Pin* (pinned first, then newest), *Export…* (`.txt`/`.md` copy in
Downloads, `<title> (2).md` rather than overwriting), *Delete* (second click;
the Quick note can't be deleted). Search matches the whole text,
case-insensitive. Optional *New note + dictate* shortcut
(`shortcuts.new_note`, unset by default): creates a note, opens it, waits
(≤ 2 s) for its window to be in front — a dictation only pastes into the
window it started in — then starts hands-free; pressed while dictating it
only opens the note.

Storage (`src/notes.rs`): `%APPDATA%\Murmur\notes\<id>.txt` per note
plus `notes\index.json` (`{"notes": {id: {pinned, created_ms,
updated_ms}}}`). The `.txt` files are the truth: a file without an index
entry is listed (times from the file), an entry without a file is dropped on
the next write, a corrupt index only loses pins. Ids are `[a-z0-9_-]{1,64}`
(no path traversal); new ones are `note-<epoch ms>`. A pre-Notes
`Murmur\scratchpad.txt` is moved into `notes\` once at startup, never over
an existing one.

## Meetings (Notetaker, D45)

**Hidden since 1.1.1 (D51).** `meetings::NOTETAKER_ENABLED` (`src/meetings/mod.rs`)
is `false`: no tray line, shortcut, detection or background job, and the
app window shows the static "Coming later" Notetaker page. Meetings already
in `%APPDATA%\Murmur\meetings\` are kept. To bring it back set it and
`NOTETAKER_ENABLED` in `ui/src/pages/notetaker.ts` to `true` (a test keeps
the two equal) and rebuild `ui/dist`. The rest of this section describes
the feature as it works when switched on.

Tray *Start meeting recording* (or the Meetings page button, or the
optional `shortcuts.meeting`, unset by default) records the microphone
(**Me**) and what the default playback device plays (WASAPI loopback,
**Others**) into two 16 kHz files on one timeline. A blinking "Recording
meeting · m:ss" chip sits on the Murmur bar until it stops. No playback device
→ mic only, with a warning on the Meetings page.

After *Stop*, the meeting is transcribed (no AI cleanup, the dictation
languages and dictionary) on its own router and engine: it waits while you
dictate, runs below normal priority on half the threads, and frees the
engine when done (a second local model costs about its size in RAM while it
runs). Parts that came out in another language than the meeting's main one
are transcribed again in it (D215). With the speaker-label model on the PC,
the Others track is also cut where the speaker changes and its turns say
Speaker 1, 2, 3 (D223, below); on Automatic, its parts that came back empty
though somebody speaks in them are then transcribed once more in the main
language, unless that is English (D247). The two tracks merge into Me / Others
turns by time. Unfinished meetings resume at the next start; while its audio
is kept, a failed meeting can be transcribed again, and the page's language
menu transcribes any meeting again (Mixed = each part's own language). A pick
wins over OpenRouter's own Language setting, which only a meeting nobody
picked for follows.

**Speaker labels** (D223). `murmur-windows.exe` starts itself again as a
hidden process (`--speaker-labels`, `src/speaker_model.rs`), which loads
NVIDIA's NeMo-Speech.cpp from the app's `nemo-speech\` folder, reads the
Others track from a pipe and answers which voices speak in every 10 ms. It
gets no audio while you dictate. `src/meetings/speakers.rs` turns that into
cuts and labels. Only a new transcription gets them. No model, an error or
one voice: the transcript is as without it, and the debug log has a
`no speaker labels:` line for an error (exit code 2 = bad input, 3 = the
DLLs, 4 = the model, 5 = while running).

A click on a label in the transcript names that speaker in that meeting
(D226): `speaker_names` in its file, next to the numbers its turns keep.

**Questions** (D229). The Ask tab sends one question with the transcript and
the Context to the engine for Summaries (`Meetings::ask`,
`murmur_core::summary::question`); a transcript over that engine's part size
is first read in parts, with notes on the question. `questions` in the
meeting's file keeps each with its answer, until it is deleted.

Storage (`src/meetings/`): `%APPDATA%\Murmur\meetings\<id>.json` plus
`<id>.mic.wav` / `<id>.system.wav`. Audio is kept for the newest 3 meetings
only; transcripts stay until deleted on the Meetings page.

A plugin can start when a meeting ends (D217, `src/meetings/plugins.rs`).
The JSON's `plugins` lists the ones that were on when the recording
stopped, and nothing is added to it later. `ran` is the once-only mark,
written right before the plugin sends (or when it failed); until then it
waits for a summary that works. `tries` counts its starts: one the app
closed on before it sent anything runs once more. `text` is how it went or why it didn't run, `at_ms` when
that was written (0 = nothing to say yet).

Meeting detection (D48, off by default; Meetings page → "When a Zoom,
Webex or Jabber call starts"): every 3 s the app checks whether Zoom,
Webex or Jabber shows a meeting window or uses the microphone (an app that
is merely open never counts), then asks "Record this meeting?" in a small
box at the bottom right, or starts recording. The recording it started
stops about 12 s after the call ends; one you started yourself is never
stopped. The debug log lists the signals it sees (`meeting-detect`).

## Build flavours (Cargo features)

| Build | Command | Engines |
|---|---|---|
| Hybrid (default) | `cargo build --features app` | this PC + your server, fallback between them, plus opt-in OpenRouter STT / text cleanup (feature `cloud`) and the click-only speech-model downloader (feature `download`, D31) |
| Client only (from source; no installer is released, D158) | `cargo build --no-default-features --features local,app` | this PC only; no network code linked |
| Server only | `cargo build --no-default-features --features remote,app` | your server only; no whisper / `murmur_llm.dll` / models needed |

`parakeet` adds the Parakeet-TDT engine to `local` (needs `SHERPA_ONNX_LIB_DIR`
at build time; ship `sherpa-onnx-c-api.dll` + `onnxruntime.dll` next to the exe).
`local-engine` is the local backend without a native ASR engine (what the MSVC
cross-check builds).

## Engine and server settings (hybrid mode)

Settings → **Speech to text** (which engines run, in which order) and
Settings → **Murmur server** (builds with `remote`). The Developer page is gone
(D138):

* **Allow server** / **Allow client** — both on: the first entry of the route
  order runs, the other is the fallback (server first by default; audio pushed
  before a failure is replayed locally, nothing is lost). One on: only that
  engine. Both off: dictation shows "Dictation disabled — turn on an engine
  under Settings → Speech to text".
* Server **address** (IPv4, IPv6, or a name such as `mybox.local`, no path
  or port) and **port** (default 7313). The address's scheme sets
  encryption (D138): `https://` or `wss://` = TLS (then an optional
  certificate pin), `http://`, `ws://` or none = plain `ws://` (allowed for
  any address, D111). **Murmur key** (from `murmur-server gen-token` or `keys add`; stored
  DPAPI-encrypted for your Windows account, never logged), connect / commit
  timeouts, keep the local model warm. The server is checked every 30 s (no
  setting).
* **Test connection** probes the unsaved form (hello + 3 pings: median RTT,
  server version, ASR engine). **Test a dictation** sends 1 s of silence
  through the saved settings and should answer `EMPTY (no_speech)` and say
  which engine ran.
* Saving applies to the next dictation (no restart).
* **Speech decoding** (D22, `docs/proposals/streaming-asr-shell-api.md`):
  live transcription (always on since D114, no setting) sends
  `segment_pause_ms: 800` with every session, push-to-talk and
  hands-free, so each finished phrase is transcribed while you keep
  talking and only the tail is left at release. The core leaves it out
  for cloud providers (one upload at release). Parakeet always decodes
  with dictionary words (beam with them, greedy otherwise; keeps a second
  recognizer, ≈ +0.6 GB RAM; no setting since D138). Whisper ignores it.
* Active engine row leads with the D22 history line `total {client_ms or
  total_ms} ms · asr {asr_ms} (+{pre_asr_ms} early) · wait {wait_ms} ·
  {segments} seg`; `client_ms` is release → result on this PC (network
  included), `engine` is the engine's own `total_ms` when it differs.

### OpenRouter (cloud speech-to-text and text cleanup)

Default build only (feature `cloud`; never in `local,app`, enforced by
`tools/check-build-matrix.sh`). OpenRouter (`https://openrouter.ai/api/v1`, a
constant: no base URL field, no presets, no other provider compiled in) is
the only third party the app can reach (D28). Settings → **OpenRouter** tab
(shown only in cloud builds), applied at once:

* **Account**: one API key (password field, Paste, Save key, Clear) in
  Windows Credential Manager as `murmur/cloud/openrouter` (bound to
  openrouter.ai + the openrouter adapter), handed to the router with
  `set_cloud_key("openrouter", …)`. Never in `prefs.json`, never logged,
  never sent back to the page (it shows `••••` + last 4). **Check key**
  (`GET /api/v1/key`): label, credit limit / remaining, usage this month,
  free tier, and a warning when the key has no credit limit.
* **Privacy** (both uses): "Zero-retention providers only" (default on,
  confirm before turning off) and "Only providers that don't collect data"
  (default on): every request carries `provider: {zdr, data_collection}`.
* **Speech-to-text (sends audio)**: opt-in with its own consent dialog
  ("Send audio to OpenRouter?"); model picker; language; send dictionary
  words; path (auto / transcription endpoint / chat model with audio);
  **Test** (bundled 3 s public-domain clip, typed key allowed). Turning it on
  puts *OpenRouter* first in Settings → Speech to text (reorder there).
* **Text cleanup (sends text)**: opt-in with a separate consent ("Send
  dictated text to OpenRouter?"; audio consent does not count, nor the
  reverse); what is sent (transcript, app category + style, dictionary;
  with consent also the text around the cursor and the words on screen,
  never the app name; D138, no switches);
  order *OpenRouter first, then this PC's model* or the reverse; provider
  sort; time limit (800-8000 ms, default 2500); **Test** with a fixed sample
  sentence; status (blocked reason, circuit, last call). Your own server
  keeps using its own AI (no cloud cleanup on the server route).
* **Model picker**: every OpenRouter model that can do the job (live
  catalogue, `murmur_cloud::CatalogStore`): search, filter chips
  (Transcription / Chat audio for STT, Text for cleanup; ZDR only (default),
  Fast providers, Free), price, context length, badges (`ZDR`, `fast`,
  `chat model, may paraphrase`, `reasoning`, …), recommended first, and a
  custom model id field. Fetched only when the tab opens, a use is switched
  on, or a use is on at startup (24 h cache in
  `%APPDATA%\Murmur\cache\openrouter-catalog.json`, baked offline list
  otherwise; the header says Live / Cached / Offline list).
* **Usage this month**: `Speech $x · Cleanup $y · total`, from
  `%APPDATA%\Murmur\cloud_usage.json` (exact `usage.cost`, `≈` when
  estimated; restored at startup, never sent anywhere); optional monthly
  budget for both uses; **Reset counters**.
* Active engine row: `cloud · OpenRouter · <model> · $0.0012`, and for the
  LLM step `AI cleaned · OpenRouter · <model> · $0.0007` (`AI not needed
  (already clean)` for `llm_skipped_clean`, a normal result). The Murmur bar
  shows **C** after every cloud STT dictation. A cloud failure that fell
  back shows "Cloud STT failed (key rejected); used this PC" above the pill
  (`no_private_route`: "no zero-retention provider serves this model").
* **One-time migration** (first start of a D28 build): a D18 provider list
  in `prefs.json` becomes the single OpenRouter config
  (`RouterConfig::migrate_d28`). An OpenRouter entry keeps its model,
  language, dictionary setting and audio consent, and its key moves from
  `murmur/cloud/<old id>` to `murmur/cloud/openrouter` (only if it
  was saved for openrouter.ai). Every other provider and its stored key is
  deleted; their cost this month stays in a `removed` counter so the budget
  is unchanged. If another provider was active, cloud STT is switched off
  (never moved to OpenRouter silently). A model without a zero-retention
  provider (`openai/gpt-transcribe`) becomes the default. The notice ("Cloud
  speech-to-text now uses OpenRouter only. …") shows on the OpenRouter tab
  until you press OK.

## Debug log (opt-in, includes transcripts)

Settings → Data and privacy → **Debug log (includes transcripts)**, off by default
(`prefs.json` → `developer.debug_log`; saved as soon as it is toggled). When
on, each dictation appends one JSON line to
`%APPDATA%\Murmur\debug\dictations.jsonl` (the last 500 are kept) and
prints it to stdout as `[debug] {json}`. Non-dictation events (engine/LLM
load, server probe, hotkey hook, audio stream, paste-last, settings) get a
`"kind":"event"` line with `ts, event, error, stack`. The tab shows the line
count, **Open log folder** and **Clear**; turning it off offers to delete
the file. Off = no file, no line, no text anywhere (tested).

Schema and value conventions are shared with the Android app (decision D21
in `docs/DECISIONS.md`; every key always present, `null` when unknown):
`kind` (`dictation`), `ts` (UTC ISO 8601), `mode` (`hold` push-to-talk /
`tap` double-tap lock / `handsfree`), `route` (`local` / `remote` /
`cloud`), `fallback` (router failure code: `connect_failed`,
`disconnected`, `circuit_open`, … — from the route, else the live route
the pill showed, else the error text, so a server-only failure still names
it), `rtt_ms`, `audio_ms`, `endpoint_wait_ms` (last speech → stop; same
−45 dBFS rule as Android, `null` when no speech), `asr_ms` (with
decode-while-speaking: only the tail decoded at release), `wait_ms`
(commit waited for a decode already in flight), `segments` (pieces sent
to ASR, 0 = off), `pre_asr_ms` (ASR done while you were still talking),
`client_ms` (router release → result incl. network; `null` when the
router did not measure it) — these four are `null` without a result, like
Android (D22) —, `post_ms`
(LLM + post-processing = `total_ms - asr_ms`), `total_ms` (engine),
`perceived_ms` (stop → outcome), `target` (foreground exe), `insert`
(`{"outcome", "steps"}`; outcome `inserted` / `paste_failed` /
`target_changed` / `target_protected` / `empty` / `error` / `timeout` /
`start_failed` / `cancelled`, steps = the paste plan such as
`["ctrl_v", "key Enter"]`), `raw`, `text`, `error`, `stack` (always `null`
here); D27 adds `style` (the style sent for the target's bucket: `formal` /
`casual` / `very_casual` / `excited`) and `llm` (`formatted` = the model's text
was used, the core `fallback_reason` such as `llm_skipped_clean` — nothing for
the model to do, a normal result — or `llm_timeout`, or `null` = LLM off),
same names as Android.

It can never affect a dictation: `DebugLog::log` only pushes onto a
bounded queue (oldest dropped when full) and a writer thread does the
serialising and I/O; every failure there is swallowed and counted (shown
next to the count). Never logged: the Murmur key and cloud API keys
(scrubbed from every line), clipboard contents; a password field gives
`target`, `raw` and `text` = `"<redacted>"` and no steps. Nothing is uploaded anywhere.
Code: `src/debug_log.rs`, lines built in `src/controller.rs`.

## Custom sounds

To replace a cue with your own, drop a WAV file into
`%APPDATA%\Murmur\sounds\` named `start.wav`, `stop.wav`, `lock.wav`
(hands-free locked), `paste.wav` or `error.wav`, then restart the app (the
sounds are loaded once, at the first cue). Plain PCM WAV is recommended; the
file must be a RIFF/WAVE file of at most 2 MB, otherwise the built-in tone
plays and a `[sounds]` line on stderr says why. Any cue without a file keeps
its built-in tone, and turning sounds off in Settings silences custom ones too.

## Speech model (never downloaded automatically)

Put a whisper.cpp ggml model at `%APPDATA%\Murmur\models\ggml-base.bin`
(the default: multilingual, CPU tier per `docs/DECISIONS.md` D4), or choose
any ggml file in Settings → Speech model (`model_path` in `prefs.json`;
`ggml-small-q5_1.bin` is the accuracy step up). The repo's
`tools/fetch-models.sh` downloads models on explicit request only.
The model loads in the background at startup. A missing or broken file
shows in the tray menu and tooltip, opens Settings, and makes a dictation end
in an error pill that names the path.

## AI cleanup (optional, off by default)

The formatting rules always run without it (D27, D199): spoken punctuation,
quote / unquote, parentheses, brackets, dash, fillers, "scratch that",
numbers, lists, email layout and the writing style are applied on this PC. Settings → AI cleanup
turns on llama.cpp cleanup on top (run-on sentences, leftover fillers,
corrections, tone per app; DECISIONS D5/D10/D11). It needs two files, and
neither is downloaded automatically:

* the GGUF model, default `%APPDATA%\Murmur\models\qwen2.5-1.5b-instruct-q4_k_m.gguf`
  (the default used to be `qwen2.5-0.5b-instruct-q4_k_m.gguf`: faster,
  much less accurate; a PC that has only that file keeps loading it);
  `tools/fetch-models.sh --llm` fetches both on explicit request. Settings
  → AI cleanup → This PC model downloads these and Llama 3.2 3B, and
  recommends Llama 3.2 3B when cleanup runs on a GPU, Qwen2.5 1.5B
  otherwise (benchmark: `docs/findings/2026-10-30-laptop-model-benchmark.md`);
* the engine plugin **next to `murmur-windows.exe`** (the only place it
  loads from since D138): `murmur_llm_vulkan.dll` (GPU through Vulkan) is tried first,
  then `murmur_llm.dll` (CPU). The Vulkan one does not load on a PC without
  `vulkan-1.dll` (it comes with the GPU driver); with Vulkan but no usable
  GPU, or a GPU that fails to load the model, it runs on the CPU.
  `MURMUR_LLM_DEVICE=cpu` forces the CPU. llama.cpp cannot be linked into
  the exe: whisper.cpp and llama.cpp each bundle a different ggml (D10).

Speech recognition is ready long before the LLM (10-50 s load on CPU,
a few seconds more since prompt v2, whose instructions are prefilled at
load); until then, and whenever cleanup fails or exceeds its budget, the
formatted transcript is pasted. The tray line "AI cleanup: …" and Settings
show the state (off / loading / ready / model missing / engine missing /
failed). When the formatted text leaves nothing to fix the model is skipped
(`llm_skipped_clean`: "AI not needed
(already clean)", not a failure).

Settings → AI cleanup:

* **Advanced → Give up after** (`llm_timeout_ms`) default 3000 ms (was 1500,
  which timed out on nearly every dictation; a stored 1500 moves to 3000
  once, `prefs_rev` 3). It is the one limit for every engine: picking a time
  also sets both cloud providers' own limits, each clamped to its range
  (OpenRouter 0.8-8 s, LiteLLM 0.8-30 s; `dev_or_set_cleanup_timeouts`, which
  saves nothing else).
* **Cleanup level** *Rules only* (was "None — exactly
  what you said"; since D27 the core still formats at `none`), Light /
  Medium / High. Every level runs the formatting rules first; there is no
  switch for them (D199; a saved `spoken_cleanup` is ignored). Migration
  (`prefs_rev` 3): the old "Raw mode" box, which only ever skipped the LLM,
  becomes No AI and is gone from the UI. The *Verbatim* level (none with the
  rules off) is gone since D130: a saved Verbatim opens as Rules only.
* **Style** per bucket (Personal chats / Work chats / Email /
  Everything else: Formal, Casual, Very casual, Excited, each with an example
  line). Defaults: chats casual (no final period), email and everything else
  formal; an untouched all-formal set moves to these once. **Style per app**:
  a table of apps with a group dropdown (Personal / Work / Email / Other) and
  Remove. *Add* offers the apps you recently dictated into (exe names only,
  newest 12, `recent_apps.json`; memory only with history retention
  "Never"; *Forget recent apps* clears it) or takes a typed exe name / path,
  web host or URL; duplicates and `=` are refused. A collapsed *Built-in
  groups* list shows the default mapping read-only (overridden rows struck
  through, *Change* copies one into your table). Saved as `app_buckets`
  (exe stem or host → group), over the built-in lists
  (murmur-core `data/app-groups.json`, D81: WhatsApp, Telegram, Signal, Messenger, Discord,
  Viber, LINE, WeChat, Instagram, Google Messages → personal; Slack, Teams, Mattermost, Zoom → work; Outlook,
  Gmail → email).

## Command Mode

Select text, **hold Ctrl+Win+Alt** (the default; Settings →
Shortcuts → *Command Mode*), say what to do ("make this more formal",
"translate to Spanish", "turn this into bullet points") and release. The
pill turns orange while it listens and while the AI works; the answer
replaces the selection (pasted like a dictation, your clipboard restored
afterwards). With nothing selected it writes new text at the cursor
("write a short thank-you note to the team"). Holding push-to-talk and
adding Alt turns that dictation into a command. Esc cancels at any point
before the paste.

* The instruction is transcribed on the normal speech route, word for word
  (no cleanup); the selection is read with UI Automation (TextPattern) and,
  for controls without it, with a Ctrl+C whose clipboard change is undone
  right away (only if nothing else wrote to the clipboard meanwhile).
* The rewrite needs an AI: the local model from [AI cleanup](#ai-cleanup-optional-off-by-default),
  or the cloud engine Commands runs on, OpenRouter or the AI server
  (same consent and budget as cleanup). With cloud cleanup on (and
  its consent) the selected text goes there like the text around the
  cursor (D138). Prompt and answer cleaning (`crates/murmur-core/src/command.rs`)
  strip preambles ("Sure, here is…"), wrapping quotes, code fences and
  trailing notes, so only the result is pasted.
* No AI, model still loading, a selection over 4000 characters, a password
  field, a non-text selection or no answer within 25 s: the error sound
  plays, the pill says why, and nothing is pasted (the selection stays as
  it was).
* History records a command as instruction (`raw`), result and the
  replaced text (`original`, column `kind = 'command'`); Paste last
  repeats the result.

## Layout

| Path | What |
|---|---|
| `src/hotkeys/chord.rs` | Pure chord matcher: PTT / hands-free / Command Mode / cancel, Win/Alt release masking, foreign-key abort, either-side vs side-specific keys, AltGr fake-Ctrl filter |
| `src/hotkeys/win.rs` | `WH_KEYBOARD_LL` hook thread. It skips our own `dwExtraInfo`-tagged input, does masked Win/Alt releases (`[LCtrl↓, key↑, LCtrl↑]`) and runs a 1 s stale-key probe |
| `src/dictation.rs` | Pure state machine `idle → listening(ptt\|locked) → processing → pasted\|error → idle`. Timings: 500 ms tap (hold threshold) / triple-press, double-tap lock = second press < 500 ms after the first tap's release (D92), warning at 19 min, hard stop at 20 min, 35 s processing timeout, 500 ms error |
| `src/controller.rs` | Runs the machine's effects against a `Platform` trait plus `CoreApi`; integration-tested with fakes. Command Mode: selection capture after the chord is up, `CoreApi::command`, history row |
| `src/audio/` | Resampler to 16 kHz mono i16 and an adaptive-floor level meter (pure); `capture.rs` = cpal/WASAPI |
| `src/paste/` | Pure strategy, restore guard and per-app restore delay; `win.rs` = clipboard snapshot → CF_UNICODETEXT plus history/monitor opt-outs → masked Alt/Win release → `[Ctrl↓,V↓]` 50 ms `[V↑,Ctrl↑]` → restore if the sequence number is unchanged. Falls back to KEYEVENTF_UNICODE |
| `src/context/` | Truncation, password suppression, app kind and style bucket from murmur-core `app_groups` (`crates/murmur-core/data/app-groups.json`, pure); `uia.rs` = UI Automation snapshot with a 300 ms timeout, and `UiaFieldReader` (re-reads the pasted-into control, `CompareElements` for focus) |
| `src/ducking/` | Mute plan and restore rule (pure); `win.rs` = WASAPI sessions on an MTA thread |
| `src/sounds.rs` | Synthesised cue WAVs (pure), optional user overrides from `%APPDATA%\Murmur\sounds`, played with `PlaySoundW(SND_MEMORY)` |
| `src/prefs.rs` | `%APPDATA%\Murmur\prefs.json`: tolerant load, atomic save, validation, `prefs_rev` migration (rev 1, D22: a stored hands-free auto-stop of exactly 2000 ms, the old default, becomes 1500 once; rev 3, D27: LLM budget 1500 → 3000, all-formal styles → chats casual, raw mode → No AI; rev 11, D130: Verbatim → Rules only; later saves keep any value) |
| `src/core_api.rs` | Core API seam (shell types) plus `StubCore` for tests |
| `src/core_adapter.rs` | `CoreApi` on `murmur_core::MurmurCore`: two-phase background load (whisper engine, then the optional `murmur_llm` cleaner, composed with `MurmurCore::from_engines`), `ModelStatus` / `LlmStatus`, shell→core type mapping |
| `src/history.rs` | Local SQLite history (`history.sqlite`, no audio), keep / 24 h / never retention; list/search/get/delete/clear/set_edited for the History tab |
| `src/insights.rs` | Insights tab store (`insights.json`: per-local-day words / audio ms / dictations / words per app, no text), separate from History so deleting it keeps the stats; one-time backfill from History; the math is `murmur_core::insights` |
| `src/learn.rs` | Learn-from-edits, pure: anchor-bounded region, end reasons, watch state machine in injected time, semi-global trim of text typed after the dictation |
| `src/recent_apps.rs` | Exe names recently dictated into (`recent_apps.json`, names only) and the picker's built-in exe → group rows |
| `src/suggestions.rs` | Learned words waiting for an explicit accept (`suggestions.json`); dismissed words are never re-suggested |
| `src/meetings/` | Notetaker (D45): `record.rs` two-stream WAV recorder on one clock, `transcript.rs` D44 per track + Me/Others merge, `speakers.rs` Speaker 1, 2, 3 on the Others track (D223), `store.rs` meetings dir + keep-3 audio, `mod.rs` the service (start/stop, job queue, yield to dictation, recover); `plugins.rs` the plugins that start when a meeting ends (D217); `detect.rs` meeting detection (D48: Zoom/Webex/Jabber signals → ask or auto-record, stop at call end; `detect/win.rs` the Win32/WASAPI probe, fixtures in `tests/fixtures/meeting-detect/`) |
| `src/speaker_model.rs` | The speaker-label model (D223) in a child process of the app: the child's pipe protocol and C ABI, the parent's feeding, pause during a dictation, time limit and kill |
| `src/backup.rs` | Back up & restore (D240, `docs/backup-format.md`): `STORES` lists every store as in or out of the file, reading and refusing a file, the restore staged in `restore.part`, swapped in at the next start before anything opens a store, and the old data deleted once the new stores have opened; `app/backup_page.rs` = the commands |
| `src/notes.rs` | Notes: one `<id>.txt` per note in `%APPDATA%\Murmur\notes\` + `index.json` (pinned, created/updated), tolerant of missing/stale entries; list/search/pin/delete/export; Scratchpad migration; atomic save, debounced `AutoSave` with injected time, flush on close/quit |
| `src/dictionary.rs` | Import/export of the shared `[{word, replacement, isSnippet}]` JSON: tolerant parse, validation, case-insensitive merge |
| `src/overlay.rs` | Pill hit-testing so the hands-free ✕/✓ are clickable while the canvas stays click-through |
| `src/hotkeys/watchdog.rs` | Hook-liveness watchdog (probe + re-install after a `LowLevelHooksTimeout` removal) |
| `src/router_adapter.rs` | D17: `CoreApi` on `murmur_router::Router` (every build), `LocalBackend` over the `MurmurCoreAdapter` slot, remote = `murmur_remote::factory` (feature `remote`), router errors → pill text, last-route record (Developer page, S/L badge) |
| `src/dev_settings.rs` | Developer settings: `prefs.json` `"developer"` section, form validation (host/port/pin/Murmur key/timeouts, public host ⇒ TLS), mapping to the router's `RouterConfig` JSON (pinned by `crates/murmur-router/fixtures`) |
| `src/credentials.rs` | `CredentialStore`: Credential Manager (`murmur/cloud/openrouter`, `CredWriteW`/`CredReadW`/`CredDeleteW`) on Windows, `MemoryStore` stand-in elsewhere; masking, key validation, host binding, D28 key migration |
| `src/debug_log.rs` | Opt-in debug log: bounded queue + writer thread, JSONL file sink (last 500), schema, secret scrubbing |
| `src/cloud.rs` | Pure OpenRouter helpers: failure texts, engine / LLM rows, `cloud_usage.json` load/save, usage split view, catalogue cache path, the startup D28 migration (settings + keys + usage) |
| `src/openrouter.rs` | The OpenRouter page: `OrView`, validated edits (STT / cleanup with separate consents, privacy, budget, model) |
| `tests/cloud_settings.rs` | Page edits + Developer form → prefs (no key) → router JSON == `router_config_cloud.json`; separate consents; the D28 migration of every old preset fixture (settings, Credential Manager, usage) |
| `tests/cleanup_order.rs` | D36 cleanup order: prefs hold this PC / your server / OpenRouter with a switch each (default this PC → server → OpenRouter off); pre-D36 `allow_cloud_cleanup` + `cleanup_order` migrate on load (cloud-vs-local order kept, server right after this PC, cloud on only if it was allowed); the router always gets all three (`cleanup_order` + `cleanup_off`). UI: Settings → Functions (D177) |
| `tests/cloud_integration.rs` | Controller → router → murmur-cloud → murmur-cloud's mock OpenRouter (via `murmur_cloud::testing::override_base_url`, never a config URL): cloud paste with exact cost, ZDR body, usage restore, 500/401/503-routing → local fallback with all audio, no key/consent → no request, cloud-only error pills, Test; key never shown |
| `src/shell.rs` | `pick_path` (Win32 `IFileOpenDialog` on its own STA thread, owned by the settings window; validated title / `*.ext` filters) and `open_external` (`ShellExecuteW`, only https/http links to `github.com/bashycodes/murmur…`, `huggingface.co`, `openrouter.ai`) |
| `src/model_download.rs` | D31 speech-model downloader: the fixed catalogue in `crates/murmur-core/src/catalogue.rs` (D238, shared with Android), pinned to Hugging Face commits with size + SHA-256 per file; `.part` → verify → rename; one at a time, cancellable; `model:download` progress events. HTTP only with feature `download` |
| `src/secrets.rs` | DPAPI (`CryptProtectData`) blobs for secrets in prefs (Murmur key; reusable for later API keys) |
| `tests/router_integration.rs` | Controller → router → murmur-remote → in-process murmur-server (MockAsr) vs local MockAsr: all four toggle combos, server down / killed mid-dictation (no lost audio), error pills, Test connection / Test session |
| `tests/core_integration.rs` | Controller + real murmur-core (MockAsr, and whisper tiny.en on `jfk.wav` when present): audio → commit → paste plan → history |
| `src/app.rs` | Tauri: tray, overlay window (512x614, click-through, `WS_EX_NOACTIVATE`), settings window, Scratchpad/Notes window (created on demand), commands, autostart |
| `build.rs`, `capabilities/` | Every command is declared in the app manifest; the settings window gets all of them except the note commands, the overlay only `overlay_action` + `overlay_theme` (not `get_prefs`), the Scratchpad/Notes window only `note_*` + `clipboard_copy`, the "Record this meeting?" prompt (`meeting-prompt`, D48) only `meeting_prompt_answer` (`tests/capabilities.rs`) |
| `tools/ci/` | CI helpers: Parakeet DLL bundle overlay, installer collection (`.github/workflows/windows-build.yml`) |
| `ui/` | Plain TypeScript → `ui/dist/*.js` (committed). No bundler, no CDN, no web fonts; the CSP is `'self'` only. Settings tabs: General, AI cleanup, History, Insights, Dictionary, Developer; `scratchpad.html` (`?note=<id>`, default `scratchpad`; `?view=notes` = Notes list) |
| `tauri.llm.conf.json` | Config overlay that bundles `murmur_llm.dll` next to the exe (`cargo tauri build --config tauri.llm.conf.json`) |
| `tools/settings_mock/` | Serves `ui/dist` with a fake `__TAURI__` for checking the settings page (and `scratchpad.html`: `check_scratchpad.py`, `check_notes.py`) in a plain/headless browser. `run_checks.py` runs all its checks (`--help`); CI does too (`windows-ui-checks`) |

## Develop on Linux (what CI/agents can run)

```sh
cargo test                       # pure logic + murmur-core integration (builds whisper.cpp)
cargo clippy --all-targets -- -D warnings
rustup target add x86_64-pc-windows-msvc
# Win32 + Tauri code. Check-only shims (never use them for real builds):
# tauri-build always runs a resource compiler (RC), and rusqlite's bundled
# SQLite is archived with lib.exe (AR). whisper-rs-sys (cmake + C++) cannot
# cross-build to MSVC from Linux at all, so the cross-check turns the
# default `whisper` feature off; the Rust side of whisper is covered by the
# host build.
# Each flavour without whisper/sherpa (they can't cross-build): hybrid
# with cloud STT, the model downloader, webhooks (reqwest + rustls/ring) and
# the local API, with
# cloud STT only, hybrid with and without TLS,
# client-only and server-only.
for f in app,local-engine,remote,cloud,download,webhook,local-api app,local-engine,remote,cloud app,local-engine,remote,tls app,local-engine,remote app,local-engine app,remote; do
  RC=$PWD/tools/check-shims/fake-windres AR_x86_64_pc_windows_msvc=$PWD/tools/check-shims/fake-lib \
    cargo clippy --all-targets --target x86_64-pc-windows-msvc --no-default-features --features $f -- -D warnings
done
npm --prefix ui ci && npm --prefix ui run build    # after editing ui/src/*.ts
python3 tools/settings_mock/run_checks.py          # then the browser checks (Playwright; --help)
python3 tools/gen_icons.py                          # after editing the icon
```

The real-model test looks for `ggml-tiny.en.bin` + `jfk.wav` in `../../models/`
(or the main checkout's `models/`, or `MURMUR_MODEL` / `MURMUR_WAV`) and skips
with a note when they are missing. The real-LLM tests additionally need the
plugin (`cargo build --release -p murmur-llm` in the repo root →
`../../target/release/libmurmur_llm.so`, or `MURMUR_LLM_LIB`) and
`qwen2.5-0.5b-instruct-q4_k_m.gguf` (or `MURMUR_LLM_MODEL`); building
llama.cpp needs `BINDGEN_EXTRA_CLANG_ARGS` on this box (see
`docs/core-architecture.md`).

Linking a Windows binary on Linux is not supported (no MSVC linker or SDK).

## Live test on Windows (CI installers)

The `windows-build` workflow (`.github/workflows/windows-build.yml`) builds the
real MSVC app on `windows-latest` (on every push to `main` that touches
`apps/murmur-windows/**` or `crates/**`, or by hand: `gh workflow run
windows-build.yml --ref <branch>`), runs `cargo test` for both feature sets
and clippy, and uploads one artifact, `murmur-windows-hybrid`, with an MSI and
an NSIS setup for the default build (`app,parakeet`: this PC with whisper.cpp
+ Parakeet, your murmur-server and opt-in cloud STT). It is the only Windows
installer a release ships (D158); a client-only build is made from source
(Build flavours above).

The installers ship `sherpa-onnx-c-api.dll` + `onnxruntime.dll` next to the exe
(Parakeet) and the AI cleanup engine, `murmur_llm_vulkan.dll` (GPU) +
`murmur_llm.dll` (CPU). They ship no model files.
The installers are unsigned: SmartScreen says "Windows protected your PC" →
More info → Run anyway.

1. **Download**: `gh run download <run-id> -n murmur-windows-hybrid`
   (or the run page → Artifacts), unzip, run `Murmur_<version>_x64-setup_hybrid.exe` (e.g. `Murmur_0.8.0_x64-setup_hybrid.exe`)
   (per-user, no admin) or the `.msi`. The tray icon appears; Settings opens on first start.
2. **Model** (only for "this PC"): copy `ggml-base.bin` (or `ggml-tiny.en.bin`
   + set the path in Settings → Speech model) to
   `%APPDATA%\Murmur\models\`, or the Parakeet folder
   `sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8` there and pick Engine =
   Parakeet. The tray's first line turns into "Speech model: …".
3. **Server** (hybrid build): on the server, `murmur-server gen-token --out
   <file>` and start it bound to its VPN/LAN address (see
   `crates/murmur-server/dist/config.example.toml`). On Windows: Settings →
   Engines → Murmur server → Address = the server's VPN/LAN IP or name (no path, no
   port), Port = 7313, Murmur key = the file's contents (Paste); start the address with `https://` only if the
   server has `[tls]` (then paste the certificate pin), Save. **Test
   connection** must say `OK · median N ms · murmur-server … · parakeet`;
   **Test a dictation** must say `EMPTY (no_speech) via server`.

### 10-minute smoke checklist

- [ ] (1 min) Hold Right Alt in Notepad, say "testing one two three", release → the text is pasted; the line above the pill said "Transcribing via server…" (hybrid, server up) or "Transcribing via this PC…".
- [ ] (1 min) Stop the server (or disconnect the VPN), dictate again → still pasted; the line says "Transcribing via this PC… (server unreachable)"; History details say this PC.
- [ ] (1 min) Start the server again; hold Right Alt, stop the server while speaking, keep talking, release → the whole sentence pastes and the line switched to "this PC" mid-dictation.
- [ ] (1 min) Hands-free: Ctrl+Win+Space, speak, then stay silent → on a fresh install it keeps listening until you press the shortcut again (D104: "Never" is the default). Set Settings → Dictation → "Hands-free stops after" to 1.5 seconds and repeat → it stops and pastes by itself after ~1.5 s of silence. Push-to-talk never stops on silence.
- [ ] (1 min) Esc while the pill is processing → nothing is pasted, no error pill; the next dictation works at once (the server is not left busy).
- [ ] (1 min) Dictate, and while it is processing Alt+Tab to another window → nothing is typed there; the pill says "the focus moved…", Ctrl+V pastes the text. Dictate into a normal field and tab into a password box before it finishes → nothing is pasted or copied.
- [ ] (1 min) Copy something, dictate → afterwards Ctrl+V gives your original clipboard. Press Shift+Alt+Z twice quickly → still your original clipboard afterwards. Shift+Alt+X then Win+V → the transcript is **not** in clipboard history.
- [ ] (1 min) Run `cmd` as administrator, hold Right Alt over it and release → the "runs as administrator" pill; then type `dle` in Notepad: plain letters appear (a stuck Alt would open Notepad's menus instead; with a Ctrl+Win push-to-talk, a stuck Win key would show the desktop / lock the PC, and Start must not open).
- [ ] (1 min) OpenRouter (optional, costs cents): OpenRouter tab → paste key → Save key → Check key (credit shown) → Speech-to-text Test `OK · "And so, my fellow Americans"…`; tick "Transcribe with OpenRouter" → accept the audio consent; dictate → the line says "Transcribing via OpenRouter (openai/whisper-large-v3-turbo)…", the pill shows **C**. Tick "Clean up text with OpenRouter" → a *second* consent (text) appears.
- [ ] (1 min) Client-only build (from source, see Build flavours): Murmur server page hidden; dictation works with the model; `netstat -ano | findstr <pid>` shows no outbound connection.

Report failures with `%APPDATA%\Murmur\prefs.json` (no secrets in it) and the
console output (`"C:\Program Files\Murmur\Murmur.exe"` started from a
terminal prints `[audio]`, `[hotkeys]`, `[cloud]` lines).

## Build and run on a real Windows 10/11 machine

1. Install the prerequisites:
   - Rust (`rustup`, MSVC toolchain).
   - Visual Studio 2022 Build Tools with "Desktop development with C++" (this gives MSVC, the Windows SDK and `rc.exe`).
   - CMake (whisper.cpp; bundled with the VS C++ workload) and LLVM/clang (`bindgen` in whisper-rs-sys; `winget install LLVM.LLVM`, set `LIBCLANG_PATH`).
   - Node.js 18+.
   - WebView2 Runtime (preinstalled on Windows 11).
2. Build the front-end:
   ```powershell
   cd apps\murmur-windows
   npm --prefix ui ci
   npm --prefix ui run build
   ```
3. Build the AI cleanup plugin (optional; skip it and AI cleanup reports "engine missing"):
   ```powershell
   cd ..\..                                  # repo root
   cargo build --release -p murmur-llm          # -> target\release\murmur_llm.dll
   cd apps\murmur-windows
   ```
   llama-cpp-sys-2 needs CMake, clang (`LIBCLANG_PATH`) and MSVC, like whisper. It is built with OpenMP, so `vcomp140.dll` (Visual C++ Redistributable) must be present on the target PC.
   For the GPU build, install the [Vulkan SDK](https://vulkan.lunarg.com/sdk/home#windows) (sets `VULKAN_SDK`; CI uses the version in `.github/workflows/windows-build.yml`), then `cargo build --release -p murmur-llm --features vulkan` and copy `target\release\murmur_llm.dll` as `murmur_llm_vulkan.dll` next to the exe.
4. Run it:
   ```powershell
   cargo run --features app
   copy ..\..\target\release\murmur_llm.dll target\debug\   # plugin next to the exe
   ```
   Optionally install the CLI first (`cargo install tauri-cli --version "^2"`); then `cargo tauri dev`, or for an NSIS installer in `target\release\bundle\nsis\` that ships the plugin next to the exe:
   ```powershell
   cargo tauri build --config tauri.llm.conf.json
   ```
   (Plain `cargo tauri build` builds an installer without AI cleanup.)
5. First launch opens Settings, because there is no `prefs.json` yet.
   - The tray icon lives in the notification area.
   - Copy a model to `%APPDATA%\Murmur\models\ggml-base.bin` (see above). The tray menu's first line says "Speech model: ggml-base.bin" once it is loaded.
   - Hold Right Alt in Notepad and speak. When you release, the transcript is pasted.

### Manual verification checklist (needs real Windows; not covered by tests)

- [ ] Hold Right Alt: the start sound plays, the pill grows to 73x30, and the bars follow your voice.
- [ ] Releasing pastes into Notepad, Word, Chrome and Slack.
- [ ] Ctrl+Win+Space or a double-tap locks: the 102.5x30 pill shows ✕/✓.
- [ ] Clicking ✓ pastes, clicking ✕ cancels, and neither click moves focus or the caret out of the target app (WebView2 + `WS_EX_NOACTIVATE`); clicks next to the pill still reach the app below.
- [ ] The live transcript appears above the pill while speaking (Settings → "Show live transcript").
- [ ] Shift+Alt+Z pastes the last transcript again (also after a restart, unless history retention is "Never").
- [ ] Without a model file: tray line "⚠ Speech model missing", Settings opens, and Right Alt ends in an error pill naming the path.
- [ ] `%APPDATA%\Murmur\history.sqlite` gains a row per dictation; retention "Never" empties it.
- [ ] The same chord stops a locked dictation.
- [ ] Esc cancels, and Esc is not delivered to the app while dictating.
- [ ] Releasing Win after a chord does **not** open the Start menu.
- [ ] Ctrl+Win+Left still switches desktops and aborts dictation.
- [ ] Push-to-talk `Right Alt` (the default), on a layout with AltGr (e.g. Polish or German) and on US: the start sound plays at once on Right Alt down; holding it dictates and releasing pastes into Notepad; afterwards typing `s` gives `s` (no stuck Ctrl or Alt: not Ctrl+S, not an AltGr letter), the menu bar of Notepad/Explorer is not focused, and Left Alt / Alt+Tab never start dictation. A quick double tap locks hands-free; a single tap is dismissed and pastes nothing. Right Alt+E types a plain `e` and cancels the dictation; Left Ctrl+Left Alt+E still types the AltGr letter (e.g. `ę` / `€`). Hold Right Alt for 10 s while speaking, and hold Right Alt, then Ctrl+Win, for 5 s (Command): neither ends early.
- [ ] After a paste, the old clipboard is back within about 0.5 s (3 s in Outlook/Word/WhatsApp).
- [ ] Win+V history does not contain the dictated text.
- [ ] Dictating into an elevated window (admin cmd) shows the "runs as administrator" error and leaves the text on the clipboard.
- [ ] Hook watchdog: after forcing a hook timeout (e.g. `HKCU\Control Panel\Desktop\LowLevelHooksTimeout` = 1 and a debugger break in `hook_proc`), shortcuts work again within ~2 s of typing ("re-installing" on stderr).
- [ ] Other apps' audio is muted while dictating and restored afterwards.
- [ ] A volume you change mid-dictation is kept.
- [ ] The pill never takes focus, never shows in Alt+Tab, and is click-through.
- [ ] The UIA context reaches the core: check `StubCore::last_context` in a debugger, or log it in `core_adapter`.
- [ ] Unplugging the mic during capture leaves an error pill, not a stuck "listening" pill.
- [ ] "Launch at login" writes `HKCU\…\Run\Murmur`.
- [ ] Shift+Alt+X puts the last transcript on the clipboard (no paste); Ctrl+V in Notepad shows it.
- [ ] Command Mode with AI cleanup ready: select "hey cant make it tmrw" in Notepad, Word and a Chrome text box, hold Ctrl+Win+Alt, say "make this more formal", release → the orange pill spins, then the selection is replaced by a formal sentence (no "Sure, here…", no quotes); Ctrl+V afterwards gives your old clipboard; History shows the instruction and result.
- [ ] Command Mode with nothing selected: "write a two-line thank-you note" is typed at the cursor.
- [ ] Command Mode with AI cleanup off and no cloud cleanup: error sound, pill "Command Mode needs AI…", the selection is untouched. Esc while the pill spins: nothing is pasted.
- [ ] Command Mode in an app without UI Automation text (e.g. a terminal or an Electron editor): the Ctrl+C fallback reads the selection and the clipboard is restored.
- [ ] AI cleanup off (default): tray "AI cleanup: off", results unchanged.
- [ ] AI cleanup on without `murmur_llm.dll`: tray "⚠ AI cleanup engine (murmur_llm.dll) missing", dictation still pastes.
- [ ] AI cleanup on with the DLL + Qwen 0.5B GGUF: tray goes "loading…" → "AI cleanup: qwen2.5-0.5b…"; dictation works during the load; afterwards "um so i think we should uh meet tomorrow" pastes cleaned up, and History shows "AI edited".
- [ ] The NSIS installer built with `--config tauri.llm.conf.json` puts `murmur_llm.dll` beside `Murmur.exe`, and AI cleanup loads on a PC without Rust/VS (only the VC++ redistributable).
- [ ] Per-app styles: defaults → a WhatsApp / Slack dictation ends without a final period, Outlook keeps it; with Personal = Very casual and AI cleanup on, WhatsApp gives lowercase without a final period; Email stays formal.
- [ ] Style per app: dictate into Notepad, open AI cleanup → *Add* lists Notepad; add it as Personal → Save → a Notepad dictation ends without a final period. An old prefs.json with `app_buckets` opens as rows and saves back with the same keys; adding the same app twice says "Already in the list".
- [ ] Cleanup level: an old prefs.json with `"cleanup_level":"light","spoken_cleanup":false` still formats: "comma" becomes ","; Advanced has no *Formatting rules first* switch.
- [ ] Debug log line has `"style":"casual"` for WhatsApp and `"llm"` (`llm_skipped_clean` with AI on and an already clean dictation).
- [ ] Insights tab: after a dictation the numbers and today's bar update without reopening; Delete all in History leaves them; Reset stats (confirm) zeroes them; a first start with existing History shows its totals.
- [ ] History tab: search filters, Copy, Re-paste (Settings hides, text lands in the previously focused app), Delete, Delete all (second click), retention change prunes.
- [ ] Undo AI edit: the diff shows removed/added words; "Re-paste original" inserts the raw ASR text.
- [ ] Learn from edits: dictate "I use cora note daily" into Notepad, fix it to "Korra Note" within ~45 s, click elsewhere → tray "1 dictionary suggestion…"; Dictionary tab lists it; nothing was added until "Add word". Same in Chrome (textarea), Word and Slack.
- [ ] Quick note: tray → Notes… (and a set *Open Notes* shortcut) opens it focused; Right Alt dictation lands at the caret; editing it adds no dictionary suggestion and Settings → AI cleanup → *Add* doesn't list Murmur; Quit, start again, reopen → text is there (`%APPDATA%\Murmur\notes\scratchpad.txt`; an old `Murmur\scratchpad.txt` from before Notes was moved there); Copy all → Ctrl+V in Notepad gives the full text; Clear → Undo clear restores it.
- [ ] Notes: tray → Notes… lists the Quick note; New note ×3 with text, Quit, start again → all 4 there with content (`%APPDATA%\Murmur\notes\*.txt`); search finds a word from a body line; Pin moves a note to the top and survives a restart; Export… .md lands in Downloads (a second export is `(2)`); Delete twice removes the `.txt`; a set *New note + dictate* shortcut from Notepad opens a new note in front and the hands-free dictation lands in it (not in Notepad); a `.txt` copied into `notes\` by hand is listed.
- [ ] Back up & restore (Settings › Data and privacy): back up → "Saved. Keep it private."; change a setting, a note and History; with a note's window open and typed into, Restore that file → Murmur restarts by itself, Settings opens with "Restored." and all three are as in the file. The tray has one Murmur. Again with `%APPDATA%\Murmur\notes\index.json` held open by another program that locks it → "Nothing was restored: notes: …" and the data as before. During a dictation it says to finish first.
- [ ] Learn from edits ignores password fields, and a chat message sent with "press enter".
- [ ] Dictionary editor: add/edit/delete rows, snippet with a multi-line body, Save; export writes `Downloads\murmur-dictionary.json`; importing that file (merge) changes nothing; importing the Android app's export works.
- [ ] Dictating into silence shows "No speech heard" above the pill for ~1.5 s, with no error sound.
- [ ] (2 min) Live transcription (D22, always on since D114): dictate ~30 s with pauses → text appears ≈ 0.5-1 s after release; the debug line shows `segments` ≥ 2 and `pre_asr_ms` > 0. Settings → Speech to text has no switch for it. With the cloud engine first, the same dictation shows `segments` 0 (one upload at release).
- [ ] Settings → AI cleanup: Light → Advanced has no formatting-rules switch and "comma" becomes "," (D199); Engine = Parakeet with the model folder in `models\` (parakeet build) → tray shows the folder name and jfk-style speech pastes.

- [ ] Debug log: Data and privacy → tick "Debug log (includes transcripts)", dictate into Notepad → the count says 1 entry, Open log folder shows `dictations.jsonl` with `"mode":"hold"`, `"insert":{"outcome":"inserted",…}`, `"target":"notepad.exe"`; stop the server and dictate (server-first) → `"fallback":"connect_failed"`; untick → the delete prompt appears, Delete → the file is gone; dictate again → no file.

#### Murmur server / hybrid mode (needs a `murmur-server` on the LAN or a VPN)

- [ ] Hybrid build: Murmur server page is visible; Settings has no Developer page (D138); header line no longer says "nothing is sent over the network".
- [ ] Host field: `ftp://1.2.3.4`, `https://box/path`, `1.2.3.4:7313`, `256.1.1.1`, `my box` each show an inline error and disable Save / Test connection; `100.64.0.10`, `[fd7a:115c:a1e0::1]`, `mybox.local` are accepted (brackets dropped on save). Port 0 / 70000 rejected.
- [ ] Any host (`example.com`, `203.0.113.5`, 100.x, 192.168.x) is accepted with or without a scheme: `https://` or `wss://` encrypts; without one the page notes "Unencrypted: …" (D138).
- [ ] Murmur key: Show / Paste / Clear work; a 10-char key is rejected; after Save, `prefs.json` contains `token_dpapi` and **not** the key's text; copying `prefs.json` to another Windows account leaves the key empty there.
- [ ] Test connection with the server up: "OK · median N ms (a-b) · murmur-server 0.2.0+1a2b3c4 · parakeet" (version + commit, D26); with a wrong key: "auth_failed … Murmur key rejected"; with the server stopped: "connect_failed … is murmur-server running / LAN or VPN up?".
- [ ] Test a dictation: "EMPTY (no_speech) via server"; with the server stopped: "via client (fallback: connect_failed)".
- [ ] Both toggles on, server up: dictate in Notepad → History details say your server; the pill shows no S/L badge (D138).
- [ ] `systemctl stop murmur-server` (or disconnect the VPN), dictate again → text still pastes (local), History details say this PC; the next dictation within 5 s shows `circuit_open` and does not wait for the connect timeout; "Reset circuit" clears it.
- [ ] Kill the server mid-dictation (hold Right Alt, stop it, keep speaking, release): the whole utterance pastes, nothing from before the kill is lost.
- [ ] Allow client off + server down → error pill "Server unreachable (…)"; Allow server off → dictation never opens a connection (check with `netstat -n` / Resource Monitor); both off → "Dictation disabled — turn on an engine under Settings → Speech to text".
- [ ] Changing toggles / host and pressing Save takes effect on the next dictation without restarting; the local model is not reloaded (tray line unchanged).
- [ ] Route order "Move up" (client first) with both on → dictation runs on this PC even with the server up.
- [ ] Client-only build (`--no-default-features --features local,app`): Murmur server page hidden; `murmur-windows.exe` has no ws/tls code (`cargo tree -e normal --no-default-features --features local,app | findstr tungstenite` prints nothing).
- [ ] Server-only build (`--no-default-features --features remote,app`): starts without any model file or `murmur_llm.dll`, tray says "Speech: your murmur-server"; dictation works through the server; Allow client is disabled ("not in this build").

#### OpenRouter (needs internet and a real OpenRouter key)

- [ ] Default build: the OpenRouter tab is shown; the client-only build has none, and its exe has no reqwest/rustls (`cargo tree … --features local,app | findstr reqwest` prints nothing).
- [ ] Upgrade from a D18 build with a Groq provider active: the OpenRouter tab has a badge and the notice "Cloud speech-to-text now uses OpenRouter only. Groq was removed and its key deleted. …"; Credential Manager no longer lists `murmur/cloud/groq-1`; cloud STT is off. OK hides the notice for good.
- [ ] Paste a key, Save key: Credential Manager lists `murmur/cloud/openrouter`; `prefs.json` contains no key text; reopening Settings shows `Key set: ••••abcd` only. Check key shows the credit limit (or the "no credit limit" warning).
- [ ] Opening the tab fetches the model list once (header "Updated …"); with the network off it says "Cached …" or "Offline list from 2026-10-24". Search "whisper", toggle ZDR only / Fast / Chat audio; pick a chat-audio model → the paraphrase warning; type a custom id `elevenlabs/scribe-v2` → Use.
- [ ] Speech-to-text Test: `OK · "And so, my fellow Americans" · N ms · $…`; with a wrong key `auth_failed — key rejected`; with the network off `connect_failed — can't reach openrouter.ai`.
- [ ] Tick "Transcribe with OpenRouter" → consent dialog "Send audio to OpenRouter?"; Cancel unticks it; accept, dictate in Notepad → text pastes, pill shows **C** (tooltip "Sent to OpenRouter"), Active engine row `cloud · OpenRouter · openai/whisper-large-v3-turbo · $0.000…`, Usage "Speech $…".
- [ ] Tick "Clean up text with OpenRouter" → its own consent dialog (text, not voice); Test cleans the sample sentence; dictate a messy sentence → Active engine row `AI cleaned · OpenRouter · meta-llama/llama-3.3-70b-instruct · $…`, Usage "Cleanup $…"; a clean sentence gives "AI not needed (already clean)".
- [ ] Turn "Zero-retention providers only" off → confirm dialog; pick a model without ZDR with it on → "Cloud STT failed (no zero-retention provider serves this model); used this PC".
- [ ] Clear key → next dictation still pastes (local), bubble "Cloud STT failed (set a key and accept the consent); used this PC".
- [ ] Monthly budget below this month's cost → "Cloud STT failed (monthly budget reached); used this PC"; cleanup falls back to this PC / the formatted text.
- [ ] Quit and restart: usage counters and the key are unchanged.
- [ ] Notetaker hidden (D51): the tray has no meeting line, the sidebar's Notetaker shows the "Coming later" page, Shortcuts has no meeting shortcut row, Speech to text has no Meetings group. The two Meetings checks below need it switched on.
- [ ] Meetings: in a call, tray "Start meeting recording" → the Murmur bar shows "Recording meeting · 0:0x"; speak, let the other side speak; tray "■ Stop meeting recording" → the Meetings page shows "Transcribing… n%", then Me / Others turns in order. Dictate (Right Alt) during the transcription: it pastes as fast as usual.
- [ ] Speaker labels: Settings → Speech to text → Advanced → *Speaker labels* → Download, then record a call with two or more others → their turns say Speaker 1, Speaker 2, …; Task Manager shows a second `murmur-windows.exe` for a few seconds per minute of call, idle while you dictate and gone after. Delete the model, transcribe again → Others.
- [ ] Speaker names: click Speaker 1 in that transcript, type a name, Enter → all their lines have it, and Copy transcript too; Regenerate → the summary uses it. Pick another language in the page's menu → it asks before the names go.
- [ ] Ask: on the meeting's Ask tab type a question it answers, Enter → the answer appears under the box; ask one it doesn't cover → it says so. Ask a third and Cancel → nothing new, the question stays in the box. Dictate while one is answered → the dictation comes first. Restart Murmur → the answers are still there
- [ ] Meetings with nothing playing: the Others track stays silent, the transcript is Me only with the "No sound from the PC" note. After a 4th meeting only the newest 3 have `.wav` files in `%APPDATA%\Murmur\meetings\`.

## Known gaps / v1 limitations

- OpenRouter (D28): the **C** badge appears after the commit (like S/L); while recording the line above the pill names OpenRouter and the model. Cloud cleanup never runs on dictations served by your own server (it keeps its own AI). No "Connect with OpenRouter" (OAuth) yet: the key is pasted. HTTPS uses webpki roots, so a corporate TLS-inspection CA in the Windows store is not trusted.
- Hands-free auto-stop (D19) applies to dictations *started* hands-free (Ctrl+Win+Space). A push-to-talk dictation locked later (double tap, or Space added to the chord) has no endpoint, because the router fixes `endpoint_silence_ms` at session start; stop it with the key or ✓.
- Paste target (S13): the guard compares the foreground window (HWND + process) with the one at dictation start; switching tabs *inside* the same window (browser tabs) is not detected. The password-field re-check needs UI Automation to answer within 300 ms; otherwise only the window check applies.
- Command Mode: in controls without UI Automation TextPattern the selection is read with Ctrl+C, and editors that copy the whole line when nothing is selected (VS Code) make an empty selection look like that line: the result is then pasted at the cursor, not over the line. Commands never run on your own `murmur-server` (the server route has no LLM endpoint for them); answers are capped by the cleanup output budget (about 230 tokens for a short selection, 430 when generating). A saved instruction is a plugin run on the selection (D189, D190).
- Plugins on selected text (D190): a tap on a plugin's shortcut reads the selection like Command Mode (UI Automation, else Ctrl+C). Held, the mic buffers locally (no sound, no server) while UI Automation alone looks for a selection for up to 300 ms, then the dictation starts with that audio; in a control without TextPattern (some Electron and Java apps) a held shortcut finds nothing and stays a dictation, so tap it there. A tap with nothing selected says so; Auto's shortcut never runs on a selection.
- Clipboard privacy formats (S14) are honoured by Windows' own history/cloud sync; third-party clipboard managers that ignore `ExcludeClipboardContentFromMonitorProcessing` still see the text.

- Hands-free ✕/✓ use a 30 ms cursor poll that toggles click-through over the pill (not `setShape`). A click in the first ~30 ms after the cursor arrives can fall through.
- There is no delayed clipboard rendering (`WM_RENDERFORMAT`). The immediate path is used with a sequence-number guard.
- RTF and file-drop clipboard contents **are** preserved on purpose: dropping them would lose what the user had copied.
- The UIPI pre-check compares token integrity levels only. UIAccess targets and protected processes (level unreadable) fall through to the normal paste.
- The hook watchdog probes only while the user is active and at most every 5 s, so a dead hook is noticed after the next input, not instantly.
- There is no mouse-button shortcut (`WH_MOUSE_LL`) and no Caps Lock single-key shortcut.
- Learn-from-edits polls (default every 250 ms for 45 s, plus one last read when focus leaves; D110) instead of subscribing to UIA `TextChanged` events, and uses no local LLM to vet candidates ("is this a proper noun?"): murmur-core's alignment filters plus the user's explicit accept do that job. Controls without TextPattern/ValuePattern (some Electron/canvas editors) are not watched.
- LLM cleanup load is 10-50 s on CPU and quality with the default 1.5B model is 8/8 on the core's messy-dictation set (74 % on the 88-suite; the old 0.5B default: 4/8, 43 %, ~2x faster); see `docs/core-architecture.md`.
- "Re-paste" from the History tab hides Settings and pastes into whatever window Windows activates next (normally the one used before Settings).
- Cue sounds are synthesised tones; see [Custom sounds](#custom-sounds) to use your own.

## murmur-core integration

`Cargo.toml` takes `murmur-core = { path = "../../crates/murmur-core" }`; the crate
stays a standalone workspace (Tauri/Win32 deps stay out of the core lockfile).
`src/core_adapter.rs` maps the shell's API types onto murmur-core's:

* `SessionConfig`: the ordered `[{word, replacement, isSnippet}]` list, languages, styles (strings → `Style`), cleanup level, raw mode, `max_samples` from the 20-min policy, `platform: windows`, `partial_interval_ms` from the live-preview pref.
* `FieldContext`: exe stem as `app_id`, URL host, `AppKind`/`StyleBucket` → `AppCategory`, before/selected/after.
* `CommitResult`: `FORMATTED`/`RAW_TRANSCRIPT` paste the core's `segments` plan (text runs, Tab/Break, trailing Enter for spoken "press enter"; `press_enter` itself is not read), history keeps `plain_text`; `EMPTY` pastes nothing (`empty_reason: no_speech` shows "No speech heard"), `ERROR` shows the error pill; `route` (router) says which engine ran.

Requests for core changes go to `docs/core-change-requests.md` (the core is
developed on another branch).
