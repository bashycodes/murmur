package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.HebrewImport
import dev.murmur.data.HebrewModels
import dev.murmur.data.ModelFiles
import dev.murmur.data.ModelFit
import dev.murmur.data.ModelPages
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerModels
import dev.murmur.server.Slot
import java.io.File
import kotlin.concurrent.thread

/**
 * Get and import models. [getIntent]: one page with every model there is to get; [importIntent]: a file or folder
 * straight from the picker; else a page for one kind.
 * Model import in the Settings look (ui/DevUi, [ModelPages]): status card (active model, size,
 * engine), Import as the primary action with its result / rejection right under it, recommended
 * files with copyable download links, and the imported list with Use / Delete (asks first).
 * Model import via the Storage Access Framework (no download): the user picks
 * a file they copied to the phone; we sniff its magic (ggml vs GGUF), copy it into
 * app-private storage and point the engine at it. Two kinds share this screen:
 * - speech (whisper.cpp ggml-*.bin) → `files/models/`;
 * - AI cleanup (llama.cpp *.gguf) → `files/llm/`.
 * D41: "From the Murmur server" ([ServerModelsSection]): the same slots, downloaded from the set
 * server's library on a tap. D238: without a server the speech screens download from the app's own
 * list ([PhoneModels]) instead; it comes first then, and the download links are left out.
 */
class ModelImportActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private var busy = false
        set(v) { field = v; app.importingModel = v }
    private val llm get() = intent.getStringExtra(EXTRA_KIND) == KIND_LLM
    private val kind get() = if (llm) ModelFiles.Kind.LLM_GGUF else ModelFiles.Kind.ASR_GGML
    /** Every model there is to get, on one page. */
    private val all get() = intent.getStringExtra(EXTRA_KIND) == KIND_ALL
    /** Opened to import: the picker comes at once, and what was picked says which kind it is. */
    private val importing get() = intent.hasExtra(EXTRA_FOLDER)
    private fun dir() = if (llm) app.engine.llmDir() else app.engine.modelsDir()

    private val parakeet get() = intent.getStringExtra(EXTRA_KIND) == KIND_PARAKEET
    /** The Hebrew model slot (a folder or .zip of a pinned model, [HebrewModels]). */
    private val hebrew get() = intent.getStringExtra(EXTRA_KIND) == KIND_HEBREW
    /** Folder-based screens (Parakeet, Hebrew). */
    private val folder get() = parakeet || hebrew
    private lateinit var ui: DevUi
    private lateinit var server: ServerModelsSection

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        server = ServerModels.section(serverHost)
        render()
        if (importing && savedInstanceState == null) if (intent.getBooleanExtra(EXTRA_FOLDER, false)) pickFolder() else pick()
    }

    private fun name() = when {
        importing && !intent.hasExtra(EXTRA_KIND) -> "Import a file"
        all -> "Get a model"
        llm -> "AI cleanup model"
        parakeet -> "Parakeet model"
        hebrew -> "Hebrew model"
        else -> "Speech model"
    }

    override fun onDestroy() {
        server.detach()
        super.onDestroy()
    }

    private val currentPath get() = pathOf(screen)

    private fun pathOf(s: ModelPages.Screen) = when (s) {
        ModelPages.Screen.WHISPER -> app.settings.modelPath
        ModelPages.Screen.PARAKEET -> app.settings.parakeetPath
        ModelPages.Screen.HEBREW -> app.settings.hebrewModelPath
        ModelPages.Screen.LLM -> app.settings.llmModelPath
    }

    /** D41: the server block points this screen's slot at what it downloaded, as an import would. */
    private val serverHost = object : ServerModelsHost {
        override val activity get() = this@ModelImportActivity
        override val ui get() = this@ModelImportActivity.ui
        override val screens get() = if (all) ModelPages.Screen.entries else listOf(screen)
        override fun activePath(screen: ModelPages.Screen) = pathOf(screen)
        override fun use(screen: ModelPages.Screen, target: File) = this@ModelImportActivity.use(screen, target)
        override fun refresh() = render()
    }

    private val screen get() = if (llm) ModelPages.Screen.LLM else if (parakeet) ModelPages.Screen.PARAKEET else if (hebrew) ModelPages.Screen.HEBREW else ModelPages.Screen.WHISPER
    private var statusLine: DevUi.Result? = null
    private var importButton: android.widget.Button? = null

    /** Rebuilds the page (keeps the scroll position); [status] = the line under Import. */
    private fun render(status: String? = null, tone: Tone = Tone.NEUTRAL): Unit = with(ui) {
        title = name()
        if (all || importing && !intent.hasExtra(EXTRA_KIND)) {
            rebuild {
                topBar(title.toString(), DevUi.TopNav.BACK, onNav = ::finish)
                if (all) everyModel()
            }
            return@with
        }
        val current = currentPath
        val items = if (parakeet) {
            app.engine.parakeetDir().listFiles()?.filter { !it.name.endsWith(".part") && dev.murmur.data.ParakeetFiles.isModelDir(it) }?.sortedBy { it.name }.orEmpty()
        } else if (hebrew) {
            app.engine.hebrewDir().listFiles()?.filter { !it.name.endsWith(".part") && HebrewModels.installed(it) != null }?.sortedBy { it.name }.orEmpty()
        } else dir().listFiles()?.filter { it.isFile && !it.name.endsWith(".part") }?.sortedBy { it.name }.orEmpty()
        val own = PhoneModels.on(app, screen).isNotEmpty()
        fun bytes(f: File) = if (f.isDirectory) f.walk().filter { it.isFile }.sumOf { it.length() } else f.length()
        rebuild {
            topBar(title.toString(), DevUi.TopNav.BACK, onNav = ::finish)
            note(ModelPages.intro(screen, server = true, own = own))
            sectionLabel("STATUS")
            card {
                val active = current?.let(::File)
                infoRow("Active model", ModelPages.active(active?.name)).setTextColor(if (active != null) p.ok else p.danger)
                if (active != null && active.exists()) infoRow("Size", ModelPages.size(bytes(active)))
                infoRow("Engine", ModelPages.engine(screen))
            }
            if (own) server.render(this)
            importButton = action(ModelPages.importLabel(screen, busy), if (own) DevUi.Style.TONAL else DevUi.Style.PRIMARY) {
                if (busy) Unit else if (folder) pickFolder() else pick()
            }
            if (hebrew) action("Import .zip…", DevUi.Style.TONAL) {
                @Suppress("DEPRECATION")
                if (!busy) startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/zip"), REQ_ZIP)
            }
            statusLine = result().also { r -> status?.let { r.show(it, tone) } }
            if (!own) {
                server.render(this)
                recommended(items)
            }

            sectionLabel("IMPORTED")
            card {
                if (items.isEmpty()) emptyState("None yet", "Imported models are copied into the app's private storage.")
                for (f in items) {
                    val active = f.absolutePath == current
                    stateRow(if (folder) R.drawable.ic_scr_folder else R.drawable.ic_scr_file, f.name, ModelPages.imported(bytes(f), active), if (active) "In use" else "", if (active) Tone.OK else Tone.NEUTRAL)
                    chipRow(
                        chip("Use") { use(screen, f) }.apply { isEnabled = !active; alpha = if (active) 0.5f else 1f; contentDescription = "Use ${f.name}" },
                        chip("Delete") { deleteModel(PhoneModel(slot, f, f.name, null)) { render() } }.apply { setTextColor(p.danger); contentDescription = "Delete ${f.name}" },
                    )
                }
            }
        }
    }

    /** The app's own list has no AI model: those come from the server, or as a file. */
    private fun android.widget.LinearLayout.everyModel() = with(ui) {
        server.render(this@everyModel)
        if (PhoneModels.on(app, ModelPages.Screen.WHISPER).isNotEmpty()) card {
            navRow(null, "AI cleanup model") { startActivity(llmIntent(this@ModelImportActivity)) }
        }
    }

    /** The files to fetch by hand, with their download links. */
    private fun android.widget.LinearLayout.recommended(items: List<File>) = with(ui) {
        sectionLabel("RECOMMENDED")
        card {
            val machine = machine()
            val names = items.map { it.name }
            val hebrewKinds = if (hebrew) items.mapNotNull { HebrewModels.kindOf(it)?.let(ModelPages::hebrewModel) }.toSet() else emptySet()
            val english = ModelPages.englishWhisper(app.settings.load().language, java.util.Locale.getDefault().language)
            for (m in ModelPages.recommended(screen)) {
                val copyLink = { copyLink(m.file, m.url) }
                val fit = ModelPages.rowFit(screen, m, machine, ModelPages.installed(screen, m, names, hebrewKinds), english)
                listRow(
                    m.file, ModelPages.subtitle(m),
                    badge = if (fit?.recommended == true) "Recommended" else "",
                    flag = fit?.line, flagTone = if (fit?.fits == false) Tone.WARN else Tone.OK,
                    trailing = iconButton(R.drawable.ic_scr_copy, "Copy download link for ${m.file}") { copyLink() },
                    actions = listOf("Copy download link" to copyLink),
                ) { copyLink() }
                selectableText(m.url, 12f, p.muted)
            }
        }
        note(ModelPages.recommendedNote(folder, server = true))
    }

    /**
     * This phone for the machine-class table (D117), with the free space where this screen saves
     * its models.
     */
    private fun machine(): ModelFit.Machine {
        val where = if (parakeet) app.engine.parakeetDir() else if (hebrew) app.engine.hebrewDir() else dir()
        val free = runCatching { generateSequence(where) { it.parentFile }.first { it.exists() }.usableSpace }.getOrNull()
        return PhoneModels.machine(this).copy(freeDisk = free?.takeIf { it > 0 })
    }

    /** Progress while copying: only the status line and the button change. */
    private fun progress(text: String) {
        statusLine?.show(text) ?: render(text)
        importButton?.text = ModelPages.importLabel(screen, busy)
    }

    private fun copyLink(file: String, url: String) {
        getSystemService(android.content.ClipboardManager::class.java)?.setPrimaryClip(android.content.ClipData.newPlainText("Download link for $file", url))
        Toast.makeText(this, "Download link copied", Toast.LENGTH_SHORT).show()
        ui.announce("Download link copied")
    }

    /** The slot an imported model is used in (a Hebrew one: the folder says which engine). */
    private val slot get() = if (llm) Slot.LLM else if (parakeet) Slot.STT_PARAKEET else if (hebrew) Slot.HEBREW_ZIPFORMER else Slot.STT_WHISPER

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
        val uri = data?.data
        if (importing && !intent.hasExtra(EXTRA_KIND)) {
            if (resultCode != RESULT_OK || uri == null) return finish()
            val kind = if (requestCode == REQ_TREE) folderKind(uri) else fileKind(uri)
            intent.putExtra(EXTRA_KIND, kind)
            if (kind == KIND_HEBREW && requestCode == REQ_PICK) return importHebrewZip(uri)
        }
        if (requestCode == REQ_PICK && resultCode == RESULT_OK && uri != null) importFrom(uri)
        if (requestCode == REQ_TREE && resultCode == RESULT_OK && uri != null) { if (hebrew) importHebrewTree(uri) else importTree(uri) }
        if (requestCode == REQ_ZIP && resultCode == RESULT_OK && uri != null) importHebrewZip(uri)
    }

    /** A .zip is a Hebrew model (the other folders come unpacked); a file that is no model is refused as a speech model. */
    private fun fileKind(uri: Uri): String {
        val header = runCatching { contentResolver.openInputStream(uri)!!.use { ModelFiles.readHeader(it) } }.getOrNull()
        return when {
            header != null && header.size >= 2 && header[0] == 'P'.code.toByte() && header[1] == 'K'.code.toByte() -> KIND_HEBREW
            ModelFiles.rejection(ModelFiles.Kind.LLM_GGUF, header) == null -> KIND_LLM
            else -> KIND_WHISPER
        }
    }

    /** The pinned Hebrew models are known by their files' sizes. */
    private fun folderKind(tree: Uri): String {
        val sizes = children(tree).mapValues { HebrewModels.Facts(it.value.second) }
        return if (HebrewModels.identify(sizes) is HebrewModels.Check.Ok || HebrewModels.extras(sizes).run { lid && !model }) KIND_HEBREW else KIND_PARAKEET
    }

    private fun meta(uri: Uri): Pair<String, Long> =
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst()) (c.getString(0) ?: "model.bin") to (if (c.isNull(1)) -1L else c.getLong(1)) else null
        } ?: ("model.bin" to -1L)

    private fun importFrom(uri: Uri) {
        val (rawName, size) = meta(uri)
        val name = rawName.replace(Regex("[^A-Za-z0-9._-]"), "_")
        val header = runCatching { contentResolver.openInputStream(uri)!!.use { ModelFiles.readHeader(it) } }.getOrNull()
        ModelFiles.rejection(kind, header)?.let { render(it, Tone.BAD); return }
        val dest = File(dir(), name)
        // Not a download's `<name>.part`, which may be growing now.
        val tmp = File(dest.parentFile, "$name.import.part")
        if (size > 0 && dir().usableSpace < size + 50_000_000) {
            render("Not enough free space: the file is ${size / 1_000_000} MB, ${dir().usableSpace / 1_000_000} MB free.", Tone.BAD)
            return
        }
        busy = true
        render("Copying $name…")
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
                                runOnUiThread { progress("Copying $name… ${total / 1_000_000} MB$pct") }
                            }
                        }
                    }
                }
                require(tmp.length() > 1_000_000) { "File is too small to be a model." }
                check(tmp.renameTo(dest)) { "Could not save the model." }
            }
            runOnUiThread {
                busy = false
                result.onSuccess { use(screen, dest) }.onFailure {
                    app.debugLog.event("model_import", "whisper: ${it.message}", it)
                    tmp.delete()
                    render("Import failed: ${it.message}", Tone.BAD)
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
        if (ex.bad != null && !ex.model) return render(ex.bad, Tone.BAD)
        val names = (if (ex.model || !ex.lid) HebrewModels.FILES else emptyList()) +
            listOfNotNull(HebrewModels.LID.name.takeIf { ex.lid || ex.bad != null })
        if (ex.model || !ex.lid) {
            val pre = HebrewModels.identify(sizes)
            if (pre is HebrewModels.Check.Bad) return render(pre.message, Tone.BAD)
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
        if (totalBytes > 0 && root.usableSpace < totalBytes + 100_000_000) return render("Not enough free space: needs ${totalBytes / 1_000_000} MB.", Tone.BAD)
        busy = true
        render("Copying and checking the Hebrew model…")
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
                        runOnUiThread { progress("Copying… ${done / 1_000_000}$of MB") }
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
                        if (lidWarning != null) intent.removeExtra(EXTRA_FOLDER)
                        use(screen, d)
                        lidWarning?.let { render("Model imported; language detection was not: $it", Tone.BAD) }
                    } else {
                        if (app.engine.lidPath() != null) reloadEngine()
                        render("Language detection added: Automatic now hears when you speak Hebrew.", Tone.OK)
                    }
                }.onFailure {
                    app.debugLog.event("model_import", "hebrew: ${it.message}", it)
                    tmp.deleteRecursively()
                    render("Import failed: ${it.message}", Tone.BAD)
                }
            }
        }
    }

    private fun importTree(tree: Uri) {
        val docId = android.provider.DocumentsContract.getTreeDocumentId(tree)
        val entries = children(tree)
        val pick = dev.murmur.data.ParakeetFiles.select(entries.keys)
            ?: return render("Not a Parakeet model folder; missing ${dev.murmur.data.ParakeetFiles.missing(entries.keys).joinToString()}.", Tone.BAD)
        val folder = (docId.substringAfterLast('/').substringAfterLast(':').ifEmpty { "parakeet" }).replace(Regex("[^A-Za-z0-9._-]"), "_")
        val dest = File(app.engine.parakeetDir(), folder)
        val tmp = File(app.engine.parakeetDir(), "$folder.part")
        val total = pick.values.sumOf { entries.getValue(it).second.coerceAtLeast(0) }
        if (app.engine.parakeetDir().usableSpace < total + 100_000_000) return render("Not enough free space: needs ${total / 1_000_000} MB.", Tone.BAD)
        busy = true
        render("Copying ${pick.size} files (${total / 1_000_000} MB)…")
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
                                if (done % 64_000_000 < n) runOnUiThread { progress("Copying… ${done / 1_000_000} / ${total / 1_000_000} MB") }
                            }
                        }
                    }
                }
                dest.deleteRecursively()
                check(tmp.renameTo(dest)) { "Could not save the model folder." }
            }
            runOnUiThread {
                busy = false
                result.onSuccess { use(screen, dest) }.onFailure { app.debugLog.event("model_import", "parakeet: ${it.message}", it); tmp.deleteRecursively(); render("Import failed: ${it.message}", Tone.BAD) }
            }
        }
    }

    /** Uses [f] from the next dictation on; back to the list it was imported from. */
    private fun use(s: ModelPages.Screen, f: File) {
        val said = when (s) {
            ModelPages.Screen.WHISPER -> { app.engine.dictateWith(Slot.STT_WHISPER, f); "Using ${f.name}." }
            ModelPages.Screen.PARAKEET -> { app.engine.dictateWith(Slot.STT_PARAKEET, f); "Using Parakeet (${f.name})." }
            ModelPages.Screen.HEBREW -> { app.engine.dictateWith(Slot.HEBREW_ZIPFORMER, f); "Hebrew dictation uses ${HebrewModels.installed(f)?.label ?: f.name}." }
            ModelPages.Screen.LLM -> {
                app.engine.dictateWith(Slot.LLM, f)
                // D178: a model never changes where a job runs; the job's page does.
                "Using ${f.name}." + if (dev.murmur.data.Functions.phoneAiUsed(app.dev.load().functions)) "" else " Pick This phone on AI cleanup to use it."
            }
        }
        Toast.makeText(this, said, Toast.LENGTH_LONG).show()
        if (importing) finish() else render()
    }

    private fun reloadEngine() = app.engine.reload()

    companion object {
        private const val REQ_PICK = 10
        private const val REQ_TREE = 11
        private const val REQ_ZIP = 12
        const val KIND_PARAKEET = "parakeet"
        const val KIND_HEBREW = "hebrew"
        fun hebrewIntent(c: Context) = Intent(c, ModelImportActivity::class.java).putExtra(EXTRA_KIND, KIND_HEBREW)
        fun parakeetIntent(c: Context) = Intent(c, ModelImportActivity::class.java).putExtra(EXTRA_KIND, KIND_PARAKEET)
        /** Every model there is to get. */
        fun getIntent(c: Context) = Intent(c, ModelImportActivity::class.java).putExtra(EXTRA_KIND, KIND_ALL)
        /** Asks for a file, or a [folder], and imports it as whatever model it is. */
        fun importIntent(c: Context, folder: Boolean) = Intent(c, ModelImportActivity::class.java).putExtra(EXTRA_FOLDER, folder)
        private const val EXTRA_FOLDER = "folder"
        private const val KIND_ALL = "all"
        private const val KIND_WHISPER = "whisper"
        const val EXTRA_KIND = "kind"
        const val KIND_LLM = "llm"

        fun llmIntent(c: Context) = Intent(c, ModelImportActivity::class.java).putExtra(EXTRA_KIND, KIND_LLM)
    }
}
