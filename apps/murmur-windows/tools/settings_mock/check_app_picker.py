"""Headless check of the "Style per app" picker against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_app_picker.py [port] [screenshot.png]
Loads the mock prefs as rows, adds a recent app, rejects a duplicate and a
bad manual entry, removes a row, overrides a built-in one (each autosaves), and
compares the app_buckets that reached set_prefs. Exits non-zero on a failed check.
"""
import sys

from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"
shot = sys.argv[2] if len(sys.argv) > 2 else None

fails = []


def check(name, got, want):
    print(("ok   " if got == want else "FAIL ") + name + ("" if got == want else f"  ({got})"))
    if got != want:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1280, "height": 1400})
    errors = []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html")
    pg.click("[data-page=style]")
    pg.wait_for_selector("#app_recent option[value=notepad]", state="attached")
    rows = lambda: pg.eval_on_selector_all(
        "#app_rows tr",
        "trs => trs.map(t => [t.cells[0].innerText, t.querySelector('select').value])",
    )
    check("loaded", rows(), [["mail.example.com", "email"], ["mychat.exe", "work"], ["Slackslack.exe", "email"]])
    check("recent", pg.eval_on_selector_all("#app_recent option", "o => o.map(x => x.text)"), [
        "Notepad (notepad.exe) — built-in: Other",
        "WhatsApp (whatsapp.exe) — built-in: Personal",
        "acme-crm.exe — built-in: Other",
    ])
    pg.select_option("#app_recent", "notepad")
    pg.click("#app_add_recent")
    pg.fill("#app_manual", "MyChat.exe")
    pg.press("#app_manual", "Enter")
    check("a duplicate is refused", pg.inner_text("#app_add_status"), "Already in the list")
    pg.fill("#app_manual", "a=b")
    pg.click("#app_add_manual")
    check("a bad name is refused", pg.inner_text("#app_add_status"), "An app name can't contain “=”")
    pg.fill("#app_manual", r"https://www.Crm.Example.com/inbox")
    pg.click("#app_add_manual")
    # Remove mail.example.com, override the built-in Telegram row.
    pg.click("#app_rows tr:has-text('mail.example.com') button")
    pg.click("details.defaults summary")
    pg.click("#app_default_rows tr:has-text('Telegram') button")
    pg.select_option("#app_rows tr:has-text('Telegram') select", "work")
    check("rows", rows(), [
        ["mychat.exe", "work"], ["Slackslack.exe", "email"], ["Notepadnotepad.exe", "other"],
        ["crm.example.com", "other"], ["Telegramtelegram.exe", "work"],
    ])
    check("built-in rows overridden", pg.eval_on_selector_all(
        "#app_default_rows tr.overridden", "t => t.map(x => x.cells[0].innerText)"), ["Slackslack.exe", "Telegramtelegram.exe"])
    # Style autosaves on every change; the last one is Telegram's.
    pg.wait_for_function("window.__TAURI__.core.invoke('get_prefs').then(p => p.app_buckets.telegram === 'work')")
    check("saved", pg.evaluate("window.__TAURI__.core.invoke('get_prefs')")["app_buckets"], {
        "crm.example.com": "other", "mychat.exe": "work", "notepad": "other", "slack": "email", "telegram": "work",
    })
    if shot:
        pg.locator(".lw-section:has(#app_rows)").screenshot(path=shot)
    check("no page errors", errors, [])
    b.close()

sys.exit(1 if fails else 0)
