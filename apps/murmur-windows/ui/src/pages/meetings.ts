// Meetings page (Notetaker, D45): record a meeting (mic = "Me", what the
// PC plays = "Others"), then read, copy or delete its transcript. The
// recording is transcribed after it stops, on its own engine, and never
// holds up a dictation. Audio of the last 3 meetings is kept (for Retry);
// transcripts stay until deleted. Backend: `meeting_*` in src/app.rs,
// events `meetings:changed` (src/meetings/mod.rs `View`). Meeting
// detection (D48): `prefs.meeting_detection` = off / ask / auto. AI
// summary + action items (D53): made after the transcript on the cleanup
// order, `meeting_summarise` = Regenerate. The open meeting shows three
// tabs, Transcript (first), Summary and Ask, each keeping its scroll position.
// The language menu (D215) transcribes the meeting again in the picked
// language, once the pick is final (D231) and while its audio is kept. The
// search box filters the list (`meeting_list`) and marks its matches in the
// open meeting. The Summary tab's Context box (D221) saves while typing; the
// next summary uses it.
// A click on Speaker 1, 2, 3 in the transcript names that speaker (D226).
// The Ask tab (D229) answers one question at a time from the meeting, and
// keeps each with its answer until it is deleted.

import { $, askDialog, el, showSaved } from "../lib/dom.js";
import { Drafts } from "../lib/drafts.js";
import { ICON, iconEl, iconSvg } from "../lib/icons.js";
import { invoke, onEvent } from "../lib/ipc.js";
import { languageNames } from "../lib/model-pages.js";
import { prefsStore, type Prefs } from "../lib/prefs-store.js";
import { cloudRouteInSentence, cloudShortName, providerOf } from "../lib/provider-names.js";
import { router, type Page } from "../lib/router.js";
import { views } from "../lib/views.js";
import type { PluginRun } from "../lib/voice-actions.js";

type Status = "recording" | "transcribing" | "done" | "failed";

/** `meetings::store::MeetingMeta`. */
export interface MeetingMeta {
  id: string;
  started_ms: number;
  duration_ms: number;
  app: string | null;
  status: Status;
  error: string | null;
  /** `title_of`: the user's title or the summary's first words; "" = none. */
  title: string;
  turns: number;
  preview: string;
  has_audio: boolean;
  /** D217: the plugins that start after it. */
  plugins?: PluginRun[];
}

/** `meetings::transcript::Turn`. */
export interface Turn {
  speaker: "me" | "others";
  /** Speaker 1, 2, 3 of the others (D223); absent = not told apart. */
  voice?: number;
  start_ms: number;
  end_ms: number;
  text: string;
  error?: string;
}

/** `meetings::store::MeetingSummary` (D53). */
export interface MeetingSummary {
  v: number;
  status: "pending" | "done" | "failed";
  text: string;
  action_items: string[];
  language?: string;
  /** `local` (this PC), `server`, `cloud` (OpenRouter). */
  engine?: string;
  model?: string;
  /** An older server wrote it with its own prompt, not the user's (D216). */
  prompt_ignored?: boolean;
  /** The context it was written with; absent = none (D221). */
  context?: string;
  /** An older server wrote it without the context there was (D221). */
  context_ignored?: boolean;
  error?: string;
  made_ms: number;
}

/** `meetings::store::Question` (D229). */
export interface Question {
  /** When it was answered; Delete goes by it. */
  at_ms: number;
  question: string;
  answer: string;
}

/** `MeetingPage`: `meetings::store::Meeting` and whether its audio is kept. */
export interface Meeting {
  id: string;
  started_ms: number;
  duration_ms: number;
  app?: string;
  status: Status;
  error?: string;
  system_silent?: boolean;
  turns: Turn[];
  /** The names the user gave the voices of `turns` (D226). */
  speaker_names?: Record<number, string>;
  /** Pieces per route that transcribed it (`local` / `remote` / `cloud`). */
  routes?: Record<string, number>;
  summary?: MeetingSummary;
  /** The user's title or the default one (`meeting_get`). */
  title?: string;
  /** What the user wrote about it, for its summary and answers (D221). */
  context?: string;
  /** What the user asked about it, oldest first (D229). */
  questions?: Question[];
  /** `auto`, `mixed` or a language code; absent = not known yet. */
  language?: string;
  has_audio: boolean;
}

/** `meetings::View`. */
export interface MeetingView {
  recording: { id: string; started_ms: number } | null;
  transcribing: { id: string; percent: number } | null;
  queued: number;
  /** The meeting whose summary is being made. */
  summarising?: string | null;
  /** The meeting a question is being answered about (D229). */
  asking?: string | null;
  warning: string;
}

