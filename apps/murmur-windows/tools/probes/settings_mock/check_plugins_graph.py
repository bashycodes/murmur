"""Headless look at the Plugins editor's node graph against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/probes/settings_mock/serve.py 8765 &
    python3 tools/probes/settings_mock/check_plugins_graph.py [port]
Opens each sample plugin (?plugins=1) in the editor, selects the AI node,
drags it and checks the edges follow, then writes
shots/plugins-graph-*.png (gitignored) in light and dark.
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
            ai = pg.locator('.lw-pg-node[data-key$="/ai"]')
            ai.click()
            pg.wait_for_timeout(100)
            check(f"{name}: 4 nodes, {3 + i} edges", pg.locator(".lw-pg-node").count() == 4 and pg.locator(".lw-pg-edges path").count() == 3 + i)
            check(f"{name}: dashed edges", pg.locator(".lw-pg-edges path.is-also").count() == i)
            check(f"{name}: inspector names the AI step", "AI reads" in pg.inner_text("#va_insp_title"))
            check(f"{name}: drawn at full size", pg.locator(".lw-pg-plane").get_attribute("style").count("scale(1)") == 1)
            xs = sorted({round(n.bounding_box()["x"]) for n in pg.locator(".lw-pg-node").all()})
            check(f"{name}: 3 columns (old automatic layout redone)", len(xs) == 3)
            board = pg.locator(".lw-pge-board").bounding_box()
            check(f"{name}: board fills the height ({board['height']:.0f}px)", board["height"] >= 600)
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
    b.close()

check("no page errors", not errors)
for e in errors:
    print("  ", e)
print("shots in", out)
sys.exit(1 if fails else 0)
