"""Headless look at the Plugins editor's node graph against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_plugins_graph.py [port]
Opens each sample plugin (?plugins=1) in the editor, selects the AI node,
drags it and checks the edges follow, then writes
shots/plugins-graph-*.png (gitignored) in light and dark. In the app's
narrower window too, with the error line shown: the board takes exactly the
height the page leaves.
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


def fills(pg, name):
    """The editor (plugin panel selected, so the inspector is short) fills
    the main panel exactly: no scroll, nothing left under it. Returns the
    board's height."""
    over, gap = pg.evaluate(
        """() => { const m = document.getElementById('main'); const e = document.getElementById('va_editor');
        const cs = getComputedStyle(m);
        return [m.scrollHeight - m.clientHeight,
                m.getBoundingClientRect().bottom - parseFloat(cs.paddingBottom) - 8 - e.getBoundingClientRect().bottom]; }"""
    )
    h = pg.locator(".lw-pge-board").bounding_box()["height"]
    check(f"{name}: editor fills the panel (overflow {over}, left {gap:.0f}, board {h:.0f}px)", over <= 1 and abs(gap) <= 9 and h >= 420)
    return h


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.goto(f"http://127.0.0.1:{port}/settings.html?plugins=1")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('plugins')")
        pg.wait_for_timeout(200)
        pg.screenshot(path=str(out / f"plugins-graph-list-{scheme}.png"))
        for i, name in enumerate(("task", "also")):
            pg.locator(".lw-plugin-chip-open").nth(i).click()
            pg.wait_for_timeout(200)
            fills(pg, name)
            check(f"{name}: no 'Selected step' on the plugin panel", not pg.locator("#va_insp_over").is_visible())
            ai = pg.locator('.lw-pg-node[data-key$="/ai"]')
            ai.click()
            pg.wait_for_timeout(100)
            check(f"{name}: 4 nodes, {3 + i} edges", pg.locator(".lw-pg-node").count() == 4 and pg.locator(".lw-pg-edges path").count() == 3 + i)
            check(f"{name}: no dashed edges (D133: no also-send)", pg.locator(".lw-pg-edges path.is-also").count() == 0)
            check(f"{name}: inspector names the AI step", pg.inner_text("#va_insp_title") == "Ask AI" and pg.locator("#va_insp_over").is_visible())
            check(f"{name}: drawn at full size", pg.locator(".lw-pg-plane").get_attribute("style").count("scale(1)") == 1)
            xs = sorted({round(n.bounding_box()["x"]) for n in pg.locator(".lw-pg-node").all()})
            check(f"{name}: 3 columns (old automatic layout redone)", len(xs) == 3)
            pg.screenshot(path=str(out / f"plugins-graph-{name}-{scheme}.png"))
            before = pg.locator(".lw-pg-edges path.is-selected").first.get_attribute("d")
            box = ai.bounding_box()
            pg.mouse.move(box["x"] + 100, box["y"] + 50)
            pg.mouse.down()
            pg.mouse.move(box["x"] + 100, box["y"] + 110, steps=4)
            pg.mouse.up()
            pg.wait_for_timeout(100)
            check(f"{name}: drag moves the edge", pg.locator(".lw-pg-edges path.is-selected").first.get_attribute("d") != before)
            pg.keyboard.press("Escape")
            pg.wait_for_timeout(100)
            if pg.locator("#va_discard[open]").count():
                pg.click("#va_discard_ok")
                pg.wait_for_timeout(100)
        pg.close()

    # A narrower window: the status line wraps; then an error line. Tall enough
    # that both, with the "Use when" warning, leave the board its 420px minimum.
    pg = b.new_page(viewport={"width": 1040, "height": 920})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html?plugins=1")
    pg.wait_for_timeout(400)
    pg.evaluate("window.__goPage('plugins')")
    pg.wait_for_timeout(200)
    pg.locator(".lw-plugin-chip-open").first.click()
    pg.wait_for_timeout(200)
    check("small: status line wraps", pg.locator("#va_line").bounding_box()["height"] > 30)
    h1 = fills(pg, "small")
    pg.click("#va_add")
    pg.click('#va_add_menu [data-kind="paste"]')
    pg.wait_for_timeout(100)
    check("small: error line shown", bool(pg.inner_text("#va_err").strip()))
    h2 = fills(pg, "small + error")
    check(f"small: the error line takes its height from the board ({h1:.0f} -> {h2:.0f})", h2 < h1)
    pg.screenshot(path=str(out / "plugins-graph-small-error-light.png"))
    pg.close()
    b.close()

check("no page errors", not errors)
for e in errors:
    print("  ", e)
print("shots in", out)
sys.exit(1 if fails else 0)
