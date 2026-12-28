"""Headless walk through first-run setup against mock-tauri.js (?onboard=1).

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_onboarding.py [port]
Opens the app as a fresh install (onboarded false): setup covers the shell.
Walks every step in light and dark: This PC preselected and Recommended
on a new install (UX review on 1.3.0, amends D73), picks each engine
(server: address + token + Test show straight away; Cloud
(D78): OpenRouter key + consent; both skip the speech-model step), then
This PC: step 3 is one recommended row + "More languages", each with an
Installed / Downloading % / Not installed chip and no paths (UX review on
1.3.0), a download (D31: confirm dialog, cancel, progress, done -> prefs
and Installed), each cleanup choice (Cloud: the
consent only, details later in Settings → Engines), then the
practice box (a
dictation result arrives through dev:route), changes the shortcut and
finishes. Asserts what reached dev_set / dev_or_set_* / set_prefs, that
Finish saves onboarded = true and that Settings → Appearance and app → Run setup
opens it again. Re-run walks (D95): Continue through every step changing
nothing leaves prefs, the developer form and the cloud settings as they
were and says so before Finish; changing cleanup from Murmur server to Rules
only says "Cleanup: Murmur server → Rules only", Keep puts it back, Change
goes to step 4. Writes shots/ob-*.png (gitignored).
"""
import pathlib
import sys
import time

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).resolve().parent
port = sys.argv[1] if len(sys.argv) > 1 else "8765"
out = HERE / "shots"
out.mkdir(exist_ok=True)
fails = []


