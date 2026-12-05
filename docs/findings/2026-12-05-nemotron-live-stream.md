# Nemotron fed while the user speaks (2026-12-05, D142)

> **Removed (D143).** Nemotron was taken out of the app after the owner's
> real-use check: `2026-12-05-nemotron-vs-parakeet-owner-check.md`.

Question: D140 made Nemotron a local model on Windows, but it pasted much
later than Parakeet (≈ 1.75 s after a 5 s clip, 7.4 s after two minutes),
because the session handed it finished pieces (30 s minimum) and decoded
the rest after release. Does feeding one sherpa online stream as the audio
is captured (streaming proposal, Phase 4) bring release→paste to the
≈ 0.2-0.3 s the 2026-10-23 survey measured, at any length?

## What changed

* `AsrEngine::live_stream(&req) -> Option<Box<dyn LiveStream>>`, default
  `None`. `LiveStream`: `accept(pcm)`, `decode_step()` (at most one chunk),
  `text()`, `finish(abort)`.
* The session worker opens the stream on its first tick once the language
  is known. Each tick (10 ms) feeds it the audio drained from the ring
  since the last tick and decodes **at most one** ready chunk, so a commit
  or cancel waits for one chunk (≈ 0.1-0.2 s) at most; a backlog (audio
  pushed at once: History Retry, the D58 re-run, Notetaker chunks) is worked
  off one chunk per tick, and `finish` decodes the rest inside the commit,
  where `asr_ms` counts it. The live preview is the stream's hypothesis.
  Capture only writes the ring (`push_audio`), so it never waits on a
  decode.
* Commit feeds the last audio and calls `finish`: tail silence,
  `input_finished`, decode the rest. It decodes the whole buffer as before
  when there is no stream (a commit before the first tick, a route change
  by language ID), when `finish` fails other than by cancel, when it
  returns nothing on speech the VAD found, and for quiet speech (below).
* Cancel and a newer session are handled between steps; a commit's cancel
  stops `finish` between chunks.
* `SherpaOnlineAsr` gives a stream only for a NeMo model, and is then not
  segmentable (no D22 pieces). The zipformer keeps whole-buffer decodes
  with hotwords. The 30 s piece minimum (`min_segment_ms`) is gone.
* NeMo tail padding 1.5 s → 0.6 s (`NEMO_TAIL_PADDING_S`).
* **Quiet speech.** The whole decode raises speech quieter than
  `vad::ASR_LEVEL_BELOW` (≈ -44 dBFS RMS) to a target peak; that gain needs
  the whole span, so it is not known while streaming. Commit computes it
  (`vad::asr_gain` on the VAD span) and, when it would raise the audio,
  drops the stream and decodes the levelled whole buffer: quiet dictations
  get D140's accuracy and its slower wait, never worse text.
* **murmur-server** loads the same engine for its `stt_nemotron` slot, so
  a server session on Nemotron now streams too: audio frames are pushed
  as they arrive, previews come from the stream, commit finishes it
  (`crates/murmur-server/tests/live_stream.rs`). Android has no Nemotron
  choice (no reference to it in `apps/murmur-android`).

## Setup

Same as D140 (`docs/findings/2026-12-05-nemotron-in-app.md`): the Windows
shell's own path on Linux, `MurmurCoreAdapter::load` then `Controller`
hotkey → push audio → release → paste
(`apps/murmur-windows/tests/core_integration.rs`,
`real_nemotron_dictates_and_switches_models`), 4 threads, debug shell,
release sherpa/onnxruntime libs, the same 10 Kokoro TTS clips (4.8-5.9 s)
and model pin. Long dictations: all ten clips with 0.5 s pauses (59.5 s),
and all ten twice (119 s). One change to the harness: `MURMUR_REALTIME=1`
now feeds **every** clip at speaking pace (40 ms pushes), not only the long
ones, because that is how the app captures; D140's short-clip numbers were
taken with each clip pushed at once. Box shared with other jobs (load
average 3-5).

## Results