const TEMPLATE = `
<div class="lw-page lw-mt">
  <div class="lw-page-head lw-mt-head">
    <h1 class="fl-page-title">Meetings</h1>
    <span class="fl-badge fl-badge-dark">Beta</span>
    <span class="lw-mt-grow"></span>
    <span class="fl-kbd-group" id="mt_keys" hidden title="Starts and stops a recording from any app"></span>
    <button type="button" class="fl-btn fl-btn-ghost fl-btn-sm" id="mt_shortcut" data-go="settings-shortcuts">Set a shortcut</button>
    <button type="button" class="fl-btn fl-btn-primary fl-btn-sm" id="mt_toggle">Start recording</button>
  </div>

  <div class="lw-mt-live" id="mt_live" role="status" hidden>
    <span class="lw-mt-dot" id="mt_dot"></span>
    <span id="mt_live_text"></span>
  </div>
  <p class="lw-mt-warn" id="mt_warn" role="alert" hidden></p>

  <div class="lw-mt-detect" id="mt_detect_card">
    <label for="mt_detect" class="lw-mt-detect-label">When a Zoom, Webex or Jabber call starts
      <span class="fl-help">Stops when the call ends.</span>
    </label>
    <select id="mt_detect" class="fl-select lw-w220" aria-label="When a Zoom, Webex or Jabber call starts">
      <option value="off">Do nothing</option>
      <option value="ask">Ask me</option>
      <option value="auto">Start recording automatically</option>
    </select>
  </div>

  <div class="lw-search lw-mt-search">
    <input id="mt_query" class="fl-input" type="search" placeholder="Search your meetings" spellcheck="false" aria-label="Search your meetings" />
    <span id="mt_found" class="lw-status" role="status"></span>
  </div>

  <section id="mt_list_view">
    <div class="fl-list" id="mt_list"></div>
    <div class="fl-empty" id="mt_none" role="status" hidden>
      <div class="fl-empty-body">No meeting matches your search.</div>
    </div>
    <div class="lw-nt-hero lw-mt-empty" id="mt_empty" hidden>
      ${iconSvg(ICON.notetaker, 24)}
      <h2 class="fl-serif lw-nt-title">Meeting notes, <em>without the bot</em></h2>
      <p class="lw-nt-body">Records your mic as “Me” and PC audio as “Others”, then transcribes.</p>
    </div>
    <p class="fl-help">Saved on this PC. Audio of the last 3 meetings is kept.</p>
  </section>

  <section id="mt_detail" hidden>
    <div class="lw-mt-detail-head">
      <button type="button" class="fl-btn fl-btn-ghost fl-btn-sm" id="mt_back">← All meetings</button>
      <span class="lw-mt-grow"></span>
      <span class="fl-help" id="mt_lang_why" hidden>Audio deleted, can't transcribe again</span>
      <select id="mt_lang" class="fl-select" aria-label="Meeting language" aria-describedby="mt_lang_why" title="Meeting language"></select>
      <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="mt_retry" hidden>Transcribe again</button>
      <button type="button" class="fl-btn fl-btn-ghost fl-btn-sm" id="mt_delete">Delete</button>
    </div>
    <div class="lw-mt-title-row">
      <input type="text" class="lw-mt-title" id="mt_title" maxlength="120" spellcheck="false" placeholder="Add a title" aria-label="Meeting title" />
      <label for="mt_title" class="lw-mt-title-edit" title="Rename">${iconSvg(ICON.edit, 16)}</label>
    </div>
    <p class="lw-mt-sub" id="mt_sub"></p>
    <p class="lw-mt-note" id="mt_note" hidden></p>
    <div class="fl-tabs">
      <div class="fl-tabs-list" role="tablist" aria-label="Meeting" id="mt_tabs">
        <button type="button" role="tab" class="fl-tab is-active" id="mt_tab_transcript" data-tab="transcript" aria-selected="true" aria-controls="mt_panel_transcript">Transcript</button>
        <button type="button" role="tab" class="fl-tab" id="mt_tab_summary" data-tab="summary" aria-selected="false" aria-controls="mt_panel_summary" tabindex="-1">Summary</button>
        <button type="button" role="tab" class="fl-tab" id="mt_tab_ask" data-tab="ask" aria-selected="false" aria-controls="mt_panel_ask" tabindex="-1">Ask</button>
      </div>
      <div class="fl-tabs-actions">
        <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="mt_copy">Copy transcript</button>
        <button type="button" class="fl-btn fl-btn-secondary fl-btn-sm" id="mt_copy_summary" hidden>Copy summary</button>
      </div>
    </div>
    <div class="lw-mt-panel" role="tabpanel" id="mt_panel_transcript" aria-labelledby="mt_tab_transcript" tabindex="0">
      <div class="lw-mt-turns" id="mt_turns"></div>
    </div>
    <div class="lw-mt-panel lw-mt-summary" role="tabpanel" id="mt_panel_summary" aria-labelledby="mt_tab_summary" tabindex="0" hidden>
      <label for="mt_context" class="lw-mt-summary-sub">Context</label>
      <textarea id="mt_context" class="fl-input lw-mt-context" rows="2" maxlength="1000" dir="auto" placeholder="What it was about and who was there"></textarea>
      <div class="lw-mt-summary-head">
        <span class="lw-mt-summary-by" id="mt_summary_by"></span>
        <span class="lw-mt-grow"></span>
        <button type="button" class="fl-btn fl-btn-ghost fl-btn-sm" id="mt_regen">Regenerate</button>
      </div>
      <p class="lw-mt-summary-state" id="mt_summary_state" hidden></p>
      <p class="lw-mt-summary-text" id="mt_summary_text" dir="auto"></p>
      <h4 class="lw-mt-summary-sub" id="mt_items_title" hidden>Action items</h4>
      <ul class="lw-mt-items" id="mt_items" dir="auto"></ul>
    </div>
    <div class="lw-mt-panel lw-mt-summary" role="tabpanel" id="mt_panel_ask" aria-labelledby="mt_tab_ask" tabindex="0" hidden>
      <div class="lw-mt-ask">
        <textarea id="mt_question" class="fl-input lw-mt-question" rows="1" dir="auto" placeholder="Ask about this meeting" aria-label="Ask about this meeting"></textarea>
        <button type="button" class="fl-btn fl-btn-primary" id="mt_ask">Ask</button>
      </div>
      <div class="lw-mt-summary-head" id="mt_ask_row" hidden>
        <p class="lw-mt-summary-state" id="mt_ask_state" dir="auto"></p>
        <button type="button" class="fl-btn fl-btn-ghost fl-btn-sm" id="mt_ask_cancel">Cancel</button>
      </div>
      <div class="lw-mt-answers" id="mt_answers"></div>
    </div>
    <span class="lw-sr" id="mt_ask_said" role="status"></span>
  </section>

  <p class="fl-help"><span id="mt_status" role="status"></span></p>
</div>

<dialog id="mt_del_dlg" class="fl-dialog">
  <h3>Delete this meeting?</h3>
  <p>Its transcript and audio are erased from this PC. This can't be undone.</p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="mt_del_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-destructive" id="mt_del_ok">Delete</button>
  </div>
</dialog>

<dialog id="mt_again_dlg" class="fl-dialog">
  <h3>Transcribe again?</h3>
  <p>The new transcript starts without the names you gave.</p>
  <div class="lw-dialog-actions">
    <button type="button" class="fl-btn fl-btn-secondary" id="mt_again_cancel">Cancel</button>
    <button type="button" class="fl-btn fl-btn-primary" id="mt_again_ok">Transcribe again</button>
  </div>
</dialog>`;

let view: MeetingView = { recording: null, transcribing: null, queued: 0, warning: "" };
let openId: string | null = null;
let liveTimer = 0;
let statusTimer = 0;

type Tab = "transcript" | "summary" | "ask";
const TABS: Tab[] = ["transcript", "summary", "ask"];
/** The open meeting's tab (Transcript first, owner's choice) and where
 *  each tab was scrolled to, so switching back lands in the same place. */
