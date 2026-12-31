// Browser stand-in for window.__TAURI__ so ui/dist/settings.html can be
// opened without Tauri (layout / runtime-error check). Probe only: the
// data below is invented and nothing here ships.
(() => {
  const now = Date.now();
  let prefs = {
    shortcuts: { ptt: "Right Alt", hands_free: "Ctrl+Win+Space", command: "Ctrl+Win+Alt", paste_last: "Alt+Shift+Z", copy_last: "Alt+Shift+X", scratchpad: "Ctrl+Alt+N" },
    microphone: null, languages: [], keyboard_language: true, enable_sounds: true, mute_audio_while_dictating: true,
    launch_at_login: false,
    cleanup_level: "medium", raw_mode: false,
    styles: { personal: "casual", work: "formal", email: "formal", other: "formal" },
    app_buckets: { "mychat.exe": "work", "mail.example.com": "email", slack: "email" },
    dictionary: [
      { word: "Kubernetes", replacement: null, isSnippet: false },
      { word: "gh", replacement: "GitHub", isSnippet: false },
      { word: "my address", replacement: "1 Main Street\nSpringfield", isSnippet: true },
    ],
    paste_method: "ctrl_v", restore_clipboard: true, max_dictation_minutes: 20, hands_free_silence_ms: 2000, retention: "keep", retry_audio_keep: 20,
    model_path: null, live_preview: true, llm_enabled: true, llm_model_path: null,
    llm_timeout_ms: 1500, learn_from_edits: true,
    asr_engine: "whisper", parakeet_model_dir: null, hebrew_model: "zipformer", model_source: "server",
    theme: "system", onboarded: true, summary_prompt: "",
  };
  let setupServer = null;
  // D177: Settings → Functions.
  const fns = { speech: "server", meetings: "server", cleanup: "device", commands: "device", translate: "server", read_aloud: "device", summaries: "device" };
  const FN_TITLES = { speech: "Speech to text", meetings: "Meetings", cleanup: "AI cleanup", commands: "Commands & plugins", translate: "Translate", read_aloud: "Read aloud", summaries: "Summaries" };
  const fnTiles = () => Object.keys(FN_TITLES).map((f) => ({
    function: f, title: FN_TITLES[f], engine: fns[f], automatic: false, needs_ok: fns[f] === "openrouter" && !(f === "speech" || f === "meetings" ? or.stt : or.cleanup).consent,
    options: ["device", "server", "own_ai", "openrouter"]
      .filter((e) => !(f === "commands" && e === "server") && !(f === "read_aloud" && e === "openrouter"))
      .map((e) => ({
        engine: e,
        missing: e === "server" ? (dev.host ? null : "Not set up")
          : e === "own_ai" ? (!or.cleanup.custom.base_url ? "Not set up" : (f === "speech" || f === "meetings") && !or.stt.custom_model ? "Needs a speech model" : null)
          : e === "openrouter" ? (orKey ? null : "Not set up") : null,
      })),
  }));
  let dev = {
    allow_server: true, allow_client: true, route_order: ["server", "client", "cloud"], host: "100.64.0.10", port: 7313,
    tls_pin_sha256: "", token: "dev-token-0123456789abcdef", connect_timeout_ms: 800,
    commit_timeout_base_ms: 3000, keep_local_warm: true,
  };
  // D28 OpenRouter: one key (never returned), two consented uses, a catalogue.
  let orKey = "";
  const maskState = (k) => (k ? { set: true, masked: "••••" + k.slice(-4) } : { set: false, masked: "" });
  const keyState = () => maskState(orKey);
  // D52/D78: the LiteLLM (custom) cleanup server's optional key.
  let customKey = "";
  const customKeyState = () => maskState(customKey);
  // D197: plugin secrets by variable name (Credential Manager on the PC).
  const pluginSecrets = {};
  /** Webhook keys by plugin id: { url, key } (D256). */
  const webhookKeys = {};
  const row = (id, name, o) => ({
    id, name, context_length: 0, input: ["text"], output: ["text"], stt_path: null, price: {}, zdr: true,
    zdr_providers: ["groq"], fast_zdr_providers: [], reasoning_mandatory: false, free: false, allowed_by_account: null,
    recommended: false, price_label: "", badges: ["ZDR"], ...o,
  });
  const catalog = [
    row("openai/whisper-large-v3-turbo", "Whisper Large v3 Turbo", { input: ["audio"], stt_path: "transcriptions", recommended: true, price_label: "$0.04/h audio", badges: ["ZDR", "fast"] }),
    row("elevenlabs/scribe-v2", "ElevenLabs Scribe v2", { input: ["audio"], stt_path: "transcriptions", recommended: true, price_label: "$0.22/h audio" }),
    row("nvidia/parakeet-tdt-0.6b-v3", "Parakeet TDT 0.6B v3", { input: ["audio"], stt_path: "transcriptions", price_label: "$0.09/h audio" }),
    row("google/gemini-3.1-flash-lite", "Gemini 3.1 Flash Lite", { input: ["text", "audio"], stt_path: "chat_audio", context_length: 1048576, price_label: "≈ $0.035/h + output", badges: ["ZDR", "chat model, may paraphrase"] }),
    row("mistralai/voxtral-small", "Voxtral Small (logs)", { input: ["audio"], stt_path: "chat_audio", zdr: false, price_label: "≈ $0.1/h + output", badges: ["chat model, may paraphrase"] }),
    row("meta-llama/llama-3.3-70b-instruct", "Llama 3.3 70B Instruct", { context_length: 131072, recommended: true, price_label: "≈ $0.0007 per dictation", badges: ["ZDR", "fast"] }),
    row("meta-llama/llama-3.1-8b-instruct", "Llama 3.1 8B Instruct", { context_length: 131072, recommended: true, price_label: "≈ $0.00006 per dictation", badges: ["ZDR", "fast"] }),
    row("openai/gpt-oss-20b", "gpt-oss-20b", { context_length: 131072, reasoning_mandatory: true, price_label: "≈ $0.0001 per dictation", badges: ["ZDR", "fast", "reasoning"] }),
    row("meta-llama/llama-3.3-8b-instruct:free", "Llama 3.3 8B (free)", { context_length: 128000, free: true, zdr: false, price_label: "free", badges: ["free (20/min, may log)"], allowed_by_account: false }),
  ];
  let catStatus = { source: "Baked", fetched_at_ms: 0, snapshot_date: "2026-10-24", models: catalog.length, stt: 5, cleanup: 4 };
  let or = {
    privacy: { zdr: true, data_collection: "deny" },
    stt: { allow: false, consent: false, consent_at_ms: 0, model: "openai/whisper-large-v3-turbo", stt_path: "auto", language: "", send_dictionary: true },
    cleanup: { allow: false, consent: false, consent_at_ms: 0, engines: [{ route: "local", enabled: true }, { route: "server", enabled: true }, { route: "cloud", enabled: false }], model: "meta-llama/llama-3.3-70b-instruct", sort: "latency", timeout_ms: 2500,
      custom: { base_url: "", model: "", timeout_ms: 4000, consent_host: "", consent_at_ms: 0 } },
    budget: null,
    notice: "Cloud speech now runs only through OpenRouter. Your Groq provider was removed; your OpenRouter key was kept. Cloud speech was turned off: turn it on again in this tab.",
  };
  // D240: a restore keeps the choice of OpenRouter, not the yes to it.
  if (new URLSearchParams(location.search).get("restore") === "ok") {
    fns.cleanup = "openrouter";
    orKey = "sk-or-synthetic-0001";
  }
  // ?cloud=custom: the user's own AI server (D52, wire "custom") set up, with
  // an address, a model and consent, AI cleanup on it (D96 naming,
  // check_cloud_naming.py).
  if (new URLSearchParams(location.search).get("cloud") === "custom") {
    Object.assign(or.cleanup, {
      allow: true,
      engines: [{ route: "server", enabled: true }, { route: "cloud", enabled: true }, { route: "local", enabled: true }],
      custom: { base_url: "http://10.0.0.5:4000/v1", model: "gpt-4o-mini", timeout_ms: 4000, consent_host: "10.0.0.5", consent_at_ms: Date.now() },
    });
    or.notice = null;
    fns.cleanup = "own_ai";
    // &stt=own: speech on it too, as functions::set leaves it.
    if (new URLSearchParams(location.search).get("stt") === "own") {
      or.stt.custom_model = "whisper-1";
      or.stt.allow = true;
      fns.speech = "own_ai";
      dev.route_order = ["cloud", "server", "client"];
    }
  }
  // ?cloud=both (D200): both cloud engines set up; AI cleanup on OpenRouter,
  // Commands and Translate on the AI server.
  if (new URLSearchParams(location.search).get("cloud") === "both") {
    orKey = "sk-or-mock-0000";
    Object.assign(or.cleanup, {
      allow: true, consent: true, consent_at_ms: Date.now(),
      custom: { base_url: "http://10.0.0.5:4000/v1", model: "gpt-4o-mini", timeout_ms: 4000, consent_host: "10.0.0.5", consent_at_ms: Date.now() },
    });
    or.notice = null;
    Object.assign(fns, { cleanup: "openrouter", commands: "own_ai", translate: "own_ai", summaries: "openrouter" });
  }
  // ?privacy=1 (D177): speech on this PC, meetings and cleanup on the Murmur server
  // (plain ws://), Commands & plugins on OpenRouter with its flags off.
  if (new URLSearchParams(location.search).get("privacy") === "1") {
    orKey = "sk-or-mock-0000";
    Object.assign(fns, { speech: "device", cleanup: "server", commands: "openrouter" });
  }
  const usage = () => ({
    month: "2026-10", speech: "$0.0234", cleanup: "$0.0140", total: "$0.0374", budget: or.budget, budget_reached: !!window.__budgetReached,
    rows: [
      { purpose: "stt", label: "Speech (openai/whisper-large-v3-turbo)", requests: 42, minutes: 5.2, cost: "$0.0234" },
      { purpose: "cleanup", label: "Cleanup (meta-llama/llama-3.3-70b-instruct)", requests: 20, minutes: 0, cost: "$0.0140" },
    ],
  });
  const cleanupStatus = () => ({
    supported: true, enabled: or.cleanup.allow && or.cleanup.consent && !!orKey, consent: or.cleanup.consent,
    blocked: or.cleanup.allow && !orKey ? "cloud_cleanup_not_configured" : null,
    order: or.cleanup.engines.filter((e) => e.enabled).map((e) => e.route), server_llm: window.__serverLlm ?? true, server_llm_model: contact?.ok === false ? null : "qwen2.5-7b-instruct", server_circuit: null, circuit: { open: false, reason: null, retry_in_ms: null, until_config_change: false },
    model: or.cleanup.model, timeout_ms: or.cleanup.timeout_ms,
    last: { engine: "cloud", model: or.cleanup.model, cost_usd: 0.0007, ttft_ms: 310, latency_ms: 640, generation_id: "gen-mock" },
    month_cost_usd: 0.014,
  });
  const info = (id) => catalog.find((r) => r.id === id) ?? null;
  // murmur_router::cloud::parse_base_url's host: no port, no IPv6
  // brackets, lower case ("" when the address does not parse).
  const hostOf = (u) => {
    try {
      const p = new URL(u.trim());
      return /^https?:$/.test(p.protocol) ? p.hostname.replace(/^\[|\]$/g, "").toLowerCase() : "";
    } catch { return ""; }
  };
  // normalize_custom_base_url: "/v1" when there is no path, no trailing slash,
  // host lower-cased (URL does that). null when it does not parse.
  const normalizeBase = (u) => {
    if (!hostOf(u)) return null;
    const p = new URL(u.trim());
    if (p.pathname.replace(/\/+$/, "") === "") p.pathname = "/v1";
    return p.href.replace(/\/+$/, "");
  };
  // CustomCleanupConfig::consent_ok / saved_key_allowed_for: consent given and
  // bound to `host` (default: the saved address's host).
  const consentOk = (c, host = hostOf(c.base_url)) =>
    c.consent_at_ms > 0 && c.consent_host !== "" && host !== "" && c.consent_host === host;
  const customView = () => {
    const c = or.cleanup.custom;
    return { ...c, host: hostOf(c.base_url), consent: consentOk(c), plain_http: c.base_url.startsWith("http:"), key: customKeyState() };
  };
  const orView = () => ({
    supported: true, key: keyState(), privacy: { ...or.privacy }, stt: { ...or.stt, available: fns.speech !== "own_ai" || !!or.stt.custom_model, provider: fns.speech === "own_ai" ? "custom" : "openrouter",
      // stt_consent_ok: the AI server's own yes, implied by its address (imply_own_server_consent).
      consent: fns.speech === "own_ai" ? consentOk(or.cleanup.custom) : or.stt.consent },
    cleanup: { ...or.cleanup, provider: fns.cleanup === "own_ai" ? "custom" : "openrouter", status: cleanupStatus(), custom: customView() }, budget: or.budget, usage: usage(), catalog: { ...catStatus },
    notice: or.notice,
    warnings: [!orKey && (or.stt.allow || or.cleanup.allow) ? "OpenRouter is on but no key is saved." : "", or.privacy.zdr ? "" : "Zero retention is off: providers may keep your audio/text."].filter(Boolean),
    stt_model_info: info(or.stt.model), cleanup_model_info: info(or.cleanup.model),
  });
  const validId = (m) => /^[a-z0-9._~/-]+(:[a-z]+)*$/.test(m) && m.length <= 128 && m.includes("/");
  // Rough stand-in for the backend's DevForm::validate (the real rules are Rust).
  const devCheck = (f) => {
    const errors = [];
    // D138: an optional https:// / wss:// (TLS) or http:// / ws:// scheme.
    const tls = /^(https|wss):\/\//i.test(f.host.trim());
    const h = f.host.trim().replace(/^(https?|wss?):\/\//i, "");
    if (h && (/[\s/]|:\/\//.test(h) || (/^[\d.]+$/.test(h) && !/^(\d{1,3}\.){3}\d{1,3}$/.test(h)) || /^[^\[:]*:\d+$/.test(h)))
      errors.push({ field: "host", message: "Not a valid host" });
    if (!(f.port >= 1 && f.port <= 65535)) errors.push({ field: "port", message: "Port must be a whole number from 1 to 65535" });
    if (f.token && f.token.length < 16) errors.push({ field: "token", message: "The Murmur key must be at least 16 characters (or empty)" });
    const warnings = [];
    if (!f.allow_server && !f.allow_client) warnings.push("Dictation disabled — turn on an engine under Settings → Functions → Speech to text");
    // Plain ws:// is no longer a warning here (D177: each function page shows it).
    return { errors, warnings };
  };
  const health = {
    ok: true, engine: "remote", error: null, message: null, server: "100.64.0.10:7313", rtt_ms: { min: 3, median: 4, max: 6 },
    server_version: "murmur-server 0.1.0+abc1234", server_core: "0.1.0", postprocess_rev: "2026-10-21.1", postprocess_match: true,
    proto: 1, asr_backend: "parakeet", asr_model: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8", llm: false, workers: 1, busy: 0,
    models: { speech: { id: "parakeet-unified-en-0.6b-int8", title: "Parakeet unified 0.6B (English)" }, languages: { he: { id: "zipformer-he", title: "Zipformer Hebrew" } } },
    checked_at_ms: Date.now(),
  };
  // The router's newest contact with the saved server (D254): a Test of it, or window.__contact(h), as a dictation would.
  let contact = health;
  let contacts = 0;
  // ?router=0: the router is still loading, so no route yet.
  const loading = new URLSearchParams(location.search).get("router") === "0";
  const met = (h) => (contact = h && { ...h, checked_at_ms: Date.now() + ++contacts });
  window.__contact = (h) => {
    met(h?.ok ? { ...health, ...h } : h);
    window.__emit("dev:route", route());
  };
  const route = () => ({
    last: { engine: "local", fallback: "connect_failed", server: "100.64.0.10:7313", rtt_ms: null, queue_ms: null,
            server_core: null, asr_ms: 812, total_ms: 1630, status: "FORMATTED", empty_reason: null, error: null, at_ms: Date.now() - 5000,
            client_ms: 1650, wait_ms: 0, segments: 2, pre_asr_ms: 300, llm: "AI cleaned", llm_engine: "cloud",
            llm_model: "meta-llama/llama-3.3-70b-instruct", llm_cost_usd: 0.0007,
            llm_row: "AI cleaned · OpenRouter · meta-llama/llama-3.3-70b-instruct · $0.0007", row: null, notice: null },
    circuit: { open: false, reason: null, retry_in_ms: null, until_config_change: false },
    health: contact,
    cloud_circuit: { open: false, reason: null, retry_in_ms: null, until_config_change: false },
  });
  const devView = () => ({
    // S18: the saved token never comes back to the page.
    form: { ...structuredClone(dev), token: "", token_saved: !!dev.token },
    // ?remote=0: a build without the server engine.
    caps: { local: true, remote: new URLSearchParams(location.search).get("remote") !== "0", cloud: true },
    capabilities: { local: true, remote: true, asr_engines: ["whisper", "parakeet"], llm: true, proto: 1, core_version: "0.1.0" },
    version: "0.1.0", build: "abc1234-dirty", full: "0.1.0+abc1234.dirty", check: devCheck(dev), route: loading ? null : route(),
    meetings: { routes: meetingOrder(), follows_dictation: meetingRoutes === null },
  });
  // D47: the meeting order; null = never edited = dictation's order and switches (live).
  let meetingRoutes = null;
  const meetingOrder = () => {
    const dictOn = (r) => (r === "server" ? dev.allow_server : r === "client" ? dev.allow_client : or.stt.allow);
    const v = (meetingRoutes ?? []).filter((e, i, a) => a.findIndex((x) => x.route === e.route) === i).map((e) => ({ ...e }));
    for (const r of [...dev.route_order, "server", "client", "cloud"]) if (!v.some((e) => e.route === r)) v.push({ route: r, enabled: dictOn(r) });
    return v;
  };
  let insights = {
    total_words: 12840, week_words: 2315, dictations: 412, total_ms: 5_400_000, avg_wpm: 142.7,
    current_streak: 4, longest_streak: 11, typing_wpm: 40, saved_minutes: 231,
    top_apps: [{ app: "Slack", words: 6120 }, { app: "Visual Studio Code", words: 3011 }, { app: "", words: 90 }],
    last7: [120, 0, 540, 300, 780, 210, 365].map((words, i) => ({ date: `2026-10-${22 + i}`, words })),
    since: "2026-08-02",
    // 18 Monday-first weeks ending this week; null = after today.
    // Sparse early on, busier lately, lighter weekends, a 4-day streak to today.
    heatmap: Array.from({ length: 126 }, (_, i) => {
      const r = ((i * 7919) % 101) / 101, weekend = i % 7 >= 5, busy = i / 126;
      const active = i >= 120 || r < (weekend ? 0.3 : 0.5 + 0.45 * busy);
      return {
        date: new Date(Date.UTC(2026, 5, 29 + i)).toISOString().slice(0, 10),
        words: i > 123 ? null : i === 119 || !active ? 0 : Math.round((weekend ? 120 : 260 + 900 * busy) * (0.3 + r)),
      };
    }),
    routes_7d: { pc: 41, server: 63, cloud: 0, unknown: 2 },
    fixes: { ai: 297, dictionary: 269, total: 566 },
  };
  let history = [
    { id: 6, ts: now - 10e3, app: "slack.exe", url: null, raw: "Rewrite the text so it reads clearly and concisely.", command: true, transform: "Polish",
      original: "so basically i think we should probably ship it on friday if nothing breaks",
      formatted: "I think we should ship on Friday if nothing breaks.", pasted: "I think we should ship on Friday if nothing breaks.", edited: null,
      duration_ms: 0, words: 10, lang: null, route: "cloud",
      final_text: "I think we should ship on Friday if nothing breaks.", ai_edited: false },
    { id: 5, ts: now - 20e3, app: "chrome.exe", url: null, raw: "can we move the review to thursday i want one more pass over the parakeet benchmarks before we share them",
      formatted: "Can we move the review to Thursday? I want one more pass over the Parakeet benchmarks before we share them.",
      pasted: "Can we move the review to Thursday? I want one more pass over the Parakeet benchmarks before we share them.", edited: null,
      duration_ms: 6200, words: 20, lang: "en", route: "pc",
      final_text: "Can we move the review to Thursday? I want one more pass over the Parakeet benchmarks before we share them.", ai_edited: true,
      has_audio: true, versions: [
        { n: 0, ts: now - 20e3, route: "pc", text: "Can we move the review to Thursday? I want one more pass over the parakeet bench marks before we share them." },
        { n: 1, ts: now - 15e3, route: "server", text: "Can we move the review to Thursday? I want one more pass over the Parakeet benchmarks before we share them." },
      ] },
    { id: 4, ts: now - 30 * 60e3, app: "code.exe", url: null, raw: "ship the hands free fix first then the clipboard restore",
      formatted: null, pasted: "Ship the hands-free fix first, then the clipboard restore.", edited: null,
      duration_ms: 3100, words: 10, lang: "en", route: "cloud", final_text: "Ship the hands-free fix first, then the clipboard restore.", ai_edited: false,
      llm_model: "example-cleanup-8b", level: "medium", style: "formal", total_ms: 5900,
      cleanup: "cloud:llm_timeout:4520", cleanup_label: "AI cleanup timed out after 4.5 s — rules used" },
    { id: 3, ts: now - 60e3, app: "outlook.exe", url: null, raw: "um so i think we should uh meet tomorrow at three",
      formatted: "I think we should meet tomorrow at 3.", pasted: "I think we should meet tomorrow at 3.", edited: null,
      duration_ms: 4100, words: 8, lang: "en", route: "server", final_text: "I think we should meet tomorrow at 3.", ai_edited: true,
      has_audio: true, versions: [] },
    { id: 2, ts: now - 3600e3, app: "slack.exe", url: null, raw: "i use cora note daily",
      formatted: null, pasted: "I use cora note daily", edited: "I use Korra Note daily",
      duration_ms: 2000, words: 5, lang: "en", route: "pc", final_text: "I use cora note daily", ai_edited: false },
    { id: 1, ts: now - 86400e3 * 2, app: "notepad.exe", url: null, raw: "hello world", formatted: null, pasted: null,
      edited: null, duration_ms: 900, words: 2, lang: "en", route: null, final_text: "hello world", ai_edited: false },
  ];
  // ?failed=1: dictations that failed (D246), one with its recording gone.
  if (new URLSearchParams(location.search).get("failed") === "1") {
    const failed = { url: null, raw: "", formatted: null, pasted: null, edited: null, words: 0, lang: null, route: null, final_text: "", ai_edited: false, versions: [], level: "medium" };
    history.unshift(
      { ...failed, id: 8, ts: now - 2e3, app: "slack.exe", duration_ms: 5400, has_audio: true, error: "Speech to text is set to the Murmur server, which can't be reached." },
      { ...failed, id: 7, ts: now - 5e3, app: "outlook.exe", duration_ms: 3200, has_audio: false, error: "It took too long." },
    );
  }
  let recentApps = ["slack.exe", "notepad.exe", "whatsapp.exe", "acme-crm.exe"];
  const defaults = [
    { key: "olk", exe: "olk.exe", name: "Outlook", default_bucket: "email" },
    { key: "slack", exe: "slack.exe", name: "Slack", default_bucket: "work" },
    { key: "telegram", exe: "telegram.exe", name: "Telegram", default_bucket: "personal" },
    { key: "whatsapp", exe: "whatsapp.exe", name: "WhatsApp", default_bucket: "personal" },
    { key: "element", exe: "element.exe", name: "Element", default_bucket: "personal" },
    { key: "line", exe: "line.exe", name: "LINE", default_bucket: "personal" },
  ];
  let suggestions = [{ word: "Korra Note", heard: "cora note", app: "slack.exe", ts: now, count: 2 }];
  // ?sugg=2: a second suggestion, so "Dismiss all" shows.
  if (new URLSearchParams(location.search).get("sugg") === "2") suggestions.push({ word: "Zentrix", heard: "zen tricks", app: "notepad.exe", ts: now, count: 1 });
  const listeners = {};
  const debugLog = { enabled: false, count: 12 };
  // ?onboard=1: a fresh install (onboarded false, no server, no model yet):
  // first-run setup opens over the shell. Saving a model location
  // "loads" it: a path containing "missing" is not found, anything else is ready.
  const onboard = new URLSearchParams(location.search).get("onboard") === "1";
  let modelStatus = { state: "ready", path: "C:\\Users\\u\\AppData\\Roaming\\Murmur\\models\\ggml-base.bin", load_ms: 312 };
  if (onboard) {
    prefs.onboarded = false;
    prefs.llm_enabled = false;
    // functions::migrate: no server set up, so speech is on this PC.
    if (fns.speech === "server") fns.speech = "device";
    dev = { ...dev, host: "", token: "", allow_server: true };
    or.notice = null;
    modelStatus = { state: "missing", path: "C:\\Users\\u\\AppData\\Roaming\\Murmur\\models\\ggml-base.bin" };
  }
  // updates::View, synthetic notes.
  const UPDATES = {
    available: { notes: ["Ask a question about a meeting on its new Ask tab, and the answer stays with it.", "A search box on the Meetings page.", "The speaker labels can have names."] },
    downloading: { percent: 42 },
    dictation: { state: "waiting", busy: "dictation" },
    meeting: { state: "waiting", busy: "meeting" },
    installing: {},
    failed: { error: "The Murmur server can't be reached." },
  };
  const updateState = new URLSearchParams(location.search).get("update");
  let updateView = updateState ? { state: updateState, version: "2.7.0", ...UPDATES[updateState] } : null;
  const showUpdate = (v) => window.__emit("update:changed", (updateView = v));
  // ?upgrade=1: a file from 1.x, "What's new in Murmur 2.0" not seen yet (D181).
  if (new URLSearchParams(location.search).get("upgrade") === "1") prefs.whats_new_2 = true;
  // ?plugins=1: two saved plugins (check_plugins_graph.py): trigger → AI →
  // webhook (in the old row-of-boxes automatic layout), and one whose Speech to text also goes to its output.
  if (new URLSearchParams(location.search).get("plugins") === "1") {
    const ai = (next) => ({ id: "ai", kind: "interpret", prompt: "A task.", fields: [{ name: "title" }, { name: "due" }, { name: "list" }], next });
    prefs.voice_actions = {
      v: 1,
      items: [
        { id: "va_a", name: "Add a task", enabled: true, trigger: { kind: "hold", chord: "Ctrl+Win+T" }, entry: ["ai"], layout: { ai: { x: 464, y: 0 }, send: { x: 696, y: 0 } },
          steps: [ai(["send"]), { id: "send", kind: "webhook", url: "https://hooks.example.com/tasks", next: [] }] },
        { id: "va_b", name: "Note and paste", enabled: false, trigger: { kind: "hold", chord: "Ctrl+Win+N" }, entry: ["ai", "send"],
          steps: [ai(["send"]), { id: "send", kind: "script", path: "C:\\tools\\note.py", next: [] }] },
      ],
    };
  }
  // ?plugins=popup: one plugin, trigger → AI → Show in a pop-up (check_plugin_popup.py).
  if (new URLSearchParams(location.search).get("plugins") === "popup") {
    prefs.voice_actions = {
      v: 1,
      items: [
        { id: "va_p", name: "Read a task", enabled: true, trigger: { kind: "hold", chord: "Ctrl+Win+R" }, entry: ["ai"],
          steps: [{ id: "ai", kind: "interpret", prompt: "A task.", fields: [{ name: "title" }, { name: "due" }], next: ["show"] },
                  { id: "show", kind: "popup", next: [] }] },
      ],
    };
  }
  // ?plugins=meeting: two plugins that start when a meeting ends (D217), one
  // sent and one not run after the newest meeting, and two with a shortcut,
  // the last with a webhook Body (check_plugin_meeting.py).
  if (new URLSearchParams(location.search).get("plugins") === "meeting") {
    const out = (kind, extra) => ({ id: "send", kind, next: [], ...extra });
    prefs.voice_actions = {
      v: 1,
      items: [
        { id: "va_m1", name: "Minutes to the archive", enabled: true, trigger: { kind: "meeting_end" }, entry: ["send"],
          steps: [out("webhook", { url: "https://hooks.example.com/in", body: '{"title": "{{fields.meeting.title}}", "notes": "{{text}}"}' })] },
        { id: "va_m2", name: "File the transcript", enabled: true, trigger: { kind: "meeting_end" }, entry: ["send"], steps: [out("script", { path: "C:\\tools\\file.py" })] },
        { id: "va_m3", name: "Quick note", enabled: true, trigger: { kind: "hold", chord: "Ctrl+Alt+N" }, entry: ["send"], steps: [out("paste", {})] },
        { id: "va_m4", name: "Log it", enabled: true, trigger: { kind: "hold", chord: "Ctrl+Alt+L" }, entry: ["send"],
          steps: [out("webhook", { url: "https://hooks.example.com/log", body: '{"note": "{{text}}"}' })] },
      ],
    };
  }
  // ?plugins=selection: one selected-text plugin (D189), Polish as rev 14
  // migrates it: trigger → AI → paste over the selection, and the
  // migration's notice.
  if (new URLSearchParams(location.search).get("plugins") === "selection") {
    prefs.plugins_notice = "Your transforms are plugins now: select text and press the same shortcut. Prompt Builder has no shortcut: Win+Shift+W is another shortcut's.";
    prefs.voice_actions = {
      v: 1,
      items: [
        { id: "va_tf_polish", name: "Polish", enabled: true, template: "polish", runs_on: "selection", trigger: { kind: "hold", chord: "Win+Shift+Q" }, entry: ["ai"],
          steps: [{ id: "ai", kind: "interpret", prompt: "Polish this text: make it clearer and more concise.", fields: [{ name: "text", hint: "the rewritten text" }], next: ["paste"] },
                  { id: "paste", kind: "paste", next: [] }] },
      ],
    };
  }
  // ?plugins=cards: one plugin per card case on the Plugins page: each output
  // kind, an AI step, several outputs, one switched off, one that still
  // needs a URL, a long name and a long shortcut.
  // ?plugins=icons: the same, four with their own icon (D191) and one with
  // an id this build doesn't have (shows its output's icon).
  if (["cards", "icons"].includes(new URLSearchParams(location.search).get("plugins"))) {
    const out = (kind, extra = {}) => ({ id: kind, kind, next: [], ...extra });
    const ai = (next) => ({ id: "ai", kind: "interpret", prompt: "A task.", fields: [{ name: "title" }], next });
    const hold = (chord) => ({ kind: "hold", chord });
    prefs.voice_actions = {
      v: 1,
      items: [
        { id: "va_c1", name: "Add a task", enabled: true, trigger: hold("Ctrl+Alt+Q"), entry: ["ai"], steps: [ai(["script"]), out("script", { path: "C:\\tools\\task.py" })] },
        { id: "va_c2", name: "Start coding agent", enabled: true, trigger: hold("Ctrl+Alt+W"), entry: ["script"], steps: [out("script", { path: "C:\\tools\\agent.py" })] },
        { id: "va_c3", name: "Journal entry", enabled: false, trigger: hold("Ctrl+Alt+E"), entry: ["popup"], steps: [out("popup")] },
        { id: "va_c4", name: "Paste and log", enabled: true, trigger: hold("Ctrl+Alt+L"), entry: ["paste", "webhook"], steps: [out("paste"), out("webhook", { url: "https://hooks.example.com/log" })] },
        { id: "va_c5", name: "Send to the team channel", enabled: true, trigger: hold("Ctrl+Alt+T"), entry: ["webhook"], steps: [out("webhook", { url: "" })] },
        { id: "va_c6", name: "A plugin with a rather long name to show", enabled: true, trigger: hold("Ctrl+Shift+Alt+Win+F12"), entry: ["ai"], steps: [ai(["paste"]), out("paste")] },
      ],
    };
    if (new URLSearchParams(location.search).get("plugins") === "icons") {
      const icons = ["task_alt", "", "edit_note", "share", "forum", "from_a_newer_list"];
      prefs.voice_actions.items.forEach((a, i) => icons[i] && (a.icon = icons[i]));
    }
  }
  const MODELS = "C:\\Users\\u\\AppData\\Roaming\\Murmur\\models\\";
  // ?whisper=turbo: a whisper file the user chose that is not whisper base,
  // on a PC whose speech runs on the server with this PC kept cold (D24
  // keep_local_warm off): the slot was never loaded, so get_model_status
  // reports it idle with the file the prefs point at (core_adapter::idle_status).
  if (new URLSearchParams(location.search).get("whisper") === "turbo") {
    prefs.model_path = MODELS + "ggml-large-v3-turbo.bin";
    dev = { ...dev, keep_local_warm: false };
    modelStatus = { state: "idle", path: prefs.model_path };
  }
  // ?whisper=own: Parakeet in use, and a Whisper file of the user's own (not
  // in the catalogue) that nothing has checked: setup must not call it installed.
  if (new URLSearchParams(location.search).get("whisper") === "own") {
    prefs.asr_engine = "parakeet";
    prefs.model_path = "D:\\own\\ggml-custom.bin";
  }
  // ?cleanup=server: AI cleanup runs on the Murmur server (first in the D36 order).
  if (new URLSearchParams(location.search).get("cleanup") === "server") {
    fns.cleanup = "server";
    or.cleanup.engines = [{ route: "server", enabled: true }, { route: "local", enabled: true }, { route: "cloud", enabled: false }];
  }
  const hf = (repo, rev, name, size, sha256) => ({ name, url: `https://huggingface.co/${repo}/resolve/${rev}/${name}`, size, sha256 });
  const PK = ["csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8", "1ab9323565ddb038682214b292f588070a538ce2"];
  const WH = ["ggerganov/whisper.cpp", "5359861c739e955e79d9a303bcbc70fb988958b1"];
  const ZH = ["ivrit-ai/zipformer2-66m-streaming-he", "ee769a2a13b887f91572eec349458bfb0fe79e7a"];
  const PH = ["krut42/voice-parakeet-he-int8", "39de3b473bed626c7796c156d71adc66161ebfe1"];
  const IV = ["tagidu/ivrit-whisper-large-v3-turbo-ggml-quantized", "540d7736f31952a65efbdff0dc41e2b4b086a197"];
  const Q05 = ["Qwen/Qwen2.5-0.5B-Instruct-GGUF", "9217f5db79a29953eb74d5343926648285ec7e67"];
  const Q15 = ["Qwen/Qwen2.5-1.5B-Instruct-GGUF", "91cad51170dc346986eccefdc2dd33a9da36ead9"];
  const L3B = ["bartowski/Llama-3.2-3B-Instruct-GGUF", "5ab33fa94d1d04e903623ae72c95d1696f09f9e8"];
  const SPK = ["nvidia/Nemotron-3-Diarization", "52a432672732425e4c19765b9fec9b5810e6f4ba"];
  // H6: the language-ID model comes with each Hebrew model (models folder).
  const LID = { ...hf("ggerganov/whisper.cpp", "5359861c739e955e79d9a303bcbc70fb988958b1", "ggml-tiny-q5_1.bin", 32152673, "8187…"), extra: true };
  const zh = (name, size, sha) => ({ ...hf(...ZH, name, size, sha), url: `https://huggingface.co/${ZH[0]}/resolve/${ZH[1]}/sherpa-onnx/${name}` });
  const dlCatalog = [
    { id: "parakeet-tdt-0.6b-v2-int8", title: "Parakeet TDT 0.6B", desc: "English · fastest", engine: "parakeet", recommended: true, size: 661190513,
      page: "https://huggingface.co/" + PK[0], dest: MODELS + "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8", available: true,
      files: [hf(...PK, "encoder.int8.onnx", 652184296, "a32b…"), hf(...PK, "decoder.int8.onnx", 7257753, "b6bb…"), hf(...PK, "joiner.int8.onnx", 1739080, "7946…"), hf(...PK, "tokens.txt", 9384, "ec18…")] },
    { id: "whisper-base", title: "Whisper base", desc: "Many languages", engine: "whisper", recommended: false, size: 147951465,
      page: "https://huggingface.co/" + WH[0], dest: MODELS + "ggml-base.bin", available: true, files: [hf(...WH, "ggml-base.bin", 147951465, "60ed…")] },
    { id: "whisper-small-q5_1", title: "Whisper small", desc: "Many languages · more accurate, slower", engine: "whisper", recommended: false, size: 190085487,
      page: "https://huggingface.co/" + WH[0], dest: MODELS + "ggml-small-q5_1.bin", available: true, files: [hf(...WH, "ggml-small-q5_1.bin", 190085487, "ae85…")] },
    // D33 Hebrew route models (src/model_download.rs).
    { id: "zipformer-he-int8", title: "Zipformer Hebrew", desc: "Hebrew · recommended, small and fast", engine: "sherpa_online", recommended: true, size: 72316960 + 32152673,
      language: "he", license: "CC-BY-4.0 · Yakov Kolani / ivrit.ai",
      page: "https://huggingface.co/" + ZH[0], dest: MODELS + "zipformer2-66m-streaming-he-int8", available: true,
      files: [zh("encoder.int8.onnx", 70478964, "6c6f…"), zh("decoder.int8.onnx", 1049105, "feb0…"), zh("joiner.int8.onnx", 771805, "1d2c…"), zh("tokens.txt", 17086, "e4eb…"), LID] },
    { id: "parakeet-tdt-0.6b-v3-he-int8", title: "Parakeet Hebrew", desc: "Hebrew · larger alternative", engine: "parakeet", recommended: false, size: 672825290 + 32152673,
      language: "he", license: "CC-BY-4.0 · krut42, based on thewh1teagle/parakeet-tdt-0.6b-v3-he",
      page: "https://huggingface.co/" + PH[0], dest: MODELS + "parakeet-tdt-0.6b-v3-he-int8", available: true,
      files: [hf(...PH, "encoder.int8.onnx", 653215173, "7eaf…"), hf(...PH, "decoder.int8.onnx", 12494234, "3a1d…"), hf(...PH, "joiner.int8.onnx", 7008293, "056c…"), hf(...PH, "tokens.txt", 107590, "55a9…"), LID] },
    // The GPU pick for Hebrew (docs/findings/2026-10-31-laptop-model-setup.md).
    { id: "ivrit-whisper-large-v3-turbo-q5_0", title: "ivrit.ai Whisper turbo", desc: "Hebrew · most accurate · needs a GPU (Vulkan); slow on the CPU", engine: "whisper", recommended: false, recommended_gpu: true, size: 574041195 + 32152673,
      language: "he", license: "Apache-2.0 · ivrit.ai (ivrit-ai/whisper-large-v3-turbo); q5_0 by Tagidu",
      page: "https://huggingface.co/" + IV[0], dest: MODELS + "ggml-ivrit-large-v3-turbo-q5_0.bin", available: true,
      files: [hf(...IV, "ggml-ivrit-large-v3-turbo-q5_0.bin", 574041195, "6c1d…"), LID] },
    // AI cleanup models (engine "llm", docs/findings/2026-10-30-cleanup-model-pins.md).
    { id: "qwen2.5-0.5b-instruct-q4_k_m", title: "Qwen2.5 0.5B Instruct", desc: "Fastest · misses many fixes", engine: "llm", recommended: false, recommended_gpu: false, size: 491400032,
      page: "https://huggingface.co/" + Q05[0], dest: MODELS + "qwen2.5-0.5b-instruct-q4_k_m.gguf", available: true,
      files: [hf(...Q05, "qwen2.5-0.5b-instruct-q4_k_m.gguf", 491400032, "74a4…")] },
    { id: "qwen2.5-1.5b-instruct-q4_k_m", title: "Qwen2.5 1.5B Instruct", desc: "The default · the pick without a GPU (about 1 s on a laptop CPU)", engine: "llm", recommended: true, recommended_gpu: false, size: 1117320736,
      page: "https://huggingface.co/" + Q15[0], dest: MODELS + "qwen2.5-1.5b-instruct-q4_k_m.gguf", available: true,
      files: [hf(...Q15, "qwen2.5-1.5b-instruct-q4_k_m.gguf", 1117320736, "6a1a…")] },
    // The GPU pick (docs/findings/2026-10-30-laptop-model-benchmark.md).
    { id: "llama-3.2-3b-instruct-q4_k_m", title: "Llama 3.2 3B Instruct", desc: "Most accurate · needs a GPU (Vulkan); slow on the CPU", engine: "llm", recommended: false, recommended_gpu: true, size: 2019377696,
      license: "Llama 3.2 Community License · Built with Llama",
      page: "https://huggingface.co/" + L3B[0], dest: MODELS + "Llama-3.2-3B-Instruct-Q4_K_M.gguf", available: true,
      files: [hf(...L3B, "Llama-3.2-3B-Instruct-Q4_K_M.gguf", 2019377696, "6c1a…")] },
    // Speaker labels in meetings (D223).
    { id: "nemotron-3-diarization-q8_0", title: "Nemotron speaker labels", desc: "Speaker 1, 2, 3 in meetings", engine: "speakers", recommended: false, size: 107012128,
      license: "OpenMDW-1.1 · NVIDIA (nvidia/Nemotron-3-Diarization)",
      page: "https://huggingface.co/" + SPK[0], dest: MODELS + "Nemotron-3-Diarization.q8_0.gguf", available: true,
      files: [hf(...SPK, "Nemotron-3-Diarization.q8_0.gguf", 107012128, "0845…")] },
  ];
  // The Hebrew model's load state (`model:hebrew`): null = none chosen.
  const heDir = { zipformer: "zipformer-he-int8", parakeet_he: "parakeet-tdt-0.6b-v3-he-int8", ivrit_turbo: "ivrit-whisper-large-v3-turbo-q5_0" };
  // Where whisper runs (`whisper_backend`): set window.__whisperBackend before the page loads; default: a CPU-only PC.
  const whisperBackend = () => window.__whisperBackend || { gpu: false, backend: "CPU", device: "CPU", plugin: null, error: "murmur_whisper_vulkan.dll not found" };
  let heStatus = null;
  const loadHebrew = () => {
    const c = dlCatalog.find((x) => x.id === heDir[prefs.hebrew_model]);
    if (!c) { heStatus = null; window.__emit?.("model:hebrew", heStatus); return; }
    const wb = whisperBackend();
    const backend = c.engine === "whisper" ? { backend: wb.backend, device: wb.device } : { backend: "CPU", device: "CPU" };
    heStatus = dlInstalled.has(c.id) ? { state: "ready", path: c.dest, load_ms: 410, backend } : { state: "missing", path: c.dest, engine: c.engine };
    window.__emit?.("model:hebrew", heStatus);
  };
  // ?he=nolid: Zipformer Hebrew downloaded before the language-ID model came with it.
  const heParam = new URLSearchParams(location.search).get("he");
  const dlInstalled = new Set(onboard ? [] : heParam === "nolid" ? ["whisper-base", "zipformer-he-int8"] : ["whisper-base"]);
  let lidPresent = false;
  // ?nodl=1: a client-only build (no downloader): nothing is `available`,
  // every model is still `importable` (model_import, no network).
  const noDl = new URLSearchParams(location.search).get("nodl") === "1";
  // ?server=1: a server is set (D41); `server_models` lists its library.
  // ?server=err: set, but its library can't be read. In setup (?onboard=1)
  // a server is set once an address is saved. With one set, the catalogue
  // downloads from it (`from_server`) unless "Download from" is Hugging
  // Face (D79, server_library::catalog_for).
  const serverParam = new URLSearchParams(location.search).get("server");
  const serverSet = () => serverParam === "1" || serverParam === "err" || (onboard && !!dev.host);
  const fromServer = () => serverSet() && prefs.model_source !== "huggingface";
  const view = (c) => {
    const installed = dlInstalled.has(c.id);
    const srv = fromServer();
    const base = { ...c, available: srv || (c.available && !noDl), importable: true, ...(srv ? { from_server: true } : {}) };
    if (!c.language) return { ...base, installed, complete: installed, missing: installed ? 0 : c.size };
    const lid = lidPresent ? 0 : LID.size;
    return { ...base, installed, complete: installed && lidPresent, missing: installed ? lid : c.size - LID.size + lid };
  };
  loadHebrew();
  let dlRunning = null;
  // The server's library (server_library::views): catalogue copies, custom
  // models with a slot, and ones the app can't use (with the reason).
  const SRV = MODELS + "server\\";
  const srvLib = [
    { id: "whisper-base", title: "Whisper base", kind: "stt", engine: "whisper", catalogue_id: "whisper-base", size: 147951465, files: 1, slot: "stt_whisper" },
    { id: "qwen15", title: "Qwen 2.5 1.5B (cleanup)", kind: "llm", engine: "gguf", catalogue_id: "qwen2.5-1.5b-instruct-q4_k_m", size: 1117320736, files: 1, slot: "llm" },
    { id: "whisper-large-he", title: "Whisper large (my Hebrew fine-tune)", kind: "stt", engine: "whisper", size: 1080000000, files: 1, slot: "stt_whisper", file: "ggml-large-he.bin" },
    { id: "zipformer-he-v2", title: "Zipformer Hebrew v2", kind: "hebrew", language: "he", engine: "sherpa_online", size: 75000000, files: 4, slot: "hebrew_zipformer" },
    { id: "tiny-lid", title: "Whisper tiny (language detection)", kind: "lid", engine: "whisper", size: 32152673, files: 1, slot: "lid", file: "ggml-tiny-q5_1.bin" },
    { id: "silero", title: "Silero VAD", kind: "vad", engine: "silero", size: 2300000, files: 1, reason: "this app has no slot for a voice-activity model" },
    { id: "ct2-medium", title: "Whisper medium (CTranslate2)", kind: "stt", engine: "ctranslate2", size: 1500000000, files: 3, reason: "this app can't load the ctranslate2 engine" },
  ];
  const srvInstalled = new Set();
  const srvDest = (m) => {
    if (m.catalogue_id) return dlCatalog.find((c) => c.id === m.catalogue_id)?.dest ?? "";
    return SRV + m.id + (m.file ? "\\" + m.file : "");
  };
  const srvInUse = (m, dest) => {
    switch (m.slot) {
      case "stt_whisper": return prefs.asr_engine === "whisper" && (prefs.model_path || MODELS + "ggml-base.bin") === dest;
      case "llm": return Boolean(prefs.llm_enabled) && (prefs.llm_model_path || MODELS + "qwen2.5-1.5b-instruct-q4_k_m.gguf") === dest;
      case "hebrew_zipformer": return prefs.hebrew_model === "zipformer" && prefs.hebrew_model_dir === dest;
      case "hebrew_whisper": return prefs.hebrew_model === "ivrit_turbo" && prefs.hebrew_model_dir === dest;
      case "lid": return prefs.lid_model_path === dest;
      default: return false;
    }
  };
  const srvView = (m) => {
    const dest = m.slot ? srvDest(m) : SRV + m.id;
    const installed = Boolean(m.slot) && (m.catalogue_id ? dlInstalled.has(m.catalogue_id) : srvInstalled.has(m.id));
    const { file, ...rest } = m;
    return { ...rest, dest, installed, in_use: installed && srvInUse(m, dest) };
  };
  // After a download or import: the same prefs as the backend's apply_to.
  // `lid: false`: an import without the Hebrew models' language-ID extra.
  const installDone = (c, ev, { lid = true } = {}) => {
    const id = c.id;
    dlInstalled.add(id);
    const path = c.dest;
    if (c.language) {
      if (lid) lidPresent = true;
      // A Hebrew model becomes the Hebrew route; the default stays.
      prefs = { ...prefs, hebrew_model: { sherpa_online: "zipformer", parakeet: "parakeet_he", whisper: "ivrit_turbo" }[c.engine], hebrew_model_dir: null };
      ev("done", { path });
      loadHebrew();
      return;
    }
    if (c.engine === "llm") {
      // A cleanup model turns local cleanup on with that file.
      prefs = { ...prefs, llm_enabled: true, llm_model_path: path };
      ev("done", { path });
      window.__emit("llm:status", { state: "loading", path });
      const b = window.__llmBackend || { gpu: false, backend: "CPU", device: "CPU" };
      setTimeout(() => window.__emit("llm:status", { state: "ready", path, load_ms: 700, plugin: b.gpu ? "murmur_llm_vulkan.dll" : "murmur_llm.dll", backend: { backend: b.backend, device: b.device } }), 150);
      return;
    }
    if (c.engine === "speakers") { ev("done", { path }); return; }
    prefs = c.engine === "parakeet" ? { ...prefs, asr_engine: "parakeet", parakeet_model_dir: path } : { ...prefs, asr_engine: "whisper", model_path: path };
    modelStatus = { state: "loading", path };
    ev("done", { path });
    window.__emit("model:status", modelStatus);
    setTimeout(() => { modelStatus = { state: "ready", path, load_ms: 900 }; window.__emit("model:status", modelStatus); }, 150);
  };
  const modelKey = (p) => [p.asr_engine, p.model_path, p.parakeet_model_dir].join("|");
  const debugView = () => ({ enabled: debugLog.enabled, count: debugLog.count, path: "C:\\Users\\u\\AppData\\Roaming\\Murmur\\debug\\dictations.jsonl", stats: { written: 0, dropped: 0, write_errors: 0 } });
  // Notes as the app window sees them (list / create / pin / open only:
  // the text is the notes window's, mock-scratchpad.js). Opened ids land in
  // window.__opened.
  let notes = [
    { id: "scratchpad", title: "Quick note", preview: "Call the plumber back", words: 4, created_ms: now - 864e5 * 9, updated_ms: now - 3600e3, pinned: false, quick: true },
    { id: "note-1", title: "Release checklist", preview: "Bump VERSION, run check-build-matrix, tag, write the changelog entry and attach the installers", words: 24, created_ms: now - 864e5 * 3, updated_ms: now - 600e3, pinned: true, quick: false },
    { id: "note-2", title: "Reply to Sam", preview: "Thursday at 3 works. I'll bring the slides and the latest numbers.", words: 15, created_ms: now - 864e5 * 2, updated_ms: now - 864e5, pinned: false, quick: false },
    { id: "note-3", title: "Ideas", preview: "Per-app engine choice? Push-to-talk on the mouse side button.", words: 11, created_ms: now - 864e5 * 8, updated_ms: now - 864e5 * 8, pinned: false, quick: false },
  ];
  let noteSeq = 4;
  // D216: murmur_core::summary::default_prompt() and MAX_PROMPT_CHARS.
  const SUMMARY_PROMPT = `<one or two sentences: what the meeting was about and its outcome>

Key points:
- <the main facts, numbers and arguments>

Decisions:
- <what was agreed or decided>

Open questions:
- <what was raised but not settled>

Leave out a section (its heading too) that would be empty. Scale the length with the meeting: a short call gets a sentence and a few lines, a long one at most about 6 lines per section. Say each thing once, in the section it fits best. A task is only what someone agreed to do or was asked to do; one left without an owner is an open question. Its owner is the name said in the meeting, else Me or Others from the labels; without labels or a name, write the task with no owner. Plain text only: no bold, no # headings.`;
  const SUMMARY_PROMPT_MAX = 1500;
  let meetingView = { recording: null, transcribing: null, queued: 0, warning: "" };
  let meetings = [
    { id: "m2", started_ms: now - 3600e3, duration_ms: 1520e3, app: "teams.exe", status: "done", has_audio: true, routes: { remote: 7, local: 1 }, turns: [
      { speaker: "me", start_ms: 1000, end_ms: 4000, text: "Thanks for joining, let's go over the release plan." },
      { speaker: "others", start_ms: 5200, end_ms: 9800, text: "Sounds good. The installer build is ready for testing." },
      { speaker: "me", start_ms: 12000, end_ms: 15000, text: "Great, I'll try it on the laptop tonight." },
    ], summary: { v: 1, status: "done", text: "The release plan was reviewed; the installer build is ready for testing.", action_items: ["Me: try the installer on the laptop tonight", "Others: share the test notes by Monday"], language: "en", engine: "server", made_ms: now - 3500e3 } },
    // Transcribed before summaries existed: the page offers "Summarise".
    { id: "m0", started_ms: now - 864e5, duration_ms: 300e3, app: null, status: "done", has_audio: false, routes: { local: 10 }, turns: [
      { speaker: "others", start_ms: 800, end_ms: 3600, text: "Can you send the budget sheet before Friday?" },
      { speaker: "me", start_ms: 4000, end_ms: 6000, text: "Sure, I'll send it tomorrow." },
    ] },
    // The summary failed: the Summary tab says why and offers Regenerate.
    { id: "m3", started_ms: now - 864e5 * 1.5, duration_ms: 95e3, app: "webex.exe", status: "done", has_audio: false, routes: { remote: 3 }, turns: [
      { speaker: "me", start_ms: 500, end_ms: 2500, text: "Quick check on the office move date." },
    ], summary: { v: 1, status: "failed", text: "", action_items: [], engine: "server", error: "the server did not answer", made_ms: now - 864e5 * 1.5 } },
    { id: "m1", started_ms: now - 864e5 * 2, duration_ms: 610e3, app: null, status: "failed", error: "speech model not found", has_audio: true, turns: [] },
  ];
  // ?meetings=0: a fresh install, nothing recorded yet (D136).
  if (new URLSearchParams(location.search).get("meetings") === "0") meetings = [];
  // ?meetings=search: a long meeting to search in, on top of the others.
  if (new URLSearchParams(location.search).get("meetings") === "search") {
    const lines = ["We looked at the numbers for the spring fair.", "Can you book the hall for the evening?", "The posters are at the printer.", "שָׁלוֹם, הַפְּגִישָׁה מָחָר בַּבֹּקֶר.", "Type <b>fair</b> & (a+b)* in the form."];
    meetings.unshift({ id: "m5", started_ms: now - 600e3, duration_ms: 540e3, app: "zoom.exe", status: "done", has_audio: true, title: "Spring fair", language: "auto", routes: { local: 60 },
      turns: Array.from({ length: 60 }, (_, i) => ({ speaker: i % 2 ? "others" : "me", start_ms: i * 9000, end_ms: i * 9000 + 8000, text: i === 41 ? "The lantern order came in, so the lantern walk is on." : lines[i % 5] })),
      summary: { v: 1, status: "done", text: "The team planned the spring fair and a lantern walk.", action_items: ["Others: ask the orchestra for a quote"], language: "en", engine: "local", made_ms: now - 500e3 } });
  }
  // ?meetings=speakers: a call of four, the others told apart (D223).
  if (new URLSearchParams(location.search).get("meetings") === "speakers") {
    const said = [[0, "Morning, everyone. Shall we start with the open day?"], [1, "Yes. The hall is booked for the ninth."], [2, "I can bring the chairs, about forty of them."], [3, "Do we need a permit for the food stall?"], [0, "Good question. Who can ask the town office?"], [3, "I will, on Monday."], [9, "Great."], [1, "Then I'll print the posters once we know."]];
    meetings.unshift({ id: "m6", started_ms: now - 900e3, duration_ms: 1520e3, app: "zoom.exe", status: "done", has_audio: true, title: "Open day planning", language: "auto", routes: { local: 8 },
      turns: said.map(([v, text], i) => ({ speaker: v ? "others" : "me", ...(v && v < 9 ? { voice: v } : {}), start_ms: 2000 + i * 7000, end_ms: 8000 + i * 7000, text })),
      summary: { v: 1, status: "done", text: "The open day is on the ninth; the food stall may need a permit.", action_items: ["Speaker 2: bring forty chairs", "Speaker 3: ask the town office about a permit on Monday", "Speaker 1: print the posters"], language: "en", engine: "local", made_ms: now - 800e3 } });
  }
  window.__opened = [];
  let stopAsking = null;
  // ?meetings=blank: noise only, nothing was recognised.
  if (new URLSearchParams(location.search).get("meetings") === "blank") {
    meetings.unshift({ id: "m7", started_ms: now - 700e3, duration_ms: 45e3, app: "zoom.exe", status: "done", has_audio: true, language: "auto", routes: { remote: 3 }, turns: [] });
  }
  // meetings::store::title_of, roughly: the user's, else the summary's first words.
  const meetingTitle = (m) => m.title || (m.summary?.status === "done" ? m.summary.text.split(/[.!?;:\n]/)[0].split(/\s+/).slice(0, 6).join(" ") : "");
  const noteOrder = (a, b) => b.pinned - a.pinned || b.updated_ms - a.updated_ms || (a.id < b.id ? -1 : 1);
  const cmds = {
    note_list: ({ query }) => {
      const q = (query || "").trim().toLowerCase();
      return notes.filter((n) => !q || (n.title + "\n" + n.preview).toLowerCase().includes(q)).sort(noteOrder).map((n) => ({ ...n }));
    },
    note_create: () => {
      const id = `note-${noteSeq++}`;
      notes.push({ id, title: "Untitled", preview: "", words: 0, created_ms: Date.now(), updated_ms: Date.now(), pinned: false, quick: false });
      return id;
    },
    note_delete: ({ id }) => {
      if (id === "scratchpad") throw "the Quick note cannot be deleted (use Clear)";
      notes = notes.filter((n) => n.id !== id);
    },
    note_set_pinned: ({ id, pinned }) => {
      const n = notes.find((x) => x.id === id);
      if (!n) throw `no note "${id}"`;
      n.pinned = pinned;
    },
    note_open: ({ id }) => {
      if (!/^[a-z0-9_-]{1,64}$/.test(id)) throw `"${id}" is not a note id`;
      window.__opened.push(id);
    },
    // Notetaker (D45): synthetic meetings, newest first.
    meeting_state: () => ({ ...meetingView }),
    meeting_list: ({ query }) => meetings.filter((m) => {
      const fold = (t) => t.replace(/[\u0591-\u05BD\u05BF\u05C1\u05C2\u05C4\u05C5\u05C7]/g, "").toLowerCase();
      return [meetingTitle(m), ...m.turns.map((t) => t.text), ...Object.values(m.speaker_names ?? {}), m.summary?.text ?? "", ...(m.summary?.action_items ?? []), ...(m.questions ?? []).flatMap((q) => [q.question, q.answer])].some((t) => fold(t).includes(fold(query.trim())));
    }).map((m) => ({
      id: m.id, started_ms: m.started_ms, duration_ms: m.duration_ms, app: m.app ?? null, status: m.status,
      error: m.error ?? null, title: meetingTitle(m), turns: m.turns.length, preview: (m.turns[0]?.text ?? "").slice(0, 120), has_audio: m.has_audio,
      ...(m !== meetings[0] ? {} : { plugins: [
        { id: "va_m1", at_ms: Date.now() - 60_000, ok: true, text: "Sent to webhook" },
        { id: "va_m2", at_ms: Date.now() - 60_000, ok: false, text: "Didn't run: Meeting summaries are off" },
      ] }),
    })),
    meeting_get: ({ id }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "this meeting no longer exists";
      return { ...JSON.parse(JSON.stringify(m)), title: meetingTitle(m) || undefined };
    },
    meeting_rename: ({ id, title }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "no such meeting";
      m.title = title.trim() || undefined;
      window.__emit("meetings:changed", meetingView);
    },
    // D226: a speaker's name, `transcript::name_for` roughly.
    meeting_name_speaker: ({ id, voice, name }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "no such meeting";
      const n = name.replace(/[:<>\s]+/g, " ").trim().slice(0, 40);
      if (/^(me|others|speaker \d+)$/i.test(n) && n.toLowerCase() !== `speaker ${voice}`) throw `"${n}" is a label, not a name`;
      m.speaker_names = { ...m.speaker_names, [voice]: n };
      if (!n || n.toLowerCase() === `speaker ${voice}`) delete m.speaker_names[voice];
      if (!Object.keys(m.speaker_names).length) delete m.speaker_names;
      window.__emit("meetings:changed", meetingView);
    },
    // D221: the Context box.
    meeting_set_context: ({ id, context }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "no such meeting";
      m.context = context.trim() || undefined;
      window.__emit("meetings:changed", meetingView);
    },
    meeting_copy: ({ id }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "this meeting no longer exists";
      window.__copied = m.turns.map((t) => `${t.voice ? (m.speaker_names?.[t.voice] ?? `Speaker ${t.voice}`) : t.speaker === "me" ? "Me" : "Others"}: ${t.text}`).join("\n");
    },
    meeting_delete: ({ id }) => {
      const n = meetings.length;
      meetings = meetings.filter((x) => x.id !== id);
      return meetings.length < n;
    },
    meeting_retry: ({ id }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "this meeting no longer exists";
      m.status = "transcribing";
    },
    // D215: transcribe again in a language; the mock finishes after a moment.
    meeting_set_language: ({ id, language }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "no such meeting";
      if (!m.has_audio) throw "its recording was deleted";
      Object.assign(m, { language, status: "transcribing" });
      meetingView = { ...meetingView, transcribing: { id, percent: 40 } };
      window.__emit("meetings:changed", meetingView);
      setTimeout(() => {
        m.status = "done";
        delete m.speaker_names;
        meetingView = { ...meetingView, transcribing: null };
        window.__emit("meetings:changed", meetingView);
      }, 800);
    },
    // D53: Regenerate; the mock finishes it after a moment.
    meeting_summarise: ({ id }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "this meeting no longer exists";
      if (m.status !== "done") throw "this meeting has no transcript yet";
      m.summary = { ...(m.summary ?? { v: 1, text: "", action_items: [], made_ms: 0 }), status: "pending" };
      const context = m.context;
      meetingView = { ...meetingView, summarising: id };
      window.__emit("meetings:changed", meetingView);
      setTimeout(() => {
        m.summary = { ...m.summary, status: "done", text: m.summary.text || "A mock summary.", context, made_ms: Date.now() };
        meetingView = { ...meetingView, summarising: null };
        window.__emit("meetings:changed", meetingView);
      }, 800);
    },
    // D229: a question; window.__answers has the answers by question, and
    // window.__askFail the reason there is none (check_meeting_ask.py). With
    // window.__askSlow a cancelled one ends 300 ms later, its place free at once.
    meeting_ask: ({ id, question }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "no such meeting";
      if (stopAsking) throw "Another question is still being answered";
      const asking = (on) => {
        meetingView = { ...meetingView, asking: on };
        window.__emit("meetings:changed", meetingView);
      };
      asking(id);
      return new Promise((resolve, reject) => {
        const end = (settle, v) => {
          clearTimeout(timer);
          stopAsking = null;
          asking(null);
          settle(v);
        };
        const timer = setTimeout(() => {
          if (window.__askFail) return end(reject, window.__askFail);
          const q = { at_ms: Date.now(), question, answer: window.__answers?.[question] ?? "The meeting does not cover this." };
          m.questions = [...(m.questions ?? []), q];
          end(resolve, q);
        }, 800);
        const slow = window.__askSlow;
        stopAsking = () => {
          if (!slow) return end(resolve, null);
          clearTimeout(timer);
          stopAsking = null;
          asking(null);
          setTimeout(() => resolve(null), 300);
        };
      });
    },
    meeting_ask_cancel: () => stopAsking?.(),
    meeting_question_delete: ({ id, atMs }) => {
      const m = meetings.find((x) => x.id === id);
      if (!m) throw "no such meeting";
      m.questions = m.questions.filter((q) => q.at_ms !== atMs);
      window.__emit("meetings:changed", meetingView);
    },
    meeting_toggle: () => {
      if (meetingView.recording) {
        const r = meetingView.recording;
        meetingView = { ...meetingView, recording: null };
        meetings.unshift({ id: r.id, started_ms: r.started_ms, duration_ms: Date.now() - r.started_ms, status: "transcribing", turns: [], has_audio: true });
      } else {
        meetingView = { ...meetingView, recording: { id: `m${Date.now()}`, started_ms: Date.now() } };
      }
      window.__emit("meetings:changed", meetingView);
      return !!meetingView.recording;
    },
    get_prefs: () => structuredClone(prefs),
    whats_new_seen: () => { prefs.whats_new_2 = false; },
    // W27: whats_new::notes(), synthetic.
    whats_new_notes: () => [
      { version: "2.1.1", items: ["Shorter help texts: one short line per setting, set up each engine once under Settings → Engines.", "Pick which engine runs each function under Settings › Functions."] },
      { version: "2.1.0", items: ["Settings is simpler: Engines and Functions are compact lists."] },
      { version: "2.0.6", items: ["Plugins: pick an icon for a plugin."] },
    ],
    // App updates (D232): ?update=<state>, else none, as in a build without them.
    update_state: () => updateView,
    update_install: () => {
      const { version } = updateView;
      showUpdate({ state: "downloading", version, percent: 42 });
    },
    update_cancel: () => showUpdate({ state: "available", version: updateView.version, ...UPDATES.available }),
    // The editor's Test run (D139: the draft itself, saved or not): every
    // step reports at once, a pop-up step with the sample as its text.
    // An AI step's fields all read the sample; a sink gets the envelope.
    voice_action_template: ({ name }) => `D:\\Murmur\\actions\\${name}`,
    plugin_secret_state: ({ name }) => maskState(pluginSecrets[name] ?? ""),
    plugin_secret_set: ({ name, value }) => { pluginSecrets[name] = value.trim(); return maskState(pluginSecrets[name]); },
    webhook_key_state: ({ id, url }) => maskState(webhookKeys[id]?.url === url ? webhookKeys[id].key : ""),
    webhook_key_set: ({ id, url, value }) => {
      if (!url.startsWith("https://")) throw "with a key, the webhook URL must start with https://";
      webhookKeys[id] = { url, key: value.trim() };
      return maskState(webhookKeys[id].key);
    },
    webhook_keys_missing: () => prefs.voice_actions.items.filter((a) => a.steps.some((s) => s.key_header && webhookKeys[a.id]?.url !== s.url)).map((a) => a.name),
    voice_action_test: ({ action, text, step }) => {
      const ai = action.steps.find((s) => s.kind === "interpret");
      // D217: the backend's made-up meeting (meetings::plugins::sample).
      const meeting = action.trigger.kind === "meeting_end" && !step;
      if (meeting) text = "The garden \"open day\" is on Sunday.";
      const own = meeting ? { "meeting.title": "Garden \"open day\" planning", "meeting.summary": text, "meeting.action_items": "Me: print the poster" } : undefined;
      const fields = ai || own ? { ...own, ...Object.fromEntries((ai?.fields ?? []).map((f) => [f.name, text])) } : undefined;
      const env = JSON.stringify({ text, raw: text, app: "", time: "", fields });
      const steps = action.steps
        .filter((s) => !step || s.id === step)
        .map((s) => s.kind === "interpret"
          ? { id: s.id, ok: true, ms: 712, input: text, output: JSON.stringify(fields), error: null }
          : { id: s.id, ok: true, ms: 1, input: step ? text : env, output: s.kind === "popup" ? text : "Dry run: not sent", error: null });
      setTimeout(() => window.__emit("voice-action:steps", { id: action.id, steps, retry: !!step, source: "typed" }), 20);
    },
    // D155 plugins file: Export writes to Documents; Import's file holds a
    // phone plugin, an update of the first saved plugin and a name clash
    // with the second (check_plugins_file.py).
    plugins_export: ({ name }) => (window.__pickResult === null ? null : `C:\\Users\\u\\Documents\\${name}`),
    plugins_import_preview: () => {
      const saved = prefs.voice_actions?.items ?? [];
      const paste = { id: "va_ph01", name: "Morning notes", enabled: true, trigger: { kind: "hold", chord: "" }, entry: ["send"], steps: [{ id: "send", kind: "paste", next: [] }] };
      const row = (id, name, match, ex, choices) => ({ id, name, match, existing_id: ex?.id ?? "", existing_name: ex?.name ?? "", choice: choices[0], choices, note: "", targets: [], plugin: ex ?? paste, newer: false });
      return [
        row("va_ph01", "Morning notes", "new", null, ["add", "skip"]),
        ...(saved[0] ? [row(saved[0].id, saved[0].name, "same_id", saved[0], ["replace", "skip"])] : []),
        ...(saved[1] ? [{ ...row("va_ph02", saved[1].name, "same_name", saved[1], ["keep_both", "replace", "skip"]), note: "Runs a program on this PC: arrives off" }] : []),
      ];
    },
    plugins_import: ({ choices }) => {
      if ((choices.va_ph01 ?? "add") !== "skip") {
        prefs.voice_actions.items.push({ id: "va_ph01", name: "Morning notes", enabled: false, trigger: { kind: "hold", chord: "" }, entry: ["send"], steps: [{ id: "send", kind: "webhook", url: "https://hooks.example.com/notes", key_header: "X-Api-Key", next: [] }] });
      }
      return structuredClone(prefs);
    },
    // D224: ?serverplugins gives the server a new plugin, a phone one, an
    // update that switches the first saved one off, one this PC can't take,
    // one that starts after meetings and one of a newer app
    // (check_server_plugins.py); without it there is no entry.
    server_plugins: () => {
      if (!new URLSearchParams(location.search).has("serverplugins")) return [];
      const saved = prefs.voice_actions?.items ?? [];
      const plugin = (id, name, steps) => ({ id, name, enabled: true, trigger: { kind: "hold", chord: "" }, entry: [steps[0].id], steps });
      const hook = plugin("va_sp01", "Log a call", [
        { id: "ai", kind: "interpret", prompt: "A call to log.", fields: [{ name: "who" }], next: ["send"] },
        { id: "send", kind: "webhook", url: "https://hooks.example.com/calls?token=abc123", next: [] },
      ]);
      const row = (p, note, targets, choices, match = "new") => ({ id: p.id, name: p.name, match, existing_id: match === "new" ? "" : p.id, existing_name: match === "new" ? "" : p.name, choice: choices[0], choices, note, targets, plugin: p, newer: note === "Needs a newer version" });
      const added = saved.some((a) => a.id === hook.id);
      const old = saved[0] && { ...saved[0], steps: [{ id: "send", kind: "webhook", url: "https://hooks.example.com/v2", next: [] }], entry: ["send"] };
      return [
        added ? row(hook, "Added", [], ["skip"], "same_id") : row(hook, "Arrives off", ["https://hooks.example.com/calls?…"], ["add", "skip"]),
        ...(old && !window.__serverUpdated ? [row(old, "Replaces your changes. Replacing switches yours off: check it first", ["https://hooks.example.com/v2"], ["replace", "skip"], "same_id")] : []),
        row(plugin("va_sp03", "<b>Do</b> not disturb", [{ id: "send", kind: "tasker", next: [] }]), "Runs on the phone only", [], ["add", "skip"]),
        row(plugin("va_sp04", "Nightly report", [{ id: "send", kind: "script", path: "tools\\report.py", next: [] }]), "Can't import: the script needs its full path", ["tools\\report.py"], ["skip"]),
        row({ ...plugin("va_sp05", "Share the notes", [{ id: "send", kind: "webhook", url: "https://hooks.example.com/notes", next: [] }]), trigger: { kind: "meeting_end" } }, "Runs by itself after your meetings: arrives off", ["https://hooks.example.com/notes"], ["add", "skip"]),
        // A Body that isn't text: core reads the step as a newer app's.
        row({ ...plugin("va_sp06", "Turn on the lamp", [{ id: "send", kind: "webhook", url: "https://hooks.example.com/lamp", body: { on: true }, next: [] }]), trigger: { kind: "meeting_end" } }, "Needs a newer version", [], ["add", "skip"]),
      ];
    },
    server_plugin_add: ({ plugin, choice }) => {
      const items = prefs.voice_actions.items;
      const at = items.findIndex((a) => a.id === plugin.id);
      if (choice === "replace" && at >= 0) { items[at] = { ...plugin, enabled: false }; window.__serverUpdated = true; }
      else items.push({ ...plugin, enabled: false });
      return structuredClone(prefs);
    },
    // D37: the foreground layout's language; checks set window.__keyboardLanguage.
    keyboard_language: () => (window.__keyboardLanguage === undefined ? "en" : window.__keyboardLanguage),
    summary_prompt_default: () => SUMMARY_PROMPT,
    set_prefs: ({ prefs: changed }) => {
      let p = { ...prefs, ...changed };
      const own = (p.summary_prompt ?? "").trim();
      if (own.length > SUMMARY_PROMPT_MAX) throw `The summary prompt is too long: ${own.length} characters, the limit is ${SUMMARY_PROMPT_MAX}`;
      p = { ...p, summary_prompt: own === SUMMARY_PROMPT ? "" : own };
      const reload = modelKey(p) !== modelKey(prefs);
      const heChanged = p.hebrew_model !== prefs.hebrew_model;
      prefs = structuredClone(p);
      if (heChanged) setTimeout(loadHebrew, 100);
      if (reload) {
        const path = p.asr_engine === "parakeet"
          ? p.parakeet_model_dir || "C:\\Users\\u\\AppData\\Roaming\\Murmur\\models\\sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8"
          : p.model_path || "C:\\Users\\u\\AppData\\Roaming\\Murmur\\models\\ggml-base.bin";
        modelStatus = { state: "loading", path };
        setTimeout(() => {
          modelStatus = path.includes("missing") ? { state: "missing", path } : { state: "ready", path, load_ms: 900 };
          window.__emit("model:status", modelStatus);
        }, 150);
      }
    },
    list_microphones: () => ["USB Mic", "Realtek"],
    get_model_status: () => ({
      status: { ...modelStatus }, hebrew: heStatus && { ...heStatus },
      default_path: "C:\\…\\ggml-base.bin", default_parakeet_dir: "C:\\…\\sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8", models_dir: "C:\\Users\\u\\AppData\\Roaming\\Murmur\\models",
      llm: { state: "plugin_missing", path: "C:\\…\\qwen.gguf", message: "llm plugin not found (C:\\Program Files\\Murmur\\murmur_llm.dll: not found)" },
      default_llm_path: "C:\\…\\qwen2.5-1.5b-instruct-q4_k_m.gguf",
    }),
    // Shortcut recording (src/app.rs hotkey_capture_*): the hook's answer
    // is simulated with window.__capture("Ctrl+Win") / __capture(null)
    // (Esc) / __capture(null, "timeout"). __noHook = the hook isn't running.
    hotkey_capture_start: () => {
      if (window.__noHook) throw "The keyboard hook is not running: type the shortcut instead.";
      window.__capturing = true;
      return null;
    },
    hotkey_capture_stop: () => { window.__capturing = false; return null; },
    history_list: ({ query }) => history.filter((h) => !query || JSON.stringify(h).toLowerCase().includes(query.toLowerCase())),
    history_delete: ({ id }) => { history = history.filter((h) => h.id !== id); return true; },
    history_clear: () => { const n = history.length; history = []; return n; },
    history_copy: () => {}, clipboard_copy: ({ text }) => { window.__copied = text; },
    // Retry: a new version a moment later (row 3's second retry fails, to
    // show the error path), reported like the app does.
    history_retry: ({ id }) => {
      const h = history.find((x) => x.id === id);
      if (!h || !h.has_audio) throw "The recording of this dictation is no longer kept";
      window.__retries = (window.__retries || 0) + 1;
      setTimeout(() => {
        if (id === 3 && (h.versions || []).length > 0) {
          window.__emit("history:retry", { id, error: "No speech found in the recording with these settings" });
          return;
        }
        const vs = h.versions && h.versions.length ? h.versions : [{ n: 0, ts: h.ts, route: h.route, text: h.final_text }];
        const text = `${h.final_text.replace(/\.$/, "")} (retry ${vs.length}).`;
        vs.push({ n: vs.length, ts: Date.now(), route: "cloud", text });
        Object.assign(h, { versions: vs, final_text: text, error: null, pasted: h.pasted === null ? null : text, route: "cloud" });
        window.__emit("history:changed", null);
        window.__emit("history:retry", { id, error: null });
      }, 300);
    },
    insights_get: () => structuredClone(insights),
    insights_reset: () => {
      insights = { ...insights, total_words: 0, week_words: 0, dictations: 0, total_ms: 0, avg_wpm: null,
        current_streak: 0, longest_streak: 0, saved_minutes: 0, top_apps: [], since: null,
        last7: insights.last7.map((d) => ({ ...d, words: 0 })),
        heatmap: insights.heatmap.map((d) => ({ ...d, words: d.words === null ? null : 0 })),
        routes_7d: { pc: 0, server: 0, cloud: 0, unknown: 0 }, fixes: { ai: 0, dictionary: 0, total: 0 } };
    },
    suggestions_list: () => suggestions,
    app_style_choices: () => ({
      recent: recentApps.map((exe) => {
        const key = exe.replace(/\.exe$/, "");
        const d = defaults.find((x) => x.key === key);
        return { key, exe, name: d ? d.name : key === "notepad" ? "Notepad" : null, default_bucket: d ? d.default_bucket : "other" };
      }),
      defaults,
    }),
    recent_apps_clear: () => { recentApps = []; },
    suggestion_accept: ({ word }) => {
      suggestions = suggestions.filter((s) => s.word !== word);
      prefs.dictionary.push({ word, replacement: null, isSnippet: false });
      return structuredClone(prefs);
    },
    suggestion_dismiss: ({ word }) => { suggestions = suggestions.filter((s) => s.word !== word); },
    suggestions_dismiss_many: ({ words }) => { suggestions = suggestions.filter((s) => !words.includes(s.word)); },
    dictionary_import: ({ entries, json, replace }) => ({ entries: (replace ? [] : entries).concat(JSON.parse(json)), added: 1, updated: 0, skipped: 0 }),
    dictionary_export: () => "C:\\Users\\u\\Downloads\\murmur-dictionary.json",
    dictionary_export_text: ({ entries }) => JSON.stringify(entries, null, 2),
    dev_get: devView,
    dev_validate: ({ form }) => devCheck(form),
    // D95, D253 setup re-run: the backend keeps both saved servers (and their keys) for "Keep my old setup".
    setup_server_snapshot: () => {
      setupServer = {
        dev: { host: dev.host, port: dev.port, tls_pin_sha256: dev.tls_pin_sha256, token: dev.token },
        ai: structuredClone({ custom: or.cleanup.custom, model: or.stt.custom_model, key: customKey }),
      };
      return null;
    },
    setup_server_restore: () => { if (!setupServer) throw "Nothing to put back"; dev = { ...dev, ...setupServer.dev }; return devView(); },
    setup_server_forget: () => { setupServer = null; return null; },
    setup_ai_server_restore: () => {
      if (!setupServer) throw "Nothing to put back";
      const { custom, model, key } = structuredClone(setupServer.ai);
      or.cleanup.custom = custom;
      or.stt.custom_model = model;
      customKey = key;
      return orView();
    },
    dev_set: ({ form }) => { const c = devCheck(form); if (c.errors.length) throw c.errors; dev = { ...structuredClone(form), token: form.token || (form.token_saved ? dev.token : "") }; return devView(); },
    // ?srvfail=dns|auth: Test connection fails that way (W9's plain sentences).
    dev_test_connection: ({ form }) => {
      const fail = new URLSearchParams(location.search).get("srvfail");
      const saved = form.host === dev.host && form.port === dev.port && !form.token;
      const answer = (h) => (saved ? met(h) : h);
      if (loading) throw "router not ready";
      if (window.__testAnswer) return answer(window.__testAnswer);
      if (!fail) return answer(health);
      const dns = fail === "dns";
      return answer({ ...health, ok: false, rtt_ms: null, error: dns ? "connect_failed" : "auth_failed",
        message: dns ? `${form.host}:${form.port}: cannot resolve: No such host is known. (os error 11001)` : "server rejected the Murmur key (HTTP 401)" });
    },
    dev_test_session: () => ({ status: "EMPTY", empty_reason: "no_speech", error: null, engine: "remote", fallback: null, total_ms: 212 }),
    dev_route_status: () => { if (loading) throw "router not ready"; return route(); },
    dev_cloud_set_key: ({ key }) => { orKey = key.trim(); return keyState(); },
    dev_cloud_clear_key: () => { orKey = ""; return keyState(); },
    dev_cloud_usage: usage,
    dev_cloud_reset_usage: usage,
    dev_or_get: orView,
    dev_cloud_set_custom_key: ({ key }) => { customKey = key.trim(); return customKeyState(); },
    dev_cloud_clear_custom_key: () => { customKey = ""; return customKeyState(); },
    // D52/D78 (openrouter::apply_custom_cleanup): the provider switch and the
    // proxy's address, model and time limit; consent binds to the typed host.
    // LiteLLM has no speech, so picking it turns cloud speech off (Windows rule).
    // openrouter::custom_address: the address as the router normalises it.
    dev_custom_cleanup_address: ({ baseUrl, model }) => {
      const url = normalizeBase(baseUrl ?? "");
      return url === null ? { error: "bad_base_url", message: "not a valid address", model_ok: !!model } : { url, host: hostOf(url), model_ok: !!model };
    },
    dev_or_set_custom_cleanup: ({ form, key }) => {
      const url = form.base_url.trim();
      const base = url === "" ? "" : normalizeBase(url);
      if (base === null) throw "Base URL: base URL must be http(s)://host[:port][/path]";
      const cc = { ...or.cleanup.custom, base_url: base, model: form.model.trim(), timeout_ms: form.timeout_ms };
      const host = hostOf(base);
      // imply_own_server_consent (D121): the typed address is the consent,
      // and a key typed with it is saved for it (D250).
      if (key) customKey = key.trim();
      if (host && (key || !customKey)) Object.assign(cc, { consent_host: host, consent_at_ms: Date.now() });
      or.cleanup.custom = cc;
      if (form.stt_model != null) or.stt.custom_model = form.stt_model;
      return orView();
    },
    // GET {base_url}/models (app.rs dev_or_custom_models): a saved key goes
    // only to the consented host; `consent` records it first
    // (openrouter::apply_custom_key_consent).
    dev_or_custom_models: ({ baseUrl, key, consent }) => {
      const typed = !!key && key.trim() !== "";
      const host = hostOf(baseUrl);
      if (consent === true && !typed && customKey) {
        const url = normalizeBase(baseUrl);
        if (url === null) throw "Base URL: base URL must be http(s)://host[:port][/path]";
        const c = or.cleanup.custom;
        const saved = hostOf(c.base_url);
        if (fns.cleanup !== "own_ai" || !saved) c.base_url = url;
        else if (saved !== host) throw "Save this server address first: cleanup still goes to your saved server";
        Object.assign(c, { consent_host: host, consent_at_ms: Date.now() });
      }
      if (!typed && customKey && !consentOk(or.cleanup.custom, host))
        return { error: "consent_needed", message: "your saved key only goes to a server you agreed to send text to" };
      if (!host) return { error: "bad_config", message: "not a valid address" };
      return { models: ["llama-3.1-8b-instruct"], speech_models: ["whisper-1"] };
    },
    dev_or_ack_notice: () => { or.notice = null; return orView(); },
    dev_or_key_info: () => orKey
      ? { label: "murmur", limit: null, limit_remaining: null, limit_reset: null, usage: 1.23, usage_daily: 0.02, usage_weekly: 0.2, usage_monthly: 0.84, is_free_tier: false, free_requests_remaining: null, checked_at_ms: Date.now(), warn_no_limit: true }
      : { error: "cloud_not_configured" },
    dev_or_set_privacy: ({ zdr, dataCollection }) => { or.privacy = { zdr, data_collection: dataCollection }; return orView(); },
    dev_or_set_stt: ({ form }) => {
      // openrouter::apply_stt: the yes here is OpenRouter's only.
      const own = fns.speech === "own_ai";
      if (form.allow && !orView().stt.consent && (own || !form.consent)) throw "consent required before turning on cloud speech";
      if (form.consent && !own) { or.stt.consent = true; or.stt.consent_at_ms = Date.now(); }
      or.stt = { ...or.stt, allow: form.allow, language: form.language, send_dictionary: form.send_dictionary, stt_path: form.stt_path };
      return orView();
    },
    dev_or_set_cleanup: ({ form }) => {
      // cleanup_cloud: the AI server's own yes counts while AI cleanup is on it.
      if (form.allow && !or.cleanup.consent && !form.consent && !(fns.cleanup === "own_ai" && consentOk(or.cleanup.custom))) throw "consent required before turning on cloud cleanup";
      if (form.consent) { or.cleanup.consent = true; or.cleanup.consent_at_ms = Date.now(); }
      const { consent, order, ...rest } = form;
      // order: null/absent = keep (CleanupForm.order: Option); else completed, flags kept.
      if (order) or.cleanup.engines = [...new Set([...order, "local", "server", "cloud"])].map((r) => ({ route: r, enabled: or.cleanup.engines.find((e) => e.route === r).enabled }));
      or.cleanup = { ...or.cleanup, ...rest, timeout_ms: Math.min(8000, Math.max(800, form.timeout_ms)) };
      or.cleanup.engines = or.cleanup.engines.map((e) => (e.route === "cloud" ? { ...e, enabled: form.allow } : e));
      return orView();
    },
    // openrouter::apply_cleanup_timeouts: both limits, each in its range; nothing else.
    dev_or_set_cleanup_timeouts: ({ form }) => {
      if (form.openrouter_ms < 800 || form.openrouter_ms > 8000) throw "Cleanup time limit must be 800-8000 ms";
      if (form.custom_ms < 800 || form.custom_ms > 30000) throw "Cleanup time limit must be 800-30000 ms";
      or.cleanup.timeout_ms = form.openrouter_ms;
      or.cleanup.custom = { ...or.cleanup.custom, timeout_ms: form.custom_ms };
      return orView();
    },
    // D36: order + this PC / server switches; OpenRouter keeps its switch (consent).
    // D47: OpenRouter needs the speech consent (DevSettings::set_meeting_order).
    dev_meeting_routes_set: ({ routes }) => {
      const prev = meetingRoutes;
      const cloudWas = meetingOrder().some((e) => e.route === "cloud" && e.enabled);
      meetingRoutes = routes;
      const full = meetingOrder();
      if (full.some((e) => e.route === "cloud" && e.enabled) && !cloudWas && !or.stt.consent) {
        meetingRoutes = prev;
        throw "Accept sending audio to OpenRouter first: turn OpenRouter on under Engines above";
      }
      meetingRoutes = full;
      return devView();
    },
    dev_cleanup_set_engines: ({ engines }) => {
      const routes = [...new Set([...engines.map((e) => e.route), "local", "server", "cloud"])];
      or.cleanup.engines = routes.map((r) => ({
        route: r,
        enabled: r === "cloud" ? or.cleanup.allow : (engines.find((e) => e.route === r) ?? { enabled: true }).enabled,
      }));
      return orView();
    },
    // D177 (functions::view / set): one engine per function; one not set up is listed with why.
    // ?fns=fail: the map never loads (the summaries must stay neutral).
    dev_functions_get: () => { if (new URLSearchParams(location.search).get("fns") === "fail") throw "mock: no map"; return fnTiles(); },
    dev_function_set: ({ function: f, engine, answered }) => {
      if (engine === null) {
        fns[f] = null;
        return fnTiles();
      }
      const o = fnTiles().find((t) => t.function === f)?.options.find((x) => x.engine === engine);
      if (!o) throw `${f} can't run there.`;
      if (o.missing) throw "Set up that engine in Engines first.";
      const audio = f === "speech" || f === "meetings";
      const c = audio ? or.stt : or.cleanup;
      // functions::set: OpenRouter asks on each pick; the yes is the prompt sent back word for word.
      const prompt = engine === "openrouter" ? `Accept sending ${audio ? "audio" : "text"} to OpenRouter first.` : "";
      if (prompt && prompt !== answered) throw prompt;
      if (engine === "openrouter") Object.assign(c, { consent: true, consent_at_ms: Date.now() });
      fns[f] = engine;
      // functions::set keeps the old cleanup list in step: the picked engine's route first and on.
      if (f === "cleanup") {
        const r = { device: "local", server: "server" }[engine] ?? "cloud";
        or.cleanup.engines = [{ route: r, enabled: true }, ...or.cleanup.engines.filter((e) => e.route !== r)];
        or.cleanup.allow = or.cleanup.engines.some((e) => e.route === "cloud" && e.enabled);
      }
      return fnTiles();
    },
    dev_or_set_budget: ({ budget }) => { or.budget = budget; return orView(); },
    dev_or_set_model: ({ purpose, model }) => {
      if (!validId(model)) throw `bad_config: "${model}" is not an OpenRouter model id`;
      or[purpose].model = model;
      return orView();
    },
    dev_or_catalog: ({ purpose, query, filters }) => catalog.filter((r) =>
      (purpose === "stt" ? r.stt_path !== null : r.input.includes("text") && r.stt_path === null) &&
      (!query || (r.id + r.name).toLowerCase().includes(query.toLowerCase())) &&
      (!filters.zdr_only || r.zdr) && (!filters.fast_only || r.badges.includes("fast")) &&
      (!filters.free_only || r.free) && (!filters.stt_path || r.stt_path === filters.stt_path)),
    dev_or_catalog_status: () => ({ ...catStatus }),
    dev_or_refresh_catalog: async ({ force }) => {
      await new Promise((r) => setTimeout(r, 150));
      catStatus = { ...catStatus, source: "Live", fetched_at_ms: Date.now(), snapshot_date: null };
      window.__refreshes = (window.__refreshes || 0) + 1;
      return force && window.__failRefresh ? { ...catStatus, source: "Cache", error: "connect_failed" } : { ...catStatus };
    },
    dev_or_test_stt: ({ key }) => (key || orKey)
      ? { ok: true, engine: "cloud", provider: "openrouter", model: or.stt.model, transcript: "And so, my fellow Americans", latency_ms: 640, cost_usd: 0.00006 }
      : { ok: false, engine: "cloud", error: "cloud_not_configured", message: "no API key" },
    dev_or_test_cleanup: () => orKey
      ? { ok: true, text: "Let's meet tomorrow at 3 pm.", error: null, message: null, latency_ms: 580, cost_usd: 0.0007, model: or.cleanup.model }
      : { ok: false, text: null, error: "cloud_cleanup_not_configured", message: "no API key", model: or.cleanup.model },
    dev_or_cleanup_status: cleanupStatus,
    debug_log_status: debugView,
    debug_log_set: ({ enabled }) => { debugLog.enabled = enabled; return debugView(); },
    debug_log_clear: () => { debugLog.count = 0; return debugView(); },
    debug_log_open_folder: () => null,
    // D240: window.__pickResult null = the picker was cancelled; ?restore=ok or
    // =failed: Murmur just restarted for a restore; __backupRefused: a refusal.
    backup_save: () => (window.__pickResult === null ? null : "Saved. Keep it private. 1 meeting isn't in it: its file is damaged."),
    backup_open: () => {
      if (window.__backupRefused) throw window.__backupRefused;
      if (window.__pickResult === null) return null;
      return {
        created: "2026-12-26T12:03:00.000Z", app_version: "2.6.3",
        holds: ["settings", "25 dictionary words", "3 snippets", "4 plugins", "12 notes", "340 dictations in History", "5 meetings", "Insights"],
        too_old: "12 of the dictations won't come back: past History's time limit.",
      };
    },
    backup_cancel: () => null,
    backup_restore: () => { if (window.__restoreFails) throw window.__restoreFails; return null; },
    backup_outcome: () => ({
      ok: { ok: true, text: "Restored. Enter again: Murmur key. Pick OpenRouter again in Settings › Functions: it needs your OK. No speech model yet. Add one in Settings → Functions → Speech to text. Plugins switched off: Desk lamp. Turn on the ones you trust." },
      failed: { ok: false, text: "Nothing was restored: notes: The process cannot access the file because it is being used by another process." },
    })[new URLSearchParams(location.search).get("restore")] ?? null,
    // Native picker: window.__pickResult overrides (null = the user cancelled).
    pick_path: ({ kind, filters }) => {
      if (window.__pickResult !== undefined) return window.__pickResult;
      if (kind === "folder") return "D:\\models\\sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8";
      return (filters || []).some((f) => f.pattern.includes("gguf")) ? "D:\\models\\qwen2.5-1.5b-instruct-q4_k_m.gguf" : "D:\\models\\ggml-base.bin";
    },
    open_external: ({ url }) => {
      if (!/^https?:\/\/(github\.com\/bashycodes\/murmur|huggingface\.co\/|openrouter\.ai(\/|$))/.test(url)) throw new Error(`not an allowed link: ${url}`);
      return null;
    },
    // D31 downloader: a fake catalogue; a started download ticks to done in
    // about 1.5 s (?dlfail=1: fails its fingerprint check instead).
    model_catalog: () => dlCatalog.map(view),
    // Where cleanup would run (core_adapter LlmBackendView). Checks set
    // window.__llmBackend before the page loads; default: a CPU-only PC.
    whisper_backend: () => whisperBackend(),
    // machine_fit.rs (D117): a 16 GB PC with room on the disk; only the GPU probes decide.
    machine_fit: () => {
      const { gpu, device } = cmds.llm_backend();
      const wgpu = whisperBackend().gpu;
      const needs = { "llama-3.2-3b-instruct-q4_k_m": gpu, "ivrit-whisper-large-v3-turbo-q5_0": wgpu };
      return {
        total_ram: 16 * 2 ** 30, available_ram: 9 * 2 ** 30, free_disk: 120e9, gpu, ...(gpu ? { gpu_device: device } : {}), whisper_gpu: wgpu,
        speech: "parakeet-tdt-0.6b-v2-int8", cleanup: gpu ? "llama-3.2-3b-instruct-q4_k_m" : "qwen2.5-1.5b-instruct-q4_k_m",
        hebrew: wgpu ? "ivrit-whisper-large-v3-turbo-q5_0" : "zipformer-he-int8",
        fit: Object.fromEntries(dlCatalog.filter((c) => c.engine !== "speakers").map(({ id }) => [id, needs[id] === false ? { fits: false, reasons: ["needs a graphics chip"] } : { fits: true, reasons: [] }])),
      };
    },
    llm_backend: () => window.__llmBackend || { gpu: false, backend: "CPU", device: "CPU", plugin: "C:\\Program Files\\Murmur\\murmur_llm.dll" },
    model_download_start: ({ id }) => {
      const c = dlCatalog.find((x) => x.id === id);
      if (!c) throw new Error(`unknown model ${id}`);
      if (dlRunning) throw new Error("another model is downloading; wait for it or cancel it");
      dlRunning = { id, received: 0, cancelled: false };
      const run = dlRunning;
      const fail = new URLSearchParams(location.search).get("dlfail") === "1";
      const ev = (state, extra = {}) => window.__emit("model:download", { id, received: run.received, total: c.size, state, ...extra });
      const tick = setInterval(() => {
        if (run.cancelled) {
          clearInterval(tick); dlRunning = null; run.received = 0; ev("cancelled"); return;
        }
        run.received = Math.min(c.size, run.received + Math.ceil(c.size / (window.__dlSteps || 6)));
        if (run.received < c.size) { ev("downloading"); return; }
        clearInterval(tick);
        ev("verifying");
        setTimeout(() => {
          dlRunning = null;
          if (fail) { run.received = 0; ev("error", { error: `${c.files[0].name} did not match its fingerprint, so it was deleted` }); return; }
          installDone(c, ev);
        }, 150);
      }, window.__dlTickMs || 250);
      return null;
    },
    // Deletes a downloaded cleanup model; turns local cleanup off when it was in use.
    model_delete: ({ id }) => {
      const c = dlCatalog.find((x) => x.id === id);
      if (!c) throw new Error(`unknown model ${id}`);
      if (c.engine !== "llm" && c.engine !== "speakers") throw new Error("speech models can't be deleted here");
      if (dlRunning && dlRunning.id === id) throw new Error("this model is downloading; cancel it first");
      // Empty path = the 1.5B default, or the old 0.5B default when only that one is there.
      const dflt = !dlInstalled.has("qwen2.5-1.5b-instruct-q4_k_m") && dlInstalled.has("qwen2.5-0.5b-instruct-q4_k_m")
        ? "qwen2.5-0.5b-instruct-q4_k_m.gguf" : "qwen2.5-1.5b-instruct-q4_k_m.gguf";
      const inUse = (prefs.llm_model_path || MODELS + dflt) === c.dest;
      if (inUse) {
        prefs = { ...prefs, llm_enabled: false, llm_model_path: null };
        window.__emit("llm:status", { state: "off" });
      }
      dlInstalled.delete(id);
      return null;
    },
    // Manual import (model_import_start): no network. The picked path
    // decides the outcome: "custom" -> refused (not a catalogue model),
    // "bad" -> fingerprint mismatch (nothing installed), "nolid" (Hebrew)
    // -> installed without the language-ID extra; else copies and verifies.
    model_import_start: ({ id, path }) => {
      const c = dlCatalog.find((x) => x.id === id);
      if (!c) throw new Error(`unknown model ${id}`);
      if (!/^[A-Za-z]:\\|^\\\\|^\//.test(path || "")) throw new Error("choose the folder, zip or file with the picker");
      if (dlRunning) throw new Error("another model is downloading; wait for it or cancel it");
      dlRunning = { id, received: 0, cancelled: false };
      const run = dlRunning;
      const ev = (state, extra = {}) => window.__emit("model:download", { id, received: run.received, total: c.size, state, ...extra });
      if (/custom/i.test(path)) {
        setTimeout(() => { dlRunning = null; ev("error", { error: `${path} has none of the files of ${c.title} (${c.files.filter((f) => !f.extra).map((f) => f.name).join(", ")}). Only the models listed here can be imported.` }); }, 50);
        return null;
      }
      const tick = setInterval(() => {
        if (run.cancelled) { clearInterval(tick); dlRunning = null; run.received = 0; ev("cancelled"); return; }
        run.received = Math.min(c.size, run.received + Math.ceil(c.size / (window.__dlSteps || 6)));
        if (run.received < c.size) { ev("importing"); return; }
        clearInterval(tick);
        ev("verifying");
        setTimeout(() => {
          dlRunning = null;
          if (/bad/i.test(path)) { run.received = 0; ev("error", { error: `${c.files[0].name} did not match its fingerprint (a different or damaged file). Nothing was installed.` }); return; }
          installDone(c, ev, { lid: !/nolid/i.test(path) });
        }, 150);
      }, window.__dlTickMs || 250);
      return null;
    },
    server_models: () => {
      if (!serverSet()) return { configured: false, models: [] };
      if (serverParam === "err") return { configured: true, error: "the server refused the key (HTTP 401)", models: [] };
      return { configured: true, models: srvLib.map(srvView) };
    },
    // A custom server model: ticks like a download, then the prefs of its slot.
    server_model_download: ({ id }) => {
      if (!serverSet()) throw new Error("no server is set");
      const m = srvLib.find((x) => x.id === id);
      if (!m) throw new Error(`${id} is no longer on the server`);
      if (!m.slot) throw new Error(m.reason);
      if (m.catalogue_id) throw new Error("a catalogue model: use model_download_start");
      if (dlRunning) throw new Error("another model is downloading; wait for it or cancel it");
      const pid = `server:${id}`;
      dlRunning = { id: pid, received: 0, cancelled: false };
      const run = dlRunning;
      const ev = (state, extra = {}) => window.__emit("model:download", { id: pid, received: run.received, total: m.size, state, ...extra });
      const already = srvInstalled.has(id);
      const tick = setInterval(() => {
        if (run.cancelled) { clearInterval(tick); dlRunning = null; run.received = 0; ev("cancelled"); return; }
        run.received = already ? m.size : Math.min(m.size, run.received + Math.ceil(m.size / (window.__dlSteps || 6)));
        if (run.received < m.size) { ev("downloading"); return; }
        clearInterval(tick);
        ev("verifying");
        setTimeout(() => {
          dlRunning = null;
          srvInstalled.add(id);
          const path = srvDest(m);
          if (m.slot === "stt_whisper") prefs = { ...prefs, asr_engine: "whisper", model_path: path };
          if (m.slot === "hebrew_zipformer") prefs = { ...prefs, hebrew_model: "zipformer", hebrew_model_dir: path };
          if (m.slot === "hebrew_whisper") prefs = { ...prefs, hebrew_model: "ivrit_turbo", hebrew_model_dir: path };
          if (m.slot === "lid") prefs = { ...prefs, lid_model_path: path };
          ev("done", { path });
        }, 150);
      }, window.__dlTickMs || 250);
      return null;
    },
    model_download_cancel: ({ id }) => {
      if (!dlRunning || dlRunning.id !== id) return false;
      dlRunning.cancelled = true;
      return true;
    },
  };
  // D222 "Set up with my organization" (src/org_setup.rs), synthetic. A check
  // sets window.__orgFail[command] = { code, text } to make that step fail,
  // __orgMs to slow the steps down, __orgAi, __orgAiNote, __orgApplied and
  // __orgNote to change what the steps answer (__orgSaid: the last one's note);
  // __orgBytes = what is to download, which is asked about first; __orgGot = the
  // settings a model that came before the failure changed.
  const org = { address: "", key_saved: false, applied: false, name: "" };
  let orgStop = false;
  window.__orgFail = {};
  const orgStep = async (cmd, ms = window.__orgMs || 30) => {
    await new Promise((r) => setTimeout(r, ms));
    if (window.__orgFail[cmd]) throw window.__orgFail[cmd];
  };
  Object.assign(cmds, {
    org_view: () => ({ ...org }),
    org_connect: async ({ form }) => {
      if (!form.address.trim()) throw { code: "", text: "Type your organization's server address." };
      if (!form.key.trim() && !(org.key_saved && form.address.trim() === org.address)) throw { code: "", text: "Type your Murmur key." };
      const fails = window.__orgFail.org_connect;
      if (fails?.code !== "plaintext" || form.plain_ok !== form.address) await orgStep("org_connect");
      // A public http:// AI server, which the server names once the key is good.
      const ai = window.__orgAiPlain;
      if (ai && form.ai_plain_ok !== ai) throw { code: "ai_plaintext", text: ai };
      Object.assign(org, { address: form.address.trim(), key_saved: true });
      dev = { ...dev, host: org.address, token: "x" };
      return { line: window.__orgAi ?? "AI server: ai.example.com", note: window.__orgAiNote ?? "" };
    },
    org_apply: async () => {
      await orgStep("org_apply");
      Object.assign(org, { applied: true, name: "Example Org" });
      prefs = { ...prefs, languages: ["en", "he"] };
      return { notes: [], ask: [], model: true, ...window.__orgApplied };
    },
    org_install_model: async ({ folder, bytes }) => {
      const fails = window.__orgFail.org_install_model;
      if (window.__orgGot && folder) prefs = { ...prefs, ...window.__orgGot };
      if (fails?.code !== "folder" || fails.text !== folder) await orgStep("org_install_model", 1);
      if (window.__orgNote) return { model: false, note: window.__orgNote };
      if ((window.__orgBytes ?? 0) > bytes) throw { code: "size", text: String(window.__orgBytes) };
      orgStop = false;
      const total = window.__orgBytes ?? 188e6;
      for (let i = 1; i <= 10; i++) {
        await new Promise((r) => setTimeout(r, window.__orgMs || 30));
        if (orgStop) throw { code: "cancelled", text: "Stopped." };
        window.__emit("model:download", { id: i < 9 ? "parakeet-tdt-0.6b-v2-int8" : "zipformer-he-int8", received: (total * i) / 10, total, state: "downloading" });
      }
      modelStatus = { state: "ready", path: modelStatus.path, load_ms: 900 };
      return { model: true, note: window.__orgSaid ?? null };
    },
  });
  const cancelDownload = cmds.model_download_cancel;
  cmds.model_download_cancel = (a) => (a.id === "organization" ? (orgStop = true) : cancelDownload(a));
  // D39 Users & keys: the server's keys as murmur-server's admin API keeps
  // them (server_admin.rs error texts). ?admin=0: this app's key is not an
  // admin key; ?admin=down: the server can't be reached. Invented data.
  const adminParam = new URLSearchParams(location.search).get("admin");
  const nowS = Math.floor(now / 1000);
  const srvKeys = [
    { id: "k-0a1b2c3d4e5f6071", name: "owner", admin: true, created: nowS - 86400 * 40, last_used: nowS - 600, last_connected: nowS - 60, last_seen: nowS - 60, client: "murmur-windows 0.12.0", dictations: 412, audio_ms: 3_960_000, downloads: 3, download_bytes: 1_620_000_000, current: adminParam !== "0" },
    { id: "k-1b2c3d4e5f607182", name: "phone", admin: false, created: nowS - 86400 * 12, last_used: nowS - 3600 * 5, last_connected: nowS - 3600 * 2, last_seen: nowS - 3600 * 2, client: "murmur-android 0.12.0", dictations: 87, audio_ms: 610_000, downloads: 1, download_bytes: 240_000_000, current: adminParam === "0" },
    { id: "k-2c3d4e5f60718293", name: "old-tablet", admin: false, created: nowS - 86400 * 90, revoked: nowS - 86400 * 30, last_seen: nowS - 86400 * 31, client: "murmur-android 0.9.0", dictations: 15, audio_ms: 80_000, current: false },
  ];
  let srvNext = 0x300;
  const me = () => srvKeys.find((k) => k.current && !k.revoked);
  const adminCheck = () => {
    if (adminParam === "down") throw "can't reach the server";
    const k = me();
    if (!k) throw "the server no longer accepts this app's key";
    if (!k.admin) throw "this app's key is not an admin key";
  };
  Object.assign(cmds, {
    admin_status: () => {
      if (adminParam === "down") return { configured: true, admin: false, name: "", id: "", error: "can't reach the server", code: "connect_failed" };
      const k = me();
      if (!k) return { configured: true, admin: false, name: "", id: "", error: "the server no longer accepts this app's key", code: "unauthorized" };
      return { configured: true, admin: k.admin, name: k.name, id: k.id };
    },
    admin_list_keys: () => { adminCheck(); return { keys: structuredClone(srvKeys) }; },
    admin_create_key: ({ name, admin }) => {
      adminCheck();
      name = name.trim();
      if (!name) throw "give the key a name, e.g. phone or laptop";
      if (!/^[A-Za-z0-9._-]{1,64}$/.test(name)) throw `key name "${name}": 1-64 characters of A-Z a-z 0-9 . _ -`;
      if (srvKeys.some((k) => !k.revoked && k.name === name)) throw "a key with this name already exists";
      const key = { id: `k-${(srvNext++).toString(16).padStart(16, "0")}`, name, admin: !!admin, created: Math.floor(Date.now() / 1000), dictations: 0, audio_ms: 0, downloads: 0, download_bytes: 0, current: false };
      srvKeys.push(key);
      // Invented, like murmur-server's: 43 base64url characters.
      return { key: structuredClone(key), secret: "MOCKSECRET-" + "x".repeat(32) };
    },
    admin_revoke_key: ({ id }) => {
      adminCheck();
      const k = srvKeys.find((x) => x.id === id && !x.revoked);
      if (!k) throw `no active key with id "${id}"`;
      if (k.admin && srvKeys.filter((x) => x.admin && !x.revoked).length <= 1) throw "this is the last admin key: create another admin key first";
      k.revoked = Math.floor(Date.now() / 1000);
      return { key: structuredClone(k) };
    },
  });
  // Settings › Apps (D201): the Local API, invented keys.
  const api = { on: true, port: 47201, keys: [
    { id: "k-1", name: "Notes helper", created_ms: Date.now() - 864e5 * 3, last_used_ms: Date.now() - 36e5 },
    { id: "k-2", name: "Meeting script", created_ms: Date.now() - 864e5, last_used_ms: null },
  ] };
  const apiView = () => ({ available: true, ...structuredClone(api) });
  let apiNext = 3;
  Object.assign(cmds, {
    local_api_get: () => apiView(),
    local_api_set: ({ on, port }) => {
      if (!(port >= 1024 && port <= 65535)) throw "Pick a port from 1024 to 65535";
      Object.assign(api, { on, port });
      return apiView();
    },
    local_api_create_key: ({ name }) => {
      name = name.trim();
      if (!name) throw "Give the key a name (up to 64 characters)";
      const key = { id: `k-${apiNext++}`, name, created_ms: Date.now(), last_used_ms: null };
      api.keys.push(key);
      return { key: structuredClone(key), secret: "mm_app_" + "x".repeat(32) };
    },
    local_api_remove_key: ({ id }) => {
      api.keys = api.keys.filter((k) => k.id !== id);
      return apiView();
    },
  });
  // The server's team dictionary (invented words).
  const team = [
    { word: "Quillon", replacement: null },
    { word: "acme corp", replacement: "AcmeCorp" },
  ];
  const teamKey = (w) => w.trim().replace(/\s+/g, " ").toLowerCase();
  const teamView = () => ({ configured: true, entries: structuredClone(team) });
  Object.assign(cmds, {
    team_dictionary_refresh: () => teamView(),
    team_dictionary_add: ({ word, replacement }) => {
      adminCheck();
      const e = { word: word.trim(), replacement: replacement.trim() || null };
      const i = team.findIndex((x) => teamKey(x.word) === teamKey(e.word));
      if (i >= 0) team[i] = e;
      else team.push(e);
      return teamView();
    },
    team_dictionary_remove: ({ word }) => {
      adminCheck();
      const i = team.findIndex((x) => teamKey(x.word) === teamKey(word));
      if (i < 0) throw `"${word}" is not in the team dictionary`;
      team.splice(i, 1);
      return teamView();
    },
  });
  window.__mockCalls = [];
  // The saved settings as a whole, to start check_setup_keep.py's rows from.
  window.__setupServerKept = () => setupServer !== null;
  window.__mockState = () => structuredClone({ prefs, dev, or, fns, orKey, customKey });
  window.__mockRestore = (s) => {
    ({ prefs, dev, or, orKey, customKey } = structuredClone(s));
    Object.assign(fns, s.fns);
  };
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        window.__mockCalls.push([cmd, args]);
        if (!cmds[cmd]) throw new Error(`mock: unknown command ${cmd}`);
        // window.__fails(cmd, args): what this command fails with, before it changes anything.
        const fails = window.__fails?.(cmd, args || {});
        if (fails) throw fails;
        return cmds[cmd](args || {});
      },
    },
    event: {
      listen: async (name, cb) => { (listeners[name] ||= []).push(cb); return () => {}; },
    },
  };
  window.__emit = (name, payload) => (listeners[name] || []).forEach((cb) => cb({ payload }));
  window.__capture = (chord, state) => {
    window.__capturing = false;
    window.__emit("hotkey:capture", chord ? { state: "done", chord } : { state: state || "cancelled", chord: null });
  };
})();
// Old tab names -> page ids (the app shell's data-page values).
const OLD_TABS = { general: "settings-dictation", ai: "settings-cleanup", history: "home", developer: "settings-developer", openrouter: "settings-openrouter" };
// A sub-page (D194) has no nav item: click a link to it (the row on its parent page).
window.__goPage = (id) => {
  const page = OLD_TABS[id] ?? id;
  (document.querySelector(`[data-page="${page}"]`) ?? document.querySelector(`[data-go="${page}"]`))?.click();
};
// ?tab=home / ?tab=settings-speech etc.: open that page once the page has booted (screenshots).
window.addEventListener("load", () => {
  const tab = new URLSearchParams(location.search).get("tab");
  if (tab) setTimeout(() => window.__goPage(tab), 50);
  const undo = new URLSearchParams(location.search).get("undo");
  if (undo) setTimeout(() => [...document.querySelectorAll("button")].find((b) => b.textContent.startsWith("Undo"))?.click(), 300);
});
window.addEventListener("error", (e) => console.error("PAGE ERROR", e.message));
window.addEventListener("unhandledrejection", (e) => console.error("UNHANDLED", String(e.reason)));
// ?drive=or: click through the OpenRouter tab (notice, key, consents, tests,
// picker, privacy, budget) and log what the page shows.
window.addEventListener("load", () => {
  if (new URLSearchParams(location.search).get("drive") !== "or") return;
  const $ = (id) => document.getElementById(id);
  // Results go into <pre id="__drive"> so `--dump-dom` shows them.
  const out = document.createElement("pre");
  out.id = "__drive";
  document.body.append(out);
  const log = (...a) => { console.log(...a); out.textContent += a.join(" ") + "\n"; };
  window.addEventListener("error", (e) => log("PAGE ERROR", e.message));
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const calls = (c) => window.__mockCalls.filter((x) => x[0] === c);
  (async () => {
    await wait(300);
    log("BOOT row hidden:", $("engine_row_openrouter").hidden, "| badge hidden:", $("or_badge").hidden, "| refreshes:", window.__refreshes || 0);
    log("PRIVACY LINE", $("privacy_line").textContent);
    window.__goPage("settings-openrouter");
    await wait(300);
    log("OPEN refreshes:", window.__refreshes || 0, "| notice:", $("or_notice").textContent.slice(0, 40));
    $("or_notice_ok").click();
    await wait(100);
    log("NOTICE hidden:", $("or_notice_box").hidden, "| badge hidden:", $("or_badge").hidden);
    $("or_key").value = "sk-or-v1-PROBE-0123456789abcd";
    $("or_key_save").click();
    await wait(150);
    log("KEY", $("or_key_state").textContent, "| field now:", JSON.stringify($("or_key").value));
    $("or_key_check").click();
    await wait(100);
    log("KEYINFO", $("or_key_info").textContent, "| warn shown:", !$("or_key_warn").hidden);
    $("or_stt_allow").click();
    await wait(100);
    log("STT DIALOG open:", $("or_stt_consent_dlg").open);
    $("or_stt_consent_cancel").click();
    await wait(100);
    log("STT after cancel checked:", $("or_stt_allow").checked, "| set_stt calls:", calls("dev_or_set_stt").length);
    $("or_stt_allow").click();
    await wait(100);
    $("or_stt_consent_ok").click();
    await wait(400);
    log("STT on:", $("or_stt_allow").checked, "| consent:", $("or_stt_consent").textContent, "| form:", JSON.stringify(calls("dev_or_set_stt").at(-1)[1]));
    log("REFRESH after enable:", JSON.stringify(calls("dev_or_refresh_catalog").map((c) => c[1])));
    log("MODEL", $("or_stt_model_name").textContent, "|", $("or_stt_model_badges").textContent);
    $("or_stt_test").click();
    await wait(100);
    log("STT TEST", $("or_stt_test_out").textContent);
    $("or_cleanup_allow").click();
    await wait(100);
    log("CLEANUP DIALOG open:", $("or_cleanup_consent_dlg").open);
    $("or_cleanup_consent_ok").click();
    await wait(400);
    log("CLEANUP form:", JSON.stringify(calls("dev_or_set_cleanup").at(-1)[1]));
    log("CLEANUP STATE", $("or_cleanup_state").textContent);
    $("or_cleanup_test").click();
    await wait(100);
    log("CLEANUP TEST", $("or_cleanup_test_out").textContent);
    $("or_stt_change").click();
    await wait(200);
    log("PICKER open:", $("or_picker").open, "|", $("or_cat_status").textContent, "| rows:", $("or_picker_list").children.length);
    $("or_chip_zdr").click();
    await wait(100);
    log("ZDR off rows:", $("or_picker_list").children.length);
    $("or_chip_chat_audio").click();
    await wait(100);
    log("chat audio rows:", [...$("or_picker_list").querySelectorAll("code")].map((c) => c.textContent).join(","));
    $("or_picker_list").querySelector("button").click();
    await wait(100);
    log("PARAPHRASE confirm open:", $("or_confirm").open, "|", $("or_confirm_body").textContent.slice(0, 40));
    $("or_confirm_ok").click();
    await wait(200);
    log("PICKED", $("or_stt_model_id").textContent, "| picker open:", $("or_picker").open);
    $("or_cleanup_change").click();
    await wait(200);
    $("or_picker_query").value = "8b";
    $("or_picker_query").dispatchEvent(new Event("input"));
    await wait(350);
    log("SEARCH 8b rows:", $("or_picker_list").textContent);
    $("or_picker_custom").value = "Not A Model";
    $("or_picker_use").click();
    await wait(100);
    log("CUSTOM BAD", $("or_picker_status").textContent);
    $("or_cat_refresh").click();
    log("REFRESHING", $("or_cat_status").textContent);
    await wait(300);
    log("REFRESHED", $("or_cat_status").textContent);
    $("or_picker_close").click();
    $("or_zdr").click();
    await wait(100);
    log("ZDR CONFIRM open:", $("or_confirm").open, "|", $("or_confirm_body").textContent);
    $("or_confirm_cancel").click();
    await wait(100);
    log("ZDR still:", $("or_zdr").checked, "| privacy calls:", calls("dev_or_set_privacy").length);
    $("or_budget").value = "5";
    $("or_budget").dispatchEvent(new Event("change"));
    await wait(100);
    log("USAGE", $("or_usage_total").textContent, "|", $("or_usage_rows").textContent);
    window.__goPage("settings-cleanup");
    await wait(100);
    log("AI ENGINE", $("ai_engine_line").textContent);
    window.__goPage("settings-speech");
    await wait(200);
    log("ROUTES", [...$("dev_routes").querySelectorAll("[data-route]")].map((r) => r.dataset.route + (r.classList.contains("is-off") ? "(off)" : "")).join(" > "));
    window.__goPage("settings-developer");
    await wait(200);
    log("LAST", $("dev_last").textContent);
    window.__goPage("settings-server");
    await wait(100);
    $("dev_save").click();
    await wait(200);
    log("DEV_SET keys:", Object.keys(calls("dev_set").at(-1)?.[1].form ?? {}).join(","));
    log("LEAK", JSON.stringify(window.__mockCalls.filter((c) => c[0] !== "dev_cloud_set_key")).includes("PROBE"));
    log("TOTAL refreshes:", window.__refreshes);
    log("DRIVE DONE");
  })().catch((e) => log("DRIVE FAILED", String(e)));
});
