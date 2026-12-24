// What was typed in one box that shows many items in turn (a meeting's
// Context, D221), saved for its own item half a second after the last key.
// The typed text is kept, so a slow or failed save takes nothing back.
// No DOM: unit-tested under ui/tests.
import { Serial } from "./serial.js";

export class Drafts {
  private readonly drafts = new Map<string, { text: string; timer: ReturnType<typeof setTimeout> }>();
  private readonly saves = new Serial();

  /** `write` says whether it saved the text. */
  constructor(private readonly write: (id: string, text: string) => Promise<boolean>) {}

  typed(id: string): string | undefined {
    return this.drafts.get(id)?.text;
  }

  type(id: string, text: string): void {
    clearTimeout(this.drafts.get(id)?.timer);
    this.drafts.set(id, { text, timer: setTimeout(() => void this.save(id), 500) });
  }

  /** Save what was typed for `id` up to now, after every save before it. */
  save(id: string): Promise<boolean> {
    const draft = this.drafts.get(id);
    if (!draft) return Promise.resolve(true);
    clearTimeout(draft.timer);
    return this.saves.run(() => this.write(id, draft.text));
  }
}
