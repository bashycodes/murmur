#!/usr/bin/env bash
# "Set up with my organization" (D225) end to end without a device: the app under Robolectric with
# a host libmurmur_ffi.so, against a real murmur-server on 127.0.0.1 (two imported keys, one of them
# for a stand-in AI server too, an organization setup, a synthetic model and a Hebrew one in the library, mock speech).
# From a fresh install, two typed fields and two taps to a finished dictation, and one request to the
# AI server, the test of the key that is for it: core/OrgSetupHostTest.kt. Then the Windows app's tests against the same binary.
# Usage: [ANDROID_ONLY=1] tools/org_setup_e2e/run.sh [gradle arguments]
# On a shared machine: CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=2 tools/org_setup_e2e/run.sh --offline
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
app="$(cd "$here/../.." && pwd)"
repo="$(cd "$app/../.." && pwd)"
bin="${CARGO_TARGET_DIR:-$repo/target}/debug"
work="$app/app/build/org-setup-e2e"
rm -rf "$work"; mkdir -p "$work/library/synthetic" "$work/library/synthetic-he"
export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--I/usr/lib/gcc/x86_64-linux-gnu/13/include}"
(cd "$repo" && cargo build -q -p murmur-ffi --features jni,admin,library,cloud --lib && cargo build -q -p murmur-server --no-default-features --bin murmur-server)
both="sk-synthetic-e2e-both"; plain="sk-synthetic-e2e-plain"
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true' EXIT
python3 -I - "$work/ai-port" "$both" > "$work/ai.log" 2>&1 <<'PY' &
import http.server, pathlib, sys
class AiServer(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200 if self.headers["Authorization"] == f"Bearer {sys.argv[2]}" else 401)
        self.send_header("Content-Length", "11")
        self.end_headers()
        self.wfile.write(b'{"data":[]}')
    do_POST = do_GET
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), AiServer)
pathlib.Path(sys.argv[1]).write_text(str(s.server_port))
s.serve_forever()
PY
pids+=($!)
for _ in $(seq 50); do [[ -s "$work/ai-port" ]] && break; sleep 0.1; done
port=$((20000 + RANDOM % 20000))
printf 'host-e2e-token-0123456789abcdef' > "$work/token"; chmod 600 "$work/token"
head -c 3000000 /dev/urandom > "$work/library/synthetic/ggml-synthetic.bin"
printf 'kind = "stt"\ntitle = "Synthetic"\nengine = "whisper"\n' > "$work/library/synthetic/model.toml"
for f in encoder.int8.onnx decoder.int8.onnx joiner.int8.onnx tokens.txt; do head -c 500000 /dev/urandom > "$work/library/synthetic-he/$f"; done
printf 'kind = "hebrew"\ntitle = "Synthetic Hebrew"\nengine = "parakeet"\n' > "$work/library/synthetic-he/model.toml"
cat > "$work/org-setup.toml" <<EOT
name = "Example Org"
languages = ["en", "he"]
cleanup_level = "high"
[engines]
speech = "server"
translate = "own_ai"
[ai]
chat_model = "example-chat"
timeout_ms = 9000
[speech_model_source]
library = "synthetic"
EOT
cat > "$work/config.toml" <<EOT
bind = ["127.0.0.1:$port"]
token_file = "$work/token"
state_dir = "$work/state"
workers = 1
ai_url = "http://127.0.0.1:$(cat "$work/ai-port")"
org_setup = "$work/org-setup.toml"
[library]
dir = "$work/library"
[model]
asr_backend = { mock = { text = "hello btw" } }
EOT
"$bin/murmur-server" --config "$work/config.toml" keys import - --ai <<< "ann,$both"
"$bin/murmur-server" --config "$work/config.toml" keys import - <<< "ben,$plain"
"$bin/murmur-server" --config "$work/config.toml" > "$work/server.log" 2>&1 &
pids+=($!)
for _ in $(seq 50); do grep -q "ready" "$work/server.log" && break; sleep 0.2; done
grep -q "ready" "$work/server.log" || { cat "$work/server.log"; exit 1; }
cd "$app"
./gradlew --no-daemon "$@" testDebugUnitTest -q --rerun -Pmurmur.jniLibDir="$bin" \
  -Pmurmur.server="127.0.0.1:$port/$both/$plain" --tests 'dev.murmur.core.OrgSetupHostTest'
# A skipped test is no pass.
counts="$(grep -om1 'tests="[0-9]*" skipped="[0-9]*" failures="[0-9]*" errors="[0-9]*"' app/build/test-results/testDebugUnitTest/TEST-dev.murmur.core.OrgSetupHostTest.xml)"
echo "OrgSetupHostTest: $counts"
[[ "$counts" == 'tests="2" skipped="0" failures="0" errors="0"' ]]
# Every request is a line in ai.log.
[[ "$(cut -d'"' -f2- "$work/ai.log")" == 'GET /v1/models HTTP/1.1" 200 -' ]] || { echo "the AI server was asked:"; cat "$work/ai.log"; exit 1; }
[[ -z "${ANDROID_ONLY:-}" ]] || exit 0
cd "$repo/apps/murmur-windows"
MURMUR_SERVER_BIN="$bin/murmur-server" cargo test -q --test org_setup
