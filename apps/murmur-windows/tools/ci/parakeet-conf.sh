#!/usr/bin/env bash
# CI helper (Windows, Git Bash): write tauri.parakeet.conf.json, a config
# overlay that bundles the Parakeet runtime DLLs (sherpa-onnx C API +
# onnxruntime, copied into target/release by sherpa-onnx-sys' build
# script) next to murmur-windows.exe, plus the AI cleanup engine when it was
# built (murmur_llm.dll = CPU, murmur_llm_vulkan.dll = GPU) and the GPU whisper
# engine (murmur_whisper_vulkan.dll); the workflow's "AI cleanup engine" step
# copies them there, and the speaker-label runtime (nemo-speech.sh, D223) in
# its own nemo-speech folder. Run after a release cargo build
# with the `parakeet` feature. Usage: tools/ci/parakeet-conf.sh [target-dir]
set -euo pipefail
target=${1:-target/release}
dlls=$(cd "$target" && ls *.dll 2>/dev/null | grep -Ei '^(sherpa-onnx|onnxruntime)' || true)
if [ -z "$dlls" ]; then
  echo "no sherpa-onnx/onnxruntime DLLs in $target" >&2
  exit 1
fi
llm=$(cd "$target" && ls murmur_llm.dll murmur_llm_vulkan.dll murmur_whisper_vulkan.dll 2>/dev/null || true)
dlls="$dlls $llm $(cd "$target" && ls nemo-speech/*.dll)"
{
  echo '{'
  echo '  "$schema": "https://schema.tauri.app/config/2",'
  echo '  "bundle": {'
  echo '    "resources": {'
  first=1
  for d in $dlls; do
    [ $first = 1 ] || echo ','
    printf '      "%s/%s": "%s"' "$target" "$d" "$d"
    first=0
  done
  echo
  echo '    }'
  echo '  }'
  echo '}'
} > tauri.parakeet.conf.json
cat tauri.parakeet.conf.json
