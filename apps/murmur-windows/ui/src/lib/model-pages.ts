// Pure rules behind the decluttered Speech to text and AI cleanup pages:
// the This PC model status chip, the "AI engines are skipped" warning, the
// formatting rules that follow the cleanup level (D27), the one "Give up
// after" that sets every cleanup engine's time limit, the Murmur server
// engine lines (D98) and `languageNames` ("he" → "Hebrew"). No DOM, so
// node tests run them on the built dist.

import { engineBadge, type Badge } from "./engine-status.js";
import type { CloudProvider, DevForm, Health, ServerModel } from "./types.js";

/** A speech model in the catalogue, as far as the chip needs it. */
export interface PcModelEntry {
  id: string;
  engine: string;
  dest: string;
  language?: string;
  installed: boolean;
  size: number;
}

/** Windows paths compare without case and with either slash. */
const samePath = (a: string, b: string): boolean => a.replace(/\//g, "\\").toLowerCase() === b.replace(/\//g, "\\").toLowerCase();

/** The catalogue model the This PC engine loads: `engine`'s entry at `path` (empty = `defaultPath`). */
export function pcModelEntry<T extends PcModelEntry>(catalog: T[], engine: string, path: string, defaultPath: string): T | undefined {
  const want = path.trim() || defaultPath;
  if (!want) return undefined;
  return catalog.find((c) => c.engine === engine && !c.language && samePath(c.dest, want));
}

export type ChipKind = "success" | "light" | "warning" | "destructive";

/** What the chip next to "This PC model" shows: a badge, or a Download button instead. */
export interface PcModelChip {
  text: string;
  kind: ChipKind;
  download: boolean;
}

/**
 * The status chip of the This PC model. `status` is the backend's model
 * state (`model:status`). A cold model nobody loaded yet is "idle" (D94) and
 * reads "On standby"; an installed model that is not ready reads "Installed",
 * never "Loading".
 */
export function pcModelChip(o: {
  status: string;
  entry?: PcModelEntry;
  canDownload: boolean;
  busy: boolean;
}): PcModelChip {
  const chip = (text: string, kind: ChipKind): PcModelChip => ({ text, kind, download: false });
  if (o.busy) return chip("Downloading…", "light");
  if (o.status === "ready") return chip("Ready", "success");
  if (o.status === "failed") return chip("Failed", "destructive");
  if (o.entry && !o.entry.installed) return o.canDownload ? { text: "", kind: "light", download: true } : chip("Not downloaded", "warning");
  if (o.status === "missing") return chip("Missing", "destructive");
  if (o.status === "idle") return chip("On standby", "light");
  return o.entry ? chip("Installed", "light") : chip("", "light");
}

/**
 * The chip next to AI cleanup's "This PC model": shown only for a model
 * that is here and not downloading ("In use" when cleanup loads it); a
 * model not here yet gets Download / Import buttons instead (null).
 */
export function llmModelChip(o: { installed: boolean; inUse: boolean; busy: boolean }): PcModelChip | null {
  if (!o.installed || o.busy) return null;
  return o.inUse ? { text: "In use", kind: "success", download: false } : { text: "Installed", kind: "light", download: false };
}

/** The level that runs no AI model (D27): Rules only. */
export const noAiLevel = (level: string): boolean => level === "none";

/** The inline warning under the cleanup order: an AI engine is on but the level runs no AI. */
export function skippedWarning(level: string, levelName: string, aiEngineOn: boolean): string {
  return aiEngineOn && noAiLevel(level) ? `AI engines are skipped at ${levelName}.` : "";
}

/** The backend's accepted cloud cleanup limits (murmur-router CLEANUP_TIMEOUT_RANGE_MS, CUSTOM_…). */
const CLOUD_RANGE: Record<CloudProvider, [number, number]> = {
  openrouter: [800, 8000],
  custom: [800, 30000],
};

/** The cloud's time limit for the one "Give up after" value: the same, within what the provider accepts. */
export function cloudTimeout(provider: CloudProvider, ms: number): number {
  const [lo, hi] = CLOUD_RANGE[provider];
  return Math.min(hi, Math.max(lo, ms));
}

/** "2.5 seconds". */
export const seconds = (ms: number): string => `${ms / 1000} seconds`;

/**
 * Under "Give up after" while the cloud engine is on and still has its own
 * limit (saved before the two were merged): says so until a time is picked.
 * `cloudMs` null = the cloud is off or not in this build.
 */
export function timeoutNote(localMs: number, provider: CloudProvider, cloudMs: number | null): string {
  if (cloudMs === null || cloudMs === cloudTimeout(provider, localMs)) return "";
  return `The cloud still waits ${seconds(cloudMs)}; pick a time to use one for all.`;
}

/** English names of language codes ("he" → "Hebrew"); the codes without Intl.DisplayNames. */
export function languageNames(codes: string[]): string[] {
  try {
    const dn = new Intl.DisplayNames(["en"], { type: "language" });
    return codes.map((c) => {
      try {
        return dn.of(c) ?? c;
      } catch {
        return c;
      }
    });
  } catch {
    return codes;
  }
}

/** The server's own words: very long ones are cut. */
const cut = (s: string, max = 80): string => (s.length > max ? `${s.slice(0, max)}…` : s);
const modelName = (m?: ServerModel): string => cut(m?.title || m?.id || "");

type Answer = Pick<Health, "ok" | "asr_model" | "llm" | "models"> | null | undefined;

/** The server's default speech model by title; an older server names no `models`: its `asr_model`. */
export function serverSpeechModel(h: Answer): string {
  return h?.ok ? modelName(h.models?.speech) || cut(h.asr_model ?? "") : "";
}

/**
 * The models the Murmur server runs, from its health answer: "Parakeet · Hebrew: Zipformer" and
 * the AI cleanup model ("" = none, not named, or the server didn't answer).
 */
export function serverInUse(h: Answer): { speech: string; cleanup: string } {
  if (!h?.ok) return { speech: "", cleanup: "" };
  const languages = Object.entries(h.models?.languages ?? {}).filter(([, m]) => modelName(m));
  const names = languageNames(languages.map(([code]) => code));
  const speech = [serverSpeechModel(h), ...languages.map(([, m], i) => `${names[i]}: ${modelName(m)}`)];
  return { speech: cut(speech.filter(Boolean).join(" · "), 300), cleanup: h.llm ? modelName(h.models?.cleanup) : "" };
}

/** What makes it another server, or another key; an empty token with `token_saved` is the saved one. */
export function serverKey(f: Pick<DevForm, "host" | "port" | "tls_pin_sha256" | "token" | "token_saved">): string {
  return JSON.stringify([f.host, f.port, f.tls_pin_sha256, f.token, !f.token && !!f.token_saved]);
}

/** The router's word on the saved server, and the form as saved and as typed. */
interface ServerKnown {
  /** The router's newest contact with the saved server (`dev:route`). */
  health: Health | null | undefined;
  saved: DevForm;
  /** The form's fields (default: nothing typed). */
  fields?: DevForm;
  /** The last Test of fields other than the saved ones, and their [serverKey]. */
  tested?: { server: string; health: Health } | null;
}

export interface ServerState {
  badge: Badge;
  /** The saved server's newest contact worked; null = none yet. */
  up: boolean | null;
  /** The saved server's default speech model ("" = not known, or it is down). */
  name: string;
  /** What is known about the server in the fields: the result box and "in use". */
  answer: Health | null;
  inUse: { speech: string; cleanup: string };
}

/**
 * D254: everything the app shows about the Murmur server, from the router's one newest contact.
 * Only a Test of a server that isn't saved is known here alone, and only while the fields name it.
 */
export function serverState(o: ServerKnown): ServerState {
  const health = o.health ?? null;
  const fields = serverKey(o.fields ?? o.saved);
  const edited = fields !== serverKey(o.saved);
  const answer = edited ? (o.tested?.server === fields ? o.tested.health : null) : health;
  const up = health ? health.ok : null;
  return { badge: engineBadge(!!o.saved.host, up, edited), up, name: serverSpeechModel(health), answer, inUse: serverInUse(answer) };
}
