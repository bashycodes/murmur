package dev.murmur.server

import android.os.Handler
import android.os.Looper
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.HebrewModels
import dev.murmur.data.ModelPages
import dev.murmur.ui.DevUi
import dev.murmur.ui.EnginesActivity
import dev.murmur.ui.ServerModelsHost
import dev.murmur.ui.ServerModelsSection
import dev.murmur.ui.Tone
import java.io.File
import java.util.concurrent.CopyOnWriteArraySet
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/** D41: model screens get a "From the Murmur server" block, or without one the app's own list (D238). */
internal object ServerModels {
    fun section(host: ServerModelsHost): ServerModelsSection = ServerModelsUi(host)
}

/**
 * One download at a time for the whole app (like Windows' one-job slot). It outlives the screen
 * that started it (rotation, back): a screen showing its slot again picks the progress up, and a
 * finished model is waiting as "Downloaded" (Use) if no screen was there to apply it. A model of
 * the app's own list is in use at once, with or without a screen (D238).
 */
internal object ServerDownloads {
    /** [own]: a model of the app's own list, from Hugging Face. */
    class Job(val modelId: String, val title: String, val screen: ModelPages.Screen, val own: Boolean) {
        val cancel = AtomicBoolean(false)
        @Volatile var done = 0L
        @Volatile var total = 0L
    }

    /** A finished job's message for its screen (shown once). */
    data class Last(val screen: ModelPages.Screen, val modelId: String, val text: String, val tone: Tone, val target: File?)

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
     * [serverJson]: null = a model of the app's own list ([PhoneModels]). It fetches only what [plan] lacks
     * now, whose size the tap showed, and stops when a server is set, which has the phone's models then.
     * [meteredToo] false: it stops when the network becomes a metered one. What arrived is kept.
     * [onEnd]: whoever started it takes the result there, on the download's thread, and there is no [last].
     */
    @Synchronized
    fun start(
        app: MurmurApp, model: LibraryModel, plan: Plan, screen: ModelPages.Screen, serverJson: String?, meteredToo: Boolean = true,
        onEnd: ((ServerInstaller.Outcome) -> Unit)? = null,
    ): Boolean {
        if (job != null) return false
        val own = serverJson == null
        val j = Job(model.id, model.title, screen, own).apply { done = plan.bytesOnDisk; total = plan.bytes }
        val here = if (own) plan.fetches.filter { it.dest.length() == it.file.size } else emptyList()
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
                is ServerInstaller.Outcome.Done -> Last(screen, model.id, "${model.title} is ready.", Tone.OK, plan.target.takeUnless { own })
                ServerInstaller.Outcome.Cancelled -> Last(screen, model.id, if (j.cancel.get()) "Download cancelled; nothing of the unfinished file was kept." else "Download stopped: this phone uses your Murmur server now.", Tone.NEUTRAL, null)
                is ServerInstaller.Outcome.Failed -> Last(screen, model.id, if (own) ServerModelPages.ownFailed(outcome.failure, outcome.resumable) else ServerModelPages.failed(outcome.failure, outcome.resumable), Tone.BAD, null)
            }
            if (own && outcome is ServerInstaller.Outcome.Done) main.post { if (!app.dev.hasServer()) app.engine.dictateWith(plan.slot, plan.target) }
            job = null
            onEnd?.invoke(outcome)
            notifyMain()
        }
        return true
    }
}

/** The block itself (views rebuilt by each [render]; the list and messages live here). */
internal class ServerModelsUi(private val host: ServerModelsHost) : ServerModelsSection {
    private val app = MurmurApp.of(host.activity)
    private val ui: DevUi get() = host.ui
    private var models: List<LibraryModel>? = null
    private var listing = false
    private var message: Message? = null
    private var progressLine: DevUi.Result? = null
    /** The own list's, in its model's row. */
    private var progress: DevUi.Progress? = null
    private val listener: () -> Unit = ::onJobChange

    /** [modelId]: the row of the own list it belongs to. */
    private class Message(val text: String, val tone: Tone, val modelId: String? = null)

    init {
        ServerDownloads.listen(listener)
        // It ended while no page was there to say so.
        if (ServerDownloads.last?.target == null) ended()
    }

    override fun detach() = ServerDownloads.unlisten(listener)

    private fun server() = app.dev.load().effective()

