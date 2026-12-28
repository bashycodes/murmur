"""Setup's speech step (step 2) keeps the engine speech is on (D252).

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_setup_engine.py [port] [shots dir]
Runs setup again with speech on each engine: Continue without a change writes
nothing and asks nothing. The AI server's card never asks for OpenRouter's key
or consent, and picking it puts speech on the AI server or says it isn't set up.
"""
import pathlib
import sys

from playwright.sync_api import TimeoutError as PlaywrightTimeout
from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else pathlib.Path(__file__).resolve().parent / "shots"
out.mkdir(parents=True, exist_ok=True)
fails = []
OWN = "?cloud=custom&stt=own"
# Commands that only read; anything else on Continue is a write.
READS = {"dev_get", "dev_or_get", "dev_functions_get", "dev_or_cleanup_status", "get_prefs"}


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


def ipc(pg, cmd, **args):
    return pg.evaluate("([c, a]) => window.__TAURI__.core.invoke(c, a)", [cmd, args])


def speech(pg):
    return next(t["engine"] for t in ipc(pg, "dev_functions_get") if t["function"] == "speech")


def state(pg):
    return {"speech": speech(pg), "dev": ipc(pg, "dev_get")["form"], "or": ipc(pg, "dev_or_get"), "prefs": ipc(pg, "get_prefs")}


def step(pg):
    return pg.eval_on_selector("#onboarding [data-ob-step]:not([hidden])", "e => e.dataset.obStep")


def press(pg, what):
    pg.click(f"#onboarding [data-ob-step]:not([hidden]) [data-ob={what}]")
    pg.wait_for_timeout(250)


def card(pg):
    return pg.eval_on_selector_all("[data-ob-engine][aria-checked=true]", "es => es.map(e => e.dataset.obEngine).join()")


def title(pg):
    return pg.text_content("[data-ob-engine=cloud] .lw-ob-card-title").strip()


def said(pg):
    return " ".join(pg.text_content(f"#{i}").strip() for i in ("ob_cloud_status", "ob_engine_hint")).strip()


def load(pg, query=""):
    pg.goto(f"http://127.0.0.1:{port}/settings.html{query}")
    pg.wait_for_timeout(500)


def reload(pg):
    """The page reads what a call here saved behind its back."""
    pg.evaluate("""async () => {
      const { views } = await import("/lib/views.js");
      const { invoke } = window.__TAURI__.core;
      views.setDev(await invoke("dev_get"));
      views.setOr(await invoke("dev_or_get"));
    }""")
    pg.wait_for_timeout(100)


def step2(pg):
    """Settings → Run setup, to the speech step."""
    pg.evaluate("window.__goPage('settings-app')")
    pg.wait_for_timeout(200)
    pg.click("#run_setup")
    pg.wait_for_timeout(300)
    press(pg, "next")


def writes(pg, since):
    return sorted({c[0] for c in pg.evaluate("n => window.__mockCalls.slice(n)", since)} - READS)


def on_openrouter(pg):
    ipc(pg, "dev_cloud_set_key", key="sk-or-synthetic-0001")
    ipc(pg, "dev_function_set", function="speech", engine="openrouter", answered="Accept sending audio to OpenRouter first.")
    ipc(pg, "dev_or_set_stt", form={"allow": True, "consent": True, "language": "", "send_dictionary": True, "stt_path": "auto"})
    order(pg, "cloud", "server", "client")


def order(pg, *routes):
    ipc(pg, "dev_set", form={**ipc(pg, "dev_get")["form"], "route_order": list(routes)})


def on_pc(pg):
    ipc(pg, "dev_function_set", function="speech", engine="device", answered="")
    order(pg, "client", "server", "cloud")


def pc_behind_openrouter(pg):
    """The old lists still name OpenRouter first; Functions says This PC."""
    on_pc(pg)
    ipc(pg, "dev_or_set_stt", form={"allow": True, "consent": True, "language": "", "send_dictionary": True, "stt_path": "auto"})
    order(pg, "cloud", "client", "server")


def key_elsewhere(pg):
    """The AI server's saved key belongs to another address: no audio consent."""
    ipc(pg, "dev_cloud_set_custom_key", key="sk-synthetic-0002")
    ipc(pg, "dev_or_set_custom_cleanup", form={"base_url": "http://10.0.0.6:4000/v1", "model": "gpt-4o-mini", "timeout_ms": 4000, "stt_model": None}, key=None)


def no_ai_server(pg):
    ipc(pg, "dev_or_set_custom_cleanup", form={"base_url": "", "model": "", "timeout_ms": 4000, "stt_model": ""}, key=None)


KEPT = [
    ("this PC", "", on_pc, "pc", "device"),
    ("this PC, OpenRouter first in the old lists", "", pc_behind_openrouter, "pc", "device"),
    ("Murmur server", "", None, "server", "server"),
    ("OpenRouter", "", on_openrouter, "cloud", "openrouter"),
    ("AI server", OWN, None, "cloud", "own_ai"),
    ("AI server, key for another address", OWN, key_elsewhere, "cloud", "own_ai"),
    ("AI server, no longer set up", OWN, no_ai_server, "cloud", "own_ai"),
]