Final run (`tools/probes/prototypes/nemotron_live_2026_12_05/run.sh`, box
load ≈ 3-5). Each dictation's wait is split with the shell's debug-log
line: **asr** = decode inside the core's commit, **post** = the rest of the
core's commit (includes `wait_ms`, the one chunk a commit may wait for),
**shell** = the rest of release→paste. Parakeet TDT v2 int8 ran in the same
process on the same clips, fed the same way.

| release→paste (asr + post + shell, ms) | Nemotron, live (D142) | Parakeet (D22 pieces) |
|---|---|---|
| 5 s clips, median of 10 | **196** (140 + 22 + 9) | 488 (462 + 10 + 13) |
| 59.5 s | **463** (138 + 237 + 88) | 251 (7 + 166 + 78) |
| 119 s | **480** (149 + 169 + 162) | 489 (14 + 330 + 145) |

* Nemotron's decode after release is flat: 0.11-0.33 s per dictation, 0.14
  s at 59.5 and 119 s. What grows on long dictations is the work after
  ASR on the long text (post + shell), and it is the same for Parakeet on
  the same clip (0.24-0.48 s on 59.5/119 s for both).
* On 5 s clips Nemotron now pastes before Parakeet, whose short clips are
  decoded at release (under D22's 4 s minimum piece).
* Two of the ten short clips waited 0.14-0.23 s in `post`: the commit
  arrived while a chunk was decoding (one chunk at most, by design).

WER (pasted text), same run:

| | Nemotron | Parakeet |
|---|---|---|
| 10 short clips | 16.8% (24/143) | 12.6% (18/143) |
| 59.5 s | 13.3% (19/143) | 13.3% (19/143) |
| 119 s | 12.9% (37/286) | 12.9% (37/286) |
| D140's set (short + 59.5 s) | **15.0%** (43/286; D140: 15.4%) | 12.9% |

Against D140, like for like:

* 119 s, both fed at speaking pace: 7.4 s → **0.48 s**.
* 5 s clips: D140's ≈ 1.75 s was measured with each clip pushed at once,
  so all of it was decoded after release; that is not comparable with the
  0.20 s here (fed at speaking pace, as the app captures). The comparable
  number is Parakeet's in the same run: 0.49 s.
* 59.5 s: D140's 16.5 s was a whole-buffer decode with the clip pushed at
  once; not comparable either.

Tail padding (earlier runs, same harness): 1.5 s gave the same words as
0.6 s on every clip and cost ≈ 0.15 s more per dictation (5 s median ≈ 0.40 s against ≈ 0.25 s,
runs back to back).

## Still the same / checked

* Unit tests with a fake streaming engine (`StreamingEchoAsr`,
  `crates/murmur-core/tests/live_stream.rs`): audio decoded while speaking
  and commit only finishing (no whole decode, no D22 pieces, the preview
  grows with the stream); a bulk push then commit waits < 150 ms and
  decodes the backlog in the commit; cancel with a backlog stops within one
  chunk; a blank or failed stream falls back to a whole decode; quiet
  speech decodes the levelled whole buffer.
* `murmur-server` test: a streaming session over the WebSocket.
* `sherpa_online_e2e` `only_a_nemo_model_streams_live`: the real zipformer
  gives no stream and stays segmentable; the real Nemotron streams and is
  not segmentable.
* `murmur-asr-sherpa` `nemotron_is_greedy_only_and_transcribes`: the
  model's test clip fed in 40 ms pushes gives the same text as the whole
  decode.
* Hands-free endpoint: unchanged, it runs on the pushing thread. Time cap:
  the stream is fed from the capped buffer.

## Not verified

* Real Windows (laptop CPU, the DLL bundle): not run.
* The live preview with the real model in the overlay: covered only by the
  fake-engine tests (the shell test runs with the preview off).
* The server's Nemotron with the real model: only the fake engine.
* Language ID switching from Nemotron to another language's model
  mid-dictation: covered by the code path (the stream is dropped and commit
  decodes whole), not by a test.
