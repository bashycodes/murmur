// The plugin templates ("New plugin" picker on the Plugins page): the graph
// each one opens the editor with. Pure, so tests/voice-actions.test.mjs can
// run it. A template with a `script` has its starter script copied to
// %APPDATA%\Murmur\actions first (src/action_templates.rs, never
// overwritten); the editor gets that copy's path. None sets a shortcut.
// D189: Polish and Prompt Builder (D32's built-in transforms) run on
// selected text; their ids match src/transforms.rs's migration.

import { ensureLayout, fromLinear, type AiStep, type Linear, type VoiceAction } from "./voice-actions.js";

/** D197: a value a template's script reads from environment variable
 *  `env`, set on its script step instead: a token (Credential Manager,
 *  `plugin_secret_set`), or a folder / file kept in the step's `env`. Left
 *  empty, the user's own variable still applies. */
export interface Setup {
  env: string;
  kind: "secret" | "folder" | "file";
  label: string;
}

export interface Card {
  /** Stored as the action's `template`. */
  id: string;
  title: string;
  desc: string;
  /** A bundled script (src/actions/templates/) the action runs. */
  script?: string;
  /** Where it sends when it runs no script. */
  sink?: "webhook" | "paste";
  ai?: AiStep;
  /** D191: the plugin's icon id (lib/plugin-icons.ts). */
  icon?: string;
  setup?: Setup[];
}

export const CARDS: Card[] = [
  { id: "blank", title: "Blank", desc: "Pastes where you are; change it to anything.", sink: "paste" },
  {
    id: "ticktick",
    title: "TickTick task",
    desc: "Adds a task to your TickTick list.",
    script: "ticktick_add.py",
    icon: "task_alt",
    setup: [{ env: "TICKTICK_TOKEN", kind: "secret", label: "TickTick token" }],
    ai: {
      prompt: "A task for my to-do list.",
      fields: [{ name: "title" }, { name: "due", hint: "YYYY-MM-DD or null" }, { name: "list", hint: "list name or null" }],
    },
  },
  {
    id: "agent",
    title: "Start Claude agent",
    desc: "Gives what you say to a Claude agent in a folder you choose.",
    script: "start_agent.py",
    icon: "smart_toy",
    setup: [{ env: "MURMUR_AGENT_DIR", kind: "folder", label: "Agent's folder" }],
  },
  { id: "webhook", title: "Send to webhook", desc: "Sends what you say to a web address you set.", sink: "webhook", icon: "webhook" },
  { id: "script", title: "Python script", desc: "Runs your own Python script on what you say.", script: "example.py", icon: "code" },
  {
    id: "notes",
    title: "Notes file",
    desc: "Saves each note to a file you choose.",
    script: "append_note.py",
    icon: "edit_note",
    setup: [{ env: "MURMUR_NOTES_FILE", kind: "file", label: "Notes file" }],
  },
  {
    id: "polish",
    title: "Polish",
    desc: "Select text and tap the shortcut: it is rewritten clearer and tighter in its place.",
    sink: "paste",
    icon: "wand_stars",
    ai: {
      prompt:
        "Polish this text: make it clearer and more concise. Fix grammar, spelling and awkward phrasing, cut filler and repetition, and keep the meaning, the tone, the language and any formatting the text already has. Don't add new content.",
      fields: [{ name: "text", hint: "the rewritten text" }],
    },
  },
  {
    id: "prompt_builder",
    title: "Prompt Builder",
    desc: "Select a rough request and tap the shortcut: it becomes a clear prompt for an AI assistant.",
    sink: "paste",
    icon: "psychology",
    ai: {
      prompt:
        "Rewrite this rough request as a clear, well-structured prompt for an AI assistant. State the goal first, then the relevant context, constraints and the expected output format. Keep every requirement the text states and invent none; write it as the request itself, addressed to the assistant.",
      fields: [{ name: "text", hint: "the rewritten text" }],
    },
  },
];

/** Each template's "Use when…" example and test sample (W11). Android's
 *  Plugins.EXAMPLES holds the same entry for an id both apps have; its
 *  PluginExamplesTest checks they agree. Blank has none. */
export const EXAMPLES: Record<string, [useWhen: string, sample: string]> = {
  ticktick: ["I ask to add a task or a reminder", "remind me to water the plants tomorrow morning"],
  agent: ["I ask an agent to change something in my project", "add a dark mode switch to the settings page"],
  webhook: ["I want to send something to my web app", "log a thirty minute run in the park"],
  script: ["I want my script to handle what I say", "count the words in this sentence"],
  notes: ["I want to save a note", "idea: a reading list for the summer trip"],
  polish: ["I ask to polish selected text", "so um the review moved to thursday i think"],
  prompt_builder: ["I ask to turn a rough request into a prompt", "make a script that renames my photos by date"],
};

/** The fields a plugin made from `template` shows on its script step. */
export const setupFor = (template: string | undefined): Setup[] => CARDS.find((c) => c.id === template)?.setup ?? [];

/** Test sample when the template has none (custom plugins). */
export const FALLBACK_SAMPLE = "remind me to water the plants tomorrow morning";

/** The "Use when…" placeholder: the template's example, else one from
 *  the plugin's name. */
export function useWhenHint(template: string | undefined, name: string): string {
  const ex = EXAMPLES[template ?? ""]?.[0];
  if (ex) return `e.g. ${ex}`;
  return name.trim() ? `e.g. I ask for “${name.trim()}”` : "e.g. I ask to send it to my notes";
}

/** The test sample of a plugin made from `template`. */
export const sampleFor = (template: string | undefined): string => EXAMPLES[template ?? ""]?.[1] ?? FALLBACK_SAMPLE;

/** The editor's pre-fill for `card`; `path` = its script's copy. */
export function prefill(card: Card, path = ""): Linear {
  return {
    name: card.id === "blank" ? "" : card.title,
    enabled: true,
    chord: "",
    ai: card.ai ? { prompt: card.ai.prompt, fields: card.ai.fields.map((f) => ({ ...f })) } : null,
    primary: card.script ? { kind: "script", url: "", path } : { kind: card.sink ?? "paste", url: "" },
  };
}

/** The graph a new plugin `id` from `card` opens with (laid out). */
export function templateAction(card: Card, path: string, id: string): VoiceAction {
  const base = { id, template: card.id, ...(card.icon ? { icon: card.icon } : {}) };
  return ensureLayout(fromLinear(prefill(card, path), base));
}