def kept(pg):
    for name, query, prepare, want, engine in KEPT:
        tag = f"[keep: {name}] "
        load(pg, query)
        if prepare:
            prepare(pg)
            reload(pg)
        step2(pg)
        before = state(pg)
        check(tag + "its card is picked", card(pg) == want, card(pg))
        check(tag + "OpenRouter's key and consent only on its own card", pg.is_visible("#ob_stt_key") == (engine == "openrouter"))
        since = pg.evaluate("window.__mockCalls.length")
        press(pg, "next")
        check(tag + "Continue moves on", step(pg) != "engine", said(pg))
        w = writes(pg, since)
        check(tag + "nothing is written", not [c for c in w if c.startswith(("dev_", "set_"))], str(w))
        after = state(pg)
        diff = [f"{k}.{x}" for k in ("dev", "or", "prefs") for x in after[k] if after[k][x] != before[k].get(x)]
        check(tag + "speech and settings as before", after["speech"] == engine and not diff, f"{after['speech']} {diff}")


def picked(pg):
    tag = "[pick] "
    # Away from the AI server and back in one run: each Continue does what the card says.
    load(pg, OWN)
    step2(pg)
    pg.click("[data-ob-engine=pc]")
    press(pg, "next")
    check(tag + "AI server → This PC", speech(pg) == "device" and step(pg) == "model", f"{speech(pg)} {step(pg)}")
    # A saved cleanup change re-reads the settings; the card stays the AI server.
    press(pg, "next")
    pg.click("[data-ob-cleanup=rules]")
    press(pg, "next")
    check(tag + "cleanup saved", step(pg) == "try", step(pg))
    for _ in range(3):
        press(pg, "back")
    check(tag + "the AI server card is still there", step(pg) == "engine" and title(pg) == "AI server", f"{step(pg)} {title(pg)}")
    pg.click("[data-ob-engine=cloud]")
    press(pg, "next")
    check(tag + "and back to the AI server", speech(pg) == "own_ai" and step(pg) == "cleanup", f"{speech(pg)} {step(pg)} {said(pg)}")
    check(tag + "no OpenRouter key or consent", not ipc(pg, "dev_or_get")["key"]["set"] and not pg.evaluate("window.__mockCalls.some(c => c[0] === 'dev_or_set_stt')"))

    # A first run whose speech is on the AI server already (organization setup).
    load(pg, "?onboard=1&cloud=custom&stt=own")
    press(pg, "next")
    press(pg, "next")
    check(tag + "first run on the AI server: Continue moves on", step(pg) == "cleanup" and speech(pg) == "own_ai", f"{step(pg)} {speech(pg)} {said(pg)}")

    # The AI server's card without one set up.
    load(pg, OWN)
    step2(pg)
    pg.click("[data-ob-engine=pc]")
    press(pg, "next")
    press(pg, "back")
    no_ai_server(pg)
    pg.click("[data-ob-engine=cloud]")
    press(pg, "next")
    check(tag + "AI server not set up: says so and stays", step(pg) == "engine" and "Engines first" in said(pg) and "OpenRouter" not in said(pg), f"{step(pg)} {said(pg)}")
    check(tag + "speech stays where it was", speech(pg) == "device", speech(pg))

    # OpenRouter picked from the Murmur server: key, then consent, as before.
    load(pg)
    step2(pg)
    pg.click("[data-ob-engine=cloud]")
    press(pg, "next")
    check(tag + "OpenRouter asks for its key", step(pg) == "engine" and "key" in said(pg), said(pg))
    pg.fill("#ob_stt_key", "sk-or-synthetic-0001")
    press(pg, "next")
    check(tag + "then for the consent", step(pg) == "engine" and "Tick" in said(pg), said(pg))
    pg.check("#ob_stt_consent")
    press(pg, "next")
    check(tag + "then speech is on OpenRouter", speech(pg) == "openrouter" and step(pg) == "cleanup", f"{speech(pg)} {step(pg)} {said(pg)}")
    # Back to the engine setup opened with: a change again, so it is saved.
    press(pg, "back")
    pg.click("[data-ob-engine=server]")
    press(pg, "next")
    check(tag + "back to the Murmur server in the same run", speech(pg) == "server", speech(pg))


def to_try(pg):
    for _ in range(5):
        if step(pg) == "try":
            return
        press(pg, "next")
    check("reaches the last step", False, f"{step(pg)} {said(pg)} {pg.text_content('#ob_cleanup_status')}")


def keep(pg):
    pg.click("#ob_summary_keep")
    pg.wait_for_timeout(400)


def summary(pg):
    return pg.inner_text("#ob_summary_text").strip()


NOTHING = "Nothing changes. Finish keeps your setup as it was."


