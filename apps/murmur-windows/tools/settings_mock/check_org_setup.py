"""Headless walk through "Set up with my organization" (D222) against
mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_org_setup.py [port] [folder for the pictures] [light|dark]
Counts what a new user types and clicks from the first screen to the ready
app: 2 fields, 3 clicks (4 when the speech model is in a folder, which is
shown before it is opened). Then every failure line and its one button, a
retry that goes on from the failed step, Stop, a server with no setup, the
OpenRouter yes, and on a PC that is already set up: the question before
anything changes, and Reset. Writes org-*.png, light and dark.
"""
import pathlib
import re
import sys

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "shots"
out.mkdir(exist_ok=True, parents=True)
themes = sys.argv[3:] or ["light", "dark"]
fails = []
ADDRESS = "https://murmur.example.com"
KEY = "sk-LEAKCHECK-synthetic"

# The backend's own lines, so the pictures can't show old ones.
SRC = (HERE.parents[3] / "crates/murmur-remote/src/org_connect.rs").read_text().split("pub fn line(")[1]


def line(code):
    return re.search(code + r'\b[^"]*=>[^"]*"([^"]+)"', SRC).group(1)


CONNECT = {
    "connect_failed": ("CONNECT_FAILED", "Try again"),
    "cert_untrusted": ("CERT_UNTRUSTED", "Try again"),
    "cert_mismatch": ("CERT_MISMATCH", "Try again"),
    "plaintext": ("PLAINTEXT", "Connect anyway"),
    "unsupported": ("UNSUPPORTED", "Try again"),
    "bad_request": ("BAD_REQUEST", "Try again"),
    "unauthorized": ("UNAUTHORIZED", "Try again"),
    "ai_server_error": ("AI_SERVER_ERROR", "Try again"),
    "sign_in_unavailable": ("SIGN_IN_UNAVAILABLE", "Try again"),
    "too_many": ("CODE_TOO_MANY", "Try again"),
    "internal": ("_", "Try again"),
}


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


def calls(pg, cmd):
    return pg.evaluate("c => window.__mockCalls.filter(x => x[0] === c).map(x => x[1])", cmd)


def button(pg):
    return pg.inner_text(NEXT)


def status(pg):
    return pg.inner_text("#ob_org_status")


NEXT = '[data-ob-step="org"] [data-ob="next"]'
BACK = '[data-ob-step="org"] [data-ob="back"]'


class Person:
    """Counts fields typed into and clicks."""

    def __init__(self, pg):
        self.pg, self.fields, self.clicks = pg, 0, 0

    def click(self, sel):
        self.pg.click(sel)
        self.clicks += 1

    def type(self, sel, text):
        self.pg.fill(sel, text)
        self.fields += 1


def fail(pg, cmd, code, text):
    pg.evaluate("([c, f]) => { window.__orgFail = c ? { [c]: f } : {}; }", [cmd, {"code": code, "text": text}])


def fresh(pg, query="?onboard=1"):
    pg.goto(f"http://127.0.0.1:{port}/settings.html{query}")
    pg.wait_for_selector("#onboarding:not([hidden])" if "onboard" in query else "#main")
    pg.wait_for_timeout(200)


def to_form(pg):
    who = Person(pg)
    who.click('[data-ob="org"]')
    who.type("#ob_org_address", ADDRESS)
    who.type("#ob_org_key", KEY)
    return who


def settled(pg, text):
    pg.wait_for_function("t => document.querySelector('[data-ob-step=\"org\"] [data-ob=\"next\"]').textContent === t", arg=text)


