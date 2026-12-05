"""Supertonic 3 quality vs time on murmur-server's own TTS path (docs/findings/2026-12-05-supertonic-quality.md).

Starts a throwaway murmur-server (mock ASR, auth none, loopback) per setting, reads a synthetic
~150-word passage sentence by sentence like the apps (one POST /v1/audio/speech each, in order),
and reports first audio (first sentence's answer), total synthesis time, and round-trip WER:
every sentence's WAV transcribed by Parakeet TDT 0.6B v2 (sherpa-onnx) against the passage.

Usage: python probe.py --server BIN --lib LIBDIR --int8 DIR --fp32 DIR --parakeet DIR [--runs N]
       [--voices F4,M3] [--only NAME,...] [--samples DIR] [--dump DIR]
BIN/LIBDIR: a murmur-server built with `tts` and its libonnxruntime folder (e.g. copied out of the
container image). --fp32 DIR: upstream's fp32 ONNX files beside the int8 folder's tts.json,
voice.bin and unicode_indexer.bin (the loader takes `*.onnx` when no `*.int8.onnx` is there).
Needs sherpa_onnx, numpy, soundfile. WAVs only go to --samples, never into the repo.
"""

import argparse
import io
import json
import os
import re
import statistics
import subprocess
import tempfile
import time
import urllib.request

import numpy as np
import sherpa_onnx as so
import soundfile as sf

PORT = 7399
PASSAGE = (
    "The library on Maple Street will close early this Friday for a staff training day. "
    "Members who planned to return books can use the drop box beside the main entrance, "
    "which is emptied every morning at eight. "
    "The children's reading hour has moved to Saturday afternoon, and the craft table will "
    "stay open until four. "
    "Next month, the reading room gets new lamps, quieter chairs and twelve more power outlets. "
    "During the work, the second floor will be closed for about two weeks. "
    "Study groups can book the meeting room downstairs instead; it holds up to ten people "
    "and has a large screen. "
    "The café will keep its usual hours, although the menu will be shorter for a while. "
    "If you have ideas for the autumn book club, please leave a note at the front desk "
    "or send a short message through the website. "
    "Thank you for your patience, and we look forward to seeing you soon."
)
SAMPLE = "Next month, the reading room gets new lamps, quieter chairs and twelve more power outlets."

# name: (model, steps, threads, speed)
SETTINGS = {
    "int8-s5": ("int8", 5, 2, 1.0),   # today
    "int8-s8": ("int8", 8, 2, 1.0),
    "int8-s10": ("int8", 10, 2, 1.0),
    "int8-s16": ("int8", 16, 2, 1.0),
    "fp32-s5": ("fp32", 5, 2, 1.0),
    "fp32-s6": ("fp32", 6, 2, 1.0),
    "fp32-s7": ("fp32", 7, 2, 1.0),
    "fp32-s8": ("fp32", 8, 2, 1.0),
    "fp32-s10": ("fp32", 10, 2, 1.0),
    "int8-s5-t3": ("int8", 5, 3, 1.0),
    "int8-s5-v0.9": ("int8", 5, 2, 0.9),
}


def sentences(t):
    return [s.strip() for s in re.split(r"(?<=[.!?])\s+", t) if s.strip()]


def words(t):
    return re.sub(r"[^a-z0-9' ]", " ", t.lower().replace("-", " ")).split()


def wer(ref, hyp):
    r, h = words(ref), words(hyp)
    d = list(range(len(h) + 1))
    for i in range(1, len(r) + 1):
        prev, d[0] = d[0], i
        for j in range(1, len(h) + 1):
            prev, d[j] = d[j], min(d[j] + 1, d[j - 1] + 1, prev + (r[i - 1] != h[j - 1]))
    return d[-1] / len(r)


