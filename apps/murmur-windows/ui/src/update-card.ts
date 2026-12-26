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
  | { state: "waiting"; version: string; busy: "dictation" | "meeting" | "backup" }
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

/** Read out when it changes, so the percent isn't here. */
function text(v: View): string {
  if (v.state === "waiting") return `Installs after your ${v.busy}.`;
  if (v.state === "installing") return "Murmur starts again by itself.";
  return v.state === "failed" ? v.error : "";
}

function line(id: string, s: string): void {
  const e = $<HTMLElement>(id);
  if (e.textContent !== s) e.textContent = s;
}

function render(v: View): void {
  const card = $<HTMLElement>("update_card");
  const buttons = { update_notes: v.state === "available" && v.notes.length > 0, update_go: v.state === "available" || v.state === "failed", update_cancel: v.state === "downloading" || v.state === "waiting" };
  const inCard = card.contains(document.activeElement);
  // The page saves what is being typed when its box is left.
  if (v.state === "installing" && view.state !== "installing") (document.activeElement as HTMLElement | null)?.blur();
  view = v;
  card.hidden = v.state === "none";
  line("update_title", TITLE[v.state]);
  line("update_version", v.state === "none" ? "" : `Murmur ${v.version}${v.state === "downloading" ? ` · ${v.percent}%` : ""}`);
  line("update_notes", v.state === "available" ? (v.notes[0] ?? "") : "");
  line("update_text", text(v));
  line("update_go", v.state === "failed" ? "Try again" : "Update");
  for (const [id, on] of Object.entries(buttons)) $<HTMLElement>(id).hidden = !on;
  // The button just used is gone: the keyboard stays here.
  if (inCard && !card.contains(document.activeElement)) card.focus();
}

export const updateCard = {
  async init(): Promise<void> {
    $<HTMLElement>("update_notes").addEventListener("click", () => {
      if (view.state === "available") whatsNew.show({ version: view.version, items: view.notes });
    });
    $<HTMLElement>("update_go").addEventListener("click", () => void invoke("update_install"));
    $<HTMLElement>("update_cancel").addEventListener("click", (e) => {
      // Not by the second half of a double click on Update.
      if (e.detail < 2) void invoke("update_cancel");
    });
    await onEvent<View>("update:changed", (e) => render(e.payload));
    // Null in a build without updates.
    render((await invoke<View | null>("update_state")) ?? { state: "none" });
  },
};
