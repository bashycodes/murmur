#!/usr/bin/env bash
# D28 host test: build crates/murmur-ffi for the HOST with features jni,cloud,llm and run
# NativeMurmurCoreCloudHostTest: the shipped Kotlin OpenRouter path (DevSettings → EngineRoute →
# nativeOpenRouter, nativeMigrateCloud, nativeCloudCatalog, nativeCleanupStatus,
# nativeSetCloudModel / nativeSetCleanup, nativeCloudKeyInfo) against the real router +
# murmur-cloud. The OpenRouter address is fixed, so the test never sets a key: every cloud call is
# refused up front. No keys, no network. KeyAddressHostTest: which AI server on this machine gets
# the saved key when it changes during an engine load (D228). PluginKeyUiTest: what a webhook plugin sends (D256).
# NativeMurmurCoreHostTest: a session on a mock engine through the shell's own engine assembly.
# Fails when a test fails, is skipped or is missing: a skip here means the library was not tested.
# Usage: tools/host_cloud/run.sh [full test class name ...]   (default: the four above)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
app="$(cd "$here/../.." && pwd)"
repo="$(cd "$app/../.." && pwd)"
[ $# -gt 0 ] || set -- dev.murmur.core.NativeMurmurCoreCloudHostTest dev.murmur.core.KeyAddressHostTest dev.murmur.ui.PluginKeyUiTest dev.murmur.core.NativeMurmurCoreHostTest
(cd "$repo" && cargo build -q -p murmur-ffi --release --features jni,cloud,llm --lib)
lib="${CARGO_TARGET_DIR:-$repo/target}/release"
test -f "$lib/libmurmur_ffi.so"
cd "$app"
# One run each: a process loads the library for one test class loader only, the others would skip.
for t in "$@"; do
  ./gradlew ${GRADLE_FLAGS:-} testDebugUnitTest --rerun -Pmurmur.jniLibDir="$lib" --tests "$t"
  python3 -I - "$app" "$t" <<'PY'
import sys, xml.etree.ElementTree as ET, pathlib
p = pathlib.Path(sys.argv[1], f"app/build/test-results/testDebugUnitTest/TEST-{sys.argv[2]}.xml")
r = ET.parse(p).getroot()
run, skipped = int(r.get("tests")), int(r.get("skipped"))
print(f"{sys.argv[2]}: {run} run, {int(r.get('failures'))+int(r.get('errors'))} failed, {skipped} skipped")
if run == 0 or skipped:
    sys.exit(f"FAIL {sys.argv[2]}: every test must run on the real library")
PY
done
