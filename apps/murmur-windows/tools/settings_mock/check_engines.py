"""Headless check of Settings -> Engines against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_engines.py [port] [shots dir]
Each card's status badge: Not set up (own AI server, OpenRouter on a fresh
mock), Not tested after a save, Connected after a good Test, Error after a
failed one (a certificate failure, whose text names the host and never
OpenRouter for another endpoint), a Test of unsaved server edits that
says "Test failed" and keeps the saved result, and this PC's models. The old Murmur server page
links to Engines. Writes engines-*.png to the shots dir (default
shots/, gitignored).
"""
import pathlib
import sys
import time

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


def badge(pg, eid):
    return pg.locator(f"#engine_badge_{eid}").inner_text().strip()


def stub(pg, cmd, value):
    """The next calls of `cmd` answer `value` (a JS value; a string starting with 'throw:' throws)."""
    pg.evaluate(
        """([c, v]) => {
            const inv = window.__TAURI__.core.invoke;
            window.__TAURI__.core.invoke = async (cmd, a) => {
                if (cmd !== c) return inv(cmd, a);
                if (typeof v === "string" && v.startsWith("throw:")) throw v.slice(6);
                return structuredClone(v);
            };
        }""",
        [cmd, value],
    )


def open_page(b):
    pg = b.new_page(viewport={"width": 1040, "height": 900})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html?server=1")
    pg.wait_for_timeout(600)
    pg.evaluate("window.__goPage('settings-engines')")
    pg.wait_for_timeout(200)
    return pg


def shot(pg, name, eid):
    """The engine's page (its badge is on its Engines row, D194)."""
    pg.screenshot(path=str(out / f"engines-{name}.png"))


def sub(pg, page):
    """Open an engine's page under Engines (D194)."""
    pg.evaluate(f"window.__goPage('{page}')")
    pg.wait_for_timeout(200)


CERT_OR = "openrouter.ai's certificate isn't trusted by this device: install the CA certificate that issued it"
CERT_OWN = "10.0.0.5's certificate has expired"

