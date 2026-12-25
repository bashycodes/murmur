#!/usr/bin/env bash
# Regression test for tools/check_native_so.sh, no NDK needed: a stub llvm-nm/llvm-readelf
# (ANDROID_NDK_HOME) and stub libs (MURMUR_JNILIBS_DIR, empty files) stand in for a local build.
#  1. Flake: the stub llvm-nm prints the wanted symbols first and then a long tail, so a reader
#     that exits on the first match (grep -q under pipefail) gets the producer killed by SIGPIPE.
#     The old gate failed most of these runs with "does not import SherpaOnnx..."; all must pass.
#  2. A real failure (a missing sherpa import) exits 1 and names the check.
#  3. A command dying after a failed check (ERR trap) keeps that check in the summary.
#  4. An unreadable libmurmur_ffi.so (here a directory: grep exits 2) fails the cloud-client scan.
# Usage: tools/check_native_so_test.sh [runs]   (default 20)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
app="$(cd "$here/.." && pwd)"
runs="${1:-20}"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
bin="$tmp/ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
libs="$tmp/jniLibs"
mkdir -p "$bin" "$libs"
for l in libmurmur_ffi libmurmur_llm libsherpa-onnx-c-api libc++_shared libonnxruntime; do : > "$libs/$l.so"; done
printf 'murmur-cloud\0reqwest\0' > "$libs/libmurmur_ffi.so"
grep -o 'Java_dev_murmur_\(core_NativeMurmurCore\|admin_NativeAdmin\|server_ServerLibraryNative\|server_AppUpdateNative\)_native[A-Za-z]*' "$app/JNI_CONTRACT.md" | sort -u > "$tmp/contract"
sherpa_syms="SherpaOnnxCreateOnlineRecognizer SherpaOnnxCreateOnlineStream SherpaOnnxOnlineStreamAcceptWaveform SherpaOnnxDecodeOnlineStream SherpaOnnxOnlineStreamInputFinished SherpaOnnxGetOnlineStreamResultAsJson"

cat > "$bin/llvm-nm" <<EOF
#!/usr/bin/env bash
# Stub: canned symbol tables; DROP_IMPORT removes one import from libmurmur_ffi.so,
# EXTRA_EXPORT adds an export to it.
mode=all; for a in "\$@"; do case "\$a" in --undefined-only) mode=undef ;; --defined-only) mode=def ;; esac; done
f="\$(basename "\${@: -1}")"
tail_lines() { seq -f "                 U filler_symbol_%g" 1 20000; }
case "\$f:\$mode" in
  libmurmur_ffi.so:undef)
    for s in $sherpa_syms; do [[ "\$s" == "\${DROP_IMPORT:-}" ]] || echo "                 U \$s"; done
    tail_lines ;;
  libmurmur_ffi.so:def)
    sed 's/^/0000000000001000 T /' "$tmp/contract"
    [[ -z "\${EXTRA_EXPORT:-}" ]] || echo "0000000000001000 T \$EXTRA_EXPORT" ;;
  libmurmur_ffi.so:all) echo "0000000000002000 T whisper_full"; tail_lines ;;
  libmurmur_llm.so:def)
    for s in murmur_llm_abi_version murmur_llm_backends murmur_llm_clean murmur_llm_free_string murmur_llm_info murmur_llm_load murmur_llm_prefill murmur_llm_prefill_cancel murmur_llm_set_draft murmur_llm_unload; do echo "0000000000001000 T \$s"; done ;;
  libsherpa-onnx-c-api.so:def) for s in $sherpa_syms; do echo "0000000000001000 T \$s"; done; tail_lines ;;
esac
EOF
cat > "$bin/llvm-readelf" <<'EOF'
#!/usr/bin/env bash
# Stub: every .so has one 16 KB-aligned LOAD segment and needs only bionic; READELF_FAIL=1 dies.
[[ -z "${READELF_FAIL:-}" ]] || exit 3
case "$1" in
  -lW) echo "  LOAD 0x000000 0x0000000000000000 0x0000000000000000 0x001000 0x001000 R E 0x4000" ;;
  -dW) echo " 0x0000000000000001 (NEEDED) Shared library: [libc.so]" ;;
esac
EOF
chmod +x "$bin/llvm-nm" "$bin/llvm-readelf"

# GATE=<path> runs another copy of the gate (e.g. the old one, to watch it flake).
gate() { ANDROID_NDK_HOME="$tmp/ndk" MURMUR_JNILIBS_DIR="${LIBS:-$libs}" "${GATE:-$here/check_native_so.sh}"; }
bad=0
for _ in $(seq 1 "$runs"); do
  if ! out=$(gate 2>&1); then bad=$((bad + 1)); last="$out"; fi
done
if (( bad )); then
  echo "FAIL flake: $bad/$runs passing gate runs exited non-zero; last output:"; echo "$last"; exit 1
fi
echo "ok: $runs/$runs gate runs passed with long nm output (no SIGPIPE flake)"

# expect_fail <what> <line-regex>...: the gate (with the caller's env) exits 1 and prints each line.
expect_fail() {
  local what="$1" out re; shift
  if out=$(gate 2>&1); then echo "FAIL: gate passed with $what"; echo "$out"; exit 1; fi
  for re in "$@"; do
    grep -qE -- "$re" <<<"$out" || { echo "FAIL: $what: no line matching '$re'"; echo "$out"; exit 1; }
  done
  echo "ok: $what exits 1 and says: $*"
}
DROP_IMPORT=SherpaOnnxDecodeOnlineStream expect_fail "a missing sherpa import" \
  '^FAIL \[sherpa-online\]: libmurmur_ffi.so: does not import SherpaOnnxDecodeOnlineStream' \
  'failed checks: sherpa-online $'
EXTRA_EXPORT=Java_dev_murmur_core_NativeMurmurCore_nativeMadeUp READELF_FAIL=1 expect_fail "a crash after a failed check" \
  '^FAIL \[contract\]: EXTRA' '^FAIL \[internal\]: line [0-9]+: .*llvm-readelf.* exited 3' \
  'failed checks: contract internal$'
unreadable="$tmp/unreadable"; cp -r "$libs" "$unreadable"; rm "$unreadable/libmurmur_ffi.so"; mkdir "$unreadable/libmurmur_ffi.so"
LIBS="$unreadable" expect_fail "an unreadable libmurmur_ffi.so" \
  '^FAIL \[cloud-client\]: grep exited 2'
# D80: a sherpa-onnx build with TTS (espeak-ng code in the .so) fails the gate.
tts="$tmp/tts"; cp -r "$libs" "$tts"; printf 'x\0Wrong version of espeak-ng-data\0' > "$tts/libsherpa-onnx-c-api.so"
LIBS="$tts" expect_fail "a sherpa-onnx build with TTS" \
  '^FAIL \[no-tts\]: libsherpa-onnx-c-api.so: 1 espeak-ng/piper markers' 'failed checks: no-tts $'
