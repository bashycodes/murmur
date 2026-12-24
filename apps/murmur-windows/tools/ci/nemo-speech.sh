#!/usr/bin/env bash
# Fetch the speaker-label runtime (D223): the DLLs of NVIDIA's own CPU build
# of NeMo-Speech.cpp that nemo_speech_asr_c.dll needs, into OUT_DIR. Pinned by
# SHA-256: a changed file fails the build. The zip's Microsoft runtime DLLs
# stay out (the app uses the installed Visual C++ runtime, as for
# murmur_llm.dll), and so do its programs and its text-to-speech DLL.
# The runner's Git Bash has no unzip, hence 7-Zip (SEVENZIP overrides the
# command, as in check-installer-notices.sh).
#   tools/ci/nemo-speech.sh OUT_DIR
set -euo pipefail
out="${1:?usage: nemo-speech.sh OUT_DIR}"
seven="${SEVENZIP:-$(command -v 7z || echo "/c/Program Files/7-Zip/7z.exe")}"
v=0.3.1
name="nemo-speech-$v-windows-x86_64-cpu"
sha=18b422adc6866fcc0778c6505a5ea0bd5d4e10e4916cde6b8687b63ac25ae3c8
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
zip="$tmp/a.zip"
curl -fsSL --retry 3 -o "$zip" \
  "https://github.com/NVIDIA/NeMo-Speech.cpp/releases/download/v$v/$name.zip"
echo "$sha  $zip" | sha256sum -c -
"$seven" x -y -o"$tmp/x" "$zip" > /dev/null
mkdir -p "$out"
for d in nemo_speech_asr_c nemo_speech_speechlm nemo_speech_asr llama-common llama ggml ggml-base ggml-cpu; do
  cp "$tmp/x/$name/bin/$d.dll" "$out/"
  [ -s "$out/$d.dll" ] || { echo "$d.dll is empty" >&2; exit 1; }
done
ls -la "$out"