def start_server(a, model_dir, steps, threads):
    tmp = tempfile.mkdtemp(prefix="stq-")
    cfg = os.path.join(tmp, "config.toml")
    with open(cfg, "w") as f:
        f.write(f'auth = "none"\nbind = ["127.0.0.1:{PORT}"]\nstate_dir = "{tmp}"\n'
                '[model]\nasr_engine = { mock = { text = "hi" } }\n'
                f'[tts]\npath = "{model_dir}"\nthreads = {threads}\nsteps = {steps}\n')
    env = dict(os.environ, LD_LIBRARY_PATH=a.lib)
    p = subprocess.Popen([a.server, "--config", cfg], env=env,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(300):
        try:
            speak("Hi.", "F4", 1.0)
            return p
        except OSError:
            time.sleep(0.2)
    p.kill()
    raise SystemExit("server did not start")


def speak(text, voice, speed):
    body = json.dumps({"input": text, "voice": voice, "speed": speed, "language": "en"}).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/v1/audio/speech", body,
                                 {"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()


def transcribe(rec, wav):
    x, sr = sf.read(io.BytesIO(wav), dtype="float32")
    s = rec.create_stream()
    s.accept_waveform(sr, x)
    rec.decode_stream(s)
    return s.result.text, len(x) / sr


def main():
    ap = argparse.ArgumentParser()
    for k in ("server", "lib", "int8", "fp32", "parakeet"):
        ap.add_argument(f"--{k}", required=True)
    ap.add_argument("--runs", type=int, default=2)
    ap.add_argument("--voices", default="F4,M3")
    ap.add_argument("--only", default="")
    ap.add_argument("--samples", default="")
    ap.add_argument("--dump", default="", help="dir for each run's whole passage (for dnsmos.py)")
    a = ap.parse_args()
    d = a.parakeet
    rec = so.OfflineRecognizer.from_transducer(
        encoder=f"{d}/encoder.int8.onnx", decoder=f"{d}/decoder.int8.onnx",
        joiner=f"{d}/joiner.int8.onnx", tokens=f"{d}/tokens.txt",
        model_type="nemo_transducer", num_threads=4)
    parts = sentences(PASSAGE)
    print(f"passage: {len(words(PASSAGE))} words, {len(parts)} sentences")
    print("setting       first_s  total_s  audio_s  WER%   (median over runs x voices)")
    names = [n for n in SETTINGS if not a.only or n in a.only.split(",")]
    for name in names:
        model, steps, threads, speed = SETTINGS[name]
        p = start_server(a, a.int8 if model == "int8" else a.fp32, steps, threads)
        try:
            firsts, totals, audios, wers = [], [], [], []
            for voice in a.voices.split(","):
                for _ in range(a.runs):
                    t0 = time.monotonic()
                    wavs = []
                    for i, s in enumerate(parts):
                        wavs.append(speak(s, voice, speed))
                        if i == 0:
                            firsts.append(time.monotonic() - t0)
                    totals.append(time.monotonic() - t0)
                    if a.dump:
                        os.makedirs(a.dump, exist_ok=True)
                        x = np.concatenate([sf.read(io.BytesIO(w), dtype="float32")[0] for w in wavs])
                        sf.write(os.path.join(a.dump, f"{name}-{voice}-{len(totals)}.wav"), x, 44100)
                    hyp, secs = zip(*(transcribe(rec, w) for w in wavs))
                    audios.append(sum(secs))
                    wers.append(wer(PASSAGE, " ".join(hyp)))
            if a.samples:
                os.makedirs(a.samples, exist_ok=True)
                with open(os.path.join(a.samples, f"F4-{name}.wav"), "wb") as f:
                    f.write(speak(SAMPLE, "F4", speed))
        finally:
            p.kill()
            p.wait()
        m = statistics.median
        print(f"{name:13} {m(firsts):7.2f}  {m(totals):7.2f}  {m(audios):7.1f}  {100 * m(wers):5.1f}"
              f"   all WER: {' '.join(f'{100 * w:.1f}' for w in wers)}", flush=True)


if __name__ == "__main__":
    main()
