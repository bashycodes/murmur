"""Headless walk through "Set up with my organization" (D222) against
mock-tauri.js.

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_org_setup.py [port] [folder for the pictures] [light|dark]
Counts what a new user types and clicks from the first screen to the ready
app: 2 fields, 4 clicks (the last but one is the yes to the download's size, or
to the folder the speech model is in). Then every failure line and its button, the
questions before an unencrypted public address, a retry that goes on from the
failed step, Stop, a server with no setup, the OpenRouter yes, and on a PC
that is already set up: the question before anything changes, and Reset. Also
where the focus goes and what a screen reader hears. Writes org-*.png, light
and dark.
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


LOCAL_AI = re.search(r'"(The AI server\'s address only works[^"]+)"', (HERE.parents[3] / "crates/murmur-remote/src/org_connect.rs").read_text()).group(1)
AI = "http://ai.example.com:4000/v1"

CONNECT = {
    "connect_failed": ("CONNECT_FAILED", "Try again"),
    "cert_untrusted": ("CERT_UNTRUSTED", "Try again"),
    "cert_mismatch": ("CERT_MISMATCH", "Try again"),
    "plaintext": ("PLAINTEXT", "Try again"),
    "unsupported": ("UNSUPPORTED", "Try again"),
    "bad_request": ("BAD_REQUEST", "Try again"),
    "unauthorized": ("UNAUTHORIZED", "Try again"),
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


def focused(pg):
    return pg.evaluate("document.activeElement.id || document.activeElement.getAttribute('aria-label') || document.activeElement.textContent")


ANYWAY = "#ob_org_anyway"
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
    pg.evaluate("window.__orgMs = 250; window.__orgBytes = 765e6")
    who.click(NEXT)
    pg.wait_for_timeout(100)
    shot("03-connecting")
    settled(pg, "Download")
    check("the download's size is asked about", status(pg) == "Download 765 MB of speech models from your Murmur server?", status(pg))
    check("nothing is downloaded before the yes", not pg.is_visible("#ob_org_dl"))
    shot("03-size")
    who.click(NEXT)
    pg.wait_for_function("document.querySelector('#ob_org_bar').getAttribute('aria-valuenow') > 30")
    check("Back is Stop while the model comes in", pg.inner_text(BACK) == "Stop")
    check("the key left the page", pg.input_value("#ob_org_key") == "")
    shot("04-model")
    settled(pg, "Finish")
    check("it says how to dictate", status(pg).startswith("Ready. Hold "), status(pg))
    check("it names the AI server", pg.inner_text("#ob_org_ai") == "AI server: ai.example.com")
    check("no note on an encrypted address", pg.inner_text("#ob_org_plain") == "")
    rows = pg.locator("[data-ob-org-step]")
    said = [(r.get_attribute("role"), r.inner_text().split("\n")[0]) for r in rows.all()]
    check("each step is announced", said == [("status", t) for t in ("Connection", "Settings", "Speech model")], str(said))
    shot("05-ready")
    who.click(NEXT)
    pg.wait_for_selector("#onboarding", state="hidden")
    check("the yes is to that size", [c["bytes"] for c in calls(pg, "org_install_model")] == [0, 765e6])
    check("2 fields, 4 clicks", (who.fields, who.clicks) == (2, 4), f"{who.fields}, {who.clicks}")
    saved = calls(pg, "set_prefs")[-1]["prefs"]
    kept = pg.evaluate("window.__mockState().prefs.languages")
    check("Finish saves setup as done", saved["onboarded"] is True)
    check("Finish keeps what the setup changed", kept == ["en", "he"], str(kept))
    check("nothing was agreed for the person", [c["again"] for c in calls(pg, "org_apply")] == [False])

    # 2. The model in a folder: shown first, opened on a click.
    fresh(pg)
    fail(pg, "org_install_model", "folder", r"\\files.example.com\models")
    who = to_form(pg)
    who.click(NEXT)
    settled(pg, "Open folder")
    check("the folder is named", r"\\files.example.com\models" in status(pg), status(pg))
    check("the folder isn't open yet", [c["folder"] for c in calls(pg, "org_install_model")] == [""])
    shot("06-folder")
    who.click(NEXT)
    settled(pg, "Finish")
    check("the yes is to the folder shown", calls(pg, "org_install_model")[-1]["folder"] == r"\\files.example.com\models")
    who.click(NEXT)
    check("2 fields, 4 clicks with a folder", (who.fields, who.clicks) == (2, 4), f"{who.fields}, {who.clicks}")

    # 3. Every failure line of the first step, and the way on.
    for code, (name, label) in CONNECT.items():
        fresh(pg)
        fail(pg, "org_connect", code, line(name))
        who = to_form(pg)
        if code == "plaintext":
            pg.fill("#ob_org_address", "http://murmur.example.com")
        who.click(NEXT)
        settled(pg, label)
        check(f"{code}: its line", status(pg) == line(name), status(pg))
        check(f"{code}: the key can be sent again", pg.input_value("#ob_org_key") == KEY)
        cert = code.startswith("cert_")
        check(f"{code}: fingerprint field", pg.is_visible("#ob_org_pin") == cert)
        check(f"{code}: Connect anyway", pg.is_visible(ANYWAY) == (code == "plaintext"))
        check(f"{code}: Cancel", pg.inner_text(BACK) == ("Cancel" if code == "plaintext" else "Back"))
        want = "ob_org_pin" if cert else "ob_org_address" if code == "plaintext" else label
        check(f"{code}: focus", focused(pg) == want, focused(pg))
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

    # Unencrypted: only "Connect anyway" is the yes, and for one address.
    fresh(pg)
    fail(pg, "org_connect", "plaintext", line("PLAINTEXT"))
    to_form(pg)
    pg.fill("#ob_org_address", "murmur.example.com")
    pg.click(NEXT)
    settled(pg, "Try again")
    pg.fill("#ob_org_address", "murmur2.example.com")
    check("another address is another question", button(pg) == "Connect" and not pg.is_visible(ANYWAY))
    pg.click(NEXT)
    settled(pg, "Try again")
    pg.click(NEXT)
    settled(pg, "Try again")
    pg.click(ANYWAY)
    settled(pg, "Finish")
    yes = [c["form"]["plain_ok"] for c in calls(pg, "org_connect")]
    check("only Connect anyway is the yes", yes == ["", "", "", "murmur2.example.com"], str(yes))

    # The AI server is public and unencrypted: its own question, with its
    # address, and its own yes.
    def sent():
        return [(c["form"]["plain_ok"], c["form"]["ai_plain_ok"]) for c in calls(pg, "org_connect")]

    fresh(pg)
    pg.evaluate("t => { window.__orgAiPlain = t; }", AI)
    to_form(pg).click(NEXT)
    settled(pg, "Try again")
    check("the AI server is named", AI in status(pg) and "key and text" in status(pg), status(pg))
    check("the AI server: Connect anyway or Cancel", pg.is_visible(ANYWAY) and pg.inner_text(BACK) == "Cancel")
    check("the focus isn't on the yes", focused(pg) == "Try again", focused(pg))
    shot("ai-unencrypted")
    pg.click(NEXT)
    settled(pg, "Try again")
    pg.click(ANYWAY)
    settled(pg, "Finish")
    check("only Connect anyway is the yes to the AI server", sent() == [("", ""), ("", ""), ("", AI)], str(sent()))

    # A very long address wraps.
    fresh(pg)
    pg.evaluate("t => { window.__orgAiPlain = t; }", "http://" + "a" * 60 + "." + "b" * 60 + ".example.com:4000/v1")
    to_form(pg).click(NEXT)
    settled(pg, "Try again")
    check("a long address stays on the page", pg.evaluate("(e => e.scrollWidth <= e.clientWidth)(document.querySelector('#ob_org_status'))"))

    # Cancel: nothing after the question runs, and the yes isn't kept.
    fresh(pg)
    pg.evaluate("t => { window.__orgAiPlain = t; }", AI)
    to_form(pg).click(NEXT)
    settled(pg, "Try again")
    pg.click(BACK)
    check("Cancel leaves the page", pg.is_visible('[data-ob-step="welcome"]') and not pg.is_visible(ANYWAY))
    check("Cancel runs nothing", len(sent()) == 1 and not calls(pg, "org_apply") and not calls(pg, "set_prefs"))
    to_form(pg).click(NEXT)
    settled(pg, "Try again")
    pg.click(ANYWAY)
    settled(pg, "Finish")
    check("after Cancel it asks again", sent() == [("", ""), ("", ""), ("", AI)], str(sent()))

    # Both servers: two questions, as the AI server's address comes second.
    fresh(pg)
    fail(pg, "org_connect", "plaintext", line("PLAINTEXT"))
    pg.evaluate("t => { window.__orgAiPlain = t; }", AI)
    to_form(pg)
    pg.fill("#ob_org_address", "http://murmur.example.com")
    pg.click(NEXT)
    settled(pg, "Try again")
    check("the server's question is first", status(pg) == line("PLAINTEXT"), status(pg))
    pg.click(ANYWAY)
    pg.wait_for_function("t => document.querySelector('#ob_org_status').textContent.includes(t)", arg=AI)
    settled(pg, "Try again")
    shot("both-unencrypted")
    pg.click(ANYWAY)
    settled(pg, "Finish")
    here = "http://murmur.example.com"
    check("each question has its own yes", sent() == [("", ""), (here, ""), (here, AI)], str(sent()))

    # Another key is another question.
    fresh(pg)
    pg.evaluate("t => { window.__orgAiPlain = t; }", AI)
    fail(pg, "org_apply", "connect_failed", line("CONNECT_FAILED"))
    to_form(pg).click(NEXT)
    settled(pg, "Try again")
    pg.click(ANYWAY)
    pg.wait_for_function("t => document.querySelector('#ob_org_status').textContent === t", arg=line("CONNECT_FAILED"))
    settled(pg, "Try again")
    pg.fill("#ob_org_key", KEY + "-2")
    pg.click(NEXT)
    settled(pg, "Try again")
    check("another key asks again", AI in status(pg) and sent()[-1] == ("", ""), str(sent()))

    # A LAN or VPN address just works, with the note; an AI server that can't
    # be used is said.
    fresh(pg)
    pg.evaluate("t => { window.__orgAi = t; }", LOCAL_AI)
    to_form(pg)
    pg.fill("#ob_org_address", "192.168.1.20")
    pg.focus("#ob_org_key")
    check("the note comes before anything is sent", pg.inner_text("#ob_org_plain") == "Unencrypted connection")
    pg.click(NEXT)
    settled(pg, "Finish")
    check("an AI server that isn't used is said", pg.inner_text("#ob_org_ai") == LOCAL_AI)
    shot("unencrypted")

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
    pg.evaluate("window.__orgMs = 100; window.__orgBytes = 765e6")
    pg.click(NEXT)
    settled(pg, "Download")
    pg.click(NEXT)
    pg.wait_for_function("document.querySelector('#ob_org_bar').getAttribute('aria-valuenow') > 20")
    pg.click(BACK)
    settled(pg, "Try again")
    check("Stop stops", status(pg) == "Stopped.", status(pg))
    shot("stopped")
    pg.evaluate("window.__orgBytes = 72e6")
    pg.click(NEXT)
    settled(pg, "Finish")
    check("what is left is no new question", [c["bytes"] for c in calls(pg, "org_install_model")] == [0, 765e6, 765e6])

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
    names = [b.get_attribute("aria-label") for b in pg.locator("#ob_org_ask button").all()]
    check("each Allow has its own name", names == ["Allow Speech to text on OpenRouter", "Allow AI cleanup on OpenRouter"], str(names))
    pg.click("#ob_org_ask button >> nth=0")
    pg.wait_for_function("document.querySelectorAll('#ob_org_ask button').length === 1")
    pg.wait_for_function("document.activeElement.textContent === 'Allow'")
    check("the focus is on the next one", focused(pg) == names[1], focused(pg))
    set_ = calls(pg, "dev_function_set")
    check("the yes answers the backend's question", [c["answered"][:14] for c in set_] == ["", "Accept sending"], str(set_))
    fresh(pg)
    pg.evaluate("window.__orgApplied = { notes: ['No speech model yet. Add one in Settings → Functions → Speech to text.'], model: false }")
    to_form(pg).click(NEXT)
    settled(pg, "Finish")
    shot("note")
    fresh(pg)
    note = "AI server test failed: cannot reach the server. Tell your admin."
    pg.evaluate("n => { window.__orgAiNote = n; }", note)
    to_form(pg).click(NEXT)
    settled(pg, "Finish")
    check("an AI server that doesn't answer is said", status(pg) == note, status(pg))
    shot("ai-server-note")
    fresh(pg)
    pg.evaluate("window.__orgApplied = { notes: ['No speech model yet. Add one in Settings → Functions → Speech to text.'], ask: ['cleanup'], model: false }")
    pg.evaluate("window.__TAURI__.core.invoke('dev_cloud_set_key', { key: 'sk-LEAKCHECK-or' })")
    to_form(pg).click(NEXT)
    settled(pg, "Finish")
    said = status(pg)
    check("a question hides no note", said.startswith("No speech model yet.") and "OpenRouter" in said, said)
    shot("openrouter-note")
    pg.click("#ob_org_ask button")
    pg.wait_for_function("document.querySelectorAll('#ob_org_ask button').length === 0")
    check("the note stays after the yes", status(pg).startswith("No speech model yet.") and "OpenRouter" not in status(pg), status(pg))
    fresh(pg)
    pg.evaluate("window.__orgNote = 'No speech model yet. Add one in Settings → Functions → Speech to text.'")
    to_form(pg).click(NEXT)
    settled(pg, "Finish")
    check("a model the setup dropped is not Ready", status(pg).startswith("No speech model yet."), status(pg))
    check("and not a step that is Done", not pg.is_visible("[data-ob-org-step] >> nth=2"))

    fresh(pg)
    apart = "Automatic can't tell Hebrew apart yet: pick the language in Settings → General."
    pg.evaluate("t => { window.__orgSaid = t; }", apart)
    to_form(pg).click(NEXT)
    settled(pg, "Finish")
    check("a note about models that are here", status(pg) == apart and pg.is_visible("[data-ob-org-step] >> nth=2"), status(pg))

    # A folder with one good model, on a PC that is set up: Back saves the settings.
    fresh(pg, "")
    pg.evaluate("window.__goPage('settings-server')")
    pg.click("#org_setup button")
    fail(pg, "org_install_model", "folder", r"\\files.example.com\models")
    pg.fill("#ob_org_address", ADDRESS)
    pg.fill("#ob_org_key", KEY)
    pg.click(NEXT)
    pg.click("#ob_org_dlg_ok")
    settled(pg, "Open folder")
    pg.evaluate("window.__orgGot = { model_path: 'C:\\\\new\\\\ggml-new.bin' }")
    fail(pg, "org_install_model", "", "The speech model isn't installed: the Hebrew one is damaged")
    pg.click(NEXT)
    settled(pg, "Try again")
    pg.click(BACK)
    pg.wait_for_timeout(200)
    kept = pg.evaluate("window.__TAURI__.core.invoke('get_prefs').then(p => p.model_path)")
    check("Back keeps the model that came before the failure", kept == r"C:\new\ggml-new.bin", str(kept))

    # Setup run again, and the connection fails: nothing was saved, so Back goes
    # to the first screen. When that can't be undone, Back closes setup: its
    # last page would say "Nothing changes" (D249).
    left = "the disk is full. Not everything could be put back. Try again."
    for code, text, first in (("", "the disk is full", True), ("half_saved", left, False)):
        fresh(pg, "")
        pg.evaluate("document.querySelector('[data-run-setup=\"\"]').click()")
        pg.wait_for_selector('[data-ob="org"]')
        fail(pg, "org_connect", code, text)
        who = to_form(pg)
        who.click(NEXT)
        pg.wait_for_selector("#ob_org_dlg[open]")
        pg.click("#ob_org_dlg_ok")
        settled(pg, "Try again")
        check(f"{code or 'nothing saved'}: the line", status(pg) == text, status(pg))
        if not first:
            shot("half-saved")
        pg.click(BACK)
        pg.wait_for_timeout(200)
        check(f"{code or 'nothing saved'}: Back", pg.is_visible('[data-ob="org"]') == first and pg.is_visible("#onboarding") == first)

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
    says = pg.inner_text("#ob_org_dlg")
    check("the question names what goes", all(w in says for w in ("summary prompt", "speech model", "Murmur key", "AI server key", "Admin keys stay")), says)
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
    check("Reset keeps the keys", not pg.is_visible("#ob_org_dlg_keys"))
    shot("settings-reset-ask")
    check("Reset asks before anything runs", len(calls(pg, "org_connect")) == 1)
    pg.click("#ob_org_dlg_ok")
    settled(pg, "Finish")
    check("Reset types nothing", calls(pg, "org_connect")[-1]["form"]["key"] == "")
    check("Reset applies again", [c["again"] for c in calls(pg, "org_apply")] == [True, True])
    pg.click(NEXT)

    # The yes was to what stood in the fields then: a key or an address typed
    # after it asks again, before anything is sent.
    def asked():
        pg.wait_for_timeout(100)
        return pg.is_visible("#ob_org_dlg[open]")

    def yes(then):
        if asked():
            pg.click("#ob_org_dlg_ok")
        settled(pg, then)

    fail(pg, "org_connect", "unauthorized", line("UNAUTHORIZED"))
    pg.evaluate("window.__goPage('settings-server')")
    pg.click("#org_reset button")
    yes("Try again")
    sent = len(calls(pg, "org_connect"))
    pg.click(NEXT)
    check("the same again is no new question", not asked() and len(calls(pg, "org_connect")) == sent + 1)
    settled(pg, "Try again")
    pg.fill("#ob_org_key", KEY)
    pg.click(NEXT)
    check("a key typed after the yes asks, and names the saved key", asked() and pg.is_visible("#ob_org_dlg_keys"))
    yes("Try again")
    pg.fill("#ob_org_address", "https://murmur2.example.com")
    pg.click(NEXT)
    check("so does another address", asked() and pg.is_visible("#ob_org_dlg_keys"))
    check("only what was agreed to was sent", len(calls(pg, "org_connect")) == sent + 2, str(len(calls(pg, "org_connect")) - sent))
    # The page empties the key field itself once the key is used.
    fail(pg, "org_apply", "connect_failed", line("CONNECT_FAILED"))
    yes("Try again")
    fail(pg, None, "", "")
    check("the used key left the field", pg.input_value("#ob_org_key") == "")
    pg.click(NEXT)
    check("which is no new question", not asked())
    settled(pg, "Finish")
    check("and the yes still counts", calls(pg, "org_apply")[-1]["again"] is True)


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
