"""Headless check of setup's first screen (D243) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_first_screen.py [port] [folder for the pictures]
"Use this PC only" and "Set up with my organization" look the same and work by
mouse and by keyboard, Back from the organization returns here (from Settings'
own button, or on a re-run once something was saved, it closes), and a build without the server engine (?remote=0) shows
one choice and no gap. At the smallest window and with Windows' text at 200%,
light and dark; writes a picture of each.
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "shots"
out.mkdir(exist_ok=True, parents=True)
fails = []


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


def visible_step(pg):
    return pg.evaluate("[...document.querySelectorAll('#onboarding [data-ob-step]')].filter(p => !p.hidden).map(p => p.dataset.obStep).join(',')")


def back(pg):
    pg.click("#onboarding [data-ob-step]:not([hidden]) [data-ob=back]")
    pg.wait_for_timeout(150)


def box(pg, sel):
    return pg.eval_on_selector(sel, "e => { const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, r: r.right, b: r.bottom }; }")


CHOICES = "[data-ob-step=welcome] .lw-ob-card"
PC, ORG, LATER = (f"[data-ob-step=welcome] [data-ob={a}]" for a in ("next", "org", "skip"))


def first_screen(b, scheme):
    """The first screen's choices (D243). A 200% text size reaches the page as
    a zoom: the smallest window (960 x 640) is then 480 x 320 CSS pixels."""
    for size, w, h, scale in (("min", 960, 640, 1), ("text200", 480, 320, 2)):
        tag = f"[first {scheme} {size}] "
        ctx = b.new_context(viewport={"width": w, "height": h}, device_scale_factor=scale, color_scheme=scheme)
        pg = ctx.new_page()
        pg.on("pageerror", lambda e: fails.append(f"page error: {e}"))
        shot = lambda name: pg.screenshot(path=str(out / f"{name}-{size}-{scheme}.png"))

        def start(query="?onboard=1"):
            pg.goto(f"http://127.0.0.1:{port}/settings.html{query}")
            pg.wait_for_selector("#onboarding:not([hidden])" if "onboard" in query else "#main")
            pg.wait_for_timeout(200)

        def fits(what, sels):
            """Nothing wider than its box; no overlap, in order; each can be scrolled fully into view."""
            wide = pg.evaluate("[...document.querySelectorAll('[data-ob-step=welcome] .lw-ob-intro, [data-ob-step=welcome] .lw-ob-intro *')].filter(e => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline').map(e => e.className)")
            check(tag + f"{what}: nothing cut off sideways", not wide, str(wide))
            bs = [box(pg, x) for x in sels]
            check(tag + f"{what}: no overlap", all(a["b"] <= c["y"] for a, c in zip(bs, bs[1:])), str(bs))
            for x in sels:
                pg.eval_on_selector(x, "e => e.scrollIntoView({ block: 'nearest' })")
                r = box(pg, x)
                check(tag + f"{what}: {x} can be seen whole", r["x"] >= 0 and r["y"] >= 0 and r["r"] <= w and r["b"] <= h, str(r))
            pg.eval_on_selector(".lw-ob-intro", "e => { e.scrollTop = 0; }")

        parts = ["[data-ob-step=welcome] " + x for x in (".lw-ob-head", "h1", ".lw-ob-lead")]
        start()
        shot("both")
        titles = pg.eval_on_selector_all(CHOICES + " .lw-ob-card-title", "ts => ts.map(t => t.textContent)")
        check(tag + "two choices, in order", titles == ["Use this PC only", "Set up with my organization"], str(titles))
        look = pg.eval_on_selector_all(CHOICES, "cs => cs.map(c => { const s = getComputedStyle(c), r = c.getBoundingClientRect(); return [r.width, r.height, s.backgroundColor, s.border, s.boxShadow, s.outlineStyle, getComputedStyle(c.firstElementChild).font].join(); })")
        check(tag + "they look the same", len(look) == 2 and look[0] == look[1], str(look))
        lines = pg.eval_on_selector_all(CHOICES + " .lw-ob-card-desc", "ds => ds.map(d => d.getBoundingClientRect().height / parseFloat(getComputedStyle(d).lineHeight))")
        check(tag + "one short line each", all(n == 1 for n in lines), str(lines))
        fits("both", parts + [PC, ORG, LATER])
        if size == "min":
            check(tag + "no scrolling", pg.eval_on_selector(".lw-ob-intro", "e => e.scrollHeight <= e.clientHeight"))

        # Mouse: each choice, and Back to here.
        pg.click(ORG)
        check(tag + "organization opens its screen", visible_step(pg) == "org" and pg.is_visible("#ob_org_address"))
        back(pg)
        check(tag + "Back returns here", visible_step(pg) == "welcome")
        pg.click(PC)
        check(tag + "this PC goes on with the numbered steps", visible_step(pg) == "engine")

        # Keyboard: Tab in reading order, a visible ring, Enter.
        start()
        seen = []
        for sel, name in ((PC, "pc"), (ORG, "org"), (LATER, "later")):
            pg.keyboard.press("Tab")
            r, view = box(pg, sel), box(pg, ".lw-ob-intro")
            seen.append(pg.eval_on_selector(sel, "e => { const s = getComputedStyle(e); return e === document.activeElement && ((s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) >= 2) || s.boxShadow !== 'none'); }") and r["y"] - 4 >= view["y"] and r["b"] + 4 <= view["b"])
            shot(f"focus-{name}")
        check(tag + "Tab: both choices, then later, each with its whole ring on screen", all(seen), str(seen))
        pg.keyboard.press("Shift+Tab")
        pg.keyboard.press("Enter")
        pg.wait_for_timeout(100)
        check(tag + "Enter opens the organization", visible_step(pg) == "org")
        start()
        pg.keyboard.press("Tab")
        pg.keyboard.press("Enter")
        pg.wait_for_timeout(100)
        check(tag + "Enter starts this PC", visible_step(pg) == "engine")

        # Run setup again (D95): Back from the organization returns here too; from Settings' own button it closes.
        start("")
        pg.evaluate("window.__goPage('settings-app')")
        pg.click("#run_setup")
        pg.wait_for_timeout(400)
        pg.click(ORG)
        back(pg)
        check(tag + "re-run: Back returns here", pg.is_visible("#onboarding") and visible_step(pg) == "welcome")
        pg.click(LATER)
        pg.wait_for_timeout(200)
        pg.evaluate("window.__goPage('settings-server')")
        pg.click("#org_setup button")
        pg.wait_for_timeout(400)
        check(tag + "Settings opens the organization", visible_step(pg) == "org")
        back(pg)
        check(tag + "and Back closes it", not pg.is_visible("#onboarding"))

        # A build without the server engine (DevCaps.remote): one choice.
        start("?onboard=1&remote=0")
        shot("one")
        check(tag + "without the feature: only this PC", pg.is_visible(PC) and not pg.is_visible(ORG))
        fits("one", parts + [PC, LATER])
        gap = box(pg, LATER)["y"] - box(pg, PC)["b"]
        lead = box(pg, PC)["y"] - box(pg, parts[-1])["b"]
        check(tag + "no gap where the other was", gap == lead, f"{gap} {lead}")
        pg.keyboard.press("Tab")
        pg.keyboard.press("Tab")
        check(tag + "Tab skips it", pg.eval_on_selector(LATER, "e => e === document.activeElement"))
        pg.click(PC)
        check(tag + "and it goes on", visible_step(pg) == "engine")
        ctx.close()


def back_paths(b):
    """Back from the organization's screen, by what that screen has saved."""
    pg = b.new_page(viewport={"width": 1040, "height": 675})
    pg.on("pageerror", lambda e: fails.append(f"page error: {e}"))
    org_next = "[data-ob-step=org] [data-ob=next]"

    def connect(stops_at):
        pg.evaluate("c => { window.__orgFail = { [c]: { code: 'connect_failed', text: 'No answer.' } }; }", stops_at)
        pg.click(ORG)
        pg.fill("#ob_org_address", "https://murmur.example.com")
        pg.fill("#ob_org_key", "sk-synthetic")
        pg.click(org_next)
        if pg.is_visible("#ob_org_dlg_ok"):
            pg.click("#ob_org_dlg_ok")
        pg.wait_for_function("s => document.querySelector(s).textContent === 'Try again'", arg=org_next)

    def rerun():
        pg.goto(f"http://127.0.0.1:{port}/settings.html")
        pg.wait_for_timeout(400)
        pg.evaluate("window.__goPage('settings-app')")
        pg.click("#run_setup")
        pg.wait_for_selector(ORG)

    # First run, nothing saved: what was half entered stays.
    pg.goto(f"http://127.0.0.1:{port}/settings.html?onboard=1")
    pg.wait_for_selector(PC)
    pg.click(PC)
    pg.click("[data-ob-engine=server]")
    pg.fill("#ob_host", "murmur.example.com")
    back(pg)
    connect("org_connect")
    back(pg)
    pg.click(PC)
    kept = (pg.get_attribute("[data-ob-engine=server]", "aria-checked"), pg.input_value("#ob_host"))
    check("first run, nothing saved: engine and address stay", kept == ("true", "murmur.example.com"), str(kept))

    rerun()
    connect("org_connect")
    back(pg)
    check("re-run, nothing saved: Back returns to the first screen", pg.is_visible(PC))

    # The key was replaced: no summary may say that nothing changes. Typing again doesn't undo that.
    rerun()
    connect("org_apply")
    pg.fill("#ob_org_key", "sk-another")
    back(pg)
    check("re-run, connection saved: Back closes setup", not pg.is_visible("#onboarding"))

    # The settings were applied: "This PC" there would be compared with the old ones and not saved.
    rerun()
    connect("org_install_model")
    back(pg)
    check("re-run, settings applied: Back closes setup", not pg.is_visible("#onboarding"))
    pg.close()


with sync_playwright() as p:
    b = p.chromium.launch()
    for scheme in ("light", "dark"):
        first_screen(b, scheme)
    back_paths(b)
    b.close()

print("FAILED: " + ", ".join(fails) if fails else "all ok")
sys.exit(1 if fails else 0)