with sync_playwright() as p:
    b = p.chromium.launch()
    pg = open_page(b)

    # Fresh: the server answers (?server=1), nothing else is set up.
    check("server: connected from its health", badge(pg, "server") == "Connected", badge(pg, "server"))
    check("own AI server: not set up", badge(pg, "own_ai") == "Not set up", badge(pg, "own_ai"))
    check("OpenRouter: not set up", badge(pg, "openrouter") == "Not set up", badge(pg, "openrouter"))
    check("this PC: speech model has a status", badge(pg, "device_speech") in ("Installed", "Loaded", "Loading"), badge(pg, "device_speech"))
    check("this PC: AI model error shown", badge(pg, "device_ai") == "Error", badge(pg, "device_ai"))
    check("badges are live regions", pg.locator("#engine_badge_server").get_attribute("aria-live") == "polite")
    check("badge is not inside the heading", pg.locator("[role=heading] #engine_badge_server").count() == 0)
    pg.screenshot(path=str(out / "engines-fresh.png"))

    # OpenRouter: save -> Not tested; Test -> Connected; a certificate failure -> Error, named.
    sub(pg, "settings-openrouter")
    pg.fill("#or_key", "sk-or-v1-example")
    pg.click("#or_key_save")
    pg.wait_for_timeout(200)
    check("OpenRouter: saved key is not tested", badge(pg, "openrouter") == "Not tested", badge(pg, "openrouter"))
    pg.click("#or_key_check")
    pg.wait_for_timeout(200)
    check("OpenRouter: test connected", badge(pg, "openrouter") == "Connected", badge(pg, "openrouter"))
    shot(pg, "openrouter-connected", "openrouter")
    stub(pg, "dev_or_key_info", {"error": "cert_untrusted", "message": CERT_OR})
    pg.click("#or_key_check")
    pg.wait_for_timeout(200)
    status = pg.locator("#or_key_status").inner_text()
    check("OpenRouter: certificate error", badge(pg, "openrouter") == "Error", badge(pg, "openrouter"))
    check("OpenRouter: error names host and cause", "openrouter.ai" in status and "certificate" in status, status)
    shot(pg, "openrouter-error", "openrouter")

    # Own AI server: save an address -> Not tested; Test -> Connected; certificate -> Error, never "OpenRouter".
    sub(pg, "settings-own-ai")
    # With no model yet a saved address is tested at once, which picks one (D121).
    pg.fill("#cu_base_url", "http://10.0.0.6:4000")
    pg.locator("#cu_base_url").dispatch_event("change")
    pg.wait_for_timeout(300)
    check("own AI server: first address is tested when saved", badge(pg, "own_ai") == "Connected" and pg.input_value("#cu_model") != "", badge(pg, "own_ai"))
    pg.fill("#cu_base_url", "http://10.0.0.5:4000")
    pg.locator("#cu_base_url").dispatch_event("change")
    pg.wait_for_timeout(300)
    check("own AI server: saved address is not tested", badge(pg, "own_ai") == "Not tested", badge(pg, "own_ai"))
    pg.click("#cu_test")
    pg.wait_for_timeout(300)
    check("own AI server: test connected", badge(pg, "own_ai") == "Connected", badge(pg, "own_ai"))
    shot(pg, "own-ai-connected", "own_ai")
    stub(pg, "dev_or_custom_models", {"error": "cert_untrusted", "message": CERT_OWN})
    pg.click("#cu_test")
    pg.wait_for_timeout(300)
    text = pg.locator("#cu_test_out").inner_text()
    check("own AI server: certificate error", badge(pg, "own_ai") == "Error", badge(pg, "own_ai"))
    check("own AI server: error names its host, not OpenRouter", "10.0.0.5" in text and "OpenRouter" not in text, text)
    shot(pg, "own-ai-error", "own_ai")

    # Murmur server: the models it runs, when the page opens; hidden once the address is edited; from a Test of the new one, as text.
    in_use = pg.locator("#srv_in_use")
    sub(pg, "settings-server")
    check("server: model in use", pg.locator("#srv_speech").inner_text() == "Parakeet unified 0.6B (English) · Hebrew: Zipformer Hebrew", in_use.inner_text())
    check("server: no AI model line without one", not pg.locator("#srv_cleanup_row").is_visible())
    for scheme in ("light", "dark"):
        pg.emulate_media(color_scheme=scheme)
        pg.wait_for_timeout(400)  # the colours fade
        shot(pg, f"server-models-{scheme}", "server")
    pg.fill("#dev_host", "otherbox")
    check("server: no model for an edited address", not in_use.is_visible())
    pg.fill("#dev_host", "100.64.0.10")
    check("server: the edit undone brings it back", in_use.is_visible())
    pg.evaluate("""() => { const s = document.getElementById("dev_connect_timeout_ms"); s.value = "3000"; s.dispatchEvent(new Event("change")); }""")
    check("server: a timeout edit keeps it", in_use.is_visible())
    # The server dies: the route event of a dictation carries that failure (router State::server_failed).
    card = lambda: (pg.locator("#eng_stt").inner_text(), pg.locator("#eng_stt_dot").get_attribute("style"))
    box = lambda: pg.locator("#dev_test_text").inner_text()
    event = """async (o) => { const r = await window.__TAURI__.core.invoke("dev_route_status"); if (o.health) o.health = { ...(o.health.ok ? r.health : {}), ...o.health, checked_at_ms: Date.now() + (o.health.ago ?? 0) }; window.__emit("dev:route", { ...r, ...o }); }"""
    down = {"health": {"ok": False, "error": "connect_failed", "message": "refused"}}
    pg.click("#dev_save")
    pg.wait_for_timeout(200)
    pg.evaluate(event, down)
    pg.wait_for_timeout(50)
    check("server: no model once the server failed", not in_use.is_visible())
    check("server: its badge and result say so", badge(pg, "server") == "Error" and "Connected." not in box(), f"{badge(pg, 'server')} {box()}")
    check("sidebar: no model and a red dot once it failed", "Parakeet unified" not in card()[0] and "destructive" in card()[1], str(card()))
    # A dictation works again: everything recovers with no Test.
    pg.evaluate(event, {"health": {"ok": True}})
    pg.wait_for_timeout(50)
    check("server: a dictation that works brings all back", in_use.is_visible() and badge(pg, "server") == "Connected" and "Connected." in box(), box())
    check("sidebar: recovers too", "Parakeet unified" in card()[0] and "success" in card()[1], str(card()))
    test_ok = lambda h: pg.evaluate("""(h) => { const inv = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = async (c, a) => (c === "dev_test_connection" ? { ...h, checked_at_ms: Date.now() } : inv(c, a)); }""", h)
    test_ok({"ok": True, "asr_model": "whisper-new"})
    pg.click("#dev_test_conn")
    pg.wait_for_timeout(300)
    check("server: a good Test names it again", pg.locator("#srv_speech").inner_text() == "whisper-new", in_use.inner_text())
    # A Test's "Connected." goes too when a later dictation fails; an older failure doesn't hide a good Test.
    pg.evaluate(event, {"health": {**down["health"], "ago": -5000}, "circuit": {"open": True}})
    check("server: a failure before the good Test hides nothing", in_use.is_visible() and badge(pg, "server") == "Connected" and "Connected." in box(), box())
    pg.wait_for_timeout(20)
    pg.evaluate(event, down)
    check("server: a failure after it does", not in_use.is_visible() and badge(pg, "server") == "Error" and "Connected." not in box(), box())
    pg.click("#dev_test_conn")
    pg.wait_for_timeout(300)
    pg.evaluate(event, {"health": None})
    check("server: no health yet keeps the Test's answer", pg.locator("#srv_speech").inner_text() == "whisper-new", in_use.inner_text())
    test_ok({"ok": True, "llm": True, "models": {"cleanup": {"id": "gemma"}}})
    pg.click("#dev_test_conn")
    pg.wait_for_timeout(300)
    check("server: only an AI model named", in_use.is_visible() and not pg.locator("#srv_speech_row").is_visible(), in_use.inner_text())
    pg.fill("#dev_host", "otherbox")
    stub(pg, "dev_test_connection", {"ok": True, "asr_model": "<b>whisper</b>", "llm": True, "models": {"cleanup": {"id": "gemma"}}})
    pg.click("#dev_test_conn")
    pg.wait_for_timeout(300)
    check("server: an older server's model, escaped", pg.locator("#srv_speech").inner_text() == "<b>whisper</b>", in_use.inner_text())
    check("server: its AI model", pg.locator("#srv_cleanup").inner_text() == "gemma")

    # Murmur server: a failed Test of unsaved edits leaves the saved server's badge alone.
    stub(pg, "dev_test_connection", {"ok": False, "error": "cert_untrusted", "message": "mybox's certificate has expired"})
    sub(pg, "settings-server")
    pg.fill("#dev_host", "https://mybox")
    pg.wait_for_timeout(300)
    pg.click("#dev_test_conn")
    pg.wait_for_timeout(300)
    check("server: failed test of unsaved edits says so, not Error", badge(pg, "server") == "Test failed", badge(pg, "server"))
    pg.fill("#dev_host", "https://mybox2")
    check("server: the saved settings' result is kept", badge(pg, "server") == "Saved settings: connected", badge(pg, "server"))
    pg.close()

    # Murmur server: the saved settings fail their Test -> Error with the cause.
    pg = open_page(b)
    stub(pg, "dev_test_connection", {"ok": False, "error": "cert_untrusted", "message": "100.64.0.10's certificate has expired", "checked_at_ms": time.time() * 1000})
    sub(pg, "settings-server")
    pg.click("#dev_test_conn")
    pg.wait_for_timeout(300)
    result = pg.locator("#dev_test_text").inner_text()
    check("server: no model when unreachable", not pg.locator("#srv_in_use").is_visible())
    check("server: test error", badge(pg, "server") == "Error", badge(pg, "server"))
    check("server: error names the cause", "certificate" in result, result)
    shot(pg, "server-error", "server")

    # A failed start's event still holding an older good answer doesn't undo the failed Test.
    pg.evaluate("""async () => { const r = await window.__TAURI__.core.invoke("dev_route_status"); window.__emit("dev:route", r); }""")
    check("server: an older good answer doesn't undo a failed Test", badge(pg, "server") == "Error" and "certificate" in pg.locator("#dev_test_text").inner_text(), badge(pg, "server"))

    # Another key saved while a Test runs: the answer to the old one is dropped.
    pg.evaluate("""() => { const inv = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = (c, a) => {
        if (c === "dev_test_connection") return new Promise((ok) => (window.__answerTest = () => ok({ ok: true, asr_model: "old-key", checked_at_ms: Date.now() })));
        if (c === "dev_set") return inv(c, a).then((v) => ({ ...v, route: { ...v.route, health: null } }));
        return inv(c, a);
    }; }""")
    pg.click("#dev_test_conn")
    pg.fill("#dev_token", "another-key-0123456789")
    pg.wait_for_timeout(250)
    pg.click("#dev_save")
    pg.wait_for_timeout(200)
    pg.evaluate("window.__answerTest()")
    pg.wait_for_timeout(100)
    check("server: a Test from before a save is dropped", not pg.locator("#srv_in_use").is_visible() and badge(pg, "server") == "Not tested" and not pg.locator("#dev_test").is_visible(), badge(pg, "server"))

    # Its breadcrumb leads back to Engines.
    pg.evaluate("window.__goPage('settings-server')")
    pg.wait_for_timeout(200)
    link = pg.locator("#page_settings-server [data-go='settings-engines']")
    check("Murmur server links to Engines", link.is_visible())
    link.click()
    pg.wait_for_timeout(200)
    check("the link opens Engines", pg.locator("#page_settings-engines").is_visible())
    pg.close()
    b.close()

check("no page errors", not errors, "; ".join(errors[:3]))
if fails:
    print("FAILED: " + ", ".join(fails))
    sys.exit(1)
print("all ok")
