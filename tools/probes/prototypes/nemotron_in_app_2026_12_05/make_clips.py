#!/usr/bin/env python3
"""Synthetic English dictation clips for the Nemotron-vs-Parakeet in-app check (D140).

Ten invented dictation-style sentences, each spoken by a different Kokoro
en v0.19 voice (sherpa-onnx TTS), resampled to 16 kHz mono int16 WAV, plus
manifest.json ({"clips": [{"file", "ref"}]}) for the Windows-shell
integration test `real_nemotron_dictates_and_switches_models`.

No numbers in the text, so WER does not hinge on digit formatting.

Run: ~/.cache/murmur-voices/venv/bin/python -I make_clips.py [OUT]
OUT defaults to ~/.cache/murmur-models/nemotron-eval. Needs the Kokoro
models of tools/probes/prototypes/windows_voices_2026_12_04/.
"""
import json, os, sys

import numpy as np
import sherpa_onnx as so
import soundfile as sf

M = os.path.expanduser("~/.cache/murmur-voices/models")
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser("~/.cache/murmur-models/nemotron-eval")

TEXTS = [
    "Please move the design review to Thursday afternoon and invite the whole platform team.",
    "I think we should ship the smaller version first, then gather feedback before the next release.",
    "Can you send me the latest draft of the proposal when you get a chance?",
    "The kitchen renovation is running late because the new doors came in damaged.",
    "Remind me to call the dentist tomorrow morning and book a cleaning for next month.",
    "Our quarterly numbers look strong, but marketing spent more than we planned on travel.",
    "Let's grab lunch near the station on Friday, unless the weather turns bad again.",
    "The new onboarding flow confuses people, so we should simplify the second screen.",
    "Thanks for the quick turnaround, the client was really happy with the final mockups.",
    "Add milk, eggs, fresh spinach and a loaf of sourdough bread to the shopping list.",
]


def tts():
    d = f"{M}/kokoro-en-v0_19"
    c = so.OfflineTtsModelConfig(num_threads=4, provider="cpu")
    c.kokoro = so.OfflineTtsKokoroModelConfig(
        model=f"{d}/model.onnx", voices=f"{d}/voices.bin", tokens=f"{d}/tokens.txt",
        data_dir=f"{d}/espeak-ng-data",
        lexicon=f"{M}/kokoro-int8-multi-lang-v1_1/lexicon-us-en.txt")
    return so.OfflineTts(so.OfflineTtsConfig(model=c, max_num_sentences=1))


def to_16k(x: np.ndarray, sr: int) -> np.ndarray:
    if sr == 16000:
        return x
    # Windowed-sinc low-pass at 7.6 kHz, then linear resample: enough for ASR.
    n = np.arange(-64, 65)
    h = np.sinc(2 * 7600 / sr * n) * np.hamming(len(n))
    y = np.convolve(x, h / h.sum(), mode="same")
    t = np.arange(0, len(y) / sr, 1 / 16000)
    return np.interp(t, np.arange(len(y)) / sr, y)


def main():
    os.makedirs(OUT, exist_ok=True)
    t = tts()
    clips = []
    for i, text in enumerate(TEXTS):
        g = so.GenerationConfig()
        g.sid = i  # one voice per clip (v0.19 has 11)
        g.speed = 1.0
        a = t.generate(text, g)
        x = to_16k(np.asarray(a.samples, dtype=np.float64), a.sample_rate)
        x = x / max(np.abs(x).max(), 1e-6) * 0.5
        # 0.4 s of silence each side, as a dictation has.
        pad = np.zeros(6400)
        pcm = (np.concatenate([pad, x, pad]) * 32767).astype(np.int16)
        name = f"clip{i:02d}.wav"
        sf.write(os.path.join(OUT, name), pcm, 16000, subtype="PCM_16")
        clips.append({"file": name, "ref": text, "dur_s": round(len(pcm) / 16000, 2)})
        print(name, clips[-1]["dur_s"], "s", flush=True)
    with open(os.path.join(OUT, "manifest.json"), "w") as f:
        json.dump({"about": "Kokoro en v0.19 TTS, voices 0-9, invented text (make_clips.py)", "clips": clips}, f, indent=1)


if __name__ == "__main__":
    main()
