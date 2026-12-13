// One delete (a history row, the Dictionary's dismissed suggestions) waiting
// out its "Undo": the real delete is sent when the wait ends, when another
// one starts, or on flush(). Tested in tests/pending-delete.test.mjs.
export class PendingDelete {
    constructor(send, ms, 
    /** The toast is shown (true) or gone (false). */
    onToast) {
        this.send = send;
        this.ms = ms;
        this.onToast = onToast;
        this.p = null;
    }
    /** The row hidden from the list, if any. */
    get id() {
        return this.p?.id ?? null;
    }
    /** Hide `id`; a row already waiting is deleted now. */
    start(id) {
        this.flush();
        this.p = { id, timer: setTimeout(() => this.flush(), this.ms) };
        this.onToast(true);
    }
    /** Send the waiting delete now. */
    flush() {
        const p = this.p;
        if (!p)
            return;
        this.end();
        this.send(p.id);
    }
    /** Keep the row; false when nothing was waiting. */
    undo() {
        if (!this.p)
            return false;
        this.end();
        return true;
    }
    end() {
        if (this.p)
            clearTimeout(this.p.timer);
        this.p = null;
        this.onToast(false);
    }
}
