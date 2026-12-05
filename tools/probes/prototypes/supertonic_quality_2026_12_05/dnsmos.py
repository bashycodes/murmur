"""DNSMOS P.835 (SIG / BAK / OVRL, 1-5) of probe.py --dump WAVs, averaged per setting.

A naturalness proxy only: DNSMOS was trained on noisy/enhanced human speech, not TTS.
Model: sig_bak_ovr.onnx from microsoft/DNS-Challenge (DNSMOS/DNSMOS/); polynomials from its
dnsmos_local.py (non-personalised). Needs onnxruntime, numpy, soundfile (not sherpa_onnx).

Usage: python dnsmos.py --model sig_bak_ovr.onnx DUMPDIR
"""

import argparse
import collections
import glob
import os

import numpy as np
import onnxruntime as ort
import soundfile as sf

SR, LEN = 16000, 144160  # the model's 9.01 s input
P_SIG = np.poly1d([-0.08397278, 1.22083953, 0.0052439])
P_BAK = np.poly1d([-0.13166888, 1.60915514, -0.39604546])
P_OVR = np.poly1d([-0.06766283, 1.11546468, 0.04602535])


def to16k(x, sr):
    n = int(len(x) * SR / sr)
    return np.interp(np.arange(n) * sr / SR, np.arange(len(x)), x).astype(np.float32)


def score(sess, x):
    while len(x) < LEN:
        x = np.concatenate([x, x])
    out = []
    for i in range(0, len(x) - LEN + 1, SR):  # 1 s hop, like dnsmos_local.py
        sig, bak, ovr = sess.run(None, {"input_1": x[None, i:i + LEN]})[0][0]
        out.append((P_SIG(sig), P_BAK(bak), P_OVR(ovr)))
    return np.mean(out, axis=0)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("dir")
    a = ap.parse_args()
    sess = ort.InferenceSession(a.model)
    by = collections.defaultdict(list)
    for f in sorted(glob.glob(os.path.join(a.dir, "*.wav"))):
        x, sr = sf.read(f, dtype="float32")
        name = os.path.basename(f).rsplit("-", 2)[0]
        by[name].append(score(sess, to16k(x, sr)))
    print("setting        SIG   BAK   OVRL  (mean over voices x runs)")
    for name, v in by.items():
        s, b, o = np.mean(v, axis=0)
        print(f"{name:13} {s:5.2f} {b:5.2f} {o:5.2f}")


if __name__ == "__main__":
    main()
