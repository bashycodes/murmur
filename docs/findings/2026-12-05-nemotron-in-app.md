# Nemotron streaming in the Windows app (2026-12-05, D140)

> **Removed (D145).** Nemotron was taken out of the app after the owner's
> real-use check: `2026-12-05-nemotron-vs-parakeet-owner-check.md`.

Question: does NVIDIA's Nemotron speech streaming model run as a local
model in the Windows app, next to Parakeet, without problems? And how does
it compare?

## Model

* `csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-560ms-int8-2026-04-25`
  at commit `52056fdc…`: the sherpa-onnx int8 export of
  `nvidia/nemotron-speech-streaming-en-0.6b`, 560 ms chunks. It is the variant
  the 2026-10-23 survey measured (`docs/proposals/stt-model-survey.md`).
* 4 files, 661,919,416 bytes (≈ 662 MB). The SHA-256 of each file was checked
  after one download. The onnx hashes equal the HF LFS ids. `tokens.txt` is
  byte-identical to Parakeet-unified's.
* NVIDIA Open Model License (model card). The export repo declares no licence.
* sherpa-onnx 1.13.8, the version the repo links, runs it as an online
  (streaming) transducer. No sherpa upgrade was needed.

## What sherpa 1.13.8 does with it

* The encoder metadata says `model_type = EncDecHybridRNNTCTCBPEModel`.
  sherpa takes it as `OnlineRecognizerTransducerNeMoImpl` (the decoder has 2
  outputs).
* That implementation knows only `greedy_search`. Any other decoding method
  makes it **call `exit(-1)`** (`online-recognizer-transducer-nemo-impl.h`).
  `OnlineEngine` used to build a beam (hotwords) recognizer for every online
  model, so loading Nemotron through it would have killed the app.
  Fix: beam search only for the known icefall types. Nemotron therefore has no
  dictionary hotwords.

## Setup

* The test runs on Linux through the Windows shell's own path:
  `MurmurCoreAdapter::load(ModelSpec)` (the async load a Settings change
  starts), then `Controller` hotkey → push audio → commit → paste
  (`apps/murmur-windows/tests/core_integration.rs`,
  `real_nemotron_dictates_and_switches_models`).
* 4 threads. Debug build of the shell; sherpa and onnxruntime are release libs.
  This 8-thread box was shared with other jobs (load average 2-9), so the times
  are comparable within one run only.
* Clips: 10 invented dictation sentences, Kokoro en v0.19 TTS, one voice each,
  resampled to 16 kHz, 4.8-5.9 s each
  (`tools/probes/prototypes/nemotron_in_app_2026_12_05/make_clips.py`).
  Plus one 59.5 s dictation made of all ten, with 1.3 s pauses between them.
  The repo's LibriSpeech set was not used: its 346 MB tarball was not on disk,
  and fetching it would have gone past the download budget.
* WER: lowercase words, punctuation dropped, on the pasted text.
* release→paste: wall time from key release to the paste.
  `MURMUR_REALTIME=1` feeds the long clip at speaking pace, so D22 can decode
  pieces while the user "speaks".
* Parakeet = TDT 0.6B v2 int8, the default decoding (`Auto`).

## Results (final run, real-time feed for the long clip)

| | Nemotron 560 ms int8 | Parakeet TDT v2 int8 |
|---|---|---|
| WER, 10 short clips | 16.8% (24/143) | 12.6% (18/143) |
| WER, 59.5 s dictation | 14.0% (20/143) | 13.3% (19/143) |
| release→paste, 5 s clip (median) | ≈ 1.75 s (ratio ≈ 0.32) | ≈ 0.46 s |
| release→paste, 59.5 s dictation (whole-buffer build, see below) | 16.5 s | 0.23 s |
| load (cold / warm cache) | 3-18 s | 8-12 s |
| process RSS after load | ≈ 890 MB | ≈ 2.15 GB (two recognizers) |

* The TTS voices are hard for both models: Kokoro mispronounces some words,
  for example "latest" → "lettuce" in both. So the absolute WERs are high.
  The gap holds, though: Nemotron made more errors on 5 of the 10 clips and
  fewer on 2 of them.
* This is close to the survey's "≈ 2× the errors" on LibriSpeech (2.2% vs
  1.15%). On the model's own LibriSpeech test clip, Nemotron is word-perfect
  (`murmur-asr-sherpa` test `nemotron_is_greedy_only_and_transcribes`).
* **Runtime switching works.** The test switches Nemotron → Parakeet →
  Nemotron through the async load, and each one dictates right after. RSS
  stays at the earlier peak after switching back (2.1 GB): the allocator keeps
  the freed pages. It does not grow on a second switch.

## Why Nemotron is slower in this app, not faster

The survey's "faster" figure (0.15-0.33 s after release, at any length) needs
audio fed into the streaming recognizer **while the user speaks**. The app's
pipeline gives an engine the audio only as whole buffers. `SherpaOnlineAsr`
feeds each buffer in one go plus 1.5 s of silence. At an RTF of ≈ 0.3, a
decode therefore runs after release and costs about a third of the dictation
length.

D22 segmenting with its usual 4 s pieces made it worse. Each pause cut adds
a piece decode and a ≈ 10 s bridge decode. At Nemotron's RTF these fell
behind live speech: the 59.5 s dictation took **55.5 s** from release to
paste. Decoding the whole buffer at commit instead took 17.0 s, but that
grows with length: a 20-minute dictation would wait about 6 minutes.

What shipped: a NeMo online model asks for pieces of at least 30 s
(`AsrEngine::min_segment_ms`, `NEMO_MIN_SEGMENT_MS`). A 30 s piece plus its
bridge costs ≈ 0.4 × 30 s at RTF 0.3, so pieces keep up with speech, and at
release only the last ≈ 30-40 s is left to decode.

Measured on a 119 s dictation fed at speaking pace (every clip twice; second
run, box load ≈ 3):

| | Nemotron, 30 s pieces | Parakeet |
|---|---|---|
| release→paste | **7.4 s** | 0.44 s |
| WER | 12.6% (36/286) | 12.9% (37/286) |

The longer pieces cost no accuracy on that dictation. If the wait after
release passes 3 s, the pill shows "Transcribing…". The zipformer keeps the
session's pieces: it runs at an RTF of 0.05.

The Notetaker (`app.rs` `setup_meetings`, the same model on half the
threads) cuts meetings into chunks of at most 30 s (`MeetingParams::max_ms`).
Each chunk is one session on the same greedy-only engine, so it can neither
hit the sherpa exit nor run one hours-long decode. It is about 3-4× slower
than Parakeet, though.

A sub-second wait at any length needs a live `OnlineStream` from `push_audio`.
That is the survey's "new online engine" (streaming proposal, Phase 4), a
change to murmur-core's session engine. It is not done here.

## Not verified

* Real Windows: none of this ran there. These are not covered:
  * the sherpa DLL bundle loading this model;
  * the download dialog;
  * load time and speed on the laptop's CPU.
* The Windows CI clippy set `app,parakeet` needs Windows (Tauri, sherpa DLLs).
  On Linux the following ran:
  * `cargo clippy --all-targets --features parakeet`, host;
  * the MSVC cross-check of `app,local-engine,remote,cloud,download,webhook`,
    which has no sherpa.
