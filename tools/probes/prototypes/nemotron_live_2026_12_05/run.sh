#!/usr/bin/env bash
# Release→paste of Nemotron fed live (D142) vs Parakeet, through the Windows
# shell's own load + dictation path, split into ASR / core post / shell.
#
# Runs apps/murmur-windows/tests/core_integration.rs
# `real_nemotron_dictates_and_switches_models` with every clip fed at
# speaking pace (MURMUR_REALTIME=1) and prints, per model, each clip's line
# plus the median split of the 5 s clips. Clips: ../nemotron_in_app_2026_12_05/
# make_clips.py (default ~/.cache/murmur-models/nemotron-eval).
#
# Env: SHERPA_ONNX_LIB_DIR (the no-TTS sherpa libs), CARGO_TARGET_DIR,
# optional MURMUR_NEMOTRON_DIR, MURMUR_PARAKEET_DIR (adds Parakeet).
# Usage: run.sh [LOG]   (LOG defaults to ./nemotron_live.log)
set -euo pipefail
log=${1:-nemotron_live.log}
here=$(cd "$(dirname "$0")" && pwd)
app="$here/../../../../apps/murmur-windows"
(cd "$app" && MURMUR_REALTIME=1 LD_LIBRARY_PATH="${SHERPA_ONNX_LIB_DIR:-}" \
    cargo test --offline -j 2 --features parakeet --test core_integration \
    real_nemotron -- --nocapture) 2>&1 | grep -E "clip [0-9]+:|WER|load" | cut -c1-200 >"$log"
cat "$log"
python3 -I - "$log" <<'EOF'
import re, statistics, sys
rows = {}
for line in open(sys.argv[1]):
    m = re.match(r"(\w[\w ]*?) clip (\d+): .* (\d+) ms audio, release→paste (\d+) ms "
                 r"\(asr (\d+) \+ post (\d+) \+ shell (\d+)\)", line)
    if m:
        name, _, audio, wall, asr, post, shell = m.groups()
        rows.setdefault(name, []).append(tuple(int(x) for x in (audio, wall, asr, post, shell)))
for name, rs in rows.items():
    short = [r for r in rs if r[0] < 10_000]
    if short:
        med = [statistics.median(r[k] for r in short) for k in range(1, 5)]
        print(f"{name}: 5 s clips median release→paste {med[0]:.0f} ms "
              f"= asr {med[1]:.0f} + post {med[2]:.0f} + shell {med[3]:.0f}")
    for r in rs:
        if r[0] >= 10_000:
            print(f"{name}: {r[0]/1000:.1f} s release→paste {r[1]} ms "
                  f"= asr {r[2]} + post {r[3]} + shell {r[4]}")
EOF
