"""Setup's "Keep my old setup" from every engine to every other (D252).

Probe (Playwright + its bundled Chromium):
    python3 tools/settings_mock/serve.py 8765 &
    python3 tools/settings_mock/check_setup_keep.py [port]
For each engine speech and AI cleanup start on and each pair they are moved to
through setup's own steps, Keep ends with the engines, consents and prefs of the
start, or with a reason on screen and speech on this PC if it was moved there, else off.
The same with other server addresses and keys in the run, and with each save on
the way back failing: what can't go back never stays on the run's address (D253).
Runs the page's modules in the page, without clicking through the steps.
"""
import asyncio
import sys

from playwright.async_api import async_playwright

port = sys.argv[1] if len(sys.argv) > 1 else "8765"

# The parts share nothing and run side by side, a page each.
PARTS = ["engines", "ai", "server", "both", "again", "rest"]

RUN = r"""async (part) => {
  const { invoke } = window.__TAURI__.core;
  const { views } = await import("/lib/views.js");
  const { prefsStore } = await import("/lib/prefs-store.js");
  const { onboarding } = await import("/onboarding/index.js");
  const { st, own, chooseFunction, firstCleanup } = await import("/onboarding/state.js");
  const { applyEngine, cloudIsOwn, connectServer } = await import("/onboarding/engine.js");
  const { applyCleanup, pickCleanup, renderCleanup } = await import("/onboarding/cleanup.js");
  const { keepBefore, renderSummary } = await import("/onboarding/rerun.js");
  const { CARD_OF } = await import("/lib/setup-diff.js");
  const $ = (id) => document.getElementById(id);
  const NOTHING = "Nothing changes. Finish keeps your setup as it was.";
  const PICK = { device: "pc", server: "server", openrouter: "cloud", own_ai: "own" };
  const AI_A = "https://a.example.lan/v1", AI_B = "http://b.example.lan:4000/v1", HOST_B = "100.64.0.20";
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
    Object.assign(s.dev, { host: "100.64.0.10", token: "synthetic-token-0123456789" });
    Object.assign(s.or.cleanup.custom, { base_url: AI_A, model: "chat-a", consent_host: "a.example.lan", consent_at_ms: 1 });
    s.customKey = "sk-synthetic-a-0001";
    edit?.(s);
    window.__mockRestore(s);
    await prefsStore.load();
    await views_();
    await onboarding.open();
    return window.__mockState();
  };

  // `other`: the servers get another address and key in this run.
  const move = async (speech, cleanup, other = "") => {
    if (/server/.test(other)) {
      $("ob_host").value = HOST_B;
      $("ob_token").value = "synthetic-run-token-0123456789";
      await connectServer();
      if (window.__mockState().dev.host !== HOST_B) throw new Error("the Murmur server's address isn't saved");
    }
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
    if (/ai/.test(other)) {
      own.typed = true;
      $("ob_ai_url").value = AI_B;
      $("ob_ai_key").value = "sk-synthetic-b-0002";
    }
    if (!(await applyCleanup())) throw new Error(`cleanup → ${cleanup}: ${$("ob_cleanup_status").textContent}`);
    await prefsStore.save({ microphone: "USB Mic" });
  };

  // The servers with another address, key, model or consent than before.
  const servers = (was, now) => {
    const ai = (s) => JSON.stringify([s.or.cleanup.custom, s.or.stt.custom_model, s.customKey]);
    const server = (s) => JSON.stringify([s.dev.host, s.dev.port, s.dev.token]);
    return [["own_ai", ai], ["server", server]].filter(([, f]) => f(was) !== f(now)).map(([e]) => e);
  };

  // Step 2's card is the engine speech is on, or its Continue would move it.
  const card = ({ fns }) => (fns.speech && st.engine !== CARD_OF[fns.speech] ? [`speech on ${fns.speech}, step 2's card is ${st.engine}`] : []);

  const rows = [];
  // `breaks`: what stops the way back; `reason`: what can't go back, which Keep has to say.
  const run = async (name, from, to, { edit, breaks, reason = "", other } = {}) => {
    const wrong = [];
    try {
      const was = await begin(...from, edit);
      await move(...to, other);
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
      wrong.push(...card(now));
      if (reason === "") wrong.push(...servers(was, now).map((s) => `${s} isn't back`));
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
  if (part === "engines") for (const s of [...ENGINES, null]) for (const c of ENGINES) for (const s2 of ENGINES) for (const c2 of [...ENGINES, "rules"]) {
    if (s === s2 && c === c2) continue;
    await run(`speech ${s ?? "off"} → ${s2}, cleanup ${c} → ${c2}`, [s, c], [s2, c2]);
  }
  if (part === "rest") for (const to of ["device", "server", "own_ai"]) {
    const gone = (s) => { s.orKey = ""; };
    await run(`speech openrouter → ${to}, its key gone`, ["openrouter", "device"], [to, "server"], { breaks: gone, reason: "speech" });
    await run(`cleanup openrouter → ${to}, its key gone`, ["device", "openrouter"], ["server", to], { breaks: gone, reason: "cleanup" });
    await run(`speech openrouter without its yes → ${to}`, ["openrouter", "device"], [to, "server"], { edit: (s) => { s.or.stt.consent = false; }, reason: "speech" });
  }
  if (part === "rest") for (const to of ["device", "server", "openrouter"]) {
    await run(`speech own_ai → ${to}, the AI server gone`, ["own_ai", "device"], [to, "server"], { breaks: (s) => { s.or.cleanup.custom.base_url = ""; } });
  }
  // The old switch was on without a yes to OpenRouter: Keep needs nothing of it.
  if (part === "rest") await run("speech device → server, cloud speech left on in the old lists", ["device", "device"], ["server", "server"], {
    edit: (s) => { s.or.stt.allow = true; }, breaks: (s) => { s.or.stt.allow = false; } });

  // Another address and key in the run (D253). Then each save on the way back
  // fails, alone or with all after it (a full disk).
  const WRITES = /^(setup_\w*_restore|dev_function_set|dev_or_set_\w+|dev_cleanup_set_engines|set_prefs)$/;
  const moved = async (name, from, to, other) => {
    await run(name, from, to, { other });
    for (const full of [false, true]) for (let n = 0; n < 12; n++) {
      const wrong = [];
      let writes = [];
      try {
        const was = await begin(...from);
        await move(...to, other);
        const changed = window.__mockState();
        const named = $("ob_summary_text");
        renderSummary();
        for (const at of [...(/ai/.test(other) ? [AI_B] : []), ...(/server/.test(other) ? [HOST_B] : [])]) if (!named.textContent.includes(at)) wrong.push(`not named: ${at}`);
        window.__fails = (cmd, args) => {
          if (!WRITES.test(cmd)) return null;
          writes.push(cmd === "dev_function_set" ? args.function : cmd);
          const i = writes.length - 1;
          return i === n || (full && i > n) ? "the disk is full" : null;
        };
        await keepBefore();
        window.__fails = null;
        const now = window.__mockState();
        const said = named.textContent;
        if (writes.length <= n) break;
        if (!said.includes("the disk is full")) wrong.push(`no reason: ${said}`);
        const stale = servers(was, now);
        wrong.push(...card(now));
        for (const [f, i, what] of [["speech", 0, "Speech to text"], ["cleanup", 1, "AI cleanup"]]) {
          const at = now.fns[f];
          if (at === was.fns[f] && !stale.includes(at)) continue;
          if (at === null && said.includes(`${what} is off now`)) continue;
          if (at === "device" && changed.fns[f] === "device" && said.includes(`${what} stays on This PC`)) continue;
          const still = `It still uses ${{ server: "the Murmur server", own_ai: "the AI server", openrouter: "OpenRouter" }[at]}${stale.includes(at) ? " from this run" : ""}.`;
          if (full && at === changed.fns[f] && said.includes(`${what} can't be turned off: the disk is full. ${still}`)) continue;
          wrong.push(`${f} on ${at}, not back: ${stale.join(", ") || "none"}: ${said}`);
        }
        // Speech goes first of all but the servers: a disk that fills up costs it last.
        const first = writes.find((w) => !/_restore$/.test(w));
        const stays = changed.fns.speech === "device" && stale.includes(was.fns.speech);
        if (changed.fns.speech !== was.fns.speech && !stays && first !== "speech") wrong.push(`${first} before speech`);
        // With the disk fine again a second Keep brings it all back.
        await keepBefore();
        const end = window.__mockState();
        for (const f of ["speech", "cleanup"]) if (end.fns[f] !== was.fns[f]) wrong.push(`Keep again: ${f} on ${end.fns[f]}`);
        wrong.push(...servers(was, end).map((s) => `Keep again: ${s} isn't back`));
        if (named.textContent !== NOTHING) wrong.push(`Keep again: ${named.textContent}`);
      } catch (e) {
        wrong.push(`stopped: ${e.message ?? JSON.stringify(e)}`);
      }
      window.__fails = null;
      rows.push([`${name}; save ${n + 1}${full ? " and all after it" : ""} fails`, wrong]);
    }
  };
  if (part === "ai") for (const s of ENGINES) for (const c of ["own_ai", "server", "device"]) {
    // Step 4 on the AI server is where its address changes.
    for (const s2 of new Set([s, "device", "own_ai"])) await moved(`speech ${s} → ${s2}, cleanup ${c} → own_ai, AI server A → B`, [s, c], [s2, "own_ai"], "ai");
  }
  if (part === "server" || part === "both") for (const s of ["server", "own_ai", "device"]) for (const c of ["server", "own_ai"]) {
    for (const s2 of new Set([s, "server", "device"])) {
      if (part === "server") await moved(`speech ${s} → ${s2}, cleanup ${c} → server, Murmur server A → B`, [s, c], [s2, "server"], "server");
      else await moved(`speech ${s} → ${s2}, cleanup ${c} → own_ai, both servers A → B`, [s, c], [s2, "own_ai"], "ai, server");
    }
  }

  // Moved to an engine whose way back is stopped: the line names each engine rightly.
  if (part === "rest") for (const to of ["server", "own_ai", "openrouter"]) {
    const wrong = [];
    await begin("device", "device");
    await move(to, "device");
    window.__fails = (cmd) => (WRITES.test(cmd) ? "the disk is full" : null);
    await keepBefore();
    window.__fails = null;
    const said = $("ob_summary_text").textContent;
    const name = { server: "the Murmur server", own_ai: "the AI server", openrouter: "OpenRouter" }[to];
    if (!said.includes(`It still uses ${name}.`)) wrong.push(said);
    rows.push([`speech can't leave ${to}: the line`, wrong]);
  }

  // Steps 2 and 4 gone through again: `speech` is the card picked, null = the page's own card.
  const again = async (speech) => {
    if (speech) st.engine = PICK[speech];
    if (speech === "openrouter") $("ob_stt_consent").checked = true;
    if (!(await applyEngine())) throw new Error(`step 2: ${$("ob_cloud_status").textContent}${$("ob_server_status").textContent}`);
    if (!st.cleanupPicked) st.cleanup = firstCleanup();
    renderCleanup();
    if (!(await applyCleanup())) throw new Error(`step 4: ${$("ob_cleanup_status").textContent}`);
  };
  const tickSpeech = async () => {
    pickCleanup("own");
    $("ob_ai_stt").checked = true;
    if (!(await applyCleanup())) throw new Error(`AI server: ${$("ob_cleanup_status").textContent}`);
    if (window.__mockState().fns.speech !== "own_ai") throw new Error("the tick did nothing");
  };
  const tickSpeech_ = async () => { await tickSpeech(); await again(null); };
  const steps = async (name, from, run_, want) => {
    const wrong = [];
    try {
      const was = await begin(...from);
      await run_();
      const { fns } = window.__mockState();
      const [speech, cleanup] = want(was.fns);
      if (fns.speech !== speech || fns.cleanup !== cleanup) wrong.push(`speech on ${fns.speech}, cleanup on ${fns.cleanup}`);
    } catch (e) {
      wrong.push(`stopped: ${e.message ?? JSON.stringify(e)}`);
    }
    rows.push([`speech ${from[0]}, cleanup ${from[1]}: ${name}`, wrong]);
  };
  if (part === "again") for (const s of ENGINES) for (const c of ENGINES) {
    for (const s2 of ENGINES) {
      // While speech is on the AI server, setup's cloud card is that server (D252).
      if (s2 === "openrouter") continue;
      await steps(`speech ticked on the AI server, back to ${s2}, step 4 untouched`, [s, c], async () => {
        await tickSpeech();
        await again(s2 === "own_ai" ? null : s2);
      }, () => [s2, "own_ai"]);
    }
    await steps("speech ticked, Keep, both steps untouched", [s, c], async () => {
      await tickSpeech();
      await keepBefore();
      await again(null);
    }, (f) => [f.speech, f.cleanup]);
    await steps("ticked and typed but not saved, setup opened again, both steps untouched", [s, c], async () => {
      pickCleanup("own");
      $("ob_ai_stt").checked = true;
      own.typed = true;
      $("ob_ai_url").value = AI_B;
      $("ob_ai_key").value = $("ob_stt_key").value = $("ob_token").value = "sk-synthetic-b-0002";
      await onboarding.open();
      await again(null);
      if ($("ob_ai_url").value !== AI_A) throw new Error(`the address shown is ${$("ob_ai_url").value}`);
      if ($("ob_ai_key").value || $("ob_stt_key").value || $("ob_token").value) throw new Error("a typed key is still there");
    }, (f) => [f.speech, f.cleanup]);
  }

  if (part === "again") for (const s of ENGINES) {
    await steps("first run, speech ticked, both steps untouched", [s, "device", (st0) => { st0.prefs.onboarded = false; }], tickSpeech_, () => ["own_ai", "own_ai"]);
    if (s !== "device") await steps("moved to This PC, its engine can't come back, both steps untouched", [s, "device"], async () => {
      await move("device", "device");
      window.__fails = (cmd, a) => (cmd === "dev_function_set" && a.engine === s ? "it is gone" : null);
      await keepBefore();
      window.__fails = null;
      await again(null);
    }, () => ["device", "device"]);
  }
  if (part !== "rest") return rows;

  // Off by Keep is off in step 4 and in the line, and picking an engine there saves it.
  for (const c of ["server", "own_ai"]) {
    const wrong = [];
    const other = c === "server" ? "server" : "ai";
    await begin("device", c);
    await move("device", c, other);
    window.__fails = (cmd) => (/_restore$/.test(cmd) ? "the disk is full" : null);
    await keepBefore();
    window.__fails = null;
    st.keepFailed = "";
    renderSummary();
    const said = $("ob_summary_text").textContent;
    if (window.__mockState().fns.cleanup !== null) wrong.push("cleanup isn't off");
    if (!said.includes(`Cleanup: ${c === "server" ? "Murmur server" : "AI server"} → Off`)) wrong.push(said);
    if (firstCleanup() !== "rules") wrong.push(`step 4 shows ${firstCleanup()}`);
    pickCleanup(c === "server" ? "server" : "own");
    if (!(await applyCleanup())) wrong.push($("ob_cleanup_status").textContent);
    if (window.__mockState().fns.cleanup !== c) wrong.push(`picked again: ${window.__mockState().fns.cleanup}`);
    rows.push([`cleanup ${c} turned off by Keep`, wrong]);
  }
  // An old list with the cloud switch left on, without a yes to OpenRouter.
  for (const to of ["device", "own_ai", "openrouter", "rules"]) {
    await run(`cleanup server → ${to}, the cloud switch left on in the old list`, ["device", "server"], ["device", to], {
      edit: (s) => { s.or.cleanup.allow = true; s.or.cleanup.engines = s.or.cleanup.engines.map((e) => ({ ...e, enabled: true })); } });
  }

  // The old servers and their keys are remembered only while setup is open.
  for (const [name, close] of [
    ["Finish", async () => { st.step = "try"; document.querySelector('[data-ob-step="try"] [data-ob="next"]').click(); }],
    ["Set up later", async () => { document.querySelector('#onboarding [data-ob="skip"]').click(); }],
    ["organization setup's Back", async () => { await onboarding.open("org"); document.querySelector('[data-ob-step="org"] [data-ob="back"]').click(); }],
  ]) {
    const wrong = [];
    await begin("device", "device");
    if (!window.__setupServerKept()) wrong.push("never remembered");
    await close();
    await new Promise((r) => setTimeout(r, 50));
    if (onboarding.isOpen()) wrong.push("setup is still open");
    if (window.__setupServerKept()) wrong.push("still remembered");
    rows.push([`closed by ${name}`, wrong]);
  }
  {
    const wrong = [];
    await begin("device", "device");
    await move("server", "device");
    window.__emit("setup:forgotten", null);
    renderSummary();
    if (!$("ob_summary_keep").hidden) wrong.push("Keep is offered");
    if (!$("ob_summary_text").textContent.includes("the window was closed")) wrong.push($("ob_summary_text").textContent);
    rows.push(["the window closed with setup open", wrong]);
  }

  {
    const wrong = [];
    window.__fails = (cmd) => { if (cmd === "setup_server_snapshot") window.__emit("setup:forgotten", null); return null; };
    await begin("device", "device");
    window.__fails = null;
    await move("server", "device");
    renderSummary();
    if (!$("ob_summary_keep").hidden) wrong.push("Keep is offered");
    rows.push(["the window closed while setup opens", wrong]);
  }

  // What was there can't be read when setup opens: no Keep, and why.
  for (const cmd of ["setup_server_snapshot", "dev_functions_get"]) {
    const wrong = [];
    let opened = false;
    window.__fails = (c) => (c === cmd && !opened ? "it can't be read" : null);
    await begin("own_ai", "device");
    opened = true;
    await move("own_ai", "own_ai", "ai");
    renderSummary();
    const was = window.__mockState();
    if (!$("ob_summary_keep").hidden) wrong.push("Keep is offered");
    if ($("ob_summary_change").hidden) wrong.push("Change isn't");
    if (!$("ob_summary_text").textContent.includes("it can't be read")) wrong.push(`no reason: ${$("ob_summary_text").textContent}`);
    await keepBefore();
    if (JSON.stringify(window.__mockState()) !== JSON.stringify(was)) wrong.push("Keep changed something");
    window.__fails = null;
    rows.push([`${cmd} fails when setup opens`, wrong]);
  }

  // Step 4 on the AI server again: Continue asks and saves only when something is new.
  const step4 = async (name, change, want) => {
    const wrong = [];
    await begin("device", "own_ai");
    own.typed = false;
    $("ob_ai_stt").checked = false;
    $("ob_ai_model").replaceChildren();
    st.cleanup = "own";
    renderCleanup();
    await change();
    window.__mockCalls.length = 0;
    if (!(await applyCleanup())) wrong.push($("ob_cleanup_status").textContent);
    const asked = window.__mockCalls.some(([cmd]) => cmd === "dev_or_custom_models");
    const { fns } = window.__mockState();
    const got = JSON.stringify([asked, fns.speech, fns.cleanup]);
    if (got !== JSON.stringify(want)) wrong.push(got);
    rows.push([`step 4 on the AI server, ${name}`, wrong]);
  };
  await step4("saved with another address, then again", async () => {
    own.typed = true;
    $("ob_ai_url").value = AI_B;
    $("ob_ai_key").value = "sk-synthetic-b-0002";
    await applyCleanup();
  }, [false, "device", "own_ai"]);
  await step4("nothing new", () => {}, [false, "device", "own_ai"]);
  await step4("speech ticked", () => { $("ob_ai_stt").checked = true; }, [true, "own_ai", "own_ai"]);
  // A second change of mind in the same run is saved too.
  await begin("device", "server");
  for (const c of ["rules", "server"]) {
    st.cleanup = c;
    renderCleanup();
    await applyCleanup();
  }
  const { cleanup_level } = window.__mockState().prefs;
  rows.push(["step 4: Murmur server → rules → Murmur server", cleanup_level === "none" ? ["cleanup is still off"] : []]);
  return rows;
}"""

async def part(b, name, errors):
    pg = await b.new_page(viewport={"width": 1040, "height": 675})
    pg.on("pageerror", lambda e: errors.append(str(e)))
    await pg.goto(f"http://127.0.0.1:{port}/settings.html?cloud=custom")
    await pg.wait_for_timeout(500)
    return await pg.evaluate(RUN, name)


async def main():
    errors = []
    async with async_playwright() as p:
        b = await p.chromium.launch()
        parts = await asyncio.gather(*(part(b, name, errors) for name in PARTS))
        await b.close()
    return [r for rows in parts for r in rows], errors


rows, errors = asyncio.run(main())
bad = [r for r in rows if r[1]]
for name, wrong in bad:
    print(f"FAIL {name}  ({'; '.join(wrong)})")
for e in errors:
    print("FAIL page error", e)
print(f"{len(rows) - len(bad)} of {len(rows)} ok")
sys.exit(1 if bad or errors else 0)