def walk(pg, theme):
    def shot(name):
        pg.wait_for_timeout(60)
        pg.screenshot(path=str(out / f"org-{name}-{theme}.png"))

    # 1. The whole flow, a model from the server's library.
    fresh(pg)
    shot("01-welcome")
    who = Person(pg)
    who.click('[data-ob="org"]')
    shot("02-form")
    who.type("#ob_org_address", ADDRESS)
    who.type("#ob_org_key", KEY)
    pg.evaluate("window.__orgMs = 250")
    who.click(NEXT)
    pg.wait_for_timeout(100)
    shot("03-connecting")
    pg.wait_for_function("document.querySelector('#ob_org_bar').getAttribute('aria-valuenow') > 30")
    check("Back is Stop while the model comes in", pg.inner_text(BACK) == "Stop")
    check("the key left the page", pg.input_value("#ob_org_key") == "")
    shot("04-model")
    settled(pg, "Finish")
    check("it says how to dictate", status(pg).startswith("Ready. Hold "), status(pg))
    shot("05-ready")
    who.click(NEXT)
    pg.wait_for_selector("#onboarding", state="hidden")
    check("2 fields, 3 clicks", (who.fields, who.clicks) == (2, 3), f"{who.fields}, {who.clicks}")
    saved = calls(pg, "set_prefs")[-1]["prefs"]
    check("Finish saves setup as done", saved["onboarded"] is True)
    check("Finish keeps what the setup changed", saved["languages"] == ["en", "he"], str(saved["languages"]))
    check("nothing was agreed for the person", [c["again"] for c in calls(pg, "org_apply")] == [False])

    # 2. The model in a folder: shown first, opened on a click.
    fresh(pg)
    fail(pg, "org_install_model", "folder", r"\\files.example.com\models")
    who = to_form(pg)
    who.click(NEXT)
    settled(pg, "Open folder")
    check("the folder is named", r"\\files.example.com\models" in status(pg), status(pg))
    check("the folder isn't open yet", [c["openFolder"] for c in calls(pg, "org_install_model")] == [False])
    shot("06-folder")
    who.click(NEXT)
    settled(pg, "Finish")
    who.click(NEXT)
    check("2 fields, 4 clicks with a folder", (who.fields, who.clicks) == (2, 4), f"{who.fields}, {who.clicks}")

    # 3. Every failure line of the first step, and the way on.
    for code, (name, label) in CONNECT.items():
        fresh(pg)
        fail(pg, "org_connect", code, line(name))
        to_form(pg).click(NEXT)
        settled(pg, label)
        check(f"{code}: its line", status(pg) == line(name), status(pg))
        check(f"{code}: the key can be sent again", pg.input_value("#ob_org_key") == KEY)
        check(f"{code}: fingerprint field", pg.is_visible("#ob_org_pin") == code.startswith("cert_"))
        shot(f"fail-{code}")
    fresh(pg)
    fail(pg, "org_connect", "throttled", "Too many tries. Try again in 40 s.")
    to_form(pg).click(NEXT)
    settled(pg, "Try again")
    shot("fail-throttled")
    fresh(pg)
    pg.click('[data-ob="org"]')
    pg.click(NEXT)
    settled(pg, "Try again")
    shot("fail-empty")

    # Unencrypted: the second click is the yes; a changed address asks again.
    fresh(pg)
    fail(pg, "org_connect", "plaintext", line("PLAINTEXT"))
    to_form(pg).click(NEXT)
    settled(pg, "Connect anyway")
    pg.fill("#ob_org_address", "http://murmur2.example.com")
    check("another address is another question", button(pg) == "Connect")
    pg.click(NEXT)
    settled(pg, "Connect anyway")
    fail(pg, None, "", "")
    pg.click(NEXT)
    settled(pg, "Finish")
    check("only the click after the line is the yes", [c["form"]["plain_ok"] for c in calls(pg, "org_connect")] == [False, False, True])

    # 4. A later step fails: a retry runs only that one.
    fresh(pg)
    fail(pg, "org_apply", "connect_failed", line("CONNECT_FAILED"))
    to_form(pg).click(NEXT)
    settled(pg, "Try again")
    shot("fail-settings")
    fail(pg, "org_install_model", "", "The speech model isn't installed: the disk is full")
    pg.click(NEXT)
    settled(pg, "Try again")
    pg.wait_for_function("document.querySelector('#ob_org_status').textContent.includes('disk')")
    shot("fail-model")
    fail(pg, None, "", "")
    pg.click(NEXT)
    settled(pg, "Finish")
    ran = [len(calls(pg, c)) for c in ("org_connect", "org_apply", "org_install_model")]
    check("a retry goes on from the failed step", ran == [1, 2, 2], str(ran))

    # Stop, then on.
    fresh(pg)
    to_form(pg)
    pg.evaluate("window.__orgMs = 100")
    pg.click(NEXT)
    pg.wait_for_function("document.querySelector('#ob_org_bar').getAttribute('aria-valuenow') > 20")
    pg.click(BACK)
    settled(pg, "Try again")
    check("Stop stops", status(pg) == "Stopped.", status(pg))
    shot("stopped")

    # 5. No organization setup: the normal steps, with the server saved.
    fresh(pg)
    fail(pg, "org_apply", "no_setup", line("AUTH_OFF"))
    to_form(pg).click(NEXT)
    settled(pg, "Continue")
    shot("no-setup")
    pg.click(NEXT)
    check("the general setup goes on", pg.is_visible('[data-ob-step="engine"]'))
    check("the saved server is in it", pg.input_value("#ob_host") == ADDRESS, pg.input_value("#ob_host"))

    # 6. OpenRouter waits for a yes; notes.
    fresh(pg)
    pg.evaluate("window.__orgApplied = { ask: ['speech', 'cleanup'], model: false }")
    pg.evaluate("window.__TAURI__.core.invoke('dev_cloud_set_key', { key: 'sk-LEAKCHECK-or' })")
    to_form(pg).click(NEXT)
    settled(pg, "Finish")
    check("nothing goes to OpenRouter by itself", calls(pg, "dev_function_set") == [])
    check("two functions wait", pg.locator("#ob_org_ask button").count() == 2)
    shot("openrouter")
    pg.click("#ob_org_ask button >> nth=0")
    pg.wait_for_function("document.querySelectorAll('#ob_org_ask button').length === 1")
    set_ = calls(pg, "dev_function_set")
    check("the yes answers the backend's question", [c["answered"][:14] for c in set_] == ["", "Accept sending"], str(set_))
    fresh(pg)
    pg.evaluate("window.__orgApplied = { notes: ['No speech model yet. Add one in Settings → Speech to text.'], model: false }")
    to_form(pg).click(NEXT)
    settled(pg, "Finish")
    shot("note")

    # 7. Already set up: from Settings, asks first; then Reset.
    fresh(pg, "")
    pg.evaluate("window.__goPage('settings-server')")
    pg.locator("#org_setup").scroll_into_view_if_needed()
    check("Settings offers it", pg.is_visible("#org_setup") and not pg.is_visible("#org_reset"))
    shot("settings-set-up")
    pg.click("#org_setup button")
    pg.fill("#ob_org_address", ADDRESS)
    pg.fill("#ob_org_key", KEY)
    pg.click(NEXT)
    pg.wait_for_selector("#ob_org_dlg[open]")
    shot("settings-ask")
    pg.click("#ob_org_dlg_cancel")
    check("Cancel changes nothing", calls(pg, "org_connect") == [])
    pg.click(NEXT)
    pg.click("#ob_org_dlg_ok")
    settled(pg, "Finish")
    pg.click(NEXT)
    check("the yes is passed on", [c["again"] for c in calls(pg, "org_apply")] == [True])
    pg.evaluate("window.__goPage('settings-server')")
    pg.locator("#org_reset").scroll_into_view_if_needed()
    check("Settings offers Reset now", pg.is_visible("#org_reset") and not pg.is_visible("#org_setup"))
    shot("settings-reset")
    pg.click("#org_reset button")
    pg.wait_for_selector("#ob_org_dlg[open]")
    shot("settings-reset-ask")
    check("Reset asks before anything runs", len(calls(pg, "org_connect")) == 1)
    pg.click("#ob_org_dlg_ok")
    settled(pg, "Finish")
    check("Reset types nothing", calls(pg, "org_connect")[-1]["form"]["key"] == "")
    check("Reset applies again", [c["again"] for c in calls(pg, "org_apply")] == [True, True])


with sync_playwright() as p:
    b = p.chromium.launch()
    for theme in themes:
        errors = []
        pg = b.new_page(viewport={"width": 1040, "height": 675}, color_scheme=theme)
        pg.set_default_timeout(30000)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        walk(pg, theme)
        check(f"no page errors ({theme})", not errors, str(errors))
        pg.close()
    b.close()
print("FAILED: " + ", ".join(fails) if fails else "all good")
sys.exit(bool(fails))
