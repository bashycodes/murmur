package dev.murmur.data

import dev.murmur.core.CommitResult
import dev.murmur.core.CommitStatus
import dev.murmur.core.CoreException
import dev.murmur.core.Lockout
import dev.murmur.core.RouterErrors
import dev.murmur.debug.InsertOutcome
import dev.murmur.debug.Wav
import dev.murmur.session.DictationController
import java.io.File

/**
 * D35 "Retry with current settings": the recordings of the newest History rows, as 16 kHz mono
 * WAV files in app-private storage (`files/retry_audio/<row id>.wav`). Files, not SQLite blobs:
 * a 5-minute recording is ~9.6 MB and Android's cursor window holds ~2 MB per row. Deleting a
 * file is all there is to forgetting a recording.
 */
class RetryAudioStore(private val dir: File) {
    private fun file(id: Long) = File(dir, "$id$EXT")

    @Synchronized
    fun save(id: Long, pcm: ShortArray) {
        if (pcm.isEmpty()) return
        dir.mkdirs()
        val tmp = File(dir, "$id$EXT.tmp")
        tmp.writeBytes(Wav.encode(pcm))
        if (!tmp.renameTo(file(id))) { tmp.delete(); error("couldn't save the recording") }
    }

    fun has(id: Long): Boolean = file(id).isFile

    /** The recording of row [id], or null when it is gone (or unreadable). */
    fun load(id: Long): ShortArray? = runCatching { Wav.decode(file(id).readBytes()) }.getOrNull()

    /** Ids that have a recording. */
    @Synchronized
    fun ids(): Set<Long> =
        dir.listFiles().orEmpty().mapNotNull { f -> f.name.takeIf { it.endsWith(EXT) }?.removeSuffix(EXT)?.toLongOrNull() }.toSet()

    @Synchronized
    fun delete(id: Long) { file(id).delete() }

    /** Keep only the recordings of [keep]; every other file (leftover temp files too) is deleted. */
    @Synchronized
    fun retain(keep: Set<Long>) {
        for (f in dir.listFiles().orEmpty()) {
            val id = f.name.takeIf { it.endsWith(EXT) }?.removeSuffix(EXT)?.toLongOrNull()
            if (id == null || id !in keep) f.delete()
        }
    }

    @Synchronized
    fun clear() = retain(emptySet())

    private companion object { const val EXT = ".wav" }
}

/** One text of a retried History row: 0 = the original dictation, then one per retry. */
data class HistoryVersion(
    val n: Int,
    val createdAt: Long,
    val status: String,
    val asrText: String,
    val finalText: String,
    val route: String? = null,
) {
    /** What the card shows for this version (the cleaned text, else the raw transcript). */
    val text: String get() = finalText.ifBlank { asrText }

    /** [text], or what a version without one shows. */
    val shown: String get() = text.trim().ifEmpty { FailReason.noText(status) }
}

/**
 * D241: why a dictation failed, for its History row ([HistoryRow.fallbackReason] of an ERROR row).
 * Only sentences written here or by the router are kept: an engine's or a server's own words can
 * hold an address, a path or dictated text, so they stay out.
 */
object FailReason {
    /** What a failed row says first, and all that one without a reason says. */
    const val FAILED = "Not transcribed"
    const val TIMEOUT = "It took too long."
    const val NOT_LOADED = "The speech model on this phone didn't load."
    const val OTHER = "The speech engine stopped with an error."

    /** The router's sentence naming the engine (D171, D178) or ours ([ShellPages.uiPath]), without the detail in brackets. */
    private val ROUTER = Regex("""^(?:server_unavailable: )?((?:Speech to text|Hebrew speech) (?:is set to|has no engine|is off|needs your OK)\b[^(]*)""")

    /** [kind]: the router's or [CoreException]'s, when known. */
    fun of(kind: String?, message: String?): String {
        val m = message.orEmpty().trim()
        val k = kind ?: CoreException.kindOf(m)
        if (k == RouterErrors.THROTTLED || m.startsWith(Lockout.LEAD)) return Lockout.LEAD
        ROUTER.find(m)?.let { return it.groupValues[1].trim().removeSuffix(".") + "." }
        return when (k) {
            RouterErrors.NO_ENGINE_ENABLED, RouterErrors.SERVER_NOT_CONFIGURED, RouterErrors.LOCAL_NOT_READY -> RouterErrors.userMessage(k, "") + "."
            RouterErrors.BAD_CONFIG -> if (RouterErrors.cloudNeedsTls(m)) RouterErrors.CLOUD_NEEDS_TLS + "." else "The engine settings aren't valid."
            "model_not_found" -> "The speech model is missing on this phone."
            "load" -> NOT_LOADED
            else -> when {
                m == DictationController.LOAD_TIMEOUT -> "The speech model took too long to load."
                m.startsWith(DictationController.PHONE_LOAD_FAILED) -> NOT_LOADED
                else -> OTHER
            }
        }
    }

