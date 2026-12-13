// D96, D177: what leaves this PC, built from the Functions map (one engine
// per function), so Data and privacy's "What leaves this PC" rows, the Home
// banner, OpenRouter's "Used for" rows, each function page's "Now" line and
// the spend labels give one answer. Pure, tested in tests/privacy-rows.test.mjs.

import { engineLabel } from "./engine-status.js";
import { urlTls } from "./format.js";
import { ownServerOr } from "./provider-names.js";
import type { FunctionTile, OrView } from "./types.js";

/** What the rows need besides the map. */
export interface Ctx {
  /** The Murmur server's address as typed (its scheme says TLS). */
  host: string;
  or: OrView | null;
  /** This PC's speech and AI model names ("" = unknown). */
  pcSpeech?: string;
  pcAi?: string;
  /** AI cleanup is "Rules only": it sends nothing, whatever its engine. */
  rulesOnly?: boolean;
}

/** Shown while the Functions map is not loaded (or failed): never "nothing leaves". */
export const UNKNOWN = { title: "Where your data goes", line: "Not known yet. Review shows each function's engine." };

/** The functions that send something: AI cleanup at "Rules only" doesn't. */
const sending = (tiles: FunctionTile[], c: Ctx): FunctionTile[] =>
  tiles.filter((t) => !(c.rulesOnly && t.function === "cleanup"));

/** One "What leaves this PC" row. */
export interface LeaveRow {
  title: string;
  desc: string;
  /** The function's page (its Edit link). */
  page: string;
  /** Goes to a third party (OpenRouter). */
  cloud: boolean;
  /** Crosses the network unencrypted (its badge says so). */
  warn: boolean;
}

/** Speech to text and Meetings send audio; every other function sends text. */
export const sendsAudio = (f: string): boolean => f === "speech" || f === "meetings";

const IN_SENTENCE: Record<string, string> = { server: "the Murmur server", own_ai: "the AI server", openrouter: "OpenRouter" };

/** The function's page: Speech to text and AI cleanup have their own. */
export const fnPage = (f: string): string =>
  f === "speech" || f === "cleanup" ? `settings-${f}` : `settings-fn-${f.replace(/_/g, "-")}`;

/** The model `t` runs on its engine ("" = none known; Read aloud's voices aren't models). */
export function fnModel(t: FunctionTile, c: Ctx): string {
  if (t.function === "read_aloud") return "";
  const audio = sendsAudio(t.function);
  const or = c.or;
  switch (t.engine) {
    case "device":
      return (audio ? c.pcSpeech : c.pcAi) ?? "";
    case "server":
      return audio ? "" : (or?.cleanup.status.server_llm_model ?? "");
    case "own_ai":
      return (audio ? or?.stt.custom_model : or?.cleanup.custom.model) ?? "";
    case "openrouter": {
      // Every text function on OpenRouter uses its one text model (the cleanup model).
      const id = (audio ? or?.stt.model : or?.cleanup.model) ?? "";
      return id.split("/").pop() ?? id;
    }
    default:
      return "";
  }
}

/** A function page's read-only line: "Now: Murmur server · gemma-4". */
export function fnNow(t: FunctionTile, c: Ctx): string {
  if (!t.engine) return "Now: Off";
  const m = fnModel(t, c);
  return `Now: ${engineLabel(t.engine)}${m ? ` · ${m}` : ""}`;
}

/** `t` sends to the Murmur server or the AI server over plain http / ws. */
export function unencrypted(t: FunctionTile, c: Ctx): boolean {
  if (t.engine === "server") return !!c.host && !urlTls(c.host);
  return t.engine === "own_ai" && !!c.or?.cleanup.custom.plain_http;
}

/** A function page's warning: "Audio goes to the Murmur server unencrypted." ("" = none). */
export function unencryptedLine(t: FunctionTile, c: Ctx): string {
  if (!unencrypted(t, c)) return "";
  return `${sendsAudio(t.function) ? "Audio" : "Text"} goes to ${IN_SENTENCE[t.engine ?? ""]} unencrypted.`;
}

/** One row per function on an engine off this PC: "Text to OpenRouter: Commands & plugins"; null = map not loaded. */
export function leaveRows(tiles: FunctionTile[] | null, c: Ctx): LeaveRow[] | null {
  if (!tiles) return null;
  return sending(tiles, c)
    .filter((t) => t.engine && t.engine !== "device")
    .map((t) => {
      const e = t.engine ?? "";
      const where = e === "server" ? c.host || "No address set" : e === "own_ai" ? ownServerOr(c.or?.cleanup.custom.host) : "";
      const zdr = e === "openrouter" && c.or?.privacy.zdr ? "zero-retention only" : "";
      return {
        title: `${sendsAudio(t.function) ? "Audio" : "Text"} to ${IN_SENTENCE[e]}: ${t.title}`,
        desc: [where, fnModel(t, c), zdr].filter(Boolean).join(" · "),
        page: fnPage(t.function),
        cloud: e === "openrouter",
        warn: unencrypted(t, c),
      };
    });
}

/** The Home banner: "nothing goes to a third party" only while no function uses OpenRouter. */
export function homePrivacy(all: FunctionTile[] | null, c: Ctx): { title: string; line: string } {
  if (!all) return UNKNOWN;
  const tiles = sending(all, c);
  const third = tiles.filter((t) => t.engine === "openrouter");
  if (third.length) {
    return {
      title: third.some((t) => sendsAudio(t.function)) ? "Your voice can go to OpenRouter" : "Some text goes to OpenRouter",
      line: `Sent to OpenRouter: ${third.map((t) => t.title).join(", ")}.`,
    };
  }
  if (tiles.some((t) => t.engine === "server" || t.engine === "own_ai")) {
    return { title: "Your voice stays on your devices", line: "Runs on this PC or your own servers. Nothing goes to a third party." };
  }
  return { title: "Your voice stays on this PC", line: "Everything runs on this PC. Nothing is sent over the network." };
}

/** The functions on OpenRouter now that send audio (or text): "Commands & plugins"; "" = none. A hint, not who spent it. */
export function usedByNow(tiles: FunctionTile[] | null, audio: boolean): string {
  return (tiles ?? [])
    .filter((t) => t.engine === "openrouter" && sendsAudio(t.function) === audio)
    .map((t) => t.title)
    .join(", ");
}
