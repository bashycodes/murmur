"""Headless check of the sidebar's update card (D232) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_update_card.py [port] [shots dir]
Hidden without an update; each state shows its lines and button; the note
opens the version's notes over the app's own; the click starts it once, and
Cancel takes it back; the keyboard stays on the card; a screen reader hears
what changed; what is being typed is saved before the app quits.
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
    "downloading": ["Downloading update", f"{M} · 42%", "Cancel"],
    "dictation": ["Update is ready", M, "Installs after your dictation.", "Cancel"],
    "meeting": ["Update is ready", M, "Installs after your meeting.", "Cancel"],
    "installing": ["Installing update", M, "Murmur starts again by itself."],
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
            "[...document.querySelectorAll('#update_card [id]')].filter((e) => e.checkVisibility() && e.textContent).map((e) => e.textContent)"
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
    title = lambda pg: pg.text_content("#update_title")
    focus = lambda pg: pg.evaluate("document.activeElement.id")
    pg = page("?update=available")
    pg.dblclick("#update_go")
    check("a click starts it, and a second one on the same spot doesn't cancel it", title(pg) == "Downloading update")
    check("there is no second button", not pg.is_visible("#update_go"))
    pg.wait_for_timeout(600)  # no double click any more
    pg.click("#update_cancel")
    check("Cancel takes it back", lines(pg) == WANT["available"])
    pg.focus("#update_go")
    pg.keyboard.press("Enter")
    check("by keyboard: the focus stays on the card", (title(pg), focus(pg)) == ("Downloading update", "update_card"))
    check("and shows", pg.evaluate("getComputedStyle(document.getElementById('update_card')).outlineStyle") == "solid")
    pg.screenshot(path=str(out / "update-focus-light.png"))
    pg.keyboard.press("Tab")
    check("Cancel is the next stop", focus(pg) == "update_cancel")
    pg.keyboard.press("Enter")
    check("and works", (title(pg), focus(pg)) == ("Update available", "update_card"))
    pg.close()

    emit = "(v) => window.__emit('update:changed', { version: '2.7.0', ...v })"
    pg = page("?update=meeting")
    pg.focus("#update_cancel")
    pg.evaluate(emit, {"state": "installing"})
    check("installing keeps the focus on the card", focus(pg) == "update_card")
    pg.evaluate(emit, {"state": "failed", "error": "The installer didn't start."})
    # Chromium's own tree: what a screen reader gets.
    tree = pg.locator("#update_card").aria_snapshot()
    check(f"the card has a name, and the reason of a failure is read out: {tree!r}",
          tree.startswith('- group "Update failed"') and "- status: The installer didn't start." in tree)
    pg.close()

    # A meeting's title, a speaker's name and the Context, half typed.
    pg = page("?server=1&meetings=speakers&update=meeting")
    pg.evaluate("window.__goPage('meetings')")
    pg.click('#mt_list [data-id="m6"] .lw-mt-open')
    m6 = lambda what: pg.evaluate(f"window.__TAURI__.core.invoke('meeting_get', {{ id: 'm6' }}).then((m) => {what})")

    def typed(into, text, what):
        into.click()
        pg.keyboard.press("Control+A")
        pg.keyboard.type(text)
        before = m6(what)
        pg.evaluate(emit, {"state": "installing"})
        pg.wait_for_timeout(300)
        check(f"typed, then saved at the install: {text}", (before == text, m6(what)) == (False, text))
        pg.evaluate(emit, {"state": "waiting", "busy": "meeting"})

    typed(pg.locator("#mt_title"), "Kiosk rota", "m.title")
    typed(pg.get_by_role("button", name="Speaker 1", exact=True).first, "Dana", "m.speaker_names?.[1]")
    pg.click("#mt_tab_summary")
    typed(pg.locator("#mt_context"), "Dana runs the kiosk", "m.context")
    pg.close()
    b.close()
print("page errors:", errors)
sys.exit(1 if fails or errors else 0)
