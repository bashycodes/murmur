"""Headless check of Settings -> Functions (compact list) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_functions_list.py [port] [shots dir]
One row per function with its engine; Enter opens the row's popover under
it with the engine dropdown and only that function's options; Esc closes it
and focus returns to the row; a click outside closes it; picking an engine
updates the row. Writes functions-*.png to the shots dir (default shots/,
gitignored).
"""
import pathlib
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "shots"
out.mkdir(parents=True, exist_ok=True)
fails = []
errors = []


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


def is_open(pg, f):
    return pg.evaluate(f"document.getElementById('fn_pop_{f}').matches(':popover-open')")


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1040, "height": 900})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1")
    pg.wait_for_timeout(600)
    pg.evaluate("window.__goPage('settings-functions')")
    pg.wait_for_timeout(300)

    rows = ["speech", "cleanup", "commands", "translate", "read_aloud", "summaries"]
    for f in rows:
        v = pg.locator(f"#fn_value_{f}").inner_text().strip()
        check(f"row {f} shows its engine", pg.locator(f"#fn_row_{f}").is_visible() and v != "", v)
    check("no popover open at first", not any(is_open(pg, f) for f in rows))
    pg.screenshot(path=str(out / "functions-list.png"))

    pg.locator("#fn_row_read_aloud").focus()
    pg.keyboard.press("Enter")
    pg.wait_for_timeout(150)
    check("Enter opens the row's popover", is_open(pg, "read_aloud"))
    check("focus moves to its engine dropdown", pg.evaluate("document.activeElement.id") == "fn_engine_read_aloud")
    pop = pg.locator("#fn_pop_read_aloud").bounding_box()
    row = pg.locator("#fn_row_read_aloud").bounding_box()
    check("popover is anchored to the row", abs(pop["y"] - (row["y"] + row["height"] + 4)) < 2 or abs(pop["y"] + pop["height"] + 4 - row["y"]) < 2, f"{pop} {row}")
    check("popover holds the voice option", pg.locator("#read_aloud_voice").is_visible() or pg.locator("#read_aloud_server_model").is_visible())
    check("other functions' options stay hidden", not pg.locator("#translate_to").is_visible())
    pg.wait_for_timeout(100)
    pg.screenshot(path=str(out / "functions-popover.png"))
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(150)
    check("Esc closes it", not is_open(pg, "read_aloud"))
    check("focus returns to the row", pg.evaluate("document.activeElement.id") == "fn_row_read_aloud")
    check("Settings stays open after Esc", pg.locator("#settings").is_visible())

    pg.locator("#fn_row_translate").click()
    pg.wait_for_timeout(150)
    check("click opens Translate", is_open(pg, "translate") and pg.locator("#translate_to").is_visible())
    pg.get_by_role("heading", name="Functions", exact=True).click()  # inside Settings, outside the popover
    pg.wait_for_timeout(150)
    check("a click outside closes it", not is_open(pg, "translate"))
    pg.locator("#fn_row_translate").click()
    pg.wait_for_timeout(150)
    pg.mouse.click(30, 880)  # the backdrop around Settings
    pg.wait_for_timeout(150)
    check("a backdrop click closes the popover only", not is_open(pg, "translate") and pg.locator("#settings").is_visible())

    pg.locator("#fn_row_speech").click()
    pg.wait_for_timeout(150)
    opts = pg.evaluate("[...document.getElementById('fn_engine_speech').options].filter(o => !o.disabled && o.value).map(o => o.value)")
    cur = pg.evaluate("document.getElementById('fn_engine_speech').value")
    other = next((o for o in opts if o != cur), None)
    if other:
        pg.select_option("#fn_engine_speech", other)
        pg.wait_for_timeout(400)
        label = pg.evaluate("document.getElementById('fn_engine_speech').selectedOptions[0].textContent")
        check("a pick updates the row", pg.locator("#fn_value_speech").inner_text().strip() == label.strip(), label)
        check("focus stays in the popover after a pick", pg.evaluate("document.activeElement.id") == "fn_engine_speech")
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(150)
    check("focus on the row after pick + Esc", pg.evaluate("document.activeElement.id") == "fn_row_speech")

    # A pick that asks consent first (the mock backend asks it once): after OK the
    # popover is back with the outcome, and Esc returns to the row.
    pg.evaluate("""() => {
        const inv = window.__TAURI__.core.invoke;
        const q = "Accept sending text to OpenRouter first.";
        window.__TAURI__.core.invoke = async (cmd, a) => {
            if (cmd === "dev_function_set" && a.answered !== q) throw q;
            return inv(cmd, a);
        };
    }""")
    pg.locator("#fn_row_cleanup").click()
    pg.wait_for_timeout(150)
    opts = pg.evaluate("[...document.getElementById('fn_engine_cleanup').options].filter(o => !o.disabled && o.value).map(o => o.value)")
    cur = pg.evaluate("document.getElementById('fn_engine_cleanup').value")
    pg.select_option("#fn_engine_cleanup", next(o for o in opts if o != cur))
    pg.wait_for_timeout(300)
    pg.locator("#or_cleanup_consent_ok").click()
    pg.wait_for_timeout(500)
    check("popover reopens after consent", is_open(pg, "cleanup"))
    msg = pg.locator("#fn_msg_cleanup").inner_text().strip()
    check("its message shows the outcome", msg == "Saved", msg)
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(150)
    check("focus on the row after consent + Esc", pg.evaluate("document.activeElement.id") == "fn_row_cleanup")
    b.close()

check("no page errors", not errors, "; ".join(errors))
sys.exit(1 if fails else 0)
