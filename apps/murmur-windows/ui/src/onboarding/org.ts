// "Set up with my organization" (D222): the server's address and the
// Murmur key, then three commands (src/app/org_page.rs) one after the other:
// connect, apply the organization setup, get its speech model. One that fails is
// tried again from there; what worked stays done. What shows when is
// lib/setup-org.ts. Also the "Organization" row on Settings › Murmur server.

import { type DlProgress, progressLine } from "../features/models.js";
import { $, askDialog, button, el } from "../lib/dom.js";
import { urlTls } from "../lib/format.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { prefsStore } from "../lib/prefs-store.js";
import { asFailure, failureLine, isError, leftLine, orgView, type OrgState } from "../lib/setup-org.js";
import { views } from "../lib/views.js";
import { chooseFunction, has, nextBtn, panel, status } from "./state.js";

/** `org_view` */
interface Saved {
  address: string;
  key_saved: boolean;
  applied: boolean;
  name: string;
}
/** `org_connect`: which AI server the organization has, and why it doesn't work with the key just saved for it. */
interface AiServer {
  line: string;
  note: string;
}
/** `org_apply` */
interface Applied {
  notes: string[];
  ask: string[];
  model: boolean;
}
/** `org_install_model`: whether the organization still names a model, and what is left to do. */
interface Installed {
  model: boolean;
  note: string | null;
}

/** What setup's controller (index.ts) does for this step. */
interface Host {
  /** Every page's state from the backend again: a stale copy would be saved back over the new settings. */
  reload(): Promise<void>;
  /** Setup is done: close it. */
  finish(): void;
  /** The numbered steps, from the engine. */
  general(): void;
  /** `wrote`: this screen saved something since it was opened. */
  back(wrote: boolean): void;
}

let host: Host;
let saved: Saved = { address: "", key_saved: false, applied: false, name: "" };
let s: OrgState = { step: 0, running: false, failed: null, model: false, onboarded: false };
let applied: Applied | null = null;
/** The person said yes to replacing what a working setup has, by the address and key in the fields then. */
let agreed = false;
/** The public address the person said yes to without encryption. */
let plainOk = "";
/** The same for the AI server's address, which the server names once it knows the key. */
let aiPlainOk = "";
/** The download the person said yes to, in bytes: what is left of it after a break is no new question. */
let bytes = 0;
let ai: AiServer = { line: "", note: "" };
/** Something was saved since the screen was opened; typing starts the steps over, not this. */
let wrote = false;
let started = 0;

const input = (id: string): HTMLInputElement => $<HTMLInputElement>(id);

function render(): void {
  const v = orgView(s);
  nextBtn("org").textContent = v.next;
  nextBtn("org").disabled = s.running;
  const back = panel("org").querySelector<HTMLButtonElement>('[data-ob="back"]') as HTMLButtonElement;
  back.textContent = v.back;
  back.disabled = v.backOff;
  for (const id of ["ob_org_address", "ob_org_key", "ob_org_pin"]) input(id).disabled = s.running;
  if (v.fingerprint) $<HTMLElement>("ob_org_pin_row").hidden = false;
  $<HTMLElement>("ob_org_anyway").hidden = !v.anyway;
  $<HTMLElement>("ob_org_ai").textContent = s.step > 0 ? ai.line : "";
  const same = input("ob_org_address").value.trim() === saved.address;
  input("ob_org_key").placeholder = saved.key_saved && same ? "Saved" : "";

  $<HTMLElement>("ob_org_steps").hidden = v.marks.every((m) => m === null);
  document.querySelectorAll<HTMLElement>("[data-ob-org-step]").forEach((row, i) => {
    row.hidden = v.marks[i] === null;
    (row.querySelector("[data-ob-org-mark]") as HTMLElement).textContent = v.marks[i] ?? "";
  });
  $<HTMLElement>("ob_org_dl").hidden = !(s.running && s.step === 2);

  const left = leftLine(applied?.notes ?? [], applied?.ask.length ?? 0);
  if (s.failed) status("ob_org_status", failureLine(s.failed), isError(s.failed) ? false : undefined);
  else if (s.step < 3) status("ob_org_status", "");
  else if (left) status("ob_org_status", left);
  else status("ob_org_status", `Ready. Hold ${prefsStore.get()?.shortcuts.ptt || "Right Alt"}, talk, let go.`, true);
  renderAsk();
}

/** D111's note, once the address is typed. */
function plainNote(): void {
  const address = input("ob_org_address").value.trim();
  $<HTMLElement>("ob_org_plain").textContent = address && !urlTls(address) ? "Unencrypted connection" : "";
}

const AUDIO = ["speech", "meetings"];

/** The functions the setup puts on OpenRouter: each waits for the person's yes. */
function renderAsk(): void {
  const box = $<HTMLElement>("ob_org_ask");
  const ask = s.step === 3 ? (applied?.ask ?? []) : [];
  box.hidden = !ask.length;
  box.replaceChildren(
    ...ask.map((f) => {
      const title = views.fns?.find((t) => t.function === f)?.title ?? f;
      const row = el("div", "fl-row");
      const text = el("div", "fl-row-text");
      const what = AUDIO.includes(f) ? "Audio" : "Text";
      text.append(el("div", "fl-row-title", `${title} on OpenRouter`), el("div", "fl-row-desc", `${what} goes to openrouter.ai (zero-retention).`));
      const control = el("div", "fl-row-control");
      const yes = button("Allow", () => void allow(f));
      yes.setAttribute("aria-label", `Allow ${title} on OpenRouter`);
      control.append(yes);
      row.append(text, control);
      return row;
    }),
  );
}