def put_back(pg):
    """The line before Finish names the real engines, and Keep puts them back."""
    tag = "[Keep: AI server] "
    load(pg, OWN)
    step2(pg)
    pg.click("[data-ob-engine=pc]")
    press(pg, "next")
    press(pg, "next")
    pg.click("[data-ob-cleanup=rules]")
    to_try(pg)
    check(tag + "the line names it", "Speech: AI server → This PC" in summary(pg), summary(pg))
    # OpenRouter's switch no longer as setup found it: Keep writes it back, without a yes.
    ipc(pg, "dev_or_set_stt", form={"allow": False, "consent": False, "language": "", "send_dictionary": True, "stt_path": "auto"})
    reload(pg)
    keep(pg)
    check(tag + "speech is back", speech(pg) == "own_ai" and summary(pg) == NOTHING, f"{speech(pg)} {summary(pg)}")
    ipc(pg, "dev_function_set", function="speech", engine="device", answered="")
    check(tag + "no consent to OpenRouter was recorded", not ipc(pg, "dev_or_get")["stt"]["consent"])
    ipc(pg, "dev_function_set", function="speech", engine="own_ai", answered="")
    for _ in range(3):
        if step(pg) != "engine":
            press(pg, "back")
    check(tag + "the card is still the AI server", step(pg) == "engine" and title(pg) == "AI server", f"{step(pg)} {title(pg)}")
    press(pg, "next")
    check(tag + "Continue asks nothing", step(pg) == "cleanup" and speech(pg) == "own_ai", f"{step(pg)} {said(pg)}")

    tag = "[Keep: OpenRouter] "
    load(pg, "?cloud=custom")
    on_openrouter(pg)
    reload(pg)
    step2(pg)
    press(pg, "next")
    pg.click("[data-ob-cleanup=own]")
    # The test of the address lists its speech models.
    pg.dispatch_event("#ob_ai_url", "change")
    pg.wait_for_timeout(300)
    pg.check("#ob_ai_stt")
    to_try(pg)
    check(tag + "step 4 moved speech", speech(pg) == "own_ai", speech(pg))
    check(tag + "the line says so", "Speech: OpenRouter → AI server" in summary(pg), summary(pg))
    keep(pg)
    o = ipc(pg, "dev_or_get")["stt"]
    check(tag + "speech and its consent are back", speech(pg) == "openrouter" and o["consent"] and summary(pg) == NOTHING, f"{speech(pg)} {o['consent']} {summary(pg)}")


def off(pg):
    tag = "[speech off] "
    load(pg)
    on_pc(pg)
    ipc(pg, "dev_function_set", function="speech", engine=None, answered="")
    reload(pg)
    step2(pg)
    pg.click("[data-ob-engine=pc]")
    press(pg, "next")
    check(tag + "picking This PC turns it on", speech(pg) == "device" and step(pg) == "model", f"{speech(pg)} {step(pg)}")


def first_run(pg):
    """Nothing saved yet: Continue saves the picked engine."""
    for want, engine in (("pc", "device"), ("server", "server"), ("cloud", "openrouter")):
        tag = f"[first run: {engine}] "
        load(pg, "?onboard=1")
        press(pg, "next")
        check(tag + "This PC is preselected", card(pg) == "pc", card(pg))
        pg.click(f"[data-ob-engine={want}]")
        if want == "server":
            pg.fill("#ob_host", "100.64.0.10")
            pg.fill("#ob_token", "abcdefghijklmnop1234")
        if want == "cloud":
            check(tag + "no consent yet", not pg.is_checked("#ob_stt_consent"))
            pg.fill("#ob_stt_key", "sk-or-synthetic-0001")
            pg.check("#ob_stt_consent")
        press(pg, "next")
        check(tag + "saved", speech(pg) == engine and step(pg) == ("model" if want == "pc" else "cleanup"), f"{speech(pg)} {step(pg)} {said(pg)}")
        if want == "cloud":
            check(tag + "with the consent given", ipc(pg, "dev_or_get")["stt"]["consent"])


def shoot(b):
    for scheme in ("light", "dark"):
        pg = b.new_page(viewport={"width": 1040, "height": 675}, color_scheme=scheme)
        load(pg, OWN)
        step2(pg)
        pg.screenshot(path=str(out / f"setup-ai-server-{scheme}.png"))
        pg.close()


with sync_playwright() as p:
    b = p.chromium.launch()
    errors = []
    for part in (kept, picked, put_back, off, first_run):
        pg = b.new_page(viewport={"width": 1040, "height": 675})
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.set_default_timeout(5000)
        pg.set_default_navigation_timeout(30000)
        try:
            part(pg)
        except PlaywrightTimeout as e:
            check(f"{part.__name__} got to its end", False, str(e).splitlines()[0])
        pg.close()
    shoot(b)
    b.close()
    check("no page errors", not errors, str(errors))

print("all ok" if not fails else f"{len(fails)} failed")
sys.exit(1 if fails else 0)
