"""Headless check of Settings -> Engines and Functions (D194) against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_functions_list.py [port] [shots dir]
The nav has one "Engines & functions" group (no Models, Murmur server,
Users & keys or AI provider items). Each list has one row per engine or
function with its status; a row (click or Enter) opens its sub-page titled
with a breadcrumb; the breadcrumb and Esc go back with focus on the row and
Settings stays open; the nav keeps the list's item marked; each sub-page
holds its controls (credentials on the engine's page, the engine dropdown
and the old Speech to text / AI cleanup pages on the function's page); a
pick updates the row and a consent question keeps the page with "Saved".
Writes settings-*.png to the shots dir (default shots/, gitignored).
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
    return pg.evaluate("document.activeElement.id || document.activeElement.dataset.go || ''")


def on(pg, page):
    return pg.locator(f"#page_{page}").is_visible()


def marked(pg):
    return pg.evaluate("document.querySelector('#settings_nav [aria-current=page]')?.dataset.page")


def suggestions(pg, q):
    """What Settings search offers for `q` (each option's label and page)."""
    pg.fill("#settings_search", q)
    pg.wait_for_timeout(200)
    got = pg.eval_on_selector_all("#settings_search_list li", "ls => ls.map(l => l.innerText.replace(/\\s+/g, ' '))")
    pg.fill("#settings_search", "")
    return got


def saved(pg, f):
    """The engine row's check, "Saved" for screen readers, and no error (W17)."""
    row = pg.locator(f"#fn_engine_{f}").evaluate("e => !!e.closest('.fl-row')?.classList.contains('is-saved')")
    return row and "Saved" in pg.locator("body > .lw-sr[role=status]").all_inner_texts() and pg.locator(f"#fn_msg_{f}").inner_text().strip() == ""


def go(pg, page):
    pg.evaluate(f"window.__goPage('{page}')")
    pg.wait_for_timeout(250)


with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1040, "height": 900})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1")
    pg.wait_for_timeout(600)
    go(pg, "settings-engines")

    nav = pg.locator("#settings_nav").inner_text()
    check("nav: one Engines & functions group", "engines & functions" in nav.lower() and "models" not in nav.lower(), nav)
    for gone in ["settings-speech", "settings-cleanup", "settings-server", "settings-keys", "settings-openrouter"]:
        check(f"nav: no {gone} item", pg.locator(f"#settings_nav [data-page={gone}]").count() == 0)
    pg.screenshot(path=str(out / "settings-engines.png"))
    pg.locator("#settings_nav").screenshot(path=str(out / "settings-nav.png"))

    # Engines: rows, statuses, sub-pages (D200: no switch between the cloud engines).
    check("no Cloud provider switch on Engines", pg.locator("#cloud_provider_seg").count() == 0)
    for e in ["server", "own_ai", "openrouter"]:
        check(f"engine row {e} shows a status", pg.locator(f"#engine_row_{e}").is_visible() and pg.locator(f"#engine_badge_{e}").inner_text().strip() != "")
    for row, page, ids in [
        ("server", "settings-server", ["dev_host", "dev_token", "dev_tls_pin_sha256", "dev_test_conn", "dev_save"]),
        ("own_ai", "settings-own-ai", ["cu_base_url", "cu_test"]),
        ("openrouter", "settings-openrouter", ["or_key", "or_budget", "or_zdr"]),
    ]:
        pg.locator(f"#engine_row_{row}").focus()
        pg.keyboard.press("Enter")
        pg.wait_for_timeout(250)
        check(f"Enter opens {page}", on(pg, page) and marked(pg) == "settings-engines", marked(pg))
        crumbs = pg.locator(f"#page_{page} h2").inner_text()
        check(f"{page}: breadcrumb", crumbs.startswith("Engines"), crumbs)
        check(f"{page}: its controls", all(pg.locator(f"#page_{page} #{i}").count() == 1 for i in ids))
        if page == "settings-server":
            pg.screenshot(path=str(out / "settings-engines-server.png"))
        if page == "settings-openrouter":
            pg.screenshot(path=str(out / "settings-engines-openrouter.png"))
        pg.keyboard.press("Escape")
        pg.wait_for_timeout(250)
        check(f"Esc from {page}: back on Engines, focus on its row", on(pg, "settings-engines") and focused(pg) == f"engine_row_{row}", focused(pg))
        check("Settings stays open", pg.locator("#settings").is_visible())

    # Users & keys (an admin key: the default mock): two levels down; the breadcrumb goes straight to Engines.
    main = pg
    pg = b.new_page(viewport={"width": 1040, "height": 900})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html")
    pg.wait_for_timeout(600)
    go(pg, "settings-server")
    got = suggestions(pg, "Admin")
    check("search: Users & keys with an admin key", any("Users & keys" in g for g in got), got)
    pg.wait_for_selector("#srv_keys button[data-go='settings-keys']", state="visible", timeout=5000)
    pg.click("#srv_keys button[data-go='settings-keys']")
    pg.wait_for_timeout(300)
    check("Users & keys: Engines › Murmur server › Users & keys", "Murmur server" in pg.locator("#page_settings-keys h2").inner_text() and marked(pg) == "settings-engines")
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(250)
    check("Esc from Users & keys: Murmur server", on(pg, "settings-server"))
    pg.locator("#page_settings-server .lw-crumb").click()
    pg.wait_for_timeout(250)
    check("breadcrumb Engines: back, focus on the Murmur server row", on(pg, "settings-engines") and focused(pg) == "engine_row_server", focused(pg))
    pg.close()
    # Search skips a sub-page whose row or link is hidden: Users & keys
    # without an admin key (D39).
    pg = b.new_page(viewport={"width": 1040, "height": 900})
    pg.goto(f"http://127.0.0.1:{port}/settings.html?admin=0")
    pg.wait_for_timeout(600)
    go(pg, "settings-server")
    got = suggestions(pg, "Admin")
    check("search: nothing from Users & keys without an admin key", not any("Users & keys" in g or "Keys for people" in g for g in got), got)
    pg.close()
    pg = main

    # Functions.
    go(pg, "settings-functions")
    rows = ["speech", "cleanup", "commands", "translate", "read_aloud", "summaries"]
    for f in rows:
        v = pg.locator(f"#fn_value_{f}").inner_text().strip()
        check(f"row {f} shows its engine", pg.locator(f"#fn_row_{f}").is_visible() and v != "", v)
    pg.screenshot(path=str(out / "settings-functions.png"))

    pg.locator("#fn_row_read_aloud").focus()
    pg.keyboard.press("Enter")
    pg.wait_for_timeout(250)
    check("Enter opens Functions › Read aloud", on(pg, "settings-fn-read-aloud") and marked(pg) == "settings-functions")
    check("focus on the sub-page's heading", pg.evaluate("document.activeElement.tagName") == "H2")
    check("its voice option", pg.locator("#read_aloud_voice").is_visible() or pg.locator("#read_aloud_server_model").is_visible())
    pg.screenshot(path=str(out / "settings-functions-read-aloud.png"))
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(250)
    check("Esc: list, focus on the row, Settings open", on(pg, "settings-functions") and focused(pg) == "fn_row_read_aloud" and pg.locator("#settings").is_visible(), focused(pg))

    pg.locator("#fn_row_speech").click()
    pg.wait_for_timeout(250)
    check("Speech to text: engine and the old page's controls", on(pg, "settings-speech") and all(pg.locator(f"#page_settings-speech #{i}").count() == 1 for i in ["fn_engine_speech", "asr_engine", "or_stt_path", "model_path", "dev_warnings"]))
    pg.screenshot(path=str(out / "settings-functions-speech.png"))
    opts = pg.evaluate("[...document.getElementById('fn_engine_speech').options].filter(o => !o.disabled && o.value).map(o => o.value)")
    cur = pg.evaluate("document.getElementById('fn_engine_speech').value")
    other = next((o for o in opts if o != cur), None)
    check("Speech to text has another engine to pick in the mock", other is not None)
    if other:
        pg.focus("#fn_engine_speech")
        pg.select_option("#fn_engine_speech", other)
        pg.wait_for_timeout(400)
        label = pg.evaluate("document.getElementById('fn_engine_speech').selectedOptions[0].textContent").strip()
        check("a pick shows Saved", saved(pg, "speech"))
        check("focus stays on the dropdown after a pick", focused(pg) == "fn_engine_speech", focused(pg))
        pg.keyboard.press("Escape")
        pg.wait_for_timeout(250)
        check("a pick updates the row", pg.locator("#fn_value_speech").inner_text().strip() == label, label)
        check("focus on the row after pick + Esc", focused(pg) == "fn_row_speech")

    pg.locator("#fn_row_cleanup").click()
    pg.wait_for_timeout(250)
    check("AI cleanup: engine and the old page's controls", on(pg, "settings-cleanup") and all(pg.locator(f"#page_settings-cleanup #{i}").count() == 1 for i in ["fn_engine_cleanup", "level_seg", "llm_timeout_ms", "or_cleanup_sort", "llm_model_path"]))
    pg.screenshot(path=str(out / "settings-functions-cleanup.png"))

    # A pick that asks consent first (stubbed: the backend asks once): after OK
    # the page shows "Saved"; Esc then returns to the row.
    pg.evaluate("""() => {
        const inv = window.__TAURI__.core.invoke;
        const q = "Accept sending text to OpenRouter first.";
        window.__TAURI__.core.invoke = async (cmd, a) => {
            if (cmd === "dev_function_set" && a.answered !== q) throw q;
            return inv(cmd, a);
        };
    }""")
    opts = pg.evaluate("[...document.getElementById('fn_engine_cleanup').options].filter(o => !o.disabled && o.value).map(o => o.value)")
    cur = pg.evaluate("document.getElementById('fn_engine_cleanup').value")
    pg.select_option("#fn_engine_cleanup", next(o for o in opts if o != cur))
    pg.wait_for_timeout(300)
    check("consent dialog asks", pg.locator("#or_cleanup_consent_dlg").is_visible())
    pg.keyboard.press("Escape")
    pg.wait_for_timeout(300)
    check("Esc on the dialog cancels it, the page stays", on(pg, "settings-cleanup") and not pg.locator("#or_cleanup_consent_dlg").is_visible())
    pg.select_option("#fn_engine_cleanup", next(o for o in opts if o != cur))
    pg.wait_for_timeout(300)
    pg.locator("#or_cleanup_consent_ok").click()
    pg.wait_for_timeout(500)
    msg = pg.locator("#fn_msg_cleanup").inner_text().strip()
    check("after consent the page shows Saved", on(pg, "settings-cleanup") and saved(pg, "cleanup"), msg)
    pg.locator("#page_settings-cleanup .lw-crumb").click()
    pg.wait_for_timeout(250)
    check("breadcrumb Functions: focus on the row", on(pg, "settings-functions") and focused(pg) == "fn_row_cleanup", focused(pg))
    b.close()

check("no page errors", not errors, "; ".join(errors))
sys.exit(1 if fails else 0)
