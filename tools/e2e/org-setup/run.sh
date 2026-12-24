#!/usr/bin/env bash
# "Set up with my organization" (D222) end to end on one machine: the Windows
# app's setup steps (apps/murmur-windows/src/org_setup.rs), from an empty
# profile to applied settings and an installed synthetic model, against a
# murmur-server built from this checkout in a process of its own, on loopback,
# with an organization setup and a mock AI server.
#
#   tools/e2e/org-setup/run.sh
#
# Everything it writes is in temp folders; no model, key or network is needed.
# Builds honour CARGO_TARGET_DIR and BUILD_PREFIX, as in ../airgap/run.sh. The
# clicks are counted by apps/murmur-windows/tools/settings_mock/check_org_setup.py.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"

cd "$ROOT"
# shellcheck disable=SC2086
${BUILD_PREFIX:-} cargo build --offline -j 2 -p murmur-server --no-default-features --features tls
cd apps/murmur-windows
# shellcheck disable=SC2086
MURMUR_SERVER_BIN="$TARGET/debug/murmur-server" \
    ${BUILD_PREFIX:-} cargo test --offline -j 2 --test org_setup
