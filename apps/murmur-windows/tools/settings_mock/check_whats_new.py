"""Headless check of "What's new in Murmur 2.0" (D181) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_whats_new.py [port] [shots dir]
After an upgrade (?upgrade=1) the dialog opens by itself; Got it closes it
and saves it as seen. Without it nothing opens; Settings -> Appearance and
app's Show opens it again. Writes whats-new-<light|dark>.png to the shots
dir (default shots/, gitignored).
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "shots"
out.mkdir(parents=True, exist_ok=True)
fails = []
errors = []


def check(name, cond):
    print(("ok   " if cond else "FAIL ") + name)
    if not cond:
        fails.append(name)


OPEN = "document.getElementById('whats_new').open"

with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 800}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.goto(f"http://127.0.0.1:{port}/settings.html?upgrade=1")
        pg.wait_for_timeout(500)
        check(f"{scheme}: opens by itself after an upgrade", pg.evaluate(OPEN))
        pg.screenshot(path=str(out / f"whats-new-{scheme}.png"))
        pg.click("#whats_new_ok")
        pg.wait_for_timeout(200)
        check(f"{scheme}: Got it closes it", not pg.evaluate(OPEN))
        seen = pg.evaluate("window.__TAURI__.core.invoke('get_prefs').then(p => p.whats_new_2)")
        check(f"{scheme}: saved as seen", seen is False)
        pg.close()
    pg = b.new_page(viewport={"width": 1280, "height": 800})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html")
    pg.wait_for_timeout(500)
    check("not shown without an upgrade", not pg.evaluate(OPEN))
    pg.evaluate("id => window.__goPage(id)", "settings-app")
    pg.wait_for_timeout(200)
    pg.click("#show_whats_new")
    pg.wait_for_timeout(200)
    check("Appearance and app shows it again", pg.evaluate(OPEN))
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(200)
    check("Esc closes it", not pg.evaluate(OPEN))
    b.close()
print("page errors:", errors)
sys.exit(1 if fails or errors else 0)
