#!/usr/bin/env bash
# Tests tools/checks/ui-names.sh on a scratch tree: a retired name in a string
# fails, the same name in a comment or an identifier passes.
set -euo pipefail
check="$(cd "$(dirname "$0")" && pwd)/ui-names.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
src="$tmp/apps/murmur-windows/ui/src"
mkdir -p "$src"
printf '%s\n' '// Your server, in a comment' 'enum A { Scratchpad, B }' 'go(HotkeyAction::Scratchpad)' 'vec![Scratchpad]' 'const w = "cloud";' 'const id = "scratchpad";' 'const ok = "Murmur server";' >"$src/a.ts"
"$check" "$tmp" >/dev/null || { echo "FAIL: clean tree rejected"; exit 1; }
for bad in 'const bad = "Your server";' 'label("YOUR SERVER")' 'const t = "Open Scratchpad' '<h1>Scratchpad</h1>'; do
  cp "$src/a.ts" "$tmp/clean.ts"
  echo "$bad" >>"$src/a.ts"
  if "$check" "$tmp" >/dev/null 2>&1; then echo "FAIL: passed: $bad"; exit 1; fi
  mv "$tmp/clean.ts" "$src/a.ts"
done
echo "ok: ui-names"
