"""Headless check of Settings -> Functions (compact list + panes) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_functions_list.py [port] [shots dir]
One row per function with its engine; a row (click or Enter) opens that
function's pane "Functions > <name>" with its engine and only its own
options; the breadcrumb and Esc go back to the list with focus on the row,
and Settings stays open; a pick updates the row; a consent question keeps
the pane and shows "Saved". Writes functions-*.png to the shots dir
(default shots/, gitignored).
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


def focused(pg):
    return pg.evaluate("document.activeElement.id")


def pane_open(pg, f):
    return pg.locator(f"#fn_pane_{f}").is_visible() and not pg.locator("#fn_list").is_visible()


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
    check("no pane open at first", not any(pg.locator(f"#fn_pane_{f}").is_visible() for f in rows))
    pg.screenshot(path=str(out / "functions-list.png"))

    pg.locator("#fn_row_read_aloud").focus()
    pg.keyboard.press("Enter")
    pg.wait_for_timeout(150)
    check("Enter opens the Read aloud pane", pane_open(pg, "read_aloud"))
    crumbs = pg.locator("#fn_pane_read_aloud h2").inner_text().replace("\n", " ")
    check("pane title is the breadcrumb", "Functions" in crumbs and "Read aloud" in crumbs, crumbs)
    check("focus moves to its engine dropdown", focused(pg) == "fn_engine_read_aloud")
    check("pane holds the voice option", pg.locator("#read_aloud_voice").is_visible() or pg.locator("#read_aloud_server_model").is_visible())
    check("other functions' options stay hidden", not pg.locator("#translate_to").is_visible())
    pg.screenshot(path=str(out / "functions-read-aloud.png"))
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(150)
    check("Esc goes back to the list", pg.locator("#fn_list").is_visible() and not pg.locator("#fn_pane_read_aloud").is_visible())
    check("focus returns to the row", focused(pg) == "fn_row_read_aloud")
    check("Settings stays open after Esc", pg.locator("#settings").is_visible())

    pg.locator("#fn_row_translate").click()
    pg.wait_for_timeout(150)
    check("click opens Translate with its language", pane_open(pg, "translate") and pg.locator("#translate_to").is_visible())
    pg.locator("#fn_pane_translate [data-fn-back]").click()
    pg.wait_for_timeout(150)
    check("the Functions breadcrumb goes back", pg.locator("#fn_list").is_visible() and focused(pg) == "fn_row_translate")

    pg.locator("#fn_row_speech").click()
    pg.wait_for_timeout(150)
    pg.screenshot(path=str(out / "functions-speech.png"))
    opts = pg.evaluate("[...document.getElementById('fn_engine_speech').options].filter(o => !o.disabled && o.value).map(o => o.value)")
    cur = pg.evaluate("document.getElementById('fn_engine_speech').value")
    other = next((o for o in opts if o != cur), None)
    check("Speech to text has another engine to pick in the mock", other is not None)
    if other:
        pg.select_option("#fn_engine_speech", other)
        pg.wait_for_timeout(400)
        label = pg.evaluate("document.getElementById('fn_engine_speech').selectedOptions[0].textContent").strip()
        check("a pick shows Saved", pg.locator("#fn_msg_speech").inner_text().strip() == "Saved")
        check("focus stays on the dropdown after a pick", focused(pg) == "fn_engine_speech")
        pg.keyboard.press("Escape")
        pg.wait_for_timeout(150)
        check("a pick updates the row", pg.locator("#fn_value_speech").inner_text().strip() == label, label)
        check("focus on the row after pick + Esc", focused(pg) == "fn_row_speech")

    # A pick that asks consent first (stubbed: the backend asks once): after OK
    # the pane is still there with "Saved"; Esc then returns to the row.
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
    check("consent dialog asks", pg.locator("#or_cleanup_consent_dlg").is_visible())
    pg.keyboard.press("Escape")  # the dialog takes Esc: cancel, the pane stays
    pg.wait_for_timeout(300)
    check("Esc on the dialog cancels it, pane stays", pane_open(pg, "cleanup") and not pg.locator("#or_cleanup_consent_dlg").is_visible())
    pg.select_option("#fn_engine_cleanup", next(o for o in opts if o != cur))
    pg.wait_for_timeout(300)
    pg.locator("#or_cleanup_consent_ok").click()
    pg.wait_for_timeout(500)
    msg = pg.locator("#fn_msg_cleanup").inner_text().strip()
    check("after consent the pane shows Saved", pane_open(pg, "cleanup") and msg == "Saved", msg)
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(150)
    check("focus on the row after consent + Esc", focused(pg) == "fn_row_cleanup")

    # Leaving the page on a pane and coming back shows the list.
    pg.locator("#fn_row_summaries").click()
    pg.evaluate("window.__goPage('settings-engines')")
    pg.evaluate("window.__goPage('settings-functions')")
    pg.wait_for_timeout(200)
    check("back on Functions: the list", pg.locator("#fn_list").is_visible() and not pg.locator("#fn_pane_summaries").is_visible())
    b.close()

check("no page errors", not errors, "; ".join(errors))
sys.exit(1 if fails else 0)
