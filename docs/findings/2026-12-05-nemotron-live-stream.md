# Nemotron fed while the user speaks (2026-12-05, D141)

Question: D140 made Nemotron a local model on Windows, but it pasted much
later than Parakeet (≈ 1.75 s after a 5 s clip, 7.4 s after two minutes),
because the session handed it finished pieces (30 s minimum) and decoded
the rest after release. Does feeding one sherpa online stream as the audio
is captured (streaming proposal, Phase 4) bring release→paste to the
≈ 0.2-0.3 s the 2026-10-23 survey measured, at any length?

## What changed

* `AsrEngine::live_stream(&req) -> Option<Box<dyn LiveStream>>`, default
  `None`. `LiveStream`: `accept(pcm)`, `decode_ready(abort)`, `text()`,
  `finish(abort)`.
* The session worker opens the stream on its first tick once the language
  is known, and on every tick (10 ms) feeds it the audio drained from the
  ring since the last tick and decodes the chunks that are ready. The live
  preview is the stream's hypothesis. Capture only writes the ring
  (`push_audio`), so a decode never blocks it.
* Commit feeds the last audio and calls `finish`: tail silence,
  `input_finished`, decode the rest. With no stream (a commit before the
  first tick, a route change by language ID) or a blank stream result on
  speech the VAD found (the stream gets the audio unlevelled), commit
  decodes the whole buffer as before.
* Cancel and a newer session set the session's abort flag; `decode_ready`
  checks it between chunks (one chunk ≈ 0.1-0.2 s). A commit's cancel
  stops `finish` the same way.
* `SherpaOnlineAsr` gives a stream only for a NeMo model, and is then not
  segmentable (no D22 pieces). The zipformer keeps whole-buffer decodes
  with hotwords. The 30 s piece minimum (`min_segment_ms`) is gone.
* NeMo tail padding 1.5 s → 0.6 s (`NEMO_TAIL_PADDING_S`): at RTF ≈ 0.3 the
  1.5 s tail alone cost ≈ 0.2 s after release.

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

| | D140 (30 s pieces) | D141, 1.5 s tail | **D141, 0.6 s tail (shipped)** |
|---|---|---|---|
| release→paste, 5 s clips (median of 10) | ≈ 1.75 s | 0.40 s | **0.26 s** (0.18-0.35) |
| release→paste, 59.5 s | 16.5 s (whole) | 0.67 s | **0.44 s** |
| release→paste, 119 s | 7.4 s | 0.69 s | **0.60 s** |
| WER, 10 short clips | 16.8% (24/143) | 16.8% | **16.8%** (24/143) |
| WER, 59.5 s | 14.0% (20/143) | 13.3% | **13.3%** (19/143) |
| WER, 119 s | 12.6% (36/286) | 12.9% | **12.9%** (37/286) |
| WER, all (D140's 15.4% = short + 59.5 s) | 15.4% | 15.0% | **15.0%** (43/286); 14.0% (80/572) with 119 s |

* The ASR part of the commit (`asr_ms`, from a throwaway probe print) was
  0.11-0.35 s with the 0.6 s tail and did not grow with length (0.11 s at
  59.5 s, 0.17 s at 119 s). The rest of the long dictations' wait is the
  shell's work on the long text after ASR, not decoding.
* The 0.6 s tail gave word-for-word the same pastes as 1.5 s on all clips.
* Runtime switching away and back still works (RSS as in D140).

## Still the same / checked

* Unit tests with a fake streaming engine
  (`crates/murmur-core/tests/live_stream.rs`): audio decoded while
  speaking and commit only finishing (no whole decode, no D22 pieces, the
  preview grows with the stream); cancel stopping a decode backlog within
  one chunk; a blank stream falling back to a whole decode; audio pushed
  all at once (History Retry, the D58 re-run) decoding completely.
* `murmur-asr-sherpa` `nemotron_is_greedy_only_and_transcribes`: the
  model's own test clip fed in 40 ms pushes gives the same text as the
  whole decode.
* Hands-free endpoint: unchanged, it runs on the pushing thread. Time cap:
  the stream is fed from the capped buffer. Notetaker chunks: each is a
  session; pushed at once and committed, it decodes whole as before.

## Not verified

* Real Windows (laptop CPU, the DLL bundle): not run.
* The live preview with the real model in the overlay: covered only by the
  fake-engine test (the shell test runs with the preview off).
* Language ID switching from Nemotron to another language's model
  mid-dictation: covered by the code path (the stream is dropped and commit
  decodes whole), not by a test.
