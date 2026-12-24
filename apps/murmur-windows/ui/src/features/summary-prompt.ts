// Settings → Functions › Summaries: the prompt a meeting summary is written
// with (D216). The field starts from Murmur's own prompt; the backend stores
// that text as "" (not edited), so later versions of it still arrive, and
// refuses one that is too long. Reset puts Murmur's prompt back.

import { $, setStatus, showSaved } from "../lib/dom.js";
import { invoke } from "../lib/ipc.js";
import { prefsStore } from "../lib/prefs-store.js";
import type { Feature } from "../lib/router.js";
import { Serial } from "../lib/serial.js";

const MSG = "summary_prompt_msg";
const saves = new Serial();
let murmurs = "";

const field = (): HTMLTextAreaElement => $<HTMLTextAreaElement>("summary_prompt");

function showReset(): void {
  $<HTMLButtonElement>("summary_prompt_reset").hidden = field().value.trim() === murmurs;
}

function fill(stored: string): void {
  field().value = stored || murmurs;
  showReset();
}

async function save(text: string): Promise<void> {
  try {
    await prefsStore.save({ summary_prompt: text });
    const p = await prefsStore.load();
    // Changed again meanwhile: that text's own save is next in line.
    if (field().value === text) fill(p.summary_prompt ?? "");
    showSaved(MSG, field().closest(".fl-row"));
  } catch (e) {
    setStatus(MSG, String(e), false);
  }
}

export const summaryPrompt: Feature = {
  init(): void {
    const reset = $<HTMLButtonElement>("summary_prompt_reset");
    field().addEventListener("input", showReset);
    field().addEventListener("change", () => {
      const text = field().value;
      void saves.run(() => save(text));
    });
    // Leaving the field would save the text Reset is about to drop.
    reset.addEventListener("mousedown", (e) => e.preventDefault());
    reset.addEventListener("click", () => {
      field().focus();
      fill("");
      void saves.run(() => save(murmurs));
    });
  },
  // Only this field changes the prompt, so it is not refilled on every prefs
  // save: that would take back a refused text the user is still shortening.
  async load(): Promise<void> {
    murmurs = await invoke<string>("summary_prompt_default");
    fill(prefsStore.get()?.summary_prompt ?? "");
  },
};
