#!/usr/bin/env bash
# Downloads the sherpa-onnx TTS models the 2026-12-04 Windows-voices probe
# timed into ~/.cache/murmur-voices/models (never into the repo).
# Usage: fetch-models.sh [--sizes] NAME...   (NAME = release asset without .tar.bz2)
set -euo pipefail
base="https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models"
dest="$HOME/.cache/murmur-voices/models"
mkdir -p "$dest"
if [[ "${1:-}" == "--sizes" ]]; then
    shift
    for n in "$@"; do
        printf '%s ' "$n"
        curl -sIL "$base/$n.tar.bz2" | grep -i '^content-length' | tail -1
    done
    exit 0
fi
for n in "$@"; do
    [[ -d "$dest/$n" ]] && continue
    curl -sL "$base/$n.tar.bz2" | tar -xj -C "$dest"
done
du -sh "$dest"/*
