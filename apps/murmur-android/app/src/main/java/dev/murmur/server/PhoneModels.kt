package dev.murmur.server

import android.app.ActivityManager
import android.content.Context
import android.net.ConnectivityManager
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.data.HebrewModels
import dev.murmur.data.LanguageDefault
import dev.murmur.data.ModelFiles
import dev.murmur.data.ModelFit
import dev.murmur.data.ModelPages
import dev.murmur.data.PhoneLanguages
import dev.murmur.data.SettingsPages
import dev.murmur.ui.DevUi
import java.util.Locale

/** Mobile data or a limited Wi-Fi. With no network at all Android says "metered" as well. */
internal fun metered(c: Context) = c.getSystemService(ConnectivityManager::class.java).run { activeNetwork != null && isActiveNetworkMetered }

/**
 * The models to get: a Murmur server's when one is set (D41), else the app's own (D238). The own list, its
 * addresses and its fingerprints are Windows' (`murmur_core::catalogue`); the download is [ServerDownloads]'. Any page
 * can offer one: [recommended] is the model, [download] the tap; [ServerDownloads] has the progress.
 */
internal object PhoneModels {
    /** Replaced in JVM tests, which have no native library. */
    @Volatile var source: () -> ListResult = NativeLibraryTransport(null)::list

    /** This phone for the machine-class table (D117), without its free space. The phone runs no model on a GPU. */
    fun machine(c: Context): ModelFit.Machine {
        val mem = ActivityManager.MemoryInfo()
        runCatching { c.getSystemService(ActivityManager::class.java)?.getMemoryInfo(mem) }
        return ModelFit.Machine(totalRam = mem.totalMem)
    }

    private fun speech() = (source() as? ListResult.Ok)?.models.orEmpty().map(::named)

    /** The shared list calls this one after its file, beside another "Whisper base". */
    private fun named(m: LibraryModel) = if (m.catalogueId == WHISPER_BASE) m.copy(title = ServerCatalog.entry(WHISPER_BASE)!!.title) else m

    /** The shared list has speech models alone. */
    private val AI = ModelFiles.LLM_RECOMMENDATIONS.map { r ->
        val e = ServerCatalog.ALL.first { it.dest == r.file }
        LibraryModel(e.id, e.title, ModelKind.LLM, ModelKind.LLM.wire, catalogueId = e.id, engine = "gguf", files = e.pins, about = r.note, fit = r.model)
    }

    /** The speech models this phone can run. */
    fun list(c: Context): List<LibraryModel> = machine(c).let { m -> speech().filter { runs(it, m) } }

    /** Its room is asked for when it is tapped. */
    private fun runs(m: LibraryModel, on: ModelFit.Machine) = m.fit == null || ModelFit.fit(m.fit, 0, installed = true, on).fits

    /** A model to get, and where it goes; [best]: the one of its kind to begin with. */
    class Offer(val model: LibraryModel, val plan: Plan, val best: Boolean)

    /**
     * Every model there is for this phone, the one to begin with for [language] first, then for the languages the person
     * seems to use: a server's own model for the language, else D117's, else the first that knows it.
     * [library] is the Murmur server's list; null = none is set, and it is the app's own.
     */
    fun offers(app: MurmurApp, library: List<LibraryModel>?, language: String? = null): List<Offer> {
        val own = speech() + AI
        val all = library?.mapNotNull { m ->
            val known = ServerCatalog.entry(m.catalogueId) ?: return@mapNotNull m.copy(about = m.language?.let(LanguageDefault::name))
            // The own list lacks only what no phone can run.
            own.firstOrNull { it.id == known.id }?.let { named(m).copy(about = it.about, fit = it.fit) }
        } ?: own
        val machine = machine(app)
        val dirs = app.engine.modelDirs()
        val here = all.filter { runs(it, machine) }.mapNotNull { m -> ServerSlots.plan(m, dirs, library.orEmpty()).getOrNull()?.let { m to it } }
        val (cleaning, speaking) = here.partition { it.second.slot == Slot.LLM }
        val hearing = speaking.filter { (m, plan) -> plan.installed || plan.started || wanted(app, m, language) }
        fun knows(m: LibraryModel, plan: Plan, l: String) =
            if (plan.catalogue == null && m.language != null) ModelPages.language(m.language, "") == l else PhoneLanguages.Model(plan.slot, plan.target, m.title).runs(l)
        fun begin(l: String) = hearing.filter { (m, plan) -> knows(m, plan, l) }.let { all ->
            all.firstOrNull { (m, plan) -> plan.catalogue == null && m.language != null } ?: all.firstOrNull { it.first.catalogueId == recommendedId(app, l) } ?: all.firstOrNull()
        }?.first
        val first = (listOfNotNull(language?.let { ModelPages.language(it, "") } ?: defaultLanguage(app), defaultLanguage(app)) + languages(app)).distinct().map(::begin)
        val cleanup = ModelFit.recommend(machine).cleanup
        return hearing.sortedBy { (m) -> first.indexOf(m).let { if (it < 0) first.size else it } }.map { (m, plan) -> Offer(m, plan, best = m === first.firstOrNull()) } +
            cleaning.sortedBy { (m) -> m.fit == null || m.fit != cleanup }.map { (m, plan) -> Offer(m, plan, best = m.fit != null && m.fit == cleanup) }
    }

