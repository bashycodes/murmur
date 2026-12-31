package dev.murmur.ui

import android.app.Activity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.AsrEngine
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.LanguageDefault
import dev.murmur.data.LoadedAsr
import dev.murmur.data.ModelPages
import dev.murmur.data.ParakeetFiles
import dev.murmur.data.PhoneLanguages
import dev.murmur.data.Prose
import dev.murmur.data.SettingsSummary
import dev.murmur.server.ServerCatalog
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerModelPages
import dev.murmur.server.Slot
import java.io.File

/**
 * Models on this phone: every speech and AI model here in one list; a tap uses one, the bin deletes it. A
 * language's own model (Hebrew) has no radio: it is used by itself for that language. Getting and importing are
 * [ModelImportActivity]'s. Which job runs on this phone is chosen on the job's page.
 */
internal class PhonePage(private val activity: Activity, private val ui: DevUi) {
    private val app get() = MurmurApp.of(activity)
    private lateinit var box: LinearLayout
    private var shown: String? = null
    private var speech: DevUi.ChoiceGroup<File>? = null
    private var ai: DevUi.ChoiceGroup<File>? = null
    private lateinit var progress: TextView
    private lateinit var another: View
    /** The download the list was drawn beside: until it ends only its progress changes, and reading every model's folder is slow. */
    private var drawnFor: ServerDownloads.Job? = null
    private val listener: () -> Unit = { ServerDownloads.job.let { if (it == null || it !== drawnFor) refresh() else showProgress() } }

    fun render(col: LinearLayout) = with(ui) {
        box = LinearLayout(ctx).apply { orientation = LinearLayout.VERTICAL }.also(col::addView)
        progress = col.note("")
        another = col.action("Get another model") { activity.startActivity(ModelImportActivity.getIntent(activity)) }
        refresh()
    }

    /** Follows a running download while the page is in front. */
    fun resume() = ServerDownloads.listen(listener)
    fun pause() = ServerDownloads.unlisten(listener)

    fun refresh() {
        drawnFor = ServerDownloads.job
        val models = models(app)
        val notes = app.dev.load().let { d -> listOf(false, true).map { notUsed(d, ai = it) } }
        val used = PhoneLanguages.current(app)?.file
        val hebrew = app.settings.hebrewModelPath
        val llm = app.settings.llmModelPath?.let(::File)
        val key = models.joinToString("|") { "${it.file.path} ${it.bytes}" } + hebrew + notes
        if (key != shown) {
            shown = key
            box.removeAllViews()
            box.build(models, used, hebrew, llm, notes)
        }
        speech?.select(used)
        ai?.select(llm)
        // Each empty kind has its own "Get a model".
        another.visibility = if (models.isEmpty()) View.GONE else View.VISIBLE
        showProgress()
    }

    private fun showProgress() {
        val said = ServerDownloads.job?.let { ServerModelPages.progress(it.title, it.done, it.total) } ?: failed.orEmpty()
        if (progress.text.toString() != said) progress.text = said
        progress.visibility = if (said.isEmpty()) View.GONE else View.VISIBLE
    }

    /** Why the last download ended, when no page of its own is open to say it. */
    private val failed get() = ServerDownloads.last?.takeIf { it.tone == Tone.BAD }?.text

    private fun LinearLayout.build(models: List<PhoneModel>, used: File?, hebrew: String?, llm: File?, notes: List<String?>) = with(ui) {
        fun bin(m: PhoneModel) = iconButton(R.drawable.ic_lw_delete, "Delete ${m.name}") { deleteModel(m) { refresh() } }
        fun LinearLayout.radios(list: List<PhoneModel>, selected: File?) = choiceRows(
            list.map { DevUi.Choice(it.file, it.name, it.line) }, selected, trailing = { f -> bin(list.first { it.file == f }) },
        ) { f ->
            val m = list.first { it.file == f }
            app.engine.dictateWith(m.slot, f)
            announce("${m.name} is in use")
        }
        fun LinearLayout.empty(intent: () -> android.content.Intent) = navRow(null, "Get a model") { activity.startActivity(intent()) }

        val (own, spoken) = models.filter { it.slot != Slot.LLM }.partition { it.hebrew }
        sectionLabel("Speech")
        notes[0]?.let { note(it) }
        card {
            if (spoken.isEmpty() && own.isEmpty()) empty { ModelImportActivity.getIntent(activity) }
            speech = if (spoken.isEmpty()) null else radios(spoken, used)
            for (m in own) {
                val inUse = m.file.path == hebrew
                listRow(m.name, m.line + if (inUse) "" else " · Not in use", trailing = bin(m)) {
                    if (!inUse) { app.engine.dictateWith(m.slot, m.file); refresh() }
                }.view.isClickable = !inUse
            }
        }
        sectionLabel("AI cleanup")
        notes[1]?.let { note(it) }
        card {
            val list = models.filter { it.slot == Slot.LLM }
            if (list.isEmpty()) empty { ModelImportActivity.getIntent(activity, ai = true) }
            ai = if (list.isEmpty()) null else radios(list, llm)
        }
    }
}

