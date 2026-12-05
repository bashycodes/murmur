# 2026-12-05: Supertonic 3 quality vs time (Read aloud on murmur-server)

**Question.** The owner finds the server voice "not phenomenal" and would give about
2 s more per ~150-word passage for better sound (a rough budget: +3-4 s is fine if it
is clearly better). Which settings improve Supertonic 3, and what do they cost?

**Answer.** The **fp32** model (upstream's full-precision vector estimator and vocoder
instead of sherpa-onnx's int8 export) scores higher on a naturalness proxy for both
voices tested, and takes the **same synthesis time** as int8. More flow-matching steps
cost about 1.3 s per 150 words per step, and neither proxy shows a gain from them. New
default (D148): fp32 voice folder `supertonic-3` (`tools/fetch-models.sh --supertonic-fp32`)
with **6 steps** (was int8 with 5). That costs about +1 s per 150 words, and the first
audio arrives about 0.1 s later. Steps stay configurable (`[tts] steps`). The owner
judges by ear from the samples.

## Method

`tools/probes/prototypes/supertonic_quality_2026_12_05/probe.py` starts a throwaway
copy of the released murmur-server binary (the one in the server image: mock ASR, auth
off, loopback) for each setting. It reads a synthetic 157-word passage of 9 sentences
the way the apps do it: one `POST /v1/audio/speech` per sentence, in order.

* **First audio** is the time until the first sentence's WAV arrives. That sentence has
  84 characters, so a shorter first sentence answers sooner.
* **Total** is the time for all 9 sentences.
* **WER** comes from transcribing every sentence's WAV with Parakeet TDT 0.6B v2 int8
  (sherpa-onnx) and comparing the text with the passage.
* **Naturalness** is DNSMOS P.835 (`dnsmos.py`, Microsoft's `sig_bak_ovr.onnx`) on
  each whole passage: SIG (speech), BAK (background noise) and OVRL (overall), on a
  1-5 scale. DNSMOS was trained on noisy and enhanced human speech, not on TTS, so read
  it as a relative proxy only.

Voices were F4 and M3, with threads = 2 as in production. The machine is the home
server (i7-6700, 4 cores / 8 threads, no GPU). The production container kept running
next to the probe, so timings vary by about 15 % between passes: compare rows within
one pass.

## Results

Pass 1: 2 voices × 2 runs, median.

| Setting | First audio | Total (150 words) | WER |
|---|---|---|---|
| int8, 5 steps (**before**) | 0.89 s | 8.4 s | 2.2 % |
| int8, 8 steps | 1.34 s | 12.4 s | 1.9 % |
| int8, 10 steps | 1.69 s | 16.1 s | 2.2 % |
| int8, 16 steps | 3.04 s | 27.0 s | 2.5 % |
| fp32, 5 steps | 0.87 s | 8.2 s | 2.5 % |
| fp32, 8 steps | 1.41 s | 12.2 s | 1.3 % |
| fp32, 10 steps | 1.62 s | 15.5 s | 2.5 % |
| int8, 5 steps, threads 3 | 1.11 s | 10.3 s | 2.2 % |

Pass 2: 2 voices × 1 run, with DNSMOS (OVRL per voice: F4 / M3).

| Setting | First audio | Total | WER | SIG | BAK | OVRL | OVRL F4 / M3 |
|---|---|---|---|---|---|---|---|
| int8, 5 steps (**before**) | 1.06 s | 9.9 s | 1.6 % | 3.64 | 4.14 | 3.40 | 3.34 / 3.46 |
| int8, 8 steps | 1.62 s | 16.6 s | 1.6 % | 3.64 | 4.16 | 3.42 | 3.38 / 3.45 |
| int8, 5 steps, speed 0.9 | 1.00 s | 9.4 s | 1.9 % | 3.65 | 4.14 | 3.40 | 3.34 / 3.46 |
| fp32, 5 steps | 0.97 s | 9.9 s | 1.9 % | 3.68 | 4.19 | 3.47 | 3.42 / 3.52 |
| **fp32, 6 steps (after)** | **1.13 s** | **10.7 s** | 1.9 % | 3.67 | 4.19 | 3.46 | 3.41 / 3.51 |
| fp32, 7 steps | 1.23 s | 11.7 s | 1.6 % | 3.68 | 4.18 | 3.46 | 3.43 / 3.50 |
| fp32, 8 steps | 1.41 s | 13.9 s | 2.9 % | 3.67 | 4.19 | 3.46 | 3.43 / 3.49 |
| fp32, 10 steps | 1.52 s | 14.4 s | 3.2 % | 3.69 | 4.20 | 3.48 | 3.44 / 3.53 |

* **WER is at its floor.** Every setting stays at 1.3-3.2 % (2-5 words of 157), so the
  voice is intelligible at any setting. WER cannot show how natural the voice sounds.
* **fp32 beats int8 on every DNSMOS score, for both voices.** OVRL rises 0.06-0.08 and
  BAK rises 0.05. That fits quantisation noise in the int8 vocoder. On this CPU, fp32
  measured the same time as int8.
* **Steps do not move DNSMOS.** Scores stay within ±0.02 from 5 to 10 steps, and the
  time grows linearly, about 0.15 s per sentence per step. Upstream's claim that more
  steps sound "a little cleaner" does not show up in either proxy.
* **Threads 3 is slower** than 2 here, because it competes with the running dictation
  container. Production keeps 2.
* **Speed 0.9** only makes the audio longer (51.9 s instead of 46.7 s). It is the user's
  Reading speed setting and stays out of the default.
* **Audible artefacts.** Nothing was detected automatically. The owner listens to the
  samples.

## Choice

The pick is fp32 with 6 steps:

* fp32 gives the only measured gain, and it costs no time.
* The one extra step spends about 1 s of the owner's budget on upstream's claim, while
  first audio stays near 1 s. For our 84-character first sentence it was 1.13 s, up from
  1.06 s.
* 8 steps (+4 s, first audio 1.4 s) showed no measurable gain, so it stays an option:
  `[tts] steps = 8`.

The samples hold one F4 sentence at each setting: today's int8 at 5 steps, the chosen
fp32 at 6, fp32 at 8, and int8 at 8. They are kept locally and not committed.

## What the change needs on a server

* The fp32 folder: `MURMUR_MODELS_DIR=<models> tools/fetch-models.sh --supertonic-fp32`.
  It downloads 358 MB of SHA-pinned files from Supertone/supertonic-3 at a pinned
  revision. It reuses the int8 folder's tokenizer, voices and the byte-identical
  duration predictor and text encoder.
* A hand-written config points `[tts] path` at `…/supertonic-3`.
* The container's generated config picks `supertonic-3` by itself when that folder is
  there.
* An unset `steps` now means 6.