    /** What a row (or a version of one) without text shows; "(no speech)" only when nothing was said. */
    fun noText(status: String, reason: String? = null): String =
        if (status == CommitStatus.ERROR.name) listOfNotNull(FAILED, reason?.ifBlank { null }?.let(ShellPages::uiPath)).joinToString(". ") else "(no speech)"
}

/** Pure rules of "Retry with current settings" (D35); the stores and the service apply them. */
object RetryLogic {
    /** "Keep recordings for retry" default: the newest 20 History rows. */
    const val DEFAULT_KEEP = 20
    const val MAX_KEEP = 200
    /** The History page's choices (0 = off); the organization setup takes only these (`KEEP_RECORDINGS` in murmur-protocol). */
    val KEEP_CHOICES = listOf(0, 5, 10, 20, 50, 100)

    const val RETRY_LABEL = "Retry with current settings"
    const val GONE = "The recording is no longer kept"
    const val BUSY = "Finish the current dictation first"
    const val RUNNING = "A retry is already running"
    const val EMPTY = "No speech found in the recording"
    const val DONE = "Retried: the newest version is shown"

    fun keepOf(n: Int): Int = n.coerceIn(0, MAX_KEEP)

    fun keepLabel(n: Int): String = when (n) {
        0 -> "Off"
        1 -> "Newest dictation"
        else -> "Newest $n dictations"
    }

    /** The row ids whose recording stays: the newest [keep] rows ([newestFirst] = every row, newest first). */
    fun keepIds(newestFirst: List<Long>, keep: Int): Set<Long> = newestFirst.take(keepOf(keep)).toSet()

    /**
     * Keep this dictation's recording? Never for Command Mode, never when nothing is saved, never
     * from a password / sensitive field, a banking or denylisted app, or a protected target.
     */
    fun keepsRecording(
        keep: Int, retention: Retention, command: Boolean, outcome: String?,
        protectedField: Boolean, protectedApp: Boolean,
    ): Boolean = keep > 0 && retention.stores && !command && !protectedField && !protectedApp &&
        outcome != InsertOutcome.TARGET_PROTECTED

    /** Card ⋮ menu: Retry only while the recording is kept (never for a command row). */
    enum class MenuItem(val label: String) { DETAILS("Open details"), RETRY(RETRY_LABEL), DELETE("Delete") }

    fun menu(row: HistoryRow, hasAudio: Boolean): List<MenuItem> =
        listOfNotNull(MenuItem.DETAILS, MenuItem.RETRY.takeIf { canRetry(row, hasAudio) }, MenuItem.DELETE)

    fun canRetry(row: HistoryRow, hasAudio: Boolean) = hasAudio && !row.isCommand

    /** Why a retry gave no new version, or null when [r] is one. */
    fun failure(r: CommitResult): String? = when {
        r.status == CommitStatus.ERROR -> r.error?.trim()?.ifEmpty { null } ?: "Transcription failed"
        r.status == CommitStatus.EMPTY || r.historyText.isBlank() -> EMPTY
        else -> null
    }

    /**
     * [old] after a retry produced [r]: the new texts, route and timings; when, where, how it was
     * inserted and the recording length stay the original's.
     */
    /** D131: [level] / [style] = the wire names the retry was sent with (null = not known). */
    fun retried(old: HistoryRow, r: CommitResult, level: String? = null, style: String? = null): HistoryRow = old.copy(
        status = r.status.name, asrText = r.asrText, finalText = r.historyText,
        fallbackReason = r.fallbackReason, route = r.route?.engine,
        asrMs = r.timings.asrMs, llmMs = r.timings.llmMs, totalMs = r.timings.totalMs,
        // D90: the new text was not translated; the old translation no longer belongs to it.
        transform = null, transformed = null,
        // D131: made with today's settings.
        sttModel = sttModel(r), llmModel = llmModel(r), language = r.language,
        cleanupLevel = level, style = style,
    )

    /** D131: the speech model a result names (cloud speech only; the phone and the Murmur server name none). */
    fun sttModel(r: CommitResult): String? = r.route?.takeIf { it.engine == "cloud" }?.model

    /** D131: the AI cleanup model whose text was used. */
    fun llmModel(r: CommitResult): String? =
        if (r.status == CommitStatus.FORMATTED) r.route?.llmModel ?: r.llm?.model else null

    /** Version 0 of a row retried for the first time: its text as it was. */
    fun original(row: HistoryRow) = HistoryVersion(0, row.createdAt, row.status, row.asrText, row.finalText, row.route)

    /** Words Insights counted for a row's text (failed rows were never counted). */
    fun countedWords(status: String, text: String): Long =
        if (status == CommitStatus.ERROR.name) 0 else Insights.words(text).toLong()

    /** Pill labels: "0", "1", … (nothing for a row never retried). */
    fun pills(versions: List<HistoryVersion>): List<String> =
        if (versions.size < 2) emptyList() else versions.map { it.n.toString() }
}
