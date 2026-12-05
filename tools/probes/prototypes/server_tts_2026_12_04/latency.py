#!/usr/bin/env python3
"""Read aloud on murmur-server (D137): time to first audio and real-time factor.

Sends made-up text to POST /v1/audio/speech one sentence at a time, as the
Windows app does, and prints per sentence the wait, the audio length and the
RTF (synthesis time / audio length; below 1 is faster than real time). The
first line's wait is the time to first audio. Stdlib only.

Usage:
  MURMUR_TOKEN=... python3 tools/probes/prototypes/server_tts_2026_12_04/latency.py [--url http://127.0.0.1:7313]
      [--voice F1] [--speed 1.0] [--out FILE.wav] [TEXT]
The key can also come from --token-file. --out writes the first sentence's WAV
(keep it out of the repo, e.g. under ~/.cache).
"""

import argparse
import json
import os
import re
import time
import urllib.error
import urllib.request

TEXT = ("The parcel arrives on Monday morning. "
        "Please leave it by the side door, next to the blue bench.")


def speak(url, token, text, voice, speed):
    body = json.dumps({"input": text, "voice": voice, "speed": speed,
                       "response_format": "wav", "language": "en"}).encode()
    req = urllib.request.Request(url.rstrip("/") + "/v1/audio/speech", data=body, method="POST",
                                 headers={"Content-Type": "application/json",
                                          "Authorization": f"Bearer {token}"})
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            wav = r.read()
    except urllib.error.HTTPError as e:
        raise SystemExit(f"HTTP {e.code}: {e.read().decode(errors='replace')}")
    dt = time.perf_counter() - t0
    if wav[:4] != b"RIFF":
        raise SystemExit("the answer is not a WAV")
    rate = int.from_bytes(wav[24:28], "little")
    secs = (len(wav) - 44) / 2 / rate
    return wav, dt, secs


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", default="http://127.0.0.1:7313")
    ap.add_argument("--token-file")
    ap.add_argument("--voice", default="F1")
    ap.add_argument("--speed", type=float, default=1.0)
    ap.add_argument("--out")
    ap.add_argument("text", nargs="?", default=TEXT)
    a = ap.parse_args()
    token = os.environ.get("MURMUR_TOKEN", "")
    if a.token_file:
        token = open(a.token_file).read().strip()
    if not token:
        raise SystemExit("set MURMUR_TOKEN or --token-file")
    sentences = [s for s in re.split(r"(?<=[.!?])\s+", a.text.strip()) if s]
    total_dt = total_audio = 0.0
    for i, s in enumerate(sentences):
        wav, dt, secs = speak(a.url, token, s, a.voice, a.speed)
        total_dt += dt
        total_audio += secs
        label = "first audio" if i == 0 else f"sentence {i + 1}"
        print(f"{label}: {dt:.2f} s for {secs:.2f} s of audio (rtf {dt / secs:.2f}, {len(s)} chars)")
        if i == 0 and a.out:
            with open(a.out, "wb") as f:
                f.write(wav)
    print(f"total: {total_dt:.2f} s for {total_audio:.2f} s of audio (rtf {total_dt / total_audio:.2f})")


if __name__ == "__main__":
    main()
