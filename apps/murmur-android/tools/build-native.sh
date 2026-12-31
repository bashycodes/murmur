#!/usr/bin/env bash
# Build the arm64-v8a native libs of the app into app/src/main/jniLibs/ (git-ignored). One build
# (D123): libmurmur_ffi.so (jni,whisper,llm,parakeet,remote,cloud,admin,library) + libmurmur_llm.so
# + libc++_shared.so + libsherpa-onnx-c-api.so + libonnxruntime.so.
#   `remote` (D17) = the user's murmur-server; `admin` (D39) = its "Users & keys" API;
#   `library` (D41) = model downloads from the set server's library (murmur_remote::library).
#   `cloud` (D18, docs/cloud-stt.md §9) = opt-in third-party STT over HTTPS (reqwest + rustls,
#   webpki roots; no OpenSSL).
#   libmurmur_llm.so   crates/murmur-llm (llama.cpp cleanup plugin). It must stay a separate .so:
#                    llama.cpp and whisper.cpp bundle different ggml builds (core-architecture.md).
# Options: --no-llm, --no-parakeet (smaller/faster builds).
# Requires: NDK 27.2.12479018, cargo-ndk, rustup target aarch64-linux-android, cmake + make
# (whisper / llm), and for parakeet sherpa-onnx's Android libs without text to speech (never
# downloaded here; D80: upstream's Android release links espeak-ng, GPL-3.0):
#   SHERPA_ANDROID_LIBS=<dir with libsherpa-onnx-c-api.so + libonnxruntime.so for arm64-v8a>
#   (the output dir of tools/build-sherpa-android.sh).
# Env: MURMUR_ARM_ARCH  ggml -march for aarch64 (default armv8.2-a+dotprod+fp16, any 2018+ big
#                     core; use armv8-a for Cortex-A53-only phones).
set -euo pipefail
app="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$app/../.." && pwd)"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$HOME/Android/Sdk/ndk/27.2.12479018}"
export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
whisper=1; llm=1; parakeet=1
while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-llm) llm=0 ;;
    --no-parakeet) parakeet=0 ;;
    --flavor|--flavor=*) echo "--flavor is gone: the app has one build (D123); drop the option" >&2; exit 2 ;;
    *) echo "unknown arg $1" >&2; exit 2 ;;
  esac
  shift
done
features="jni,whisper"
[[ $llm == 1 ]] && features="$features,llm"
[[ $parakeet == 1 ]] && features="$features,parakeet"
features="$features,remote,cloud,admin,library"
cd "$repo"
# Before anything is deleted or built.
if [[ $parakeet == 1 ]]; then
  if [[ -z "${SHERPA_ANDROID_LIBS:-}" || ! -f "$SHERPA_ANDROID_LIBS/libsherpa-onnx-c-api.so" ]]; then
    echo "parakeet needs SHERPA_ANDROID_LIBS=<tools/build-sherpa-android.sh output> (or pass --no-parakeet)" >&2
    exit 2
  fi
  # D80: refuse a sherpa-onnx build with TTS (espeak-ng) before spending a build on it.
  "$repo/tools/checks/no-tts-libs.sh" "$SHERPA_ANDROID_LIBS/libsherpa-onnx-c-api.so" "$SHERPA_ANDROID_LIBS/libonnxruntime.so" || exit 2
  # Point sherpa-onnx-sys at the prebuilts so it never downloads.
  export SHERPA_ONNX_LIB_DIR="$SHERPA_ANDROID_LIBS"
fi
out="$app/app/src/main/jniLibs"
rm -rf "$out/arm64-v8a"; mkdir -p "$out/arm64-v8a"
echo "features=$features -> $out/arm64-v8a"

export GGML_CPU_ARM_ARCH="${MURMUR_ARM_ARCH:-armv8.2-a+dotprod+fp16}"
# Android 15 requires 16 KB-aligned LOAD segments; NDK r27 still links 4 KB by default.
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384"
if [[ $llm == 1 ]]; then
  # llama-cpp-sys-2 drives the NDK CMake toolchain itself (ANDROID_ABI/PLATFORM from
  # cargo-ndk) and turns OpenMP off on Android; it must NOT see our whisper wrapper.
  (unset CMAKE_TOOLCHAIN_FILE
   cargo ndk -t arm64-v8a --platform 33 --link-libcxx-shared -o "$out" \
     build -p murmur-llm --release --lib)
fi
# whisper-rs-sys runs CMake; without the NDK toolchain file CMake 3.18 can't find
# the NDK ("Neither the NDK or a standalone toolchain was found").
export CMAKE_TOOLCHAIN_FILE="$app/tools/android-arm64.toolchain.cmake"
# --link-libcxx-shared: whisper.cpp is C++ and links libc++_shared.so, which must ship too.
cargo ndk -t arm64-v8a --platform 33 --link-libcxx-shared -o "$out" \
  build -p murmur-ffi --release --features "$features"
if [[ $parakeet == 1 ]]; then
  # The runtime libs murmur-ffi is NEEDED-linked against (not libsherpa-onnx-jni / -cxx-api).
  for l in libsherpa-onnx-c-api.so libonnxruntime.so; do cp -f "$SHERPA_ANDROID_LIBS/$l" "$out/arm64-v8a/$l"; done
fi
ls -la "$out/arm64-v8a/"
