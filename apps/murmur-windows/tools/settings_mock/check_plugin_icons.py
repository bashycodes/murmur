"""Headless check of plugin icons (D191) on the Plugins page and in the
editor against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_plugin_icons.py [port] [shots dir]
?plugins=icons: cards with their own icon show it (a filled symbol), one
with an id this build doesn't have and one with none show the output's
icon. In the editor the Icon button opens a searchable grid ("None" first);
picking "alarm" shows it on the button and saves `icon`; "None" leaves the
field out. A template brings its default icon. Writes icons-*.png to the
shots dir (default shots/, gitignored). Exits non-zero on a failed check.
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "shots"
out.mkdir(parents=True, exist_ok=True)
fails, errors = [], []


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


def saved_items(pg):
    return pg.evaluate("window.__mockCalls.filter(c => c[0] === 'set_prefs').map(c => c[1].prefs.voice_actions.items)")


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")
        pg.goto(f"http://127.0.0.1:{port}/settings.html?plugins=icons")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('plugins')")
        pg.wait_for_timeout(200)
        own = pg.locator(".lw-plugin-chip-icon").evaluate_all("els => els.map(e => !!e.querySelector('svg.is-symbol'))")
        check(f"{scheme}: own icons on the cards, the default otherwise", own == [True, False, True, True, True, False], str(own))
        pg.screenshot(path=str(out / f"icons-list-{scheme}.png"), full_page=True)
        # The second card has none: pick one.
        pg.locator(".lw-plugin-chip-open").nth(1).click()
        pg.wait_for_timeout(200)
        check(f"{scheme}: Icon says None", pg.inner_text("#va_icon") == "None")
        pg.click("#va_icon")
        pg.wait_for_timeout(100)
        check(f"{scheme}: picker open", pg.locator("#va_icon_picker").is_visible()
              and pg.get_attribute("#va_icon", "aria-expanded") == "true")
        n = pg.locator("#va_icon_grid .lw-icon-cell").count()
        check(f"{scheme}: None plus every icon", 61 <= n <= 121, str(n))
        check(f"{scheme}: None is current", pg.get_attribute("#va_icon_grid .is-none", "aria-pressed") == "true")
        pg.screenshot(path=str(out / f"icons-picker-{scheme}.png"))
        pg.fill("#va_icon_search", "ala")
        pg.wait_for_timeout(100)
        found = pg.locator("#va_icon_grid .lw-icon-cell:not(.is-none)").evaluate_all("els => els.map(e => e.dataset.icon)")
        check(f"{scheme}: search finds alarm", found == ["alarm"], str(found))
        pg.screenshot(path=str(out / f"icons-search-{scheme}.png"))
        pg.click('#va_icon_grid [data-icon="alarm"]')
        pg.wait_for_timeout(100)
        check(f"{scheme}: picker closes, button shows it", not pg.locator("#va_icon_picker").is_visible()
              and pg.locator("#va_icon svg.is-symbol").count() == 1 and pg.inner_text("#va_icon").strip().lower() == "alarm")
        pg.click("#va_save")
        pg.wait_for_timeout(150)
        check(f"{scheme}: saved with the icon", saved_items(pg)[-1][1].get("icon") == "alarm")
        # Back to None: the field is left out.
        pg.click("#va_icon")
        pg.keyboard.press("Escape")
        pg.wait_for_timeout(100)
        check(f"{scheme}: Esc closes only the picker", not pg.locator("#va_icon_picker").is_visible()
              and pg.locator("#va_editor").is_visible())
        pg.click("#va_icon")
        pg.click("#va_icon_grid .is-none")
        pg.click("#va_save")
        pg.wait_for_timeout(150)
        check(f"{scheme}: None saves no icon", "icon" not in saved_items(pg)[-1][1])
        pg.click("#va_back")
        pg.wait_for_timeout(100)
        # A template brings its icon.
        pg.click("#va_new")
        pg.wait_for_timeout(100)
        pg.locator(".lw-pick-card", has_text="Send to webhook").click()
        pg.wait_for_timeout(200)
        t = pg.inner_text("#va_icon").strip().lower()
        check(f"{scheme}: template icon", t == "webhook", t)
        pg.close()
    print("page errors:", errors)
    b.close()
    if fails or errors:
        sys.exit(1)
