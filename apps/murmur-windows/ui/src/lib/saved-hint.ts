// The "Saved" hint (UX W17): a tiny check in the changed row's corner for
// 1.5 s, and one "Saved" for screen readers per burst of saves (a save
// while the check still shows only moves or extends it). Wired to the page
// by showSaved() in lib/dom.ts; tested in tests/saved-hint.test.mjs.

export class SavedHint<R> {
  private row: R | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    /** Show (true) or hide (false) the check on a row. */
    private readonly mark: (row: R, on: boolean) => void,
    /** Say "Saved" (true) at the start of a burst; clear it (false) at the end. */
    private readonly announce: (on: boolean) => void,
    private readonly ms = 1500,
  ) {}

  /** A setting saved; `row` is where it changed (null: nowhere to mark). */
  saved(row: R | null): void {
    if (this.timer === null) this.announce(true);
    else clearTimeout(this.timer);
    if (this.row !== null && this.row !== row) this.mark(this.row, false);
    this.row = row;
    if (row !== null) this.mark(row, true);
    this.timer = setTimeout(() => {
      if (this.row !== null) this.mark(this.row, false);
      this.row = null;
      this.timer = null;
      this.announce(false);
    }, this.ms);
  }
}
