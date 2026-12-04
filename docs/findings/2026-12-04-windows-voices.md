# 2026-12-04: better Read aloud voices on Windows (research)

**Question.** The owner finds every Windows voice in Read aloud bad on a Windows 11
laptop. Which better voices can Read aloud use, at what cost, and which should we
build first? The phone and own-server voices were not named as a problem.

**Answer.** Read aloud on Windows uses the WinRT OneCore voices. The laptop has only
the three 2012-era voices: David, Zira and Mark, en-US. The Windows 11 natural voices
(Aria, Jenny, Guy) have no API for other apps. The only way in is an unofficial hack,
which we can't ship. The best path is a neural voice on **murmur-server**, served at
an OpenAI-shaped `/v1/audio/speech` that the app already knows how to play. Measured
on the server's own CPU (i7-6700, no GPU), three candidates read a sentence faster
than real time: Supertonic 3, Kokoro fp32 and Pocket TTS. None of the small
permissive models speaks Hebrew, so Hebrew stays on the device voice, as the owner
decided on 2026-12-03.

## 1. The engine Read aloud uses today

`apps/murmur-windows/src/tts.rs` uses WinRT `Windows.Media.SpeechSynthesis.SpeechSynthesizer`,
which writes into a `MediaPlayer` (crate `windows` 0.58, feature `Media_SpeechSynthesis`).
It does not use SAPI 5. The voice list is `SpeechSynthesizer::AllVoices`, which holds
the OneCore voices (`HKLM\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens`). With
the own AI server's speech model set, `murmur_cloud::custom::speech` sends
`POST {base}/audio/speech` one sentence chunk at a time (`murmur_core::read_aloud`,
up to 300 characters). The body is OpenAI's shape: `model`, `input`,
`response_format: "mp3"`, `speed` and an optional `voice`. The connect budget is
700 ms and each chunk has 8 s. `play_audio` plays the bytes as `audio/mpeg`. When
the call fails, the system voice reads instead.

The laptop, read over SSH with `tools/probes/prototypes/windows_voices_2026_12_04/list-voices.ps1`
(read-only, nothing played):

| store | voices |
|---|---|
| SAPI 5 (`Speech\Voices\Tokens`, also WOW6432Node) | David Desktop, Zira Desktop (en-US) |
| OneCore (`Speech_OneCore\Voices\Tokens`) = what Read aloud lists | David, Zira, Mark (en-US) |
| Narrator natural voices (`MicrosoftWindows.Voice.*` packages) | none installed |
| Hebrew voice | none |

The laptop runs Windows 11 on a Core Ultra 9 288V with 32 GB of
RAM. So "all the Windows voices sound bad" means these three voices. They are the
oldest Microsoft voices still shipped. Adding more of the same family (en-GB, or the
Hebrew voice "Asaf") through Settings → Time & language → Speech costs nothing.
Read aloud would list them, but they sound no better.

## 2. The Windows 11 natural voices

