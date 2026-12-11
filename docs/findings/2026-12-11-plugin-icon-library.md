# Plugin icons: which icon library, 2026-12-11

> **Status:** chosen and vendored on `feat/plugin-icons` (D191). Owner ticket: "Implement icon
> selection for plugins. Search for an icon library. Check Chrome's icons for compatibility."

## Result

Material Symbols Rounded (outlined, weight 400), a curated subset of 109 symbols, generated
into Android vector drawables and a Windows path table from one list.

| | Material Symbols (Google) | Lucide |
|---|---|---|
| Licence | Apache-2.0 (already in THIRD-PARTY-LICENSES) | ISC (a new text to ship) |
| "Chrome's icons" | yes: the set Chrome, Android and Google's web apps use | no |
| Drawing | one filled path per symbol, `0 -960 960 960` viewBox | 24 px stroke paths, often several elements |
| Android | a filled path is a vector drawable as is; tints like our icons; draws in launcher bitmaps and the QS tile | the stroke SVGs would need converting |
| Windows (webview) | inline SVG, `fill: currentColor` | inline SVG |
| Size | about 0.5 kB per symbol; 109 symbols = about 60 kB of path data per app | similar |
| Look next to our icons | filled, rounded ends; reads well on the coloured 40 dp tile | closer to the apps' own stroke icons |

Neither app used either library before: the apps' own icons are hand-drawn stroke paths from
the design. Material Symbols won on the owner's pointer, the licence we already ship, and the
filled path that renders the same in all three places (webview, vector drawable, bitmap).

## Notes

- Source: `symbols/web/<name>/materialsymbolsrounded/<name>_24px.svg` in
  google/material-design-icons, pinned to commit `10ecc147`. Three symbols on the first list
  (`push_pin`, `auto_fix_high`, `auto_awesome`) are still in the old 24 px format there; they
  were swapped for `keep`, `wand_stars` and `stars` rather than handling two formats.
- The whole font (over 3,000 symbols, several MB as a variable font) was rejected: too big for the
  APK and the installer, and a font needs ligature text in every place an icon shows.
- `lintDebug` reports nothing on the 109 drawables.