/** Under the speech or [ai] models while their job doesn't run on this phone: a model moves no job (D178). Null = it does. */
internal fun notUsed(d: DevSettings, ai: Boolean): String? = when {
    ai -> "For cleanup, pick This phone on AI cleanup.".takeUnless { Functions.phoneAiUsed(d.functions) }
    listOf(Fn.SPEECH, Fn.HEBREW_SPEECH).any { Functions.engine(d, it) == Functions.Engine.DEVICE } -> null
    else -> "For dictation, pick This phone on Speech to text."
}

/** A model's file or folder on this phone, and the [slot] it is used in. */
internal class PhoneModel(val slot: Slot, val file: File, val name: String, language: String?) {
    val hebrew = slot == Slot.HEBREW_ZIPFORMER || slot == Slot.HEBREW_PARAKEET
    val bytes = file.walk().filter { it.isFile }.sumOf { it.length() }
    val line = listOfNotNull(language, ModelPages.size(bytes)).joinToString(" · ")
}

/** Every model on this phone, by name within its kind. */
internal fun models(app: MurmurApp): List<PhoneModel> {
    val dirs = app.engine.modelDirs()
    fun files(d: File) = d.listFiles()?.filter { !it.name.endsWith(".part") }?.sortedBy { it.name }.orEmpty()
    fun name(f: File) = ServerCatalog.ALL.firstOrNull { it.dest == f.name }?.title ?: SettingsSummary.shortModel(f.name) ?: f.name
    return files(dirs.parakeet).filter(ParakeetFiles::isModelDir).map { PhoneModel(Slot.STT_PARAKEET, it, name(it), "English") } +
        files(dirs.models).filter { it.isFile }.map {
            PhoneModel(Slot.STT_WHISPER, it, name(it), if (LanguageDefault.isMultilingual(LoadedAsr(AsrEngine.WHISPER, it.name))) "99 languages" else "English")
        } +
        files(dirs.hebrew).mapNotNull { f ->
            HebrewModels.installed(f)?.let { PhoneModel(if (it.engine == AsrEngine.PARAKEET) Slot.HEBREW_PARAKEET else Slot.HEBREW_ZIPFORMER, f, it.label, "Hebrew") }
        } +
        files(dirs.llm).filter { it.isFile }.map { PhoneModel(Slot.LLM, it, name(it), null) }
}

/** Asks, then deletes [m]; the engine lets go of it first. [done] after that. */
internal fun DevUi.deleteModel(m: PhoneModel, done: () -> Unit) {
    val app = MurmurApp.of(ctx)
    val st = app.settings
    val path = m.file.absolutePath
    val dev = app.dev.load()
    val current = PhoneLanguages.current(app)
    val jobs = when {
        m.slot == Slot.LLM -> if (st.llmModelPath == path) listOf(Fn.CLEANUP, Fn.TRANSLATE, Fn.COMMANDS) else emptyList()
        // A Whisper model for many languages takes Hebrew over.
        m.hebrew -> if (st.hebrewModelPath == path && current?.runs(HebrewModels.LANGUAGE) != true) listOf(Fn.HEBREW_SPEECH) else emptyList()
        // Parakeet's place is taken by the Whisper model that is set; nothing takes a Whisper model's.
        current?.file != m.file || m.slot == Slot.STT_PARAKEET && st.modelPath?.let { File(it).isFile } == true -> emptyList()
        else -> listOf(Fn.SPEECH)
    // Without a place of its own Hebrew speech goes along with Speech to text.
    }.filter { (Functions.engine(dev, it) ?: Functions.engine(dev, Fn.SPEECH).takeIf { _ -> it == Fn.HEBREW_SPEECH }) == Functions.Engine.DEVICE }
    val stops = if (jobs.isEmpty()) "" else " ${Prose.list(jobs.map { it.title })} stop${if (jobs.size == 1) "s" else ""} until you pick another."
    confirm("Delete ${m.name}?", "It frees ${ModelPages.size(m.bytes)}.$stops", "Delete", onYes = {
        val used = when (m.slot) {
            Slot.STT_WHISPER -> (st.modelPath == path).also { if (it) st.modelPath = null }
            Slot.STT_PARAKEET -> (st.parakeetPath == path).also { if (it) st.parakeetPath = null }
            Slot.LLM -> (st.llmModelPath == path).also { if (it) st.llmModelPath = null }
            Slot.HEBREW_ZIPFORMER, Slot.HEBREW_PARAKEET -> (st.hebrewModelPath == path).also { if (it) st.hebrewModelPath = null }
        }
        if (used) app.engine.reload()
        m.file.deleteRecursively()
        // The language detector came with a Hebrew model and has no use without one.
        if (m.hebrew && models(app).none { it.hebrew }) HebrewModels.lidFile(app.engine.hebrewDir()).delete()
        announce("Deleted ${m.name}")
        done()
    })
}