    /** A model for one language other than English is only for who uses that language, or came for it ([asked]). */
    fun wanted(app: MurmurApp, m: LibraryModel, asked: String? = null): Boolean {
        val l = m.language?.let { ModelPages.language(it, "") } ?: return true
        return l == "en" || l in languages(app) || l == defaultLanguage(app) || l == asked?.let { ModelPages.language(it, "") }
    }

    private fun defaultLanguage(app: MurmurApp) = ModelPages.language(app.settings.load().language, Locale.getDefault().language)

    /** The model to begin with (D117), to dictate in [language]: the one that is set, else the phone's. */
    fun recommended(app: MurmurApp, language: String? = defaultLanguage(app)): LibraryModel? =
        recommendedId(app, language).let { id -> list(app).firstOrNull { it.id == id } }

    private fun recommendedId(app: MurmurApp, language: String?) = when (language) {
        HebrewModels.LANGUAGE -> "zipformer-he-int8"
        "en" -> when (ModelFit.recommend(machine(app)).speech) {
            ModelFit.Model.PARAKEET -> "parakeet-tdt-0.6b-v2-int8"
            ModelFit.Model.WHISPER_BASE -> "whisper-base-en-q5_1"
            else -> "whisper-tiny-en-q5_1"
        }
        // Parakeet and whisper tiny know only English.
        else -> WHISPER_BASE
    }

    /** The languages to offer models for: the first ones of the Language page. */
    fun languages(app: MurmurApp): List<String> =
        SettingsPages.languageRows(app.settings.load().language, app.keyboardLanguages(), Locale.getDefault().language).first
            .map { it.first }.filter { it in LanguageDefault.WHISPER_LANGUAGES }

    /** The question before [plan]'s model [title] takes the place of the one in use, as title and text; null = it takes none. */
    fun replaces(app: MurmurApp, plan: Plan, title: String): Pair<String, String>? {
        if (plan.slot != Slot.STT_WHISPER && plan.slot != Slot.STT_PARAKEET) return null
        val old = PhoneLanguages.current(app)?.takeIf { it.file.path != plan.target.path } ?: return null
        fun engine(s: Slot) = if (s == Slot.STT_PARAKEET) "Parakeet" else "Whisper"
        val (new, was) = if (plan.slot == old.slot) title to old.name else engine(plan.slot) to engine(old.slot)
        return "Replace $was?" to "$new will also replace $was for ${if (old.multilingual) "every language" else "English"}."
    }

    /**
     * A tap on [m] that showed its size: downloads what is missing of it and dictates with it. Asks
     * first on mobile data, and calls [onStarted] once it runs. Returns why it can't, or null; what comes
     * in between while it asks shows as a message. [library]: the list of the Murmur server [m] is on; null = the
     * app's own model.
     */
    fun download(ui: DevUi, m: LibraryModel, library: List<LibraryModel>? = null, onStarted: () -> Unit = {}): String? {
        val app = MurmurApp.of(ui.ctx)
        val plan = ServerSlots.plan(m, app.engine.modelDirs(), library.orEmpty()).getOrElse { return it.message }
        if (ServerDownloads.job != null) return BUSY
        val left = plan.bytes - plan.bytesOnDisk
        if (left > 0) ServerDownloads.noSpace(plan)?.let { return it }
        fun start(meteredToo: Boolean) {
            if (ServerDownloads.start(app, m, plan, plan.slot.screen, library?.let { app.dev.load().toServerConfigJson().toString() }, meteredToo)) {
                ui.announce("Downloading ${m.title}")
                onStarted()
            } else Toast.makeText(ui.ctx, BUSY, Toast.LENGTH_LONG).show()
        }
        if (left > 0 && metered(app)) ui.askMobileData(left) { start(meteredToo = true) } else start(meteredToo = false)
        return null
    }

    private const val WHISPER_BASE = "whisper-base-q5_1"
    private const val BUSY = "Another model is downloading."
}
