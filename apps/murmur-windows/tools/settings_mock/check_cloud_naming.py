"""Headless check of the D96/D198 naming: "OpenRouter" by name, the
OpenAI-compatible path is "AI server", and Data and privacy
follow the live engines.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_cloud_naming.py [port] [label]
Loads settings.html?server=1&cloud=custom (mock-tauri.js: own AI server at
10.0.0.5 picked with consent, cleanup order the Murmur server -> it -> this PC),
prints the labels in question and shoots each page to
shots/<label>-naming-<page>.png (gitignored). Then the same with OpenRouter
(no ?cloud), where the title is "OpenRouter".
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
label = sys.argv[2] if len(sys.argv) > 2 else "now"
out = HERE / "shots"
out.mkdir(exist_ok=True)
fails = []
check_mode = label != "before"


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


def text(pg, sel):
    loc = pg.locator(sel)
    return loc.first.inner_text().strip() if loc.count() else ""


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1040, "height": 900})
    pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1&cloud=custom")
    pg.wait_for_timeout(700)
    seen = {}
    for page in ["settings-openrouter", "settings-cleanup", "settings-speech", "settings-privacy"]:
        pg.evaluate(f"window.__goPage('{page}')")
        pg.wait_for_timeout(400)
        pg.screenshot(path=str(out / f"{label}-naming-{page}.png"), full_page=True)
    # D194: OpenRouter is a row on Settings -> Engines, no longer a nav tab.
    seen["engines row"] = pg.locator("#engine_row_openrouter").inner_text().strip()
    seen["own ai row"] = pg.locator("#engine_row_own_ai").inner_text().strip()
    seen["cleanup card title"] = text(pg, "#or_cleanup_title")
    seen["engines card ai"] = text(pg, "#eng_ai")
    # D177: one row per function off this PC (privacy-rows.test.mjs checks the wording).
    seen["leave rows"] = pg.locator("#leave_rows").inner_text().replace("\n", " | ")
    for k, v in seen.items():
        print(f"  {k}: {v}")
    if check_mode:
        check("own AI server named", "AI server" in seen["own ai row"], seen["own ai row"])
        check("cleanup card title names own AI server", "AI server" in seen["cleanup card title"] and "Cloud" not in seen["cleanup card title"], seen["cleanup card title"])
        check("engines card: model, then the AI server", seen["engines card ai"] == "gpt-4o-mini · AI server", seen["engines card ai"])
        check("Text to the Murmur server row shown", "Text to the Murmur server" in seen["leave rows"], seen["leave rows"])

    # Setup: the speech card (step 2) and the cleanup option (step 4).
    flat = "e => e.textContent.replace(/\\s+/g, ' ').trim()"
    # Speech and cleanup on the AI server, only cleanup, neither.
    for q, stt_own, own in [("onboard=1&cloud=custom&stt=own", True, True), ("onboard=1&cloud=custom", False, True), ("onboard=1", False, False)]:
        pg.goto(f"http://127.0.0.1:{port}/settings.html?{q}")
        pg.wait_for_timeout(700)
        pg.click("#onboarding [data-ob-step]:not([hidden]) [data-ob=next]")
        pg.wait_for_timeout(300)
        card = pg.eval_on_selector("[data-ob-engine=cloud]", flat)
        pg.evaluate("window.__obCleanupText = () => document.querySelector('[data-ob-cleanup=cloud] [data-ob-title]').textContent + ' | ' + document.querySelector('[data-ob-cleanup=cloud] [data-ob-desc]').textContent")
        # Fastest way to step 4: the Murmur server (address + Test); D94 skips the model step.
        pg.click("[data-ob-engine=server]")
        pg.fill("#ob_host", "100.64.0.10")
        pg.fill("#ob_token", "abcdefghijklmnop1234")
        pg.click("#ob_test_conn")
        pg.wait_for_timeout(200)
        pg.click("#onboarding [data-ob-step]:not([hidden]) [data-ob=next]")
        pg.wait_for_timeout(300)
        opt = pg.evaluate("window.__obCleanupText()")
        kind = "own" if stt_own else "own-cleanup" if own else "or"
        print(f"  setup ({kind}): card: {card}  ||  cleanup: {opt}")
        pg.screenshot(path=str(out / f"{label}-naming-setup-{kind}.png"), full_page=True)
        if check_mode and stt_own:
            check("setup card not 'Cloud'/'online' for own server", "AI server" in card and "online" not in card and "Cloud" not in card, card)
        if check_mode and own and not stt_own:
            check("only cleanup on the AI server: the speech card is OpenRouter", "OpenRouter" in card, card)
        if check_mode and own:
            own_opt = pg.eval_on_selector("[data-ob-cleanup=own] [data-ob-title]", flat)
            check(f"setup has an AI server cleanup option ({kind})", own_opt.startswith("AI server"), own_opt)
        if check_mode and not own:
            check("setup names OpenRouter", "OpenRouter" in card and opt.startswith("OpenRouter"), f"{card} / {opt}")
    b.close()

if fails:
    print(f"{len(fails)} failed")
    sys.exit(1)
