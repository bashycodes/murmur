package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.Functions
import dev.murmur.data.HebrewImport
import dev.murmur.data.HebrewModels
import dev.murmur.data.ModelFiles
import dev.murmur.data.PhoneLanguages
import dev.murmur.server.ListResult
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerModelPages
import dev.murmur.server.ServerSlots
import dev.murmur.server.Slot
import java.io.File
import kotlin.concurrent.thread

/**
 * "Get a model": every model there is for this phone in one list, a tap gets one, and "Import a file" at the end.
 * What is here already is on [PhonePage]. The list is [PhoneModels.offers]' and the download [ServerDownloads]';
 * from where (the Murmur server when there is one, else the internet) is said only when it fails.
 * An import comes through the Storage Access Framework: a file or folder the user copied to the phone. What it is
 * says its content; it is copied into the app's private storage and used from there.
 */
class ModelImportActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    /** An import runs, of this page or of one that is gone. */
    private var busy
        get() = app.importingModel
        set(v) { app.importingModel = v }
    private lateinit var ui: DevUi

    /** The Murmur server the list is of; null = none is set. */
    private var server: String? = null
    /** Its answer; null while it is awaited. */
    private var library: ListResult? = null
    /** How the last download ended. */
    private var ended: ServerDownloads.Last? = null
    private var statusLine: DevUi.Result? = null
    /** The running download's bar, and the download the page was drawn with. */
    private var bar: ((ServerDownloads.Job) -> Unit)? = null
    private var drawn: ServerDownloads.Job? = null
    private val listener: () -> Unit = {
        val job = ServerDownloads.job
        if (job != null && job === drawn) bar?.invoke(job) else render()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        title = getString(R.string.title_models)
        if (savedInstanceState == null && !busy) said = "" to Tone.NEUTRAL
        ServerDownloads.listen(listener)
    }

    override fun onDestroy() {
        ServerDownloads.unlisten(listener)
        if (shown === this) shown = null
        super.onDestroy()
    }

    override fun onResume() {
        super.onResume()
        shown = this
        render()
    }

    private fun setServer() = app.dev.load().takeIf { it.serverConfigured }?.toServerConfigJson()?.toString()

    /** Asks the Murmur server for its models; without one there is nothing to wait for. */
    private fun load() {
        server = setServer()
        library = null
        val json = server ?: return
        thread(name = "server-model-list") {
            val r = ServerDownloads.transport(json).list()
            when (r) {
                is ListResult.Failed -> app.debugLog.event("model_list", "${r.failure.kind}: ${r.failure.message}")
                // The one place that says why a model of the server isn't on the page.
                is ListResult.Ok -> for (m in r.models) ServerSlots.plan(m, app.engine.modelDirs(), r.models)
                    .onFailure { app.debugLog.event("model_list", "${m.id}: ${it.message}") }
            }
            runOnUiThread {
                if (isDestroyed || json != server) return@runOnUiThread
                library = r
                render()
            }
        }
    }

    /** Rebuilds the page (keeps the scroll position). */
    private fun render(): Unit = with(ui) {
        // One can be set behind the page, by the organization's setup or a backup.
        if (setServer() != server) load()
        val job = ServerDownloads.job
        if (job != null) ended = null
        else ServerDownloads.last?.let { l ->
            ServerDownloads.last = null
            ended = l
            if (l.wrong && library != null) load()
            // The row's state says it to the eye.
            if (l.tone == Tone.OK) announce(l.text)
        }
        bar = null
        drawn = job
        val listed = (library as? ListResult.Ok)?.models
        val offers = if (server != null && listed == null) emptyList() else PhoneModels.offers(app, listed, intent.getStringExtra(EXTRA_LANGUAGE))
        rebuild {
            topBar(title.toString(), DevUi.TopNav.BACK, onNav = ::finish)
            if (offers.none { it.model.id == (job?.modelId ?: ended?.modelId) }) {
                if (job != null) progress(0f).follow(job, job.title)
                else ended?.takeIf { it.tone != Tone.OK }?.let { result().show(tight(it.text), it.tone) }
            }
            val failed = library as? ListResult.Failed
            when {
                failed != null -> {
                    result().show(ServerModelPages.listFailed(failed.failure), Tone.BAD)
                    action("Try again") { load(); render() }
                }
                server != null && library == null -> note("Loading…")
                offers.isEmpty() -> note(if (server != null) "The Murmur server has no models for this phone." else "No model for this phone.")
            }
            val (ai, speech) = offers.partition { it.plan.slot == Slot.LLM }
            val kinds = listOf("Speech" to speech, "AI cleanup" to ai)
            for ((name, list) in if (intent.getStringExtra(EXTRA_KIND) == KIND_LLM) kinds.reversed() else kinds) if (list.isNotEmpty()) {
                sectionLabel(name)
                card { for (o in list) offer(o, job) }
            }
            card { navRow(null, "Import a file") { if (!busy) import() } }
            statusLine = result().also { it.show(said.first, said.second) }
        }
    }

    /** [title] only where no row says it. */
    private fun DevUi.Progress.follow(job: ServerDownloads.Job, title: String? = null) {
        val show = { j: ServerDownloads.Job ->
            val text = if (title == null) ServerModelPages.progress(j.done, j.total) else ServerModelPages.progress(title, j.done, j.total)
            set(if (j.total > 0) j.done.toFloat() / j.total else 0f, tight(text))
        }
        show(job)
        this@ModelImportActivity.bar = show
    }

    /** No line ends between a number and its unit. */
    private fun tight(text: String) = text.replace(Regex("(\\d) (?=[MG]B|%)"), "$1\u00a0")

    private fun LinearLayout.offer(o: PhoneModels.Offer, job: ServerDownloads.Job?) = with(ui) {
        val m = o.model
        val downloading = job?.modelId == m.id
        val inUse = o.plan.installed && o.plan.target.absolutePath == used(o.plan.slot)
        // D178: a model never changes where a job runs; the job's page does.
        val idle = inUse && o.plan.slot == Slot.LLM && !Functions.phoneAiUsed(app.dev.load().functions)
        val line = if (idle) PICK_PHONE else tight(listOfNotNull("Recommended".takeIf { o.best }, m.about, ServerModelPages.size(o.plan).takeUnless { downloading }).joinToString(" · "))
        item {
            when {
                downloading -> {
                    stateRow(null, m.title, line, "", Tone.NEUTRAL, "Cancel") { job!!.cancel.set(true) }
                    progress(0f).apply { view.setPadding(dp(20), 0, dp(20), dp(16)) }.follow(job!!)
                }
                inUse -> stateRow(null, m.title, line, if (idle) "" else "In use", Tone.NEUTRAL)
                else -> stateRow(null, m.title, line, "", Tone.NEUTRAL, ServerModelPages.action(o.plan)) { get(o) }.view
                    // One at a time.
                    .apply { isEnabled = job == null; alpha = if (job == null) 1f else 0.5f }
            }
            ended?.takeIf { it.modelId == m.id && it.tone != Tone.OK }?.let {
                val why = result()
                (why.view.layoutParams as LinearLayout.LayoutParams).setMargins(dp(20), 0, dp(20), dp(16))
                why.show(tight(it.text), it.tone)
            }
        }
    }

    /** The file or folder dictation uses from [slot] now. */
    private fun used(slot: Slot): String? = when (slot) {
        Slot.STT_WHISPER, Slot.STT_PARAKEET -> PhoneLanguages.current(app)?.file?.absolutePath
        Slot.HEBREW_ZIPFORMER, Slot.HEBREW_PARAKEET -> app.settings.hebrewModelPath
        Slot.LLM -> app.settings.llmModelPath
    }

    private fun get(o: PhoneModels.Offer) {
        fun go() {
            said = "" to Tone.NEUTRAL
            ended = PhoneModels.download(ui, o.model, (library as? ListResult.Ok)?.models)
                ?.let { ServerDownloads.Last(o.model.id, it, Tone.BAD) }
            render()
        }
        val replaces = if (o.plan.installed) null else PhoneModels.replaces(app, o.plan, o.model.title)
        if (replaces == null) go() else ui.confirm(replaces.first, replaces.second, "Get", onYes = ::go)
    }

    // ---- Import ----

    /** Shows [text] under Import, on the page that is open now. While a file is copied only that line changes. */
    private fun say(text: String, tone: Tone = Tone.NEUTRAL) {
        said = tight(text) to tone
        shown?.statusLine?.show(said.first, tone)
    }

    /** The last word of an import: a model may be in use now, also when its page is gone. */
    private fun end(text: String, tone: Tone) {
        say(text, tone)
        if (isDestroyed) Toast.makeText(app, said.first, Toast.LENGTH_LONG).show()
    }

    private fun import() = ui.choose(
        "Import a file", listOf(DevUi.Choice(false, "A file", ".bin, .gguf or .zip"), DevUi.Choice(true, "A folder", "Parakeet or Hebrew")), null,
    ) { folder -> if (folder) pickFolder() else pick() }

    private fun pickFolder() {
        @Suppress("DEPRECATION")
        startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), REQ_TREE)
    }

    private fun pick() {
        @Suppress("DEPRECATION")
        startActivityForResult(
            Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"),
            REQ_PICK,
        )
    }

    @Deprecated("platform Activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val uri = data?.data?.takeIf { resultCode == RESULT_OK && !busy } ?: return
        when (requestCode) {
            REQ_PICK -> importFile(uri)
            REQ_TREE -> if (isHebrew(uri)) importHebrewTree(uri) else importTree(uri)
        }
    }

    /** A .zip is a Hebrew model; the other folders come unpacked. */
    private fun importFile(uri: Uri) {
        val header = runCatching { contentResolver.openInputStream(uri)!!.use { ModelFiles.readHeader(it) } }.getOrNull()
        if (header != null && header.size >= 2 && header[0] == 'P'.code.toByte() && header[1] == 'K'.code.toByte()) return importHebrewZip(uri)
        ModelFiles.rejection(header)?.let { return say(it, Tone.BAD) }
        importFrom(uri, if (ModelFiles.kindOf(header!!) == ModelFiles.Kind.LLM_GGUF) Slot.LLM else Slot.STT_WHISPER)
    }

    private fun isHebrew(tree: Uri): Boolean = HebrewModels.meant(children(tree).mapValues { (name, f) ->
        // Not every provider says a size; the smallest file is read for it.
        val size = if (f.second < 0 && name == "tokens.txt") runCatching { contentResolver.openInputStream(f.first)!!.use { it.readBytes().size.toLong() } }.getOrDefault(-1) else f.second
        HebrewModels.Facts(size)
    })

    private fun meta(uri: Uri): Pair<String, Long> =
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst()) (c.getString(0) ?: "model.bin") to (if (c.isNull(1)) -1L else c.getLong(1)) else null
        } ?: ("model.bin" to -1L)

    private fun importFrom(uri: Uri, slot: Slot) {
        val (rawName, size) = meta(uri)
        val name = rawName.replace(Regex("[^A-Za-z0-9._-]"), "_")
        val dir = app.engine.modelDirs().of(slot)
        val dest = File(dir, name)
        // Not a download's `<name>.part`, which may be growing now.
        val tmp = File(dest.parentFile, "$name.import.part")
        if (size > 0 && dir.usableSpace < size + 50_000_000) {
            say("Not enough free space: the file is ${size / 1_000_000} MB, ${dir.usableSpace / 1_000_000} MB free.", Tone.BAD)
            return
        }
        busy = true
        say("Copying $name…")
        thread(name = "model-import") {
            val result = runCatching {
                contentResolver.openInputStream(uri)!!.use { input ->
                    tmp.outputStream().use { out ->
                        val buf = ByteArray(1 shl 20)
                        var total = 0L; var lastShown = 0L
                        while (true) {
                            val n = input.read(buf); if (n < 0) break
                            out.write(buf, 0, n); total += n
                            if (total - lastShown >= 32_000_000) {
                                lastShown = total
                                val pct = if (size > 0) " (${total * 100 / size}%)" else ""
                                runOnUiThread { say("Copying $name… ${total / 1_000_000} MB$pct") }
                            }
                        }
                    }
                }
                require(tmp.length() > 1_000_000) { "File is too small to be a model." }
                check(tmp.renameTo(dest)) { "Could not save the model." }
            }
            runOnUiThread {
                busy = false
                result.onSuccess { use(slot, dest) }.onFailure {
                    app.debugLog.event("model_import", "file: ${it.message}", it)
                    tmp.delete()
                    end("Import failed: ${it.message}", Tone.BAD)
                }
            }
        }
    }

    // ---- Parakeet: a sherpa-onnx model *folder* (encoder/decoder/joiner *.onnx + tokens.txt) ----

    /** The picked folder's direct children: display name → (document uri, size or -1). */
    private fun children(tree: Uri): Map<String, Pair<Uri, Long>> {
        val docId = android.provider.DocumentsContract.getTreeDocumentId(tree)
        val children = android.provider.DocumentsContract.buildChildDocumentsUriUsingTree(tree, docId)
        val entries = HashMap<String, Pair<Uri, Long>>()
        contentResolver.query(
            children,
            arrayOf(android.provider.DocumentsContract.Document.COLUMN_DOCUMENT_ID, android.provider.DocumentsContract.Document.COLUMN_DISPLAY_NAME, android.provider.DocumentsContract.Document.COLUMN_SIZE),
            null, null, null,
        )?.use { c ->
            while (c.moveToNext()) {
                val name = c.getString(1) ?: continue
                entries[name] = android.provider.DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0)) to (if (c.isNull(2)) -1L else c.getLong(2))
            }
        }
        return entries
    }

    // ---- Hebrew: a pinned model's four files, from a folder or a .zip, hash-checked ----

    private fun importHebrewTree(tree: Uri) {
        val entries = children(tree)
        val sizes = entries.mapValues { HebrewModels.Facts(it.value.second) }
        // D119: a folder may hold the language-ID file alone, or with the model.
        val ex = HebrewModels.extras(sizes)
        // A bad language-ID file beside a model: import the model, skip the file (the import warns).
        if (ex.bad != null && !ex.model) return say(ex.bad, Tone.BAD)
        val names = (if (ex.model || !ex.lid) HebrewModels.FILES else emptyList()) +
            listOfNotNull(HebrewModels.LID.name.takeIf { ex.lid || ex.bad != null })
        if (ex.model || !ex.lid) {
            val pre = HebrewModels.identify(sizes)
            if (pre is HebrewModels.Check.Bad) return say(pre.message, Tone.BAD)
        }
        val total = names.sumOf { entries.getValue(it).second.coerceAtLeast(0) }
        importHebrew(total) { tmp, onBytes ->
            names.associateWith { name ->
                contentResolver.openInputStream(entries.getValue(name).first)!!.use { HebrewImport.copyHashed(it, File(tmp, name), onBytes) }
            }
        }
    }

    private fun importHebrewZip(uri: Uri) {
        val (_, size) = meta(uri)
        importHebrew(size) { tmp, onBytes ->
            contentResolver.openInputStream(uri)!!.use { HebrewImport.extractZip(it, tmp, onBytes) }
        }
    }

    /** Copies into `hebrew/.import.part`, checks sizes + SHA-256, then moves to `hebrew/<kind>/` and uses it. */
    private fun importHebrew(totalBytes: Long, copy: (File, (Long) -> Unit) -> Map<String, HebrewModels.Facts>) {
        val root = app.engine.hebrewDir()
        if (totalBytes > 0 && root.usableSpace < totalBytes + 100_000_000) return say("Not enough free space: needs ${totalBytes / 1_000_000} MB.", Tone.BAD)
        busy = true
        say("Copying and checking the Hebrew model…")
        thread(name = "hebrew-import") {
            val tmp = File(root, ".import.part")
            var lidWarning: String? = null
            val result = runCatching {
                tmp.deleteRecursively(); tmp.mkdirs()
                var done = 0L; var shown = 0L
                val facts = copy(tmp) { n ->
                    done += n
                    if (done - shown >= 16_000_000) {
                        shown = done
                        val of = if (totalBytes > 0) " / ${totalBytes / 1_000_000}" else ""
                        runOnUiThread { say("Copying… ${done / 1_000_000}$of MB") }
                    }
                }
                // D119: the language-ID file (hash-checked like the model) goes to the Hebrew folder's root.
                val ex = HebrewModels.extras(facts)
                // A bad one alone fails the import; beside a valid model it is skipped with a warning.
                if (ex.bad != null) {
                    if (!ex.model) error(ex.bad)
                    File(tmp, HebrewModels.LID.name).delete()
                    lidWarning = ex.bad
                }
                fun keepLid() {
                    if (!ex.lid) return
                    val lid = HebrewModels.lidFile(root)
                    lid.delete()
                    check(File(tmp, HebrewModels.LID.name).renameTo(lid)) { "Could not save the language-detection model." }
                }
                if (!ex.model && ex.lid) {
                    keepLid()
                    tmp.deleteRecursively()
                    return@runCatching null
                }
                when (val c = HebrewModels.identify(facts)) {
                    is HebrewModels.Check.Bad -> error(c.message)
                    is HebrewModels.Check.Ok -> {
                        keepLid()
                        val dest = File(root, c.kind.dirName)
                        dest.deleteRecursively()
                        check(tmp.renameTo(dest)) { "Could not save the model folder." }
                        dest
                    }
                }
            }
            runOnUiThread {
                busy = false
                result.onSuccess { d ->
                    if (d != null) {
                        use(Slot.HEBREW_ZIPFORMER, d, lidWarning?.let { "Model imported; language detection was not: $it" })
                    } else {
                        if (app.engine.lidPath() != null) app.engine.reload()
                        end("Language detection added: Automatic now hears when you speak Hebrew.", Tone.OK)
                    }
                }.onFailure {
                    app.debugLog.event("model_import", "hebrew: ${it.message}", it)
                    tmp.deleteRecursively()
                    end("Import failed: ${it.message}", Tone.BAD)
                }
            }
        }
    }

    private fun importTree(tree: Uri) {
        val docId = android.provider.DocumentsContract.getTreeDocumentId(tree)
        val entries = children(tree)
        val pick = dev.murmur.data.ParakeetFiles.select(entries.keys)
            ?: return say("Not a Parakeet model folder; missing ${dev.murmur.data.ParakeetFiles.missing(entries.keys).joinToString()}.", Tone.BAD)
        val folder = (docId.substringAfterLast('/').substringAfterLast(':').ifEmpty { "parakeet" }).replace(Regex("[^A-Za-z0-9._-]"), "_")
        val dest = File(app.engine.parakeetDir(), folder)
        val tmp = File(app.engine.parakeetDir(), "$folder.part")
        val total = pick.values.sumOf { entries.getValue(it).second.coerceAtLeast(0) }
        if (app.engine.parakeetDir().usableSpace < total + 100_000_000) return say("Not enough free space: needs ${total / 1_000_000} MB.", Tone.BAD)
        busy = true
        say("Copying ${pick.size} files (${total / 1_000_000} MB)…")
        thread(name = "parakeet-import") {
            val result = runCatching {
                tmp.deleteRecursively(); tmp.mkdirs()
                var done = 0L
                for (name in pick.values) {
                    contentResolver.openInputStream(entries.getValue(name).first)!!.use { input ->
                        File(tmp, name).outputStream().use { out ->
                            val buf = ByteArray(1 shl 20)
                            while (true) {
                                val n = input.read(buf); if (n < 0) break
                                out.write(buf, 0, n); done += n
                                if (done % 64_000_000 < n) runOnUiThread { say("Copying… ${done / 1_000_000} / ${total / 1_000_000} MB") }
                            }
                        }
                    }
                }
                dest.deleteRecursively()
                check(tmp.renameTo(dest)) { "Could not save the model folder." }
            }
            runOnUiThread {
                busy = false
                result.onSuccess { use(Slot.STT_PARAKEET, dest) }.onFailure { app.debugLog.event("model_import", "parakeet: ${it.message}", it); tmp.deleteRecursively(); end("Import failed: ${it.message}", Tone.BAD) }
            }
        }
    }

    /** Uses [f] from the next dictation on. [problem]: what didn't come along. */
    private fun use(slot: Slot, f: File, problem: String? = null) {
        app.engine.dictateWith(slot, f)
        end(problem ?: when (slot) {
            Slot.STT_PARAKEET -> "Using Parakeet (${f.name})."
            Slot.HEBREW_ZIPFORMER, Slot.HEBREW_PARAKEET -> "Hebrew dictation uses ${HebrewModels.installed(f)?.label ?: f.name}."
            Slot.LLM -> "Using ${f.name}." + if (Functions.phoneAiUsed(app.dev.load().functions)) "" else " $PICK_PHONE"
            Slot.STT_WHISPER -> "Using ${f.name}."
        }, if (problem == null) Tone.OK else Tone.BAD)
        shown?.render()
    }

    companion object {
        /** What the last import said, and the page to say it on: an import outlives the page it was started on. */
        private var said = "" to Tone.NEUTRAL
        @android.annotation.SuppressLint("StaticFieldLeak") private var shown: ModelImportActivity? = null

        private const val REQ_PICK = 10
        private const val REQ_TREE = 11
        private const val EXTRA_KIND = "kind"
        private const val KIND_LLM = "llm"
        private const val EXTRA_LANGUAGE = "language"
        private const val PICK_PHONE = "Pick This phone on AI cleanup to use it."

        /** [language]: its best model comes first; [ai]: the AI cleanup models do. */
        fun getIntent(c: Context, language: String? = null, ai: Boolean = false): Intent =
            Intent(c, ModelImportActivity::class.java).putExtra(EXTRA_LANGUAGE, language).apply { if (ai) putExtra(EXTRA_KIND, KIND_LLM) }
    }
}
