// A plugin's "Show in a pop-up" output (D135). src/app.rs opens this window
// with the result in `window.__MURMUR_POPUP__` (an init script, never the
// URL): the cleaned text, or the AI step's fields as `name: value` lines.
// The only commands it may call are `clipboard_copy`, `plugin_popup_fit`
// and closing itself (capabilities/plugin-popup.json).

import { invoke } from "./lib/ipc.js";
import { followSystemTheme } from "./lib/theme.js";

followSystemTheme();

const text = window.__MURMUR_POPUP__ ?? "";
(document.getElementById("pp-text") as HTMLPreElement).textContent = text;

// Same measure-and-resize as the meeting prompt: the window takes the
// card's natural height (the shell clamps it; longer text scrolls).
const card = document.querySelector(".pp") as HTMLElement;
void document.fonts.ready.then(() => {
  card.style.minHeight = "0";
  card.style.maxHeight = "none";
  const height = Math.ceil(card.getBoundingClientRect().height);
  card.style.minHeight = card.style.maxHeight = "";
  void invoke("plugin_popup_fit", { height });
});

function close(): void {
  void window.__TAURI__.window.getCurrentWindow().close();
}

const copy = document.getElementById("pp-copy") as HTMLButtonElement;
copy.addEventListener("click", () => {
  void invoke("clipboard_copy", { text }).then(
    () => (copy.textContent = "Copied"),
    () => (copy.textContent = "Couldn't copy"),
  );
});
(document.getElementById("pp-close") as HTMLButtonElement).addEventListener("click", close);
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") close();
});
