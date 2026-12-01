#!/usr/bin/env bash
# Build the installable APK into dist/ (git-ignored) and record its size and SHA-256 in
# dist/SHA256SUMS + dist/sizes.txt (copy into INSTALL.md "Live test on phone").
#   debug:   debug-signed (this machine's ~/.android/debug.keystore), installable as is.
#   release: signed when murmur.release.* / MURMUR_RELEASE_* are set (app/build.gradle.kts), else
#            *-release-unsigned.apk (not installable until signed; INSTALL.md "Release build").
# Native libs must be built first: tools/build-native.sh.
# The old APKs are deleted before assembling: AGP's incremental packaging otherwise leaves the
# previous libmurmur_ffi.so's bytes as a hole in the rewritten APK (+4.6 / +9 MB seen after a
# native rebuild), which inflates the file but not its contents.
# Usage: tools/dist.sh [--debug-only]
set -euo pipefail
app="$(cd "$(dirname "$0")/.." && pwd)"
cd "$app"
release=1; [[ "${1:-}" == "--debug-only" ]] && release=0
[[ -f "app/src/main/jniLibs/arm64-v8a/libmurmur_ffi.so" ]] || { echo "missing native libs: tools/build-native.sh" >&2; exit 2; }
rm -rf app/build/outputs/apk dist
mkdir -p dist
tasks=(assembleDebug)
[[ $release == 1 ]] && tasks+=(assembleRelease)
# Offline by default (this box never downloads); CI sets GRADLE_FLAGS="--no-daemon".
./gradlew ${GRADLE_FLAGS---offline} -q "${tasks[@]}"
cp app/build/outputs/apk/debug/app-debug.apk dist/murmur-debug.apk
tools/probes/check_native_so.sh dist/murmur-debug.apk > dist/check.txt 2>&1 \
  || { cat dist/check.txt >&2; echo "native gate failed (see the FAIL lines above)" >&2; exit 1; }
if [[ $release == 1 ]]; then
  for r in app/build/outputs/apk/release/*.apk; do
    cp "$r" "dist/murmur-$(basename "$r" | sed -E "s/^app-//")"
  done
fi
(cd dist && sha256sum ./*.apk | sed 's| \./| |' > SHA256SUMS)
(cd dist && for a in ./*.apk; do printf '%s %s %s\n' "$(basename "$a")" "$(stat -c %s "$a")" "$(sha256sum "$a" | cut -d' ' -f1)"; done) > dist/sizes.txt
awk '{ printf "| `%s` | %.1f MB | `%s` |\n", $1, $2/1e6, $3 }' dist/sizes.txt
