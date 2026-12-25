#!/usr/bin/env bash
# Static checks on the packaged native libs (no device needed):
#  1. every C symbol in JNI_CONTRACT.md is exported by libmurmur_ffi.so;
#  2. every LOAD segment of every .so is >= 16 KB aligned (Android 15 16 KB pages);
#  3. NEEDED libs are bionic or shipped next to it (libc++_shared.so);
#  4. optional APK: zipalign -P 16 says the .so entries are page-aligned + stored.
#  4b. no .so carries espeak-ng/piper (sherpa-onnx TTS, GPL-3.0; D80).
#  5. libmurmur_ffi.so carries the cloud STT client (D18, feature `cloud`), the D39 admin natives
#     (`admin`) and the D41 model-library natives (`library`).
# Every failed check prints "FAIL [<check>]: <why>", and the last line names the failed checks.
# No tool's output is piped into a reader that can exit early (grep -q): under pipefail the
# tool's SIGPIPE (141) failed the pipeline at random, which CI once reported as "libmurmur_ffi.so:
# does not import SherpaOnnxCreateOnlineRecognizer" while the same run counted 11 imports.
# Each tool runs once into a variable, and the checks match on that.
# Usage: tools/check_native_so.sh [app.apk]
# Test: tools/check_native_so_test.sh (stub toolchain via ANDROID_NDK_HOME + MURMUR_JNILIBS_DIR).
set -euo pipefail
app="$(cd "$(dirname "$0")/.." && pwd)"
ndk="${ANDROID_NDK_HOME:-$HOME/Android/Sdk/ndk/27.2.12479018}"
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
[[ "${1:-}" != --flavor ]] || { echo "--flavor is gone: the app has one build (D123)" >&2; exit 2; }
dir="${MURMUR_JNILIBS_DIR:-$app/app/src/main/jniLibs/arm64-v8a}"
echo "native libs: $dir"
so="$dir/libmurmur_ffi.so"
failed=()
# fail <check> <why>: report a failed check by name; the gate exits 1 at the end.
fail() { echo "FAIL [$1]: $2"; failed+=("$1"); }
# A command that dies outside a check (missing tool, unreadable .so) still says what it was.
trap 'echo "FAIL [internal]: line $LINENO: \`$BASH_COMMAND\` exited $?"; echo "native gate: failed checks: ${failed[*]:-} internal"' ERR
# has_word <text> <word>: exact-word match on captured output.
has_word() { grep -qw -- "$2" <<<"$1"; }

