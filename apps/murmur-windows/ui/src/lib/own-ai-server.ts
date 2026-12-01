// D121: setting up the user's own AI server (an OpenAI-compatible one such
// as a LiteLLM proxy, D52) in as few steps as the Murmur server: the
// address their Murmur server recommends, the model picked from what Test
// connection listed, and the test's arguments. Pure, so `npm test` runs it
// on the built dist without a page.

import type { CleanupEngine, CleanupRoute } from "./types.js";

/**
 * The cleanup order once the own AI server is chosen: the cloud cleaner
 * (which is that server) first, every other engine after it in its current
 * order, as fallbacks. The same rule as the backend's when it becomes ready.
 */
export function ownServerFirst(engines: CleanupEngine[]): CleanupRoute[] {
  return ["cloud", ...engines.map((e) => e.route).filter((r) => r !== "cloud")];
}

/**
 * The address field's new value, or `null` to leave it as the user left it:
 * once they edited the field this session (even to empty) nothing replaces
 * it. Otherwise the saved address, else the one their Murmur server
 * recommends (`hello_ok.ai_server`), which is saved only when they pick it.
 */
export function addressValue(saved: string, edited: boolean, recommended: string | null | undefined): string | null {
  if (edited) return null;
  return saved.trim() ? saved : (recommended?.trim() ?? "");
}

/** What a test shows when the saved key is for another address (it is not sent there, D121). */
export const KEY_FOR_ANOTHER_ADDRESS = "Type this server's API key: the saved one is for another address.";

/**
 * `dev_or_custom_models`' arguments: the typed key goes with the test (it is
 * saved only once the server answers); without one the backend sends the
 * saved key only to the host it was typed with. There is no consent flag:
 * a test never moves the saved key to another address (D121).
 */
export function modelsArgs(baseUrl: string, typedKey: string): { baseUrl: string; key: string | null } {
  return { baseUrl: baseUrl.trim(), key: typedKey.trim() || null };
}

/** Ids that are not chat models: speech, embeddings, images, moderation. */
const NOT_CHAT = /embed|whisper|transcri|tts|speech|audio|rerank|moderation|dall-?e|image|vision-only/i;

/**
 * The cleanup model to preselect from the server's list: the saved one when
 * it is still listed (or the server lists none), else the first chat model
 * (not a speech model the server listed, not an embedding or image model),
 * else the first id. `""` when there is nothing to pick.
 */
export function pickCleanupModel(ids: string[], speech: string[], saved: string): string {
  if (saved && (ids.length === 0 || ids.includes(saved))) return saved;
  return ids.find((id) => !speech.includes(id) && !NOT_CHAT.test(id)) ?? ids[0] ?? "";
}

/** The one-line warning for a plain-http address (no blocking step); `""` for https. */
export function plainHttpLine(url: string): string {
  return /^\s*http:\/\//i.test(url)
    ? "This address starts with http, so your key and your words cross the network unencrypted. Use https if your AI server supports it."
    : "";
}
