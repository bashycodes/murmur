// D120: setting up the user's own AI server (an OpenAI-compatible one such
// as a LiteLLM proxy, D52) in as few steps as the Murmur server: the
// address their Murmur server recommends, the model picked from what Test
// connection listed, and which provider still asks for consent. Pure, so
// `npm test` runs it on the built dist without a page.

import type { CleanupEngine, CleanupRoute, CloudProvider } from "./types.js";

/**
 * The cleanup order once the own AI server is chosen: the cloud cleaner
 * (which is that server) first, every other engine after it in its current
 * order, as fallbacks. The same rule as the backend's when it becomes ready.
 */
export function ownServerFirst(engines: CleanupEngine[]): CleanupRoute[] {
  return ["cloud", ...engines.map((e) => e.route).filter((r) => r !== "cloud")];
}

/**
 * The address field's value: the saved address; while none is saved, what
 * the user has typed; else the address their Murmur server recommends
 * (`hello_ok.ai_server`). A recommendation only fills an empty field and is
 * saved only when the user picks the server.
 */
export function addressValue(saved: string, typed: string, recommended: string | null | undefined): string {
  if (saved.trim()) return saved;
  if (typed.trim()) return typed;
  return recommended?.trim() ?? "";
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

/**
 * Whether turning a provider on asks for consent first. Only OpenRouter, a
 * third party, does; the user's own AI server does not (D120): typing its
 * address is the consent, for text and audio.
 */
export function asksConsent(provider: CloudProvider): boolean {
  return provider === "openrouter";
}

/** The one-line warning for a plain-http address (no blocking step); `""` for https. */
export function plainHttpLine(url: string): string {
  return /^\s*http:\/\//i.test(url)
    ? "This address starts with http, so your key and your words cross the network unencrypted. Use https if your AI server supports it."
    : "";
}
