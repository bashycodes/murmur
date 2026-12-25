"""Headless check of the sidebar's update card (D232) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_update_card.py [port] [shots dir]
Hidden without an update; each state shows its lines and button; the note
opens the version's notes over the app's own; the click starts it once.
Writes update-<state>-<light|dark>.png to the shots dir (default shots/,
gitignored).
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

M = "Murmur 2.7.0"
NOTE = "Ask a question about a meeting on its new Ask tab, and the answer stays with it."
WANT = {
    "available": ["Update available", M, NOTE, "Update"],
    "downloading": ["Downloading update", M, "42%"],
    "dictation": ["Update is ready", M, "Installs after your dictation."],
    "meeting": ["Update is ready", M, "Installs after your meeting."],
    "installing": ["Installing update", M, "Murmur opens again by itself."],
    "failed": ["Update failed", M, "The Murmur server can't be reached.", "Try again"],
}


def check(name, cond):
    print(("ok   " if cond else "FAIL ") + name)
    if not cond:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()

    def page(query, scheme="light"):
        pg = b.new_page(viewport={"width": 1280, "height": 800}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.goto(f"http://127.0.0.1:{port}/settings.html{query}")
        pg.wait_for_function("!document.getElementById('engines_card').hidden")
        return pg

    def lines(pg):
        return pg.evaluate(
            "[...document.querySelectorAll('#update_card [id]')].filter((e) => e.checkVisibility()).map((e) => e.textContent)"
        )

    pg = page("")
    check("no update: no card", not pg.is_visible("#update_card"))
    pg.close()
    for scheme in ("light", "dark"):
        for state, want in WANT.items():
            pg = page(f"?update={state}", scheme)
            got = lines(pg)
            check(f"{scheme} {state}: {got}", got == want)
            check(f"{scheme} {state}: nothing sticks out", pg.evaluate(
                "(() => { const c = document.getElementById('update_card'); return c.scrollWidth <= c.clientWidth; })()"))
            pg.screenshot(path=str(out / f"update-{state}-{scheme}.png"))
            pg.close()

    pg = page("?update=available")
    check("the note has two lines", pg.evaluate("document.getElementById('update_notes').clientHeight") == 32)
    title = "document.getElementById('whats_new_title').textContent + '|' + document.querySelectorAll('#whats_new_items > li').length"
    pg.click("#update_notes")
    check("the note opens all of the update's notes", pg.evaluate(title) == "What's new|3")
    check("under its version", pg.text_content("#whats_new_ver") == "2.7.0")
    pg.screenshot(path=str(out / "update-notes-light.png"))
    pg.click("#whats_new_ok")
    pg.evaluate("window.__goPage('settings-app')")
    pg.click("#show_whats_new")
    check("the app's own notes are back afterwards", pg.text_content("#whats_new_ver") != "2.7.0"
          and pg.evaluate("document.querySelectorAll('#whats_new_older_list h4').length") == 2)
    pg.close()
    pg = page("?update=available")
    pg.click("#update_go")
    pg.wait_for_function("document.getElementById('update_title').textContent === 'Downloading update'")
    check("a click starts it, and there is no second button", not pg.is_visible("#update_go"))
    b.close()
print("page errors:", errors)
sys.exit(1 if fails or errors else 0)
