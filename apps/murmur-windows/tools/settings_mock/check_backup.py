"""Headless check of Settings › Data and privacy › Back up & restore (D240)
against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_backup.py [port] [shots dir]
Back up says to keep the file private; Restore asks first, with what the file
holds, and changes nothing on Cancel, which forgets the file; a refused file and
a restore that fails say why; after the restart the page opens and says how it
went, and OpenRouter asks for its yes again. Writes backup-*.png
(default shots/, gitignored). Exits non-zero on a failed check.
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
    return pg.evaluate(f"window.__mockCalls.filter(c => c[0] === '{cmd}').length")


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")

        def shot(name):
            pg.wait_for_timeout(150)
            pg.screenshot(path=str(out / f"backup-{name}-{scheme}.png"))

        pg.goto(f"http://127.0.0.1:{port}/settings.html")
        pg.wait_for_timeout(400)
        check(f"{scheme}: a usual start stays on Home", not pg.locator("#bk_save").is_visible())
        pg.evaluate("window.__goPage('settings-privacy')")
        pg.locator("#bk_open").scroll_into_view_if_needed()
        shot("section")
        pg.click("#bk_save")
        pg.wait_for_timeout(100)
        check(f"{scheme}: the row says what is not in it", pg.get_by_text("Not encrypted. No keys, models, audio or plugin scripts.").is_visible())
        check(f"{scheme}: back up says to keep it private", pg.inner_text("#bk_status").startswith("Saved. Keep it private. 1 meeting isn't in it"))
        shot("saved")
        pg.click("#bk_open")
        ask = pg.locator("#bk_ask")
        ask.wait_for(state="visible")
        body = pg.inner_text("#bk_ask_body")
        check(f"{scheme}: asks with what it holds", "settings, 25 dictionary words, 3 snippets" in body)
        check(f"{scheme}: and when it was made", "26 Dec 2026" in body)
        check(f"{scheme}: and what stays out", "12 of the dictations won't come back" in body)
        shot("question")
        pg.click("#bk_ask_cancel")
        check(f"{scheme}: Cancel changes nothing", calls(pg, "backup_restore") == 0)
        pg.wait_for_timeout(50)
        check(f"{scheme}: and forgets the file", calls(pg, "backup_cancel") == 1)
        pg.evaluate("window.__backupRefused = \"This backup is from the phone app. A PC restores only backups made on a PC.\"")
        pg.click("#bk_open")
        pg.locator("#bk_no").wait_for(state="visible")
        check(f"{scheme}: a refusal says why", "from the phone app" in pg.inner_text("#bk_no_why"))
        shot("refusal")
        pg.click("#bk_no_ok")
        pg.evaluate("window.__backupRefused = null; window.__restoreFails = 'Finish the dictation first.'")
        pg.click("#bk_open")
        pg.click("#bk_ask_ok")
        pg.locator("#bk_no").wait_for(state="visible")
        check(f"{scheme}: a busy app says why", pg.inner_text("#bk_no_why") == "Finish the dictation first.")
        pg.click("#bk_no_ok")
        check(f"{scheme}: the buttons work again", pg.locator("#bk_open").is_enabled())
        for how, says in (("ok", "Restored. Enter again: "), ("failed", "Nothing was restored: ")):
            pg.goto(f"http://127.0.0.1:{port}/settings.html?restore={how}")
            pg.locator("#bk_status").wait_for(state="visible")
            pg.wait_for_timeout(300)
            check(f"{scheme}: after the restart, {how}", pg.inner_text("#bk_status").startswith(says))
            check(f"{scheme}: in view, {how}", pg.evaluate(
                "(() => { const r = document.getElementById('bk_status').getBoundingClientRect(); return r.top > 0 && r.bottom < innerHeight; })()"))
            shot(f"result-{how}")
        pg.goto(f"http://127.0.0.1:{port}/settings.html?restore=ok")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('settings-cleanup')")
        engine = pg.locator("#fn_engine_cleanup")
        check(f"{scheme}: OpenRouter waits for a yes", engine.input_value() == "")
        shot("openrouter")
        engine.select_option("openrouter")
        pg.locator("#or_cleanup_consent_dlg").wait_for(state="visible")
        pg.click("#or_cleanup_consent_ok")
        pg.wait_for_timeout(200)
        check(f"{scheme}: and works again after it", engine.input_value() == "openrouter")
        pg.close()
    b.close()

for e in errors:
    print("page error:", e)
if fails or errors:
    print(f"{len(fails)} failed, {len(errors)} page errors")
    sys.exit(1)
print("all checks passed")
