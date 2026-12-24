#!/usr/bin/env bash
# Fetch the speaker-label runtime (D223): the DLLs of NVIDIA's own CPU build
# of NeMo-Speech.cpp that nemo_speech_asr_c.dll needs, into OUT_DIR. Pinned by
# SHA-256: a changed file fails the build. The zip's Microsoft runtime DLLs
# stay out (the app uses the installed Visual C++ runtime, as for
# murmur_llm.dll), and so do its programs and its text-to-speech DLL.
#   tools/ci/nemo-speech.sh OUT_DIR
#   NEMO_SPEECH_ZIP=FILE  use a zip already downloaded (still checked)
set -euo pipefail
out="${1:?usage: nemo-speech.sh OUT_DIR}"
v=0.3.1
name="nemo-speech-$v-windows-x86_64-cpu"
sha=18b422adc6866fcc0778c6505a5ea0bd5d4e10e4916cde6b8687b63ac25ae3c8
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
zip="${NEMO_SPEECH_ZIP:-$tmp/a.zip}"
[ -n "${NEMO_SPEECH_ZIP:-}" ] || curl -fsSL --retry 3 -o "$zip" \
  "https://github.com/NVIDIA/NeMo-Speech.cpp/releases/download/v$v/$name.zip"
echo "$sha  $zip" | sha256sum -c -
mkdir -p "$out"
for d in nemo_speech_asr_c nemo_speech_speechlm nemo_speech_asr llama-common llama ggml ggml-base ggml-cpu; do
  unzip -p "$zip" "$name/bin/$d.dll" > "$out/$d.dll"
done
ls -la "$out"
