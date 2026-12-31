package dev.murmur.server

import dev.murmur.core.Lockout
import dev.murmur.data.ModelPages

/** The words of a model download, from the Murmur server (D41) or the app's own list (D238). */
object ServerModelPages {
    fun mb(bytes: Long): String = ModelPages.size(bytes)

    /** The row's button: Get, Resume (a `.part` or some files already here), or Use. */
    fun action(plan: Plan): String = if (plan.installed) "Use" else if (plan.started) "Resume" else "Get"

    /** What a tap on [plan]'s button brings, or the size of a model that is here. The language detector of another Hebrew model is no try of this one. */
    fun size(plan: Plan): String = (plan.bytes - plan.bytesOnDisk).let { if (plan.installed) mb(plan.bytes) else if (plan.started) amount(it, plan.bytes) else mb(it) }

    private fun amount(left: Long, total: Long) = if (left < total) "${mb(left)} left of ${mb(total)}" else mb(total)

    /** The same, short, on the organization setup's page (D225): [left] of [total] bytes and from where, then the mobile data. */
    fun offer(left: Long, total: Long) = "${amount(left, total)} from your Murmur server.\nUses mobile data when off Wi-Fi."

    fun progress(title: String, done: Long, total: Long): String = "Downloading $title… ${progress(done, total)}"

    /** Beside the model's name. */
    fun progress(done: Long, total: Long): String = "${done / 1_000_000} / ${total / 1_000_000} MB" + if (total > 0) " (${done * 100 / total} %)" else ""

    fun failed(f: LibraryFailure, resumable: Boolean): String = when {
        f.kind == "not_configured" -> "Set up the Murmur server first."
        f.kind == "auth" -> "The Murmur server refused the key: check it in the server settings."
        f.kind == Lockout.CODE -> Lockout.text(f.retryAfterS) + if (resumable) " What arrived is kept." else ""
        resumable -> "Download stopped: ${f.message}; tap Resume to continue."
        else -> "Download failed: ${f.message}"
    }

    /** The same for a model someone tapped, who can tap again. */
    fun getFailed(f: LibraryFailure, resumable: Boolean): String =
        if (f.kind == "mismatch") "The downloaded file was wrong, so it was deleted. Try again." else failed(f, resumable)

    /** A button away from the list names what it brings: "Get 661 MB". */
    fun ownAction(plan: Plan, inUse: Boolean): String? = when {
        !plan.installed -> "${action(plan)} ${mb(plan.bytes - plan.bytesOnDisk)}"
        inUse -> null
        else -> action(plan)
    }

    fun listFailed(f: LibraryFailure): String = when (f.kind) {
        "not_configured" -> "Set up the Murmur server first."
        "auth" -> "The Murmur server refused the key: check it in the server settings."
        Lockout.CODE -> Lockout.text(f.retryAfterS)
        else -> "Couldn't read the Murmur server's models: ${f.message}"
    }

    fun noSpace(needBytes: Long, freeBytes: Long) = "Not enough free space: needs ${mb(needBytes)}, ${mb(freeBytes)} free."
}
