"""Setup's "Keep my old setup" from every engine to every other (D252).

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_setup_keep.py [port]
For each engine speech and AI cleanup start on and each pair they are moved to
through setup's own steps, Keep ends with the engines, consents and prefs of the
start, or with a reason on screen and speech on this PC if it was moved there, else off.
Runs the page's modules in the page, without clicking through the steps.
"""
import sys

from playwright.sync_api import sync_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"

RUN = r"""async () => {
  const { invoke } = window.__TAURI__.core;
  const { views } = await import("/lib/views.js");
  const { prefsStore } = await import("/lib/prefs-store.js");
  const { onboarding } = await import("/onboarding/index.js");
  const { st, chooseFunction } = await import("/onboarding/state.js");
  const { applyEngine, cloudIsOwn } = await import("/onboarding/engine.js");
  const { applyCleanup, renderCleanup } = await import("/onboarding/cleanup.js");
  const { keepBefore } = await import("/onboarding/rerun.js");
  const $ = (id) => document.getElementById(id);
  const NOTHING = "Nothing changes. Finish keeps your setup as it was.";
  const PICK = { device: "pc", server: "server", openrouter: "cloud", own_ai: "own" };
  const fresh = window.__mockState();
  const views_ = async () => { views.setDev(await invoke("dev_get")); views.setOr(await invoke("dev_or_get")); };

  // A start: both cloud engines set up, only the consents its engines need.
  const begin = async (speech, cleanup, edit) => {
    window.__mockRestore(fresh);
    const list = { device: "local", server: "server" }[cleanup] ?? "cloud";
    const s = window.__mockState();
    s.orKey = "sk-or-synthetic-0001";
    s.fns.speech = speech;
    s.fns.cleanup = cleanup;
    s.or.stt.custom_model = "whisper-1";
    s.or.stt.consent = speech === "openrouter";
    s.or.stt.allow = speech === "openrouter" || speech === "own_ai";
    s.or.cleanup.consent = cleanup === "openrouter";
    s.or.cleanup.allow = list === "cloud";
    s.or.cleanup.engines = [list, ...["local", "server", "cloud"].filter((r) => r !== list)].map((route) => ({ route, enabled: route !== "cloud" || list === "cloud" }));
    s.prefs.llm_enabled = cleanup === "device";
    s.prefs.cleanup_level = "medium";
    edit?.(s);
    window.__mockRestore(s);
    await prefsStore.load();
    await views_();
    await onboarding.open();
    return window.__mockState();
  };

  const move = async (speech, cleanup) => {
    if (speech === "own_ai" || (speech === "openrouter" && cloudIsOwn())) {
      // Step 4's tick (or no way in setup): the write is the same.
      await chooseFunction("speech", speech, true);
    } else {
      st.engine = PICK[speech];
      $("ob_stt_consent").checked = true;
      if (!(await applyEngine())) throw new Error(`speech → ${speech}: ${$("ob_cloud_status").textContent}`);
    }
    st.cleanup = cleanup === "rules" ? "rules" : PICK[cleanup];
    renderCleanup();
    $("ob_clean_consent").checked = true;
    $("ob_ai_stt").checked = false;
    if (!(await applyCleanup())) throw new Error(`cleanup → ${cleanup}: ${$("ob_cleanup_status").textContent}`);
    await prefsStore.save({ microphone: "USB Mic" });
  };

  const rows = [];
  // `breaks`: what stops the way back; `reason`: what can't go back, which Keep has to say.
  const run = async (name, from, to, { edit, breaks, reason = "" } = {}) => {
    const wrong = [];
    try {
      const was = await begin(...from, edit);
      await move(...to);
      if (breaks) {
        const s = window.__mockState();
        breaks(s);
        window.__mockRestore(s);
        await views_();
      }
      await keepBefore();
      const now = window.__mockState();
      const said = $("ob_summary_text").textContent;
      if (reason) {
        if (/^(Nothing|Finish) changes/.test(said)) wrong.push(`no reason: ${said}`);
        const left = reason === "speech" ? (to[0] === "device" ? "device" : null) : from[0];
        if (now.fns.speech !== left) wrong.push(`speech on ${now.fns.speech}`);
        if (reason === "speech" && !said.startsWith(left ? "Speech to text stays on This PC" : "Speech to text is off now")) wrong.push(said);
      } else {
        for (const f of ["speech", "cleanup"]) if (now.fns[f] !== was.fns[f]) wrong.push(`${f} on ${now.fns[f]}`);
        if (said !== NOTHING) wrong.push(said);
      }
      // A yes ticked in this run stays given (each pick asks again); no other may appear, and none goes.
      for (const [k, i] of [["stt", 0], ["cleanup", 1]]) {
        const want = was.or[k].consent || to[i] === "openrouter";
        if (now.or[k].consent !== want) wrong.push(`OpenRouter's ${k} consent is ${now.or[k].consent}`);
      }
      for (const k of Object.keys(was.prefs)) if (JSON.stringify(now.prefs[k]) !== JSON.stringify(was.prefs[k])) wrong.push(`${k}: ${JSON.stringify(now.prefs[k])}`);
    } catch (e) {
      wrong.push(`stopped: ${e.message ?? JSON.stringify(e)}`);
    }
    rows.push([name, wrong]);
  };

  const ENGINES = ["device", "server", "own_ai", "openrouter"];
  for (const s of [...ENGINES, null]) for (const c of ENGINES) for (const s2 of ENGINES) for (const c2 of [...ENGINES, "rules"]) {
    if (s === s2 && c === c2) continue;
    await run(`speech ${s ?? "off"} → ${s2}, cleanup ${c} → ${c2}`, [s, c], [s2, c2]);
  }
  for (const to of ["device", "server", "own_ai"]) {
    const gone = (s) => { s.orKey = ""; };
    await run(`speech openrouter → ${to}, its key gone`, ["openrouter", "device"], [to, "server"], { breaks: gone, reason: "speech" });
    await run(`cleanup openrouter → ${to}, its key gone`, ["device", "openrouter"], ["server", to], { breaks: gone, reason: "cleanup" });
    await run(`speech openrouter without its yes → ${to}`, ["openrouter", "device"], [to, "server"], { edit: (s) => { s.or.stt.consent = false; }, reason: "speech" });
  }
  for (const to of ["device", "server", "openrouter"]) {
    await run(`speech own_ai → ${to}, the AI server gone`, ["own_ai", "device"], [to, "server"], { breaks: (s) => { s.or.cleanup.custom.base_url = ""; }, reason: "speech" });
  }
  // The old switch was on without a yes to OpenRouter: Keep needs nothing of it.
  await run("speech device → server, cloud speech left on in the old lists", ["device", "device"], ["server", "server"], {
    edit: (s) => { s.or.stt.allow = true; }, breaks: (s) => { s.or.stt.allow = false; } });
  return rows;
}"""

with sync_playwright() as p:
    b = p.chromium.launch()
    errors = []
    pg = b.new_page(viewport={"width": 1040, "height": 675})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.goto(f"http://127.0.0.1:{port}/settings.html?cloud=custom")
    pg.wait_for_timeout(500)
    rows = pg.evaluate(RUN)
    b.close()

bad = [r for r in rows if r[1]]
for name, wrong in bad:
    print(f"FAIL {name}  ({'; '.join(wrong)})")
for e in errors:
    print("FAIL page error", e)
print(f"{len(rows) - len(bad)} of {len(rows)} ok")
sys.exit(1 if bad or errors else 0)
