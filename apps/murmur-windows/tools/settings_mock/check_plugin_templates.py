"""Headless check of the plugin templates' fields (D197) against
mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_plugin_templates.py [port] [out-dir]
The picker's descriptions name no environment variable; a TickTick plugin's
script step has a token field that saves to the secret store (never to the
plugin); a Notes file plugin's step has a file field whose choice is kept
in the step's `env`. Writes plugin-templates-*.png (default shots/,
gitignored). Exits non-zero on a failed check.
"""
import json
import pathlib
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


def new_from(pg, title):
    pg.evaluate("window.__goPage('plugins')")
    pg.wait_for_timeout(200)
    pg.click("#va_new")
    pg.wait_for_timeout(150)
    pg.locator(".lw-pick-card", has_text=title).first.click()
    pg.wait_for_timeout(300)
    pg.locator(".lw-pg-node.is-step").last.click()
    pg.wait_for_timeout(200)


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme="dark")
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.add_init_script("localStorage.setItem('lw-theme', 'dark')")
    pg.goto(f"http://127.0.0.1:{port}/settings.html")
    pg.wait_for_timeout(400)
    pg.evaluate("window.__goPage('plugins')")
    pg.wait_for_timeout(200)
    pg.click("#va_new")
    pg.wait_for_timeout(200)
    text = "\n".join(pg.locator(".lw-pick-card").all_inner_texts())
    check("picker names no env var", "TICKTICK_TOKEN" not in text and "MURMUR_" not in text and "claude -p" not in text)
    check("TickTick card in plain words", "Adds a task to your TickTick list." in text)
    pg.screenshot(path=str(out / "plugin-templates-picker.png"))
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(100)

    new_from(pg, "TickTick task")
    check("token field shown", pg.locator("#va_setup_TICKTICK_TOKEN").is_visible())
    check("developer hint hidden", not pg.locator("#va_script_hint").is_visible())
    pg.fill("#va_setup_TICKTICK_TOKEN", "tok_synthetic_1234")
    pg.click('[data-setup="TICKTICK_TOKEN"]')
    pg.wait_for_timeout(150)
    check("token saved, field cleared", pg.input_value("#va_setup_TICKTICK_TOKEN") == ""
          and "1234 saved" in pg.get_attribute("#va_setup_TICKTICK_TOKEN", "placeholder"))
    check("empty field over a saved token offers Remove", pg.inner_text('[data-setup="TICKTICK_TOKEN"]') == "Remove")
    pg.screenshot(path=str(out / "plugin-templates-ticktick.png"))
    pg.click("#va_save")
    pg.wait_for_timeout(200)
    saved = pg.evaluate("JSON.stringify(window.__mockCalls.filter(c => c[0] !== 'plugin_secret_set'))")
    check("token never sent outside plugin_secret_set", "tok_synthetic" not in saved)
    pg.click("#va_back")
    pg.wait_for_timeout(200)

    pg.evaluate("window.__pickResult = 'D:\\\\Notes\\\\ideas.md'")
    new_from(pg, "Notes file")
    pg.click('[data-setup="MURMUR_NOTES_FILE"]')
    pg.wait_for_timeout(150)
    check("file chosen", pg.input_value("#va_setup_MURMUR_NOTES_FILE") == "D:\\Notes\\ideas.md")
    pg.screenshot(path=str(out / "plugin-templates-notes.png"))
    pg.click("#va_save")
    pg.wait_for_timeout(200)
    items = pg.evaluate("window.__mockCalls.filter(c => c[0] === 'set_prefs').map(c => c[1])")
    blob = json.dumps(items)
    check("file kept in the step's env", '"MURMUR_NOTES_FILE": "D:\\\\Notes\\\\ideas.md"' in blob)
    b.close()

for e in errors:
    print("PAGE ERROR", e)
sys.exit(1 if fails or errors else 0)
