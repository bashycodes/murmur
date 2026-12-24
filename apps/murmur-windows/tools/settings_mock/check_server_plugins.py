"""Headless check of the Plugins page's "From your Murmur server" (D224) against
mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_server_plugins.py [port] [shots dir]
Without a server's plugins there is no entry. With them the button counts the
updates; the list says what each does and which can't run here; a pick opens
the import preview, and Add / Update sends that one plugin. A name is text,
never markup. Writes windows-*.png (default shots/, gitignored). Exits
non-zero on a failed check.
"""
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


def calls(pg, cmd):
    return pg.evaluate(f"window.__mockCalls.filter(c => c[0] === '{cmd}').map(c => c[1])")


def page(b, scheme, query):
    pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme=scheme)
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")
    pg.goto(f"http://127.0.0.1:{port}/settings.html?plugins=cards{query}")
    pg.wait_for_timeout(400)
    pg.evaluate("window.__goPage('plugins')")
    pg.wait_for_timeout(200)
    return pg


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = page(b, "light", "")
    check("no server plugins: no entry", not pg.locator("#va_server").is_visible())
    check("the kept copy first, then the server's", [c["fetch"] for c in calls(pg, "server_plugins")] == [False, True])
    pg.close()
    for scheme in ("light", "dark"):
        pg = page(b, scheme, "&serverplugins")
        check(f"{scheme}: the button counts the updates", pg.inner_text("#va_server") == "From your Murmur server (1 update)…")
        pg.screenshot(path=str(out / f"windows-page-{scheme}.png"))
        pg.click("#va_server")
        pg.wait_for_timeout(150)
        rows = pg.locator("#va_server_rows button")
        text = rows.all_inner_texts()
        check(f"{scheme}: six rows, each says what it does", len(text) == 6 and "Ask AI, then sends to a webhook" in text[0])
        check(f"{scheme}: an update says so", text[1].endswith("Update"))
        check(f"{scheme}: a phone plugin is shown as such", "(phone only)" in text[2] and rows.nth(2).is_enabled())
        check(f"{scheme}: a name is text, not markup", text[2].startswith("<b>Do</b> not disturb"))
        check(f"{scheme}: one this PC can't take can't be picked", "Can't import" in text[3] and not rows.nth(3).is_enabled())
        check(f"{scheme}: so is one of a newer app", text[5].endswith("Needs a newer version"))
        # The arrow keys go round, past the one that can't be picked.
        group = pg.get_by_role("group", name="From your Murmur server")
        check(f"{scheme}: a named group of buttons", group.get_by_role("button").count() == 6)
        rows.nth(0).focus()
        at = []
        for key in ("ArrowUp", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown"):
            pg.keyboard.press(key)
            at.append(pg.evaluate("[...document.querySelectorAll('#va_server_rows button')].indexOf(document.activeElement)"))
        check(f"{scheme}: the arrow keys move", at == [5, 0, 1, 2, 4])
        rows.nth(0).focus()
        pg.locator("#va_server_dlg").screenshot(path=str(out / f"windows-list-{scheme}.png"))
        dlg = pg.locator("#va_import_dlg")
        rows.nth(4).click()
        pg.wait_for_timeout(150)
        sends = "Sends the title, start time, summary, action items and send time to https://hooks.example.com/notes"
        check(f"{scheme}: what it sends of a meeting", all(t in dlg.inner_text() for t in (sends, "Runs by itself after your meetings")))
        dlg.screenshot(path=str(out / f"windows-meeting-{scheme}.png"))
        pg.click("#va_import_cancel")
        pg.click("#va_server")
        pg.wait_for_timeout(150)
        rows.nth(0).click()
        pg.wait_for_timeout(150)
        body = dlg.inner_text()
        check(f"{scheme}: the preview says what it does and where", all(t in body for t in ("Ask AI, then sends to a webhook", "Uses https://hooks.example.com/calls?…", "Arrives off")))
        check(f"{scheme}: no token on screen", "abc123" not in pg.content())
        check(f"{scheme}: nothing to choose, nothing saved", dlg.locator("select").count() == 0 and calls(pg, "server_plugin_add") == [])
        dlg.screenshot(path=str(out / f"windows-add-{scheme}.png"))
        pg.click("#va_import_ok")
        pg.wait_for_timeout(200)
        sent = calls(pg, "server_plugin_add")
        check(f"{scheme}: Add sends the plugin shown", len(sent) == 1 and sent[0]["choice"] == "add" and sent[0]["plugin"]["id"] == "va_sp01")
        check(f"{scheme}: it is on the page, off", pg.locator(".lw-plugin-chip", has_text="Log a call").locator("input[type=checkbox]").is_checked() is False)
        pg.click("#va_server")
        pg.wait_for_timeout(150)
        check(f"{scheme}: then it is Added", "Added" in rows.nth(0).inner_text() and not rows.nth(0).is_enabled())
        rows.nth(1).click()
        pg.wait_for_timeout(150)
        check(f"{scheme}: an update says what it undoes", "Replaces your changes. Replacing switches yours off" in dlg.inner_text())
        check(f"{scheme}: Update on the button", pg.inner_text("#va_import_ok") == "Update")
        dlg.screenshot(path=str(out / f"windows-update-{scheme}.png"))
        pg.click("#va_import_ok")
        pg.wait_for_timeout(200)
        check(f"{scheme}: no update left", pg.inner_text("#va_server") == "From your Murmur server…")
        # One this PC can't read can be added, and then opened and deleted.
        pg.click("#va_server")
        pg.wait_for_timeout(150)
        rows.last.click()
        pg.wait_for_timeout(150)
        check(f"{scheme}: a newer app's plugin has a preview", "Needs a newer version" in dlg.inner_text())
        pg.click("#va_import_ok")
        pg.wait_for_timeout(200)
        chips = pg.locator(".lw-plugin-chip")
        lamp = pg.locator(".lw-plugin-chip", has_text="Turn on the lamp")
        check(f"{scheme}: the page still lists every plugin", chips.count() > 2 and "newer version" in lamp.inner_text())
        lamp.locator("button").click()
        pg.wait_for_timeout(150)
        pg.locator('#va_editor [data-key$="/send"]').click()
        check(f"{scheme}: its step says who made it", pg.locator("#va_unknown_hint").is_visible() and not pg.locator("#va_hook_card").is_visible())
        pg.click("#va_delete")
        pg.click("#va_del_ok")
        pg.wait_for_timeout(300)
        check(f"{scheme}: and it can go", lamp.count() == 0)
        # The file import's dialog is its own again.
        pg.evaluate("window.__pickResult = 'C:\\\\Users\\\\u\\\\Downloads\\\\murmur-plugins-2026-12-07.json'")
        pg.click("#va_import")
        pg.wait_for_timeout(200)
        check(f"{scheme}: Import keeps its title", pg.inner_text("#va_import_title") == "Import plugins" and pg.inner_text("#va_import_ok") == "Import")
        pg.close()
    b.close()

for e in errors:
    print("page error:", e)
sys.exit(1 if fails or errors else 0)
