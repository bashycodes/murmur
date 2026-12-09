// Which settings page the Murmur bar's "Fix →" link opens for a bubble
// text (src/overlay.ts). Pure, so `npm test` checks it on the built dist.

// Settings pages the Murmur bar may open (src/app.rs OVERLAY_SETTINGS_PAGES).
export type FixPage = "settings-speech" | "settings-cleanup" | "settings-openrouter" | "settings-engines";
export interface Fix {
  page: FixPage;
  label: string;
}

/** Which settings page fixes what the bubble says; null = nothing to fix
 *  there ("No speech heard", a microphone or paste error). Cloud first:
 *  "Cloud STT failed (…); used your server" is about OpenRouter. */
export function fixFor(text: string): Fix | null {
  if (/AI cleanup model not found/i.test(text)) return { page: "settings-cleanup", label: "Choose a model →" };
  if (/(speech|whisper|parakeet) model (not found|failed)|model file not found/i.test(text)) {
    return { page: "settings-speech", label: "Choose a model →" };
  }
  // A key, certificate or missing setup is fixed where the key is entered.
  if (/(cloud stt|openrouter).*(key|certificate|isn't set up)/i.test(text)) return { page: "settings-engines", label: "Fix →" };
  if (/cloud stt|openrouter/i.test(text)) return { page: "settings-openrouter", label: "Fix →" };
  if (/cloud cleanup|ai cleanup/i.test(text)) return { page: "settings-cleanup", label: "Fix →" };
  if (/dictation disabled|local model not loaded/i.test(text)) return { page: "settings-speech", label: "Fix →" };
  // The server's address and token are on the Engines page.
  if (/server/i.test(text)) return { page: "settings-engines", label: "Fix →" };
  return null;
}