    private fun onJobChange() {
        if (host.activity.isDestroyed) return
        val j = ServerDownloads.job
        if (j != null && j.screen in host.screens) {
            progress?.let { return it.show(j) }
            progressLine?.let { return it.show(ServerModelPages.progress(j.title, j.done, j.total)) }
        }
        val done = ended()
        if (done?.target != null) host.use(done.screen, done.target) else host.refresh()
    }

    /** Takes the message of this screen's ended download. */
    private fun ended(): ServerDownloads.Last? {
        val l = ServerDownloads.last?.takeIf { ServerDownloads.job == null && it.screen in host.screens } ?: return null
        ServerDownloads.last = null
        message = Message(l.text, l.tone, l.modelId)
        // The own list says it with the row's state alone.
        if (l.tone == Tone.OK && l.target == null) ui.announce(l.text)
        return l
    }

    private fun DevUi.Progress.show(j: ServerDownloads.Job) =
        set(if (j.total > 0) j.done.toFloat() / j.total else 0f, ServerModelPages.progress(j.title, j.done, j.total))

    override fun render(parent: LinearLayout): Unit = with(ui) {
        progress = null
        progressLine = null
        host.screens.flatMap { PhoneModels.on(app, it) }.takeIf { it.isNotEmpty() }?.let { return parent.own(it) }
        val s = server()
        parent.sectionLabel("FROM THE MURMUR SERVER")
        if (!s.serverConfigured) {
            parent.note("Download models from your own server.")
            parent.action("Set up the Murmur server", DevUi.Style.TONAL) { EnginesActivity.open(host.activity, dev.murmur.data.Functions.Engine.SERVER) }
            return
        }
        val list = models
        val job = ServerDownloads.job
        if (list == null) {
            parent.note("Only from the Murmur server (${s.host}).")
            parent.action(if (listing) "Checking the Murmur server…" else "Show models on the Murmur server", DevUi.Style.TONAL) { if (!listing) list() }
        } else {
            val mine = list.filter { ServerSlots.screenOf(it) in host.screens }
            parent.card {
                if (mine.isEmpty()) emptyState("No models for this screen", ServerModelPages.empty(host.screens.singleOrNull()))
                for (m in mine) row(m, job)
            }
            parent.action(if (listing) "Checking the Murmur server…" else "Refresh", DevUi.Style.TONAL) { if (!listing) list() }
        }
        progressLine = parent.result().also { r ->
            if (job != null && job.screen in host.screens) r.show(ServerModelPages.progress(job.title, job.done, job.total))
            else message?.let { r.show(it.text, it.tone) }
        }
    }

    /** The app's own list (D238), the recommended model first, then the one for each language the person seems to use. */
    private fun LinearLayout.own(models: List<LibraryModel>): Unit = with(ui) {
        val best = if (host.screens.singleOrNull() == ModelPages.Screen.HEBREW) PhoneModels.recommended(app, HebrewModels.LANGUAGE) else PhoneModels.recommended(app)
        val first = (listOf(best) + PhoneModels.languages(app).map { PhoneModels.recommended(app, it) }).mapNotNull { it?.id }
        sectionLabel("DOWNLOAD")
        card { for (m in models.sortedBy { m -> first.indexOf(m.id).let { if (it < 0) first.size else it } }) ownRow(m, m == best) }
    }

    private fun LinearLayout.ownRow(m: LibraryModel, best: Boolean) = with(ui) {
        val plan = ServerSlots.plan(m, app.engine.modelDirs()).getOrThrow()
        val job = ServerDownloads.job
        val downloading = job?.modelId == m.id
        val inUse = plan.installed && plan.target.absolutePath == host.activePath(plan.slot.screen)
        val state = ServerModelPages.state(plan, inUse, downloading).ifEmpty { if (best) "Recommended" else "" }
        item {
            val r = stateRow(
                if (plan.slot.fileExt != null) R.drawable.ic_scr_file else R.drawable.ic_scr_folder,
                m.title, m.about.orEmpty(), state, if (plan.installed && !downloading) Tone.OK else Tone.NEUTRAL,
            )
            r.view.setPadding(r.view.paddingLeft, r.view.paddingTop, r.view.paddingRight, dp(4))
            if (downloading) progress = progress(0f).also { it.view.setPadding(dp(20), dp(4), dp(20), dp(4)); it.show(job!!) }
            else message?.takeIf { it.modelId == m.id && it.tone != Tone.OK }?.let { result().show(it.text, it.tone) }
            val button = if (downloading) chip("Cancel") { job?.cancel?.set(true) }.apply { contentDescription = "Cancel downloading ${m.title}" }
            else ServerModelPages.ownAction(plan, inUse)?.let { a ->
                chip(a) {
                    fun go() {
                        message = PhoneModels.download(ui, m)?.let { Message(it, Tone.BAD, m.id) }
                        host.refresh()
                    }
                    val replaces = if (plan.installed) null else PhoneModels.replaces(app, plan, m.title)
                    if (replaces == null) go() else ui.confirm(replaces.first, replaces.second, "Get", onYes = ::go)
                }.apply { isEnabled = job == null; alpha = if (job == null) 1f else 0.5f; contentDescription = "$a, ${m.title}" }
            }
            button?.let { chipRow(it) }
        }
    }

