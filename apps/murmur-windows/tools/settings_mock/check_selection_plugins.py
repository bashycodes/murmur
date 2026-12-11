"""Headless check of plugins on selected text in the Plugins editor (D189,
D190) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_selection_plugins.py [port] [shots dir]
?plugins=selection (Polish as rev 14 migrates it, with an older
"runs_on"): the editor has no "Runs on" (D190), shows "Use when…", says
"Hold these keys" and that a tap runs it on selected text, and Test run
sends the draft as saved. The New plugin list offers Polish and Prompt
Builder; picking one opens a draft that doesn't write runs_on. The
migration's notice shows above the chips until "Got it". Writes
selection-*.png to the shots dir (default shots/, gitignored). Exits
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


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")
        pg.goto(f"http://127.0.0.1:{port}/settings.html?plugins=selection")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('plugins')")
        pg.wait_for_timeout(200)
        notice = pg.inner_text("#va_notice_text") if pg.locator("#va_notice").is_visible() else ""
        check(f"{scheme}: migration notice names the dropped chord", "Prompt Builder has no shortcut: Win+Shift+W" in notice, notice)
        pg.screenshot(path=str(out / f"selection-notice-{scheme}.png"), full_page=True)
        pg.click("#va_notice_ok")
        pg.wait_for_timeout(150)
        check(f"{scheme}: Got it dismisses it for good", not pg.locator("#va_notice").is_visible()
              and pg.evaluate("window.__TAURI__.core.invoke('get_prefs')").get("plugins_notice") is None)
        pg.locator(".lw-plugin-chip-open").first.click()
        pg.wait_for_timeout(200)
        check(f"{scheme}: no Runs on", pg.locator("#va_runs_on").count() == 0 and "Runs on" not in pg.inner_text("#va_meta"))
        check(f"{scheme}: Use when shown", pg.locator("#va_use_when").is_visible())
        check(f"{scheme}: held", pg.inner_text("#va_chord_label") == "Hold these keys")
        line = pg.inner_text("#va_line")
        check(f"{scheme}: status says both ways", "hold Win+Shift+Q and speak, or select text and tap it" in line, line)
        check(f"{scheme}: graph starts from speech", pg.locator(".lw-pg-node", has_text="Speech to text").count() == 1)
        pg.screenshot(path=str(out / f"selection-editor-{scheme}.png"), full_page=True)
        pg.fill("#va_test_text", "teh meeting is moved to friday")
        pg.click("#va_test")
        pg.wait_for_timeout(200)
        sent = pg.evaluate("window.__mockCalls.filter(c => c[0] === 'voice_action_test').map(c => c[1])")
        check(f"{scheme}: Test run sends the draft", bool(sent) and sent[-1]["action"]["runs_on"] == "selection", str(sent))
        pg.click("#va_back")
        pg.wait_for_timeout(100)
        if pg.locator("#va_discard").is_visible():
            pg.click("#va_discard_ok")
            pg.wait_for_timeout(100)
        # The New plugin list: the two old built-ins are templates.
        pg.click("#va_new")
        pg.wait_for_timeout(150)
        titles = pg.locator("#va_pick_list .lw-pick-card .fl-row-title").all_inner_texts()
        check(f"{scheme}: templates offered", "Polish" in titles and "Prompt Builder" in titles, str(titles))
        pg.screenshot(path=str(out / f"selection-templates-{scheme}.png"), full_page=True)
        pg.locator(".lw-pick-card", has_text="Prompt Builder").click()
        pg.wait_for_timeout(200)
        check(f"{scheme}: template draft has no runs_on", pg.evaluate("document.querySelector('#va_runs_on')") is None)
        check(f"{scheme}: template named", pg.input_value("#va_name") == "Prompt Builder")
        pg.close()
    print("page errors:", errors)
    b.close()
    if fails or errors:
        sys.exit(1)
