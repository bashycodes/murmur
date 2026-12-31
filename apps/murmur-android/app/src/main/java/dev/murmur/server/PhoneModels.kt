package dev.murmur.server

import android.app.ActivityManager
import android.content.Context
import android.net.ConnectivityManager
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.data.HebrewModels
import dev.murmur.data.LanguageDefault
import dev.murmur.data.ModelFit
import dev.murmur.data.ModelPages
import dev.murmur.data.PhoneLanguages
import dev.murmur.data.SettingsPages
import dev.murmur.ui.DevUi
import java.util.Locale

/** Mobile data or a limited Wi-Fi. With no network at all Android says "metered" as well. */
internal fun metered(c: Context) = c.getSystemService(ConnectivityManager::class.java).run { activeNetwork != null && isActiveNetworkMetered }

/**
 * D238: speech models for a phone without a Murmur server. The list, its addresses and its
 * fingerprints are Windows' (`murmur_core::catalogue`); the download is [ServerDownloads]'. Any page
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

    /** What this phone can run. */
    fun list(c: Context): List<LibraryModel> {
        val ram = machine(c).totalRam
        return (source() as? ListResult.Ok)?.models.orEmpty().filter { ModelFit.hasRam(ram, it.fit?.ramGb ?: 0) }
    }

    /** What [screen] offers: nothing with a Murmur server set, whose library is the offer then. */
    fun on(app: MurmurApp, screen: ModelPages.Screen): List<LibraryModel> =
        if (app.dev.load().serverConfigured) emptyList() else list(app).filter { ServerSlots.screenOf(it) == screen }

    /** The model to begin with (D117), to dictate in [language]: the one that is set, else the phone's. */
    fun recommended(
        app: MurmurApp,
        language: String? = ModelPages.language(app.settings.load().language, Locale.getDefault().language),
    ): LibraryModel? {
        val id = when (language) {
            HebrewModels.LANGUAGE -> "zipformer-he-int8"
            "en" -> when (ModelFit.recommend(machine(app)).speech) {
                ModelFit.Model.PARAKEET -> "parakeet-tdt-0.6b-v2-int8"
                ModelFit.Model.WHISPER_BASE -> "whisper-base-en-q5_1"
                else -> "whisper-tiny-en-q5_1"
            }
            // Parakeet and whisper tiny know only English.
            else -> "whisper-base-q5_1"
        }
        return list(app).firstOrNull { it.id == id }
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
     * in between while it asks shows as a message.
     */
    fun download(ui: DevUi, m: LibraryModel, onStarted: () -> Unit = {}): String? {
        val app = MurmurApp.of(ui.ctx)
        val plan = ServerSlots.plan(m, app.engine.modelDirs()).getOrElse { return it.message }
        if (ServerDownloads.job != null) return BUSY
        val left = plan.bytes - plan.bytesOnDisk
        if (left > 0) ServerDownloads.noSpace(plan)?.let { return it }
        fun start(meteredToo: Boolean) {
            if (ServerDownloads.start(app, m, plan, plan.slot.screen, serverJson = null, meteredToo)) {
                ui.announce("Downloading ${m.title}")
                onStarted()
            } else Toast.makeText(ui.ctx, BUSY, Toast.LENGTH_LONG).show()
        }
        if (left > 0 && metered(app)) ui.askMobileData(left) { start(meteredToo = true) } else start(meteredToo = false)
        return null
    }

    private const val BUSY = "Another model is downloading."
}
