#!/usr/bin/env python3
"""Regenerate the app icons from the Murmur mark in docs/brand/.

Writes:
  apps/murmur-android/app/src/main/res/drawable/ic_launcher_foreground.xml
      the white mark as a VectorDrawable on the 108 dp adaptive-icon canvas
      (also the themed-icon monochrome layer)
  apps/murmur-android/app/src/main/res/drawable/ic_stat_murmur.xml
      the same white mark on a 24 dp canvas: the notification small icon
  apps/murmur-android/app/src/main/res/drawable/ic_launcher_background.xml
      the tile gradient of docs/brand/murmur-app.svg
  apps/murmur-android/app/src/main/res/drawable/ic_bubble_tile.xml
      the resting dictation bubble itself: a flat rounded-square tile in the
      light violet of docs/brand/murmur-app.svg's gradient, edged and marked
      in the bubble's vast-950 (the bars of murmur-mark-mono.svg at
      murmur-app.svg's mark scale, re-centred on the tile from the bars'
      bounding box), so it reads on light, dark and violet apps
  apps/murmur-windows/icons/{32x32.png,icon.png,icon.ico}
      rendered from docs/brand/murmur-app.svg; icon.ico holds 16-256 px
  docs/brand/murmur-social.png
      1280x640 GitHub social preview: the mark and the "Murmur" wordmark

The bars (x, y, width, height, rx) are read from
docs/brand/murmur-mark-mono.svg (and murmur-mark.svg), the tile gradient from
docs/brand/murmur-app.svg, so a change to the mark only needs the SVGs edited
and this script re-run.

PNG rendering uses Playwright's headless Chromium (ImageMagick drops the
tile gradient). Needs `pip install playwright` and `playwright install
chromium`; the Android output needs neither (`--android-only`).
"""
import argparse
import base64
import re
import struct
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BRAND = ROOT / "docs/brand"
ANDROID_RES = ROOT / "apps/murmur-android/app/src/main/res/drawable"
WIN_ICONS = ROOT / "apps/murmur-windows/icons"
FONT = ROOT / "apps/murmur-windows/ui/dist/fonts/Figtree.woff2"
ICO_SIZES = (16, 24, 32, 48, 64, 128, 256)
SVG_NS = "{http://www.w3.org/2000/svg}"

# Adaptive icons: 108 dp canvas, the launcher mask shows the middle 72 dp and
# only a 66 dp circle is guaranteed. 44 dp of mark width keeps its corners
# inside that circle.
CANVAS_DP = 108
MARK_WIDTH_DP = 44
SOCIAL_W, SOCIAL_H = 1280, 640
# Status-bar icons: a 24 dp canvas with 2 dp of padding each side.
STATUS_DP = 24
STATUS_MARK_DP = 20
# The bubble tile's corner radius in its 256-unit viewBox: 28 % of its size, a rounder squircle
# than the launcher tile's 56 (22 %) so it reads as a button at 36-56 dp. BubbleGeometry's
# TILE_CORNER_FRACTION must match (its shadow is drawn to this shape).
BUBBLE_TILE_RX = 72
# Edge round the tile, in viewBox units: 1.75 dp on the 56 dp bubble, 1.1 dp on the 36 dp one.
# The violet alone is 2.7:1 on white; the dark edge gives 17:1 there (and 3:1 on brand violet).
BUBBLE_TILE_EDGE = 8
# Mark and edge colour: vast-950, the bubble pill's colour (BubbleColors.surface). 6.4:1 on the tile.
BUBBLE_INK = "#1A1A1A"


def parse_svg(name):
    root = ET.parse(BRAND / name).getroot()
    if root.get("width") != "256" or root.get("height") != "256":
        sys.exit(f"{name}: expected width=256 height=256, the renderer resizes those")
    return root


def read_bars(name):
    """(x, y, w, h, rx) of each bar in the 256-unit mark viewBox of name."""
    rects = list(parse_svg(name).iter(f"{SVG_NS}rect"))
    if not rects:
        sys.exit(f"{name}: no <rect> bars found")
    return [tuple(float(r.get(k, 0)) for k in ("x", "y", "width", "height", "rx")) for r in rects]


def read_gradient(name):
    """(x1, y1, x2, y2) as box fractions and [(offset, colour)] of name's one linearGradient."""
    grads = list(parse_svg(name).iter(f"{SVG_NS}linearGradient"))
    if len(grads) != 1:
        sys.exit(f"{name}: expected one linearGradient, found {len(grads)}")
    g = grads[0]
    ends = tuple(float(g.get(k)) for k in ("x1", "y1", "x2", "y2"))
    stops = [(float(s.get("offset")), s.get("stop-color").upper()) for s in g.iter(f"{SVG_NS}stop")]
    return ends, stops


