// The single owner of prefs.json on this page: the ONLY caller of
// `set_prefs`. Pages save a patch of the fields they own; the backend
// lays it over the saved prefs, so a save never rolls back another page's,
// or the backend's own. Field names mirror `src/prefs.rs` (snake_case).

import { invoke } from "./ipc.js";
import type { ModelSource } from "./model-source.js";
import type { VoiceActions } from "./voice-actions.js";

export interface DictEntry {
  word: string;
  replacement?: string | null;
  isSnippet?: boolean;
}

export interface Prefs {
  shortcuts: {
    ptt: string;
    hands_free: string;
    command: string;
    /** D90: hold to paste the dictation translated (older backends: absent). */
    translate?: string;
    paste_last: string;
    copy_last: string;
    scratchpad?: string;
    new_note?: string;
    meeting?: string;
    /** D170: hold, speak, and Auto runs the plugin that fits ("" / absent = off). */
    auto?: string;
  };
  microphone: string | null;
  languages: string[];
  /** D37 "Keyboard language": each dictation uses the foreground window's layout language. */
  keyboard_language?: boolean;
  /** D90: the Translate shortcut's language ("" = the other keyboard language). */
  translate_to?: string;
  /** Read aloud: Reading speed, 0.5-2.0 (1 = normal). */
  read_aloud_speed?: number;
  /** Read aloud: an installed voice's id ("" = automatic by language). */
  read_aloud_voice?: string;
  /** Read aloud on the own AI server: its speech model ("" = off) and voice ("" = its default). */
  read_aloud_server_model?: string;
  read_aloud_server_voice?: string;
  enable_sounds: boolean;
  mute_audio_while_dictating: boolean;
  launch_at_login: boolean;
  cleanup_level: string;
  raw_mode: boolean;
  styles: { personal: string; work: string; email: string; other: string };
  /** "Style per app": exe stem or web host -> bucket (D27). */
  app_buckets: Record<string, string>;
  dictionary: DictEntry[];
  paste_method: string;
  restore_clipboard: boolean;
  max_dictation_minutes: number;
  hands_free_silence_ms: number;
  retention: string;
  /** Recordings kept for History "Retry" (the newest rows; 0 = none). */
  retry_audio_keep?: number;
  model_path: string | null;
  asr_engine: string;
  parakeet_model_dir: string | null;
  /** Model of the Hebrew route (D33): "zipformer" | "parakeet_he" | "ivrit_turbo" | "none". */
  hebrew_model?: string;
  /** A Hebrew model folder from the server's library (D41); null = the catalogue folder. */
  hebrew_model_dir?: string | null;
  /** "Download from" while a server is set (D79). */
  model_source: ModelSource;
  /** Language-ID model from the server's library (D41); null = the default file. */
  lid_model_path?: string | null;
  llm_enabled: boolean;
  llm_model_path: string | null;
  llm_timeout_ms: number;
  learn_from_edits: boolean;
  /** Notetaker meeting detection (D48): off (default) / ask / auto. */
  meeting_detection?: "off" | "ask" | "auto";
  /** The user's summary prompt; "" = Murmur's own (D216). */
  summary_prompt?: string;
  /** First-run setup finished or skipped (false only on a fresh install). */
  onboarded?: boolean;
  /** "What's new in Murmur 2.0" not seen yet (true only after an upgrade from 1.x, D181). */
  whats_new_2?: boolean;
  /** Plugins (lib/voice-actions.ts); older backends: absent. */
  voice_actions?: VoiceActions;
  [k: string]: unknown;
}

type Listener = (p: Prefs) => void;

let current: Prefs | null = null;
/** What each save under way sends, oldest first. */
let sending: Partial<Prefs>[] = [];
const listeners: Listener[] = [];

/** `p` with the saves under way: what the pages show. */
function shownFrom(p: Prefs): Prefs {
  return Object.assign({ ...p }, ...sending);
}

function publish(p: Prefs): void {
  current = p;
  const shown = shownFrom(p);
  for (const l of listeners) l(shown);
}

export const prefsStore = {
  /** The last saved (or loaded) prefs; null before `load()`. */
  get(): Prefs | null {
    return current;
  },

  /** Called with the new prefs after every load, save or adopt, and in them
   *  what other saves still send: a page must not go back to the old value. */
  subscribe(l: Listener): void {
    listeners.push(l);
  },

  async load(): Promise<Prefs> {
    const p = await invoke<Prefs>("get_prefs");
    publish(p);
    return p;
  },

  /** Save `patch` over the saved prefs. Throws the backend's error. */
  async save(patch: Partial<Prefs>): Promise<Prefs> {
    if (!current) throw new Error("prefs not loaded yet");
    // A copy: the same patch may be sent twice.
    const mine = { ...patch };
    sending.push(mine);
    try {
      await invoke("set_prefs", { prefs: patch });
    } finally {
      sending = sending.filter((s) => s !== mine);
    }
    const next: Prefs = { ...current, ...patch };
    publish(next);
    return next;
  },

  /** Save the fields of a page that the user changed. Those that still show
   *  the last known value are not sent: the backend may have a newer one (a
   *  model import). */
  async saveShown(shown: Partial<Prefs>): Promise<Prefs> {
    if (!current) throw new Error("prefs not loaded yet");
    const was = shownFrom(current);
    const changed = Object.entries(shown).filter(([k, v]) => JSON.stringify(v) !== JSON.stringify(was[k]));
    return prefsStore.save(Object.fromEntries(changed));
  },

  /** Take prefs the backend changed itself (e.g. `suggestion_accept`). */
  adopt(p: Prefs): void {
    publish(p);
  },
};
