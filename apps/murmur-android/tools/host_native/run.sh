#!/usr/bin/env bash
# Build crates/murmur-ffi for the HOST (x86_64, features jni,whisper) and run
# NativeMurmurCoreModelHostTest: the shipped Kotlin NativeMurmurCore + CoreJson against the
# real core with whisper on jfk.wav. (With a mock engine: tools/host_cloud/run.sh.)
# Proves the Kotlin<->Rust boundary without a device. Timings are appended to
# app/build/reports/host-native/timings.txt (one line per run).
# With a GGUF (MURMUR_LLM_MODEL, default models/qwen2.5-0.5b-instruct-q4_k_m.gguf) it also builds the
# murmur-llm plugin and runs LLM cleanup through the same binding (murmur-ffi feature llm).
# Fails when a test fails or is skipped: a missing model tests nothing (tools/fetch-models.sh gets both).
# Usage: tools/host_native/run.sh [model.bin] [wav]   (default: tiny.en + jfk.wav from models/)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
app="$(cd "$here/../.." && pwd)"
repo="$(cd "$app/../.." && pwd)"
models="${MURMUR_MODELS:-$repo/models}"
[[ -d "$models" ]] || models="$(cd "$repo/../../.." && pwd)/models"  # worktree -> main checkout
model="${1:-$models/ggml-tiny.en.bin}"
wav="${2:-$models/jfk.wav}"
llm_model="${MURMUR_LLM_MODEL:-$models/qwen2.5-0.5b-instruct-q4_k_m.gguf}"
# llama-cpp-sys-2 runs bindgen; this box's libclang lacks its resource headers.
export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--I/usr/lib/gcc/x86_64-linux-gnu/13/include}"
if [[ -f "$llm_model" ]]; then
  (cd "$repo" && cargo build -q -p murmur-llm --release --lib && cargo build -q -p murmur-ffi --release --features jni,whisper,llm --lib)
else
  (cd "$repo" && cargo build -q -p murmur-ffi --release --features jni,whisper --lib)
fi
lib="${CARGO_TARGET_DIR:-$repo/target}/release"
test -f "$lib/libmurmur_ffi.so"
cd "$app"
./gradlew testDebugUnitTest -q --rerun -Pmurmur.jniLibDir="$lib" -Pmurmur.model="$model" -Pmurmur.wav="$wav" \
  -Pmurmur.threads="${MURMUR_THREADS:-4}" -Pmurmur.llmModel="$llm_model" -Pmurmur.llmLib="$lib/libmurmur_llm.so" -Pmurmur.reportDir="$app/app/build/reports/host-native" \
  --tests 'dev.murmur.core.NativeMurmurCoreModelHostTest'
python3 -I - "$app" <<'PY'
import sys, xml.etree.ElementTree as ET, pathlib
p = pathlib.Path(sys.argv[1], "app/build/test-results/testDebugUnitTest/TEST-dev.murmur.core.NativeMurmurCoreModelHostTest.xml")
r = ET.parse(p).getroot()
print(f"host native test: {r.get('tests')} run, {int(r.get('failures'))+int(r.get('errors'))} failed, {r.get('skipped')} skipped")
if r.get('tests') == '0' or r.get('skipped') != '0': sys.exit('FAIL: every test must run')
PY
tail -n 2 "$app/app/build/reports/host-native/timings.txt" 2>/dev/null || true