def gradient_items(stops):
    """The <item> stop list of a VectorDrawable <gradient>, indented for an aapt:attr fill."""
    return "\n".join(f'                <item android:offset="{o:g}" android:color="#FF{c[1:]}" />'
                     for o, c in stops)


def bar_path(x, y, w, h, rx):
    """VectorDrawable path for a rounded bar (rx clamped to w/2, as SVG does)."""
    r = min(rx, w / 2, h / 2)
    if r == w / 2:  # fully rounded ends: one half-circle arc each
        return (f"M{x:g},{y + r:g}a{r:g},{r:g} 0,0 1,{w:g},0v{h - w:g}"
                f"a{r:g},{r:g} 0,0 1,{-w:g},0z")
    if r == 0:
        return f"M{x:g},{y:g}h{w:g}v{h:g}h{-w:g}z"
    return (f"M{x + r:g},{y:g}h{w - 2 * r:g}a{r:g},{r:g} 0,0 1,{r:g},{r:g}v{h - 2 * r:g}"
            f"a{r:g},{r:g} 0,0 1,{-r:g},{r:g}h{2 * r - w:g}a{r:g},{r:g} 0,0 1,{-r:g},{-r:g}"
            f"v{2 * r - h:g}a{r:g},{r:g} 0,0 1,{r:g},{-r:g}z")


def android_foreground(canvas=CANVAS_DP, width=MARK_WIDTH_DP,
                       role="Launcher foreground and themed-icon layer."):
    bars = read_bars("murmur-mark-mono.svg")
    left = min(x for x, _, _, _, _ in bars)
    right = max(x + w for x, _, w, _, _ in bars)
    top = min(y for _, y, _, _, _ in bars)
    bottom = max(y + h for _, y, _, h, _ in bars)
    scale = width / (right - left)
    tx = canvas / 2 - scale * (left + right) / 2
    ty = canvas / 2 - scale * (top + bottom) / 2
    paths = "".join(bar_path(*b) for b in bars)
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- Generated by tools/brand/gen-icons.py from docs/brand/murmur-mark-mono.svg; edit the SVG
     and re-run instead of editing this file. {role} -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="{canvas}dp"
    android:height="{canvas}dp"
    android:viewportWidth="{canvas}"
    android:viewportHeight="{canvas}">
    <group
        android:scaleX="{scale:.5f}"
        android:scaleY="{scale:.5f}"
        android:translateX="{tx:.4f}"
        android:translateY="{ty:.4f}">
        <path
            android:fillColor="#FFFFFFFF"
            android:pathData="{paths}" />
    </group>
</vector>
"""


def read_mark_scale(name):
    """The scale of the mark group inside name's tile (its <g transform="... scale(s)">)."""
    for g in parse_svg(name).iter(f"{SVG_NS}g"):
        m = re.search(r"scale\(([0-9.]+)\)", g.get("transform", ""))
        if m:
            return float(m.group(1))
    sys.exit(f"{name}: no scaled mark group found")


def android_bubble_tile():
    """The resting bubble in a 256-unit viewBox: a dark edge, the violet tile inside it, the dark mark on top."""
    _, stops = read_gradient("murmur-app.svg")
    fill = stops[0][1]  # the gradient's light end (#A78BFA): 6.4:1 against the vast-950 mark and edge
    scale = read_mark_scale("murmur-app.svg")
    bars = read_bars("murmur-mark-mono.svg")
    left = min(x for x, _, _, _, _ in bars)
    right = max(x + w for x, _, w, _, _ in bars)
    top = min(y for _, y, _, _, _ in bars)
    bottom = max(y + h for _, y, _, h, _ in bars)
    tx = 128 - scale * (left + right) / 2
    ty = 128 - scale * (top + bottom) / 2
    mark = "".join(bar_path(round(tx + scale * x, 3), round(ty + scale * y, 3), round(scale * w, 3),
                            round(scale * h, 3), round(scale * rx, 3)) for x, y, w, h, rx in bars)
    e = BUBBLE_TILE_EDGE
    outer = bar_path(0, 0, 256, 256, BUBBLE_TILE_RX)
    inner = bar_path(e, e, 256 - 2 * e, 256 - 2 * e, BUBBLE_TILE_RX - e)  # concentric corners
    ink = f"#FF{BUBBLE_INK[1:]}"
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- Generated by tools/brand/gen-icons.py from docs/brand/murmur-app.svg and murmur-mark-mono.svg;
     edit the SVGs and re-run instead of editing this file. The resting dictation bubble (never
     tinted): a flat brand tile with a dark edge and the dark mark, drawn over the whole bubble. -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp"
    android:height="24dp"
    android:viewportWidth="256"
    android:viewportHeight="256">
    <path
        android:fillColor="{ink}"
        android:pathData="{outer}" />
    <path
        android:fillColor="#FF{fill[1:]}"
        android:pathData="{inner}" />
    <path
        android:fillColor="{ink}"
        android:pathData="{mark}" />
