// The sidebar's update card (D232): a newer Murmur on the server, one click
// that installs it, and what became of the click. Hidden otherwise.

import { $ } from "./lib/dom.js";
import { invoke, onEvent } from "./lib/ipc.js";
import { whatsNew } from "./whats-new.js";

/** `updates::View`. */
type View =
  | { state: "none" }
  | { state: "available"; version: string; notes: string[] }
  | { state: "downloading"; version: string; percent: number }
  | { state: "waiting"; version: string; busy: "dictation" | "meeting" }
  | { state: "installing"; version: string }
  | { state: "failed"; version: string; error: string };

const TITLE = {
  none: "",
  available: "Update available",
  downloading: "Downloading update",
  waiting: "Update is ready",
  installing: "Installing update",
  failed: "Update failed",
};

let view: View = { state: "none" };

function text(v: View): string {
  if (v.state === "downloading") return `${v.percent}%`;
  if (v.state === "waiting") return `Installs after your ${v.busy}.`;
  if (v.state === "installing") return "Murmur opens again by itself.";
  return v.state === "failed" ? v.error : "";
}

/** A line, hidden when empty. */
function line(id: string, s: string): void {
  const e = $<HTMLElement>(id);
  if (e.textContent !== s) e.textContent = s;
  e.hidden = !s;
}

function render(v: View): void {
  view = v;
  $<HTMLElement>("update_card").hidden = v.state === "none";
  line("update_title", TITLE[v.state]);
  line("update_version", v.state === "none" ? "" : `Murmur ${v.version}`);
  line("update_notes", v.state === "available" ? (v.notes[0] ?? "") : "");
  line("update_text", text(v));
  line("update_go", v.state === "available" ? "Update" : v.state === "failed" ? "Try again" : "");
}

export const updateCard = {
  async init(): Promise<void> {
    $<HTMLElement>("update_notes").addEventListener("click", () => {
      if (view.state === "available") whatsNew.show({ version: view.version, items: view.notes });
    });
    $<HTMLElement>("update_go").addEventListener("click", () => void invoke("update_install"));
    await onEvent<View>("update:changed", (e) => render(e.payload));
    // Null in a build without updates.
    render((await invoke<View | null>("update_state")) ?? { state: "none" });
  },
};