- **No official API.** Microsoft documents `Windows.Media.SpeechSynthesis` and
  SAPI 5.4 for apps. The natural voices are installed for Narrator ("Add natural
  voices") and are not registered as OneCore or SAPI tokens. As of 2024 they were
  usable only in Narrator, by no first-party or third-party app. Nothing newer
  that we found changes that.
- **NaturalVoiceSAPIAdapter** (MIT, gexgd0419) is a SAPI 5 engine that exposes
  the Narrator voices, Edge's online "Read aloud" voices and Azure voices. Its
  README calls itself "more like a hack than a proper solution". It uses
  encryption keys taken from system files, and it says Microsoft does not allow
  third-party apps to use these voices, so the adapter can stop working after any
  update. The newest Narrator voices have already stopped working with it. It
  registers SAPI 5 voices only, so our app, which uses WinRT, would not see them
  without a second SAPI code path.
- **Licence and legal terms.** The voices come under the Windows licence terms as
  a Narrator feature. Decrypting them with extracted keys, or calling Edge's
  private Read aloud endpoint (the `edge-tts` approach), is unlicensed use of a
  Microsoft service and may count as circumvention. **Not for a shipped app.** The
  supported way to get the same voices is **Azure AI Speech**, which is paid and is
  a cloud service: Aria, Jenny, Guy, and Hebrew Hila and Avri.

## 3. Neural TTS on murmur-server

Measured on this box, which is the home server: i7-6700, 4 cores and 8 threads,
AVX2, no GPU. The load average was about 2–3 from other work, so the numbers are a
loaded-server figure. Runtime: `sherpa-onnx` 2.0.3 (pip), 4 threads, best of 3 runs.
Probe: `tools/probes/prototypes/windows_voices_2026_12_04/bench_tts.py`. Text: two
made-up English sentences (128 characters). "First sentence" is Read aloud's first
chunk, so it is the wait before speech starts. RTF is synthesis time divided by
audio length; below 1 is faster than real time.

| model | files | RAM (process) | first sentence | 2 sentences | RTF | Hebrew |
|---|---|---|---|---|---|---|
| **Supertonic 3** int8 (44.1 kHz) | 139 MB | ~285 MB | **0.81 s** (4.1 s audio) | 1.37 s / 8.4 s | **0.16–0.20** | no: 31 languages, refuses `he` |
| **Kokoro-82M v0.19 fp32** | 354 MB | ~630 MB | 1.76 s (3.5 s audio) | 3.67 s / 6.9 s | 0.50–0.54 | no |
| Kokoro-82M v1.1 int8 (multi-lang) | 207 MB | — | 3.33 s (2.9 s audio) | 6.98 s / 6.0 s | **1.17** (slower than real time) | no |
| **Pocket TTS** int8 (Kyutai, 100M) | 194 MB | ~605 MB | 1.18 s (3.0 s audio) | 2.47 s / 5.7 s | 0.39–0.43 | no (English) |
| Chatterbox Multilingual (0.5B) | ~1.5 GB ONNX (q4 LM) | — | not run (over the 1 GB download budget) | — | expected > 1 on this CPU | **yes** (23 languages) |

Notes from the runs:

- **int8 Kokoro is twice as slow as fp32 on this CPU.** The i7-6700 has AVX2 but no
  VNNI, so int8 matmuls gain nothing. Use fp32 on the server.
- **Kokoro in sherpa-onnx ≥ 2.0 is lexicon-only.** Since v2.0.0 sherpa-onnx no
  longer uses espeak-ng: the library warns "espeak-ng is no longer used", and the
  v0.19 model refused to run without a lexicon. A word that is not in the lexicon
  is **skipped**: "week's" was dropped from the sample. Names, jargon and typos
  would be dropped too. Fixing that needs a G2P for unknown words: misaki
  (Apache-2.0, Python) or a neural G2P.
- **Supertonic and Pocket need no phonemiser.** They read characters or text
  tokens, with no espeak and no lexicon. That is why they have no unknown-word
  hole.
- Supertonic's audio for the same text is about 40% longer: a slower default pace,
  or pauses. Read aloud's speed setting can correct it. **Listen before choosing**:
  quality reputation is not a number we measured.
- Hebrew: no permissive model under 1 GB was found. Kokoro (Apache-2.0) has no
  Hebrew. Supertonic 3 lists Arabic but not Hebrew. The Phonikud Piper voices and
  their dataset are **non-commercial** (CC-NC). Kokoro Hebrew fine-tunes
  (SASPEECH) inherit the broadcaster's dataset terms. MMS-TTS `heb` is
  CC-BY-NC-4.0. Chatterbox Multilingual (MIT) speaks Hebrew, with `dicta_onnx`
  adding the diacritics, but it is a 0.5B model and slow on this CPU.

**Quality reputation** (public reports, not measured here): Kokoro-82M led the
TTS Arena among open models in early 2025 and is the usual "small but natural"
pick. Supertonic 3 claims WER/CER competitive with much larger models. Pocket TTS
is Kyutai's CPU-first model and clones a voice from a few seconds of reference
audio. All three are far ahead of the David, Zira and Mark generation.

**D80 and the server.** D80 bans espeak-ng (GPL-3.0) and piper-phonemize in every
*shipped* artefact, and the container image is one of them: "Windows and
Linux/container use upstream's `-no-tts` libraries". So the ban covers the
server image we build, not only the apps. A program the owner runs next to the
server (a third-party image we don't build or ship) is outside D80. Kokoro itself
does not need espeak: upstream uses misaki, with espeak only as an *optional*
fallback for unknown words. sherpa-onnx ≥ 2.0 has no espeak at all. Caveat:
`tools/checks/no-tts-libs.sh` flags the 2.0.3 libraries as TTS builds. It matches
the new deprecation warning strings (`… external phonemizer (e.g. piper_phonemize)`),
not espeak code, so the check would need a tighter marker before any upgrade.

**Wiring.** murmur-server today serves the dictation stream, health, the model
library, the team dictionary and admin routes. It has no OpenAI-compatible
endpoints. The app reaches `/audio/speech` only on the **own AI server** (LiteLLM,
`Router::own_server_speech`), and the owner has none. So murmur-server would need to:

1. add `POST /v1/audio/speech` with the same body and auth as its other routes
   (the speech-server token), returning MP3, or WAV plus a one-line change to
   `play_audio`'s fixed `audio/mpeg`;
2. synthesise in process through sherpa-onnx's C API. That means moving the pinned
   sherpa-onnx from 1.13.8 (no-TTS) to ≥ 2.0 with TTS on, which also touches ASR on
   every platform. Or it means a sidecar process;
3. have the apps try murmur-server's speech when the speech server is reachable,
   before the system voice. That is a new route next to `own_server_speech`, and
   the server could advertise it in `hello_ok`.

## 4. A neural voice shipped in the Windows app

The same models can run on the laptop. The Core Ultra 9 288V is newer than the
i7-6700 and has AVX-VNNI. It was not measured, but it should be at least as fast:
expect Supertonic around 0.5 s for the first sentence.

| | Supertonic 3 int8 | Kokoro v0.19 fp32 | Pocket TTS int8 |
|---|---|---|---|
| download | 139 MB | 354 MB (+ G2P) | 194 MB |
| RAM | ~250 MB | ~600 MB | ~600 MB |
| licence | code MIT, **weights OpenRAIL-M** (use restrictions: `[FLAG]` in NOTICE, like Llama) | Apache-2.0 | code Apache-2.0, weights **CC-BY-4.0** (attribution) |
| espeak | none | none in sherpa ≥ 2.0, but unknown words are dropped | none |

The cost is the same sherpa-onnx ≥ 2.0 upgrade (the Windows app ships the `-no-tts`
1.13.8 libraries), a downloader entry (D31/D79 already handle model downloads, also
from the server's library), and a "Voice: built-in neural" choice in Read aloud. It
works offline and needs no server, but adds 140–350 MB per PC.

## 5. Cloud

| service | price | Hebrew | notes |
|---|---|---|---|
| OpenAI `tts-1` | $15 / 1M chars = **$0.015 per 1000 chars** | yes (accented) | what the "tts-1" setting names |
| OpenAI `tts-1-hd` | $30 / 1M chars = $0.03 per 1000 | yes | |
| OpenAI `gpt-4o-mini-tts` | $0.60 / 1M text tokens + $12 / 1M audio tokens (≈ $0.015 per audio minute, OpenAI's estimate) | yes | |
| OpenRouter `/api/v1/audio/speech` (since 2026-05) | per model | per model | OpenAI-shaped |
| Azure AI Speech neural | about $16 / 1M chars, 0.5M chars/month free (check current prices) | **yes** (he-IL Hila, Avri) | the official way to the Aria/Jenny family |

A 1000-character selection costs about 1.5 cents on `tts-1`.

**Consent.** On the user's own server, typing its address is the consent (D121,
amending D52/D85). The existing Speech model setting needs no new consent there.
OpenRouter is a third party: D52/D78 consent applies, and `own_server_speech`
deliberately refuses the OpenRouter host. So OpenRouter TTS would need code: a
route, the existing OpenRouter consent extended to "send the selection for read
aloud", and the refusal naming OpenRouter. Azure would need a new provider and its
own consent. Every cloud option sends the selected text off the PC, and the owner
has no own AI server today.

## Comparison

| option | quality | first-sentence latency | size | licence | Hebrew | cost | work needed |
|---|---|---|---|---|---|---|---|
| Today: OneCore David/Zira/Mark | poor (2012-era) | instant | 0 | Windows | none installed (Asaf can be added free, same quality) | 0 | none |
| Narrator natural voices via adapter | very good | local, fast | Windows feature | **unlicensed hack**, breaks on updates | — | 0 | not shippable |
| **murmur-server + Supertonic 3** | good (listen) | **0.8 s** on the i7-6700 | 139 MB, ~285 MB RAM | MIT + OpenRAIL-M `[FLAG]` | no | 0 | server endpoint, sherpa ≥ 2.0, app route |
| murmur-server + Kokoro fp32 | very good by reputation | 1.8 s | 354 MB, ~630 MB RAM | Apache-2.0 | no | 0 | same + a G2P for unknown words |
| murmur-server + Pocket TTS | good (listen) | 1.2 s | 194 MB, ~605 MB RAM | Apache-2.0 + CC-BY-4.0 | no | 0 | same, plus a reference voice clip |
| Shipped in the Windows app (Supertonic) | good | ~0.5 s (estimate) | +139 MB per PC | as above | no | 0 | sherpa ≥ 2.0 in the app, downloader, setting |
| Cloud `tts-1` via the existing setting | good | network + ~1 s | 0 | OpenAI terms | yes | $0.015 / 1000 chars | none with an own AI server; OpenRouter needs a route and consent |
| Azure neural | very good (the natural voices) | network | 0 | Azure terms | **yes** | ~$0.016 / 1000 chars | new provider and consent |

## Recommendation (ranked next steps)

1. **Owner listens** to the samples (paths below) and picks a voice family.
   Nothing else should be built before that.
2. **murmur-server `/v1/audio/speech`** with the chosen model: Supertonic 3 if
   speed and size win, Kokoro fp32 if quality wins (Kokoro also needs an
   unknown-word G2P). The apps try it when the speech server is reachable, then
   fall back to the system voice, as Read aloud already does for the own AI
   server. Hebrew keeps the device voice. First step: upgrade sherpa-onnx to
   ≥ 2.0 with TTS on and fix the `no-tts-libs.sh` false positive (as its own ticket:
   it touches ASR everywhere).
3. **Zero-code tip for now:** the voices available today will not get better. The
   Hebrew voice "Asaf" can be added in Windows Settings so Hebrew selections are
   read at all.
4. Later, if the laptop must read offline: ship the same model in the Windows app.
5. Not recommended: the Narrator-voice adapter or the Edge endpoint, which are
   unlicensed.

## Samples (not in the repo)

`~/.cache/murmur-voices/` on the server box, made-up text:

- `supertonic-t4.wav`, `supertonic-t4-first.wav`
- `kokoro-en-t4.wav`, `kokoro-en-t4-first.wav` (fp32; "week's" missing: lexicon OOV)
- `kokoro-t4.wav`, `kokoro-t4-first.wav` (v1.1 int8)
- `pocket-t4.wav`, `pocket-t4-first.wav` (reference voice: sherpa's `bria.wav` test clip)

Rerun: `tools/probes/prototypes/windows_voices_2026_12_04/fetch-models.sh NAME…`, then
`bench_tts.py [--first] kokoro-en supertonic pocket` with a venv that has
`sherpa-onnx soundfile numpy`. Check that `free -m` shows ≥ 4000 MB available.

## Open questions for the owner

- Which sample sounds right? This decides between Supertonic and Kokoro (and
  whether Kokoro's G2P work is worth it).
- Is OpenRAIL-M (Supertonic's weights, with use restrictions) acceptable in the
  server image, flagged like Llama?
- Server only, or also an offline voice shipped in the Windows app (+140–350 MB)?
- Hebrew: is the device voice enough (add "Asaf"), or is a cloud voice for Hebrew
  only (Azure or OpenAI, with consent and per-character cost) wanted?
- Is the RAM on the server box enough for one more resident model (~300–600 MB),
  given that Kokoro was parked for RAM on 2026-12-03?

Sources: Microsoft "Speech, voice, and conversation in Windows" (developer docs);
NaturalVoiceSAPIAdapter README; hexgrad/misaki README; Supertonic 3 README (in the
sherpa-onnx model archive); Kyutai Pocket TTS model card; Resemble AI Chatterbox
model card; OpenAI model pages for tts-1, tts-1-hd and gpt-4o-mini-tts; OpenRouter
TTS docs; Phonikud model cards.
