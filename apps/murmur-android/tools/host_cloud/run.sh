#!/usr/bin/env bash
# D28 host test: build crates/murmur-ffi for the HOST with features jni,cloud and run
# NativeMurmurCoreCloudHostTest: the shipped Kotlin OpenRouter path (DevSettings → EngineRoute →
# nativeOpenRouter, nativeMigrateCloud, nativeCloudCatalog, nativeCleanupStatus,
# nativeSetCloudModel / nativeSetCleanup, nativeCloudKeyInfo) against the real router +
# murmur-cloud. The OpenRouter address is fixed, so the test never sets a key: every cloud call is
# refused up front. No keys, no network. KeyAddressHostTest: which AI server on this machine gets
# the saved key when it changes during an engine load (D228).
# Usage: tools/host_cloud/run.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
app="$(cd "$here/../.." && pwd)"
repo="$(cd "$app/../.." && pwd)"
(cd "$repo" && cargo build -q -p murmur-ffi --release --features jni,cloud --lib)
lib="${CARGO_TARGET_DIR:-$repo/target}/release"
test -f "$lib/libmurmur_ffi.so"
cd "$app"
# One run each: a process loads the library for one test class loader only, the other would skip.
for t in NativeMurmurCoreCloudHostTest KeyAddressHostTest; do
  ./gradlew testDebugUnitTest -q --rerun -Pmurmur.jniLibDir="$lib" --tests "dev.murmur.core.$t"
  python3 -I - "$app" "$t" <<'PY'
import sys, xml.etree.ElementTree as ET, pathlib
p = pathlib.Path(sys.argv[1], f"app/build/test-results/testDebugUnitTest/TEST-dev.murmur.core.{sys.argv[2]}.xml")
r = ET.parse(p).getroot()
print(f"{sys.argv[2]}: {r.get('tests')} run, {int(r.get('failures'))+int(r.get('errors'))} failed, {r.get('skipped')} skipped")
PY
done
