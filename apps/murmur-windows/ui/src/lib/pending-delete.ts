// One delete (a history row, the Dictionary's dismissed suggestions) waiting
// out its "Undo": the real delete is sent when the wait ends, when another
// one starts, or on flush(). Tested in tests/pending-delete.test.mjs.

export class PendingDelete<T = number> {
  private p: { id: T; timer: ReturnType<typeof setTimeout> } | null = null;

  constructor(
    private readonly send: (id: T) => void,
    private readonly ms: number,
    /** The toast is shown (true) or gone (false). */
    private readonly onToast: (shown: boolean) => void,
  ) {}

  /** The row hidden from the list, if any. */
  get id(): T | null {
    return this.p?.id ?? null;
  }

  /** Hide `id`; a row already waiting is deleted now. */
  start(id: T): void {
    this.flush();
    this.p = { id, timer: setTimeout(() => this.flush(), this.ms) };
    this.onToast(true);
  }

  /** Send the waiting delete now. */
  flush(): void {
    const p = this.p;
    if (!p) return;
    this.end();
    this.send(p.id);
  }

  /** Keep the row; false when nothing was waiting. */
  undo(): boolean {
    if (!this.p) return false;
    this.end();
    return true;
  }

  private end(): void {
    if (this.p) clearTimeout(this.p.timer);
    this.p = null;
    this.onToast(false);
  }
}
