"""Headless check of the "Record this meeting?" window (meeting-prompt.html)
against mock-overlay.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/probes/settings_mock/serve.py 8765 &
    python3 tools/probes/settings_mock/check_meeting_prompt.py [port] [shot-dir]
Opens the page in the window's first size (360 x 132, src/app.rs) at 1.0 /
1.25 / 1.5 device scale factor, light and dark, for each meeting app and with
a larger text size, and checks that it reports its card height through
meeting_prompt_fit and that, at that height, the text and both buttons are
fully inside the window. Then checks the answers: Record = true, Not now /
Esc / 60 s without an answer = false, and only the first answer counts.
With shot-dir, writes <app>-<scale>-<scheme>.png (not committed). Exits
non-zero on the first failed check.
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"
shots = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else None
base = f"http://127.0.0.1:{port}/meeting-prompt.html"
WIDTH, FIRST_HEIGHT = 360, 132


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what)
    if not cond:
        sys.exit(1)


def calls(page, cmd):
    return [a["args"] for a in page.evaluate("window.__actions") if a["cmd"] == cmd]


def open_prompt(browser, app, scale, scheme, clock=False):
    ctx = browser.new_context(
        viewport={"width": WIDTH, "height": FIRST_HEIGHT},
        device_scale_factor=scale,
        color_scheme=scheme,
    )
    page = ctx.new_page()
    page.add_init_script(f"localStorage.setItem('lw-theme', '{scheme}')")
    if clock:
        page.clock.install()
    page.goto(f"{base}?app={app}")
    page.wait_for_function("window.__actions.some(a => a.cmd === 'meeting_prompt_fit')")
    return ctx, page


def fits(page, label):
    """The window takes the reported height (what src/app.rs does); then
    nothing may stick out of it."""
    fit = calls(page, "meeting_prompt_fit")
    check(len(fit) == 1, f"{label}: one meeting_prompt_fit")
    h = fit[0]["height"]
    check(isinstance(h, int) and 80 <= h <= 400, f"{label}: height {h} in the clamp range")
    page.set_viewport_size({"width": WIDTH, "height": h})
    box = page.evaluate(
        """() => {
          const r = (s) => document.querySelector(s).getBoundingClientRect();
          return { body: r('#mp-body'), no: r('#mp-no'), yes: r('#mp-yes'), card: r('.mp'),
                   scroll: document.documentElement.scrollHeight,
                   text: document.querySelector('#mp-body').textContent };
        }"""
    )
    check(box["text"].endswith("the call's sound is “Others”."), f"{label}: full body text")
    check(box["scroll"] <= h, f"{label}: no overflow ({box['scroll']} <= {h})")
    for b in ("no", "yes"):
        check(box[b]["bottom"] <= h and box[b]["right"] <= WIDTH, f"{label}: {b} button inside")
    check(box["body"]["bottom"] <= box["no"]["top"], f"{label}: text above the buttons")
    check(abs(box["card"]["bottom"] - h) <= 1, f"{label}: card fills the window")
    return h


with sync_playwright() as p:
    browser = p.chromium.launch()
    for app in ("Zoom", "Webex", "Jabber"):
        for scale in (1.0, 1.25, 1.5):
            for scheme in ("light", "dark"):
                label = f"{app} {scale} {scheme}"
                ctx, page = open_prompt(browser, app, scale, scheme)
                dark = page.evaluate("document.documentElement.classList.contains('lw-dark')")
                check(dark == (scheme == "dark"), f"{label}: theme")
                fits(page, label)
                if shots:
                    shots.mkdir(parents=True, exist_ok=True)
                    page.screenshot(path=str(shots / f"{app}-{scale}-{scheme}.png"))
                ctx.close()

    # A larger text size (Windows' "Text size", or Segoe UI wrapping the text
    # onto a third line) makes the card taller: the window must grow with it.
    ctx, page = open_prompt(browser, "Zoom", 1.5, "dark")
    base_h = calls(page, "meeting_prompt_fit")[0]["height"]
    page.evaluate("window.__actions.length = 0")
    page.add_style_tag(content=".mp-body { font-size: 18px; line-height: 24px }")
    page.set_viewport_size({"width": WIDTH, "height": FIRST_HEIGHT})
    page.evaluate(
        """() => { const s = document.createElement('script'); s.type = 'module';
                   s.src = 'meeting-prompt.js?again'; document.body.append(s); }"""
    )
    page.wait_for_function("window.__actions.some(a => a.cmd === 'meeting_prompt_fit')")
    big_h = fits(page, "large text")
    check(big_h > base_h, f"large text: taller window ({big_h} > {base_h})")
    if shots:
        page.screenshot(path=str(shots / "large-text-1.5-dark.png"))
    ctx.close()

    for name, act, want in (
        ("Record", lambda pg: pg.click("#mp-yes"), True),
        ("Not now", lambda pg: pg.click("#mp-no"), False),
        ("Esc", lambda pg: pg.keyboard.press("Escape"), False),
    ):
        ctx, page = open_prompt(browser, "Zoom", 1.25, "dark")
        act(page)
        page.click("#mp-yes")  # a second answer is ignored
        page.wait_for_timeout(50)
        check(calls(page, "meeting_prompt_answer") == [{"record": want}], f"{name}: answers {want} once")
        ctx.close()

    ctx, page = open_prompt(browser, "Zoom", 1.0, "light", clock=True)
    page.clock.fast_forward(59_000)
    check(calls(page, "meeting_prompt_answer") == [], "no answer before 60 s")
    page.clock.fast_forward(2_000)
    page.wait_for_timeout(50)
    check(calls(page, "meeting_prompt_answer") == [{"record": False}], "60 s timeout = Not now")
    ctx.close()
    browser.close()
print("all ok")
