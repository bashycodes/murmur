"""Headless check of Settings -> Engines against mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_engines.py [port] [shots dir]
Each card's status badge: Not set up (own AI server, OpenRouter on a fresh
mock), Not tested after a save, Connected after a good Test, Error after a
failed one (a certificate failure, whose text names the host and never
OpenRouter for another endpoint), the Murmur server's page and sidebar row
following its newest contact (D254), and this PC's models. The old Murmur server page
links to Engines. Writes engines-*.png to the shots dir (default
shots/, gitignored).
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


def open_page(b, query="server=1"):
    pg = b.new_page(viewport={"width": 1040, "height": 900})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html?{query}")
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


def cleanup_on_server(pg):
    """AI cleanup on the server too: its model is on the sidebar's second row, on Functions and in Data and privacy."""
    pg.evaluate("""() => { const s = document.querySelector("[data-function='cleanup']"); s.value = "server"; s.dispatchEvent(new Event("change")); }""")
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
    # D254: one contact at a time in (a dictation, a Test), and the badge, the result box, the models and the sidebar all follow it.
    cleanup_on_server(pg)

    def seen():
        return {
            "badge": badge(pg, "server"),
            "box": pg.locator("#dev_test_text").inner_text() if pg.locator("#dev_test").is_visible() else "",
            "model": pg.locator("#srv_speech").inner_text() if in_use.is_visible() else "",
            "side": pg.locator("#eng_stt").inner_text(),
            "dot": pg.locator("#eng_stt_dot").get_attribute("style"),
            "ai": pg.locator("#eng_ai").inner_text(),
            "ai_dot": pg.locator("#eng_ai_dot").get_attribute("style"),
            "fn": pg.locator("#fn_now_cleanup").text_content(),
            "leaves": pg.locator("#leave_rows").text_content(),
        }

    def contact(h):
        pg.evaluate("h => window.__contact(h)", h)
        pg.wait_for_timeout(100)

    def test(answer=None):
        pg.evaluate("a => { window.__testAnswer = a; }", answer)
        pg.click("#dev_test_conn")
        pg.wait_for_timeout(300)

    AI = "qwen2.5"

    def is_down(name):
        s = seen()
        check(f"{name}: cleanup", not any(AI in s[k] for k in ("ai", "fn", "leaves")) and "Murmur server" in s["fn"] and "destructive" in s["ai_dot"], str(s))
        check(name, s["badge"] == "Error" and "Connected." not in s["box"] and "Dictation" not in s["box"] and not s["model"] and "Parakeet" not in s["side"] and "destructive" in s["dot"], str(s))

    def is_up(name, model="Parakeet unified"):
        s = seen()
        check(f"{name}: cleanup", all(AI in s[k] for k in ("ai", "fn", "leaves")) and "success" in s["ai_dot"], str(s))
        check(name, s["badge"] == "Connected" and "Connected." in s["box"] and model in s["model"] and model in s["side"] and "success" in s["dot"], str(s))

    down = {"ok": False, "error": "connect_failed", "message": "refused"}
    pg.click("#dev_save")
    pg.wait_for_timeout(200)
    contact(down)
    is_down("server: a dictation that fails shows everywhere")
    contact({"ok": True})
    is_up("server: one that works brings all back")
    contact({"ok": True, "models": {"speech": {"id": "other"}}})
    is_up("server: another model without a failure in between", "other")
    test()
    is_up("server: a good Test")
    contact(down)
    is_down("server: a failure after it")
    test()
    is_up("server: a good Test again")
    # "Test a dictation": its own result, until anything newer is known.
    session = lambda ok: stub(pg, "dev_test_session", {"status": "EMPTY" if ok else "ERROR", "empty_reason": "no_speech" if ok else None, "error": None if ok else "the server is busy", "engine": "remote", "fallback": None if ok else "busy", "total_ms": 5})
    session(False)
    pg.click("#srv_test_dictation")
    pg.wait_for_timeout(200)
    s = seen()
    check("server: a busy dictation test says so, the server is still up", "Dictation failed." in s["box"] and s["badge"] == "Connected", str(s))
    contact({"ok": True})
    is_up("server: it clears once a dictation works")
    pg.click("#srv_test_dictation")
    pg.wait_for_timeout(200)
    pg.evaluate("window.__goPage('settings-engines')")
    sub(pg, "settings-server")
    is_up("server: and when the page is opened again")

    # Unsaved edits: the badge still follows the saved server.
    pg.evaluate("""() => { const s = document.getElementById("dev_connect_timeout_ms"); s.value = "5000"; s.dispatchEvent(new Event("change")); }""")
    test(down)
    is_down("server: a failed Test with another timeout is about the saved server")
    contact({"ok": True})
    is_up("server: and clears when a dictation works")
    pg.fill("#dev_host", "otherbox")
    s = seen()
    check("server: edited: the badge is the saved server's, the box says nothing", s["badge"] == "Saved settings: connected" and not s["box"] and not s["model"], str(s))
    contact(down)
    check("server: edited: its badge turns to Error", badge(pg, "server") == "Error", str(seen()))
    contact({"ok": True})
    check("server: edited: and back", badge(pg, "server") == "Saved settings: connected", str(seen()))

    # A Test of the unsaved address is its own.
    test({"ok": True, "asr_model": "<b>whisper</b>", "llm": True, "models": {"cleanup": {"id": "gemma"}}})
    s = seen()
    check("server: a Test of the new address names its models, escaped", s["model"] == "<b>whisper</b>" and pg.locator("#srv_cleanup").inner_text() == "gemma" and "otherbox:7313: Connected." in s["box"], str(s))
    check("server: not the saved one's", s["badge"] == "Saved settings: connected" and "whisper" not in s["side"], str(s))
    test({"ok": False, "error": "cert_untrusted", "message": "otherbox's certificate has expired"})
    s = seen()
    check("server: its failure too", "certificate" in s["box"] and "otherbox:7313: Not connected." in s["box"] and s["badge"] == "Saved settings: connected" and "Parakeet" in s["side"], str(s))
    pg.fill("#dev_host", "100.64.0.10")
    is_up("server: typed back, the saved server's again")
    test({"ok": True, "llm": True, "models": {"cleanup": {"id": "gemma"}}})
    check("server: only an AI model named", in_use.is_visible() and not pg.locator("#srv_speech_row").is_visible(), in_use.inner_text())
    pg.close()

    # The router is still loading: a Test says so.
    pg = open_page(b, "server=1&router=0")
    sub(pg, "settings-server")
    pg.click("#dev_test_conn")
    pg.wait_for_timeout(300)
    box = pg.locator("#dev_test_text").text_content()
    check("server: a Test before the router is loaded says so", pg.locator("#dev_test").is_visible() and "router not ready" in box, box)
    pg.close()

    # Murmur server: the saved settings fail their Test -> Error with the cause.
    pg = open_page(b)
    in_use = pg.locator("#srv_in_use")
    sub(pg, "settings-server")
    cleanup_on_server(pg)
    test({"ok": False, "error": "cert_untrusted", "message": "100.64.0.10's certificate has expired"})
    is_down("server: a failed Test")
    check("server: error names the cause", "certificate" in seen()["box"], str(seen()))
    shot(pg, "server-error", "server")

    # Edited and saved while a Test runs: its late answer is not shown as the new settings'.
    pg.evaluate("""() => { const inv = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = (c, a) =>
        c === "dev_test_connection" ? new Promise((ok) => (window.__answerTest = () => ok({ ok: true, asr_model: "old-key", checked_at_ms: Date.now() }))) : inv(c, a); }""")
    pg.fill("#dev_token", "a-key-0123456789")
    pg.wait_for_timeout(250)
    pg.click("#dev_test_conn")
    pg.fill("#dev_token", "another-key-0123456789")
    pg.wait_for_timeout(250)
    pg.click("#dev_save")
    pg.wait_for_timeout(200)
    pg.evaluate("window.__answerTest()")
    pg.wait_for_timeout(100)
    check("server: a Test from before a save is dropped", "old-key" not in seen()["model"], str(seen()))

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
