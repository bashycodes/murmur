"""Times sherpa-onnx TTS models on CPU for docs/findings/2026-12-04-windows-voices.md.

Writes one WAV per model to ~/.cache/murmur-voices/ (never into the repo) and prints
load time, synthesis time, audio length and real time factor (RTF = synth / audio;
below 1 is faster than real time). Models come from fetch-models.sh.

Usage: python bench_tts.py [--threads N] [--runs N] [--first] NAME...
NAME: kokoro (v1.1 int8, lexicon), kokoro-en (v0.19 fp32, espeak), pocket, supertonic.
supertonic-he sends the Hebrew text: Supertonic 3 refuses "he" (no Hebrew), kept as the proof.
"""

import argparse
import os
import time

import numpy as np
import sherpa_onnx as so
import soundfile as sf

HOME = os.path.expanduser("~/.cache/murmur-voices")
M = os.path.join(HOME, "models")
EN = ("The meeting has been moved to Thursday at ten in the morning. "
      "Please bring the budget draft and the notes from last week's review.")
HE = "הפגישה עברה ליום חמישי בעשר בבוקר. נא להביא את טיוטת התקציב ואת הסיכום מהשבוע שעבר."


def model(name, threads):
    c = so.OfflineTtsModelConfig(num_threads=threads, provider="cpu")
    if name == "kokoro":
        d = f"{M}/kokoro-int8-multi-lang-v1_1"
        c.kokoro = so.OfflineTtsKokoroModelConfig(
            model=f"{d}/model.int8.onnx", voices=f"{d}/voices.bin", tokens=f"{d}/tokens.txt",
            data_dir=f"{d}/espeak-ng-data", dict_dir=f"{d}/dict",
            lexicon=f"{d}/lexicon-us-en.txt,{d}/lexicon-zh.txt")
    elif name == "kokoro-en":
        # v0.19 fp32, English only. sherpa-onnx 2.0.3 refuses espeak phonemes here
        # ("No lexicon available"), so it borrows v1.1's US lexicon: a speed check.
        d = f"{M}/kokoro-en-v0_19"
        c.kokoro = so.OfflineTtsKokoroModelConfig(
            model=f"{d}/model.onnx", voices=f"{d}/voices.bin", tokens=f"{d}/tokens.txt",
            data_dir=f"{d}/espeak-ng-data",
            lexicon=f"{M}/kokoro-int8-multi-lang-v1_1/lexicon-us-en.txt")
    elif name == "pocket":
        d = f"{M}/sherpa-onnx-pocket-tts-int8-2026-01-26"
        c.pocket = so.OfflineTtsPocketModelConfig(
            lm_flow=f"{d}/lm_flow.int8.onnx", lm_main=f"{d}/lm_main.int8.onnx",
            encoder=f"{d}/encoder.onnx", decoder=f"{d}/decoder.int8.onnx",
            text_conditioner=f"{d}/text_conditioner.onnx", vocab_json=f"{d}/vocab.json",
            token_scores_json=f"{d}/token_scores.json")
    elif name.startswith("supertonic"):
        d = f"{M}/sherpa-onnx-supertonic-3-tts-int8-2026-05-11"
        c.supertonic = so.OfflineTtsSupertonicModelConfig(
            duration_predictor=f"{d}/duration_predictor.int8.onnx",
            text_encoder=f"{d}/text_encoder.int8.onnx",
            vector_estimator=f"{d}/vector_estimator.int8.onnx",
            vocoder=f"{d}/vocoder.int8.onnx", tts_json=f"{d}/tts.json",
            unicode_indexer=f"{d}/unicode_indexer.bin", voice_style=f"{d}/voice.bin")
    else:
        raise SystemExit(f"unknown model {name}")
    return so.OfflineTts(so.OfflineTtsConfig(model=c, max_num_sentences=1))


def gen_config(name):
    g = so.GenerationConfig()
    g.speed = 1.0
    if name == "pocket":
        wav, sr = sf.read(f"{M}/sherpa-onnx-pocket-tts-int8-2026-01-26/test_wavs/bria.wav",
                          dtype="float32", always_2d=True)
        g.reference_audio = wav[:, 0].tolist()
        g.reference_sample_rate = sr
    if name.startswith("supertonic"):
        g.extra = {"lang": "he" if name.endswith("-he") else "en"}
    return g


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--first", action="store_true",
                    help="first sentence only (Read aloud's first chunk)")
    ap.add_argument("names", nargs="+")
    a = ap.parse_args()
    for name in a.names:
        t0 = time.perf_counter()
        tts = model(name, a.threads)
        load = time.perf_counter() - t0
        text = HE if name.endswith("-he") else EN
        if a.first:
            text = text.split(". ")[0] + "."
        g = gen_config(name)
        best = None
        for _ in range(a.runs):
            t0 = time.perf_counter()
            audio = tts.generate(text, g)
            dt = time.perf_counter() - t0
            best = dt if best is None else min(best, dt)
        samples = np.asarray(audio.samples, dtype=np.float32)
        secs = len(samples) / audio.sample_rate
        out = os.path.join(HOME, f"{name}-t{a.threads}{'-first' if a.first else ''}.wav")
        sf.write(out, samples, audio.sample_rate)
        print(f"{name}: threads={a.threads} load={load:.2f}s synth_best={best:.2f}s "
              f"audio={secs:.2f}s rtf={best / secs:.3f} sr={audio.sample_rate} -> {out}",
              flush=True)


if __name__ == "__main__":
    main()
