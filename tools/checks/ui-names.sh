#!/usr/bin/env bash
# D198: one name per concept in both apps. Fails when a retired name
# ("Your server", "Scratchpad", "AI provider"...) is back in UI code: string
# literals and markup of the Windows UI, the apps' Rust and Kotlin sources and
# Android's strings. Comment lines are skipped; keys, ids and file names that
# keep an old name go in ui-names-allow.txt (`path:text on the line`).
# Usage: ui-names.sh [repo root]
set -euo pipefail
root="${1:-$(cd "$(dirname "$0")/../.." && pwd)}"
allow="$(cd "$(dirname "$0")" && pwd)/ui-names-allow.txt"
cd "$root"
# Phrases in any case ("YOUR SERVER" section labels too); "Scratchpad" and
# "Cloud" only capitalised, and Scratchpad not as a code identifier
# (`HotkeyAction::Scratchpad,`), since lowercase ids and wire values keep them.
old='your server|your own ai server|home server|ai provider|quick note|writing style|pop-up'
cap='(^|[^:A-Za-z_[])Scratchpad([^],;)A-Za-z_]|$)|"Cloud"|Cloud · OpenRouter'
files=$( { find apps/murmur-windows/ui/src apps/murmur-windows/ui/dist apps/murmur-windows/src \
  apps/murmur-android/app/src/main crates/*/src -type f \
  \( -name '*.ts' -o -name '*.rs' -o -name '*.kt' -o -name 'strings.xml' -o -path '*/ui/dist/*.html' \) \
  ! -name '*.d.ts' 2>/dev/null || true; } | sort)
hits=$(for f in $files; do
  # Drop whole-line comments and trailing ` // ...` comments, keep line numbers.
  t=$(sed -E 's@^\s*(//|/\*|\*|<!--|#).*@@; s@ // .*$@@' "$f")
  { grep -niE "$old" <<<"$t"; grep -nE "$cap" <<<"$t"; } | sort -t: -k1,1n -u | sed "s#^#$f:#" || true
done)
left=$(printf '%s\n' "$hits" | { grep -v '^$' || true; } | while IFS= read -r h; do
  f=${h%%:*}; line=${h#*:}; line=${line#*:}
  ok=0
  while IFS= read -r a; do
    [[ -z "$a" || "$a" == \#* ]] && continue
    [[ "$f" == "${a%%:*}" && "$line" == *"${a#*:}"* ]] && { ok=1; break; }
  done < "$allow"
  [ "$ok" = 1 ] || echo "$h"
done)
if [ -n "$left" ]; then
  echo "Retired UI names (GLOSSARY.md, D198); rename, or allow a non-UI use in $allow:" >&2
  echo "$left" >&2
  exit 1
fi
echo "ui names ok ($(echo "$files" | wc -l) files)"