let tab: Tab = "transcript";
let tabScroll: Record<Tab, number> = { transcript: 0, summary: 0, ask: 0 };

/** 65_000 → "1:05", 3_725_000 → "1:02:05". */
export function clock(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** 65_000 → "1 min", 30_000 → "30 s", 3_725_000 → "1 h 2 min". */
export function duration(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s} s`;
  const m = Math.round(s / 60);
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${m % 60} min`;
}

function startedText(ms: number): string {
  return new Date(ms).toLocaleString([], {
    weekday: "short",
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

function appName(app: string | null | undefined): string {
  return (app ?? "").replace(/\.exe$/i, "");
}

function say(text: string, ok = true): void {
  const s = $<HTMLElement>("mt_status");
  s.textContent = text;
  s.classList.toggle("ok", ok && text !== "");
  s.classList.toggle("err", !ok);
  clearTimeout(statusTimer);
  if (ok) statusTimer = setTimeout(() => (s.textContent = ""), 3000);
}

function statusText(m: { id: string; status: Status; error?: string | null }): string {
  switch (m.status) {
    case "recording":
      return "Recording…";
    case "transcribing":
      return view.transcribing?.id === m.id
        ? `Transcribing… ${Math.round(view.transcribing.percent)}%`
        : "Waiting to be transcribed";
    case "failed":
      return `Failed: ${m.error ?? "unknown error"}`;
    default:
      return "";
  }
}

function showLive(): void {
  clearInterval(liveTimer);
  const live = $<HTMLElement>("mt_live");
  const text = $<HTMLElement>("mt_live_text");
  const toggle = $<HTMLButtonElement>("mt_toggle");
  const rec = view.recording;
  toggle.textContent = rec ? "Stop recording" : "Start recording";
  toggle.className = rec ? "fl-btn fl-btn-destructive fl-btn-sm" : "fl-btn fl-btn-primary fl-btn-sm";
  $<HTMLElement>("mt_dot").classList.toggle("is-rec", !!rec);
  if (rec) {
    const tick = (): void => {
      text.textContent = `Recording · ${clock(Date.now() - rec.started_ms)} · your mic and the PC's sound`;
    };
    tick();
    liveTimer = setInterval(tick, 1000);
  } else if (view.transcribing) {
    const more = view.queued ? ` (${view.queued} more waiting)` : "";
    text.textContent = `Transcribing a meeting… ${Math.round(view.transcribing.percent)}%${more}.`;
  }
  live.hidden = !rec && !view.transcribing;
  const warn = $<HTMLElement>("mt_warn");
  warn.textContent = view.warning;
  warn.hidden = !view.warning;
}

function row(m: MeetingMeta): HTMLElement {
  const r = el("div", "fl-list-row lw-mt-row");
  r.dataset.id = m.id;
  const open = el("button", "lw-mt-open");
  open.type = "button";
  open.title = "Open the transcript";
  const text = el("span", "lw-mt-text");
  const when = startedText(m.started_ms);
  const facts = [m.title ? when : "", duration(m.duration_ms), appName(m.app)].filter(Boolean).join(" · ");
  text.append(el("span", "lw-mt-when", m.title || when), el("span", "lw-mt-facts", facts));
  const st = statusText(m);
  const line = st || m.preview || (m.turns ? "" : "Nothing was said");
  if (line) {
    const p = el("span", `lw-mt-preview${m.status === "failed" ? " is-err" : ""}`, line);
    p.dir = "auto";
    text.append(p);
  }
  const ico = iconEl(ICON.notetaker, 20);
  ico.classList.add("lw-mt-ico");
  open.append(ico, text);
  open.addEventListener("click", () => {
    // The row goes away: the box takes the focus, for Enter to move on.
    const box = $<HTMLInputElement>("mt_query");
    if (box.value.trim()) box.focus();
    void openMeeting(m.id, true);
  });

  const actions = el("div", "lw-mt-actions");
  if (m.status === "done") {
    actions.append(iconButton("Copy transcript", ICON.copy, () => void copy(m.id)));
  }
  if (m.status === "failed" && m.has_audio) {
    actions.append(iconButton("Transcribe again", ICON.retry, () => void retry(m.id)));
  }
  if (m.status !== "recording") {
    actions.append(iconButton("Delete", ICON.trash, () => void remove(m.id)));
  }
  r.append(open, actions);
  return r;
}

function iconButton(label: string, icon: string, onClick: () => void): HTMLButtonElement {
  const b = el("button", "fl-iconbtn is-toolbar");
  b.type = "button";
  b.title = label;
  b.setAttribute("aria-label", label);
  b.append(iconEl(icon, 16));
  b.addEventListener("click", onClick);
  return b;
}

let listing = false;
let listAgain = false;
/** One read at a time, then one more if asked meanwhile: progress events can
 *  come faster than a read takes, and each read's list must still show. */
async function refreshList(): Promise<void> {
  listAgain = true;
  if (listing) return;
  listing = true;
  try {
    while (listAgain) {
      listAgain = false;
      await drawList();
    }
  } finally {
    listing = false;
  }
}

async function drawList(): Promise<void> {
  const query = $<HTMLInputElement>("mt_query").value;
  let list: MeetingMeta[];
  try {
    list = await invoke<MeetingMeta[]>("meeting_list", { query });
  } catch (e) {
    say(`Could not list the meetings: ${e}`, false);
    return;
  }
  $<HTMLElement>("mt_list").replaceChildren(...list.map(row));
  const searching = query.trim() !== "";
  $<HTMLElement>("mt_none").hidden = list.length > 0 || !searching;
  $<HTMLElement>("mt_empty").hidden = list.length > 0 || searching;
}

// ------------------------------------------------------------ search in a meeting

const VOWEL_MARK = /[\u0591-\u05BD\u05BF\u05C1\u05C2\u05C4\u05C5\u05C7]/;
/** One character as the search compares it, like `fold` in src/meetings/store.rs
 *  (tests/fixtures/meeting-search.json holds both to the same cases). */
const foldChar = (c: string): string => (VOWEL_MARK.test(c) ? "" : c.toLowerCase());

/** Where `query` is in `text`, as [start, end) offsets: any case, Hebrew
 *  with or without its vowel marks (a match takes the marks on its letters). */
export function findText(text: string, query: string): [number, number][] {
  const q = [...query.trim()].map(foldChar).join("");
  if (!q) return [];
  let hay = "";
  const at: number[] = []; // where in `text` each character of `hay` is from
  let pos = 0;
  for (const c of text) {
    const f = foldChar(c);
    hay += f;
    for (let i = 0; i < f.length; i++) at.push(pos);
    pos += c.length;
  }
  at.push(text.length);
  const out: [number, number][] = [];
  for (let i = hay.indexOf(q); i >= 0; i = hay.indexOf(q, i + q.length)) {
    let end = i + q.length;
    // Never half of a character that folds to two (İ).
    while (at[end] === at[end - 1]) end++;
    out.push([at[i], at[end]]);
  }
  return out;
}

/** `text` in `e` as plain text, with what the search box says marked. */
function showMarked(e: HTMLElement, text: string): void {
  const out: (string | HTMLElement)[] = [];
  let from = 0;
  for (const [start, end] of findText(text, $<HTMLInputElement>("mt_query").value)) {
    out.push(text.slice(from, start), el("mark", "", text.slice(start, end)));
    from = end;
  }
  e.replaceChildren(...out, text.slice(from));
}

/** The open meeting's matches, tab after tab, and the current one. */
let marks: HTMLElement[] = [];
let current = 0;

const tabOf = (mark: HTMLElement): Tab => TABS.find((t) => $<HTMLElement>(`mt_panel_${t}`).contains(mark)) ?? "transcript";

/** After a redraw: which match is the current one, and "2 of 7". */
function showMatches(): void {
  marks = [...$<HTMLElement>("mt_detail").querySelectorAll<HTMLElement>("mark")];
  current = Math.max(0, Math.min(current, marks.length - 1));
  marks.forEach((m, i) => (i === current ? m.setAttribute("aria-current", "true") : m.removeAttribute("aria-current")));
  const query = $<HTMLInputElement>("mt_query").value;
  const inTitle = findText($<HTMLInputElement>("mt_title").value, query).length > 0;
  const text = marks.length ? `${current + 1} of ${marks.length}` : inTitle ? "In the title" : query.trim() ? "No matches" : "";
  const found = $<HTMLElement>("mt_found");
  // Progress redraws the page too: only a change is read out.
  if (found.textContent !== text) found.textContent = text;
}

/** Show match `i`, on its tab. */
function goToMatch(i: number): void {
  current = i;
  showMatches();
  const mark = marks[current];
  if (!mark) return;
  pickTab(tabOf(mark));
  mark.scrollIntoView({ block: "center" });
}

/** Enter / Shift+Enter: the next or previous match, round the ends. After
 *  a switch of tabs it goes on in the tab that is shown. */
function stepMatch(by: 1 | -1): void {
  if (!marks.length) return;
  let next = (current + by + marks.length) % marks.length;
  if (tabOf(marks[current]) !== tab) {
    const here = marks.filter((m) => tabOf(m) === tab);
    if (here.length) next = marks.indexOf(here[by > 0 ? 0 : here.length - 1]);
  }
  goToMatch(next);
}

/** The search box changed: filter the list, or search the open meeting. */
function search(): void {
  current = 0;
  if (router.active() !== "meetings") return; // `show` draws it
  if (shown) {
    showDetail(shown);
    goToMatch(0);
  } else void refreshList();
}

/** Who wrote the summary; the cloud route by Summaries' engine now (D96, D200). */
function summaryBy(engine: string): string {
  if (engine === "local") return "this PC's AI model";
  if (engine === "server") return "the Murmur server";
  if (engine === "cloud") return cloudShortName(views.fns?.find((t) => t.function === "summaries")?.engine === "own_ai" ? "custom" : "openrouter");
  return engine;
}

/** What the summary box says about its state ("" when it just shows it). */
export function summaryState(s: MeetingSummary | undefined, running: boolean): string {
  if (running) return "Writing the summary…";
  // Transcribed before summaries existed (or with them off): offer one.
  if (!s) return "No summary yet";
  if (s.status === "pending") return "Waiting to be summarised";
  if (s.status === "failed") return `No summary: ${s.error ?? "unknown error"}`;
  return "";
}

/** Copy summary: the summary, then its action items, as plain text. */
export function summaryCopyText(s: MeetingSummary): string {
  const items = s.action_items.map((t) => `- ${t}`).join("\n");
  return [s.text.trim(), items && `Action items:\n${items}`].filter(Boolean).join("\n\n");
}

/** Who wrote the summary, and what of the user's it was written without: an
 *  older server's own prompt (D216), or the text now in the Context box. */
export function summaryByText(by: string, s: MeetingSummary, context: string | undefined): string {
  const other = (s.context ?? "") !== (context ?? "");
  const missed = [s.prompt_ignored && "with its own prompt", other && s.context_ignored && "without your context"].filter(Boolean);
  const before = other && !s.context_ignored ? ", before the context changed" : "";
  return `by ${by}${before}${missed.length ? `, ${missed.join(" and ")}. Update it to use yours.` : ""}`;
}

/** What was typed in the Context box, by meeting. Nothing else writes a
 *  context, so it wins over any read of the file. `false` = not saved. */
const contexts = new Drafts(async (id, context) => {
  try {
    await invoke("meeting_set_context", { id, context });
    return true;
  } catch (e) {
    say(String(e), false);
    return false;
  }
});

function showContext(m: Meeting): void {
  const box = $<HTMLTextAreaElement>("mt_context");
  const text = contexts.typed(m.id) ?? m.context ?? "";
  if (box.value !== text) box.value = text;
}

let shownSummary: MeetingSummary | undefined;

function showSummary(m: Meeting): void {
  const s = m.summary;
  const running = view.summarising === m.id;
  const done = m.status === "done";
  // Also while it is transcribed again: the old summary is still shown.
  shownSummary = !running && s?.status === "done" ? s : undefined;
  $<HTMLButtonElement>("mt_copy_summary").disabled = !shownSummary;
  const state = done ? summaryState(s, running) : "The summary is written once the transcript is ready.";
  const st = $<HTMLElement>("mt_summary_state");
  st.textContent = state;
  st.hidden = !state;
  st.classList.toggle("is-err", s?.status === "failed" && !running);
  $<HTMLElement>("mt_summary_by").textContent = s?.status === "done" && s.engine ? summaryByText(summaryBy(s.engine), s, contexts.typed(m.id)?.trim() ?? m.context) : "";
  showMarked($<HTMLElement>("mt_summary_text"), s?.text ?? "");
  const items = (s?.action_items ?? []).map((t) => {
    const li = el("li");
    showMarked(li, t);
    return li;
  });
  $<HTMLElement>("mt_items").replaceChildren(...items);
  $<HTMLElement>("mt_items_title").hidden = items.length === 0;
  const btn = $<HTMLButtonElement>("mt_regen");
  btn.hidden = !done;
  // Same command either way: `meeting_summarise` makes a first summary too.
  btn.textContent = s ? "Regenerate" : "Summarise";
  btn.disabled = running || s?.status === "pending";
}

// ------------------------------------------------------------ questions (D229)

/** What is typed in the question box and why the last question has no answer,
 *  by meeting: both stay until an answer is saved or another is asked. */
const typedQuestions = new Map<string, string>();
const askErrors = new Map<string, string>();

/** The answers' rows, newest first, and what they were built from. */
let answerRows: { q: Question; asked: HTMLElement; said: HTMLElement }[] = [];
let answersFrom = "";

function showAsk(m: Meeting): void {
  const box = $<HTMLTextAreaElement>("mt_question");
  const typed = typedQuestions.get(m.id) ?? "";
  if (box.value !== typed) box.value = typed;
  const running = view.asking === m.id;
  const error = askErrors.get(m.id) ?? "";
  let state = error;
  if (running) state = "Answering…";
  else if (m.status !== "done") state = "You can ask once the transcript is ready.";
  else if (view.asking) state = "Another question is still being answered";
  $<HTMLButtonElement>("mt_ask").disabled = !!view.asking || m.status !== "done";
  $<HTMLButtonElement>("mt_ask_cancel").hidden = !running;
  $<HTMLElement>("mt_ask_row").hidden = !state;
  const st = $<HTMLElement>("mt_ask_state");
  st.textContent = state;
  st.classList.toggle("is-err", state !== "" && state === error);
  // New rows only for new answers, or a redraw takes the focus off a button.
  const from = JSON.stringify([m.id, m.questions]);
  if (from !== answersFrom) {
    answersFrom = from;
    answerRows = [...(m.questions ?? [])].reverse().map((q) => {
      const [asked, said] = [el("h4", "lw-mt-summary-sub"), el("p", "lw-mt-summary-text")];
      asked.dir = said.dir = direction(q.question);
      return { q, asked, said };
    });
    const rows = answerRows.map(({ q, asked, said }) => {
      const head = el("div", "lw-mt-answer-head");
      const actions = el("div", "lw-mt-actions");
      actions.append(
        iconButton("Copy question and answer", ICON.copy, () => void copyText(questionCopyText(q))),
        iconButton("Delete question and answer", ICON.trash, () => void deleteQuestion(m.id, q)),
      );
      head.append(asked, actions);
      const r = el("div", "lw-mt-answer");
      r.append(head, said);
      return r;
    });
    $<HTMLElement>("mt_answers").replaceChildren(...rows);
  }
  for (const { q, asked, said } of answerRows) {
    showMarked(asked, q.question);
    showMarked(said, q.answer);
  }
}

/** The way most letters of `text` run. The answer is in the question's language,
 *  and may start with a name in another: `dir="auto"` goes by that name. */
export function direction(text: string): "rtl" | "ltr" {
  const letters = text.match(/\p{L}/gu) ?? [];
  const rtl = letters.filter((c) => /[\p{Script=Hebrew}\p{Script=Arabic}]/u.test(c));
  return rtl.length * 2 > letters.length ? "rtl" : "ltr";
}

/** Copy on an answer: the question, then the answer. */
export function questionCopyText(q: Pick<Question, "question" | "answer">): string {
  return `${q.question}\n\n${q.answer}`;
}

/** Counts the questions; one that was cancelled may end after the next began. */
let lastAsk = 0;

/** Ask what is typed about meeting `id`; the box is free for the next one. */
async function ask(id: string): Promise<void> {
  const question = typedQuestions.get(id)?.trim();
  if (!question) return;
  const aloud = $<HTMLElement>("mt_ask_said");
  if ($<HTMLButtonElement>("mt_ask").disabled) {
    aloud.textContent = $<HTMLElement>("mt_ask_state").textContent;
    return;
  }
  if (!(await contexts.save(id)) || view.asking) return;
  const n = ++lastAsk;
  // For a screen reader; nothing about a meeting that is no longer open.
  const announce = (text: string): void => {
    if (openId === id && n === lastAsk) aloud.textContent = text;
  };
  view = { ...view, asking: id };
  askErrors.delete(id);
  if (shown?.id === id) showAsk(shown);
  announce("Answering…");
  let said = "Cancelled";
  try {
    const got = await invoke<Question | null>("meeting_ask", { id, question });
    if (got) {
      said = got.answer;
      if (typedQuestions.get(id)?.trim() === question) typedQuestions.delete(id);
    }
  } catch (e) {
    said = String(e);
    askErrors.set(id, said);
  }
  await refresh();
  announce(said);
}

async function cancelQuestion(): Promise<void> {
  try {
    await invoke("meeting_ask_cancel");
  } catch (e) {
    say(String(e), false);
  }
}

async function deleteQuestion(id: string, q: Question): Promise<void> {
  try {
    await invoke("meeting_question_delete", { id, atMs: q.at_ms });
    $<HTMLElement>("mt_question").focus(); // its button is gone
  } catch (e) {
    say(String(e), false);
  }
  await refresh();
}

/** A meeting route inside a sentence; the cloud route by speech's engine (D96). */
function routeName(r: string): string {
  if (r === "local") return "this PC";
  if (r === "remote") return "the Murmur server";
  return cloudRouteInSentence(providerOf(views.or));
}

/** "Transcribed on this PC"; with several routes, the most used first with
 * its share of pieces ("7 parts on the Murmur server, 1 on this PC"). */
export function routesText(routes: Record<string, number> | undefined): string {
  const used = Object.entries(routes ?? {})
    .filter(([r, n]) => n > 0 && ["local", "remote", "cloud"].includes(r))
    .sort((a, b) => b[1] - a[1]);
  if (!used.length) return "";
  if (used.length === 1) return `Transcribed on ${routeName(used[0][0])}`;
  return used
    .map(([r, n], i) => `${n}${i === 0 ? (n === 1 ? " part" : " parts") : ""} on ${routeName(r)}`)
    .join(", ");
}

/** The language menu's `[value, label]` rows (D215): the user's own
 *  dictation languages and the meeting's pick join Hebrew and English. A
 *  meeting with none stored ("") starts on a row that can't be picked, so
 *  every real one, Automatic too, is a change. */
export function languageRows(own: string[], picked: string): [string, string][] {
  const codes = ["he", "en", ...own, picked].map((c) => c.trim().toLowerCase().split(/[-_]/)[0]);
  const list = [...new Set(codes)].filter((c) => c && c !== "auto" && c !== "mixed");
  const names = languageNames(list);
  const rows: [string, string][] = [["auto", "Automatic"], ...list.map((c, i): [string, string] => [c, names[i]]), ["mixed", "Mixed"]];
  return picked ? rows : [["", "Language"], ...rows];
}

/** The language menu shows a pick that isn't final yet. */
let picking = false;

function showLanguage(m: Meeting): void {
  const sel = $<HTMLSelectElement>("mt_lang");
  const settled = m.status === "done" || m.status === "failed";
  sel.disabled = !settled || !m.has_audio;
  $<HTMLElement>("mt_lang_why").hidden = !settled || m.has_audio;
  // A redraw (another meeting's progress, say) leaves the pick alone.
  if (picking && !sel.disabled) return;
  picking = false;
  const picked = m.language ?? "";
  const rows = languageRows(prefsStore.get()?.languages ?? [], picked);
  // Another meeting's progress comes here too: leave an open menu alone.
  if (rows.join() !== [...sel.options].map((o) => [o.value, o.text]).join()) {
    sel.replaceChildren(...rows.map(([v, label]) => new Option(label, v)));
    if (!picked) sel.options[0].disabled = true;
  }
  if (sel.value !== picked) sel.value = picked;
}

/** The pick is final: transcribe again, unless it is the language in use. */
function takeLanguage(): void {
  if (!picking) return;
  picking = false;
  const { value } = $<HTMLSelectElement>("mt_lang");
  if (openId && value !== (shown?.language ?? "")) void setLanguage(openId, value);
}

/** The language in use again. */
function dropLanguage(): void {
  if (!picking) return;
  picking = false;
  if (shown) showLanguage(shown);
}

/** An arrow key or a letter changes the closed menu at once, and so does Esc
 *  after arrow keys in the open list. So no `change` is final by itself: the
 *  event after it says how the pick was made. */
function wireLanguage(): void {
  const sel = $<HTMLSelectElement>("mt_lang");
  sel.addEventListener("change", () => {
    picking = true;
    if (document.activeElement !== sel) takeLanguage(); // no more events to come
  });
  // The browser sends the menu a click after one on an option.
  sel.addEventListener("click", takeLanguage);
  // The press that opens the list ends in a click too: it takes no pick along.
  sel.addEventListener("mousedown", dropLanguage);
  sel.addEventListener("keydown", (e) => {
    if (picking && e.key === "Enter") e.preventDefault(); // else it opens the list
  });
  // Not on keydown: the open list keeps that one, and a held Enter would go on
  // to press a button of the dialog.
  sel.addEventListener("keyup", (e) => {
    if (e.key === "Enter" || e.key === "Tab") takeLanguage();
    if (e.key === "Escape") dropLanguage();
  });
  // Another window in front is not leaving the menu.
  sel.addEventListener("blur", () => {
    if (document.activeElement !== sel) takeLanguage();
  });
}

function showDetail(m: Meeting): void {
  const title = $<HTMLInputElement>("mt_title");
  if (document.activeElement !== title) title.value = m.title ?? "";
  // Transcribing it again failed: the old transcript is still the one shown.
  const again = m.status === "done" && m.error ? `Could not transcribe again: ${m.error}` : statusText(m);
  const facts = [startedText(m.started_ms), duration(m.duration_ms), appName(m.app), again, routesText(m.routes)].filter(Boolean);
  $<HTMLElement>("mt_sub").textContent = facts.join(" · ");
  const note = $<HTMLElement>("mt_note");
  note.textContent = m.system_silent
    ? "No sound from the PC was recorded, so the transcript has only your side."
    : "";
  note.hidden = !m.system_silent;
  $<HTMLButtonElement>("mt_copy").disabled = m.status !== "done" && !m.turns.length;
  $<HTMLButtonElement>("mt_delete").disabled = m.status === "recording";
  $<HTMLButtonElement>("mt_retry").hidden = !m.has_audio || !(m.status === "failed" || (m.status === "done" && m.error));
  showLanguage(m);
  showTurns(m);
  showContext(m);
  showSummary(m);
  showAsk(m);
  showMatches();
}

/** The transcript's rows, and what they were built from. */
let turnRows: { t: Turn; label: HTMLElement; said: HTMLElement }[] = [];
let builtFrom = "";

/** New rows only for new turns: another meeting's progress comes here too, and
 *  would take away the box a name is typed in and the focus on a label. */
function showTurns(m: Meeting): void {
  const from = JSON.stringify([m.id, m.status, m.turns]);
  if (from !== builtFrom) {
    builtFrom = from;
    const seen = new Set<number>();
    turnRows = m.turns.map((t) => {
      // Numbers are given anew by the transcription, so no name until it is done.
      const label = t.voice && m.status === "done" ? nameButton(m.id, t.voice, !seen.has(t.voice)) : el("span", "lw-mt-who");
      if (t.voice) seen.add(t.voice);
      const said = el("p", `lw-mt-said${t.error ? " is-err" : ""}`);
      said.dir = "auto";
      return { t, label, said };
    });
    const lines = turnRows.map(({ t, label, said }) => {
      const r = el("div", `lw-mt-turn is-${t.speaker}`);
      r.append(el("span", "lw-mt-stamp", clock(t.start_ms)), label, said);
      return r;
    });
    if (!lines.length && m.status === "done") lines.push(el("p", "lw-mt-note", "Nothing was said in this meeting."));
    $<HTMLElement>("mt_turns").replaceChildren(...lines);
  }
  for (const { t, label, said } of turnRows) {
    // The search finds a name (`matches` in src/meetings/store.rs), no number.
    if (t.voice && m.speaker_names?.[t.voice]) showMarked(label, who(t, m.speaker_names));
    else label.textContent = who(t);
    if (t.error) said.textContent = `Not transcribed: ${t.error}`;
    else showMarked(said, t.text);
  }
}

/** `Turn::who`. */
export function who(t: Pick<Turn, "speaker" | "voice">, names: Record<number, string> = {}): string {
  if (t.voice) return names[t.voice] ?? `Speaker ${t.voice}`;
  return t.speaker === "me" ? "Me" : "Others";
}

/** A speaker's label, to click and type a name in. Tab stops only at each
 *  speaker's `first` one: a long meeting has hundreds. */
function nameButton(id: string, voice: number, first: boolean): HTMLElement {
  const b = el("button", "lw-mt-who");
  b.type = "button";
  b.title = "Rename";
  b.dir = "auto";
  b.tabIndex = first ? 0 : -1;
  b.addEventListener("click", () => typeName(id, voice, b));
  return b;
}

/** Why the last name was not saved, as `mt_status` says it. */
let nameError = "";

/** `label` becomes a box: Enter or leaving it saves the name, Esc brings the
 *  old one back, and an empty one the number. The box closes once the name is
 *  saved; a refused one stays in it, with the reason under it. */
function typeName(id: string, voice: number, label: HTMLElement): void {
  const old = shown?.speaker_names?.[voice] ?? "";
  let kept = old;
  const cell = el("span", "lw-mt-naming");
  const box = el("input", "lw-mt-name");
  box.type = "text";
  box.value = old;
  box.placeholder = `Speaker ${voice}`;
  box.maxLength = 40;
  box.spellcheck = false;
  box.dir = "auto";
  box.setAttribute("aria-label", `Name of Speaker ${voice}`);
  const why = el("span", "lw-mt-why");
  cell.append(box, why);
  const refused = (reason: string): void => {
    // On the page too: the click that left the box may have hidden it.
    if (reason) say(reason, false);
    else if (nameError && $<HTMLElement>("mt_status").textContent === nameError) say("");
    nameError = reason;
    why.textContent = reason;
    box.setAttribute("aria-invalid", String(reason !== ""));
    box.setAttribute("aria-description", reason);
  };
  const save = async (): Promise<boolean> => {
    const name = box.value.trim();
    try {
      if (name !== kept) await invoke("meeting_name_speaker", { id, voice, name });
    } catch (e) {
      refused(String(e));
      return false;
    }
    refused("");
    if (name !== kept) {
      kept = name;
      await refresh();
    }
    return true;
  };
  const close = (): void => {
    const focused = document.activeElement === box;
    cell.replaceWith(label);
    if (focused) label.focus();
  };
  const leave = async (): Promise<void> => {
    if (await save()) close();
  };
  box.addEventListener("input", () => refused(""));
  box.addEventListener("keydown", (e) => {
    if (e.isComposing || e.repeat) return;
    if (e.key === "Escape") {
      box.value = old;
      void save();
      close();
    }
    if (e.key !== "Enter") return;
    e.preventDefault(); // else the same press clicks the label it goes back to
    void leave();
  });
  // The window was left or closed (Murmur may quit before it opens again):
  // saved, and still typing.
  box.addEventListener("blur", () => void (document.activeElement === box ? save() : leave()));
  label.replaceWith(cell);
  box.select();
  box.focus();
}

function scroller(): HTMLElement | null {
  return $<HTMLElement>("mt_detail").closest<HTMLElement>(".lw-main");
}

function pickTab(next: Tab, focus = false): void {
  const sc = scroller();
  if (sc && next !== tab) tabScroll[tab] = sc.scrollTop;
  tab = next;
  for (const t of TABS) {
    const on = t === tab;
    const b = $<HTMLButtonElement>(`mt_tab_${t}`);
    b.classList.toggle("is-active", on);
    b.setAttribute("aria-selected", String(on));
    b.tabIndex = on ? 0 : -1;
    $<HTMLElement>(`mt_panel_${t}`).hidden = !on;
  }
  $<HTMLElement>("mt_copy").hidden = tab !== "transcript";
  $<HTMLElement>("mt_copy_summary").hidden = tab !== "summary";
  if (sc) sc.scrollTop = tabScroll[tab];
  if (focus) $<HTMLElement>(`mt_tab_${tab}`).focus();
}

function wireTabs(): void {
  const list = $<HTMLElement>("mt_tabs");
  list.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-tab]");
    if (b) pickTab(b.dataset.tab as Tab);
  });
  // ARIA tablist: arrows move along the tabs, Home / End to the ends.
  list.addEventListener("keydown", (e) => {
    const i = TABS.indexOf(tab);
    const to = { ArrowRight: i + 1, ArrowDown: i + 1, ArrowLeft: i - 1, ArrowUp: i - 1, Home: 0, End: TABS.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    pickTab(TABS[(to + TABS.length) % TABS.length], true);
  });
}

/** The open meeting as last read; a search marks it again without a read. */
let shown: Meeting | null = null;
/** Reads are numbered; `newest` is the last click, Back or drawn reply, and
 *  an older reply is dropped. */
let asked = 0;
let newest = 0;

/** Open meeting `id` (`click`: at the search's first match), or redraw it. */
async function openMeeting(id: string, click = false): Promise<void> {
  const n = ++asked;
  if (click) newest = n;
  try {
    const m = await invoke<Meeting>("meeting_get", { id });
    if (n < newest) return;
    newest = n;
    if (openId !== id) {
      // Another meeting: start again on its Transcript, at the top.
      tabScroll = { transcript: 0, summary: 0, ask: 0 };
      tab = "transcript";
      pickTab("transcript");
      $<HTMLElement>("mt_ask_said").textContent = "";
      picking = false;
    }
    openId = id;
    shown = m;
    showDetail(m);
    $<HTMLElement>("mt_list_view").hidden = true;
    $<HTMLElement>("mt_detect_card").hidden = true;
    $<HTMLElement>("mt_detail").hidden = false;
    if (click) goToMatch(0);
  } catch (e) {
    if (n < newest) return;
    say(String(e), false);
    await refreshList();
  }
}

function closeMeeting(): void {
  openId = null;
  shown = null;
  newest = ++asked;
  $<HTMLElement>("mt_detail").hidden = true;
  $<HTMLElement>("mt_list_view").hidden = false;
  $<HTMLElement>("mt_detect_card").hidden = false;
  $<HTMLElement>("mt_found").textContent = "";
  void refreshList();
}

async function copy(id: string): Promise<void> {
  try {
    await invoke("meeting_copy", { id });
    say("Copied");
  } catch (e) {
    say(String(e), false);
  }
}

async function copyText(text: string): Promise<void> {
  try {
    await invoke("clipboard_copy", { text });
    say("Copied");
  } catch (e) {
    say(String(e), false);
  }
}

/** Transcribing again numbers the speakers anew: ask before names are lost. */
async function namesMayGo(id: string): Promise<boolean> {
  const names = shown?.id === id ? shown.speaker_names : undefined;
  return !names || askDialog("mt_again_dlg", "mt_again_ok", "mt_again_cancel");
}

async function retry(id: string): Promise<void> {
  if (!(await namesMayGo(id))) return;
  try {
    await invoke("meeting_retry", { id });
    say("Transcribing again");
  } catch (e) {
    say(String(e), false);
  }
  await refresh();
}

async function setLanguage(id: string, language: string): Promise<void> {
  if (!(await namesMayGo(id))) {
    if (shown) showLanguage(shown); // the menu's old pick again
    return;
  }
  try {
    await invoke("meeting_set_language", { id, language });
  } catch (e) {
    say(String(e), false);
  }
  await refresh();
}

async function regenerate(id: string): Promise<void> {
  if (!(await contexts.save(id))) return;
  $<HTMLButtonElement>("mt_regen").disabled = true;
  try {
    await invoke("meeting_summarise", { id });
  } catch (e) {
    say(String(e), false);
  }
  await refresh();
}

/** Save the typed title (blank = the default title again). */
async function rename(): Promise<void> {
  const input = $<HTMLInputElement>("mt_title");
  if (!openId) return;
  try {
    await invoke("meeting_rename", { id: openId, title: input.value });
  } catch (e) {
    say(String(e), false);
  }
  await refresh();
}

async function remove(id: string): Promise<void> {
  if (!(await askDialog("mt_del_dlg", "mt_del_ok", "mt_del_cancel"))) return;
  try {
    await invoke("meeting_delete", { id });
    say("Deleted");
    if (openId === id) closeMeeting();
  } catch (e) {
    say(String(e), false);
  }
  await refreshList();
}

async function toggle(): Promise<void> {
  const b = $<HTMLButtonElement>("mt_toggle");
  b.disabled = true;
  try {
    await invoke<boolean>("meeting_toggle");
  } catch (e) {
    say(String(e), false);
  }
  b.disabled = false;
  await refresh();
}

async function refresh(): Promise<void> {
  try {
    view = await invoke<MeetingView>("meeting_state");
  } catch {
    // not ready yet: keep the last view
  }
  showLive();
  if (openId) await openMeeting(openId);
  else await refreshList();
}

function showDetect(p: Prefs): void {
  const v = p.meeting_detection;
  $<HTMLSelectElement>("mt_detect").value = v === "ask" || v === "auto" ? v : "off";
}

async function saveDetect(): Promise<void> {
  const value = $<HTMLSelectElement>("mt_detect").value as Prefs["meeting_detection"];
  try {
    await prefsStore.save({ meeting_detection: value });
    showSaved("mt_status");
  } catch (e) {
    say(String(e), false);
    const p = prefsStore.get();
    if (p) showDetect(p);
  }
}

function showShortcut(p: Prefs): void {
  const combo = p.shortcuts.meeting?.trim() ?? "";
  const keys = combo.split("+").map((k) => k.trim()).filter(Boolean);
  const box = $<HTMLElement>("mt_keys");
  box.replaceChildren(...keys.map((k) => el("kbd", "fl-kbd", k)));
  box.hidden = keys.length === 0;
  $<HTMLButtonElement>("mt_shortcut").textContent = keys.length ? "Change" : "Set a shortcut";
}

export const meetingsPage: Page = {
  id: "meetings",
  area: "main",
  template: TEMPLATE,
  init(): void {
    $<HTMLButtonElement>("mt_toggle").addEventListener("click", () => void toggle());
    $<HTMLButtonElement>("mt_back").addEventListener("click", closeMeeting);
    $<HTMLButtonElement>("mt_copy").addEventListener("click", () => openId && void copy(openId));
    $<HTMLButtonElement>("mt_delete").addEventListener("click", () => openId && void remove(openId));
    $<HTMLButtonElement>("mt_retry").addEventListener("click", () => openId && void retry(openId));
    wireLanguage();
    $<HTMLButtonElement>("mt_regen").addEventListener("click", () => openId && void regenerate(openId));
    $<HTMLButtonElement>("mt_copy_summary").addEventListener("click", () => shownSummary && void copyText(summaryCopyText(shownSummary)));
    const title = $<HTMLInputElement>("mt_title");
    title.addEventListener("change", () => void rename());
    title.addEventListener("keydown", (e) => {
      if (e.key === "Enter") title.blur();
    });
    const context = $<HTMLTextAreaElement>("mt_context");
    context.addEventListener("input", () => openId && contexts.type(openId, context.value));
    context.addEventListener("change", () => openId && void contexts.save(openId));
    const question = $<HTMLTextAreaElement>("mt_question");
    question.addEventListener("input", () => openId && typedQuestions.set(openId, question.value));
    question.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
      e.preventDefault();
      if (openId) void ask(openId);
    });
    // Both buttons go away under the click: the box takes the focus.
    $<HTMLButtonElement>("mt_ask").addEventListener("click", () => {
      question.focus();
      if (openId) void ask(openId);
    });
    $<HTMLButtonElement>("mt_ask_cancel").addEventListener("click", () => {
      question.focus();
      void cancelQuestion();
    });
    wireTabs();
    let searchTimer = 0;
    const runSearch = (): void => {
      clearTimeout(searchTimer);
      searchTimer = 0;
      search();
    };
    const query = $<HTMLInputElement>("mt_query");
    query.addEventListener("input", () => {
      clearTimeout(searchTimer);
      searchTimer = setTimeout(runSearch, 200);
    });
    query.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || !openId) return;
      e.preventDefault();
      if (searchTimer) runSearch(); // typed a moment ago: move in its own matches
      stepMatch(e.shiftKey ? -1 : 1);
    });
    prefsStore.subscribe(showShortcut);
    prefsStore.subscribe(showDetect);
    $<HTMLSelectElement>("mt_detect").addEventListener("change", () => void saveDetect());
    void onEvent<MeetingView>("meetings:changed", (e) => {
      view = e.payload;
      showLive();
      if (router.active() !== "meetings") return;
      if (openId) void openMeeting(openId);
      else void refreshList();
    });
  },
  show(): void {
    void refresh();
  },
};