</vector>
"""


def android_background():
    (x1, y1, x2, y2), stops = read_gradient("murmur-app.svg")
    items = gradient_items(stops)
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- Generated by tools/brand/gen-icons.py from the tile gradient of docs/brand/murmur-app.svg;
     edit the SVG and re-run instead of editing this file. Launcher background. -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    xmlns:aapt="http://schemas.android.com/aapt"
    android:width="{CANVAS_DP}dp"
    android:height="{CANVAS_DP}dp"
    android:viewportWidth="{CANVAS_DP}"
    android:viewportHeight="{CANVAS_DP}">
    <path android:pathData="M0,0h{CANVAS_DP}v{CANVAS_DP}h-{CANVAS_DP}z">
        <aapt:attr name="android:fillColor">
            <gradient
                android:type="linear"
                android:startX="{x1 * CANVAS_DP:g}"
                android:startY="{y1 * CANVAS_DP:g}"
                android:endX="{x2 * CANVAS_DP:g}"
                android:endY="{y2 * CANVAS_DP:g}">
{items}
            </gradient>
        </aapt:attr>
    </path>
</vector>
"""


def sized_svg(name, px, fill=None):
    """The SVG's markup with its 256x256 size swapped for px (and every rect's fill for fill)."""
    root = parse_svg(name)
    root.set("width", str(px))
    root.set("height", str(px))
    if fill:
        for r in root.iter(f"{SVG_NS}rect"):
            r.set("fill", fill)
    ET.register_namespace("", SVG_NS[1:-1])
    return ET.tostring(root, encoding="unicode")


def social_html():
    (x1, y1, x2, y2), stops = read_gradient("murmur-app.svg")
    angle = 135 if (x1, y1, x2, y2) == (0, 0, 1, 1) else 180
    css_stops = ", ".join(f"{c} {o * 100:g}%" for o, c in stops)
    mark = sized_svg("murmur-mark-mono.svg", 240, fill="#FFFFFF")
    font = base64.b64encode(FONT.read_bytes()).decode()
    return f"""<html><head><style>
@font-face {{ font-family: Figtree; src: url(data:font/woff2;base64,{font}) format("woff2");
  font-weight: 300 900; }}
body {{ margin: 0; width: {SOCIAL_W}px; height: {SOCIAL_H}px; display: flex; align-items: center;
  justify-content: center; gap: 36px; background: linear-gradient({angle}deg, {css_stops}); }}
span {{ font: 700 168px/1 Figtree, sans-serif; color: #FFFFFF; letter-spacing: -4px; }}
</style></head><body>{mark}<span>Murmur</span></body></html>"""


def render(pages):
    """{key: (html, width, height)} -> {key: PNG bytes}, transparent background."""
    from playwright.sync_api import sync_playwright

    out = {}
    with sync_playwright() as pw:
        browser = pw.chromium.launch()
        for key, (html, w, h) in pages.items():
            page = browser.new_page(viewport={"width": w, "height": h})
            page.set_content(html)
            page.evaluate("document.fonts.ready")
            out[key] = page.screenshot(omit_background=True)
            page.close()
        browser.close()
    return out


def icon_page(px):
    body = sized_svg("murmur-app.svg", px)
    return f'<html><body style="margin:0;background:transparent">{body}</body></html>', px, px


def ico(pngs):
    """ICO with PNG-compressed entries (Vista+), largest last."""
    sizes = sorted(pngs)
    head = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    dirs, data = b"", b""
    for px in sizes:
        blob = pngs[px]
        dim = 0 if px >= 256 else px
        dirs += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(blob), offset + len(data))
        data += blob
    return head + dirs + data


def write(path, content):
    if isinstance(content, str):
        path.write_text(content)
    else:
        path.write_bytes(content)
    print(f"wrote {path.relative_to(ROOT)}")


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--android-only", action="store_true")
    args = ap.parse_args()
    write(ANDROID_RES / "ic_launcher_foreground.xml", android_foreground())
    write(ANDROID_RES / "ic_launcher_background.xml", android_background())
    write(ANDROID_RES / "ic_stat_murmur.xml", android_foreground(
        STATUS_DP, STATUS_MARK_DP, "Notification small icon (status bar, Live Update chip)."))
    write(ANDROID_RES / "ic_bubble_tile.xml", android_bubble_tile())
    if args.android_only:
        return 0
    pages = {px: icon_page(px) for px in ICO_SIZES}
    pages["social"] = (social_html(), SOCIAL_W, SOCIAL_H)
    pngs = render(pages)
    social = pngs.pop("social")
    write(WIN_ICONS / "32x32.png", pngs[32])
    write(WIN_ICONS / "icon.png", pngs[256])
    write(WIN_ICONS / "icon.ico", ico(pngs))
    write(BRAND / "murmur-social.png", social)
    return 0


if __name__ == "__main__":
    sys.exit(main())