want=$(grep -o 'Java_dev_murmur_core_NativeMurmurCore_native[A-Za-z]*' "$app/JNI_CONTRACT.md" | sort -u)
# D39 / D41 / D233: also the admin API (`admin`), the model library and app updates (`library`).
want=$(printf '%s\n%s\n' "$want" "$(grep -o 'Java_dev_murmur_\(admin_NativeAdmin\|server_ServerLibraryNative\|server_AppUpdateNative\)_native[A-Za-z]*' "$app/JNI_CONTRACT.md")" | sort -u)
so_def=$("$bin/llvm-nm" -D --defined-only "$so")
so_undef=$("$bin/llvm-nm" -D --undefined-only "$so")
have=$(awk '$2=="T" && $3 ~ /^Java_/ {print $3}' <<<"$so_def" | sort -u)
missing=$(comm -23 <(echo "$want") <(echo "$have"))
extra=$(comm -13 <(echo "$want") <(echo "$have"))
echo "contract symbols: $(echo "$want" | wc -l) wanted, $(echo "$have" | wc -l) exported"
[[ -z "$missing" ]] || fail contract "MISSING: $missing"
[[ -z "$extra" ]] || fail contract "EXTRA (not in contract): $extra"
for f in "$dir"/*.so; do
  hdr=$("$bin/llvm-readelf" -lW "$f")
  bad=$(awk '$1=="LOAD"{a=strtonum($NF); if (a < 16384) print $NF}' <<<"$hdr")
  if [[ -n "$bad" ]]; then fail load-align "$(basename "$f"): LOAD align < 16 KB: $bad"
  else echo "$(basename "$f"): LOAD segments 16 KB aligned"; fi
done
# D80: no .so carries sherpa-onnx's text-to-speech code (espeak-ng, GPL-3.0; piper).
for f in "$dir"/*.so; do
  rc=0; tts=$(LC_ALL=C grep -a -c -E 'espeak-ng|espeak_|piper_phonemize|phontab' "$f") || rc=$?
  case $rc in
    0) fail no-tts "$(basename "$f"): $tts espeak-ng/piper markers (use tools/build-sherpa-android.sh's no-TTS sherpa-onnx)" ;;
    1) echo "$(basename "$f"): no espeak-ng/piper code" ;;
    *) fail no-tts "grep exited $rc reading $f" ;;
  esac
done
for f in "$dir"/*.so; do
  dyn=$("$bin/llvm-readelf" -dW "$f")
  for n in $(sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p' <<<"$dyn"); do
    case "$n" in libc.so|libm.so|libdl.so|liblog.so|libandroid.so) ;;
      *) [[ -f "$dir/$n" ]] || fail needed "$(basename "$f"): NEEDED $n not shipped" ;;
    esac
  done
done
llm="$dir/libmurmur_llm.so"
if [[ -f "$llm" ]]; then
  # The plugin must export only the murmur_llm_* C ABI (murmur-core/src/llama.rs); exporting its
  # ggml would let the dynamic linker interpose it with whisper's ggml in libmurmur_ffi.so.
  llm_def=$("$bin/llvm-nm" -D --defined-only "$llm")
  llm_have=$(awk '$2=="T"{print $3}' <<<"$llm_def" | sort -u)
  llm_want=$(printf '%s\n' murmur_llm_abi_version murmur_llm_backends murmur_llm_clean murmur_llm_free_string murmur_llm_info murmur_llm_load murmur_llm_prefill murmur_llm_prefill_cancel murmur_llm_set_draft murmur_llm_unload)
  if [[ "$llm_have" == "$llm_want" ]]; then echo "libmurmur_llm.so: exports exactly the 10 murmur_llm_* symbols"
  else fail llm-exports "libmurmur_llm.so: unexpected exports: $(comm -3 <(echo "$llm_have") <(echo "$llm_want") | tr -d '\t' | tr '\n' ' ')"; fi
  if grep -q ' T ggml_' <<<"$so_def"; then
    echo "note: libmurmur_ffi.so exports ggml_* (whisper's); the plugin keeps its own ggml private"
  fi
else
  echo "libmurmur_llm.so: not packaged (AI cleanup unavailable; build with --llm)"
fi
so_all=$("$bin/llvm-nm" "$so" 2>/dev/null || true)  # a stripped .so has no symtab: count 0
echo "whisper linked: $(grep -c ' whisper_full' <<<"$so_all" || true) whisper_full* symbols"
# D33/H5: the Hebrew zipformer runs on sherpa's *online* recognizer: libmurmur_ffi.so must import
# it and the shipped libsherpa-onnx-c-api.so must export it (offline-only builds lack it).
sherpa="$dir/libsherpa-onnx-c-api.so"
if [[ -f "$sherpa" ]]; then
  sherpa_def=$("$bin/llvm-nm" -D --defined-only "$sherpa")
  for sym in SherpaOnnxCreateOnlineRecognizer SherpaOnnxCreateOnlineStream SherpaOnnxOnlineStreamAcceptWaveform SherpaOnnxDecodeOnlineStream SherpaOnnxOnlineStreamInputFinished SherpaOnnxGetOnlineStreamResultAsJson; do
    has_word "$so_undef" "$sym" || fail sherpa-online "libmurmur_ffi.so: does not import $sym (feature parakeet)"
    has_word "$sherpa_def" "$sym" || fail sherpa-online "libsherpa-onnx-c-api.so: does not export $sym"
  done
  echo "sherpa online (zipformer): $(grep -c 'SherpaOnnx.*Online' <<<"$so_undef" || true) online symbols imported"
fi
# D18: the cloud STT client is linked (feature cloud). Fails closed: rc 1 is missing, anything
# else (unreadable .so) fails too.
for m in murmur-cloud reqwest; do
  rc=0; grep -qa -- "$m" "$so" || rc=$?
  case $rc in
    0) ;;
    1) fail cloud-client "libmurmur_ffi.so lacks '$m' (tools/build-native.sh adds feature cloud)" ;;
    *) fail cloud-client "grep exited $rc reading $so" ;;
  esac
done
[[ " ${failed[*]:-} " == *" cloud-client "* ]] || echo "cloud STT client linked (feature cloud)"
if [[ -n "${1:-}" ]]; then
  za="$(find "${ANDROID_HOME:-$HOME/Android/Sdk}"/build-tools -mindepth 1 -maxdepth 1 | sort -V | tail -1)/zipalign"
  # zipalign -c exits non-zero when an entry is misaligned; its per-entry lines say which.
  za_rc=0; za_out=$("$za" -c -P 16 -v 4 "$1") || za_rc=$?
  bad=$(grep -E 'lib/.*\.so' <<<"$za_out" | grep -v '(OK' || true)
  if [[ -n "$bad" ]]; then fail apk-align "APK: .so not 16 KB aligned: $bad"
  elif [[ $za_rc != 0 ]]; then fail apk-align "APK: zipalign -c exited $za_rc"
  else echo "APK: lib/*.so entries 16 KB aligned (zipalign -P 16)"; fi
  listing=$(unzip -lv "$1")
  awk '/lib\/.*\.so/{print "  " $8, $1, "bytes", $2}' <<<"$listing"
fi
trap - ERR
if (( ${#failed[@]} )); then
  echo "native gate: failed checks: $(printf '%s\n' "${failed[@]}" | sort -u | tr '\n' ' ')"
  exit 1
fi
echo "native gate: all checks passed"