def check(name, cond, extra=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  ({extra})" if extra and not cond else ""))
    if not cond:
        fails.append(name)


def calls(pg, cmd):
    return pg.evaluate("c => window.__mockCalls.filter(x => x[0] === c).map(x => x[1])", cmd)


def prefs(pg):
    return pg.evaluate("window.__TAURI__.core.invoke('get_prefs')")


def dev(pg):
    return pg.evaluate("window.__TAURI__.core.invoke('dev_get')")["form"]


def orv(pg):
    return pg.evaluate("window.__TAURI__.core.invoke('dev_or_get')")


def page(b, **how):
    """A page whose time moves only with pg.clock.run_for(), so the mock's
    downloads and answers come neither early nor late on a busy machine."""
    pg = b.new_page(**how)
    pg.clock.install()
    pg.clock.pause_at(time.time() + 3600)
    return pg


def visible_step(pg):
    return pg.evaluate("[...document.querySelectorAll('#onboarding [data-ob-step]')].filter(p => !p.hidden).map(p => p.dataset.obStep).join(',')")


def checked(pg, sel, attr):
    """`attr` of each radio under `sel` that is aria-checked."""
    return pg.eval_on_selector_all(sel, "(bs, a) => bs.filter(b => b.getAttribute('aria-checked') === 'true').map(b => b.getAttribute(a))", attr)


def keys(pg):
    return pg.eval_on_selector_all("#ob_keys kbd", "ks => ks.map(k => k.textContent)")


def nxt(pg, wait=250):
    pg.click("#onboarding [data-ob-step]:not([hidden]) [data-ob=next]")
    pg.clock.run_for(wait)


def back(pg):
    pg.click("#onboarding [data-ob-step]:not([hidden]) [data-ob=back]")
    pg.clock.run_for(150)


def walk(pg, scheme):
    shot = lambda name: pg.screenshot(path=str(out / f"ob-{name}-{scheme}.png"))
    tag = f"[{scheme}] "
    pg.goto(f"http://127.0.0.1:{port}/settings.html?onboard=1")
    pg.clock.run_for(600)
    check(tag + "setup opens on a fresh install", pg.is_visible("#onboarding") and visible_step(pg) == "welcome")
    check(tag + "shell hidden behind it", pg.evaluate("getComputedStyle(document.querySelector('.lw-app')).visibility") == "hidden")
    shot("1-welcome")

    nxt(pg)
    check(tag + "engine step", visible_step(pg) == "engine")
    # A new install (no server saved) opens on This PC, the Recommended one.
    check(tag + "this PC preselected", checked(pg, "[data-ob-engine]", "data-ob-engine") == ["pc"])
    rec = pg.eval_on_selector_all("[data-ob-engine]", "bs => bs.filter(b => !b.querySelector('[data-ob-rec]').hidden).map(b => b.dataset.obEngine)")
    check(tag + "this PC recommended", rec == ["pc"], str(rec))
    check(tag + "no server fields", not pg.is_visible("#ob_server_detail"))
    copy = pg.inner_text("[data-ob-step=engine]") + pg.inner_text("[data-ob-step=welcome]")
    jargon = [w for w in ("murmur-server", "VPN", "LiteLLM", "ws://", "gen-token", "GGUF", "Q4_K_M") if w in copy]
    check(tag + "no jargon on steps 1-2", not jargon, str(jargon))
    check(tag + "no OpenRouter on screen one", "OpenRouter" not in pg.inner_text("[data-ob-step=welcome]"))
    # D198: the online card is "OpenRouter" and available in this build.
    check(tag + "cloud card", pg.inner_text("[data-ob-engine=cloud] .lw-ob-card-title").strip() == "OpenRouter" and not pg.is_disabled("[data-ob-engine=cloud]"))
    check(tag + "step counter", pg.inner_text("[data-ob-step=engine] .fl-overline").strip().lower() == "step 2 of 5")
    shot("2-engine")

    # Murmur server: address required, Test, then Continue saves it first in the order.
    pg.click("[data-ob-engine=server]")
    check(tag + "address and token show straight away", pg.is_visible("#ob_host") and pg.is_visible("#ob_token") and pg.is_visible("#ob_test_conn") and not pg.is_visible("#ob_server_more"))
    check(tag + "set up a server link kept", pg.is_visible("#ob_server_detail [data-open-url]"))
    shot("2b-engine-server")
    nxt(pg)
    check(tag + "server needs an address", visible_step(pg) == "engine" and pg.is_visible("#ob_host") and "address" in pg.inner_text("#ob_host_err"))
    pg.click("#ob_server_detail [data-open-url]")
    pg.clock.run_for(100)
    check(tag + "set up a server opens the docs", any("github.com/bashycodes/murmur" in c["url"] for c in calls(pg, "open_external")))
    pg.fill("#ob_host", "100.64.0.10")
    pg.fill("#ob_token", "abcdefghijklmnop1234")
    pg.click("#ob_test_conn")
    pg.clock.run_for(200)
    check(tag + "test connection on click", "Connected" in pg.inner_text("#ob_server_status"), pg.inner_text("#ob_server_status"))
    nxt(pg)
    d = dev(pg)
    # Murmur server does the listening: no speech-model step (UX review on 1.3.0).
    check(tag + "server saved, model step skipped", visible_step(pg) == "cleanup" and d["host"] == "100.64.0.10" and d["allow_server"] and d["route_order"][0] == "server", f"{visible_step(pg)} {d}")
    check(tag + "server: step 3 of 4", pg.inner_text("[data-ob-step=cleanup] .fl-overline").strip().lower() == "step 3 of 4", pg.inner_text("[data-ob-step=cleanup] .fl-overline"))
    back(pg)
    check(tag + "back from cleanup lands on step 2", visible_step(pg) == "engine")
    rec = pg.eval_on_selector_all("[data-ob-engine]", "bs => bs.filter(b => !b.querySelector('[data-ob-rec]').hidden).map(b => b.dataset.obEngine)")
    check(tag + "Recommended stays put once a server is saved mid-run", rec == ["pc"], str(rec))

    # OpenRouter: key + consent before it is turned on.
    pg.click("[data-ob-engine=cloud]")
    shot("2c-engine-cloud")
    nxt(pg)
    check(tag + "cloud needs a key", visible_step(pg) == "engine" and "key" in pg.inner_text("#ob_cloud_status"))
    pg.fill("#ob_stt_key", "sk-or-v1-0123456789abcdef")
    nxt(pg)
    check(tag + "cloud needs consent", visible_step(pg) == "engine" and "Tick" in pg.inner_text("#ob_cloud_status"))
    check(tag + "key saved", any(c.get("key") == "sk-or-v1-0123456789abcdef" for c in calls(pg, "dev_cloud_set_key")))
    pg.check("#ob_stt_consent")
    nxt(pg)
    o = orv(pg)
    check(tag + "cloud speech on with consent, model step skipped", visible_step(pg) == "cleanup" and o["stt"]["allow"] and o["stt"]["consent"], str(o["stt"]))
    check(tag + "cloud first", dev(pg)["route_order"][0] == "cloud", str(dev(pg)["route_order"]))
    back(pg)

    # This PC: client on and first, then the speech model.
    pg.click("[data-ob-engine=pc]")
    nxt(pg)
    d = dev(pg)
    check(tag + "this PC first", d["allow_client"] and d["route_order"][0] == "client", str(d))
    check(tag + "model step", visible_step(pg) == "model")
    check(tag + "this PC: step 3 of 5", pg.inner_text("[data-ob-step=model] .fl-overline").strip().lower() == "step 3 of 5")
    model = "[data-ob-step=model]"
    chip = lambda r: pg.inner_text(f"[data-ob-model={r}] [data-ob-chip]").strip()
    picked = lambda: checked(pg, "[data-ob-model]", "data-ob-model")
    # One recommended row, picked; Whisper folded under "More languages".
    check(tag + "recommended row picked", picked() == ["parakeet"] and pg.is_visible("[data-ob-model=parakeet] [data-ob-rec]"), str(picked()))
    check(tag + "whisper folded", not pg.is_visible("[data-ob-model=whisper]") and pg.get_attribute("#ob_model_more", "aria-expanded") == "false")
    check(tag + "chip: not installed", chip("parakeet") == "Not installed")
    # Paths, the drop zone and "Download from" live in Settings → Speech to text.
    # The models-folder checklist (hidden until a folder is scanned) has ticks, not paths.
    n_inputs = pg.eval_on_selector_all(f"{model} input:not([type=radio]):not([type=checkbox])", "is => is.length")
    check(tag + "no path fields", n_inputs == 0, str(n_inputs))
    check(tag + "no drop zone, no source switch", not pg.query_selector(f"{model} [data-ob-drop]") and not pg.query_selector(f"{model} [data-ob-src]"))
    jargon = [w for w in ("SHA-256", "Hugging Face", "Parakeet TDT", "Empty =", "ggml", "sherpa") if w in pg.inner_text(model)]
    check(tag + "no jargon on step 3", not jargon, str(jargon))
    shot("3-model")
    # A server was saved above, so downloads come from it; it has no Parakeet:
    # setup says so and lets you carry on (check_download_source.py covers
    # the Hugging Face download).
    check(tag + "not on the Murmur server", "doesn't have this model" in pg.inner_text("#ob_model_status") and not pg.is_visible("[data-ob-dl=parakeet]") and not pg.is_disabled(f"{model} [data-ob=next]"), pg.inner_text("#ob_model_status"))
    pg.click("#ob_model_more")
    pg.clock.run_for(100)
    check(tag + "More languages opens Whisper", pg.is_visible("[data-ob-model=whisper]") and pg.get_attribute("#ob_model_more", "aria-expanded") == "true")
    check(tag + "whisper base named", pg.inner_text("[data-ob-model=whisper] [data-ob-model-title]").strip() == "Whisper base" and chip("whisper") == "Not installed")
    # D31 download: confirm dialog first; Cancel there starts nothing.
    pg.click("[data-ob-dl=whisper]")
    pg.clock.run_for(150)
    check(tag + "download picks the row", picked() == ["whisper"])
    check(tag + "confirm dialog", pg.is_visible("#dl_confirm") and "Whisper" in pg.inner_text("#dl_title") and "Murmur server" in pg.inner_text("#dl_from"), pg.inner_text("#dl_title"))
    shot("3c-download-confirm")
    pg.click("#dl_cancel")
    pg.clock.run_for(150)
    check(tag + "cancel in the dialog starts nothing", not pg.is_visible("#dl_confirm") and not calls(pg, "model_download_start"))
    check(tag + "continue blocked until it is there", pg.is_disabled(f"{model} [data-ob=next]") and "Download it" in pg.inner_text("#ob_model_hint"))
    # Start, then cancel mid-way (slow ticks).
    pg.evaluate("window.__dlSteps = 40; window.__dlTickMs = 60")
    pg.click("[data-ob-dl=whisper]")
    pg.clock.run_for(100)
    pg.click("#dl_ok")
    pg.clock.run_for(500)
    check(tag + "download started on confirm", [c["id"] for c in calls(pg, "model_download_start")] == ["whisper-base"], str(calls(pg, "model_download_start")))
    check(tag + "chip: downloading %", chip("whisper").startswith("Downloading ") and chip("whisper").endswith("%"), chip("whisper"))
    check(tag + "progress", pg.is_visible("[data-ob-model=whisper] [data-ob-dl-bar]") and " of " in pg.inner_text("[data-ob-model=whisper] [data-ob-dl-line]"), pg.inner_text("[data-ob-model=whisper] [data-ob-dl-line]"))
    check(tag + "continue allowed while downloading", not pg.is_disabled(f"{model} [data-ob=next]") and "background" in pg.inner_text("#ob_model_hint"))
    shot("3d-downloading")
    pg.click("[data-ob-dl-cancel=whisper]")
    pg.clock.run_for(300)
    check(tag + "cancelled", "cancelled" in pg.inner_text("[data-ob-model=whisper] [data-ob-dl-line]") and pg.is_visible("[data-ob-dl=whisper]") and chip("whisper") == "Not installed" and pg.is_disabled(f"{model} [data-ob=next]"))
    # Whisper base to the end: prefs point at it, chip says Installed.
    pg.evaluate("window.__dlSteps = 4; window.__dlTickMs = 40")
    pg.click("[data-ob-dl=whisper]")
    pg.clock.run_for(100)
    pg.click("#dl_ok")
    pg.clock.run_for(900)
    p = prefs(pg)
    check(tag + "download done -> prefs", p["asr_engine"] == "whisper" and p["model_path"].endswith("ggml-base.bin"), str(p["model_path"]))
    check(tag + "chip: installed", chip("whisper") == "Installed" and not pg.is_visible("[data-ob-dl=whisper]"), chip("whisper"))
    check(tag + "continue after download", not pg.is_disabled(f"{model} [data-ob=next]"))
    shot("3e-downloaded")
    # Folding "More languages" goes back to the recommended row.
    pg.click("#ob_model_more")
    pg.clock.run_for(100)
    check(tag + "folding picks the recommended row", picked() == ["parakeet"] and not pg.is_visible("[data-ob-model=whisper]"))
    pg.click("#ob_model_more")
    pg.click("[data-ob-model=whisper]")
    pg.clock.run_for(100)
    check(tag + "row click picks it", picked() == ["whisper"])
    nxt(pg)

    check(tag + "cleanup step", visible_step(pg) == "cleanup")
    shot("4-cleanup")
    pg.click("[data-ob-cleanup=pc]")
    check(tag + "local model row", pg.is_visible("#ob_llm_detail") and pg.inner_text("#ob_sample") == "Lunch is on Thursday.")
    shot("4b-cleanup-pc")
    pg.click("[data-ob-cleanup=cloud]")
    check(tag + "cloud: consent and one line, no provider fields", pg.is_visible("#ob_clean_consent") and "Add details later in Settings → Engines" in pg.inner_text("#ob_or_detail") and pg.eval_on_selector_all("#ob_or_detail input", "is => is.length") == 1)
    check(tag + "key saved on step 2: nothing missing", not pg.is_visible("#ob_cloud_missing"))
    check(tag + "no jargon on step 4", not [w for w in ("GGUF", "Q4_K_M", "without a GPU", "LiteLLM") if w in pg.inner_text("[data-ob-step=cleanup]")])
    nxt(pg)
    check(tag + "cleanup needs consent", visible_step(pg) == "cleanup" and "Tick" in pg.inner_text("#ob_cleanup_status"))
    pg.check("#ob_clean_consent")
    shot("4c-cleanup-cloud")
    nxt(pg)
    o = orv(pg)
    check(tag + "cloud cleanup on", visible_step(pg) == "try" and o["cleanup"]["allow"] and o["cleanup"]["consent"], str(o["cleanup"]))
    check(tag + "cloud keeps the saved provider", o["cleanup"]["provider"] == "openrouter", str(o["cleanup"]["provider"]))
    back(pg)
    pg.click("[data-ob-cleanup=pc]")
    pg.click("[data-ob-pick=llm]")
    pg.clock.run_for(200)
    check(tag + "gguf picker fills the field", pg.input_value("#ob_llm_path").endswith(".gguf"))
    nxt(pg)
    p = prefs(pg)
    check(tag + "local cleanup saved", p["llm_enabled"] and p["cleanup_level"] != "none" and p["llm_model_path"].endswith(".gguf") and not orv(pg)["cleanup"]["allow"], f"{p['llm_enabled']} {p['cleanup_level']}")
    back(pg)
    pg.click("[data-ob-cleanup=rules]")
    nxt(pg)
    p = prefs(pg)
    check(tag + "rules only saved", not p["llm_enabled"] and p["cleanup_level"] == "none")

    check(tag + "try step", visible_step(pg) == "try")
    check(tag + "first run: no what-changes line", not pg.is_visible("#ob_summary"))
    check(tag + "shortcut keys (D57 default)", keys(pg) == ["Right Alt"], str(keys(pg)))
    check(tag + "practice box focused", pg.evaluate("document.activeElement.id") == "ob_try_box")
    pg.fill("#ob_try_box", "Hey, are we still on for Thursday? I'll bring the slides.")
    pg.evaluate("""window.__emit('dev:route', { last: { engine: 'local', asr_ms: 900, total_ms: 1100, status: 'FORMATTED',
      empty_reason: null, notice: null, at_ms: Date.now() }, circuit: { open: false }, health: null, cloud_circuit: null })""")
    pg.clock.run_for(100)
    check(tag + "result shown", "Heard on this PC in 0.9 s" in pg.inner_text("#ob_result_text"), pg.inner_text("#ob_result_text"))
    shot("5-try")
    # Item of History that failed: never "It works"; one that has text: it does.
    pg.evaluate("""() => { const inv = window.__TAURI__.core.invoke; window.__row = { ts: Date.now(), error: "The Murmur server can't be reached." };
        window.__TAURI__.core.invoke = async (c, a) => (c === "history_list" ? [window.__row] : inv(c, a)); }""")
    pg.wait_for_timeout(2100)  # the route result above no longer covers it
    line = lambda: pg.inner_text("#ob_result_text")
    pg.evaluate("""window.__emit('dictation:status', { state: 'error', message: "The Murmur server can't be reached." }); window.__emit('history:changed', null)""")
    pg.wait_for_timeout(450)
    check(tag + "a failed dictation in History is not 'It works'", "It works" not in line() and "reached" in line(), line())
    pg.evaluate("window.__row = { ts: Date.now() }; window.__emit('history:changed', null)")
    pg.wait_for_timeout(450)
    check(tag + "one with text is", "It works" in line(), line())
    # Change records the keys through the hook (mock: __capture).
    pg.click("#ob_ptt_change")
    pg.clock.run_for(50)
    check(tag + "recording shown", pg.is_visible("#ob_ptt_rec") and pg.is_visible("#ob_ptt_type") and pg.evaluate("window.__capturing") is True)
    pg.evaluate("window.__capture('Ctrl+Win')")
    pg.clock.run_for(150)
    check(tag + "recording ended", pg.is_hidden("#ob_ptt_rec") and pg.inner_text("#ob_ptt_change") == "Change")
    check(tag + "shortcut saved", prefs(pg)["shortcuts"]["ptt"] == "Ctrl+Win" and keys(pg) == ["Ctrl", "Win"], str(keys(pg)))
    pg.select_option("#ob_mic", "USB Mic")
    pg.clock.run_for(100)
    check(tag + "microphone saved", prefs(pg)["microphone"] == "USB Mic")
    nxt(pg, 400)
    check(tag + "finish closes setup", not pg.is_visible("#onboarding") and prefs(pg)["onboarded"] is True)
    check(tag + "settings pages refilled", pg.input_value("#ptt") == "Ctrl+Win", pg.input_value("#ptt"))

    pg.evaluate("window.__goPage('settings-app')")
    pg.clock.run_for(200)
    pg.click("#run_setup")
    pg.clock.run_for(300)
    check(tag + "run setup again", pg.is_visible("#onboarding") and visible_step(pg) == "welcome" and pg.is_hidden("#settings"))
    nxt(pg)
    check(tag + "re-run preselects saved engine", checked(pg, "[data-ob-engine]", "data-ob-engine") == ["pc"])
    back(pg)
    pg.click("[data-ob=skip]")
    pg.clock.run_for(200)
    check(tag + "set up later closes", not pg.is_visible("#onboarding"))


def state(pg):
    """Everything a re-run could change, as the backend has it."""
    return {"prefs": prefs(pg), "dev": dev(pg), "or": orv(pg)}


def summary(pg):
    return pg.inner_text("#ob_summary_text").strip() if pg.is_visible("#ob_summary") else None


def rerun_open(pg, query=""):
    pg.goto(f"http://127.0.0.1:{port}/settings.html{query}")
    pg.clock.run_for(600)
    pg.evaluate("window.__goPage('settings-app')")
    pg.clock.run_for(200)
    before = state(pg)
    pg.click("#run_setup")
    pg.clock.run_for(400)
    return before


def rerun(pg, scheme):
    """Run setup again on a finished setup (D95): it keeps the current
    config, and before Finish says what Finish changes."""
    shot = lambda name: pg.screenshot(path=str(out / f"ob-rerun-{name}-{scheme}.png"))
    tag = f"[rerun {scheme}] "

    # Continue through every step, changing nothing.
    before = rerun_open(pg)
    check(tag + "opens on welcome", visible_step(pg) == "welcome")
    n = 0
    while visible_step(pg) != "try" and n < 6:
        nxt(pg, 400)
        n += 1
    check(tag + "reaches step 5", visible_step(pg) == "try", visible_step(pg))
    check(tag + "nothing changes, says so", summary(pg) == "Nothing changes. Finish keeps your setup as it was.", str(summary(pg)))
    check(tag + "no Keep / Change when nothing changes", not pg.is_visible("#ob_summary_keep") and not pg.is_visible("#ob_summary_change"))
    shot("nothing")
    nxt(pg, 400)
    after = state(pg)
    check(tag + "finish closes", not pg.is_visible("#onboarding"))
    for k in ("prefs", "dev", "or"):
        diff = sorted(x for x in set(before[k]) | set(after[k]) if before[k].get(x) != after[k].get(x))
        check(tag + f"{k} unchanged", not diff, str(diff))

    # A server doing the cleanup; pick Rules only: the line names it, Keep puts it back.
    before = rerun_open(pg, "?cleanup=server")
    while visible_step(pg) != "cleanup":
        nxt(pg, 400)
    picked = checked(pg, "[data-ob-cleanup]", "data-ob-cleanup")
    check(tag + "cleanup preselects the Murmur server", picked == ["server"], str(picked))
    pg.click("[data-ob-cleanup=rules]")
    nxt(pg, 400)
    check(tag + "step 5", visible_step(pg) == "try")
    check(tag + "says what Finish changes", summary(pg) == "Finish changes Cleanup: Murmur server → Rules only.", str(summary(pg)))
    check(tag + "Keep / Change shown", pg.is_visible("#ob_summary_keep") and pg.is_visible("#ob_summary_change"))
    shot("cleanup")
    pg.click("#ob_summary_change")
    pg.clock.run_for(300)
    check(tag + "Change goes to step 4", visible_step(pg) == "cleanup", visible_step(pg))
    nxt(pg, 400)
    pg.click("#ob_summary_keep")
    pg.clock.run_for(500)
    check(tag + "Keep: nothing changes now", summary(pg) == "Nothing changes. Finish keeps your setup as it was.", str(summary(pg)))
    nxt(pg, 400)
    after = state(pg)
    for k in ("prefs", "dev", "or"):
        diff = sorted(x for x in set(before[k]) | set(after[k]) if before[k].get(x) != after[k].get(x))
        check(tag + f"Keep: {k} as before", not diff, str(diff))
    check(tag + "server still first in the cleanup order", after["or"]["cleanup"]["engines"][0] == {"route": "server", "enabled": True}, str(after["or"]["cleanup"]["engines"]))

    def to_try():
        n = 0
        while visible_step(pg) != "try" and n < 6:
            nxt(pg, 400)
            n += 1

    def same(before, after, what):
        for k in ("prefs", "dev", "or"):
            diff = sorted(x for x in set(before[k]) | set(after[k]) if before[k].get(x) != after[k].get(x))
            check(tag + f"{what}: {k} as before", not diff, str(diff))

    # Murmur server stays the engine, its address and token change: both named
    # (the token never shown); Keep puts back the address and the token.
    before = rerun_open(pg)
    nxt(pg)
    check(tag + "saved server preselected", checked(pg, "[data-ob-engine]", "data-ob-engine") == ["server"])
    pg.fill("#ob_host", "100.64.0.20")
    pg.fill("#ob_token", "abcdefghijklmnop9999")
    to_try()
    line = summary(pg) or ""
    check(tag + "address change named", "Server address: 100.64.0.10 → 100.64.0.20" in line, line)
    check(tag + "token change named, never shown", "Murmur key replaced" in line and "abcdefghijklmnop9999" not in line and "dev-token" not in line, line)
    check(tag + "Keep is labelled clearly", pg.inner_text("#ob_summary_keep").strip() == "Keep my old setup")
    shot("server")
    pg.click("#ob_summary_keep")
    pg.clock.run_for(500)
    check(tag + "Keep: server back", summary(pg) == "Nothing changes. Finish keeps your setup as it was.", str(summary(pg)))
    nxt(pg, 400)
    same(before, state(pg), "Keep server")

    # Cleanup stays On this PC with another model file, and downloads switch
    # to Hugging Face: both named; Keep puts both back.
    before = rerun_open(pg)
    while visible_step(pg) != "cleanup":
        nxt(pg, 400)
    check(tag + "cleanup on this PC preselected", checked(pg, "[data-ob-cleanup]", "data-ob-cleanup") == ["pc"], str(checked(pg, "[data-ob-cleanup]", "data-ob-cleanup")))
    pg.click("[data-ob-step=cleanup] [data-ob-src=huggingface]")
    pg.clock.run_for(300)
    pg.fill("#ob_llm_path", "D:\\models\\other.gguf")
    to_try()
    line = summary(pg) or ""
    check(tag + "cleanup model change named", "Cleanup model: None → other.gguf" in line, line)
    check(tag + "download source change named", "Download from: Murmur server → Hugging Face" in line, line)
    pg.click("#ob_summary_change")
    pg.clock.run_for(300)
    check(tag + "Change goes to step 4 (Download from)", visible_step(pg) == "cleanup", visible_step(pg))
    to_try()
    pg.click("#ob_summary_keep")
    pg.clock.run_for(500)
    check(tag + "Keep: cleanup model and source back", summary(pg) == "Nothing changes. Finish keeps your setup as it was.", str(summary(pg)))
    nxt(pg, 400)
    same(before, state(pg), "Keep cleanup")


def unknown_file(pg):
    """A Whisper file nothing has checked (no catalogue entry, not in use):
    no Installed chip, and Continue does not switch to it on a guess."""
    tag = "[unknown file] "
    pg.goto(f"http://127.0.0.1:{port}/settings.html?onboard=1&whisper=own")
    pg.clock.run_for(600)
    nxt(pg)
    pg.click("[data-ob-engine=pc]")
    nxt(pg)
    check(tag + "model step", visible_step(pg) == "model")
    pg.click("#ob_model_more")
    pg.clock.run_for(100)
    check(tag + "named after the file", pg.inner_text("[data-ob-model=whisper] [data-ob-model-title]").strip() == "Whisper custom")
    check(tag + "no chip", not pg.is_visible("[data-ob-model=whisper] [data-ob-chip]"))
    pg.click("[data-ob-model=whisper]")
    pg.clock.run_for(100)
    nxt(pg, 400)
    check(tag + "Continue did not switch to it", prefs(pg)["asr_engine"] == "parakeet", prefs(pg)["asr_engine"])


def box(pg, sel):
    return pg.eval_on_selector(sel, "e => { const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, r: r.right, b: r.bottom }; }")


def layout(pg, scheme):
    """One shared step layout at the default window size (about 1040 x 675):
    content scrolls above a fixed footer, top aligned, no jumps per pick."""
    shot = lambda name: pg.screenshot(path=str(out / f"ob-layout-{name}-{scheme}.png"))
    tag = f"[layout {scheme}] "
    pg.goto(f"http://127.0.0.1:{port}/settings.html?onboard=1")
    pg.clock.run_for(600)
    nxt(pg)
    h1 = "[data-ob-step=engine] .lw-ob-h1"
    tops = []
    for e in ("pc", "server", "cloud", "pc"):
        pg.click(f"[data-ob-engine={e}]")
        pg.clock.run_for(50)
        tops.append(round(box(pg, h1)["y"]))
    check(tag + "step 2 heading stays put across picks", len(set(tops)) == 1, str(tops))
    cards = box(pg, "[data-ob-step=engine] .lw-ob-cards")
    bk = box(pg, "[data-ob-step=engine] [data-ob=back]")
    nx = box(pg, "[data-ob-step=engine] [data-ob=next]")
    check(tag + "Back / Continue line up with the cards", abs(bk["x"] - cards["x"]) <= 1 and abs(nx["r"] - cards["r"]) <= 1, f"{bk} {nx} {cards}")
    ring = lambda sel: pg.eval_on_selector(sel, "e => getComputedStyle(e).boxShadow")
    card_ring = ring("[data-ob-engine].is-on")
    check(tag + "selected card has the ring", card_ring not in ("", "none"), card_ring)
    shot("2-pc")
    pg.click("[data-ob-engine=server]")
    pg.fill("#ob_host", "100.64.0.10")
    pg.fill("#ob_token", "abcdefghijklmnop1234")
    shot("2-server-open")
    nxt(pg)
    pg.clock.run_for(250)
    check(tag + "cleanup after the server", visible_step(pg) == "cleanup", visible_step(pg))
    rules = "[data-ob-cleanup=rules]"
    tops = []
    for c in ("rules", "pc", "cloud", "server", "rules"):
        pg.click(f"[data-ob-cleanup={c}]")
        pg.clock.run_for(50)
        # In the scrolled content: picking Cloud scrolls to its consent on purpose.
        tops.append(round(box(pg, rules)["y"] + pg.eval_on_selector("[data-ob-step=cleanup] [data-ob-scroll]", "e => e.scrollTop")))
    check(tag + "step 4 options stay put across picks", len(set(tops)) == 1, str(tops))
    check(tag + "one selection style", ring("[data-ob-cleanup].is-on") == card_ring, ring("[data-ob-cleanup].is-on"))
    for c in ("pc", "cloud"):
        pg.click(f"[data-ob-cleanup={c}]")
        pg.clock.run_for(50)
        over = box(pg, "[data-ob-step=cleanup] .lw-ob-head .fl-overline")
        foot = box(pg, "[data-ob-step=cleanup] .lw-ob-foot")
        scroll = box(pg, "[data-ob-step=cleanup] [data-ob-scroll]")
        if c == "pc":  # picking Cloud scrolls down to its consent (below)
            check(tag + f"{c}: step counter on screen", over["y"] >= 0 and over["b"] <= foot["y"], str(over))
        check(tag + f"{c}: footer below the scrolling content", scroll["b"] <= foot["y"] + 1 and foot["b"] <= pg.viewport_size["height"], f"{scroll} {foot}")
        shot(f"4-{c}")
    # No manual scroll: picking Cloud must bring the consent and the
    # missing-key line fully into view, above the footer.
    consent = box(pg, "#ob_or_detail")
    missing = box(pg, "#ob_cloud_missing")
    foot = box(pg, "[data-ob-step=cleanup] .lw-ob-foot")
    scroll = box(pg, "[data-ob-step=cleanup] [data-ob-scroll]")
    check(tag + "picking Cloud shows the consent fully", consent["y"] >= scroll["y"] and consent["b"] <= foot["y"], f"{consent} {foot}")
    check(tag + "and the missing-key line", missing["y"] >= scroll["y"] and missing["b"] <= foot["y"], f"{missing} {foot}")
    check(tag + "no key yet: says Cloud waits for one", pg.is_visible("#ob_cloud_missing") and "OpenRouter key" in pg.inner_text("#ob_cloud_missing"), pg.inner_text("#ob_cloud_missing"))


with sync_playwright() as p:
    b = p.chromium.launch()
    errors = []
    for scheme in ("light", "dark"):
        pg = page(b, viewport={"width": 1280, "height": 800}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        pg.on("console", lambda m: m.type == "error" and errors.append(m.text))
        walk(pg, scheme)
        pg.close()
        pg = page(b, viewport={"width": 1040, "height": 675}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        rerun(pg, scheme)
        pg.close()
        pg = page(b, viewport={"width": 1040, "height": 675}, color_scheme=scheme)
        pg.on("pageerror", lambda e: errors.append(str(e)))
        layout(pg, scheme)
        pg.close()
    pg = page(b, viewport={"width": 1040, "height": 675})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    unknown_file(pg)
    pg.close()
    # ?dlfail=1: a fingerprint mismatch is shown and can be retried.
    pg = page(b, viewport={"width": 1280, "height": 800})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html?onboard=1&dlfail=1")
    pg.clock.run_for(600)
    nxt(pg)
    pg.click("[data-ob-engine=pc]")
    nxt(pg)
    pg.evaluate("window.__dlSteps = 2; window.__dlTickMs = 30")
    pg.click("#ob_model_more")
    pg.click("[data-ob-dl=whisper]")
    pg.clock.run_for(100)
    pg.click("#dl_ok")
    pg.clock.run_for(600)
    line = pg.inner_text("[data-ob-model=whisper] [data-ob-dl-line]")
    check("fingerprint mismatch shown", "fingerprint" in line and pg.inner_text("[data-ob-dl=whisper]") == "Try again" and prefs(pg)["model_path"] is None, line)
    pg.close()
    # Settings -> Speech to text: Browse + Download a model.
    pg = page(b, viewport={"width": 1280, "height": 800})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html")
    pg.clock.run_for(500)
    pg.evaluate("(window.__goPage('settings-speech'), document.querySelectorAll('details.lw-fold').forEach(d => d.open = true))")
    pg.clock.run_for(200)
    pg.select_option("#asr_engine", "whisper")
    pg.clock.run_for(100)
    pg.click("[data-browse=model_path]")
    pg.clock.run_for(300)
    check("settings browse saves the model file", prefs(pg)["model_path"] == "D:\\models\\ggml-base.bin", str(prefs(pg)["model_path"]))
    opts = pg.eval_on_selector_all("#dl_model option", "os => os.map(o => o.textContent)")
    check("settings download row lists the catalogue", pg.is_visible("#dl_row") and len(opts) == 3 and any("downloaded" in o for o in opts), str(opts))
    pg.select_option("#dl_model", "whisper-small-q5_1")
    pg.evaluate("window.__dlSteps = 3; window.__dlTickMs = 30")
    pg.click("#dl_start")
    pg.clock.run_for(100)
    check("settings download confirms first", pg.is_visible("#dl_confirm") and "Whisper small" in pg.inner_text("#dl_title"))
    pg.screenshot(path=str(out / "ob-settings-download-confirm.png"))
    pg.click("#dl_ok")
    pg.clock.run_for(700)
    check("settings download done", "Downloaded" in pg.inner_text("#dl_status") and prefs(pg)["model_path"].endswith("ggml-small-q5_1.bin"), pg.inner_text("#dl_status"))
    pg.screenshot(path=str(out / "ob-settings-speech.png"))
    pg.evaluate("window.__goPage('settings-server')")
    pg.clock.run_for(100)
    pg.click("[data-open-url*='server-setup'] >> visible=true")
    pg.clock.run_for(100)
    check("server page link opens", any("server-setup" in c["url"] for c in calls(pg, "open_external")))
    pg.close()
    # An upgrader (onboarded true) never sees it.
    pg = page(b, viewport={"width": 1280, "height": 800})
    pg.goto(f"http://127.0.0.1:{port}/settings.html")
    pg.clock.run_for(500)
    check("no setup when onboarded", not pg.is_visible("#onboarding"))
    pg.close()
    b.close()
    check("no page errors", not errors, "; ".join(errors[:5]))

print("FAILED: " + ", ".join(fails) if fails else "all ok")
sys.exit(1 if fails else 0)
