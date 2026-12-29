"""Headless check of the Plugins page's Export / Import (D155) against
mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_plugins_file.py [port] [shots dir]
Export… and Import… sit beside New plugin; Export passes a dated file name
and says where it saved; Import… previews the file (counts, a row per plugin
with its choice: Import / Replace / Keep both / Skip) and changes nothing
until Import, which sends the choices and shows the new plugin. Writes
plugins-file-*.png (default shots/, gitignored). Exits non-zero on a failed
check.
"""
import pathlib
import re
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "shots"
out.mkdir(parents=True, exist_ok=True)
fails, errors = [], []


def check(name, cond):
    print(("ok   " if cond else "FAIL ") + name)
    if not cond:
        fails.append(name)


def calls(pg, cmd):
    return pg.evaluate(f"window.__mockCalls.filter(c => c[0] === '{cmd}').map(c => c[1])")


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")
        pg.goto(f"http://127.0.0.1:{port}/settings.html?plugins=cards")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('plugins')")
        pg.wait_for_timeout(200)
        check(f"{scheme}: Import and Export beside New plugin",
              pg.locator("#va_import").is_visible() and pg.locator("#va_export").is_visible())
        pg.click("#va_export")
        pg.wait_for_timeout(150)
        sent = calls(pg, "plugins_export")
        check(f"{scheme}: export names the file by date",
              len(sent) == 1 and re.fullmatch(r"murmur-plugins-\d{4}-\d\d-\d\d\.json", sent[0]["name"]) is not None)
        check(f"{scheme}: export says where", pg.inner_text("#va_status").startswith("Exported to murmur-plugins-"))
        pg.screenshot(path=str(out / f"plugins-file-buttons-{scheme}.png"))
        pg.evaluate("window.__pickResult = 'C:\\\\Users\\\\u\\\\Downloads\\\\murmur-plugins-2026-12-07.json'")
        pg.click("#va_import")
        pg.wait_for_timeout(200)
        dlg = pg.locator("#va_import_dlg")
        check(f"{scheme}: preview open", dlg.is_visible())
        check(f"{scheme}: three rows", pg.locator(".lw-import-row").count() == 3)
        check(f"{scheme}: counts", pg.inner_text("#va_import_counts") == "2 new, 1 replaced")
        check(f"{scheme}: a script's note", pg.locator(".lw-import-note", has_text="Runs a program on this PC").count() == 1)
        check(f"{scheme}: nothing saved yet", calls(pg, "plugins_import") == [])
        dlg.screenshot(path=str(out / f"plugins-file-preview-{scheme}.png"))
        pg.screenshot(path=str(out / f"plugins-file-preview-page-{scheme}.png"))
        pg.select_option('.lw-import-row select[aria-label="Add a task"]', "skip")
        check(f"{scheme}: counts follow the choice", pg.inner_text("#va_import_counts") == "2 new, 1 skipped")
        pg.click("#va_import_ok")
        pg.wait_for_timeout(200)
        sent = calls(pg, "plugins_import")
        check(f"{scheme}: import sends the choices", len(sent) == 1 and sent[0]["choices"] == {"va_c1": "skip"})
        check(f"{scheme}: the new plugin shows", pg.locator(".lw-plugin-chip", has_text="Morning notes").count() == 1)
        check(f"{scheme}: says what it did", pg.inner_text("#va_status") == "Imported: 2 new, 1 skipped. Add the key for Morning notes")
        pg.screenshot(path=str(out / f"plugins-file-imported-{scheme}.png"))
        pg.close()
    b.close()

for e in errors:
    print("page error:", e)
sys.exit(1 if fails or errors else 0)