/** The click on Allow is the consent. */
async function allow(f: string): Promise<void> {
  try {
    await chooseFunction(f, "openrouter", true);
    if (applied) applied.ask = applied.ask.filter((x) => x !== f);
    await host.reload();
    render();
    // The button that had the focus is gone: on to the next one.
    (document.querySelector<HTMLElement>("#ob_org_ask button") ?? nextBtn("org")).focus();
  } catch (e) {
    status("ob_org_status", String(e), false);
  }
}

/** The steps from the one that is next, until one stops. */
async function run(): Promise<void> {
  // The folder the last line named: this click is the yes to it.
  const folder = s.failed?.code === "folder" ? s.failed.text : "";
  if (s.failed?.code === "size") bytes = Number(s.failed.text);
  s = { ...s, running: true, failed: null };
  plainNote();
  render();
  try {
    if (s.step === 0) {
      const form = {
        address: input("ob_org_address").value,
        key: input("ob_org_key").value,
        fingerprint: input("ob_org_pin").value,
        plain_ok: plainOk,
        ai_plain_ok: aiPlainOk,
      };
      ai = await invoke<AiServer>("org_connect", { form });
      wrote = true;
      input("ob_org_key").value = "";
      await done();
    }
    if (s.step === 1) {
      applied = await invoke<Applied>("org_apply", { again: agreed });
      if (ai.note) applied.notes.unshift(ai.note);
      s.model = applied.model;
      await done();
    }
    if (s.step === 2) {
      started = Date.now();
      if (s.model) {
        const got = await invoke<Installed>("org_install_model", { folder, bytes });
        s.model = got.model;
        if (got.note) applied?.notes.push(got.note);
      }
      await done();
    }
  } catch (e) {
    s = { ...s, failed: asFailure(e) };
    // Any other failed connection saved nothing (D249).
    if (s.failed?.code === "half_saved") wrote = true;
    // What came before the failure is saved, a model too: Back saves these pages' settings.
    await host.reload().catch((x) => console.error("reload after a failed step", x));
  }
  s = { ...s, running: false };
  render();
  const v = orgView(s);
  const to = v.fingerprint ? input("ob_org_pin") : s.failed?.code === "plaintext" ? input("ob_org_address") : nextBtn("org");
  to.focus({ preventScroll: !v.fingerprint });
}

async function done(): Promise<void> {
  await host.reload();
  saved = await invoke<Saved>("org_view");
  s = { ...s, step: (s.step + 1) as OrgState["step"] };
  render();
}

export const orgStep = {
  init(h: Host): void {
    host = h;
    // Another address or key starts over: what is done was done with the old one.
    for (const id of ["ob_org_address", "ob_org_key", "ob_org_pin"]) {
      input(id).addEventListener("input", () => {
        if (id !== "ob_org_pin") {
          agreed = false;
          aiPlainOk = "";
        }
        bytes = 0;
        s = { ...s, step: 0, failed: null };
        render();
      });
      input(id).addEventListener("keydown", (e) => {
        if (e.key === "Enter" && !s.running) void orgStep.next();
      });
    }
    input("ob_org_address").addEventListener("change", plainNote);
    $<HTMLElement>("ob_org_anyway").addEventListener("click", () => {
      if (s.failed?.code === "ai_plaintext") aiPlainOk = s.failed.text;
      else plainOk = input("ob_org_address").value;
      void run();
    });
    void onEvent<DlProgress>("model:download", (e) => {
      // One model that is done isn't the end: org_install_model says when.
      if (!s.running || s.step !== 2 || e.payload.state === "done") return;
      const p = e.payload;
      const pct = p.total ? Math.floor((p.received / p.total) * 100) : 0;
      const bar = $<HTMLElement>("ob_org_bar");
      bar.setAttribute("aria-valuenow", String(pct));
      (bar.firstElementChild as HTMLElement).style.width = `${pct}%`;
      $<HTMLElement>("ob_org_dl_line").textContent = progressLine({ ...p, started });
    });
    views.onDev(() => void orgRow());
  },

  /** `go`: connect with what is saved, without a click (Reset). */
  async open(go: boolean): Promise<void> {
    saved = await invoke<Saved>("org_view").catch(() => saved);
    s = { step: 0, running: false, failed: null, model: false, onboarded: !!prefsStore.get()?.onboarded };
    applied = null;
    agreed = wrote = false;
    plainOk = aiPlainOk = "";
    bytes = 0;
    ai = { line: "", note: "" };
    input("ob_org_address").value = saved.address;
    input("ob_org_key").value = "";
    input("ob_org_pin").value = "";
    $<HTMLElement>("ob_org_pin_row").hidden = true;
    plainNote();
    render();
    input(saved.address ? "ob_org_key" : "ob_org_address").focus();
    if (go) await orgStep.next();
  },

  async next(): Promise<void> {
    if (s.running) return;
    if (s.step === 3) return host.finish();
    if (s.failed?.code === "no_setup") return s.onboarded ? host.finish() : host.general();
    if (s.onboarded && !agreed) {
      $<HTMLElement>("ob_org_dlg_keys").hidden = !input("ob_org_key").value;
      if (!(await askDialog("ob_org_dlg", "ob_org_dlg_ok", "ob_org_dlg_cancel"))) return;
      agreed = true;
    }
    await run();
  },

  back(): void {
    if (s.running) {
      void invoke("model_download_cancel", { id: "organization" });
      return;
    }
    input("ob_org_key").value = "";
    host.back(wrote);
  },
};

/** Settings › Murmur server › Organization. */
async function orgRow(): Promise<void> {
  if (!has("server")) return;
  const v = await invoke<Saved>("org_view").catch(() => null);
  if (!v) return;
  $<HTMLElement>("org_setup").hidden = v.applied;
  $<HTMLElement>("org_reset").hidden = !v.applied;
  $<HTMLElement>("org_name").textContent = v.applied ? v.name : "";
}
