package dev.murmur.server

import dev.murmur.core.Lockout
import dev.murmur.data.ModelPages

/** D41: the words of the "From the Murmur server" block, and D238 of the app's own list (JVM-tested; the views are [ServerModelsUi]). */
object ServerModelPages {
    fun mb(bytes: Long): String = ModelPages.size(bytes)

    /** Row subtitle: size, files, where it goes or why it can't be used. */
    fun subtitle(m: LibraryModel, plan: Result<Plan>): String {
        val files = if (m.files.size == 1) "1 file" else "${m.files.size} files"
        val p = plan.getOrNull()
        val size = mb(p?.bytes ?: m.size)
        return when {
            p == null -> "$size · $files · Can't be used: ${plan.exceptionOrNull()?.message}"
            p.catalogue != null -> "$size · ${p.slot.label} · verified"
            else -> "$size · $files · ${p.slot.label}"
        }
    }

    /** The row's action: Download, Resume (a `.part` or some files already here), Use, or none. */
    fun action(plan: Plan?, inUse: Boolean): String? = when {
        plan == null -> null
        plan.installed -> if (inUse) null else "Use"
        plan.started -> "Resume"
        else -> "Download"
    }

    fun state(plan: Plan?, inUse: Boolean, downloading: Boolean): String = when {
        downloading -> "Downloading"
        plan == null -> "Not usable"
        inUse -> "In use"
        plan.installed -> "Downloaded"
        else -> ""
    }

    fun confirmTitle(m: LibraryModel) = "Download ${m.title}?"

    private fun amount(left: Long, total: Long) = if (left < total) "${mb(left)} left of ${mb(total)}" else mb(total)

    /** The same, short, on the organization setup's page (D225): [left] of [total] bytes and from where, then the mobile data. */
    fun offer(left: Long, total: Long) = "${amount(left, total)} from your Murmur server.\nUses mobile data when off Wi-Fi."

    /** The confirm dialog: what is fetched, how much (the user may be on mobile data), from where, and how it is checked. */
    fun confirmMessage(m: LibraryModel, plan: Plan, host: String): String {
        val check = if (plan.catalogue != null) "the fingerprints built into this app" else "the fingerprints the Murmur server lists"
        return "${amount(plan.bytes - plan.bytesOnDisk, plan.bytes)} from the Murmur server ($host); uses mobile data when off Wi-Fi. Checked against $check."
    }

    fun progress(title: String, done: Long, total: Long): String {
        val pct = if (total > 0) " (${done * 100 / total} %)" else ""
        return "Downloading $title… ${done / 1_000_000} / ${total / 1_000_000} MB$pct"
    }

    fun failed(f: LibraryFailure, resumable: Boolean): String = when {
        f.kind == "not_configured" -> "Set up the Murmur server first (Settings → Engines → Murmur server)."
        f.kind == "auth" -> "The Murmur server refused the key: check it in the server settings."
        f.kind == Lockout.CODE -> Lockout.text(f.retryAfterS) + if (resumable) " What arrived is kept." else ""
        resumable -> "Download stopped: ${f.message}; tap Resume to continue."
        else -> "Download failed: ${f.message}"
    }

    /** The same for the app's own list (D238). */
    fun ownFailed(f: LibraryFailure, resumable: Boolean): String =
        if (f.kind == "mismatch") "The downloaded file was wrong, so it was deleted. Try again." else failed(f, resumable)

    /** The own list's button names what it brings: "Download 661 MB". */
    fun ownAction(plan: Plan, inUse: Boolean): String? =
        action(plan, inUse)?.let { if (plan.installed) it else "$it ${mb(plan.bytes - plan.bytesOnDisk)}" }

    fun listFailed(f: LibraryFailure): String = when (f.kind) {
        "not_configured" -> "Set up the Murmur server first (Settings → Engines → Murmur server)."
        "auth" -> "The Murmur server refused the key: check it in the server settings."
        Lockout.CODE -> Lockout.text(f.retryAfterS)
        else -> "Couldn't read the Murmur server's models: ${f.message}"
    }

    fun noSpace(needBytes: Long, freeBytes: Long) = "Not enough free space: needs ${mb(needBytes)}, ${mb(freeBytes)} free."

    fun empty(screen: ModelPages.Screen) = "The Murmur server has no ${when (screen) {
        ModelPages.Screen.WHISPER -> "whisper speech"
        ModelPages.Screen.PARAKEET -> "Parakeet"
        ModelPages.Screen.HEBREW -> "Hebrew"
        ModelPages.Screen.LLM -> "AI cleanup"
    }} models. Add one to its library folder with a model.toml tag."
}