    private fun LinearLayout.row(m: LibraryModel, job: ServerDownloads.Job?) = with(ui) {
        val planned = ServerSlots.plan(m, app.engine.modelDirs(), models.orEmpty())
        val plan = planned.getOrNull()
        val inUse = plan != null && plan.installed && plan.target.absolutePath == host.activePath(plan.slot.screen)
        val downloading = job?.modelId == m.id
        val tone = when { downloading -> Tone.NEUTRAL; plan == null -> Tone.WARN; inUse || plan.installed -> Tone.OK; else -> Tone.NEUTRAL }
        // The row and its button are one card item, so a Download sits with its own model (not under the last row).
        item {
            val r = stateRow(
                if (plan?.slot?.fileExt != null) R.drawable.ic_scr_file else R.drawable.ic_scr_folder,
                m.title, ServerModelPages.subtitle(m, planned), ServerModelPages.state(plan, inUse, downloading), tone,
            )
            chips(m, plan, inUse, downloading, job)?.let { r.view.setPadding(r.view.paddingLeft, r.view.paddingTop, r.view.paddingRight, dp(4)); chipRow(*it) }
        }
    }

    private fun chips(m: LibraryModel, plan: Plan?, inUse: Boolean, downloading: Boolean, job: ServerDownloads.Job?): Array<android.widget.Button>? = with(ui) {
        val chips = buildList {
            if (downloading) add(chip("Cancel") { job?.cancel?.set(true) }.apply { contentDescription = "Cancel downloading ${m.title}" })
            else ServerModelPages.action(plan, inUse)?.let { a ->
                add(chip(a) { if (plan != null) onAction(m, plan) }.apply {
                    isEnabled = job == null; alpha = if (job == null) 1f else 0.5f
                    contentDescription = "$a ${m.title}"
                })
            }
        }
        chips.takeIf { it.isNotEmpty() }?.toTypedArray()
    }

    private fun list() {
        listing = true
        message = null
        host.refresh()
        val json = server().toServerConfigJson().toString()
        thread(name = "server-model-list") {
            val r = NativeLibraryTransport(json).list()
            host.activity.runOnUiThread {
                listing = false
                when (r) {
                    is ListResult.Ok -> models = r.models
                    is ListResult.Failed -> {
                        app.debugLog.event("model_list", "${r.failure.kind}: ${r.failure.message}")
                        message = Message(ServerModelPages.listFailed(r.failure), Tone.BAD)
                    }
                }
                if (!host.activity.isDestroyed) host.refresh()
            }
        }
    }

    private fun onAction(m: LibraryModel, plan: Plan) {
        if (ServerDownloads.job != null) return
        // Use: re-verify what is on disk (no bytes when intact) and point the slot at it.
        if (plan.installed) return start(m, plan)
        ServerDownloads.noSpace(plan)?.let {
            message = Message(it, Tone.BAD)
            return host.refresh()
        }
        ui.confirm(ServerModelPages.confirmTitle(m), ServerModelPages.confirmMessage(m, plan, server().host) +
            PhoneModels.replaces(app, plan, m.title)?.let { "\n${it.second}" }.orEmpty(), "Download", onYes = { start(m, plan) })
    }

    private fun start(m: LibraryModel, plan: Plan) {
        message = null
        if (!ServerDownloads.start(app, m, plan, plan.slot.screen, server().toServerConfigJson().toString())) {
            Toast.makeText(host.activity, "Another model is downloading.", Toast.LENGTH_SHORT).show()
        }
        ui.announce(if (plan.installed) "Checking ${m.title}" else "Downloading ${m.title}")
        host.refresh()
    }
}
