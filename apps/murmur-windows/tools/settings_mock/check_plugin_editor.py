"""Headless check of the Plugins editor's save and test loop (D139)
against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_plugin_editor.py [port]
A new plugin from the Blank template: no missing-name error until Save
(W16); the name and On sit above the graph and are editable with the
Trigger card not selected; Test run works before any save, sends the draft,
says what it would paste with Copy and opens the last step's output (W10); Save without a shortcut keeps the editor
open, says "Saved" (moving no button) and stores the plugin on (D170: the Auto plugin shortcut
runs it); Test runs again after the save. Writes shots/plugin-editor-*.png
(gitignored). Exits non-zero on a failed check.
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = HERE / "shots"
out.mkdir(exist_ok=True)
fails, errors = [], []


def check(name, cond):
    print(("ok   " if cond else "FAIL ") + name)
    if not cond:
        fails.append(name)


def tests_sent(pg):
    return pg.evaluate("window.__mockCalls.filter(c => c[0] === 'voice_action_test').map(c => c[1])")


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")
        pg.goto(f"http://127.0.0.1:{port}/settings.html")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('plugins')")
        pg.wait_for_timeout(200)
        pg.click("#va_new")
        pg.wait_for_timeout(100)
        pg.locator(".lw-pick-card", has_text="Blank").click()
        pg.wait_for_timeout(200)
        check(f"{scheme}: editor open", pg.locator("#va_editor").is_visible())
        name_err = "Give the plugin a name."
        check(f"{scheme}: no name error on open", name_err not in pg.inner_text("#va_line") + pg.inner_text("#va_err"))
        pg.screenshot(path=str(out / f"plugin-editor-new-{scheme}.png"))
        pg.click("#va_save")
        pg.wait_for_timeout(50)
        check(f"{scheme}: Save with no name says so", pg.inner_text("#va_line") == name_err and pg.locator("#va_editor").is_visible())
        # Select the output, then name the plugin: the name field stays in view.
        pg.locator('.lw-pg-node.is-step').first.click()
        pg.wait_for_timeout(50)
        check(f"{scheme}: name visible with a step selected", pg.locator("#va_name").is_visible())
        pg.fill("#va_name", "Read back")
        check(f"{scheme}: On visible", pg.locator("#va_enabled").is_visible())
        # Test run before any save: the draft goes to the backend.
        check(f"{scheme}: Test run enabled before saving", pg.locator("#va_test").is_enabled())
        pg.click("#va_test")
        pg.wait_for_timeout(150)
        sent = tests_sent(pg)
        check(f"{scheme}: Test sends the draft", len(sent) == 1 and sent[0]["action"]["name"] == "Read back")
        check(f"{scheme}: the step shows a badge", pg.locator(".lw-pg-badge").count() >= 1)
        check(f"{scheme}: badge on its own line", pg.locator(".lw-pg-over .lw-pg-badge").count() == 0)
        check(f"{scheme}: strip says what it would paste", pg.inner_text("#va_test_status").startswith("Passed · would paste: “"))
        pg.click("#va_test_copy")
        pg.wait_for_timeout(50)
        check(f"{scheme}: Copy copies it", pg.evaluate("window.__copied") == pg.evaluate("document.getElementById('va_test_text').value"))
        check(f"{scheme}: last step's output open", pg.locator("#va_result details[open] > summary", has_text="Output").count() == 1)
        pg.screenshot(path=str(out / f"plugin-editor-draft-test-{scheme}.png"))
        # Save with no shortcut: stays open, saved on (D170: Auto runs it).
        pg.click("#va_save")
        pg.wait_for_timeout(150)
        check(f"{scheme}: Save keeps the editor open", pg.locator("#va_editor").is_visible())
        check(f"{scheme}: Saved shown", pg.inner_text("#va_saved") == "Saved")
        # A saved plugin (Delete shown): Save again; "Saved" and its going move no button.
        boxes = lambda: [pg.locator(s).bounding_box() for s in ("#va_back", "#va_delete", "#va_save")]
        pg.wait_for_timeout(3100)
        before = boxes()
        pg.click("#va_save")
        pg.wait_for_timeout(150)
        check(f"{scheme}: Saved moves no button", boxes() == before and pg.inner_text("#va_saved") == "Saved")
        pg.wait_for_timeout(3100)
        check(f"{scheme}: Saved going moves no button", boxes() == before and pg.inner_text("#va_saved") == "")
        # A long note is cut to the free space, never over the title or Back.
        pg.evaluate("document.getElementById('va_saved').textContent = 'x '.repeat(400)")
        sb, tb = pg.locator("#va_saved").bounding_box(), pg.locator("#va_title").bounding_box()
        check(f"{scheme}: long note stays right of the title", sb["x"] >= tb["x"] + tb["width"] and boxes() == before)
        pg.evaluate("document.getElementById('va_saved').textContent = 'Saved'")
        check(f"{scheme}: title is Edit plugin", pg.inner_text("#va_title") == "Edit plugin")
        check(f"{scheme}: still on", pg.locator("#va_enabled").is_checked())
        check(f"{scheme}: no off note", pg.inner_text("#va_off_note") == "")
        saved = pg.evaluate("window.__mockCalls.filter(c => c[0] === 'set_prefs').map(c => c[1].prefs.voice_actions.items)")
        check(f"{scheme}: stored on", saved and saved[-1][-1]["enabled"] is True and saved[-1][-1]["name"] == "Read back")
        pg.screenshot(path=str(out / f"plugin-editor-saved-{scheme}.png"))
        # Dry run again after the save.
        pg.click("#va_test")
        pg.wait_for_timeout(150)
        check(f"{scheme}: Test runs after saving", len(tests_sent(pg)) == 2)
        # A real test's answer bubble on the bar: Esc closes only that.
        pg.evaluate("window.__emit('dictation:status', {state: 'answer', message: 'Read back'})")
        pg.keyboard.press("Escape")
        pg.wait_for_timeout(100)
        check(f"{scheme}: Esc with the bubble up keeps the editor", pg.locator("#va_editor").is_visible())
        pg.evaluate("window.__emit('dictation:status', {state: 'resting'})")
        pg.wait_for_timeout(600)
        # Back to the list: no discard dialog, the chip is there.
        pg.click("#va_back")
        pg.wait_for_timeout(100)
        check(f"{scheme}: nothing to discard", pg.locator("#va_discard[open]").count() == 0)
        check(f"{scheme}: chip listed", "Read back" in pg.inner_text("#va_list"))
        pg.close()
    b.close()

check("no page errors", not errors)
for e in errors:
    print("  ", e)
print("shots in", out)
sys.exit(1 if fails else 0)
