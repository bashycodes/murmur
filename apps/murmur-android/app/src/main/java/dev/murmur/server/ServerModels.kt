package dev.murmur.server

import android.os.Handler
import android.os.Looper
import dev.murmur.MurmurApp
import dev.murmur.data.ModelPages
import dev.murmur.ui.Tone
import java.util.concurrent.CopyOnWriteArraySet
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/**
 * One download at a time for the whole app (like Windows' one-job slot). It outlives the screen
 * that started it (rotation, back): a screen that shows the model picks the progress up, and a
 * finished model is in use at once, with or without a screen (D238).
 */
internal object ServerDownloads {
    /** [own]: a model of the app's own list, from Hugging Face. */
    class Job(val modelId: String, val title: String, val screen: ModelPages.Screen, val own: Boolean) {
        val cancel = AtomicBoolean(false)
        @Volatile var done = 0L
        @Volatile var total = 0L
    }

    /** A finished job's message (shown once). [wrong]: what came was another file; a server may have replaced it since its list was read. */
    data class Last(val modelId: String, val text: String, val tone: Tone, val wrong: Boolean = false)

    @Volatile var job: Job? = null
        private set
    @Volatile var last: Last? = null
    /** Emptied in JVM tests, where a page outlives its test. */
    val listeners = CopyOnWriteArraySet<() -> Unit>()
    private val main = Handler(Looper.getMainLooper())

    fun listen(l: () -> Unit) { listeners += l }
    fun unlisten(l: () -> Unit) { listeners -= l }
    private fun notifyMain() = main.post { listeners.forEach { it() } }

    /** Replaced in JVM tests. */
    @Volatile var transport: (String?) -> LibraryTransport = ::NativeLibraryTransport

    /** Why [plan]'s missing bytes and [more] after them don't fit on the phone, or null when they do. */
    fun noSpace(plan: Plan, more: Long = 0): String? {
        val left = plan.bytes - plan.bytesOnDisk + more
        val dir = plan.target.parentFile ?: plan.target
        dir.mkdirs()
        return if (dir.usableSpace < left + 100_000_000) ServerModelPages.noSpace(left, dir.usableSpace) else null
    }

    /** A download from Hugging Face stops once a server is set: waits for that. Not on the main thread. */
    fun awaitOwn(app: MurmurApp) { while (job?.own == true && app.dev.hasServer()) Thread.sleep(50) }

    /**
     * [serverJson]: the Murmur server it comes from; null = a model of the app's own list ([PhoneModels]), and it
     * stops when a server is set, which has the phone's models then.
     * [meteredToo] false: it stops when the network becomes a metered one. What arrived is kept.
     * [onEnd]: whoever started it takes the result there, on the download's thread, and there is no [last]. Without
     * it only what [plan] lacks now is fetched, whose size the tap showed, and the model is used once it is here.
     */
    @Synchronized
    fun start(
        app: MurmurApp, model: LibraryModel, plan: Plan, screen: ModelPages.Screen, serverJson: String?, meteredToo: Boolean = true,
        onEnd: ((ServerInstaller.Outcome) -> Unit)? = null,
    ): Boolean {
        if (job != null) return false
        val own = serverJson == null
        val j = Job(model.id, model.title, screen, own).apply { done = plan.bytesOnDisk; total = plan.bytes }
        val here = if (onEnd == null) plan.fetches.filter { it.dest.length() == it.file.size } else emptyList()
        fun refuse(f: Fetch): LibraryFailure? = when {
            f in here -> { f.dest.delete(); LibraryFailure("mismatch", "${f.file.name} here is not the expected file") }
            !meteredToo && metered(app) -> LibraryFailure("network", "this is mobile data now")
            else -> null
        }
        job = j
        last = null
        notifyMain()
        thread(name = "server-model-download") {
            var lastShown = 0L
            val outcome = ServerInstaller(transport(serverJson)).install(model, plan, { done, total ->
                j.done = done; j.total = total
                val now = System.currentTimeMillis()
                if (now - lastShown >= 500) {
                    lastShown = now
                    notifyMain()
                }
            }, { j.cancel.get() || own && app.dev.hasServer() }, ::refuse)
            if (outcome == ServerInstaller.Outcome.Cancelled && j.cancel.get()) plan.fetches.forEach { it.part.delete() }
            if (outcome is ServerInstaller.Outcome.Failed) app.debugLog.event("model_download", "${model.id}: ${outcome.failure.kind}: ${outcome.failure.message}")
            if (onEnd == null) last = when (outcome) {
                is ServerInstaller.Outcome.Done -> Last(model.id, "${model.title} is ready.", Tone.OK)
                ServerInstaller.Outcome.Cancelled -> Last(model.id, if (j.cancel.get()) "Download cancelled; nothing of the unfinished file was kept." else "Download stopped: this phone uses your Murmur server now.", Tone.NEUTRAL)
                is ServerInstaller.Outcome.Failed -> Last(model.id, ServerModelPages.getFailed(outcome.failure, outcome.resumable), Tone.BAD, outcome.failure.kind == "mismatch")
            }
            if (onEnd == null && outcome is ServerInstaller.Outcome.Done) main.post { if (!own || !app.dev.hasServer()) app.engine.dictateWith(plan.slot, plan.target) }
            job = null
            onEnd?.invoke(outcome)
            notifyMain()
        }
        return true
    }
}
