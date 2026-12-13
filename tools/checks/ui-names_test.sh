#!/usr/bin/env bash
# Tests tools/checks/ui-names.sh on a scratch tree: a retired name in a string
# fails, the same name in a comment or an identifier passes.
set -euo pipefail
check="$(cd "$(dirname "$0")" && pwd)/ui-names.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
src="$tmp/apps/murmur-windows/ui/src"
mkdir -p "$src"
printf '%s\n' '// Your server, in a comment' 'enum A { Scratchpad, B }' 'const ok = "Murmur server";' >"$src/a.ts"
"$check" "$tmp" >/dev/null || { echo "FAIL: clean tree rejected"; exit 1; }
echo 'const bad = "Your server";' >>"$src/a.ts"
if "$check" "$tmp" >/dev/null 2>&1; then echo "FAIL: retired name passed"; exit 1; fi
echo "ok: ui-names"
