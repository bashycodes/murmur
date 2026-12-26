"""Headless check of a failed dictation's History row (D246) on Home against
mock-tauri.js?failed=1.

    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_failed_row.py [port] [folder for the shots]
The row says "Not transcribed. <why>" with no second badge, offers no Copy,
and Retry only while its recording is kept; a retry that works shows the
text, and the first version then says "Not transcribed".
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else pathlib.Path(__file__).resolve().parent / "shots"
out.mkdir(exist_ok=True)
fails, errors = [], []
ROW = '#hist_list .lw-hist-row[data-id="{}"]'


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  {extra}" if extra and not cond else ""))
    if not cond:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 800}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.goto(f"http://127.0.0.1:{port}/settings.html?failed=1")
        pg.wait_for_timeout(400)
        pg.click("[data-page=home]")
        pg.wait_for_timeout(300)
        text = lambda id: pg.inner_text(ROW.format(id) + " .lw-hist-text")
        buttons = lambda id: pg.eval_on_selector_all(ROW.format(id) + " .lw-hist-actions button", "bs => bs.map(b => b.title)")
        why = "Not transcribed. Speech to text is set to the Murmur server, which can't be reached."
        check("says why", text(8) == why, text(8))
        check("says why (timeout)", text(7) == "Not transcribed. It took too long.", text(7))
        check("no second badge", pg.query_selector(ROW.format(8) + " .fl-badge") is None)
        check("Retry, no Copy", buttons(8) == ["Retry with current settings", "Details", "Delete"], buttons(8))
        check("no Retry without its recording", buttons(7) == ["Details", "Delete"], buttons(7))
        pg.locator(ROW.format(8)).scroll_into_view_if_needed()
        pg.hover(ROW.format(8))
        pg.screenshot(path=str(out / f"failed-row-{scheme}.png"))
        pg.click(ROW.format(8) + " .lw-retry")
        pg.wait_for_timeout(700)
        check("a retry shows its text", "(retry 1)" in text(8), text(8))
        check("and can be copied", buttons(8)[0] == "Copy", buttons(8))
        pg.click(ROW.format(8) + " .lw-ver-tab >> nth=0")
        check("version 0 says Not transcribed", text(8) == "Not transcribed", text(8))
        pg.screenshot(path=str(out / f"failed-row-retried-{scheme}.png"))
        pg.close()
    b.close()
print("page errors:", errors)
if fails or errors:
    sys.exit(1)
