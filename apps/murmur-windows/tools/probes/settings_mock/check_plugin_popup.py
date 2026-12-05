"""Headless check of a plugin's pop-up output (D135): the editor card and
the pop-up window (plugin-popup.html) against the mocks. Since D139 the
output shows in the answer bubble ("Show in the bubble") and the window is
shelved behind `POPUP_WINDOW_ENABLED`; its page is still checked so it
works when switched back on.

Probe (Playwright + its bundled Chromium):
    python3 tools/probes/settings_mock/serve.py 8765 &
    python3 tools/probes/settings_mock/check_plugin_popup.py [port]
Editor (?plugins=popup): the pop-up card is on the graph, the inspector
says what it does, and a dry run's steps report puts the text in the node's
badge. Pop-up: at 1.0 / 1.5 scale, light and dark, short and long text, it
reports its height through plugin_popup_fit; long text scrolls inside
the card with the buttons still in view. Copy sends the text to
clipboard_copy; Close and Esc close it. Writes shots/plugin-popup-*.png
(gitignored). Exits non-zero on a failed check.
"""
import json
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = HERE / "shots"
out.mkdir(exist_ok=True)
fails, errors = [], []
WIDTH, FIRST_HEIGHT, MAX_HEIGHT = 420, 160, 480
SHORT = "title: Water the plants\ndue: 2026-12-05"
LONG = "\n".join(f"line {i}: a made-up sentence that is long enough to wrap in the window" for i in range(40))


def check(name, cond):
    print(("ok   " if cond else "FAIL ") + name)
    if not cond:
        fails.append(name)


def calls(page, cmd):
    return [a["args"] for a in page.evaluate("window.__actions") if a["cmd"] == cmd]


def open_popup(browser, text, scale, scheme):
    ctx = browser.new_context(
        viewport={"width": WIDTH, "height": FIRST_HEIGHT}, device_scale_factor=scale, color_scheme=scheme
    )
    page = ctx.new_page()
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}'); window.__MURMUR_POPUP__ = {json.dumps(text)};")
    page.goto(f"http://127.0.0.1:{port}/plugin-popup.html")
    page.wait_for_function("window.__actions.some(a => a.cmd === 'plugin_popup_fit')")
    # The window takes the reported height, clamped like src/app.rs.
    h = max(96, min(MAX_HEIGHT, calls(page, "plugin_popup_fit")[0]["height"]))
    page.set_viewport_size({"width": WIDTH, "height": h})
    return ctx, page, h


with sync_playwright() as p:
    b = p.chromium.launch()

    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1280, "height": 880}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")
        pg.goto(f"http://127.0.0.1:{port}/settings.html?plugins=popup")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('plugins')")
        pg.wait_for_timeout(200)
        pg.locator(".lw-plugin-chip-open").first.click()
        pg.wait_for_timeout(200)
        node = pg.locator('.lw-pg-node[data-key$="/show"]')
        check(f"{scheme}: bubble card on the graph (D139)", "Show in the bubble" in node.inner_text())
        node.click()
        pg.wait_for_timeout(100)
        check(f"{scheme}: inspector hint", pg.locator("#va_popup_hint").is_visible())
        check(f"{scheme}: output select is the pop-up kind", pg.eval_on_selector("#va_kind", "e => e.value") == "popup")
        steps = [
            {"id": "ai", "ok": True, "ms": 420, "input": "water the plants tomorrow", "output": '{"title":"Water the plants","due":"2026-12-05"}', "error": None},
            {"id": "show", "ok": True, "ms": 0, "input": "{}", "output": SHORT, "error": None},
        ]
        pg.evaluate("s => window.__emit('voice-action:steps', {id: 'va_p', steps: s, retry: false, source: 'typed'})", steps)
        pg.wait_for_timeout(150)
        badge = node.locator(".lw-pg-badge")
        check(f"{scheme}: dry run text in the node's badge", badge.count() == 1 and "Water the plants" in badge.get_attribute("title"))
        overlap = pg.evaluate(
            """() => [...document.querySelectorAll('.lw-pg-badge')].some((b) => {
                 const o = b.parentElement.querySelector('span').getBoundingClientRect(); const r = b.getBoundingClientRect();
                 return b.parentElement.classList.contains('lw-pg-over') ? o.right > r.left : true; })"""
        )
        check(f"{scheme}: badges sit beside the overlines, never over them", not overlap)
        pg.screenshot(path=str(out / f"plugin-popup-editor-{scheme}.png"))
        pg.close()

    for scale in (1.0, 1.5):
        for scheme in ("light", "dark"):
            for name, text in (("short", SHORT), ("long", LONG)):
                label = f"{name} {scale} {scheme}"
                ctx, page, h = open_popup(b, text, scale, scheme)
                dark = page.evaluate("document.documentElement.classList.contains('lw-dark')")
                check(f"{label}: theme", dark == (scheme == "dark"))
                box = page.evaluate(
                    """() => { const t = document.getElementById('pp-text'); const c = document.getElementById('pp-copy').getBoundingClientRect();
                       return { text: t.textContent, scrolls: t.scrollHeight > t.clientHeight, bottom: c.bottom,
                                page: document.documentElement.scrollHeight }; }"""
                )
                check(f"{label}: full text", box["text"] == text)
                check(f"{label}: buttons inside ({box['bottom']:.0f} <= {h})", box["bottom"] <= h and box["page"] <= h)
                check(f"{label}: long text scrolls, short doesn't", box["scrolls"] == (name == "long"))
                check(f"{label}: long text grows the window ({h})", (h > 400) == (name == "long"))
                if scale == 1.0:
                    page.wait_for_timeout(300)  # the buttons' colour transition
                    page.screenshot(path=str(out / f"plugin-popup-{name}-{scheme}.png"))
                ctx.close()

    ctx, page, _ = open_popup(b, SHORT, 1.0, "light")
    page.click("#pp-copy")
    page.wait_for_timeout(50)
    check("Copy copies the text", calls(page, "clipboard_copy") == [{"text": SHORT}])
    check("Copy says so", page.inner_text("#pp-copy") == "Copied")
    page.click("#pp-close")
    page.keyboard.press("Escape")
    page.wait_for_timeout(50)
    check("Close and Esc close it", len(calls(page, "close")) == 2)
    ctx.close()
    b.close()

check("no page errors", not errors)
for e in errors:
    print("  ", e)
print("shots in", out)
sys.exit(1 if fails else 0)
