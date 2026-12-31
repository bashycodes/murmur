package dev.murmur.data

import dev.murmur.core.CommitStatus

/** History screen presentation: search, raw vs formatted text, status labels. */
object HistoryView {
    fun filter(rows: List<HistoryRow>, query: String): List<HistoryRow> {
        val q = query.trim()
        if (q.isEmpty()) return rows
        return rows.filter { matches(it, q) }
    }

    /** [q] is in a text of [r]: as heard, as saved, or as translated. */
    fun matches(r: HistoryRow, q: String) = r.finalText.contains(q, true) || r.asrText.contains(q, true) || r.transformed?.contains(q, true) == true

    fun text(r: HistoryRow, raw: Boolean): String {
        // Command Mode: raw = the spoken instruction, else the AI's result (never the instruction in its place).
        if (r.isSpoken && !raw) return dev.murmur.bubble.PreviewContent.reading(r.commandOriginal.orEmpty(), READ_ALOUD)
        if (r.isCommand) return (if (raw) r.asrText else r.finalText).ifBlank { if (raw) "(no instruction)" else "(no result)" }
        val t = if (raw) r.asrText.ifBlank { r.finalText } else r.finalText.ifBlank { r.asrText }
        return t.ifBlank { FailReason.noText(r.status, r.fallbackReason) }
    }

    /** A spoken command's label and text lead. */
    const val READ_ALOUD = "Read aloud"

    fun label(r: HistoryRow): String = if (r.isSpoken) READ_ALOUD else if (r.isCommand) (if (r.finalText.isEmpty()) "Command failed" else "Command") else when (runCatching { CommitStatus.valueOf(r.status) }.getOrNull()) {
        CommitStatus.FORMATTED -> "AI cleaned"
        CommitStatus.RAW_TRANSCRIPT -> "Transcript"
        CommitStatus.EMPTY -> "No speech"
        CommitStatus.ERROR, null -> "Error"
    }

    /** True when the raw ASR text differs from what was inserted (worth a "show raw" toggle). */
    fun hasRawVariant(r: HistoryRow) = r.asrText.isNotEmpty() && r.asrText != r.finalText
}
