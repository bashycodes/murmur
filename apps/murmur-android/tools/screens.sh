#!/usr/bin/env bash
# Draws the app's screens without a phone (ScreensTest, Robolectric): each in light, dark and dark at
# the largest font, a long page to its end, plus an index.html to look at them side by side.
# Usage: tools/screens.sh [name-filter] [--out DIR]
#   name-filter  only the screens whose name contains it: settings, home, engines-server, …
#   --out DIR    where the pictures go (default app/build/screens); pictures of other screens stay, so a
#                filtered run renews its own pictures in a full set
# GRADLE_OPTS reaches Gradle, e.g. "-Dorg.gradle.daemon=false -Dorg.gradle.workers.max=1".
set -euo pipefail
start=$SECONDS
usage() { echo "usage: $0 [name-filter] [--out DIR]" >&2; exit 2; }
filter="" out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --out) [ $# -ge 2 ] || usage; out=$(realpath -m -- "$2"); shift 2 ;;
    -*) usage ;;
    *) [ -z "$filter" ] || usage; filter=$1; shift ;;
  esac
done
cd "$(dirname "$0")/.."
out=${out:-$PWD/app/build/screens}
# A fresh worktree has no local.properties.
[ -f local.properties ] || export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"

drawn=app/build/reports/screens/all
rm -rf "$drawn"
# A screen that fails is named, and the others are still drawn and copied.
status=0
./gradlew --offline -q :app:testDebugUnitTest --rerun --tests dev.murmur.ui.ScreensTest "-Pmurmur.screens=$filter" || status=$?
[ -d "$drawn" ] || { echo "screens: nothing was drawn" >&2; exit 1; }
mkdir -p "$out"
# What this run was asked to draw: a renamed, removed or failed screen must not show its old picture.
rm -f -- "$out"/*"$filter"*-{light,dark,dark-largest}.png
find "$drawn" -name '*.png' -exec cp -t "$out" -- {} +

python3 -I - "$out" <<'PY'
import html, pathlib, sys
out = pathlib.Path(sys.argv[1])
looks = ["light", "dark", "dark-largest"]
names = sorted(p.name[: -len("-light.png")] for p in out.glob("*-light.png"))
def shot(name, look):
    src = html.escape(f"{name}-{look}.png")
    return f'<a href="{src}"><img src="{src}" alt="{html.escape(name)}, {look}" loading="lazy"></a>'
rows = "".join(f'<section id="{html.escape(n)}"><h2>{html.escape(n)}</h2>{"".join(shot(n, l) for l in looks)}</section>' for n in names)
nav = " ".join(f'<a href="#{html.escape(n)}">{html.escape(n)}</a>' for n in names)
(out / "index.html").write_text(f"""<!doctype html><meta charset="utf-8"><title>Murmur screens</title>
<style>body{{font:15px system-ui;margin:24px;background:#888;color:#111}}nav a{{color:#111;margin-right:8px}}section{{margin-top:32px}}img{{width:300px;margin-right:16px;vertical-align:top}}</style>
<nav>{nav}</nav>{rows}
""", encoding="utf-8")
PY
echo "$(ls "$drawn" | wc -l) pictures in $out (index.html) in $((SECONDS - start)) s"
exit $status
